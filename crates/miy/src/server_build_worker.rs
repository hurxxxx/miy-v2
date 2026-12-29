//! Source builds use a worker-owned recipe and never invoke project tools on the
//! host. A build receipt becomes successful only after immutable image and
//! packaged artifact verification; deployment remains a separate operation.
use crate::policy;
use crate::{bundle, contract, server_build, source_archive};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sqlx::{Row, postgres::PgRow};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use uuid::Uuid;

const RECIPE: &str = include_str!("../server-build.Dockerfile");
const BUILD_SECONDS: u64 = 1800;
const OUTPUT_LIMIT: usize = 1024 * 1024;
const LOG_LIMIT: usize = 2 * 1024 * 1024;
const ARTIFACT_LIMIT: u64 = 128 * 1024 * 1024;
const BUILD_LOCK: i64 = crate::advisory_lock::Lock::Build as i64;

// Docker may dispatch buildx as a subprocess. Cancel the complete owned client
// group on timeout/task abort so its BuildKit connection cannot outlive the job.
struct ClientGroup(Option<u32>);
impl Drop for ClientGroup {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.0.take() {
            unsafe extern "C" {
                fn kill(pid: i32, signal: i32) -> i32;
            }
            // This PID is a private group created before spawn; no host group
            // or daemon process is ever targeted.
            unsafe {
                kill(-(pid as i32), 9);
            }
        }
    }
}

fn work(id: Uuid) -> Result<PathBuf> {
    Ok(server_build::root()?.join("work").join(id.to_string()))
}

// Blocking archive validation continues even when its awaiting future is dropped.
// Each execution therefore owns a fresh sibling of work(id), and each blocking
// closure retains an Arc until all its file operations have finished. A later
// attempt may clean the durable job directory without touching this scratch.
struct ExecutionScratch {
    path: PathBuf,
}

impl ExecutionScratch {
    fn create(root: &Path, id: Uuid) -> Result<Arc<Self>> {
        use std::os::unix::fs::DirBuilderExt;

        ensure!(
            std::fs::symlink_metadata(root)?.file_type().is_dir(),
            "invalid_build_scratch_root"
        );
        let path = root.join(format!("scratch-{id}-{}", Uuid::new_v4()));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Arc::new(Self { path }))
    }
}

impl Drop for ExecutionScratch {
    fn drop(&mut self) {
        // Only remove the unique directory this execution created. In
        // particular, never recursively clean the shared build root/work(id).
        if let Err(error) = std::fs::remove_dir_all(&self.path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(event = "build_scratch_cleanup_failed");
        }
    }
}

fn tag(id: Uuid) -> String {
    format!("miy-server-build:{id}")
}

fn docker_command(control: &Path, args: &[String]) -> Command {
    let mut command = Command::new("docker");
    command
        .env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("HOME", control)
        .env("DOCKER_CONFIG", control.join("docker"))
        .env("DOCKER_BUILDKIT", "1")
        .env("LANG", "C.UTF-8")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.as_std_mut().process_group(0);
    }
    command
}

/// BuildKit's final diagnostic names the failed recipe instruction. Application
/// test output can contain arbitrary text. Never echo it or use it for admission.
/// Unknown driver formats get a generic failure instead of a guessed stage.
#[derive(Default)]
struct BuildDiagnostic(Vec<u8>);
impl BuildDiagnostic {
    fn push(&mut self, bytes: &[u8]) {
        const MAX: usize = 4096;
        let tail = &bytes[bytes.len().saturating_sub(MAX)..];
        let excess = (self.0.len() + tail.len()).saturating_sub(MAX);
        self.0.drain(..excess);
        self.0.extend_from_slice(tail);
    }
    fn code(&self) -> Option<&'static str> {
        let line = std::str::from_utf8(
            self.0
                .rsplit(|c| *c == b'\n')
                .find(|line| !line.is_empty())?,
        )
        .ok()?
        .trim_end();
        let error = line.strip_prefix("ERROR: ")?;
        let (command, status) = error
            .strip_prefix("failed to build: ")
            .unwrap_or(error)
            .strip_prefix("failed to solve: process \"/bin/sh -c ")?
            .split_once("\" did not complete successfully: exit code: ")?;
        if status.parse::<u8>().ok()? == 0 {
            return None;
        }
        match command {
            "cargo fmt --all --check" => Some("build_format_failed"),
            "cargo test --locked --offline --no-run"
            | "cargo build --release --locked --offline" => Some("build_compilation_failed"),
            "cargo test --locked --offline" => Some("build_tests_failed"),
            "pnpm typecheck" => Some("build_typecheck_failed"),
            "pnpm build" => Some("build_web_failed"),
            _ => None,
        }
    }
}

enum Output {
    Discard,
    Capture,
    Log,
    Archive(PathBuf),
}

/// Drain both pipes concurrently. Captured output, exported artifacts and saved
/// logs all have independent limits; excessive logs are drained, never buffered.
async fn docker(
    pool: &sqlx::PgPool,
    id: Uuid,
    control: &Path,
    args: &[String],
    seconds: u64,
    output: Output,
) -> Result<Vec<u8>> {
    let mut command = docker_command(control, args);
    let mut child = command.spawn().context("build_docker_unavailable")?;
    let mut group = ClientGroup(child.id());
    let mut stdout = child.stdout.take().context("build_stdout_unavailable")?;
    let mut stderr = child.stderr.take().context("build_stderr_unavailable")?;
    let mut export = match &output {
        Output::Archive(path) => Some(
            tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .await?,
        ),
        _ => None,
    };
    let result = tokio::time::timeout(Duration::from_secs(seconds), async {
        let (mut out_open, mut err_open) = (true, true);
        let (mut out_buf, mut err_buf) = ([0u8; 8192], [0u8; 8192]);
        let mut captured = Vec::new();
        let mut exported = match &export {
            Some(file) => file.metadata().await?.len(),
            None => 0,
        };
        let mut logged = 0usize;
        let mut diagnostic = BuildDiagnostic::default();
        while out_open || err_open {
            let (bytes, is_stdout) = tokio::select! {
                result = stdout.read(&mut out_buf), if out_open => {
                    let n = result?; if n == 0 { out_open = false; continue; }
                    (&out_buf[..n], true)
                }
                result = stderr.read(&mut err_buf), if err_open => {
                    let n = result?; if n == 0 { err_open = false; continue; }
                    (&err_buf[..n], false)
                }
            };
            if is_stdout {
                match &output {
                    Output::Capture => {
                        ensure!(
                            captured.len() + bytes.len() <= OUTPUT_LIMIT,
                            "build_output_limit"
                        );
                        captured.extend_from_slice(bytes);
                    }
                    Output::Archive(_) => {
                        exported += bytes.len() as u64;
                        ensure!(exported <= ARTIFACT_LIMIT, "build_artifact_size_limit");
                        export
                            .as_mut()
                            .context("missing_artifact_file")?
                            .write_all(bytes)
                            .await?;
                    }
                    Output::Log | Output::Discard => {}
                }
            }
            if !is_stdout && matches!(output, Output::Log) {
                diagnostic.push(bytes);
            }
            if matches!(output, Output::Log) && logged < LOG_LIMIT {
                let text = String::from_utf8_lossy(bytes);
                server_build::append_log(pool, id, &text).await?;
                logged += text.len();
            }
        }
        if !child.wait().await?.success() {
            anyhow::bail!(diagnostic.code().unwrap_or("build_command_failed"));
        }
        group.0 = None;
        if let Some(file) = export.as_mut() {
            file.sync_all().await?;
        }
        Ok::<_, anyhow::Error>(captured)
    })
    .await;
    match result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => {
            drop(group);
            let _ = child.kill().await;
            Err(error)
        }
        Err(_) => {
            drop(group);
            let _ = child.kill().await;
            anyhow::bail!("build_timeout")
        }
    }
}

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

async fn inspect(pool: &sqlx::PgPool, id: Uuid, control: &Path, image: &str) -> Result<Value> {
    let bytes = docker(
        pool,
        id,
        control,
        &args(&["image", "inspect", image]),
        90,
        Output::Capture,
    )
    .await?;
    let value: Value = serde_json::from_slice(&bytes)?;
    value
        .as_array()
        .and_then(|v| v.first())
        .cloned()
        .context("build_image_missing")
}

fn extraction_owned(meta: &Value, id: Uuid) -> bool {
    meta["Config"]["Labels"]["org.miy.build.id"] == id.to_string()
}

async fn remove_extraction(pool: &sqlx::PgPool, id: Uuid, control: &Path) -> Result<()> {
    let name = format!("miy-build-extract-{id}");
    let Ok(bytes) = docker(
        pool,
        id,
        control,
        &args(&["container", "inspect", &name]),
        90,
        Output::Capture,
    )
    .await
    else {
        return Ok(());
    };
    let inspected: Value = serde_json::from_slice(&bytes)?;
    ensure!(
        extraction_owned(&inspected[0], id),
        "build_container_ownership_mismatch"
    );
    docker(
        pool,
        id,
        control,
        &args(&["rm", "--force", &name]),
        90,
        Output::Capture,
    )
    .await?;
    Ok(())
}

fn checked_image(meta: &Value, row: &PgRow) -> Result<String> {
    let image = meta["Id"]
        .as_str()
        .filter(|id| crate::runtime::image_id(id))
        .context("build_image_id_invalid")?;
    let labels = &meta["Config"]["Labels"];
    ensure!(
        labels["org.miy.app.id"] == row.get::<String, _>("app_id")
            && labels["org.opencontainers.image.revision"] == row.get::<String, _>("source_commit")
            && labels["org.miy.source.archive-sha256"] == row.get::<String, _>("archive_hash")
            && labels["org.miy.build.id"] == row.get::<Uuid, _>("id").to_string()
            && crate::runtime_platform::image(meta).as_deref()
                == Some(row.get::<String, _>("platform").as_str()),
        "build_image_identity_mismatch"
    );
    Ok(image.to_owned())
}

/// Docker cp produces tar on stdout. Never let it extract image-owned symlinks
/// or unlimited files onto the worker filesystem.
fn extract_artifact(archive: &Path, root: &Path) -> Result<()> {
    ensure!(
        std::fs::metadata(archive)?.len() <= ARTIFACT_LIMIT,
        "build_artifact_size_limit"
    );
    std::fs::create_dir(root)?;
    let mut archive = tar::Archive::new(std::fs::File::open(archive)?);
    // Each docker cp stream is a complete tar, including its end markers.
    archive.set_ignore_zeros(true);
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    for entry in archive.entries()? {
        let mut entry = entry?;
        let name = std::str::from_utf8(&entry.path_bytes())?.to_owned();
        let name = name
            .strip_prefix("./")
            .unwrap_or(&name)
            .trim_end_matches('/');
        if name.is_empty() || name == "." {
            ensure!(
                entry.header().entry_type().is_dir(),
                "invalid_build_artifact"
            );
            continue;
        }
        ensure!(
            contract::safe_relative(name)
                && name.len() <= 240
                && name.split('/').count() <= 16
                && (matches!(name, "manifest.json" | "build.json" | "migrations" | "ui")
                    || name.starts_with("migrations/")
                    || name.starts_with("ui/")),
            "invalid_build_artifact_path"
        );
        ensure!(
            seen.insert(name.to_owned()) && seen.len() <= 8192,
            "build_artifact_file_limit"
        );
        let path = root.join(name);
        if entry.header().entry_type().is_dir() {
            ensure!(entry.size() == 0, "invalid_build_artifact_directory");
            std::fs::create_dir_all(path)?;
            continue;
        }
        ensure!(
            entry.header().entry_type().is_file() && entry.size() <= 16 * 1024 * 1024,
            "invalid_build_artifact_member"
        );
        total += entry.size();
        ensure!(total <= ARTIFACT_LIMIT, "build_artifact_size_limit");
        std::fs::create_dir_all(path.parent().context("invalid_build_artifact_path")?)?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        ensure!(
            std::io::copy(&mut entry, &mut file)? == entry.size(),
            "truncated_build_artifact"
        );
    }
    contract::artifact_hash(root)?;
    Ok(())
}

async fn step(pool: &sqlx::PgPool, id: Uuid, name: &str) -> Result<()> {
    ensure!(
        sqlx::query(
            "UPDATE app_builds SET step=$2,updated_at=now() WHERE id=$1 AND status='running'"
        )
        .bind(id)
        .bind(name)
        .execute(pool)
        .await?
        .rows_affected()
            == 1,
        "build_ownership_lost"
    );
    Ok(())
}

// Both steps are persisted before Docker build starts. Only these running jobs
// may resume compilation after a worker restart without a completed image.
fn storage_recovery_started(row: &PgRow) -> bool {
    matches!(
        row.get::<&str, _>("step"),
        "reclaiming_build_cache" | "waiting_for_storage"
    )
}

// A site's default builder may also serve other installations. Keep the
// existing policy when unset, but never prune on an unrecognised setting.
fn cache_reclaim_allowed(setting: Option<&std::ffi::OsStr>) -> bool {
    setting.is_none_or(|value| value == "1")
}

async fn check_build_storage(pool: &sqlx::PgPool, id: Uuid, control: &Path) -> Result<()> {
    crate::docker_storage::preflight(async |probe: &[&str]| {
        let root = docker(pool, id, control, &args(probe), 30, Output::Capture).await?;
        Ok(String::from_utf8(root)?.trim_end().to_owned())
    })
    .await
}

async fn reclaim_build_cache(
    pool: &sqlx::PgPool,
    id: Uuid,
    control: &Path,
    required: u64,
) -> Result<()> {
    // Use the same default local builder and sanitized Docker config as the build.
    let args = args(&[
        "buildx",
        "prune",
        "--builder",
        "default",
        "--force",
        "--min-free-space",
        &format!("{required}B"),
    ]);
    docker(pool, id, control, &args, 90, Output::Discard).await?;
    Ok(())
}

async fn prepare_build_storage(
    pool: &sqlx::PgPool,
    row: &PgRow,
    allow_reclaim: bool,
    check: impl AsyncFn() -> Result<()>,
    reclaim: impl AsyncFnOnce(u64) -> Result<()>,
) -> Result<()> {
    let Err(error) = check().await else {
        return Ok(());
    };
    let Some(shortage) = error.downcast_ref::<crate::docker_storage::Shortage>() else {
        return Err(error);
    };
    if !allow_reclaim || storage_recovery_started(row) {
        return Err(error);
    }
    let id = row.get("id");
    let other_waiter: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM app_builds WHERE id<>$1 AND status='queued' AND step='waiting_for_storage' AND started_at>now()-interval '15 minutes')")
        .bind(id).fetch_one(pool).await?;
    if other_waiter {
        return Err(error);
    }
    recheck(pool, row, row.get("app_id")).await?;
    tracing::warn!(event="docker_storage_low", build_id=%id, available_bytes=shortage.available,
        total_bytes=shortage.total, required_bytes=shortage.required);
    step(pool, id, "reclaiming_build_cache").await?;
    server_build::append_log(
        pool,
        id,
        &format!(
            "{} Reclaiming unused server build cache.\n",
            shortage.summary()
        ),
    )
    .await?;
    if reclaim(shortage.required).await.is_err() {
        server_build::append_log(
            pool,
            id,
            "Build cache cleanup did not complete. Rechecking server storage.\n",
        )
        .await?;
    }
    check().await
}

fn docker_config() -> Value {
    // Keep the worker isolated from personal credentials and plugin settings.
    #[cfg(target_os = "macos")]
    {
        let plugins = Path::new("/Applications/Docker.app/Contents/Resources/cli-plugins");
        if plugins.join("docker-buildx").is_file() {
            return json!({"cliPluginsExtraDirs": [plugins]});
        }
    }
    json!({})
}

async fn execute(pool: &sqlx::PgPool, row: &PgRow, recovering: bool) -> Result<(String, String)> {
    let id: Uuid = row.get("id");
    let app: String = row.get("app_id");
    recheck(pool, row, &app).await?;
    ensure!(
        source_archive::valid_commit(row.get("source_commit"))
            && crate::runtime_platform::server().as_deref()
                == Some(row.get::<String, _>("platform").as_str()),
        "build_platform_mismatch"
    );
    let storage_retry = storage_recovery_started(row);
    let directory = work(id)?;
    let control = directory.join("control");
    tokio::fs::create_dir_all(control.join("docker")).await?;
    tokio::fs::write(
        control.join("docker/config.json"),
        serde_json::to_vec(&docker_config())?,
    )
    .await?;
    if storage_retry {
        // Waiting polls check the grant and disk before extracting the source again.
        check_build_storage(pool, id, &control).await?;
    }
    let scratch = ExecutionScratch::create(&server_build::root()?, id)?;
    let context = scratch.path.join("source");
    let archive = server_build::archive_path(id)?;
    if !storage_retry {
        step(pool, id, "validating_source").await?;
    }
    let check_archive = archive.clone();
    let check_context = context.clone();
    let (check_app, app_instance_id): (String, Uuid) =
        sqlx::query_as("SELECT app_key,app_instance_id FROM apps WHERE id=$1")
            .bind(&app)
            .fetch_one(pool)
            .await?;
    let expected_hash: String = row.get("archive_hash");
    let expected_size: i64 = row.get("size_bytes");
    let check_scratch = Arc::clone(&scratch);
    let (manifest, bundle_version, shared) = tokio::task::spawn_blocking(move || {
        let _scratch_guard = check_scratch;
        ensure!(
            std::fs::metadata(&check_archive)?.len() == expected_size as u64
                && source_archive::digest(&check_archive)? == expected_hash,
            "archive_hash_mismatch"
        );
        source_archive::extract(&check_archive, &check_context)?;
        source_archive::validate(&check_context, &check_app)
    })
    .await
    .context("source_validation_failed")?
    .context("source_validation_failed")?;
    ensure!(
        server_build::catalog_allows_source(
            pool,
            &app,
            row.get("source_commit"),
            row.get("archive_hash"),
            Some(&manifest.version),
        )
        .await?,
        "official_source_not_listed"
    );
    crate::worker::verify_build_components(pool, &context)
        .await
        .context("component_validation_failed")?;
    crate::worker::verify_development_migrations(pool, &app, &context.join("migrations"))
        .await
        .context("migration_history_validation_failed")?;
    sqlx::query("UPDATE app_builds SET version=$2,bundle_version=$3,shared_api=NULLIF($4::jsonb,'null'::jsonb),updated_at=now() WHERE id=$1 AND status='running'")
        .bind(id).bind(&manifest.version).bind(&bundle_version).bind(&shared).execute(pool).await?;
    let build = json!({"bundleVersion":bundle_version,"sourceCommit":row.get::<String,_>("source_commit"),"sourceArchiveHash":row.get::<String,_>("archive_hash"),"appId":manifest.id,"appInstanceId":app_instance_id,"version":manifest.version});
    let iid = control.join("image.iid");
    let unique_tag = tag(id);
    let image = if recovering && !storage_retry {
        // A disconnected BuildKit request is never restarted automatically.
        // A finished image can be recovered using immutable ID or job-only tag.
        let candidate = tokio::fs::read_to_string(&iid)
            .await
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| crate::runtime::image_id(v))
            .unwrap_or_else(|| unique_tag.clone());
        let meta = inspect(pool, id, &control, &candidate)
            .await
            .context("build_interrupted")?;
        checked_image(&meta, row)?
    } else {
        tokio::fs::write(
            context.join(".miy-server-build.json"),
            serde_json::to_vec(&build)?,
        )
        .await?;
        tokio::fs::write(control.join("Dockerfile"), RECIPE).await?;
        let _ = tokio::fs::remove_file(&iid).await;
        // A build pulls base images and grows the build cache on the Docker data root.
        prepare_build_storage(
            pool,
            row,
            cache_reclaim_allowed(std::env::var_os("MIY_DOCKER_RECLAIM_BUILD_CACHE").as_deref()),
            async || check_build_storage(pool, id, &control).await,
            async |required| reclaim_build_cache(pool, id, &control, required).await,
        )
        .await?;
        recheck(pool, row, &app).await?;
        step(pool, id, "building").await?;
        server_build::append_log(pool,id,"Building with the verified worker recipe; application checks run inside offline Docker stages.\n").await?;
        let command = vec![
            "build".into(),
            "--progress=plain".into(),
            "--target".into(),
            manifest.runtime.profile.clone(),
            "--pull".into(),
            "--platform".into(),
            row.get("platform"),
            "--iidfile".into(),
            iid.to_string_lossy().into_owned(),
            "--tag".into(),
            unique_tag.clone(),
            "--file".into(),
            control.join("Dockerfile").to_string_lossy().into_owned(),
            "--build-arg".into(),
            format!("MIY_APP_ID={app}"),
            "--build-arg".into(),
            format!(
                "MIY_SOURCE_COMMIT={}",
                row.get::<String, _>("source_commit")
            ),
            "--build-arg".into(),
            format!("MIY_SOURCE_HASH={}", row.get::<String, _>("archive_hash")),
            "--build-arg".into(),
            format!("MIY_BUILD_ID={id}"),
            "--build-arg".into(),
            format!(
                "MIY_CHECK_APP_API={}",
                u8::from(manifest.api_contract.is_some())
            ),
            context.to_string_lossy().into_owned(),
        ];
        docker(pool, id, &control, &command, BUILD_SECONDS, Output::Log)
            .await
            .context("build_failed")?;
        let value = tokio::fs::read_to_string(&iid).await?;
        let image = value.trim();
        ensure!(crate::runtime::image_id(image), "build_image_id_invalid");
        let meta = inspect(pool, id, &control, image).await?;
        let actual = checked_image(&meta, row)?;
        ensure!(actual == image, "build_image_identity_mismatch");
        actual
    };
    step(pool, id, "verifying_image").await?;
    let container = format!("miy-build-extract-{id}");
    remove_extraction(pool, id, &control).await?;
    docker(
        pool,
        id,
        &control,
        &args(&[
            "create",
            "--name",
            &container,
            "--network",
            "none",
            "--label",
            &format!("org.miy.build.id={id}"),
            &image,
        ]),
        90,
        Output::Capture,
    )
    .await
    .context("build_artifact_invalid")?;
    let artifact_archive = scratch.path.join("artifact.tar");
    let copied = async {
        for member in crate::runtime::IMAGE_CONTRACT_MEMBERS {
            docker(
                pool,
                id,
                &control,
                &args(&["cp", &format!("{container}:/miy/{member}"), "-"]),
                90,
                Output::Archive(artifact_archive.clone()),
            )
            .await?;
        }
        Ok::<_, anyhow::Error>(())
    }
    .await;
    let removed = remove_extraction(pool, id, &control).await;
    copied.context("build_artifact_invalid")?;
    removed.context("build_artifact_invalid")?;
    let artifact = scratch.path.join("artifact");
    let checked_artifact = artifact.clone();
    let checked_context = context.clone();
    let check_scratch = Arc::clone(&scratch);
    tokio::task::spawn_blocking(move || {
        let _scratch_guard = check_scratch;
        extract_artifact(&artifact_archive, &checked_artifact)?;
        let packaged: contract::Manifest =
            serde_json::from_slice(&std::fs::read(checked_artifact.join("manifest.json"))?)?;
        contract::validate(&packaged).map_err(anyhow::Error::msg)?;
        ensure!(
            serde_json::to_value(&packaged)? == serde_json::to_value(&manifest)?,
            "build_manifest_mismatch"
        );
        let actual: Value =
            serde_json::from_slice(&std::fs::read(checked_artifact.join("build.json"))?)?;
        ensure!(actual == build, "build_metadata_mismatch");
        ensure!(
            bundle::migrations(&checked_artifact.join("migrations"))?
                == bundle::migrations(&checked_context.join("migrations"))?,
            "build_migrations_mismatch"
        );
        bundle::ui(&checked_artifact.join("ui"))?;
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("build_artifact_invalid")?
    .context("build_artifact_invalid")?;
    crate::worker::verify_development_migrations(pool, &app, &artifact.join("migrations"))
        .await
        .context("migration_history_validation_failed")?;
    let version: String = serde_json::from_slice::<Value>(
        &tokio::fs::read(artifact.join("manifest.json")).await?,
    )?["version"]
        .as_str()
        .context("missing_build_version")?
        .to_owned();
    // Authorization and history can change during a long compilation. A build
    // never applies migrations, provisions databases, or changes a release.
    recheck(pool, row, &app).await?;
    Ok((image, version))
}

/// The queued build's recheck, before it starts and after compilation. An unreadable
/// recheck is `database_unavailable`, not a revocation.
async fn recheck(
    pool: &sqlx::PgPool,
    row: &PgRow,
    app: &str,
) -> Result<(), crate::runtime_contract::RuntimeFailure> {
    policy::recheck_queued(
        pool,
        row.get("actor"),
        row.get("delegation_id"),
        app,
        "dev",
        crate::delegations::Action::Build,
    )
    .await
}

fn failure_code(error: &anyhow::Error, recovering: bool) -> &'static str {
    // Emit only fixed public codes. Parser messages and paths can include
    // source-controlled data, so never include an arbitrary error string.
    for cause in error.chain().collect::<Vec<_>>().into_iter().rev() {
        let message = cause.to_string();
        let code = message.split(':').next().unwrap_or("");
        match code {
            "permission_revoked" => return "permission_revoked",
            "user_disabled" => return "user_disabled",
            "database_unavailable" => return "database_unavailable",
            "migration_history_mismatch" => return "migration_history_mismatch",
            "build_database_history_unavailable" => return "build_database_history_unavailable",
            "build_timeout" => return "build_timeout",
            "archive_hash_mismatch" => return "archive_hash_mismatch",
            "official_source_not_listed" => return "official_source_not_listed",
            "unpublished_source_component" => return "unpublished_source_component",
            "build_platform_mismatch" => return "build_platform_mismatch",
            "build_docker_unavailable" => return "build_docker_unavailable",
            "docker_storage_low" => return "docker_storage_low",
            "docker_storage_unknown" => return "docker_storage_unknown",
            "bundle_version_mismatch" => return "bundle_version_mismatch",
            "missing_bundle_lock"
            | "bundle_invalid"
            | "bundle_lock_modified"
            | "invalid_bundle_file"
            | "protected_bundle_modified" => return "protected_bundle_modified",
            "source_sdk_inventory_mismatch"
            | "source_sdk_dependency_required"
            | "source_sdk_dependency_modified" => return "source_sdk_modified",
            "source_package_manager_mismatch" | "source_package_manager_modified" => {
                return "source_package_manager_modified";
            }
            "build_image_identity_mismatch" | "build_image_id_invalid" => {
                return "build_image_identity_mismatch";
            }
            "build_container_ownership_mismatch" => return "build_container_ownership_mismatch",
            "source_validation_failed" => return "source_validation_failed",
            "release_source_storage_failed" => return "release_source_storage_failed",
            "component_validation_failed" => return "component_validation_failed",
            "migration_history_validation_failed" => return "migration_history_validation_failed",
            "build_format_failed" => return "build_format_failed",
            "build_tests_failed" => return "build_tests_failed",
            "build_typecheck_failed" => return "build_typecheck_failed",
            "build_web_failed" => return "build_web_failed",
            "build_compilation_failed" => return "build_compilation_failed",
            "build_artifact_invalid" => return "build_artifact_invalid",
            "build_interrupted" => return "build_interrupted",
            _ => {}
        }
    }
    if recovering {
        "build_interrupted"
    } else {
        "build_failed"
    }
}

async fn defer_for_storage(
    pool: &sqlx::PgPool,
    row: &PgRow,
    shortage: &crate::docker_storage::Shortage,
) -> Result<bool> {
    let id: Uuid = row.get("id");
    let deferred = sqlx::query("UPDATE app_builds SET status='queued',step='waiting_for_storage',updated_at=clock_timestamp()
         WHERE id=$1 AND status='running' AND started_at > clock_timestamp()-interval '15 minutes'")
        .bind(id).execute(pool).await?.rows_affected() == 1;
    if !deferred || row.get::<&str, _>("step") != "waiting_for_storage" {
        let next = if deferred {
            "The worker will recheck automatically under this build ID."
        } else {
            "Server capacity needs operator attention."
        };
        server_build::append_log(pool, id, &format!("{} {next}\n", shortage.summary())).await?;
    }
    Ok(deferred)
}

async fn finish(pool: &sqlx::PgPool, row: &PgRow, recovering: bool) -> Result<()> {
    let id: Uuid = row.get("id");
    let result: Result<_> = async {
        let image = execute(pool, row, recovering).await?;
        crate::release_source::retain_build(&server_build::archive_path(id)?, row)
            .await
            .context("release_source_storage_failed")?;
        Ok(image)
    }
    .await;
    let succeeded = result.is_ok();
    match result {
        Ok((image, version)) => {
            ensure!(sqlx::query("UPDATE app_builds SET status='succeeded',step='ready',image_id=$2,version=$3,error_code=NULL,finished_at=now(),updated_at=now() WHERE id=$1 AND status='running'")
                .bind(id).bind(image).bind(version).execute(pool).await?.rows_affected() == 1,"build_ownership_lost");
            server_build::append_log(pool,id,"Build succeeded; the immutable image is ready for a separate development deployment.\n").await?;
        }
        Err(error) => {
            if let Some(shortage) = error.downcast_ref::<crate::docker_storage::Shortage>()
                && defer_for_storage(pool, row, shortage).await?
            {
                // The durable request still owns the uploaded archive.
                return Ok(());
            }
            let code = failure_code(&error, recovering);
            server_build::append_log(
                pool,
                id,
                &format!("Build failed: {code}. A new explicit request is required to retry.\n"),
            )
            .await?;
            // Clean up only after this worker recorded the failure: if the row already
            // left 'running', a terminal receipt may reference the image (V1-O4).
            ensure!(sqlx::query("UPDATE app_builds SET status='failed',step='failed',error_code=$2,finished_at=now(),updated_at=now() WHERE id=$1 AND status='running'")
                .bind(id).bind(code).execute(pool).await?.rows_affected() == 1, "build_ownership_lost");
            tracing::warn!(event="server_build_failed",build_id=%id,code);
        }
    }
    // Keep source and iid until the terminal receipt is durable.
    let control = work(id)?.join("control");
    let _ = remove_extraction(pool, id, &control).await;
    // Keep the unique tag as the daemon's durable reference to the successful
    // image. Removing its last tag would also delete the immutable image.
    if !succeeded
        && let Ok(meta) = inspect(pool, id, &control, &tag(id)).await
        && checked_image(&meta, row).is_ok()
    {
        let _ = docker(
            pool,
            id,
            &control,
            &args(&["image", "rm", &tag(id)]),
            90,
            Output::Capture,
        )
        .await;
    }
    let _ = tokio::fs::remove_file(server_build::archive_path(id)?).await;
    let _ = tokio::fs::remove_dir_all(work(id)?).await;
    Ok(())
}

async fn lock(pool: &sqlx::PgPool) -> Result<Option<sqlx::pool::PoolConnection<sqlx::Postgres>>> {
    let mut guard = pool.acquire().await?;
    guard.close_on_drop();
    let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
        .bind(BUILD_LOCK)
        .fetch_one(&mut *guard)
        .await?;
    Ok(acquired.then_some(guard))
}

/// False means another execution still owns the build lock; recovery must be
/// retried before processing queued builds, rather than treating it as complete.
pub async fn recover(pool: &sqlx::PgPool) -> Result<bool> {
    let Some(_guard) = lock(pool).await? else {
        return Ok(false);
    };
    let rows =
        sqlx::query("SELECT * FROM app_builds WHERE status='running' ORDER BY created_at,id")
            .fetch_all(pool)
            .await?;
    for row in rows {
        finish(pool, &row, true).await?;
    }
    Ok(true)
}

pub async fn tick(pool: &sqlx::PgPool) -> Result<bool> {
    let Some(_guard) = lock(pool).await? else {
        return Ok(false);
    };
    let expired: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM app_builds WHERE status='receiving' AND upload_expires_at<now() AND updated_at<now()-interval '1 minute' ORDER BY updated_at,id LIMIT 32").fetch_all(pool).await?;
    for id in expired {
        let mut tx = pool.begin().await?;
        let acquired: bool =
            sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1,0))")
                .bind(format!("build-upload:{id}"))
                .fetch_one(&mut *tx)
                .await?;
        if acquired {
            let changed = sqlx::query("UPDATE app_builds SET step='upload_incomplete',error_code='source_upload_interrupted',updated_at=now() WHERE id=$1 AND status='receiving' AND upload_expires_at<now()")
                .bind(id).execute(&mut *tx).await?.rows_affected();
            if changed == 1 {
                let path = server_build::archive_path(id)?;
                let _ = tokio::fs::remove_file(path.with_extension("part")).await;
                let _ = tokio::fs::remove_file(path).await;
            }
            // Hold the upload lock through deletion: a retry must not open a
            // fresh .part between the status update and cleanup.
            tx.commit().await?;
        }
    }
    let Some(row) = claim_build(pool).await? else {
        return Ok(false);
    };
    finish(pool, &row, false).await?;
    Ok(true)
}

async fn claim_build(pool: &sqlx::PgPool) -> Result<Option<PgRow>> {
    Ok(sqlx::query(
        "UPDATE app_builds SET status='running',
        step=CASE WHEN step='waiting_for_storage' THEN step ELSE 'validating_source' END,
        started_at=COALESCE(started_at,clock_timestamp()),updated_at=clock_timestamp()
        WHERE id=(SELECT id FROM app_builds WHERE status='queued'
            AND (step<>'waiting_for_storage' OR updated_at<=clock_timestamp()-interval '30 seconds')
            ORDER BY created_at,id LIMIT 1) AND status='queued' RETURNING *",
    )
    .fetch_optional(pool)
    .await?)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn shared_builders_can_disable_cache_reclamation() {
        use std::ffi::OsStr;
        assert!(cache_reclaim_allowed(None));
        assert!(cache_reclaim_allowed(Some(OsStr::new("1"))));
        for setting in ["0", "", "unknown"] {
            assert!(!cache_reclaim_allowed(Some(OsStr::new(setting))));
        }
    }

    // Exercised by the isolated PostgreSQL/HTTP build test. Only the disk probe and
    // the cache collector are simulated. The claim, defer and recovery state is real.
    pub(crate) async fn storage_recovery(pool: &sqlx::PgPool, id: Uuid) -> Result<()> {
        use crate::docker_storage::Shortage;
        use std::cell::Cell;

        let row = claim_build(pool).await?.context("expected queued build")?;
        ensure!(row.get::<Uuid, _>("id") == id);
        let shortage = Shortage {
            total: 100,
            available: 13,
            required: 15,
        };
        let never_prune = async |_: u64| -> Result<()> { panic!("unexpected cache cleanup") };
        let blocked = prepare_build_storage(
            pool,
            &row,
            false,
            async || Err(shortage.into()),
            never_prune,
        )
        .await
        .unwrap_err();
        ensure!(blocked.is::<Shortage>());
        let attempts = Cell::new(0);
        prepare_build_storage(
            pool,
            &row,
            true,
            async || {
                if attempts.get() == 0 {
                    Err(shortage.into())
                } else {
                    Ok(())
                }
            },
            async |target| {
                ensure!(target == 15);
                attempts.set(attempts.get() + 1);
                Ok(())
            },
        )
        .await?;
        ensure!(attempts.get() == 1);
        let recovering = sqlx::query("SELECT * FROM app_builds WHERE id=$1")
            .bind(id)
            .fetch_one(pool)
            .await?;
        ensure!(storage_recovery_started(&recovering));
        prepare_build_storage(pool, &recovering, true, async || Ok(()), never_prune).await?;
        let error = prepare_build_storage(
            pool,
            &recovering,
            true,
            async || Err(shortage.into()),
            never_prune,
        )
        .await
        .unwrap_err();
        ensure!(error.is::<Shortage>());
        ensure!(defer_for_storage(pool, &recovering, &shortage).await?);
        ensure!(claim_build(pool).await?.is_none());
        sqlx::query("UPDATE app_builds SET updated_at=now()-interval '31 seconds' WHERE id=$1")
            .bind(id)
            .execute(pool)
            .await?;
        let retry = claim_build(pool).await?.context("missing storage retry")?;
        ensure!(
            retry.get::<Uuid, _>("id") == id
                && retry.get::<&str, _>("step") == "waiting_for_storage"
        );
        ensure!(
            retry.get::<chrono::DateTime<chrono::Utc>, _>("started_at")
                == row.get::<chrono::DateTime<chrono::Utc>, _>("started_at")
        );
        sqlx::query("UPDATE app_builds SET started_at=now()-interval '16 minutes' WHERE id=$1")
            .bind(id)
            .execute(pool)
            .await?;
        ensure!(!defer_for_storage(pool, &retry, &shortage).await?);
        ensure!(failure_code(&error, true) == "docker_storage_low");
        Ok(())
    }

    /// The queued recheck's codes survive into the build record; an unreadable
    /// recheck is not reported as a revocation.
    #[test]
    fn queued_recheck_codes_are_recorded_as_they_are() {
        use crate::runtime_contract::{FailureCode, RuntimeFailure};
        for (code, recorded) in [
            (FailureCode::PermissionRevoked, "permission_revoked"),
            (FailureCode::UserDisabled, "user_disabled"),
            (FailureCode::DatabaseUnavailable, "database_unavailable"),
        ] {
            let error = anyhow::Error::from(RuntimeFailure::new(code));
            assert_eq!(failure_code(&error, false), recorded);
            assert_eq!(failure_code(&error, true), recorded);
        }
    }

    #[test]
    fn execution_scratch_is_private_unique_and_cleans_only_its_owned_directory() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let durable = root.path().join("work").join(id.to_string());
        std::fs::create_dir_all(&durable).unwrap();
        std::fs::write(durable.join("image.iid"), b"durable-recovery-id").unwrap();
        let first = ExecutionScratch::create(root.path(), id).unwrap();
        let second = ExecutionScratch::create(root.path(), id).unwrap();
        let first_path = first.path.clone();
        let second_path = second.path.clone();
        assert_ne!(first_path, second_path);
        assert_eq!(first_path.parent(), Some(root.path()));
        assert!(!first_path.starts_with(&durable));
        assert_eq!(
            std::fs::metadata(&first_path).unwrap().permissions().mode() & 0o777,
            0o700
        );
        std::fs::write(first_path.join("source"), b"first").unwrap();
        std::fs::write(second_path.join("source"), b"second").unwrap();
        let held = Arc::clone(&first);
        drop(first);
        assert!(first_path.exists());
        drop(held);
        assert!(!first_path.exists());
        assert_eq!(
            std::fs::read(second_path.join("source")).unwrap(),
            b"second"
        );
        assert_eq!(
            std::fs::read(durable.join("image.iid")).unwrap(),
            b"durable-recovery-id"
        );
        drop(second);
        assert!(!second_path.exists());
        assert!(durable.exists());

        let alias = root.path().join("alias");
        symlink(&durable, &alias).unwrap();
        assert!(ExecutionScratch::create(&alias, id).is_err());
        assert_eq!(std::fs::read_dir(&durable).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn canceled_execution_keeps_blocking_scratch_until_completion_and_isolates_next_attempt()
    {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let scratch = ExecutionScratch::create(root.path(), id).unwrap();
        let abandoned_path = scratch.path.clone();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let (finished_tx, finished_rx) = tokio::sync::oneshot::channel();
        let execution = tokio::spawn(async move {
            let blocking_scratch = Arc::clone(&scratch);
            tokio::task::spawn_blocking(move || {
                std::fs::write(blocking_scratch.path.join("source"), b"started").unwrap();
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(15)).unwrap();
                std::fs::write(blocking_scratch.path.join("source"), b"finished").unwrap();
                drop(blocking_scratch);
                finished_tx.send(()).unwrap();
            })
            .await
            .unwrap();
            drop(scratch);
        });
        tokio::time::timeout(Duration::from_secs(5), started_rx)
            .await
            .unwrap()
            .unwrap();
        execution.abort();
        assert!(execution.await.unwrap_err().is_cancelled());
        assert!(abandoned_path.exists());

        let resumed = ExecutionScratch::create(root.path(), id).unwrap();
        let resumed_path = resumed.path.clone();
        assert_ne!(resumed_path, abandoned_path);
        std::fs::write(resumed_path.join("source"), b"resumed-attempt").unwrap();
        release_tx.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(5), finished_rx)
            .await
            .unwrap()
            .unwrap();
        assert!(!abandoned_path.exists());
        assert_eq!(
            std::fs::read(resumed_path.join("source")).unwrap(),
            b"resumed-attempt"
        );
        drop(resumed);
        assert!(!resumed_path.exists());
    }

    #[test]
    fn build_diagnostics_only_name_recognized_final_engine_errors() {
        let mut tail = BuildDiagnostic::default();
        let error = |command: &str| {
            format!(
                "ERROR: failed to build: failed to solve: process \"/bin/sh -c {command}\" did not complete successfully: exit code: 101\r\n"
            )
        };
        for (command, expected) in [
            ("cargo test --locked --offline", Some("build_tests_failed")),
            ("pnpm typecheck", Some("build_typecheck_failed")),
            ("pnpm build", Some("build_web_failed")),
            (
                "cargo test --locked --offline --no-run",
                Some("build_compilation_failed"),
            ),
            (
                "cargo build --release --locked --offline",
                Some("build_compilation_failed"),
            ),
            ("cargo fmt --all --check", Some("build_format_failed")),
            ("other", None),
        ] {
            tail.push(&[b'x'; 9000]);
            tail.push(b"\n");
            for chunk in error(command).as_bytes().chunks(7) {
                tail.push(chunk);
            }
            assert!(tail.0.len() <= 4096);
            assert_eq!(tail.code(), expected);
        }
        tail.push(b"\n#12 5.00 ");
        tail.push(error("cargo test --locked --offline").as_bytes());
        assert_eq!(tail.code(), None);
        tail.push(b"test result: FAILED\nERROR: build interrupted\n");
        assert_eq!(tail.code(), None);
        assert_eq!(
            failure_code(
                &anyhow::anyhow!("build_tests_failed").context("build_failed"),
                false
            ),
            "build_tests_failed"
        );
    }

    #[test]
    fn recipe_uses_offline_checks_and_no_shared_compiled_cache() {
        assert!(RECIPE.contains("cargo fetch --locked"));
        let stages = [
            "cargo fmt --all --check",
            "cargo test --locked --offline --no-run",
            "cargo test --locked --offline",
            "cargo build --release --locked --offline",
        ];
        assert!(
            RECIPE
                .lines()
                .collect::<Vec<_>>()
                .windows(stages.len())
                .any(|lines| {
                    lines.iter().zip(stages).all(|(line, command)| {
                        line.strip_prefix("RUN --network=none ") == Some(command)
                    })
                })
        );
        assert!(RECIPE.contains("pnpm fetch --frozen-lockfile --ignore-scripts"));
        assert!(RECIPE.contains("RUN --network=none pnpm install --offline --frozen-lockfile"));
        assert!(
            RECIPE.contains("RUN --network=none pnpm typecheck\nRUN --network=none pnpm build\n")
        );
        assert!(!RECIPE.contains("--mount"));
        // Both compilers receive the complete verified snapshot, including
        // integration tests/build.rs and frontend public assets. Narrow COPY
        // lists can silently turn a real cargo test suite into zero tests.
        assert_eq!(RECIPE.lines().filter(|line| *line == "COPY . .").count(), 2);
        let mut stages = std::collections::BTreeSet::new();
        for line in RECIPE.lines().filter(|line| line.starts_with("FROM ")) {
            let tokens: Vec<_> = line.split_ascii_whitespace().collect();
            let base = tokens[1];
            assert!(stages.contains(base) || base.contains("@sha256:"), "{line}");
            if tokens.get(2) == Some(&"AS") {
                stages.insert(tokens[3]);
            }
        }
    }
    #[test]
    fn docker_has_only_fixed_environment_and_no_secret_mounts() {
        let command = docker_command(
            Path::new("/tmp/build-control"),
            &args(&["build", "/tmp/source"]),
        );
        let env: std::collections::BTreeMap<_, _> = command
            .as_std()
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert_eq!(env.len(), 5);
        assert_eq!(env["HOME"].as_deref(), Some("/tmp/build-control"));
        assert_eq!(
            env["DOCKER_CONFIG"].as_deref(),
            Some("/tmp/build-control/docker")
        );
        assert!(!env.contains_key("DATABASE_URL"));
        assert!(!env.contains_key("PROVISION_DATABASE_URL"));
        assert!(!env.contains_key("MIY_MASTER_KEY"));
    }
    #[test]
    fn extracts_all_four_docker_copy_streams_without_packaging_server_dependencies() {
        let tmp = tempfile::tempdir().unwrap();
        let package = tmp.path().join("image");
        std::fs::create_dir_all(package.join("server")).unwrap();
        std::fs::write(package.join("server/codec.mjs"), "private runtime").unwrap();
        for name in ["manifest.json", "build.json"] {
            std::fs::write(package.join(name), "{}").unwrap();
        }
        for directory in ["migrations", "ui"] {
            std::fs::create_dir(package.join(directory)).unwrap();
            std::fs::write(package.join(directory).join("file"), directory).unwrap();
        }
        let archive = tmp.path().join("artifact.tar");
        let mut output = std::fs::File::create(&archive).unwrap();
        for member in crate::runtime::IMAGE_CONTRACT_MEMBERS {
            let mut stream = tar::Builder::new(&mut output);
            let source = package.join(member);
            if source.is_dir() {
                stream.append_dir_all(member, source).unwrap();
            } else {
                stream.append_path_with_name(source, member).unwrap();
            }
            stream.finish().unwrap();
        }
        let result = tmp.path().join("export");
        extract_artifact(&archive, &result).unwrap();
        for name in ["manifest.json", "build.json", "migrations/file", "ui/file"] {
            assert_eq!(
                std::fs::read(result.join(name)).unwrap(),
                std::fs::read(package.join(name)).unwrap()
            );
        }
        assert!(!result.join("server").exists());
    }

    #[test]
    fn artifacts_reject_links_duplicates_and_unexpected_paths() {
        for (name, kind, duplicate) in [
            ("ui/link", b'2', false),
            ("manifest.json", b'0', true),
            ("secret", b'0', false),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("artifact.tar");
            let mut writer = tar::Builder::new(std::fs::File::create(&path).unwrap());
            for _ in 0..if duplicate { 2 } else { 1 } {
                let mut header = tar::Header::new_ustar();
                header.set_size(0);
                header.set_mode(0o644);
                header.set_entry_type(tar::EntryType::new(kind));
                header.set_cksum();
                writer
                    .append_data(&mut header, name, std::io::empty())
                    .unwrap();
            }
            writer.finish().unwrap();
            drop(writer);
            assert!(extract_artifact(&path, &tmp.path().join("out")).is_err());
        }
    }
    #[test]
    fn cleanup_requires_the_exact_job_label() {
        let id = Uuid::new_v4();
        assert!(!extraction_owned(&json!({}), id));
        assert!(!extraction_owned(
            &json!({"Config":{"Labels":{"org.miy.build.id":Uuid::new_v4().to_string()}}}),
            id
        ));
        assert!(extraction_owned(
            &json!({"Config":{"Labels":{"org.miy.build.id":id.to_string()}}}),
            id
        ));
    }
    #[test]
    fn validation_diagnostics_are_specific_and_do_not_expose_source_text() {
        let project = tempfile::tempdir().unwrap();
        let invalid = json!({"bundleVersion":bundle::VERSION,"protectedFiles":{}});
        std::fs::write(project.path().join("miy.bundle.json"), invalid.to_string()).unwrap();
        let error = bundle::verify_for_build(project.path()).unwrap_err();
        assert_eq!(
            failure_code(&error.context("source_validation_failed"), false),
            "protected_bundle_modified"
        );
        assert_eq!(
            failure_code(
                &anyhow::anyhow!("protected_bundle_modified: sdk/private.txt")
                    .context("source_validation_failed"),
                false
            ),
            "protected_bundle_modified"
        );
        assert_eq!(
            failure_code(
                &anyhow::anyhow!("source_sdk_inventory_mismatch")
                    .context("source_validation_failed"),
                false
            ),
            "source_sdk_modified"
        );
        assert_eq!(
            failure_code(
                &anyhow::anyhow!("parser copied user secret").context("source_validation_failed"),
                false
            ),
            "source_validation_failed"
        );
        assert_eq!(
            failure_code(
                &anyhow::anyhow!("build_timeout").context("build_compilation_failed"),
                false
            ),
            "build_timeout"
        );
        assert_eq!(
            failure_code(
                &anyhow::anyhow!("image missing").context("build_interrupted"),
                true
            ),
            "build_interrupted"
        );
    }
}
