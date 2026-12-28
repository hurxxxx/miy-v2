//! Committed source transfer and durable observation of server Docker builds.
use crate::{
    app_cli::{self, Session},
    cli_config,
    cli_error::{Category, CliError},
    cli_output::{Outcome, OutputMode},
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

const MAX_SOURCE: u64 = crate::source_archive::MAX_SOURCE_BYTES;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServerBuildReceipt {
    pub context: String,
    pub origin: String,
    pub user_id: String,
    pub job_id: Uuid,
    pub app_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_instance_id: Option<Uuid>,
    pub version: String,
    pub bundle_version: String,
    pub source_commit: String,
    pub archive_hash: String,
    pub platform: String,
    pub image_id: String,
}

impl ServerBuildReceipt {
    pub(crate) fn matches_target(&self, target: &crate::cli_app_instance::Binding) -> bool {
        self.app_id == target.app_id
            && self.app_key.is_some() == self.app_instance_id.is_some()
            && self
                .app_instance_id
                .is_none_or(|id| id == target.app_instance_id)
            && self
                .app_key
                .as_deref()
                .is_none_or(|key| key == target.app_key)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    schema_version: u32,
    request_id: Uuid,
    context: String,
    origin: String,
    user_id: String,
    app_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app_instance_id: Option<Uuid>,
    version: String,
    bundle_version: String,
    source_commit: String,
    archive_hash: String,
    size_bytes: u64,
    platform: String,
    project_root: PathBuf,
    input_hash: String,
    submission_status: String,
    job_id: Option<Uuid>,
    sequence: u64,
}

fn hex(value: &str, length: usize) -> bool {
    value.len() == length && value.bytes().all(|b| b.is_ascii_hexdigit())
}
fn directory() -> Result<PathBuf> {
    let path = cli_config::ensure_root()?.join("build-journal");
    crate::platform::reject_reparse(&path)?;
    std::fs::create_dir_all(&path)?;
    Ok(path)
}
fn archive_path(id: Uuid) -> Result<PathBuf> {
    Ok(directory()?.join(format!("{id}.tar")))
}
fn discard_archive(entry: &Entry) {
    // Keep a confirmed remote result usable even if the OS temporarily keeps
    // the file busy. A later observation of the same request retries cleanup.
    let removed = archive_path(entry.request_id).and_then(|path| {
        crate::platform::reject_reparse(&path)?;
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    });
    if removed.is_err() {
        eprintln!(
            "warning: could not remove the local source archive for build request {}",
            entry.request_id
        );
    }
}
fn record_path(id: Uuid) -> Result<PathBuf> {
    Ok(directory()?.join(format!("{id}.json")))
}
fn save(entry: &Entry) -> Result<()> {
    crate::platform::write_private(
        &record_path(entry.request_id)?,
        &serde_json::to_vec_pretty(entry)?,
    )?;
    if let Some(id) = entry.job_id {
        crate::platform::write_private(
            &directory()?.join(format!("job-{id}.json")),
            &serde_json::to_vec(&json!({"requestId":entry.request_id}))?,
        )?;
    }
    Ok(())
}
fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    crate::platform::reject_reparse(path)?;
    match std::fs::metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
        Ok(meta) if !meta.is_file() || meta.len() > 512 * 1024 => Err(CliError::new(
            Category::Environment,
            "invalid_build_journal",
            "The private build recovery record is invalid.",
        )
        .into()),
        Ok(_) => Ok(Some(std::fs::read(path)?)),
    }
}
fn reference(path: &Path) -> Result<Option<Uuid>> {
    read(path)?
        .map(|bytes| {
            let value: Value = serde_json::from_slice(&bytes)?;
            value["requestId"]
                .as_str()
                .and_then(|v| Uuid::parse_str(v).ok())
                .filter(|id| !id.is_nil())
                .ok_or_else(|| {
                    CliError::new(
                        Category::Environment,
                        "invalid_build_journal",
                        "The build recovery index is invalid.",
                    )
                    .into()
                })
        })
        .transpose()
}
fn input_hash(entry: &Entry) -> Result<String> {
    let mut input = json!({
        "context":entry.context,"origin":entry.origin,"userId":entry.user_id,
        "appId":entry.app_id,"version":entry.version,"bundleVersion":entry.bundle_version,
        "sourceCommit":entry.source_commit,"archiveHash":entry.archive_hash,
        "sizeBytes":entry.size_bytes,"platform":entry.platform,"projectRoot":entry.project_root,
    });
    if let Some(uuid) = entry.app_instance_id {
        input["appInstanceId"] = json!(uuid);
        input["appKey"] = json!(entry.app_key);
    }
    Ok(crate::contract::hash(serde_json::to_vec(&input)?))
}
fn validate_entry(entry: &Entry, session: &Session) -> Result<()> {
    let (context, user) = crate::cli_journal::actor(session)?;
    if entry.context != context || entry.origin != session.origin || entry.user_id != user {
        return Err(CliError::new(
            Category::Conflict,
            "build_identity_mismatch",
            "Select the original context and authenticated user before resuming this build.",
        )
        .into());
    }
    if entry.schema_version != 1
        || entry.request_id.is_nil()
        || entry.job_id.is_some_and(|id| id.is_nil())
        || !crate::contract::valid_id(&entry.app_id)
        || entry.app_key.is_some() != entry.app_instance_id.is_some()
        || entry
            .app_key
            .as_deref()
            .is_some_and(|key| !crate::contract::valid_id(key))
        || entry.app_instance_id.is_some_and(|id| id.is_nil())
        || !hex(&entry.source_commit, 40)
        || !hex(&entry.archive_hash, 64)
        || !(1..=MAX_SOURCE).contains(&entry.size_bytes)
        || !matches!(entry.platform.as_str(), "linux/amd64" | "linux/arm64")
        || !entry.project_root.is_absolute()
        || input_hash(entry)? != entry.input_hash
        || !matches!(
            entry.submission_status.as_str(),
            "prepared" | "sending" | "accepted" | "rejected"
        )
    {
        return Err(CliError::new(
            Category::Environment,
            "invalid_build_journal",
            "The saved build input is invalid or has changed.",
        )
        .into());
    }
    if cli_config::options()
        .app
        .as_deref()
        .is_some_and(|app| app != entry.app_id && Some(app) != entry.app_key.as_deref())
        || cli_config::options()
            .app_instance
            .is_some_and(|id| entry.app_instance_id.is_some_and(|bound| bound != id))
    {
        return Err(CliError::new(
            Category::Conflict,
            "resume_target_mismatch",
            "The selected app does not match the saved build.",
        )
        .into());
    }
    Ok(())
}
fn load(session: &Session, id: Uuid) -> Result<Option<Entry>> {
    let bytes = if let Some(bytes) = read(&record_path(id)?)? {
        Some(bytes)
    } else if let Some(request) = reference(&directory()?.join(format!("job-{id}.json")))? {
        read(&record_path(request)?)?
    } else {
        None
    };
    bytes
        .map(|bytes| {
            let entry: Entry = serde_json::from_slice(&bytes).map_err(|_| {
                CliError::new(
                    Category::Environment,
                    "invalid_build_journal",
                    "The private build recovery record is invalid.",
                )
            })?;
            validate_entry(&entry, session)?;
            Ok(entry)
        })
        .transpose()
}
fn recovery(entry: &Entry, category: Category, code: &str, message: &str) -> anyhow::Error {
    let (flag, selector) = entry
        .app_instance_id
        .map_or(("--app", entry.app_id.clone()), |uuid| {
            ("--app-instance", uuid.to_string())
        });
    CliError::new(category,code,message)
        .with_details(json!({"requestId":entry.request_id,"jobId":entry.job_id,"remoteWorkCancelled":false,"byteRangeResume":false}))
        .with_recovery("miy",&["--context",&entry.context,flag,&selector,"job","resume",&entry.request_id.to_string(),"--environment","dev"]).into()
}
fn rejected(entry: &Entry, category: Category, code: &str, message: &str) -> anyhow::Error {
    let (flag, selector) = entry
        .app_instance_id
        .map_or(("--app", entry.app_id.clone()), |uuid| {
            ("--app-instance", uuid.to_string())
        });
    CliError::new(category, code, message)
        .with_details(json!({"requestId":entry.request_id,"jobId":null}))
        .with_recovery(
            "miy",
            &["--context", &entry.context, flag, &selector, "app", "build"],
        )
        .into()
}
fn confirmed_absence(entry: &Entry, lookup_error: &anyhow::Error) -> bool {
    entry.submission_status == "rejected"
        && entry.job_id.is_none()
        && crate::cli_error::classify(lookup_error).category == Category::NotFound
}
fn job_id(job: &Value) -> Result<Uuid> {
    job["id"]
        .as_str()
        .and_then(|v| Uuid::parse_str(v).ok())
        .filter(|id| !id.is_nil())
        .ok_or_else(|| {
            CliError::new(
                Category::Network,
                "invalid_build_response",
                "The server returned an invalid build identifier.",
            )
            .into()
        })
}
fn validate_job(session: &Session, job: &Value, id: Option<Uuid>) -> Result<()> {
    let (_, user) = crate::cli_journal::actor(session)?;
    let actual = job_id(job)?;
    if id.is_some_and(|id| id != actual)
        || job["action"] != "build"
        || job["environment"] != "dev"
        || job["actor"] != user
        || job["userId"] != user
        || !job["appId"].as_str().is_some_and(crate::contract::valid_id)
        || !job["sourceCommit"].as_str().is_some_and(|v| hex(v, 40))
        || !job["archiveHash"].as_str().is_some_and(|v| hex(v, 64))
        || !job["sizeBytes"]
            .as_u64()
            .is_some_and(|v| (1..=MAX_SOURCE).contains(&v))
        || !matches!(
            job["platform"].as_str(),
            Some("linux/amd64" | "linux/arm64")
        )
        || !matches!(
            job["status"].as_str(),
            Some("receiving" | "queued" | "running" | "succeeded" | "failed")
        )
    {
        return Err(CliError::new(
            Category::Network,
            "build_response_mismatch",
            "The returned build does not match the authenticated actor, target, or build contract.",
        )
        .into());
    }
    if job["status"] == "succeeded"
        && (!job["imageId"]
            .as_str()
            .is_some_and(crate::runtime_contract::valid_image_id)
            || job["version"].as_str().is_none()
            || job["bundleVersion"].as_str().is_none())
    {
        return Err(CliError::new(
            Category::Network,
            "invalid_build_result",
            "The completed build has no valid immutable image receipt.",
        )
        .into());
    }
    Ok(())
}
fn validate_bound(
    session: &Session,
    entry: &Entry,
    job: &Value,
    request_bound: bool,
) -> Result<()> {
    validate_entry(entry, session)?;
    validate_job(session, job, entry.job_id)?;
    if job["appId"] != entry.app_id
        || job["sourceCommit"] != entry.source_commit
        || job["archiveHash"] != entry.archive_hash
        || job["platform"] != entry.platform
        || job["sizeBytes"] != entry.size_bytes
        || (request_bound && job["requestId"] != entry.request_id.to_string())
        || (!job["version"].is_null() && job["version"] != entry.version)
        || (!job["bundleVersion"].is_null() && job["bundleVersion"] != entry.bundle_version)
    {
        return Err(recovery(
            entry,
            Category::Network,
            "build_receipt_mismatch",
            "The server build receipt differs from the saved source and request identity.",
        ));
    }
    Ok(())
}
fn bind(session: &Session, entry: &mut Entry, job: &Value, request_bound: bool) -> Result<()> {
    validate_bound(session, entry, job, request_bound)?;
    entry.job_id = Some(job_id(job)?);
    entry.submission_status = "accepted".into();
    save(entry)?;
    if job["status"] != "receiving" {
        discard_archive(entry);
    }
    Ok(())
}
async fn lookup(session: &Session, entry: &Entry) -> Result<Value> {
    let job = app_cli::api(
        session,
        &format!(
            "/api/v1/apps/{}/build-requests/{}",
            entry.app_id, entry.request_id
        ),
        None,
    )
    .await?;
    validate_bound(session, entry, &job, true)?;
    Ok(job)
}
async fn send(session: &Session, entry: &mut Entry) -> Result<Value> {
    let path = archive_path(entry.request_id)?;
    crate::platform::reject_reparse(&path)?;
    let mut file=std::fs::File::open(&path).map_err(|_|recovery(entry,Category::Environment,"build_source_unavailable","The original source archive is missing. Recover the accepted request before creating a new build."))?;
    if !file.metadata()?.is_file() || file.metadata()?.len() != entry.size_bytes {
        return Err(recovery(
            entry,
            Category::Conflict,
            "build_source_changed",
            "The saved source archive no longer matches this build.",
        ));
    }
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    if hex::encode(hasher.finalize()) != entry.archive_hash {
        return Err(recovery(
            entry,
            Category::Conflict,
            "build_source_changed",
            "The saved source archive no longer matches this build.",
        ));
    }
    drop(file);
    let session = crate::cli_login::refreshed(session).await?;
    let request = crate::cli_client::client(session.ca_file.as_deref(), 300)?
        .post(format!(
            "{}/api/v1/apps/{}/builds",
            session.origin, entry.app_id
        ))
        .header("content-type", "application/x-tar")
        .header("content-length", entry.size_bytes)
        .header("x-miy-source-commit", &entry.source_commit)
        .header("x-miy-archive-sha256", &entry.archive_hash)
        .header("x-miy-platform", &entry.platform)
        .header("x-miy-request-id", entry.request_id.to_string())
        .body(tokio::fs::File::open(path).await?);
    entry.submission_status = "sending".into();
    save(entry)?;
    let result = tokio::select! {
        result=crate::cli_client::authenticate(&session,request).send()=>Some(result),
        _=tokio::signal::ctrl_c()=>None,
    };
    let Some(result) = result else {
        return Err(recovery(
            entry,
            Category::Interrupted,
            "build_upload_interrupted",
            "Stopped source transfer; resume the saved request to discover or complete its upload.",
        ));
    };
    let result = match result {
        Ok(response) => crate::cli_error::response(response).await,
        Err(error) => Err(crate::cli_error::transport(error).into()),
    };
    match result {
        Ok(job) => {
            bind(&session, entry, &job, true)?;
            Ok(job)
        }
        Err(error) => {
            let failure = crate::cli_error::classify(&error);
            if matches!(
                failure.category,
                Category::Usage
                    | Category::Auth
                    | Category::Forbidden
                    | Category::NotFound
                    | Category::Conflict
            ) {
                entry.submission_status = "rejected".into();
                save(entry)?;
                // The receiver may return an HTTP error after reserving a job.
                // Only a negative request lookup confirms a pre-admission rejection.
                match lookup(&session, entry).await {
                    Err(error) if confirmed_absence(entry, &error) => {
                        discard_archive(entry);
                        return Err(rejected(
                            entry,
                            failure.category,
                            &failure.code,
                            &failure.message,
                        ));
                    }
                    Ok(job) => bind(&session, entry, &job, true)?,
                    Err(_) => {}
                }
            }
            Err(recovery(
                entry,
                failure.category,
                &failure.code,
                &failure.message,
            ))
        }
    }
}
fn receipt(entry: &Entry, job: &Value) -> Result<ServerBuildReceipt> {
    Ok(ServerBuildReceipt {
        context: entry.context.clone(),
        origin: entry.origin.clone(),
        user_id: entry.user_id.clone(),
        job_id: job_id(job)?,
        app_id: entry.app_id.clone(),
        app_key: entry.app_key.clone(),
        app_instance_id: entry.app_instance_id,
        version: entry.version.clone(),
        bundle_version: entry.bundle_version.clone(),
        source_commit: entry.source_commit.clone(),
        archive_hash: entry.archive_hash.clone(),
        platform: entry.platform.clone(),
        image_id: job["imageId"]
            .as_str()
            .ok_or_else(|| {
                CliError::new(
                    Category::Network,
                    "invalid_build_result",
                    "The completed build has no immutable image ID.",
                )
            })?
            .into(),
    })
}
fn materialize(entry: &Entry, job: &Value) -> Result<Value> {
    let mut result = job.clone();
    let receipt = receipt(entry, job)?;
    result["serverBuild"] = serde_json::to_value(&receipt)?;
    crate::platform::reject_reparse(&entry.project_root)?;
    let mut git = crate::platform::command("git", &["rev-parse", "HEAD"])?;
    git.current_dir(&entry.project_root);
    let head = crate::owned_process::output(&mut git)?;
    let manifest = std::fs::read(entry.project_root.join("manifest.json"))
        .ok()
        .and_then(|v| serde_json::from_slice::<crate::contract::Manifest>(&v).ok());
    let binding = crate::cli_app_instance::local(&entry.project_root)?;
    if binding.as_ref().is_some_and(|b| {
        b.app_id != entry.app_id
            || b.origin != entry.origin
            || entry
                .app_instance_id
                .is_some_and(|uuid| b.app_instance_id != uuid)
    }) || !head.status.success()
        || String::from_utf8_lossy(&head.stdout).trim() != entry.source_commit
        || !manifest.is_some_and(|m| {
            m.id == entry.app_key.as_deref().unwrap_or(&entry.app_id) && m.version == entry.version
        })
    {
        result["metadataWritten"] = json!(false);
        result["metadataReason"] = json!("project_revision_changed");
        return Ok(result);
    }
    let dist = entry.project_root.join("dist");
    crate::platform::reject_reparse(&dist)?;
    std::fs::create_dir_all(&dist)?;
    let build = json!({"bundleVersion":entry.bundle_version,"sourceCommit":entry.source_commit,"appId":entry.app_key.as_deref().unwrap_or(&entry.app_id),"appInstanceId":entry.app_instance_id,"version":entry.version});
    let image = json!({"bundleVersion":entry.bundle_version,"sourceCommit":entry.source_commit,"appId":entry.app_id,"version":entry.version,
        "appKey":entry.app_key,"appInstanceId":entry.app_instance_id,"platform":entry.platform,"imageId":receipt.image_id,"serverBuild":receipt});
    crate::platform::write_private(
        &dist.join("build.json"),
        &serde_json::to_vec_pretty(&build)?,
    )?;
    crate::platform::write_private(
        &dist.join("image.json"),
        &serde_json::to_vec_pretty(&image)?,
    )?;
    result["metadataWritten"] = json!(true);
    Ok(result)
}

/// The receipt is local evidence. The deploy path independently verifies the issuing server job.
pub(crate) async fn local_build_status(
    session: &Session,
    target: &crate::cli_app_instance::Binding,
    can_inspect_job: bool,
) -> Value {
    let path = Path::new("dist/image.json");
    if crate::cli_guidance::safe_target(Path::new("."), "dist/image.json").is_err()
        || std::fs::metadata(path).is_ok_and(|m| m.len() > 128 * 1024)
    {
        return json!({"status":"invalid"});
    }
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return json!({"status":"missing"}),
        Err(_) => return json!({"status":"invalid"}),
    };
    let image: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let Some(receipt) = image
        .get("serverBuild")
        .and_then(|v| serde_json::from_value::<ServerBuildReceipt>(v.clone()).ok())
    else {
        return json!({"status":"invalid"});
    };
    let head = app_cli::output("git", &["rev-parse", "HEAD"]).ok();
    let clean = app_cli::output("git", &["status", "--porcelain"]).is_ok_and(|v| v.is_empty());
    let matches = validate_receipt_identity(
        &receipt,
        session,
        &target.app_id,
        image["imageId"].as_str().unwrap_or_default(),
    )
    .is_ok()
        && receipt.matches_target(target)
        && clean
        && head.as_deref() == Some(receipt.source_commit.as_str());
    if !matches {
        return json!({"status":"stale"});
    }
    let verification = if can_inspect_job {
        match verify_receipt(session, &receipt).await {
            Ok(()) => "verified",
            Err(error) => match crate::cli_error::classify(&error).category {
                Category::Forbidden | Category::NotFound => "unavailable",
                Category::Conflict => "mismatch",
                _ => "unknown",
            },
        }
    } else {
        "requiresBuildAccess"
    };
    json!({"status":"matchesCheckout","serverVerification":verification,"jobId":receipt.job_id,"sourceCommit":receipt.source_commit})
}

pub fn validate_receipt_identity(
    receipt: &ServerBuildReceipt,
    session: &Session,
    app: &str,
    image: &str,
) -> Result<()> {
    let (context, user) = crate::cli_journal::actor(session)?;
    if receipt.context != context
        || receipt.origin != session.origin
        || receipt.user_id != user
        || receipt.app_id != app
        || receipt.image_id != image
        || receipt.app_key.is_some() != receipt.app_instance_id.is_some()
        || receipt.app_instance_id.is_some_and(|id| id.is_nil())
        || receipt.job_id.is_nil()
        || !hex(&receipt.source_commit, 40)
        || !hex(&receipt.archive_hash, 64)
        || !crate::runtime_contract::valid_image_id(&receipt.image_id)
        || !matches!(receipt.platform.as_str(), "linux/amd64" | "linux/arm64")
    {
        return Err(CliError::new(
            Category::Conflict,
            "server_build_identity_mismatch",
            "The server build receipt belongs to another context, actor, app, or image.",
        )
        .into());
    }
    Ok(())
}
pub async fn verify_receipt(session: &Session, receipt: &ServerBuildReceipt) -> Result<()> {
    validate_receipt_identity(receipt, session, &receipt.app_id, &receipt.image_id)?;
    let job = app_cli::api(session, &format!("/api/v1/builds/{}", receipt.job_id), None).await?;
    validate_job(session, &job, Some(receipt.job_id))?;
    if job["status"] != "succeeded"
        || job["appId"] != receipt.app_id
        || job["imageId"] != receipt.image_id
        || job["sourceCommit"] != receipt.source_commit
        || job["archiveHash"] != receipt.archive_hash
        || job["platform"] != receipt.platform
        || job["version"] != receipt.version
        || job["bundleVersion"] != receipt.bundle_version
    {
        return Err(CliError::new(
            Category::Conflict,
            "server_build_not_ready",
            "The server has no successful build matching this immutable image receipt.",
        )
        .into());
    }
    Ok(())
}

pub(crate) fn pack_source(root: &Path, archive: &Path) -> Result<crate::source_archive::Packed> {
    crate::source_archive::pack(root, archive).map_err(|error| {
        let code = error.to_string();
        if code=="unsupported_permission" {
            return crate::app_cli::unsupported_permission().into();
        }
        let category = if matches!(code.as_str(), "commit_source_before_building" | "source_changed_during_archive") { Category::Conflict } else { Category::Environment };
        CliError::new(category, crate::cli_error::safe_code(&code).unwrap_or("invalid_build_source"),
            "Prepare a clean committed application with intact SDK/components before packaging its source.").into()
    })
}

/// True only when Git confirms that this server source is in the checked-out history.
pub(crate) fn source_in_local_history(commit: &str) -> Option<bool> {
    if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let git = |args: &[&str]| std::process::Command::new("git").args(args).output().ok();
    if !git(&["rev-parse", "--verify", "HEAD"])?.status.success() {
        return None;
    }
    Some(
        git(&["merge-base", "--is-ancestor", commit, "HEAD"])?
            .status
            .success(),
    )
}

fn entry_for_source(
    session: &Session,
    request_id: Uuid,
    required: &str,
    root: PathBuf,
    target: crate::cli_app_instance::Binding,
    packed: crate::source_archive::Packed,
) -> Result<Entry> {
    let (context, user) = crate::cli_journal::actor(session)?;
    let mut entry = Entry {
        schema_version: 1,
        request_id,
        context: context.into(),
        origin: session.origin.clone(),
        user_id: user.into(),
        app_id: target.app_id,
        app_key: Some(packed.manifest.id),
        app_instance_id: Some(target.app_instance_id),
        version: packed.manifest.version,
        bundle_version: packed.bundle_version,
        source_commit: packed.source_commit,
        archive_hash: packed.archive_hash,
        size_bytes: packed.size_bytes,
        platform: required.into(),
        project_root: root,
        input_hash: String::new(),
        submission_status: "prepared".into(),
        job_id: None,
        sequence: 0,
    };
    entry.input_hash = input_hash(&entry)?;
    validate_entry(&entry, session)?;
    Ok(entry)
}

pub async fn execute(no_wait: bool, timeout: u64) -> Result<Outcome> {
    let session = app_cli::session()?;
    let capabilities = crate::cli_remote::require_features(&session, &["app.builds.v1"]).await?;
    let required = capabilities["runtimePlatform"]
        .as_str()
        .filter(|p| matches!(*p, "linux/amd64" | "linux/arm64"))
        .ok_or_else(|| {
            CliError::new(
                Category::Environment,
                "unsupported_runtime_platform",
                "The server must advertise a supported Linux build platform.",
            )
        })?;
    let request_id = Uuid::new_v4();
    let archive = archive_path(request_id)?;
    let root = std::env::current_dir()?.canonicalize()?;
    let packed = pack_source(&root, &archive)?;
    // Until the journal and its input index are durable, no request can use
    // this new archive for recovery. Drop it on every early exit.
    let mut archive = tempfile::TempPath::try_from_path(archive)?;
    crate::app_harness::api_handlers::check(&root, &packed.manifest)?;
    let target = crate::cli_app_instance::project(&session, &packed.manifest.id).await?;
    if let Ok(detail) =
        app_cli::api(&session, &format!("/api/v1/apps/{}", target.app_id), None).await
        && let Some(items) = detail["installations"].as_array()
    {
        for item in items {
            if let Some(commit) = item["sourceCommit"].as_str()
                && source_in_local_history(commit) == Some(false)
            {
                eprintln!(
                    "warning: deployed {} source {commit} is outside this checkout's history. Review app status and app source download before deployment.",
                    item["environment"].as_str().unwrap_or("")
                );
            }
        }
    }
    if !packed.excluded.is_empty() {
        // The server builds only the application source set. Say which committed
        // files it will not see, so a build that needs one does not fail silently.
        let shown: Vec<_> = packed
            .excluded
            .iter()
            .take(10)
            .map(String::as_str)
            .collect();
        eprintln!(
            "note: {} committed file(s) are outside the server build source and were not sent: {}{}",
            packed.excluded.len(),
            shown.join(", "),
            if packed.excluded.len() > shown.len() {
                ", ..."
            } else {
                ""
            }
        );
    }
    let mut entry = entry_for_source(&session, request_id, required, root, target, packed)?;
    let lock = crate::cli_journal::operation_lock(&entry.input_hash).await?;
    let head = directory()?.join(format!("head-{}.json", entry.input_hash));
    if let Some(id) = reference(&head)? {
        let mut previous = load(&session, id)?.ok_or_else(|| {
            CliError::new(
                Category::Environment,
                "build_journal_missing",
                "The existing build recovery record is missing.",
            )
        })?;
        let found = lookup(&session, &previous).await;
        let new_attempt = match &found {
            Ok(job) => job["status"] == "failed",
            Err(error) => confirmed_absence(&previous, error),
        };
        if !new_attempt {
            drop(archive);
            let job = recover_job(&session, &mut previous, found, false).await?;
            drop(lock);
            return build_outcome(&session, previous, job, no_wait, timeout).await;
        }
        discard_archive(&previous);
    }
    save(&entry)?;
    crate::platform::write_private(
        &head,
        &serde_json::to_vec(&json!({"requestId":entry.request_id}))?,
    )?;
    archive.disable_cleanup(true);
    let sent = send(&session, &mut entry).await;
    let job = match sent {
        Ok(job) => job,
        Err(error) if crate::cli_error::classify(&error).category == Category::Network => {
            let job=lookup(&session,&entry).await.map_err(|_|recovery(&entry,Category::Network,"build_submission_unknown","The source upload acknowledgement was lost; resume the saved request before starting another build."))?;
            bind(&session, &mut entry, &job, true)?;
            job
        }
        Err(error) => return Err(error),
    };
    drop(lock);
    build_outcome(&session, entry, job, no_wait, timeout).await
}
async fn build_outcome(
    session: &Session,
    entry: Entry,
    job: Value,
    no_wait: bool,
    timeout: u64,
) -> Result<Outcome> {
    if no_wait {
        finish_or_pending(session, Some(&entry), job)
    } else {
        observe(session, Some(entry), job, timeout, OutputMode::Json, None).await
    }
}
fn finish_or_pending(session: &Session, entry: Option<&Entry>, job: Value) -> Result<Outcome> {
    if let Some(entry) = entry {
        validate_bound(session, entry, &job, false)?;
        if matches!(job["status"].as_str(), Some("succeeded" | "failed")) {
            discard_archive(entry);
        }
    } else {
        validate_job(session, &job, None)?;
    }
    if job["status"] == "failed" {
        let code = job["errorCode"]
            .as_str()
            .and_then(crate::cli_error::safe_code)
            .unwrap_or("remote_build_failed");
        if code == "job_cancelled" {
            return Err(CliError::new(
                Category::Conflict,
                code,
                "The dev build was cancelled before the worker started.",
            )
            .with_details(json!({"jobId":job["id"]}))
            .into());
        }
        let failed_stage = match code {
            "build_typecheck_failed" => Some(
                "Server-side web type checking failed. Inspect the build logs and run pnpm typecheck locally. Fix and commit the change before rebuilding.",
            ),
            "build_web_failed" => Some(
                "The server could not build the web app. Inspect the build logs and run pnpm build locally. Fix and commit the change before rebuilding.",
            ),
            "build_failed" => Some(
                "The server build failed. Inspect the build logs to identify the failed step before starting another build.",
            ),
            "build_tests_failed" => Some(
                "The server-side Rust test step failed, which can include compiling documentation tests. Inspect the failing test in the build logs and run cargo test --locked locally. Fix and commit the change before running miy app build again.",
            ),
            "build_format_failed" => Some(
                "Server-side Rust formatting check failed. Run cargo fmt --all, review the diff and commit the correction before rebuilding.",
            ),
            "build_compilation_failed" => Some(
                "Server-side Rust compilation failed. Inspect the compiler diagnostics in the build logs. Fix and commit the change before rebuilding.",
            ),
            _ => None,
        };
        if let Some(message) = failed_stage {
            let id = job_id(&job)?.to_string();
            return Err(CliError::new(Category::RemoteFailure, code, message)
                .with_details(json!({"jobId":job["id"],"requestId":entry.map(|e| e.request_id)}))
                .with_recovery(
                    "miy",
                    &[
                        "--context",
                        session.context.as_deref().context("context_required")?,
                        "job",
                        "logs",
                        &id,
                    ],
                )
                .into());
        }
        if code == "docker_storage_low" {
            let id = job_id(&job)?.to_string();
            return Err(CliError::new(Category::RemoteFailure, code,
                "The build server has insufficient disk space. Inspect the build logs and give the build ID to the platform operator. Once capacity is available, run app build on the same commit.")
                .with_details(json!({"jobId":id,"requestId":job["requestId"],"sourceCommit":job["sourceCommit"]}))
                .with_recovery("miy", &["--context", session.context.as_deref().context("context_required")?, "job", "logs", &id]).into());
        }
        if let Some(entry) = entry {
            return Err(recovery(
                entry,
                Category::RemoteFailure,
                code,
                "The accepted server build failed. Inspect its logs before changing source or starting another build.",
            ));
        }
        return Err(CliError::new(
            Category::RemoteFailure,
            code,
            "The accepted server build failed; inspect job logs.",
        )
        .with_details(json!({"jobId":job["id"]}))
        .into());
    }
    let result = if job["status"] == "succeeded" {
        if let Some(entry) = entry {
            materialize(entry, &job).map_err(|_| recovery(entry,Category::Environment,"build_metadata_unavailable","The server build succeeded, but local deployment metadata could not be written. Resume this build to restore its receipt."))?
        } else {
            job
        }
    } else {
        job
    };
    Ok(Outcome::Data(result))
}
async fn recover_job(
    session: &Session,
    entry: &mut Entry,
    found: Result<Value>,
    resubmit: bool,
) -> Result<Value> {
    match found {
        Ok(job) => {
            bind(session, entry, &job, true)?;
            if resubmit && job["status"] == "receiving" {
                send(session, entry).await
            } else {
                Ok(job)
            }
        }
        Err(error) if confirmed_absence(entry, &error) => {
            discard_archive(entry);
            Err(rejected(
                entry,
                Category::Conflict,
                "build_submission_rejected",
                "The server rejected this request before accepting a build. Run app build for a new attempt.",
            ))
        }
        Err(error)
            if crate::cli_error::classify(&error).category == Category::NotFound
                && entry.job_id.is_none()
                && (entry.submission_status == "prepared"
                    || (resubmit && entry.submission_status == "sending")) =>
        {
            send(session, entry).await
        }
        Err(error) => Err(recovery(
            entry,
            crate::cli_error::classify(&error).category,
            "build_lookup_unavailable",
            "The original build result could not be discovered. Resume this saved request before submitting again.",
        )),
    }
}

pub async fn try_get(session: &Session, id: Uuid) -> Result<Option<Value>> {
    let entry = load(session, id)?;
    let job = if let Some(entry) = &entry {
        lookup(session, entry).await?
    } else {
        match app_cli::api(session, &format!("/api/v1/builds/{id}"), None).await {
            Ok(job) => job,
            Err(error) if crate::cli_error::classify(&error).category == Category::NotFound => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        }
    };
    if let Some(entry) = &entry {
        validate_bound(session, entry, &job, true)?;
    } else {
        validate_job(session, &job, Some(id))?;
    }
    crate::cli_app_instance::require_history_target(
        session,
        job["appId"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("invalid_build_target"))?,
    )
    .await?;
    Ok(Some(job))
}
/// Recover a successful server job after a workstation or room lost its local journal.
/// Only a byte-identical, authorized checkout may acquire deployable local metadata.
async fn restore_receipt(session: &Session, mut job: Value) -> Result<Value> {
    job["metadataWritten"] = json!(false);
    if !Path::new("manifest.json").is_file() {
        job["metadataReason"] = json!("project_unavailable");
        return Ok(job);
    }
    let head = app_cli::output("git", &["rev-parse", "HEAD"]).ok();
    if head.as_deref() != job["sourceCommit"].as_str()
        || !app_cli::output("git", &["status", "--porcelain"]).is_ok_and(|v| v.is_empty())
    {
        job["metadataReason"] = json!("project_revision_changed");
        return Ok(job);
    }
    let root = std::env::current_dir()?.canonicalize()?;
    let target = crate::cli_app_instance::project(session, &app_cli::manifest()?.id).await?;
    if job["appId"] != target.app_id {
        job["metadataReason"] = json!("app_instance_mismatch");
        return Ok(job);
    }
    let temp = tempfile::tempdir_in(cli_config::ensure_root()?)?;
    let mut packed = pack_source(&root, &temp.path().join("source.tar"))?;
    if job["archiveHash"] != packed.archive_hash && root.join("README.md").is_file() {
        packed =
            crate::source_archive::pack_committed(&root, &temp.path().join("legacy.tar"), false)?;
    }
    let id = job_id(&job)?;
    let request_id = serde_json::from_value(job["requestId"].clone())?;
    let mut entry = entry_for_source(
        session,
        request_id,
        job["platform"].as_str().context("invalid_build_platform")?,
        root,
        target,
        packed,
    )?;
    entry.job_id = Some(id);
    entry.submission_status = "accepted".into();
    validate_bound(session, &entry, &job, true)?;
    let _lock = crate::cli_journal::operation_lock(&entry.input_hash).await?;
    // A canonical job may have several request aliases. The server job proves the
    // image receipt, but its canonical request ID cannot recreate a lost client journal.
    materialize(&entry, &job)
}

pub async fn try_resume(
    session: &Session,
    id: Uuid,
    no_wait: bool,
    environment: Option<&str>,
) -> Result<Option<Outcome>> {
    if let Some(entry) = load(session, id)? {
        if environment.is_some_and(|env| env != "dev") {
            return Err(CliError::new(
                Category::Conflict,
                "resume_target_mismatch",
                "Server builds belong to the dev environment.",
            )
            .into());
        }
        crate::cli_app_instance::require_history_target(session, &entry.app_id).await?;
        crate::cli_remote::require_features(session, &["app.builds.v1"]).await?;
        let lock = crate::cli_journal::operation_lock(&entry.input_hash).await?;
        let mut entry = load(session, entry.request_id)?.ok_or_else(|| {
            CliError::new(
                Category::Environment,
                "build_journal_missing",
                "The saved build record is missing.",
            )
        })?;
        let found = lookup(session, &entry).await;
        let job = recover_job(session, &mut entry, found, true).await?;
        drop(lock);
        return build_outcome(session, entry, job, no_wait, 1800)
            .await
            .map(Some);
    }
    if let Some(job) = try_get(session, id).await? {
        if environment.is_some_and(|env| env != "dev") {
            return Err(CliError::new(
                Category::Conflict,
                "resume_target_mismatch",
                "Server builds belong to the dev environment.",
            )
            .into());
        }
        let observed = if no_wait {
            finish_or_pending(session, None, job)?
        } else {
            observe(session, None, job, 1800, OutputMode::Json, None).await?
        };
        return Ok(Some(match observed {
            Outcome::Data(job) if job["status"] == "succeeded" => {
                Outcome::Data(restore_receipt(session, job).await?)
            }
            value => value,
        }));
    }
    Ok(None)
}
pub async fn try_watch(
    session: &Session,
    id: Uuid,
    after: Option<String>,
    timeout: u64,
    mode: OutputMode,
) -> Result<Option<Outcome>> {
    let Some(job) = try_get(session, id).await? else {
        return Ok(None);
    };
    let after = after
        .map(|s| -> Result<u64> {
            Ok(s.parse::<u64>().map_err(|_| {
                CliError::new(
                    Category::Usage,
                    "invalid_build_log_cursor",
                    "Use the nonnegative build log sequence returned by job logs.",
                )
            })?)
        })
        .transpose()?;
    observe(session, load(session, id)?, job, timeout, mode, after)
        .await
        .map(Some)
}
pub async fn logs(session: &Session, id: Uuid, after: u64) -> Result<Value> {
    let job = try_get(session, id).await?.ok_or_else(|| {
        CliError::new(
            Category::Usage,
            "build_logs_required",
            "job logs accepts a server build ID; use app logs for a running application.",
        )
    })?;
    log_page(session, job_id(&job)?, after).await
}
async fn log_page(session: &Session, id: Uuid, after: u64) -> Result<Value> {
    let page = app_cli::api(
        session,
        &format!("/api/v1/builds/{id}/logs?after={after}&limit=200"),
        None,
    )
    .await?;
    if page["id"] != id.to_string()
        || page["jobId"] != id.to_string()
        || page["nextSequence"].as_u64().is_none_or(|n| n < after)
        || page["logs"].as_array().is_none_or(|logs| logs.len() > 200)
    {
        return Err(CliError::new(
            Category::Network,
            "invalid_build_logs",
            "The returned build log page does not match the requested job and sequence.",
        )
        .into());
    }
    let mut sequence = after;
    let mut bytes = 0usize;
    for line in page["logs"].as_array().unwrap() {
        let next = line["sequence"]
            .as_u64()
            .filter(|n| *n > sequence)
            .ok_or_else(|| {
                CliError::new(
                    Category::Network,
                    "invalid_build_logs",
                    "Build log sequences must advance.",
                )
            })?;
        if line["text"]
            .as_str()
            .is_none_or(|text| text.len() > 2 * 1024 * 1024)
        {
            return Err(CliError::new(
                Category::Network,
                "invalid_build_logs",
                "The build log entry is invalid.",
            )
            .into());
        }
        bytes += line["text"].as_str().unwrap().len();
        if bytes > 2 * 1024 * 1024 {
            return Err(CliError::new(
                Category::Network,
                "invalid_build_logs",
                "The build log page exceeds its bound.",
            )
            .into());
        }
        sequence = next;
    }
    if page["nextSequence"].as_u64().unwrap() < sequence {
        return Err(CliError::new(
            Category::Network,
            "invalid_build_logs",
            "The next build log sequence is inconsistent.",
        )
        .into());
    }
    Ok(page)
}
fn observation_failure(
    entry: Option<&Entry>,
    id: Uuid,
    category: Category,
    code: &str,
    message: &str,
) -> anyhow::Error {
    if let Some(entry) = entry {
        recovery(entry, category, code, message)
    } else {
        CliError::new(category, code, message)
            .with_details(json!({"jobId":id,"remoteWorkCancelled":false}))
            .with_recovery("miy", &["job", "watch", &id.to_string()])
            .into()
    }
}
fn observation_transport(entry: Option<&Entry>, id: Uuid, error: anyhow::Error) -> anyhow::Error {
    let failure = crate::cli_error::classify(&error);
    observation_failure(entry, id, failure.category, &failure.code, &failure.message)
}
async fn observe(
    session: &Session,
    mut entry: Option<Entry>,
    mut job: Value,
    timeout: u64,
    mode: OutputMode,
    after: Option<u64>,
) -> Result<Outcome> {
    let id = job_id(&job)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
    let mut sequence = after
        .or_else(|| entry.as_ref().map(|e| e.sequence))
        .unwrap_or(0);
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    loop {
        if let Some(entry) = &entry {
            validate_bound(session, entry, &job, false)?;
        } else {
            validate_job(session, &job, Some(id))?;
        }
        if mode == OutputMode::Jsonl {
            let page = tokio::select! {
                result = log_page(session,id,sequence) => result.map_err(|error| observation_transport(entry.as_ref(),id,error))?,
                _ = &mut interrupt => return Err(observation_failure(entry.as_ref(),id,Category::Interrupted,"build_watch_interrupted","Stopped local observation; the accepted server build continues.")),
                _ = tokio::time::sleep_until(deadline) => return Err(observation_failure(entry.as_ref(),id,Category::Network,"build_watch_timeout","Observation timed out; the accepted server build continues.")),
            };
            for line in page["logs"].as_array().unwrap() {
                let mut stdout = std::io::stdout().lock();
                serde_json::to_writer(
                    &mut stdout,
                    &json!({"schemaVersion":1,"command":"job watch","ok":true,"data":{"cursor":line["sequence"].to_string(),"sequence":line["sequence"],"createdAt":line["createdAt"],"text":line["text"],"job":job},"error":null,"meta":{"cursor":line["sequence"].to_string()}}),
                )?;
                stdout.write_all(b"\n")?;
                stdout.flush()?;
            }
            sequence = page["nextSequence"].as_u64().unwrap();
            if let Some(entry) = &mut entry {
                entry.sequence = sequence;
                save(entry)?;
            }
            if page["logs"].as_array().unwrap().len() == 200 {
                continue;
            }
        }
        if matches!(job["status"].as_str(), Some("succeeded" | "failed")) {
            let result = finish_or_pending(session, entry.as_ref(), job)?;
            if mode == OutputMode::Jsonl {
                if let Outcome::Data(data) = result {
                    let mut stdout = std::io::stdout().lock();
                    serde_json::to_writer(
                        &mut stdout,
                        &json!({"schemaVersion":1,"command":"job watch","ok":true,"data":data,"error":null,"meta":{"cursor":sequence.to_string()}}),
                    )?;
                    stdout.write_all(b"\n")?;
                    stdout.flush()?;
                }
                return Ok(Outcome::Raw);
            }
            return Ok(result);
        }
        let failure = tokio::select! {
            _=&mut interrupt=>Some((Category::Interrupted,"build_watch_interrupted","Stopped local observation; the accepted server build continues.")),
            _=tokio::time::sleep_until(deadline)=>Some((Category::Network,"build_watch_timeout","Observation timed out; the server build continues and can be resumed.")),
            _=tokio::time::sleep(Duration::from_secs(1))=>None,
        };
        if let Some((category, code, message)) = failure {
            return Err(if let Some(entry) = &entry {
                recovery(entry, category, code, message)
            } else {
                CliError::new(category, code, message)
                    .with_details(json!({"jobId":id,"remoteWorkCancelled":false}))
                    .with_recovery("miy", &["job", "watch", &id.to_string()])
                    .into()
            });
        }
        let path = format!("/api/v1/builds/{id}");
        job = tokio::select! {
            result=app_cli::api(session,&path,None)=>result.map_err(|error|observation_transport(entry.as_ref(),id,error))?,
            _=&mut interrupt=>return Err(observation_failure(entry.as_ref(),id,Category::Interrupted,"build_watch_interrupted","Stopped local observation; the accepted server build continues.")),
            _=tokio::time::sleep_until(deadline)=>return Err(observation_failure(entry.as_ref(),id,Category::Network,"build_watch_timeout","Observation timed out; the accepted server build continues.")),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn session() -> Session {
        Session {
            session_id: None,
            context: Some("fixture".into()),
            user_id: Some("developer".into()),
            origin: "https://platform.example".into(),
            expires_at: None,
            cookie: String::new(),
            csrf: String::new(),
            token: None,
            ca_file: None,
        }
    }
    #[test]
    fn a_new_instance_with_the_same_key_cannot_reuse_a_build_receipt() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let mut old = receipt();
        let target = crate::cli_app_instance::Binding {
            origin: old.origin.clone(),
            app_id: format!("i-{}", b.simple()),
            app_key: old.app_id.clone(),
            app_instance_id: b,
        };
        assert!(!old.matches_target(&target));
        old.app_id = format!("i-{}", a.simple());
        old.app_key = Some(target.app_key.clone());
        old.app_instance_id = Some(a);
        assert!(!old.matches_target(&target));
        old.app_id = target.app_id.clone();
        assert!(!old.matches_target(&target));
        old.app_instance_id = Some(b);
        assert!(old.matches_target(&target));
    }
    fn receipt() -> ServerBuildReceipt {
        ServerBuildReceipt {
            context: "fixture".into(),
            origin: "https://platform.example".into(),
            user_id: "developer".into(),
            job_id: Uuid::new_v4(),
            app_id: "demo".into(),
            app_key: None,
            app_instance_id: None,
            version: "1.0.0".into(),
            bundle_version: crate::bundle::VERSION.into(),
            source_commit: "a".repeat(40),
            archive_hash: "b".repeat(64),
            platform: "linux/amd64".into(),
            image_id: format!("sha256:{}", "c".repeat(64)),
        }
    }
    #[test]
    fn server_image_receipt_binds_actor_context_origin_app_and_image() {
        let original = receipt();
        let session = session();
        assert!(validate_receipt_identity(&original, &session, "demo", &original.image_id).is_ok());
        for field in ["context", "origin", "userId", "appId", "imageId"] {
            let mut value = serde_json::to_value(&original).unwrap();
            value[field] = json!("different");
            let changed: ServerBuildReceipt = serde_json::from_value(value).unwrap();
            assert!(
                validate_receipt_identity(&changed, &session, "demo", &original.image_id).is_err(),
                "{field}"
            );
        }
    }
    #[test]
    fn build_receipt_rejects_malformed_and_foreign_server_results() {
        let receipt = receipt();
        let session = session();
        let good = json!({"id":receipt.job_id,"requestId":Uuid::new_v4(),"actor":"developer","userId":"developer","appId":"demo","environment":"dev","action":"build","sourceCommit":receipt.source_commit,"archiveHash":receipt.archive_hash,"sizeBytes":1024,"platform":"linux/amd64","status":"succeeded","imageId":receipt.image_id,"version":"1.0.0","bundleVersion":crate::bundle::VERSION});
        assert!(validate_job(&session, &good, Some(receipt.job_id)).is_ok());
        for (field, value) in [
            ("actor", json!("admin")),
            ("imageId", json!("mutable-tag")),
            ("platform", json!("windows/amd64")),
            ("sizeBytes", json!(MAX_SOURCE + 1)),
            ("status", json!("unknown")),
        ] {
            let mut bad = good.clone();
            bad[field] = value;
            assert!(
                validate_job(&session, &bad, Some(receipt.job_id)).is_err(),
                "{field}"
            );
        }
    }
}
