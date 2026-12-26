use crate::{
    app_cli, cli_client,
    cli_error::{self, Category, CliError},
    cli_output::Outcome,
    source_archive::{MAX_SOURCE_BYTES, valid_digest},
};
use anyhow::{Result, ensure};
use clap::Subcommand;
use futures_util::StreamExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

#[derive(Subcommand)]
pub enum SourceCommand {
    /// Save the verified build archive of a release to a new local file.
    Download {
        #[arg(long)]
        release: Uuid,
        /// Path to a new tar file. The parent directory must exist.
        #[arg(long)]
        out: PathBuf,
    },
    /// Continue development from a release in a new, bound directory.
    /// No project code, Git actions or SDK upgrades are run.
    Checkout {
        #[arg(long)]
        release: Uuid,
        /// New directory under an existing parent. Existing paths are refused.
        #[arg(long)]
        out: PathBuf,
    },
    /// Restore a release from its original committed project or exact build tar.
    /// Use the global --project to select a different local project directory.
    Upload {
        #[arg(long)]
        release: Uuid,
        /// Use an existing build tar. Select the app explicitly with --app.
        #[arg(long)]
        archive: Option<PathBuf>,
    },
}

fn invalid_response() -> CliError {
    CliError::new(
        Category::Network,
        "invalid_release_source_response",
        "The server returned an invalid release source response.",
    )
}

async fn request(
    method: reqwest::Method,
    app: &str,
    release: Uuid,
) -> Result<reqwest::RequestBuilder> {
    ensure!(
        crate::contract::valid_id(app),
        CliError::new(
            Category::Usage,
            "invalid_app_id",
            "Use a valid app identifier."
        )
    );
    let session = app_cli::session()?;
    crate::cli_remote::require_features(&session, &["app.release-source.v1"]).await?;
    let session = crate::cli_login::refreshed(&session).await?;
    let client = cli_client::client(session.ca_file.as_deref(), 300)?;
    let url = format!(
        "{}/api/v1/apps/{app}/releases/{release}/source",
        session.origin
    );
    Ok(cli_client::authenticate(
        &session,
        client.request(method, url),
    ))
}

fn missing_app() -> CliError {
    CliError::new(
        Category::Usage,
        "app_required",
        "Select the app with the global --app option.",
    )
}

fn existing_output() -> CliError {
    CliError::new(
        Category::Conflict,
        "release_source_output_exists",
        "Select a new destination to avoid overwriting local data.",
    )
}

fn require_new_path(out: &Path) -> Result<&Path> {
    match std::fs::symlink_metadata(out) {
        Ok(_) => return Err(existing_output().into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(out
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new(".")))
}

async fn download(app: &str, release: Uuid, out: &Path) -> Result<Value> {
    let parent = require_new_path(out)?;
    let temp = tempfile::NamedTempFile::new_in(parent)?;
    let response = request(reqwest::Method::GET, app, release)
        .await?
        .send()
        .await?;
    if !response.status().is_success() {
        return cli_error::response(response).await;
    }
    let size = response
        .content_length()
        .filter(|size| (1..=MAX_SOURCE_BYTES).contains(size))
        .ok_or_else(invalid_response)?;
    let hash = response
        .headers()
        .get("x-miy-archive-sha256")
        .and_then(|value| value.to_str().ok())
        .filter(|value| valid_digest(value))
        .ok_or_else(invalid_response)?
        .to_owned();
    let mut stream = response.bytes_stream();
    let mut file = tokio::fs::File::from_std(temp.reopen()?);
    let mut digest = Sha256::new();
    let mut bytes = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        bytes += chunk.len() as u64;
        ensure!(bytes <= size, invalid_response());
        digest.update(&chunk);
        file.write_all(&chunk).await?;
    }
    ensure!(
        bytes == size && hex::encode(digest.finalize()) == hash,
        invalid_response()
    );
    file.sync_all().await?;
    drop(file);
    temp.persist_noclobber(out)
        .map_err(|error| -> anyhow::Error {
            if error.error.kind() == std::io::ErrorKind::AlreadyExists {
                existing_output().into()
            } else {
                error.error.into()
            }
        })?;
    Ok(json!({"appId":app,"releaseId":release,"archiveSha256":hash,"sizeBytes":size,"path":out}))
}

fn prepare_checkout(
    archive: &Path,
    stage: &Path,
    project: &Path,
    target: &crate::cli_app_instance::Binding,
) -> Result<Value> {
    crate::source_archive::extract(archive, stage)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(stage, std::fs::Permissions::from_mode(0o700))?;
    }
    let (_, version, _) = crate::source_archive::validate(stage, &target.app_key)?;
    let saved = crate::cli_guidance::preserve_release_guidance(stage)?;
    crate::cli_config::bind_project(stage)?;
    crate::cli_app_instance::store(stage, target, None)?;
    let setup = crate::agent_tools::setup_checkout(stage, project, &version)?;
    let mut next = vec![
        "Review the recovered source, agent instructions and any preserved guidance before trusting the project.",
        "Initialize a new Git repository here and commit the reviewed baseline. A build archive has no Git history.",
    ];
    if setup.is_none() {
        next.push("Run the global miy app upgrade from the clean project to update the older SDK and install project tools.");
    }
    next.push("Run miy app check --harness-only and miy app dev-context before development.");
    Ok(json!({
        "path":project, "appInstanceId":target.app_instance_id, "appKey":target.app_key,
        "bundleVersion":version, "availableBundleVersion":crate::bundle::VERSION,
        "upgradeRequired":setup.is_none(), "setup":setup, "preservedGuidance":saved,
        "next": next
    }))
}

async fn checkout(release: Uuid, out: &Path) -> Result<Outcome> {
    let parent = require_new_path(out)?.canonicalize()?;
    let name = out.file_name().ok_or_else(existing_output)?;
    let project = parent.join(name);
    require_new_path(&project)?;
    ensure!(project.to_str().is_some(), "checkout_path_not_utf8");
    let target = crate::cli_app_instance::selected(&app_cli::session()?).await?;
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let temp = builder.prefix(".miy-checkout-").tempdir_in(parent)?;
    let archive = temp.path().join("release.tar");
    let stage = temp.path().join("project");
    let source = download(&target.app_id, release, &archive).await?;
    let mut result = cli_error::validation(
        prepare_checkout(&archive, &stage, &project, &target),
        "release_source_checkout_invalid",
    )?;
    result["appId"] = source["appId"].clone();
    result["releaseId"] = source["releaseId"].clone();
    result["archiveSha256"] = source["archiveSha256"].clone();
    result["sizeBytes"] = source["sizeBytes"].clone();
    if let Err(error) = crate::platform::publish_directory(&stage, &project) {
        require_new_path(&project)?;
        return Err(error);
    }
    Ok(Outcome::Data(result))
}

async fn upload(app: &str, release: Uuid, archive: &Path) -> Result<Outcome> {
    crate::platform::reject_reparse(archive)?;
    let metadata = std::fs::symlink_metadata(archive)?;
    let size = metadata.len();
    ensure!(
        metadata.is_file() && (1..=MAX_SOURCE_BYTES).contains(&size),
        CliError::new(
            Category::Usage,
            "invalid_release_source_file",
            "Select a regular build tar file up to 64 MiB."
        )
    );
    let archive_hash = crate::source_archive::digest(archive)?;
    let response = request(reqwest::Method::PUT, app, release)
        .await?
        .header(reqwest::header::CONTENT_TYPE, "application/x-tar")
        .header(reqwest::header::CONTENT_LENGTH, size)
        .body(tokio::fs::File::open(archive).await?)
        .send()
        .await?;
    let result = cli_error::response(response).await?;
    ensure!(
        result["appId"] == app
            && result["releaseId"] == release.to_string()
            && result["archiveSha256"] == archive_hash
            && result["sizeBytes"] == size,
        invalid_response()
    );
    Ok(Outcome::Data(result))
}

pub async fn execute(command: SourceCommand) -> Result<Outcome> {
    match command {
        SourceCommand::Download { release, out } => {
            let app = app_cli::selected_app().await?;
            download(&app, release, &out).await.map(Outcome::Data)
        }
        SourceCommand::Checkout { release, out } => checkout(release, &out).await,
        SourceCommand::Upload {
            release,
            archive: Some(archive),
        } => {
            anyhow::ensure!(
                crate::cli_config::options().app.is_some()
                    || crate::cli_config::options().app_instance.is_some(),
                missing_app()
            );
            let app = app_cli::selected_app().await?;
            upload(&app, release, &archive).await
        }
        SourceCommand::Upload {
            release,
            archive: None,
        } => {
            let temp = tempfile::tempdir_in(crate::cli_config::ensure_root()?)?;
            let archive = temp.path().join("source.tar");
            let source = crate::cli_build::pack_source(Path::new("."), &archive)?;
            let app = crate::cli_app_instance::project(&app_cli::session()?, &source.manifest.id)
                .await?
                .app_id;
            match upload(&app, release, &archive).await {
                Err(err)
                    if Path::new("README.md").is_file()
                        && err.downcast_ref::<CliError>().is_some_and(|e| {
                            matches!(
                                e.code.as_str(),
                                "release_source_digest_mismatch" | "release_source_size_mismatch"
                            )
                        }) =>
                {
                    let legacy = temp.path().join("legacy.tar");
                    let original =
                        crate::source_archive::pack_committed(Path::new("."), &legacy, false)?;
                    ensure!(
                        original.source_commit == source.source_commit,
                        "source_changed_during_archive"
                    );
                    upload(&app, release, &legacy).await
                }
                result => result,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkout_cannot_replace_a_late_file_or_even_an_empty_directory() {
        let temp = tempfile::tempdir().unwrap();
        let stage = temp.path().join("staging");
        let project = temp.path().join("new project");
        std::fs::create_dir(&stage).unwrap();
        std::fs::write(stage.join("manifest.json"), "{}").unwrap();
        assert!(require_new_path(&project).is_ok());
        std::fs::write(&project, "existing").unwrap();
        assert!(crate::platform::publish_directory(&stage, &project).is_err());
        assert_eq!(std::fs::read_to_string(&project).unwrap(), "existing");
        std::fs::remove_file(&project).unwrap();
        std::fs::create_dir(&project).unwrap();
        assert!(crate::platform::publish_directory(&stage, &project).is_err());
        assert!(std::fs::read_dir(&project).unwrap().next().is_none());
        std::fs::remove_dir(&project).unwrap();
        crate::platform::publish_directory(&stage, &project).unwrap();
        assert!(project.join("manifest.json").is_file());
    }

    #[test]
    fn checkout_preserves_only_conflicting_local_guidance_for_review() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        std::fs::create_dir(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/API.md"), "old guidance").unwrap();
        std::fs::write(root.join("docs/notes.md"), "user notes").unwrap();
        assert!(crate::cli_guidance::preflight(root).is_err());
        let saved = crate::cli_guidance::preserve_release_guidance(root).unwrap();
        assert_eq!(saved, [".miy/release-guidance/docs/API.md"]);
        assert_eq!(
            std::fs::read_to_string(root.join(&saved[0])).unwrap(),
            "old guidance"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("docs/notes.md")).unwrap(),
            "user notes"
        );
        crate::cli_guidance::preflight(root).unwrap();
        std::fs::write(root.join("docs/API.md"), "other").unwrap();
        assert!(crate::cli_guidance::preserve_release_guidance(root).is_err());
        assert_eq!(
            std::fs::read_to_string(root.join(&saved[0])).unwrap(),
            "old guidance"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dangling_destination_is_a_conflict() {
        let temp = tempfile::tempdir().unwrap();
        let destination = temp.path().join("project");
        std::os::unix::fs::symlink(temp.path().join("missing"), &destination).unwrap();
        assert!(require_new_path(&destination).is_err());
    }
}
