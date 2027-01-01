//! Local preview uses a server development database by default. Platform credentials stay in this gateway.
mod browser;
mod local_files;
use crate::development_client::{DatabaseMode, Remote};
use crate::{
    api_error::{ApiError, ApiResult},
    app_cli::{self, Session},
    cli_error::{Category, CliError},
    contract, docker as runtime, identity as auth,
};
use anyhow::{Context, Result, ensure};
use axum::Extension;
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{Path, Request, State},
    http::header,
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
};
use browser::{Browser, Sessions, VerifiedUser};
#[cfg(feature = "server")]
pub(crate) use browser::{challenge, valid_nonce};
use serde_json::{Value, json};
use sqlx::{Connection, Executor};
use std::{
    future::{Future, IntoFuture},
    path::PathBuf,
    sync::Arc,
};
use tower_http::services::{ServeDir, ServeFile};
use uuid::Uuid;

pub(crate) fn hosted_origin(portal: &str, session: Uuid) -> Option<String> {
    match std::env::var("MIY_HOSTED_PREVIEW_DOMAIN") {
        Ok(domain) => hosted_origin_for_domain(portal, Some(&domain), session),
        Err(std::env::VarError::NotPresent) => hosted_origin_for_domain(portal, None, session),
        Err(std::env::VarError::NotUnicode(_)) => None,
    }
}

fn hosted_origin_for_domain(portal: &str, domain: Option<&str>, session: Uuid) -> Option<String> {
    let parsed = url::Url::parse(portal).ok()?;
    let url::Host::Domain(host) = parsed.host()? else {
        return None;
    };
    if parsed.scheme() != "https"
        || parsed.port().is_some()
        || parsed.origin().ascii_serialization() != portal.strip_suffix('/').unwrap_or(portal)
    {
        return None;
    }
    let suffix = match domain {
        Some(domain) if host.split_once('.')?.1 == domain => domain,
        Some(_) => return None,
        None => host.strip_prefix("dev.")?,
    };
    let preview_host = format!("preview-{}.{suffix}", session.simple());
    (suffix.contains('.')
        && preview_host.len() <= 253
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        }))
    .then(|| format!("https://{preview_host}"))
}

#[derive(
    Clone, Copy, Debug, clap::ValueEnum, serde::Serialize, serde::Deserialize, PartialEq, Eq,
)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    Native,
    Docker,
}

fn saved_runtime() -> Result<Runtime> {
    match std::fs::read(".miy/preview-run.json") {
        Ok(bytes) => {
            let state: Value = serde_json::from_slice(&bytes).context("invalid_preview_owner")?;
            match state.get("runtime") {
                Some(value) => Ok(serde_json::from_value(value.clone())?),
                None => Ok(Runtime::Docker), // runners before native support
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Runtime::Native),
        Err(error) => Err(error.into()),
    }
}

fn prefix() -> Result<String> {
    Ok(format!(
        "miy-preview-{}",
        &contract::hash(
            std::env::current_dir()?
                .canonicalize()?
                .to_string_lossy()
                .as_bytes()
        )[..16]
    ))
}
async fn remove_owned(name: &str, project: &str) -> Result<()> {
    let id = runtime::docker(&[
        "ps",
        "-a",
        "--no-trunc",
        "--quiet",
        "--filter",
        &format!("name=^/{name}$"),
    ])
    .await?;
    if !id.is_empty() {
        ensure!(runtime::valid_id(&id), "ambiguous_preview_container");
        let meta = runtime::inspect(&id).await?;
        ensure!(
            meta["Id"] == id
                && meta["Name"] == format!("/{name}")
                && meta["Config"]["Labels"]["org.miy.preview"] == project,
            "unmanaged_preview_container"
        );
        if name == format!("{project}-db") {
            // The local PostgreSQL volume survives previews. Let the image's
            // stop signal finish its checkpoint instead of sending SIGKILL.
            // The Docker client call is bounded separately. On failure keep
            // the container and runner marker for a later dev-stop retry.
            runtime::docker(&["stop", "--timeout", "-1", &id]).await?;
            runtime::docker(&["rm", &id]).await?;
        } else {
            runtime::docker(&["rm", "-f", &id]).await?;
        }
    }
    Ok(())
}
fn lock_file() -> Result<std::fs::File> {
    std::fs::create_dir_all(".miy")?;
    Ok(std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(".miy/preview.lock")?)
}
async fn remove_containers() -> Result<()> {
    let name = prefix()?;
    remove_owned(&format!("{name}-app"), &name).await?;
    remove_owned(&format!("{name}-db"), &name).await?;
    remove_owned(&format!("{name}-tunnel"), &name).await
}
async fn empty_bridge(project: &str) -> Result<Option<runtime::OwnedBridge>> {
    let bridge = runtime::owned_bridge(project, "org.miy.preview", project).await?;
    ensure!(
        bridge.as_ref().is_none_or(|bridge| bridge.peers.is_empty()),
        "preview_network_in_use"
    );
    Ok(bridge)
}

async fn cleanup_docker() -> Result<()> {
    let result: Result<()> = async {
        remove_containers().await?;
        if let Some(bridge) = empty_bridge(&prefix()?).await? {
            runtime::docker(&["network", "rm", &bridge.id]).await?;
        }
        Ok(())
    }
    .await;
    result.map_err(|_| CliError::new(
        Category::Environment,
        "preview_cleanup_failed",
        "Could not clean up the project containers and bridge. Check Docker and network ownership, then retry stopping this preview.",
    ).with_recovery("miy", &["app", "dev-stop"]).into())
}

fn remove_state() {
    for path in [
        ".miy/preview.json",
        ".miy/preview-run.json",
        ".miy/preview-stop.json",
        ".miy/preview-backend.json",
    ] {
        let _ = std::fs::remove_file(path);
    }
}
fn stop_requested(run: &str) -> bool {
    std::fs::read(".miy/preview-stop.json")
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|v| v["runId"] == run)
}

// A dead runner releases its lock even if a native child survived. A saved
// PID is not proof of ownership. Check the loopback listener without sending
// requests or signalling an unrelated process that may have reused the port.
#[cfg(unix)]
async fn verify_native_exit(path: &std::path::Path) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let marker = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path.with_file_name("preview-run.json"))
    {
        Ok(marker) => {
            ensure!(marker.metadata()?.is_file(), "invalid_preview_owner");
            Some(marker)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let hint = std::fs::read(path.with_file_name("preview-backend.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let state = match std::fs::read(path) {
        Ok(bytes) => {
            Some(serde_json::from_slice::<Value>(&bytes).context("invalid_preview_owner")?)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let port = state
        .as_ref()
        .or(hint.as_ref())
        .filter(|s| s["runtime"] == "native")
        .map(|s| {
            s["backendPort"]
                .as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p != 0)
                .context("invalid_preview_owner")
        })
        .transpose()?;
    // A cancelled startup may have sent a signal without reaping the child.
    // Share the same bounded wait between the lock and the loopback probe.
    let mut locked = marker.is_some();
    for attempt in 0..=10 {
        if locked {
            locked = marker.as_ref().is_some_and(|f| f.try_lock().is_err());
        }
        if !locked {
            let Some(port) = port else { return Ok(()) };
            match tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await {
                Ok(_) => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {}
                Err(_) => break,
            }
        }
        if attempt < 10 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    let pid = hint
        .as_ref()
        .and_then(|v| v["backendPid"].as_u64())
        .and_then(|p| u32::try_from(p).ok())
        .filter(|p| *p > 1);
    let error = CliError::new(
        Category::Environment,
        "preview_cleanup_failed",
        "Cannot confirm that the native backend stopped. Check the process holding .miy/preview-run.json and the backend port. Verify the project and executable before stopping your backend, then run miy app dev-stop. Never rely on the saved PID alone.",
    )
    .with_details(json!({"cleanupComplete":false,"backendPort":port,"backendPidHint":pid,"runLocked":locked}));
    let error = match (locked, port) {
        (false, Some(port)) => {
            error.with_recovery("lsof", &["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN"])
        }
        _ => error.with_recovery("lsof", &[".miy/preview-run.json"]),
    };
    Err(error.into())
}

async fn verify_stopped(runtime: Runtime) -> Result<()> {
    match runtime {
        Runtime::Docker => cleanup_docker().await,
        #[cfg(unix)]
        Runtime::Native => verify_native_exit(".miy/preview.json".as_ref()).await,
        #[cfg(not(unix))]
        Runtime::Native => Ok(()),
    }
}

pub async fn stop() -> Result<Value> {
    if let Some(reply) = hosted_control("stop").await? {
        eprintln!("{reply}");
        return Ok(json!({"completed":true}));
    }
    let lock = lock_file()?;
    let runtime = saved_runtime()?;
    if lock.try_lock().is_err() {
        let v: Value = std::fs::read(".miy/preview-run.json").ok()
            .and_then(|v| serde_json::from_slice(&v).ok())
            .context("legacy_preview_runner: stop app dev with Ctrl-C in its terminal, then use the updated CLI for the next preview; no containers were removed")?;
        if let Ok(owner) = std::env::var("MIY_HOSTED_RUN_ID") {
            ensure!(v["hostedRunId"] == owner, "preview_owned_by_another_runner");
        }
        ensure!(
            v["protocol"] == 1 && v["project"] == prefix()?,
            "invalid_preview_owner"
        );
        let run = v["runId"].as_str().context("invalid_preview_owner")?;
        app_cli::save(".miy/preview-stop.json", &json!({"runId":run}))?;
        // Never signal a PID or remove containers while their owner is still using them.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(45);
        loop {
            if lock.try_lock().is_ok() {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(CliError::new(Category::Network, "preview_shutdown_pending", "The stop request was saved, but preview startup or cleanup has not finished yet.")
                    .with_recovery("miy", &["app", "dev-stop"])
                    .into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    let cleaned = verify_stopped(runtime).await;
    let released = crate::development_client::stop_saved().await;
    cleaned?;
    released?;
    remove_state();
    Ok(json!({"completed":true,"cleanupComplete":true,"databaseDataRetained":true}))
}
#[derive(Clone)]
struct Preview {
    session: Session,
    manifest: contract::Manifest,
    app_id: String,
    app_instance_id: Uuid,
    sessions: Arc<Sessions>,
    local_files: Option<sqlx::PgPool>,
    installation: Uuid,
    release: Uuid,
    port: i32,
    secret: String,

    origin: String,
    hosted_session: Option<Uuid>,
    cookie_name: String,
    backend_origin: String,
}

#[cfg(unix)]
async fn hosted_control(action: &str) -> Result<Option<Value>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let Some(path) = std::env::var_os("MIY_CODEX_PREVIEW_CONTROL") else {
        return Ok(None);
    };
    let mut stream = tokio::net::UnixStream::connect(path)
        .await
        .context("codex_preview_service_unavailable")?;
    stream.write_all(action.as_bytes()).await?;
    stream.shutdown().await?;
    let mut response = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(60),
        stream.take(4096).read_to_end(&mut response),
    )
    .await??;
    let result: Value = serde_json::from_slice(&response)?;
    if let Some(code) = result["error"].as_str() {
        anyhow::bail!("{code}");
    }
    Ok(Some(result))
}

#[cfg(not(unix))]
async fn hosted_control(_: &str) -> Result<Option<Value>> {
    Ok(None)
}
impl Preview {
    fn base_path(&self) -> String {
        if self.hosted_session.is_some() {
            format!("/a/{}", self.app_instance_id)
        } else {
            format!("/apps/{}", self.manifest.id)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shutdown {
    Running,
    Requested,
    Interrupted,
    SignalUnavailable,
}

async fn shutdown_reason(
    signal: impl Future<Output = std::io::Result<()>>,
    requested: impl Future<Output = ()>,
) -> Shutdown {
    tokio::select! {
        result = signal => if result.is_ok() { Shutdown::Interrupted } else { Shutdown::SignalUnavailable },
        _ = requested => Shutdown::Requested,
    }
}

#[cfg(unix)]
fn hangup_ignored() -> std::io::Result<bool> {
    let mut action = std::mem::MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: a null action queries without changing process state. On
    // success sigaction has initialized the previous disposition.
    unsafe {
        if libc::sigaction(libc::SIGHUP, std::ptr::null(), action.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(action.assume_init().sa_sigaction == libc::SIG_IGN)
    }
}

#[cfg(unix)]
fn preview_signal() -> std::io::Result<impl Future<Output = std::io::Result<()>>> {
    use tokio::signal::unix::{SignalKind, signal};
    // Register before launch. The dedicated handler must outlive the whole
    // startup path, including a synchronous build on the calling thread.
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let hangup = (!hangup_ignored()?)
        .then(|| signal(SignalKind::hangup()))
        .transpose()?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {},
            _ = terminate.recv() => {},
            _ = async move {
                match hangup {
                    Some(mut signal) => signal.recv().await,
                    None => std::future::pending().await,
                }
            } => {},
        }
        Ok(())
    })
}

pub async fn run(port: u16, no_open: bool, database: DatabaseMode, runtime: Runtime) -> Result<()> {
    if std::env::var_os("MIY_CODEX_PREVIEW_CONTROL").is_some() {
        ensure!(
            database == DatabaseMode::Server && runtime == Runtime::Native,
            "hosted_preview_requires_server_database"
        );
        if let Some(reply) = hosted_control("start").await? {
            eprintln!("{reply}");
            return Ok(());
        }
    }
    ensure!(
        runtime != Runtime::Native || database == DatabaseMode::Server,
        CliError::new(
            Category::Usage,
            "native_requires_server_database",
            "Native development uses the server development database. Use --runtime docker --database local only for a separate container database."
        )
    );
    let preview_lock = lock_file()?;
    preview_lock.try_lock().map_err(|_| {
        CliError::new(
            Category::Conflict,
            "preview_already_running_for_this_project",
            "This project already has an active preview runner.",
        )
        .with_recovery("miy", &["app", "dev-stop"])
    })?;
    ensure!(
        !std::path::Path::new(".miy/preview-run.json").exists() || saved_runtime()? == runtime,
        CliError::new(
            Category::Conflict,
            "preview_runtime_cleanup_required",
            "Stop the previous preview runtime before changing runtimes."
        )
        .with_recovery("miy", &["app", "dev-stop"])
    );
    #[cfg(unix)]
    let interrupted = preview_signal()?;
    #[cfg(not(unix))]
    let interrupted = tokio::signal::ctrl_c();
    #[cfg(unix)]
    if runtime == Runtime::Native {
        verify_stopped(runtime).await?;
    }
    remove_state();
    let run = Uuid::new_v4().to_string();
    app_cli::save(
        ".miy/preview-run.json",
        &json!({"protocol":1,"project":prefix()?,"runId":run,"pid":std::process::id(),"runtime":runtime,"hostedRunId":std::env::var("MIY_HOSTED_RUN_ID").ok()}),
    )?;
    let (shutdown, rx) = tokio::sync::watch::channel(Shutdown::Running);
    let observed = rx.clone();
    let watcher = tokio::spawn(async move {
        let reason = shutdown_reason(interrupted, async {
            loop {
                if stop_requested(&run) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        })
        .await;
        let _ = shutdown.send(reason);
    });
    // Startup completes its current build/migration before cleanup, avoiding orphaned children.
    let result = serve_preview(port, no_open, database, runtime, rx).await;
    watcher.abort();
    let reason = *observed.borrow();
    let cleaned = verify_stopped(runtime).await;
    // Preserve uncertain requests for recovery without creating duplicate work.
    let uncertain = reason == Shutdown::Running
        && result
            .as_ref()
            .err()
            .is_some_and(|error| crate::cli_error::classify(error).category == Category::Network);
    let released = if uncertain {
        Ok(())
    } else {
        crate::development_client::stop_saved().await
    };
    // Keep the runtime marker so dev-stop can verify a failed cleanup again.
    if cleaned.is_ok() {
        remove_state();
    }
    if reason == Shutdown::Interrupted {
        if cleaned.is_err() || released.is_err() {
            return Err(CliError::new(
                Category::Environment,
                "preview_cleanup_failed",
                "Preview was interrupted, but its owned resources could not be fully cleaned up.",
            )
            .with_details(json!({"interrupted":true,"cleanupComplete":false}))
            .with_recovery("miy", &["app", "dev-stop"])
            .into());
        }
        return Err(CliError::new(
            Category::Interrupted,
            "preview_interrupted",
            "Local preview was interrupted after its owned resources were cleaned up.",
        )
        .with_details(json!({"cleanupComplete":true,"databaseVolumePreserved":true}))
        .into());
    }
    if reason != Shutdown::Requested {
        result?;
    }
    cleaned?;
    released?;
    if reason == Shutdown::SignalUnavailable {
        return Err(CliError::new(
            Category::Environment,
            "preview_signal_unavailable",
            "The preview shutdown signal handler could not be initialized.",
        )
        .into());
    }
    Ok(())
}
pub(crate) async fn startup_installation(
    session: &Session,
    app: &str,
    subject: &str,
) -> Result<Uuid> {
    let context: crate::api_contract::PreviewContext = serde_json::from_value(
        app_cli::api(
            session,
            &format!("/api/v1/preview/apps/{app}/browser/context"),
            None,
        )
        .await?,
    )?;
    ensure!(
        context.environment == crate::runtime_contract::Environment::Dev
            && context.app_id == app
            && context.subject_id == subject,
        "invalid_preview_context"
    );
    Ok(context.installation_id)
}

// Hosted previews can restore the preceding SDK without altering a tracked project file.
// Its published CLI checks its own harness, while the current binary checks the bundled hashes.
fn preview_project(hosted: bool) -> Result<(crate::contract::Manifest, bool)> {
    if hosted
        && crate::bundle::verify_for_build(std::path::Path::new("."))? != crate::bundle::VERSION
    {
        app_cli::run(
            "/usr/local/bin/miy-preview-harness",
            &["--no-input", "app", "check", "--harness-only"],
        )?;
        return Ok((app_cli::manifest()?, true));
    }
    Ok((app_cli::check_project()?, false))
}

fn build_browser(previous_sdk: bool) -> Result<()> {
    if !previous_sdk {
        return app_cli::run("pnpm", &["build:preview"]);
    }
    // Let Vite resolve the updated HTTPS/UUID adapter at its original source path.
    // All app code, imports, styling, compiler configuration and dependency locks stay project-owned.
    use std::io::Write;
    let mut config = tempfile::Builder::new()
        .prefix("hosted-preview-")
        .suffix(".mjs")
        .tempfile_in(".miy")?;
    let entry = serde_json::to_string(include_str!(
        "../../../templates/rust-react/sdk/preview/main.tsx"
    ))?;
    writeln!(
        config,
        r#"import base from "../sdk/preview/vite.config.ts";
import {{ resolve }} from "node:path";
const entry = resolve("sdk/preview/main.tsx");
export default {{ ...base, plugins: [{{name:"miy-hosted-preview",enforce:"pre", load(id) {{
  if (id === entry) return {entry};
}} }}, ...base.plugins] }};"#
    )?;
    app_cli::run(
        "pnpm",
        &[
            "exec",
            "vite",
            "build",
            "--config",
            config.path().to_str().context("invalid_preview_path")?,
        ],
    )
}

// The server's build and image receipts belong to the committed checkout.
// Native preview needs neither. Docker copies only synthetic preview metadata
// from a temporary path, even if --no-wait build recovery runs concurrently.
fn docker_preview_context(
    root: &std::path::Path,
    app_id: &str,
    version: &str,
) -> Result<tempfile::TempDir> {
    crate::cli_guidance::safe_target(root, "dist/build.json")?;
    crate::cli_guidance::safe_target(root, "Dockerfile")?;
    let source = std::fs::read_to_string(root.join("Dockerfile"))?;
    const STEP: &str = "COPY dist/build.json /miy/build.json";
    ensure!(
        source.lines().filter(|line| *line == STEP).count() == 1
            && source.matches("dist/build.json").count() == 1,
        CliError::new(
            Category::Environment,
            "preview_dockerfile_mismatch",
            "The app Dockerfile is missing the managed preview metadata step. Check the project bundle."
        )
    );
    let context = tempfile::Builder::new()
        .prefix("miy-preview-")
        .tempdir_in(root.join("dist"))?;
    let folder = context
        .path()
        .file_name()
        .and_then(|s| s.to_str())
        .context("invalid_preview_path")?;
    // Dockerfile paths use forward slashes even on Windows.
    let copy = format!("COPY dist/{folder}/build.json /miy/build.json");
    crate::platform::write_private(
        &context.path().join("Dockerfile"),
        source.replace(STEP, &copy).as_bytes(),
    )?;
    let preview = json!({"appId":app_id,"version":version,"sourceCommit":"0000000000000000000000000000000000000000","bundleVersion":crate::bundle::VERSION,"preview":true});
    crate::platform::write_private(
        &context.path().join("build.json"),
        &serde_json::to_vec(&preview)?,
    )?;
    Ok(context)
}

async fn serve_preview(
    port: u16,
    no_open: bool,
    database: DatabaseMode,
    runtime: Runtime,
    mut shutdown: tokio::sync::watch::Receiver<Shutdown>,
) -> Result<()> {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|error| {
            let (category, code, message) = if error.kind() == std::io::ErrorKind::AddrInUse {
                (
                    Category::Conflict,
                    "preview_port_in_use",
                    "The requested local preview port is already in use.",
                )
            } else {
                (
                    Category::Environment,
                    "preview_listener_unavailable",
                    "The local preview listener could not be opened.",
                )
            };
            CliError::new(category, code, message).with_details(json!({"port":port}))
        })?;
    let port = listener.local_addr()?.port();
    let session = app_cli::session()?;
    if database == DatabaseMode::Server && runtime == Runtime::Docker {
        crate::development_client::validate_origin(&session.origin)?;
    }
    let user = app_cli::api(&session, "/api/v1/me", None).await?;
    let (m, previous_sdk) = preview_project(std::env::var_os("MIY_HOSTED_DEV_PORTAL").is_some())?;
    let target = crate::cli_app_instance::project(&session, &m.id).await?;
    if *shutdown.borrow() != Shutdown::Running {
        return Ok(());
    }
    let installation = startup_installation(
        &session,
        &target.app_id,
        user["id"].as_str().context("missing_preview_subject")?,
    )
    .await?;
    crate::cli_app_permissions::preview_notice(&session, &target, installation, &m).await;
    app_cli::run("pnpm", &["install", "--frozen-lockfile"])?;
    // The Dockerfile copies the packaged UI. Native preview serves the
    // standalone preview bundle; node-profile apps may also build a sidecar.
    if runtime == Runtime::Docker || m.runtime.profile == "rust-web-node-v1" {
        app_cli::run("pnpm", &["build"])?;
        crate::cli_error::validation(
            crate::bundle::ui(std::path::Path::new("dist/ui")),
            "ui_invalid",
        )?;
    }
    build_browser(previous_sdk)?;
    let project = prefix()?;
    let image = format!("miy-preview/{}:local", &project[12..]);
    let executable = if runtime == Runtime::Native {
        Some(crate::native_preview::build()?)
    } else {
        let app_id = format!("MIY_APP_ID={}", m.id);
        let context = docker_preview_context(std::path::Path::new("."), &m.id, &m.version)?;
        let dockerfile = context.path().join("Dockerfile");
        let mut build = vec![
            "build",
            "--file",
            dockerfile.to_str().context("invalid_preview_path")?,
        ];
        if m.runtime.profile == "rust-web-node-v1" {
            build.extend(["--target", "rust-web-node-v1"]);
        }
        build.extend([
            "--build-arg",
            &app_id,
            "--build-arg",
            "MIY_SOURCE_COMMIT=0000000000000000000000000000000000000000",
            "-t",
            &image,
            ".",
        ]);
        app_cli::run("docker", &build)?;
        None
    };
    if *shutdown.borrow() != Shutdown::Running {
        return Ok(());
    }
    if runtime == Runtime::Docker {
        remove_containers().await?;
        ensure_network(&project).await?;
    }
    let remote = if database == DatabaseMode::Server {
        Some(
            Remote::start(
                &session,
                &m,
                &target.app_id,
                &project,
                || *shutdown.borrow() != Shutdown::Running,
                runtime,
            )
            .await?,
        )
    } else {
        None
    };
    // The backend listener is reachable only on loopback or this project's own
    // Docker bridge gateway. No all-interface listener or browser credential is used.
    let gateway = if runtime == Runtime::Docker {
        Some(preview_bridge_address(&project).await?)
    } else {
        None
    };
    let (backend_listener, backend_reachable) = bind_backend(gateway).await?;
    if !backend_reachable {
        eprintln!(
            "{}",
            json!({"notice":"preview_platform_backend_unavailable","detail":"This Docker engine keeps its bridge gateway off the host (Docker Desktop or rootless). The preview runs, but backend platform directory/file calls are refused; use the default native runtime for them."})
        );
    }
    let backend_origin = format!("http://{}", backend_listener.local_addr()?);
    let serving = async {
        let (database_url, local_files) = if let Some(ref remote) = remote {
            (remote.database_url.clone(), None)
        } else {
            let scope = local_scope(
                &session.origin,
                target.app_instance_id,
                user["id"].as_str().context("missing_preview_subject")?,
            )?;
            let (database_url, local_files) = local_database(&project, &m, &scope).await?;
            (database_url, Some(local_files))
        };
        let mut native = if let Some(ref executable) = executable {
            Some(
                crate::native_preview::Backend::start(
                    executable,
                    &database_url,
                    installation,
                    &backend_origin,
                )
                .await?,
            )
        } else {
            None
        };
        let result = if let Some(ref backend) = native {
            Ok((
                backend.port,
                backend.secret.clone(),
                backend.installation,
                backend.release,
            ))
        } else {
            start_app(
                &project,
                &image,
                &database_url,
                installation,
                backend_reachable.then_some(backend_origin.as_str()),
            )
            .await
        };
        let (backend_port, secret, installation, release) = match result {
            Ok(v) => v,
            Err(e) => {
                if runtime == Runtime::Docker {
                    let _ = remove_containers().await;
                }
                return Err(e);
            }
        };
        if *shutdown.borrow() != Shutdown::Running {
            if let Some(backend) = native.as_mut() {
                backend.stop().await?;
            }
            return Ok(());
        }
        let hosted_session =
            std::env::var_os("MIY_HOSTED_DEV_PORTAL").and_then(|_| remote.as_ref().map(|r| r.id));
        let origin = match hosted_session {
            Some(id) => hosted_origin(&std::env::var("MIY_HOSTED_DEV_PORTAL")?, id)
                .context("invalid_hosted_preview_origin")?,
            None => format!("http://127.0.0.1:{port}"),
        };
        let state = Arc::new(Preview {
            session,
            manifest: m.clone(),
            app_id: target.app_id.clone(),
            app_instance_id: target.app_instance_id,
            sessions: Arc::default(),
            local_files,
            installation,
            release,
            port: backend_port,
            secret,
            origin: origin.clone(),
            hosted_session,
            cookie_name: if hosted_session.is_some() {
                "__Host-miy_preview".into()
            } else {
                format!("miy_preview_{port}")
            },
            backend_origin,
        });
        let url = format!("{origin}/");
        app_cli::save(
            ".miy/preview.json",
            &json!({"url":url,"appId":target.app_id,"appKey":m.id,"appInstanceId":target.app_instance_id,"port":port,"runtime":runtime,"backendPort":backend_port,"fileStorage":if remote.is_some() { "server-dev" } else { "local-only" },"databaseId":remote.as_ref().map(|r|r.database_id)}),
        )?;
        eprintln!(
            "{}",
            json!({"url":url,"appId":target.app_id,"appKey":m.id,"appInstanceId":target.app_instance_id,"hostedSessionId":hosted_session,"runtime":runtime,"database":if remote.is_some() { "server-dev" } else { "local-only" },"fileStorage":if remote.is_some() { "server-dev" } else { "local-only" },"platformEnvironment":"dev","databaseId":remote.as_ref().map(|r|r.database_id),"schemaFingerprint":remote.as_ref().map(|r|r.schema_fingerprint.as_str())})
        );
        let app = browser_router(state.clone(), std::path::Path::new("dist/preview"));
        let backend_app = backend_router(state);
        let mut backend_shutdown = shutdown.clone();
        let backend_server = axum::serve(backend_listener, backend_app)
            .with_graceful_shutdown(async move {
                let _ = backend_shutdown
                    .wait_for(|reason| *reason != Shutdown::Running)
                    .await;
            })
            .into_future();
        if !no_open {
            let url = url.clone();
            tokio::task::spawn_blocking(move || crate::platform::open_browser(&url));
        }
        let server = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown
                    .wait_for(|reason| *reason != Shutdown::Running)
                    .await;
            })
            .into_future();
        let servers = async {
            tokio::try_join!(server, backend_server)
                .map(|_| ())
                .map_err(anyhow::Error::from)
        };
        let result = if let Some(ref mut backend) = native {
            tokio::select! { result = servers => result, result = backend.exited() => result }
        } else {
            servers.await
        };
        if let Some(ref mut backend) = native {
            backend.stop().await?;
        }
        result?;
        Ok::<(), anyhow::Error>(())
    };
    if let Some(ref remote) = remote {
        tokio::select! {
            result = serving => result?,
            result = remote.maintain() => result?,
        }
    } else {
        serving.await?;
    }
    Ok(())
}

fn backend_router(state: Arc<Preview>) -> Router {
    let backend_routes = Router::new()
        .route(
            "/connections/{target}/api/{*path}",
            axum::routing::any(connection),
        )
        .route("/platform/directory", axum::routing::get(directory))
        .route("/platform/files", axum::routing::any(platform_files_root))
        .route(
            "/platform/files/{*path}",
            axum::routing::any(platform_files),
        )
        .route(
            "/platform/notifications",
            axum::routing::post(preview_notify),
        )
        .route(
            "/platform/notifications/retract",
            axum::routing::post(preview_retract),
        )
        .route(
            "/platform/notifications/read",
            axum::routing::post(preview_mark_read),
        )
        .route(
            "/platform/notifications/by-request/{request}",
            axum::routing::get(preview_notification_by_request),
        )
        .layer(middleware::from_fn_with_state(state.clone(), backend_guard));
    Router::new()
        .nest(
            &format!("/api/v1/installations/{}", state.installation),
            backend_routes,
        )
        .with_state(state)
}

fn browser_router(state: Arc<Preview>, dist: &std::path::Path) -> Router {
    Router::new()
        .route("/__miy/context", axum::routing::get(context))
        .route("/__miy/api/{*path}", axum::routing::any(backend))
        .route("/__miy/files/{*path}", axum::routing::any(files))
        .route("/__miy/platform/directory", axum::routing::get(directory))
        .route("/__miy/live", axum::routing::get(preview_live))
        .fallback_service(ServeDir::new(dist).fallback(ServeFile::new(dist.join("index.html"))))
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

async fn ensure_network(project: &str) -> Result<()> {
    if empty_bridge(project).await?.is_none() {
        runtime::create_bridge(project, &format!("org.miy.preview={project}"))
            .await.map_err(|_| CliError::new(
                Category::Environment,
                "preview_network_unavailable",
                "Docker could not allocate an isolated preview network. Check Docker and address pools. Server database previews can also use the native runtime.",
            ))?;
    }
    Ok(())
}

/// Whether `address` is assigned to this host. A successful bind cannot tell:
/// with `net.ipv4.ip_nonlocal_bind=1` the kernel accepts any address, and the
/// listener would then sit on an address no container can reach. Connecting a
/// UDP socket sends nothing; the kernel only chooses the source address, and for
/// one of its own addresses that source is the address itself.
fn host_address(address: std::net::Ipv4Addr) -> bool {
    std::net::UdpSocket::bind((std::net::Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| {
            socket.connect((address, 9))?;
            socket.local_addr()
        })
        .is_ok_and(|local| local.ip() == address)
}

/// Bind the private backend listener. A native backend uses loopback. A
/// container reaches the host through its bridge gateway, which is a host
/// address only with a native Linux engine. Docker Desktop and rootless engines
/// keep it inside their own network: the listener then stays on loopback and
/// the result is `false`, so the preview starts without backend platform calls
/// instead of failing outright.
async fn bind_backend(
    gateway: Option<std::net::Ipv4Addr>,
) -> Result<(tokio::net::TcpListener, bool)> {
    if let Some(address) = gateway.filter(|address| host_address(*address)) {
        match tokio::net::TcpListener::bind((address, 0)).await {
            Ok(listener) => return Ok((listener, true)),
            Err(error) if error.kind() == std::io::ErrorKind::AddrNotAvailable => {}
            Err(error) => return Err(error).context("preview_backend_listener_unavailable"),
        }
    }
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .context("preview_backend_listener_unavailable")?;
    Ok((listener, gateway.is_none()))
}

async fn preview_bridge_address(project: &str) -> Result<std::net::Ipv4Addr> {
    let network: Value =
        serde_json::from_str(&runtime::docker(&["network", "inspect", project]).await?)?;
    ensure!(
        network[0]["Labels"]["org.miy.preview"] == project,
        "unmanaged_preview_network"
    );
    let address = network[0]["IPAM"]["Config"]
        .as_array()
        .and_then(|values| {
            values
                .iter()
                .filter_map(|value| {
                    value["Gateway"]
                        .as_str()?
                        .parse::<std::net::Ipv4Addr>()
                        .ok()
                })
                .find(std::net::Ipv4Addr::is_private)
        })
        .context("preview_bridge_gateway_unavailable")?;
    Ok(address)
}

fn local_scope(origin: &str, instance: Uuid, user: &str) -> Result<String> {
    ensure!(
        !instance.is_nil() && !user.is_empty() && !origin.is_empty(),
        "invalid_local_db_scope"
    );
    Ok(contract::hash(serde_json::to_vec(&(
        origin, instance, user,
    ))?))
}

async fn local_database(
    project: &str,
    m: &contract::Manifest,
    scope: &str,
) -> Result<(String, sqlx::PgPool)> {
    // Legacy volumes were named only after the checkout directory. Never
    // mount one under a different account, server or application instance.
    let volume = format!("{project}-{}-data", &scope[..32]);
    let path = PathBuf::from(format!(".miy/local-db-{}.json", &scope[..32]));
    crate::platform::reject_reparse(&path)?;
    if !path.exists() && PathBuf::from(".miy/local-db.json").exists() {
        eprintln!(
            "Starting an isolated local database and file store. The older, unscoped local volume is retained separately."
        );
    }
    let exists = runtime::docker(&[
        "volume",
        "ls",
        "--filter",
        &format!("name=^{volume}$"),
        "--quiet",
    ])
    .await?;
    if !exists.is_empty() {
        ensure!(
            exists == volume && path.is_file(),
            CliError::new(
                Category::Conflict,
                "local_database_credentials_missing",
                "The isolated database volume exists but its project configuration is missing. Restore the original private local database configuration."
            )
        );
    }
    let cfg: Value = if path.exists() {
        serde_json::from_slice(&std::fs::read(path)?)?
    } else {
        let v = json!({"admin":auth::random(),"migration":auth::random(),"runtime":auth::random(),"files":auth::random(),"scope":scope});
        app_cli::save(path.to_str().context("invalid_path")?, &v)?;
        v
    };
    ensure!(
        cfg["scope"] == scope
            && ["admin", "migration", "runtime", "files"]
                .iter()
                .all(|key| cfg[*key].as_str().is_some_and(|v| v.len() == 43
                    && v.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'))),
        "invalid_local_db_config"
    );
    if exists.is_empty() {
        runtime::docker(&[
            "volume",
            "create",
            "--driver",
            "local",
            "--label",
            &format!("org.miy.preview={project}"),
            "--label",
            &format!("org.miy.local-scope={scope}"),
            &volume,
        ])
        .await?;
    }
    let identity=runtime::docker(&["volume","inspect","--format",
        r#"{{.Driver}}|{{len .Options}}|{{index .Labels "org.miy.preview"}}|{{index .Labels "org.miy.local-scope"}}"#, &volume]).await?;
    ensure!(
        identity == format!("local|0|{project}|{scope}"),
        CliError::new(
            Category::Conflict,
            "local_database_ownership_mismatch",
            "The database volume is not owned by this project and account."
        )
    );
    let env = std::env::current_dir()?.join(".miy/preview-db.env");
    private_env(
        &env,
        &format!(
            "POSTGRES_PASSWORD={}\n",
            cfg["admin"].as_str().context("invalid_local_db_config")?
        ),
    )?;
    let db = format!("{project}-db");
    let created = runtime::docker(&[
        "run",
        "-d",
        "--name",
        &db,
        "--label",
        &format!("org.miy.preview={project}"),
        "--network",
        project,
        "--network-alias",
        "postgres",
        "--publish",
        "127.0.0.1::5432",
        "--env-file",
        env.to_str().unwrap(),
        "--volume",
        &format!("{volume}:/var/lib/postgresql"),
        "postgres:18.3@sha256:7e32e9833a6fb1c92c32552794cb6ed569d51b445a54907d35fc112ef39684db",
    ])
    .await;
    let _ = std::fs::remove_file(env);
    created?;
    let meta = runtime::inspect(&db).await?;
    let db_port = meta["NetworkSettings"]["Ports"]["5432/tcp"][0]["HostPort"]
        .as_str()
        .context("missing_preview_db_port")?;
    let base = format!(
        "postgres://postgres:{}@127.0.0.1:{db_port}/postgres",
        cfg["admin"].as_str().unwrap()
    );
    let mut conn = None;
    for _ in 0..60 {
        if let Ok(c) = sqlx::PgConnection::connect(&base).await {
            conn = Some(c);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    let mut conn = conn.context("local_database_not_ready")?;
    for (role, secret) in [
        ("miy_local_owner", None),
        ("miy_local_migration", cfg["migration"].as_str()),
        ("miy_local_runtime", cfg["runtime"].as_str()),
        ("miy_local_files", cfg["files"].as_str()),
    ] {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_roles WHERE rolname=$1)")
                .bind(role)
                .fetch_one(&mut conn)
                .await?;
        if !exists {
            let suffix = if let Some(p) = secret {
                ensure!(
                    p.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
                    "invalid_local_secret"
                );
                format!("LOGIN PASSWORD '{p}'")
            } else {
                "NOLOGIN".into()
            };
            conn.execute(
                format!(
                    "CREATE ROLE {role} {suffix} NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION"
                )
                .as_str(),
            )
            .await?;
        }
    }
    conn.execute("GRANT miy_local_owner TO miy_local_migration; REVOKE ALL ON DATABASE postgres FROM PUBLIC; GRANT CONNECT ON DATABASE postgres TO miy_local_migration,miy_local_runtime; REVOKE ALL ON SCHEMA public FROM PUBLIC; CREATE SCHEMA IF NOT EXISTS app AUTHORIZATION miy_local_owner; GRANT USAGE ON SCHEMA app TO miy_local_runtime; ALTER DEFAULT PRIVILEGES FOR ROLE miy_local_owner IN SCHEMA app GRANT SELECT,INSERT,UPDATE,DELETE ON TABLES TO miy_local_runtime; ALTER DEFAULT PRIVILEGES FOR ROLE miy_local_owner IN SCHEMA app GRANT USAGE,SELECT ON SEQUENCES TO miy_local_runtime; ALTER ROLE miy_local_runtime IN DATABASE postgres SET search_path=app; ALTER ROLE miy_local_migration IN DATABASE postgres SET search_path=app;").await?;
    conn.execute("GRANT CONNECT ON DATABASE postgres TO miy_local_files;
        CREATE SCHEMA IF NOT EXISTS miy_files AUTHORIZATION miy_local_files;
        REVOKE ALL ON SCHEMA miy_files FROM PUBLIC, miy_local_owner, miy_local_migration, miy_local_runtime;
        ALTER ROLE miy_local_files IN DATABASE postgres SET search_path=pg_catalog,miy_files;").await?;
    let files = local_files::open(&format!(
        "postgres://miy_local_files:{}@127.0.0.1:{db_port}/postgres",
        cfg["files"].as_str().context("invalid_local_db_config")?
    ))
    .await?;
    let migration_url = format!(
        "postgres://miy_local_migration:{}@127.0.0.1:{db_port}/postgres",
        cfg["migration"].as_str().unwrap()
    );
    let mut migrator = sqlx::PgConnection::connect(&migration_url).await?;
    migrator.execute("SET ROLE miy_local_owner").await?;
    sqlx::migrate::Migrator::new(std::path::Path::new(&m.migrations.directory))
        .await?
        .run(&mut migrator)
        .await?;
    migrator
        .execute("REVOKE ALL ON app._sqlx_migrations FROM miy_local_runtime")
        .await?;
    Ok((
        format!(
            "postgres://miy_local_runtime:{}@postgres:5432/postgres",
            cfg["runtime"].as_str().unwrap()
        ),
        files,
    ))
}

async fn start_app(
    project: &str,
    image: &str,
    database_url: &str,
    installation: Uuid,
    platform: Option<&str>,
) -> Result<(i32, String, Uuid, Uuid)> {
    let secret = auth::random();
    let release = Uuid::new_v4();
    let env = std::env::current_dir()?.join(".miy/preview-app.env");
    // Without a reachable backend listener the SDK reports that platform calls
    // are unavailable instead of waiting on an address inside the container.
    let platform = platform
        .map(|origin| format!("MIY_CORE_ORIGIN={origin}\nMIY_CORE_ALLOW_HTTP=1\n"))
        .unwrap_or_default();
    private_env(
        &env,
        &format!(
            "DATABASE_URL={database_url}\nMIY_GATEWAY_SECRET={secret}\nMIY_INSTALLATION_ID={installation}\nMIY_RELEASE_ID={release}\n{platform}"
        ),
    )?;
    let name = format!("{project}-app");
    let created = runtime::docker(&[
        "run",
        "-d",
        "--name",
        &name,
        "--label",
        &format!("org.miy.preview={project}"),
        "--network",
        project,
        "--publish",
        "127.0.0.1::8080",
        "--env-file",
        env.to_str().unwrap(),
        "--user",
        "10001:10001",
        "--read-only",
        "--tmpfs",
        "/tmp:rw,noexec,nosuid,size=16m",
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--memory",
        "256m",
        "--cpus",
        "1",
        "--pids-limit",
        "128",
        image,
    ])
    .await;
    let _ = std::fs::remove_file(env);
    created?;
    let meta = runtime::inspect(&name).await?;
    let port: i32 = meta["NetworkSettings"]["Ports"]["8080/tcp"][0]["HostPort"]
        .as_str()
        .context("missing_preview_port")?
        .parse()?;
    runtime::healthy(port, release).await?;
    Ok((port, secret, installation, release))
}
fn private_env(path: &std::path::Path, value: &str) -> Result<()> {
    crate::platform::write_private(path, value.as_bytes())
}
async fn guard(State(s): State<Arc<Preview>>, req: Request, next: Next) -> Response {
    browser::handle(s, req, next)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
fn backend_actor(s: &Preview, req: &Request) -> Option<Browser> {
    let headers = req.headers();
    if headers.contains_key(header::ORIGIN)
        || headers.contains_key(header::COOKIE)
        || headers.get(header::HOST)?.to_str().ok()? != s.backend_origin.strip_prefix("http://")?
        || headers.get("x-miy-release")?.to_str().ok()? != s.release.to_string()
    {
        return None;
    }
    s.sessions.backend(
        headers
            .get(header::AUTHORIZATION)?
            .to_str()
            .ok()?
            .strip_prefix("Bearer ")?,
    )
}
async fn backend_guard(State(s): State<Arc<Preview>>, mut req: Request, next: Next) -> Response {
    let Some(actor) = backend_actor(&s, &req) else {
        return ApiError::forbidden().into_response();
    };
    if let Err(e) = actor.user(&s).await {
        return e.into_response();
    }
    req.extensions_mut().insert(actor);
    let mut response = next.run(req).await;
    crate::file_transfer::secure_headers(response.headers_mut());
    response
}

async fn context(
    State(s): State<Arc<Preview>>,
    Extension(browser): Extension<Browser>,
    Extension(user): Extension<VerifiedUser>,
) -> Json<Value> {
    Json(
        json!({"appId":s.app_id,"appKey":s.manifest.id,"appInstanceId":s.app_instance_id,"basePath":s.base_path(),"installationId":s.installation,"releaseId":s.release,"user":user.0,"csrf":browser.csrf}),
    )
}

fn signed(s: &Preview, browser: &Browser, user: &Value) -> ApiResult<String> {
    auth::sign_identity(
        user["id"].as_str().ok_or_else(ApiError::unauthorized)?,
        false,
        s.installation,
        s.release,
        &s.secret,
        s.sessions.continuation(browser)?,
        user["appOwner"] == true,
    )
}
fn identity_for(s: &Preview, req: &Request) -> ApiResult<String> {
    signed(
        s,
        req.extensions()
            .get::<Browser>()
            .ok_or_else(ApiError::unauthorized)?,
        &req.extensions()
            .get::<VerifiedUser>()
            .ok_or_else(ApiError::unauthorized)?
            .0,
    )
}
async fn directory(State(s): State<Arc<Preview>>, req: Request) -> ApiResult<Response> {
    if !s
        .manifest
        .requested_permissions
        .contains(&"platform:directory:read".into())
    {
        return Err(ApiError::forbidden());
    }
    forward(
        &s,
        &format!(
            "{}/api/v1/preview/apps/{}/platform/directory",
            s.session.origin, s.app_id
        ),
        req,
        None,
    )
    .await
}
async fn backend(
    State(s): State<Arc<Preview>>,
    Path(path): Path<String>,
    req: Request,
) -> ApiResult<Response> {
    let token = identity_for(&s, &req)?;
    forward(
        &s,
        &format!("http://127.0.0.1:{}/api/{path}", s.port),
        req,
        Some(token),
    )
    .await
}
/// The same portal session is rechecked while this socket stays open.
async fn preview_live(
    State(s): State<Arc<Preview>>,
    Extension(browser): Extension<Browser>,
    Extension(user): Extension<VerifiedUser>,
    headers: axum::http::HeaderMap,
    upgrade: axum::extract::ws::WebSocketUpgrade,
) -> Response {
    if headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) != Some(s.origin.as_str()) {
        return ApiError::forbidden().into_response();
    }
    upgrade
        .max_message_size(crate::live::MAX_MESSAGE_BYTES)
        .max_frame_size(crate::live::MAX_MESSAGE_BYTES)
        .on_upgrade(move |mut socket| async move {
            use crate::live::{close, close_with};
            let identity = match signed(&s, &browser, &user.0) {
                Ok(token) => token,
                Err(_) => {
                    close_with(&mut socket, close::SESSION_ENDED, "session_ended").await;
                    return;
                }
            };
            let upstream = async {
                use tokio_tungstenite::tungstenite::client::IntoClientRequest;
                let mut request = format!("ws://127.0.0.1:{}/api/live", s.port)
                    .into_client_request()
                    .ok()?;
                request
                    .headers_mut()
                    .insert("x-miy-identity", identity.parse().ok()?);
                tokio_tungstenite::connect_async(request)
                    .await
                    .ok()
                    .map(|(stream, _)| stream)
            };
            let Some(upstream) = upstream.await else {
                close_with(&mut socket, close::APP_UNAVAILABLE, "app_unavailable").await;
                return;
            };
            if socket
                .send(axum::extract::ws::Message::Text(
                    r#"{"type":"miy.ready"}"#.into(),
                ))
                .await
                .is_err()
            {
                return;
            }
            let state = s.clone();
            crate::live::relay(socket, upstream, move || {
                let state = state.clone();
                let browser = browser.clone();
                async move {
                    browser
                        .user(&state)
                        .await
                        .map(|_| ())
                        .map_err(|_| crate::live::Ended::Session)
                }
            })
            .await;
        })
}

/// Browser file bytes go only to the owning app; that backend checks the
/// current resource/file ACL before using the process-only Storage capability.
async fn files(
    State(s): State<Arc<Preview>>,
    Path(path): Path<String>,
    req: Request,
) -> ApiResult<Response> {
    let token = identity_for(&s, &req)?;
    let url = file_url(
        &format!("http://127.0.0.1:{}", s.port),
        &["api", "files"],
        &path,
        req.uri().query(),
    )?;
    file_forward(&s, url, req, Some(token)).await
}

fn file_url(
    origin: &str,
    prefix: &[&str],
    path: &str,
    query: Option<&str>,
) -> ApiResult<reqwest::Url> {
    if path.contains('\\')
        || path.split('/').any(|part| matches!(part, "." | ".."))
        || path.chars().any(char::is_control)
    {
        return Err(ApiError::bad("invalid_file_api_path"));
    }
    let mut url = reqwest::Url::parse(origin)?;
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| ApiError::bad("invalid_file_api_path"))?;
        segments.clear();
        for segment in prefix {
            segments.push(segment);
        }
        if !path.is_empty() {
            for segment in path.split('/') {
                segments.push(segment);
            }
        }
    }
    url.set_query(query);
    Ok(url)
}

/// Local preview has no inbox: notification calls are checked like the
/// platform checks them and answered as delivered to nobody, with a notice on
/// stderr, so the app's own code path still runs.
fn preview_notifications_allowed(s: &Preview) -> ApiResult<()> {
    if s.manifest
        .requested_permissions
        .iter()
        .any(|permission| permission == "platform:notifications:write")
    {
        Ok(())
    } else {
        Err(ApiError::forbidden())
    }
}
async fn preview_notify(
    State(s): State<Arc<Preview>>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    preview_notifications_allowed(&s)?;
    let request = body["requestId"]
        .as_str()
        .and_then(|value| uuid::Uuid::parse_str(value).ok())
        .ok_or_else(|| ApiError::bad("invalid_notification"))?;
    let recipients = body["recipients"].as_array().map_or(0, Vec::len);
    if recipients == 0 || recipients > 500 {
        return Err(ApiError::bad("invalid_notification"));
    }
    eprintln!(
        "{}",
        json!({"preview":"notification_not_delivered","requestId":request,"kind":body["kind"],"groupKey":body["groupKey"],"recipients":recipients})
    );
    Ok(Json(json!({"requestId":request,"accepted":0})))
}
async fn preview_retract(
    State(s): State<Arc<Preview>>,
    Json(_): Json<Value>,
) -> ApiResult<Json<Value>> {
    preview_notifications_allowed(&s)?;
    Ok(Json(json!({"retracted":0})))
}
async fn preview_mark_read(
    State(s): State<Arc<Preview>>,
    Json(_): Json<Value>,
) -> ApiResult<axum::http::StatusCode> {
    preview_notifications_allowed(&s)?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
async fn preview_notification_by_request(
    State(s): State<Arc<Preview>>,
    Path(request): Path<uuid::Uuid>,
) -> ApiResult<Json<Value>> {
    preview_notifications_allowed(&s)?;
    Ok(Json(json!({"requestId":request,"accepted":0})))
}

async fn platform_files_root(
    State(s): State<Arc<Preview>>,
    request: Request,
) -> ApiResult<Response> {
    platform_files_request(&s, "", request).await
}
async fn platform_files(
    State(s): State<Arc<Preview>>,
    Path(path): Path<String>,
    request: Request,
) -> ApiResult<Response> {
    platform_files_request(&s, &path, request).await
}
/// `path` is what follows `/platform/files/`. Core's own Storage route list
/// decides, so the local proxy cannot drift from it.
fn platform_file_method(path: &str, method: &axum::http::Method) -> bool {
    let suffix = if path.is_empty() {
        "platform/files".to_owned()
    } else {
        format!("platform/files/{path}")
    };
    crate::storage_contract::allowed_route(&suffix, method)
}
async fn platform_files_request(s: &Preview, path: &str, request: Request) -> ApiResult<Response> {
    if !platform_file_method(path, request.method()) || request.uri().query().is_some() {
        return Err(ApiError::bad("invalid_file_api_path"));
    }
    let access = if request.method() == axum::http::Method::GET {
        "read"
    } else {
        "write"
    };
    if !s
        .manifest
        .requested_permissions
        .contains(&format!("platform:files:{access}"))
    {
        return Err(ApiError::forbidden());
    }
    if let Some(pool) = &s.local_files {
        return local_files::handle(s, pool, path, request).await;
    }
    let url = file_url(
        &s.session.origin,
        &[
            "api", "v1", "preview", "apps", &s.app_id, "platform", "files",
        ],
        path,
        None,
    )?;
    file_forward(s, url, request, None).await
}
async fn file_forward(
    s: &Preview,
    url: reqwest::Url,
    request: Request,
    token: Option<String>,
) -> ApiResult<Response> {
    let slot = if token.is_some() {
        crate::file_transfer::acquire()?
    } else {
        crate::file_transfer::acquire_backend()?
    };
    crate::file_transfer::check_length(request.headers())?;
    let (parts, body) = request.into_parts();
    let client = if token.is_some() {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(std::time::Duration::from_secs(
                crate::storage_contract::TRANSFER_SECONDS,
            ))
            .build()
            .map_err(|_| ApiError::unavailable("preview_upstream_failed"))?
    } else {
        crate::cli_client::client(
            s.session.ca_file.as_deref(),
            crate::storage_contract::TRANSFER_SECONDS,
        )?
    };
    let mut target = client
        .request(parts.method.clone(), url)
        .body(crate::file_transfer::request_body(body));
    for name in [header::CONTENT_TYPE, header::CONTENT_LENGTH] {
        if let Some(value) = parts.headers.get(&name) {
            target = target.header(name, value);
        }
    }
    // Only the private SDK-to-storage hop accepts Content-Range for parts.
    if token.is_none()
        && parts.method == axum::http::Method::PUT
        && parts.uri.path().ends_with("/parts")
    {
        crate::storage_contract::content_range(&parts.headers)?;
        target = target.header(header::CONTENT_RANGE, &parts.headers[header::CONTENT_RANGE]);
    }
    target = if let Some(token) = token {
        target.header("x-miy-identity", token)
    } else {
        parts
            .extensions
            .get::<Browser>()
            .ok_or_else(ApiError::unauthorized)?
            .authenticate(s, target)
    };
    let upstream = target
        .send()
        .await
        .map_err(|_| ApiError::unavailable("preview_upstream_failed"))?;
    crate::file_transfer::response(upstream, slot)
}

async fn connection(
    State(s): State<Arc<Preview>>,
    Path((target, path)): Path<(String, String)>,
    req: Request,
) -> ApiResult<Response> {
    let route = format!("/{path}");
    if req.uri().path() != format!("/connections/{target}/api{route}")
        || crate::shared_route::route(&route, req.method().as_str()).is_none()
    {
        return Err(ApiError::forbidden());
    }
    let access = if *req.method() == axum::http::Method::GET {
        "read"
    } else {
        "write"
    };
    if !contract::valid_id(&target)
        || !s
            .manifest
            .requested_permissions
            .contains(&format!("app:{target}:{access}"))
    {
        return Err(ApiError::forbidden());
    }
    forward(
        &s,
        &format!(
            "{}/api/v1/preview/apps/{}/connections/{target}/api/{path}",
            s.session.origin, s.app_id
        ),
        req,
        None,
    )
    .await
}
async fn forward(
    s: &Preview,
    url: &str,
    req: Request,
    identity: Option<String>,
) -> ApiResult<Response> {
    if req.uri().path().contains('\\') || req.uri().path().split('/').any(|v| v == ".." || v == ".")
    {
        return Err(ApiError::bad("invalid_api_path"));
    }
    let url = format!(
        "{}{}",
        url,
        req.uri()
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default()
    );
    let method = req.method().clone();
    let content_type = req.headers().get(header::CONTENT_TYPE).cloned();
    let browser = req.extensions().get::<Browser>().cloned();
    let bytes = to_bytes(req.into_body(), 4 * 1024 * 1024)
        .await
        .map_err(|_| ApiError::bad("request_too_large"))?;
    let client = if identity.is_some() {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|_| ApiError::unavailable("preview_upstream_failed"))?
    } else {
        crate::cli_client::client(s.session.ca_file.as_deref(), 20)?
    };
    let mut request = client.request(method, url).body(bytes);
    if let Some(ct) = content_type {
        request = request.header(header::CONTENT_TYPE, ct)
    }
    request = if let Some(token) = identity {
        request.header("x-miy-identity", token)
    } else {
        browser
            .ok_or_else(ApiError::unauthorized)?
            .authenticate(s, request)
    };
    let response = request
        .send()
        .await
        .map_err(|_| ApiError::unavailable("preview_upstream_failed"))?;
    let status = response.status();
    let ct = response.headers().get(header::CONTENT_TYPE).cloned();
    let body = crate::app_response::read(response, "preview").await?;
    Ok(crate::app_response::api(status, ct, body))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::future::{pending, ready};

    #[test]
    fn hosted_preview_uses_the_configured_site_domain() {
        let session = Uuid::nil();
        let expected = format!("https://preview-{}.example.org", session.simple());
        assert_eq!(
            hosted_origin_for_domain("https://dev2.example.org", Some("example.org"), session),
            Some(expected.clone())
        );
        assert_eq!(
            hosted_origin_for_domain("https://dev.example.org/", None, session),
            Some(expected)
        );
        for (portal, domain) in [
            ("https://dev2.example.org", None),
            ("https://dev2.example.org", Some("other.org")),
            ("https://dev2.example.org", Some("")),
            ("https://dev2.example.org", Some("EXAMPLE.ORG")),
            ("https://dev2.example.org:443", Some("example.org")),
            ("https://dev2.example.org/path", Some("example.org")),
            ("https://user@dev2.example.org", Some("example.org")),
            ("http://dev2.example.org", Some("example.org")),
            ("https://dev2-.example.org", Some("example.org")),
            ("https://dev2.-example.org", Some("-example.org")),
            ("https://dev.example.org.", None),
        ] {
            assert_eq!(hosted_origin_for_domain(portal, domain, session), None);
        }
    }

    #[test]
    #[ignore = "requires the published previous CLI and pnpm"]
    fn hosted_previous_sdk_build() -> Result<()> {
        let cli =
            std::env::var_os("MIY_HOSTED_TEST_PINNED_CLI").context("previous_cli_required")?;
        let expected = std::env::var("MIY_HOSTED_TEST_BUNDLE").unwrap_or_else(|_| "0.17.1".into());
        ensure!(
            expected != crate::bundle::VERSION,
            "previous_bundle_required"
        );
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("project");
        let config = temp.path().join("config");
        let old_cwd = std::env::current_dir()?;
        let status = std::process::Command::new(cli)
            .env("MIY_CONFIG_DIR", config)
            .args(["--no-input", "app", "init"])
            .arg(&root)
            .args([
                "--id",
                "preview-test",
                "--name",
                "Preview Test",
                "--url",
                "https://portal.example.test",
            ])
            .status()?;
        ensure!(status.success(), "previous_project_init_failed");
        ensure!(crate::bundle::verify_for_build(&root)? == expected);
        // Supply the same registry files that room preparation component sync installs.
        let pins: Value =
            serde_json::from_slice(&std::fs::read(root.join("miy.components.json"))?)?;
        let registry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../registry/components/ui")
            .join(pins["defaults"]["ui"].as_str().context("missing_ui_pin")?);
        let component: Value =
            serde_json::from_slice(&std::fs::read(registry.join("component.json"))?)?;
        for file in component["files"]
            .as_array()
            .context("missing_component_files")?
        {
            let file = file.as_str().context("invalid_component_file")?;
            let target = root.join("platform-components/ui").join(file);
            std::fs::create_dir_all(target.parent().unwrap())?;
            std::fs::copy(registry.join(file), target)?;
        }
        std::env::set_current_dir(&root)?;
        let result = (|| {
            std::fs::create_dir_all(".miy")?;
            app_cli::run(
                "pnpm",
                &["install", "--prefer-offline", "--frozen-lockfile"],
            )?;
            build_browser(true)?;
            ensure!(root.join("dist/preview/index.html").is_file());
            ensure!(crate::bundle::verify_for_build(&root)? == expected);
            Ok(())
        })();
        std::env::set_current_dir(old_cwd)?;
        result
    }

    #[cfg(feature = "server")]
    pub(crate) async fn browser_acceptance(
        core: &crate::State,
        cli: &Session,
        manifest: &contract::Manifest,
        installation: Uuid,
    ) -> Result<()> {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let gateway = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let private = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let origin = format!("http://{}", gateway.local_addr()?);
        let mut s = test_preview();
        s.session = cli.clone();
        s.installation = installation;
        s.manifest = manifest.clone();
        s.app_id = manifest.id.clone();
        s.app_instance_id = sqlx::query_scalar("SELECT app_instance_id FROM apps WHERE id=$1")
            .bind(&s.app_id)
            .fetch_one(&core.pool)
            .await?;
        s.manifest
            .requested_permissions
            .push("platform:directory:read".into());
        s.port = i32::from(socket.local_addr()?.port());
        s.origin = origin.clone();
        s.backend_origin = format!("http://{}", private.local_addr()?);
        let s = Arc::new(s);
        let business=Router::new().route("/api/who",axum::routing::get(|State(s):State<Arc<Preview>>,headers:axum::http::HeaderMap| async move {
            let mut validation=jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
            validation.set_audience(&["miy-app"]);
            validation.set_issuer(&["miy"]);
            let token=headers["x-miy-identity"].to_str().unwrap();
            let user=jsonwebtoken::decode::<Value>(token,&jsonwebtoken::DecodingKey::from_secret(s.secret.as_bytes()),&validation).unwrap().claims;
            assert_eq!(user["installation_id"],s.installation.to_string());
            let response=reqwest::Client::new().get(format!("{}/api/v1/installations/{}/platform/directory",s.backend_origin,s.installation))
                .bearer_auth(user["delegation_token"].as_str().unwrap()).header("x-miy-release",user["release_id"].as_str().unwrap())
                .send().await.unwrap();
            assert!(response.status().is_success(),"backend directory {}",response.status());
            let page:Value=response.json().await.unwrap();
            Json(json!({"id":user["sub"],"admin":user["admin"],"directoryUser":page["subjectId"]}))
        })).with_state(s.clone());
        let dist = tempfile::tempdir()?;
        std::fs::write(
            dist.path().join("index.html"),
            "<!doctype html><title>Local preview test</title>",
        )?;
        let browser = browser_router(s.clone(), dist.path());
        let backend = backend_router(s.clone());
        let servers = [
            tokio::spawn(async move { axum::serve(socket, business).await }),
            tokio::spawn(async move { axum::serve(private, backend).await }),
            tokio::spawn(async move { axum::serve(gateway, browser).await }),
        ];
        let test = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts/check-preview-browser.mjs");
        let status = tokio::process::Command::new("node")
            .arg(test)
            .arg(origin)
            .arg(&core.auth.dev_portal_origin)
            .status()
            .await?;
        for server in servers {
            server.abort();
        }
        ensure!(status.success(), "preview browser acceptance failed");
        Ok(())
    }

    #[test]
    fn docker_preview_is_independent_of_deployable_build_receipts() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path();
        std::fs::create_dir(path.join("dist"))?;
        let recipe = include_str!("../../../templates/rust-react/Dockerfile");
        std::fs::write(path.join("Dockerfile"), recipe)?;
        for present in [false, true] {
            if present {
                std::fs::write(path.join("dist/build.json"), "server metadata")?;
                std::fs::write(path.join("dist/image.json"), "server receipt")?;
            }
            let context = docker_preview_context(path, "sample", "1.0.1")?;
            let tmp = context.path().to_path_buf();
            let metadata: Value = serde_json::from_slice(&std::fs::read(tmp.join("build.json"))?)?;
            assert_eq!(metadata["sourceCommit"], "0".repeat(40));
            assert_eq!(metadata["preview"], true);
            assert!(metadata.get("imageId").is_none());
            let generated = std::fs::read_to_string(tmp.join("Dockerfile"))?;
            assert!(!generated.contains("dist/build.json"));
            assert!(generated.contains(&format!(
                "COPY dist/{}/build.json /miy/build.json",
                tmp.file_name().unwrap().to_str().unwrap()
            )));
            assert_eq!(std::fs::read_to_string(path.join("Dockerfile"))?, recipe);
            drop(context);
            assert!(!tmp.exists());
            assert_eq!(path.join("dist/build.json").exists(), present);
            assert_eq!(path.join("dist/image.json").exists(), present);
        }
        std::fs::write(path.join("Dockerfile"), "FROM scratch\n")?;
        assert!(docker_preview_context(path, "sample", "1.0.1").is_err());
        assert_eq!(
            std::fs::read_to_string(path.join("dist/build.json"))?,
            "server metadata"
        );
        assert_eq!(
            std::fs::read_to_string(path.join("dist/image.json"))?,
            "server receipt"
        );
        Ok(())
    }

    #[test]
    fn local_databases_are_bound_to_site_instance_and_account() {
        let instance = Uuid::new_v4();
        let stable = local_scope("https://portal.test", instance, "a").unwrap();
        assert_eq!(
            local_scope("https://portal.test", instance, "a").unwrap(),
            stable
        );
        for (origin, id, user) in [
            ("https://second.test", instance, "a"),
            ("https://portal.test", Uuid::new_v4(), "a"),
            ("https://portal.test", instance, "b"),
        ] {
            assert_ne!(&local_scope(origin, id, user).unwrap()[..32], &stable[..32]);
        }
        assert!(local_scope("https://portal.test", Uuid::nil(), "a").is_err());
        assert!(local_scope("https://portal.test", instance, "").is_err());
    }

    fn test_preview() -> Preview {
        Preview {
            session: serde_json::from_value(json!({"origin":"http://127.0.0.1:1"})).unwrap(),
            app_id: "test-app".into(),
            app_instance_id: Uuid::new_v4(),
            manifest: serde_json::from_value(json!({"contractVersion":contract::VERSION,"id":"test-app","name":"test","version":"1.0.0","runtime":{"profile":"rust-web-v1"},"ui":{"delivery":"module","moduleEntry":"mf-manifest.json","moduleExport":"./AppRoot","contractVersion":"miy.ui/v1alpha1"},"resources":{"database":"postgresql"},"migrations":{"directory":"migrations"}})).unwrap(),
            local_files:None, sessions:Arc::default(), installation:Uuid::new_v4(), release:Uuid::new_v4(), port:1,
            secret:"unused".into(),origin:"http://127.0.0.1:2".into(),cookie_name:"preview-test".into(),hosted_session:None,
            backend_origin:"http://127.0.0.1:3".into(),
        }
    }
    #[tokio::test]
    async fn denied_local_files_send_only_a_permission_check_to_core() {
        let mut preview = test_preview();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        preview.session.origin = format!("http://{}", listener.local_addr().unwrap());
        preview.local_files = Some(
            sqlx::postgres::PgPoolOptions::new()
                .connect_lazy("postgres://127.0.0.1:1/postgres")
                .unwrap(),
        );
        preview
            .manifest
            .requested_permissions
            .push("platform:files:write".into());
        let upstream = Router::new().route(
            "/api/v1/preview/apps/test-app/platform/file-access/write",
            axum::routing::get(|req: Request| async move {
                assert!(req.uri().query().is_none());
                assert!(req.headers().contains_key(header::AUTHORIZATION));
                assert!(to_bytes(req.into_body(), 0).await.unwrap().is_empty());
                axum::http::StatusCode::FORBIDDEN
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, upstream).await });
        let request = || {
            Request::builder()
                .extension(Browser::fixture("owner"))
                .method("POST")
                .uri("/platform/files")
                .body(axum::body::Body::from("local data"))
                .unwrap()
        };
        let denied = platform_files_request(&preview, "", request())
            .await
            .unwrap_err();
        assert_eq!(denied.status, axum::http::StatusCode::FORBIDDEN);
        server.abort();
        let offline = platform_files_request(&preview, "", request())
            .await
            .unwrap_err();
        assert_eq!(offline.status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn server_preview_sends_exact_part_range_only_to_storage() {
        let mut preview = test_preview();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        preview.session.origin = format!("http://{}", listener.local_addr().unwrap());
        preview
            .manifest
            .requested_permissions
            .push("platform:files:write".into());
        let path = format!("{}/parts", Uuid::new_v4());
        let upstream = Router::new().route(
            &format!("/api/v1/preview/apps/test-app/platform/files/{path}"),
            axum::routing::put(|req: Request| async move {
                assert_eq!(req.headers()[header::CONTENT_RANGE], "bytes 3-5/6");
                assert!(!req.headers().contains_key(header::COOKIE));
                assert_eq!(to_bytes(req.into_body(), 3).await.unwrap(), "abc");
                Json(json!({"received":6}))
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, upstream).await });
        let request = |range| {
            Request::builder()
                .extension(Browser::fixture("owner"))
                .method("PUT")
                .uri(format!("/platform/files/{path}"))
                .header(header::CONTENT_RANGE, range)
                .header(header::CONTENT_LENGTH, 3)
                .header(header::COOKIE, "ignored=local")
                .body(axum::body::Body::from("abc"))
                .unwrap()
        };
        let denied = platform_files_request(&preview, &path, request("bytes 3-6/6"))
            .await
            .unwrap_err();
        assert_eq!(denied.code, "file_part_range_invalid");
        let reply = platform_files_request(&preview, &path, request("bytes 3-5/6"))
            .await
            .unwrap();
        assert_eq!(reply.status(), axum::http::StatusCode::OK);
        server.abort();
    }

    #[tokio::test]
    async fn directory_query_preserves_the_release_permission_refusal() {
        let mut preview = test_preview();
        let request = || {
            Request::builder()
                .extension(Browser::default())
                .uri("/platform/directory?limit=1")
                .body(axum::body::Body::empty())
                .unwrap()
        };
        let denied = directory(State(Arc::new(preview.clone())), request())
            .await
            .unwrap_err();
        assert_eq!(denied.status, axum::http::StatusCode::FORBIDDEN);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        preview.session.origin = format!("http://{}", listener.local_addr().unwrap());
        preview
            .manifest
            .requested_permissions
            .push("platform:directory:read".into());
        let upstream = Router::new().route("/api/v1/preview/apps/test-app/platform/directory",
            axum::routing::get(|req: Request| async move {
                assert_eq!(req.uri().query(), Some("limit=1"));
                (axum::http::StatusCode::FORBIDDEN, Json(json!({"error":{"code":"installation_permission_denied","requestId":"fixture-request"}})))
            }));
        let server = tokio::spawn(async move { axum::serve(listener, upstream).await });
        let response = directory(State(Arc::new(preview)), request())
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::FORBIDDEN);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let error: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(error["error"]["requestId"], "fixture-request");
        server.abort();
    }

    #[test]
    fn backend_proofs_are_bound_to_each_browser_and_release() {
        let s = test_preview();
        let alice = Browser::fixture("alice");
        let bob = Browser::fixture("bob");
        let a = s.sessions.continuation(&alice).unwrap();
        let b = s.sessions.continuation(&bob).unwrap();
        let request = |proof: &str| {
            Request::builder()
                .header("host", "127.0.0.1:3")
                .header("authorization", format!("Bearer {proof}"))
                .header("x-miy-release", s.release.to_string())
                .body(axum::body::Body::empty())
                .unwrap()
        };
        assert_eq!(backend_actor(&s, &request(&a)).unwrap().csrf, "alice");
        assert_eq!(backend_actor(&s, &request(&b)).unwrap().csrf, "bob");
        assert!(backend_actor(&s, &request("alice")).is_none());
        for (header, value) in [
            ("origin", "null"),
            ("cookie", "a=b"),
            ("host", "127.0.0.1:4"),
            ("x-miy-release", "wrong"),
        ] {
            let mut req = request(&a);
            req.headers_mut().insert(header, value.parse().unwrap());
            assert!(backend_actor(&s, &req).is_none());
        }
    }
    #[test]
    fn file_proxy_keeps_decoded_path_characters_out_of_origin_and_query() {
        let url = file_url(
            "http://127.0.0.1:3",
            &["api", "files"],
            "a?overwrite=true#fragment",
            Some("download=1"),
        )
        .unwrap();
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        assert_eq!(url.path(), "/api/files/a%3Foverwrite=true%23fragment");
        assert_eq!(url.query(), Some("download=1"));
        assert!(url.fragment().is_none());
        for path in ["../directory", "id/../../admin", "id\\content"] {
            assert!(file_url("http://127.0.0.1:3", &["api", "files"], path, None).is_err());
        }
    }
    #[test]
    fn preview_platform_file_methods_are_a_closed_allowlist() {
        use axum::http::Method;
        let id = "00000000-0000-4000-8000-000000000001";
        assert!(platform_file_method("", &Method::POST));
        assert!(platform_file_method(&format!("{id}/content"), &Method::PUT));
        assert!(platform_file_method(&format!("{id}/content"), &Method::GET));
        assert!(platform_file_method(
            &format!("by-request/{id}"),
            &Method::GET
        ));
        for path in ["../directory", "directory", "admin", "by-request/not-uuid"] {
            assert!(!platform_file_method(path, &Method::GET));
        }
        assert!(!platform_file_method(
            &format!("{id}/content"),
            &Method::POST
        ));
        assert!(!platform_file_method(id, &Method::PATCH));
        assert!(platform_file_method(&format!("{id}/detach"), &Method::POST));
    }

    #[tokio::test]
    async fn backend_listener_falls_back_when_the_gateway_is_not_a_host_address() {
        let (listener, reachable) = bind_backend(None).await.unwrap();
        assert!(reachable && listener.local_addr().unwrap().ip().is_loopback());
        // TEST-NET-1 is never assigned to a local interface, like a bridge
        // gateway that exists only inside Docker Desktop's own network.
        let gateway = std::net::Ipv4Addr::new(192, 0, 2, 1);
        let (listener, reachable) = bind_backend(Some(gateway)).await.unwrap();
        assert!(!reachable && listener.local_addr().unwrap().ip().is_loopback());
        assert!(host_address(std::net::Ipv4Addr::LOCALHOST) && !host_address(gateway));
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn a_pre_ready_child_prevents_false_cleanup_after_launcher_exit() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("preview.json");
        let marker = temp.path().join("preview-run.json");
        std::fs::write(&marker, b"{}")?;
        let mut command = tokio::process::Command::new("sleep");
        command.arg("30").kill_on_drop(true);
        crate::native_preview::inherit_run_lock(&mut command, &marker)?;
        let mut child = command.spawn()?;
        drop(command);
        let error = verify_native_exit(&path).await.unwrap_err();
        assert_eq!(
            crate::cli_error::classify(&error).code,
            "preview_cleanup_failed"
        );
        assert!(child.try_wait()?.is_none());
        assert!(marker.exists() && !path.exists());
        child.kill().await?;
        verify_native_exit(&path).await
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn cleanup_waits_for_a_terminating_child_without_a_ready_marker() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let marker = temp.path().join("preview-run.json");
        std::fs::write(&marker, b"{}")?;
        let mut command = tokio::process::Command::new("sleep");
        command.arg("30").kill_on_drop(true);
        crate::native_preview::inherit_run_lock(&mut command, &marker)?;
        let child = command.spawn()?;
        drop(command);
        let drop_child = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(125)).await;
            drop(child);
        });
        verify_native_exit(&temp.path().join("preview.json")).await?;
        ensure!(
            drop_child.is_finished(),
            "reported_cleanup_while_child_alive"
        );
        drop_child.await?;
        Ok(())
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn stale_native_marker_never_owns_another_listener() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("preview.json");
        verify_native_exit(&path).await?;
        let other = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let port = other.local_addr()?.port();
        std::fs::write(
            &path,
            json!({"runtime":"native","backendPort":port}).to_string(),
        )?;
        let error = verify_native_exit(&path).await.unwrap_err();
        assert_eq!(
            crate::cli_error::classify(&error).code,
            "preview_cleanup_failed"
        );
        assert!(path.exists());
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(10), other.accept())
                .await
                .is_err()
        );
        drop(other);
        verify_native_exit(&path).await
    }

    #[tokio::test]
    async fn cooperative_stop_and_interrupt_have_distinct_completion_reasons() {
        assert_eq!(
            shutdown_reason(pending(), ready(())).await,
            Shutdown::Requested
        );
        assert_eq!(
            shutdown_reason(ready(Ok(())), pending()).await,
            Shutdown::Interrupted
        );
        assert_eq!(
            shutdown_reason(
                ready(Err(std::io::Error::other("signal unavailable"))),
                pending()
            )
            .await,
            Shutdown::SignalUnavailable
        );
    }
}
