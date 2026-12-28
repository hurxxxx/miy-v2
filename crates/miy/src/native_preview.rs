//! Run an application's native Rust binary; the CLI retains gateway credentials.
use crate::{
    app_cli,
    cli_error::{Category, CliError},
    identity, owned_process,
};
use anyhow::{Context, Result, ensure};
use std::{path::PathBuf, process::Stdio, time::Duration};
use uuid::Uuid;

// The run marker is written before launch, unlike the ready marker. Keep an
// advisory lock in the child even if the launcher is killed during startup.
// The parent never has to infer process ownership from a recycled PID.
#[cfg(unix)]
pub(super) fn inherit_run_lock(
    command: &mut tokio::process::Command,
    path: &std::path::Path,
) -> Result<()> {
    use std::os::unix::{fs::OpenOptionsExt, io::AsRawFd};
    let marker = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    ensure!(marker.metadata()?.is_file(), "invalid_preview_owner");
    marker.try_lock()?;
    // SAFETY: the closure owns the descriptor until exec. Only the child
    // clears its close-on-exec flag, using async-signal-safe fcntl.
    unsafe {
        command.pre_exec(move || {
            if libc::fcntl(marker.as_raw_fd(), libc::F_SETFD, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(())
}

pub fn build() -> Result<PathBuf> {
    let version = app_cli::output("rustc", &["-vV"])?;
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .context("rust_host_unavailable")?;
    ensure!(
        host.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "invalid_rust_host"
    );
    let cargo = crate::app_cargo::ProjectCargo::current()?;
    cargo.run(&["build", "--locked", "--bin", "miy-app", "--target", host])?;
    let executable = cargo
        .target_directory
        .join(host)
        .join("debug")
        .join(format!("miy-app{}", std::env::consts::EXE_SUFFIX));
    ensure!(
        executable.is_file(),
        CliError::new(
            Category::Environment,
            "native_backend_missing",
            "Cargo did not produce the native application executable."
        )
    );
    Ok(executable)
}

pub struct Backend {
    child: tokio::process::Child,
    _guard: owned_process::Guard,
    pub port: i32,
    pub secret: String,
    pub installation: Uuid,
    pub release: Uuid,
}

impl Backend {
    pub async fn start(
        executable: &std::path::Path,
        database_url: &str,
        installation: Uuid,
        platform_origin: &str,
    ) -> Result<Self> {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let secret = identity::random();
        let release = Uuid::new_v4();
        let mut command = tokio::process::Command::new(executable);
        command
            .env("DATABASE_URL", database_url)
            .env("MIY_GATEWAY_SECRET", &secret)
            .env("MIY_INSTALLATION_ID", installation.to_string())
            .env("MIY_RELEASE_ID", release.to_string())
            .env("MIY_CORE_ORIGIN", platform_origin)
            .env("MIY_CORE_ALLOW_HTTP", "1")
            .env("MIY_BIND_ADDR", format!("127.0.0.1:{port}"))
            .stdin(Stdio::null())
            .stdout(Stdio::from(std::io::stderr()))
            .stderr(Stdio::inherit());
        #[cfg(unix)]
        inherit_run_lock(&mut command, ".miy/preview-run.json".as_ref())?;
        drop(listener);
        let (child, guard) = owned_process::spawn(&mut command).await?;
        drop(command);
        #[cfg(unix)]
        app_cli::save(
            ".miy/preview-backend.json",
            &serde_json::json!({"runtime":"native", "backendPid":child.id(), "backendPort":port}),
        )?;
        let mut backend = Self {
            child,
            _guard: guard,
            port: i32::from(port),
            secret,
            installation,
            release,
        };
        // Release-aware health checks cannot mistake another process for this app.
        let ready = crate::docker::healthy(backend.port, release).await;
        if ready.is_err() {
            backend.stop().await?;
        }
        ready?;
        Ok(backend)
    }

    pub async fn exited(&mut self) -> Result<()> {
        let status = self.child.wait().await?;
        Err(CliError::new(
            Category::Environment,
            "native_backend_exited",
            "The native application stopped. Inspect its diagnostic output.",
        )
        .with_details(serde_json::json!({"exitCode":status.code()}))
        .into())
    }

    pub async fn stop(&mut self) -> Result<()> {
        if self.child.try_wait()?.is_none() {
            self.child.start_kill()?;
            tokio::time::timeout(Duration::from_secs(5), self.child.wait())
                .await
                .context("native_backend_shutdown_pending")??;
        }
        Ok(())
    }
}
