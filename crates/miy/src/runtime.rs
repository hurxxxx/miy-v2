//! Local single-host image store + persistent Docker deployment runner.
mod activation;
pub(crate) use crate::docker::{docker, healthy, inspect};
use crate::policy::{self, AppAction};
use crate::runtime_contract::{ExpectedState, FailureCode, RuntimeFailure};
use crate::{
    State,
    auth::{self, Principal},
    contract::{self, Manifest},
    domain,
    http::{ApiError, ApiResult},
    runtime_health::{self, Observation},
};
use activation::{activate, finish_failed_deployment};
use anyhow::{Context, Result};
use axum::{
    Extension,
    body::to_bytes,
    extract::{Path, Request, State as S},
    http::{Method, header},
    response::Response,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use std::{path::PathBuf, time::Duration};
use uuid::Uuid;

struct RemoveFileOnDrop(std::path::PathBuf);
impl Drop for RemoveFileOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
struct RemoveDirectoryOnDrop(std::path::PathBuf);
impl Drop for RemoveDirectoryOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimeRequest {
    pub action: String,
    pub environment: String,
    pub image_id: Option<String>,
    pub release_id: Option<Uuid>,
    pub idempotency_key: String,
    #[serde(default)]
    pub expected_state: Option<ExpectedState>,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(skip)]
    pub retry_of: Option<Uuid>,
}
pub(crate) fn image_id(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|v| {
        v.len() == 64
            && v.bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    })
}
/// PostgreSQL keeps at most 63 bytes of application_name; app IDs are ASCII.
pub(crate) fn app_connection_name(app: &str, environment: &str) -> String {
    let mut name: String = format!("miy-app-{app}-{environment}")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    name.truncate(63);
    name
}
pub use crate::acceptance_contract::{AcceptanceCheck, ReleaseCheck};
fn validate_checks(checks: &[AcceptanceCheck]) -> ApiResult<()> {
    crate::acceptance_contract::validate_checks(checks).map_err(ApiError::bad)
}
pub async fn check_release(
    state: &State,
    p: &Principal,
    app: &str,
    v: ReleaseCheck,
) -> ApiResult<Value> {
    // The record is management information (shown with `canManage`), so recording it
    // is a request like a runtime one: `accept` and `read` for a delegation.
    let decision = AppAction::Request(crate::delegations::Action::Accept);
    policy::require(state, p, app, "dev", decision).await?;
    let mut guard = state.pool.acquire().await?;
    guard.close_on_drop();
    sqlx::query("SELECT pg_advisory_lock(hashtextextended($1,0))")
        .bind(format!("runtime:{app}:dev"))
        .execute(&mut *guard)
        .await?;
    if crate::development::active_for_app(&state.pool, app).await? {
        return Err(ApiError::conflict("active_dev_session"));
    }
    if v.note.trim().is_empty() || v.note.chars().count() > 2000 {
        return Err(ApiError::bad("test_note_required"));
    }
    validate_checks(&v.checks)?;
    let row = sqlx::query("SELECT id,runtime_port FROM installations WHERE app_id=$1 AND environment='dev' AND release_id=$2 AND db_status='ready' AND runtime_status='running' AND desired_state='running'")
        .bind(app).bind(v.release_id).fetch_optional(&state.pool).await?.ok_or_else(||ApiError::conflict("release_not_running_in_dev"))?;
    healthy(
        row.get::<Option<i32>, _>("runtime_port")
            .ok_or_else(|| ApiError::conflict("not_a_docker_release"))?,
        v.release_id,
    )
    .await
    .map_err(|_| ApiError::conflict("app_health_failed"))?;
    let fingerprint:Option<String>=sqlx::query_scalar("SELECT schema_fingerprint FROM db_resources WHERE app_id=$1 AND environment='dev' AND status='ready'").bind(app).fetch_optional(&state.pool).await?.flatten();
    let fingerprint =
        fingerprint.ok_or_else(|| ApiError::conflict("database_schema_unverified"))?;
    let mut tx = policy::Write::begin(&state.pool).await?;
    sqlx::query("INSERT INTO release_checks(release_id,installation_id,actor,note,checks,schema_fingerprint,accepted_icon_key) VALUES($1,$2,$3,$4,$5,$6,(SELECT dev_icon_key FROM apps WHERE id=$7)) ON CONFLICT(release_id) DO UPDATE SET actor=excluded.actor,note=excluded.note,checks=excluded.checks,accepted_icon_key=excluded.accepted_icon_key,schema_fingerprint=excluded.schema_fingerprint,checked_at=now()")
        .bind(v.release_id).bind(row.get::<Uuid,_>("id")).bind(&p.id).bind(v.note.trim()).bind(json!(v.checks)).bind(fingerprint).bind(app).execute(&mut *tx).await?;
    // Decide again after waiting for the runtime lock and the health check, while a
    // denial still rolls the record back, as runtime admission does.
    tx.decide(p, app, "dev", decision).await?.commit().await?;
    Ok(
        json!({"releaseId":v.release_id,"tested":true,"recordedBy":p.id,"checks":v.checks,"structured":!v.checks.is_empty(),"note":v.note.trim(),"meaning":"User-recorded test acceptance plus runtime health; not automatic business correctness verification"}),
    )
}
/// An official product additionally requires the publisher's independent source pin.
/// A matching commit string alone identifies neither the source bytes nor their owner.
pub(crate) async fn deployable_build(
    pool: &sqlx::PgPool,
    app: &str,
    image: &str,
) -> sqlx::Result<Option<sqlx::postgres::PgRow>> {
    sqlx::query(
        "SELECT b.source_commit,b.archive_hash,b.shared_api,b.version,v.version AS official_version,a.app_key,a.app_instance_id,
                (r.id IS NOT NULL AND (r.image_id IS DISTINCT FROM b.image_id OR r.official_version IS DISTINCT FROM v.version)) AS version_conflict
         FROM app_builds b JOIN apps a ON a.id=b.app_id LEFT JOIN official_apps o ON o.app_id=b.app_id
         LEFT JOIN official_app_versions v ON v.app_id=b.app_id AND v.version=b.version
               AND v.source_commit=b.source_commit AND v.archive_sha256=b.archive_hash
         LEFT JOIN releases r ON r.app_id=b.app_id AND r.version=b.version
         WHERE b.app_id=$1 AND b.image_id=$2 AND b.status='succeeded'
               AND (o.app_id IS NULL OR v.version IS NOT NULL) ORDER BY b.id LIMIT 1",
    )
    .bind(app)
    .bind(image)
    .fetch_optional(pool)
    .await
}
/// Reject incomplete receipts and version reuse before queuing a dev deploy.
/// The worker independently checks the actual packaged manifest and release.
pub(crate) fn dev_image_conflict(build: &sqlx::postgres::PgRow) -> ApiResult<bool> {
    if build
        .get::<Option<&str>, _>("version")
        .and_then(contract::version_key)
        .is_none()
    {
        return Err(ApiError::conflict("build_version_missing"));
    }
    Ok(build.get("version_conflict"))
}
pub(crate) async fn server_built(
    pool: &sqlx::PgPool,
    app: &str,
    image: &str,
) -> sqlx::Result<bool> {
    Ok(deployable_build(pool, app, image).await?.is_some())
}
const ACCEPTED: &str = r#"SELECT r.image_id FROM releases r JOIN release_checks c ON c.release_id=r.id
    JOIN db_resources d ON d.app_id=r.app_id AND d.schema_fingerprint=c.schema_fingerprint
    WHERE r.id=$1 AND r.app_id=$2 AND (
        NOT EXISTS(SELECT 1 FROM official_apps WHERE app_id=r.app_id)
        OR (r.official_version=r.version AND c.checks @> '[{"result":"passed"}]'::jsonb)
    )"#;
/// Accepted on the schema that dev has now.
pub(crate) async fn tested_image(
    pool: &sqlx::PgPool,
    app: &str,
    release: Uuid,
) -> sqlx::Result<Option<String>> {
    Ok(sqlx::query_scalar::<_, Option<String>>(&format!(
        "{ACCEPTED} AND d.environment='dev' AND d.status='ready'
         AND NOT EXISTS(SELECT 1 FROM app_dev_sessions s WHERE s.app_id=r.app_id AND s.status IN ('queued','preparing','ready') AND s.expires_at>now())
         AND EXISTS(SELECT 1 FROM runtime_jobs j WHERE j.release_id=r.id AND j.environment='dev' AND j.action='deploy' AND j.status='succeeded')"
    ))
    .bind(release)
    .bind(app)
    .fetch_optional(pool)
    .await?
    .flatten())
}
/// Production already ran this release, and its own database still has exactly
/// the migrations the release was accepted with. Dev may have moved on since.
/// A failed preparation can also be recovered by explicit promotion of the
/// last healthy image, with matching identities and history on both sides
/// of the failure. The worker must still verify the live DB before starting.
pub(crate) async fn returning_image(
    db: impl sqlx::PgExecutor<'_>,
    app: &str,
    release: Uuid,
) -> sqlx::Result<Option<String>> {
    Ok(sqlx::query_scalar::<_, Option<String>>(&format!(
        "{ACCEPTED} AND d.environment='prod'
         AND (d.status='ready' OR (d.status='failed' AND EXISTS (
            SELECT 1 FROM installations i
            JOIN runtime_jobs failed ON failed.installation_id=i.id AND failed.app_id=i.app_id
              AND failed.environment='prod' AND failed.action='promote'
            WHERE i.id=d.installation_id AND i.app_id=r.app_id AND i.environment='prod'
              AND i.release_id=r.id AND i.runtime_image=r.image_id
              AND i.runtime_status='recovery_required' AND i.desired_state='stopped'
              AND (i.db_status='failed' OR (i.db_status='provisioning'
                   AND failed.error_code='migration_failed' AND failed.migration_failure->'rolledBack'='true'::jsonb))
              AND failed.status='failed' AND failed.step='preparing_database'
              AND failed.error_code IN ('migration_failed','migration_history_mismatch')
              AND NOT EXISTS (SELECT 1 FROM runtime_jobs newer
                 WHERE newer.installation_id=i.id AND newer.environment='prod' AND newer.action='promote'
                   AND newer.status='succeeded' AND newer.created_at>=failed.created_at)
              AND failed.expected_state->'installation' @> jsonb_build_object(
                  'installationId',i.id,'releaseId',r.id,'imageId',r.image_id,
                  'desiredState','running','runtimeStatus','running','dbStatus','ready')
              AND failed.expected_state->'database' @> jsonb_build_object(
                  'databaseId',d.id,'status','ready','schemaGeneration',d.schema_generation,
                  'schemaFingerprint',d.schema_fingerprint)
         )))
         AND EXISTS(SELECT 1 FROM runtime_jobs j WHERE j.release_id=r.id AND j.environment='prod' AND j.action='promote' AND j.status='succeeded')"
    ))
    .bind(release)
    .bind(app)
    .fetch_optional(db)
    .await?
    .flatten())
}
pub(crate) async fn checked_image(pool: &sqlx::PgPool, app: &str, release: Uuid) -> Result<String> {
    let image = match tested_image(pool, app, release).await? {
        None => returning_image(pool, app, release).await?,
        tested => tested,
    };
    image.context("release_not_tested_in_dev")
}

pub(crate) async fn lock_request(tx: &mut policy::Write, app: &str, env: &str) -> ApiResult<()> {
    let locked: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1,0))")
            .bind(format!("runtime:{app}:{env}"))
            .fetch_one(&mut **tx)
            .await?;
    if !locked {
        return Err(ApiError::conflict("operation_in_progress"));
    }
    Ok(())
}

pub async fn request(
    state: &State,
    p: &Principal,
    app: &str,
    v: RuntimeRequest,
) -> ApiResult<Value> {
    if !["dev", "prod"].contains(&v.environment.as_str())
        || !["deploy", "promote", "start", "stop", "restart", "remove"].contains(&v.action.as_str())
        || v.idempotency_key.is_empty()
        || v.idempotency_key.len() > 128
    {
        return Err(ApiError::bad("invalid_runtime_request"));
    }
    let official_redeploy = v.action == "deploy" && v.release_id.is_some();
    if v.image_id.is_some() && (v.action != "deploy" || official_redeploy)
        || (v.action == "deploy"
            && !official_redeploy
            && !v.image_id.as_deref().is_some_and(image_id))
    {
        return Err(ApiError::bad("invalid_image_id"));
    }
    policy::require(
        state,
        p,
        app,
        &v.environment,
        AppAction::Request(v.action.parse()?),
    )
    .await?;
    if v.expected_state.is_none() {
        return Err(ApiError::bad("expected_state_required"));
    }
    if (v.environment == "prod" || v.action == "remove") && !v.confirmed {
        return Err(ApiError::bad("confirmation_required"));
    }

    if (v.action == "deploy" && v.environment != "dev")
        || (v.action == "promote" && (v.environment != "prod" || v.release_id.is_none()))
        || (v.action != "promote" && !official_redeploy && v.release_id.is_some())
    {
        return Err(ApiError::bad("use_checked_release_promotion_for_prod"));
    }
    let image = if v.action == "promote" {
        Some(
            checked_image(&state.pool, app, v.release_id.unwrap())
                .await
                .map_err(|_| ApiError::conflict("release_not_tested_in_dev"))?,
        )
    } else if let Some(release) = v.release_id {
        Some(
            crate::official_catalog::release_image(&state.pool, app, release)
                .await?
                .ok_or_else(|| ApiError::conflict("official_release_required"))?,
        )
    } else {
        v.image_id.clone()
    };
    let build = match &image {
        Some(image) => Some(
            deployable_build(&state.pool, app, image)
                .await?
                .ok_or_else(|| ApiError::conflict("server_build_required"))?,
        ),
        None => None,
    };
    let request_data = serde_json::to_value(&v)?;
    let input = if v.expected_state.is_some() {
        contract::hash(serde_json::to_vec(
            &json!({"appId":app,"request":request_data,"retryOf":v.retry_of}),
        )?)
    } else {
        contract::hash(format!("{app}:{}:{}:{:?}", v.environment, v.action, image))
    };
    let decision = AppAction::Request(v.action.parse()?);
    let mut tx = policy::Write::begin(&state.pool).await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(format!("runtime-request:{}:{}", p.id, v.idempotency_key))
        .execute(&mut *tx)
        .await?;
    if let Some(previous) =
        sqlx::query("SELECT * FROM runtime_jobs WHERE actor=$1 AND idempotency_key=$2")
            .bind(&p.id)
            .bind(&v.idempotency_key)
            .fetch_optional(&mut *tx)
            .await?
    {
        if previous.get::<String, _>("input_hash") != input
            || previous.get::<Option<Uuid>, _>("delegation_id") != p.delegation_id
        {
            return Err(ApiError::conflict("idempotency_conflict"));
        }
        let value = job_value(&previous)?;
        tx.decide(p, app, &v.environment, decision)
            .await?
            .commit()
            .await?;
        return Ok(value);
    }
    if v.action == "deploy"
        && let Some(build) = &build
        && dev_image_conflict(build)?
    {
        return Err(ApiError::conflict("immutable_release_conflict"));
    }
    if !matches!(v.action.as_str(), "stop" | "remove")
        && let Some(code) =
            crate::database_lifecycle::blocker(&state.pool, app, &v.environment).await?
    {
        return Err(ApiError::conflict(code.as_str()));
    }
    if let Some(expected) = &v.expected_state {
        lock_request(&mut tx, app, &v.environment).await?;
        let busy:bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM runtime_jobs WHERE app_id=$1 AND environment=$2 AND status IN ('queued','running'))")
            .bind(app).bind(&v.environment).fetch_one(&mut *tx).await?;
        if busy {
            return Err(ApiError::conflict("operation_in_progress"));
        }
        if v.environment == "dev" && crate::development::active_for_app(&state.pool, app).await? {
            return Err(ApiError::conflict("active_dev_session"));
        }
        let mut current =
            crate::runtime_preflight::snapshot(&state.pool, app, &v.environment).await?;
        let impact = crate::promotion::review(
            &state.pool,
            app,
            &mut current,
            v.release_id,
            v.image_id.as_deref(),
            None,
        )
        .await?;
        crate::runtime_contract::compare_expected(expected, &current)
            .map_err(|_| ApiError::conflict("state_changed"))?;
        if !v.confirmed
            && impact
                .as_ref()
                .is_some_and(|d| d.get("versionDowngrade").is_some())
        {
            return Err(ApiError::conflict(
                "version_downgrade_confirmation_required",
            ));
        }
        if impact.is_some_and(|details| details["blocked"] == true) {
            return Err(ApiError::conflict("release_impact_blocked"));
        }
        use crate::runtime_contract::{CheckName, PreflightCheck, PreflightInput, RuntimeTarget};
        let input = PreflightInput {
            target: RuntimeTarget {
                app_id: app.into(),
                environment: v
                    .environment
                    .parse()
                    .map_err(|_| ApiError::bad("invalid_environment"))?,
            },
            action: v
                .action
                .parse()
                .map_err(|_| ApiError::bad("invalid_action"))?,
            image_id: v.image_id.clone(),
            release_id: v.release_id,
        };
        let mut checks = vec![
            PreflightCheck::passed(CheckName::Target),
            PreflightCheck::passed(CheckName::Authorization),
            PreflightCheck::passed(CheckName::PendingOperation),
        ];
        if v.action == "promote" {
            checks.push(PreflightCheck::passed(CheckName::ReleaseAcceptance));
        } else if official_redeploy {
            checks.push(PreflightCheck::passed(CheckName::OfficialRelease));
        }
        let plan = crate::runtime_contract::preflight(&input, &current, checks)
            .map_err(|_| ApiError::bad("invalid_runtime_request"))?;
        if !plan.can_submit {
            return Err(ApiError::conflict("preflight_failed"));
        }
    }
    // A known candidate remains visible even if the worker stops before image preparation.
    let inserted = sqlx::query("INSERT INTO runtime_jobs(id,app_id,environment,actor,action,image_id,idempotency_key,input_hash,expected_state,request_data,retry_of,delegation_id,release_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13) ON CONFLICT(actor,idempotency_key) DO NOTHING")
        .bind(Uuid::new_v4()).bind(app).bind(&v.environment).bind(&p.id).bind(&v.action).bind(&image).bind(&v.idempotency_key).bind(&input)
        .bind(v.expected_state.as_ref().map(serde_json::to_value).transpose()?).bind(request_data).bind(v.retry_of).bind(p.delegation_id).bind(v.release_id).execute(&mut *tx).await?;
    let row = sqlx::query("SELECT * FROM runtime_jobs WHERE actor=$1 AND idempotency_key=$2")
        .bind(&p.id)
        .bind(&v.idempotency_key)
        .fetch_one(&mut *tx)
        .await?;
    if row.get::<String, _>("input_hash") != input
        || row.get::<Option<Uuid>, _>("delegation_id") != p.delegation_id
    {
        return Err(ApiError::conflict("idempotency_conflict"));
    }
    if v.action == "promote" {
        crate::promotion::consume(
            &mut tx,
            &p.id,
            app,
            v.expected_state.as_ref().unwrap(),
            v.release_id.unwrap(),
            row.get("id"),
        )
        .await?;
    }
    // Decide after waiting for locks, while denial can still roll back the job, and
    // return this authorized receipt without a second authorization after commit.
    let value = job_value(&row)?;
    let mut tx = tx.decide(p, app, &v.environment, decision).await?;
    if inserted.rows_affected() == 1 {
        audit_job(&mut tx, &row, "requested").await?;
    }
    tx.commit().await?;
    Ok(value)
}

// The initiating actor and immutable job ID correlate admission with the
// worker result. Do not log the request body, idempotency key or job logs.
pub(crate) async fn audit_job(
    tx: &mut sqlx::PgConnection,
    job: &sqlx::postgres::PgRow,
    phase: &str,
) -> ApiResult<()> {
    let action: &str = job.get("action");
    let app: &str = job.get("app_id");
    let env: &str = job.get("environment");
    let id: Uuid = job.get("id");
    crate::audit::record(
        tx,
        job.get("actor"),
        &format!("runtime.{action}.{phase}"),
        &format!("app:{app}:environment:{env}:job:{id}"),
    )
    .await
}

pub async fn job(state: &State, p: &Principal, id: Uuid) -> ApiResult<Value> {
    let row = sqlx::query("SELECT * FROM runtime_jobs WHERE id=$1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (app, env): (String, String) = (row.get("app_id"), row.get("environment"));
    policy::require(state, p, &app, &env, AppAction::Observe).await?;
    job_value(&row)
}
fn job_value(row: &sqlx::postgres::PgRow) -> ApiResult<Value> {
    let job = crate::api_contract::RuntimeJob {
        id: row.get("id"),
        request_id: row.get("idempotency_key"),
        app_id: row.get("app_id"),
        environment: row
            .get::<String, _>("environment")
            .parse()
            .map_err(|_| ApiError::bad("invalid_environment"))?,
        action: row.get("action"),
        status: row.get("status"),
        step: row.get("step"),
        error_code: row.get("error_code"),
        migration_failure: row
            .get::<Option<sqlx::types::Json<_>>, _>("migration_failure")
            .map(|value| value.0),
        failure_class: row.get("failure_class"),
        retryable: row.get("retryable"),
        retry_of: row.get("retry_of"),
        image_id: row.get("image_id"),
        installation_id: row.get("installation_id"),
        release_id: row.get("release_id"),
        created_at: row.get("created_at"),
    };
    Ok(serde_json::to_value(job)?)
}
/// One runtime job as JSON for the job pages, matching [`job_value`].
pub(crate) const JOB_ROW: &str = "jsonb_build_object('id',t.id,'requestId',t.idempotency_key,'appId',t.app_id,'environment',t.environment,'action',t.action,'status',t.status,'step',t.step,'errorCode',t.error_code,'migrationFailure',t.migration_failure,'failureClass',t.failure_class,'retryable',t.retryable,'retryOf',t.retry_of,'imageId',t.image_id,'installationId',t.installation_id,'releaseId',t.release_id,'createdAt',t.created_at)";

/// Called only under the app/dev operation lock, before a local schema change.
/// An old image is intentionally left stopped until a matching release is deployed.
pub(crate) async fn stop_for_development_schema(pool: &sqlx::PgPool, app: &str) -> Result<()> {
    let Some(row) = sqlx::query(
        "SELECT id,runtime_container FROM installations WHERE app_id=$1 AND environment='dev'",
    )
    .bind(app)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(());
    };
    let id: Uuid = row.get("id");
    if let Some(name) = row.get::<Option<String>, _>("runtime_container") {
        let metadata = removable_container(&name, id).await?;
        if let Some(metadata) = metadata {
            let container = metadata["Id"].as_str().context("missing_container_id")?;
            docker(&["stop", "--time", "10", container]).await?;
        }
    }
    sqlx::query("UPDATE installations SET runtime_status='stopped',desired_state='stopped',db_status='not_prepared' WHERE id=$1").bind(id).execute(pool).await?;
    runtime_health::record(pool, id, Observation::Inactive).await?;
    Ok(())
}

async fn owned(name: &str, installation: Uuid) -> Result<Value> {
    let value = inspect(name).await?;
    anyhow::ensure!(
        value["Config"]["Labels"]["org.miy.installation"] == installation.to_string(),
        RuntimeFailure::new(FailureCode::ContainerOwnershipMismatch)
    );
    Ok(value)
}
// A successful, exact container listing is the only evidence that absence is safe.
// Inspect or daemon failures are never treated as "already removed". Use the immutable
// container ID after ownership validation so a same-name replacement cannot be removed.
async fn removable_container(name: &str, installation: Uuid) -> Result<Option<Value>> {
    let active_name = format!("miy-app-{}", installation.simple());
    anyhow::ensure!(
        name == active_name || name == format!("{active_name}-previous"),
        "unexpected_container_name"
    );
    let filter = format!("name=^/{name}$");
    let id = docker(&[
        "container",
        "ls",
        "--all",
        "--quiet",
        "--no-trunc",
        "--filter",
        &filter,
    ])
    .await?;
    if id.is_empty() {
        return Ok(None);
    }
    anyhow::ensure!(
        id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit()),
        "ambiguous_container_lookup"
    );
    let value = owned(&id, installation).await?;
    anyhow::ensure!(
        value["Id"] == id && value["Name"] == format!("/{name}"),
        "container_lookup_mismatch"
    );
    Ok(Some(value))
}

async fn remove_owned_container(name: &str, installation: Uuid) -> Result<()> {
    if let Some(meta) = removable_container(name, installation).await? {
        let id = meta["Id"].as_str().context("missing_container_id")?;
        docker(&["stop", "--time", "5", id]).await?;
        docker(&["rm", id]).await?;
    }
    Ok(())
}

fn container_matches(meta: &Value, inst: &sqlx::postgres::PgRow) -> bool {
    meta["Image"].as_str()
        == inst
            .get::<Option<&str>, _>("runtime_local_image")
            .or_else(|| inst.get("runtime_image"))
        && meta["Config"]["Labels"]["org.miy.release"]
            == inst.get::<Uuid, _>("release_id").to_string()
}

async fn check_company_switch(pool: &sqlx::PgPool, app: &str, guard_enabled: bool) -> Result<()> {
    if guard_enabled {
        let disabled: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM app_controls WHERE app_id=$1 AND disabled)",
        )
        .bind(app)
        .fetch_one(pool)
        .await?;
        anyhow::ensure!(!disabled, RuntimeFailure::new(FailureCode::StateChanged));
    }
    Ok(())
}
async fn step(pool: &sqlx::PgPool, id: Uuid, name: &str) -> Result<()> {
    sqlx::query("UPDATE runtime_jobs SET step=$2,updated_at=now() WHERE id=$1")
        .bind(id)
        .bind(name)
        .execute(pool)
        .await?;
    Ok(())
}
pub async fn recover(pool: &sqlx::PgPool) -> Result<()> {
    sqlx::query("UPDATE runtime_jobs SET status='queued',updated_at=now() WHERE status='running'")
        .execute(pool)
        .await?;
    Ok(())
}
pub async fn tick(pool: &sqlx::PgPool) -> Result<bool> {
    let Some(job) = sqlx::query(
        "SELECT * FROM runtime_jobs WHERE status='queued' ORDER BY created_at,id LIMIT 1",
    )
    .fetch_optional(pool)
    .await?
    else {
        return Ok(false);
    };
    let id: Uuid = job.get("id");
    let app: String = job.get("app_id");
    let env: String = job.get("environment");
    let mut lock = pool.acquire().await?;
    lock.close_on_drop();
    let lock_key = format!("runtime:{app}:{env}");
    sqlx::query("SELECT pg_advisory_lock(hashtextextended($1,0))")
        .bind(&lock_key)
        .execute(&mut *lock)
        .await?;
    // A promotion's acceptance is tied to dev schema evidence. Keep that schema
    // stable until this immutable image has finished deploying to production.
    let mut acceptance_guard = if env == "prod" && job.get::<String, _>("action") == "promote" {
        Some(pool.acquire().await?)
    } else {
        None
    };
    if let Some(guard) = acceptance_guard.as_mut() {
        guard.close_on_drop();
        sqlx::query("SELECT pg_advisory_lock(hashtextextended($1,0))")
            .bind(format!("runtime:{app}:dev"))
            .execute(&mut **guard)
            .await?;
    }
    // Recheck under the target lock. A cancellation or another worker may have won since selection.
    let Some(job) = sqlx::query(
        "UPDATE runtime_jobs SET status='running',step=CASE WHEN step='queued' THEN 'claiming' ELSE step END,error_code=NULL,migration_failure=NULL,updated_at=now() WHERE id=$1 AND status='queued' RETURNING *",
    )
    .bind(id)
    .fetch_optional(&mut *lock)
    .await? else { return Ok(false); };
    let failure = execute(pool, &job)
        .await
        .err()
        .as_ref()
        .map(crate::runtime_contract::classify_failure);
    if let Some(failure) = &failure {
        tracing::error!(event="runtime_job_failed",job_id=%id,code=failure.code());
    }
    // Retry only the terminal transaction while holding the target locks.
    // A lost commit acknowledgement must not repeat Docker or migration work.
    for attempt in 0..=4 {
        match finish_job(pool, &job, failure.as_ref()).await {
            Ok(()) => break,
            Err(_) if attempt < 4 => {
                tracing::warn!(event="retry_runtime_receipt",job_id=%id,attempt);
                tokio::time::sleep(Duration::from_millis(250 << attempt)).await;
            }
            Err(error) => return Err(error),
        }
    }
    sqlx::query("SELECT pg_advisory_unlock(hashtextextended($1,0))")
        .bind(lock_key)
        .execute(&mut *lock)
        .await?;
    Ok(true)
}

async fn finish_job(
    pool: &sqlx::PgPool,
    job: &sqlx::postgres::PgRow,
    failure: Option<&RuntimeFailure>,
) -> Result<()> {
    let id: Uuid = job.get("id");
    let mut tx = pool.begin().await?;
    let phase = if failure.is_some() {
        "failed"
    } else {
        "succeeded"
    };
    let updated = if let Some(failure) = failure {
        let class = serde_json::to_value(failure.retry_class())?;
        sqlx::query("UPDATE runtime_jobs SET status='failed',error_code=$2,failure_class=$3,retryable=$4,migration_failure=$5,updated_at=now() WHERE id=$1 AND status='running'")
            .bind(id).bind(failure.code()).bind(class.as_str().unwrap_or("never"))
            .bind(failure.retry_class() != crate::runtime_contract::RetryClass::Never)
            .bind(failure.migration_failure.as_ref().map(sqlx::types::Json)).execute(&mut *tx).await?
    } else {
        sqlx::query("UPDATE runtime_jobs SET status='succeeded',step='complete',updated_at=now() WHERE id=$1 AND status='running'")
            .bind(id).execute(&mut *tx).await?
    };
    if updated.rows_affected() == 1 {
        audit_job(&mut tx, job, phase)
            .await
            .map_err(|_| anyhow::anyhow!("runtime_audit_failed"))?;
    } else {
        let committed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM runtime_jobs WHERE id=$1 AND status=$2 AND error_code IS NOT DISTINCT FROM $3)",
        )
        .bind(id)
        .bind(phase)
        .bind(failure.map(RuntimeFailure::code))
        .fetch_one(&mut *tx)
        .await?;
        anyhow::ensure!(committed, "runtime_receipt_state_changed");
    }
    tx.commit().await?;
    Ok(())
}

fn resuming_database_step(job: &sqlx::postgres::PgRow) -> bool {
    // Preserve the persisted step even if image verification is itself interrupted
    // during a replay. Another job's installation status cannot authorize a replay.
    job.get::<Option<chrono::DateTime<chrono::Utc>>, _>("expected_checked_at")
        .is_some()
        && matches!(
            job.get::<&str, _>("step"),
            "preparing_database" | "creating_container" | "starting_container" | "health_check"
        )
}

async fn execute(pool: &sqlx::PgPool, job: &sqlx::postgres::PgRow) -> Result<()> {
    let id: Uuid = job.get("id");
    let app: String = job.get("app_id");
    let env: String = job.get("environment");
    let actor: String = job.get("actor");
    let action: String = job.get("action");
    policy::recheck_queued(
        pool,
        &actor,
        job.get("delegation_id"),
        &app,
        &env,
        action
            .parse()
            .map_err(|_| RuntimeFailure::new(FailureCode::InvalidRequest))?,
    )
    .await?;
    if env == "dev" && crate::development::active_for_app(pool, &app).await? {
        anyhow::bail!(RuntimeFailure::new(FailureCode::ActiveDevelopmentSession));
    }
    let expected: Option<ExpectedState> = job
        .get::<Option<Value>, _>("expected_state")
        .map(serde_json::from_value)
        .transpose()?;
    let guard_enabled = matches!(action.as_str(), "deploy" | "promote")
        && expected
            .as_ref()
            .and_then(|state| state.official_app_disabled)
            == Some(false);
    if let Err(error) = check_company_switch(pool, &app, guard_enabled).await {
        // Recovery may happen after the candidate started but before activation.
        // A job that never modified the installation has nothing to compensate.
        if !crate::db_outcome::uncertain(&error)
            && let Some(installation) = job.get::<Option<Uuid>, _>("installation_id")
            && let Some(inst) = sqlx::query("SELECT * FROM installations WHERE id=$1 AND runtime_status IN ('deploying','starting')")
                .bind(installation).fetch_optional(pool).await?
            && finish_failed_deployment(pool, &inst, job.get("release_id"), expected.as_ref(), false).await.is_err()
        {
            tracing::warn!(event="deploy_compensation_incomplete",installation_id=%installation);
        }
        return Err(error);
    }
    if job
        .get::<Option<chrono::DateTime<chrono::Utc>>, _>("expected_checked_at")
        .is_none()
        && let Some(expected) = &expected
    {
        let mut current = crate::runtime_preflight::snapshot(pool, &app, &env)
            .await
            .map_err(|_| RuntimeFailure::new(FailureCode::StateChanged))?;
        if matches!(action.as_str(), "deploy" | "promote") {
            let impact = crate::promotion::review(
                pool,
                &app,
                &mut current,
                job.get("release_id"),
                job.get("image_id"),
                Some(id),
            )
            .await
            .map_err(|_| RuntimeFailure::new(FailureCode::StateChanged))?;
            if impact.is_some_and(|v| v["blocked"] == true) {
                return Err(RuntimeFailure::new(FailureCode::ReleaseImpactBlocked).into());
            }
        }
        crate::runtime_contract::compare_expected(expected, &current)
            .map_err(|_| RuntimeFailure::new(FailureCode::StateChanged))?;
        sqlx::query("UPDATE runtime_jobs SET expected_checked_at=now() WHERE id=$1")
            .bind(id)
            .execute(pool)
            .await?;
    }
    if !matches!(action.as_str(), "remove" | "stop") {
        crate::database_lifecycle::require_available(pool, &app, &env).await?;
    }
    if action == "promote" {
        let image: String = job.get("image_id");
        let release: Uuid =
            sqlx::query_scalar("SELECT id FROM releases WHERE app_id=$1 AND image_id=$2")
                .bind(&app)
                .bind(&image)
                .fetch_one(pool)
                .await?;
        checked_image(pool, &app, release)
            .await
            .map_err(|_| RuntimeFailure::new(FailureCode::ReleaseNotAccepted))?;
    }
    if action != "deploy" && action != "promote" {
        let inst = sqlx::query("SELECT * FROM installations WHERE app_id=$1 AND environment=$2")
            .bind(&app)
            .bind(&env)
            .fetch_one(pool)
            .await?;
        let installation: Uuid = inst.get("id");
        if action != "remove" && inst.get::<&str, _>("runtime_status") == "recovery_required" {
            anyhow::bail!(RuntimeFailure::new(
                FailureCode::InstallationRecoveryRequired
            ));
        }
        sqlx::query("UPDATE runtime_jobs SET installation_id=$2,release_id=$3 WHERE id=$1")
            .bind(id)
            .bind(installation)
            .bind(inst.get::<Uuid, _>("release_id"))
            .execute(pool)
            .await?;
        let name: String = inst
            .get::<Option<String>, _>("runtime_container")
            .context("not_deployed")?;
        if action == "remove" {
            let metadata = removable_container(&name, installation).await?;
            step(pool, id, "remove").await?;
            sqlx::query("UPDATE installations SET desired_state='stopped',runtime_status='stopping' WHERE id=$1").bind(installation).execute(pool).await?;
            if let Some(metadata) = metadata {
                let container = metadata["Id"].as_str().context("missing_container_id")?;
                docker(&["stop", "--time", "10", container]).await?;
                docker(&["rm", container]).await?;
            }
            remove_owned_container(&format!("{name}-previous"), installation).await?;
            release_installation_network(installation).await?;
            sqlx::query(
                "UPDATE installations SET runtime_status='removed',runtime_port=NULL WHERE id=$1",
            )
            .bind(installation)
            .execute(pool)
            .await?;
            runtime_health::record(pool, installation, Observation::Inactive).await?;
            return Ok(());
        }
        owned(&name, installation).await?;
        step(pool, id, &action).await?;
        match action.as_str() {
            "stop" => {
                sqlx::query("UPDATE installations SET desired_state='stopped',runtime_status='stopping' WHERE id=$1").bind(installation).execute(pool).await?;
                docker(&["stop", "--time", "10", &name]).await?;
                sqlx::query("UPDATE installations SET runtime_status='stopped' WHERE id=$1")
                    .bind(installation)
                    .execute(pool)
                    .await?;
                runtime_health::record(pool, installation, Observation::Inactive).await?;
            }
            "start" | "restart" => {
                anyhow::ensure!(
                    inst.get::<String, _>("db_status") == "ready",
                    "database_not_ready"
                );
                let metadata = owned(&name, installation).await?;
                anyhow::ensure!(
                    metadata["Config"]["Labels"]["org.miy.release"]
                        == inst.get::<Uuid, _>("release_id").to_string(),
                    RuntimeFailure::new(FailureCode::ContainerOwnershipMismatch)
                );
                // A recreated database container is no longer attached to this
                // installation's network; the app could not resolve it. Reattach
                // before starting (a no-op while the attachment exists).
                installation_network(installation).await?;
                sqlx::query("UPDATE installations SET desired_state='running',runtime_status='starting' WHERE id=$1").bind(installation).execute(pool).await?;
                let started = async {
                    docker(&[
                        if action == "restart" {
                            "restart"
                        } else {
                            "start"
                        },
                        &name,
                    ])
                    .await?;
                    let meta = owned(&name, installation).await?;
                    anyhow::ensure!(
                        meta["Image"].as_str()
                            == inst
                                .get::<Option<String>, _>("runtime_local_image")
                                .or_else(|| inst.get("runtime_image"))
                                .as_deref(),
                        RuntimeFailure::new(FailureCode::InvalidImageContract)
                    );
                    // Docker allocates a fresh random published port on every start.
                    let port = published_port(&meta)?;
                    sqlx::query("UPDATE installations SET runtime_port=$2 WHERE id=$1")
                        .bind(installation)
                        .bind(port)
                        .execute(pool)
                        .await?;
                    healthy(port, inst.get("release_id"))
                        .await
                        .map_err(|_| RuntimeFailure::new(FailureCode::AppHealthFailed))?;
                    Ok::<_, anyhow::Error>(())
                }
                .await;
                if let Err(error) = started {
                    let _ = docker(&["stop", "--time", "5", &name]).await;
                    sqlx::query("UPDATE installations SET runtime_status='failed',desired_state='stopped' WHERE id=$1").bind(installation).execute(pool).await?;
                    runtime_health::record(pool, installation, Observation::Inactive).await?;
                    return Err(error);
                }
                sqlx::query("UPDATE installations SET runtime_status='running' WHERE id=$1")
                    .bind(installation)
                    .execute(pool)
                    .await?;
                runtime_health::record(pool, installation, Observation::Healthy).await?;
            }
            _ => anyhow::bail!("invalid_action"),
        }
        return Ok(());
    }
    let image: String = job
        .get::<Option<String>, _>("image_id")
        .context("missing_image")?;
    anyhow::ensure!(image_id(&image), "invalid_image");
    let resuming_preparation = resuming_database_step(job);
    if !resuming_preparation {
        step(pool, id, "verifying_image").await?;
    }
    // Admission checked this too; a job queued by an earlier server did not.
    let receipt = deployable_build(pool, &app, &image)
        .await?
        .ok_or_else(|| RuntimeFailure::new(FailureCode::ServerBuildRequired))?;
    let meta = inspect(&image)
        .await
        .map_err(|_| RuntimeFailure::new(FailureCode::ImageUnavailable))?;
    anyhow::ensure!(
        meta["Id"] == image && meta["Config"]["Labels"]["org.miy.app.id"] == app,
        RuntimeFailure::new(FailureCode::InvalidImageContract)
    );
    anyhow::ensure!(
        crate::runtime_platform::image(&meta).is_some()
            && crate::runtime_platform::image(&meta) == crate::runtime_platform::server(),
        RuntimeFailure::new(FailureCode::ImagePlatformMismatch)
    );
    let root = PathBuf::from(std::env::var("MIY_ARTIFACTS")?);
    let temporary = root.join(format!(".import-{id}"));
    if temporary.exists() {
        std::fs::remove_dir_all(&temporary)?;
    }
    std::fs::create_dir_all(&temporary)?;
    let _temporary_cleanup = RemoveDirectoryOnDrop(temporary.clone());
    let extraction = format!("miy-import-{id}");
    if inspect(&extraction).await.is_ok() {
        docker(&["rm", "-f", &extraction]).await?;
    }
    docker(&["create", "--name", &extraction, "--network", "none", &image]).await?;
    let copied = copy_image_contract(&extraction, &temporary).await;
    let removed = docker(&["rm", &extraction]).await;
    copied?;
    removed?;
    let hash = contract::artifact_hash(&temporary)
        .map_err(|_| RuntimeFailure::new(FailureCode::InvalidImageContract))?; // Reject symlinks before reading any imported file.
    let manifest: Manifest =
        serde_json::from_slice(&std::fs::read(temporary.join("manifest.json"))?)?;
    contract::validate(&manifest)
        .map_err(|_| RuntimeFailure::new(FailureCode::InvalidImageContract))?;
    anyhow::ensure!(
        manifest.id == receipt.get::<&str, _>("app_key")
            && temporary
                .join("ui")
                .join(&manifest.ui.module_entry)
                .is_file()
            && temporary.join("migrations").is_dir(),
        RuntimeFailure::new(FailureCode::InvalidImageContract)
    );
    let build: Value = serde_json::from_slice(&std::fs::read(temporary.join("build.json"))?)?;
    // Fail before stopping the previous release when the packaged contract is invalid.
    crate::bundle::migrations(&temporary.join("migrations"))
        .map_err(|_| RuntimeFailure::new(FailureCode::InvalidImageContract))?;
    crate::bundle::ui(&temporary.join("ui"))
        .map_err(|_| RuntimeFailure::new(FailureCode::InvalidImageContract))?;
    let commit = build["sourceCommit"]
        .as_str()
        .context("missing_source_commit")?;
    anyhow::ensure!(
        commit.len() == 40
            && commit.bytes().all(|c| c.is_ascii_hexdigit())
            && meta["Config"]["Labels"]["org.opencontainers.image.revision"] == commit
            && build["appId"] == manifest.id
            && (build["appInstanceId"]
                .as_str()
                .and_then(|id| Uuid::parse_str(id).ok())
                == Some(receipt.get::<Uuid, _>("app_instance_id"))
                || (app == manifest.id && build.get("appInstanceId").is_none()))
            && build["version"] == manifest.version
            && receipt.get::<Option<&str>, _>("version") == Some(manifest.version.as_str()),
        RuntimeFailure::new(FailureCode::InvalidImageContract)
    );
    let official_version: Option<&str> = receipt.get("official_version");
    if let Some(version) = official_version {
        let archive: &str = receipt.get("archive_hash");
        anyhow::ensure!(
            version == manifest.version
                && receipt.get::<&str, _>("source_commit") == commit
                && build["sourceArchiveHash"] == archive
                && meta["Config"]["Labels"]["org.miy.source.archive-sha256"] == archive,
            RuntimeFailure::new(FailureCode::InvalidImageContract)
        );
    }
    let dest = root.join(&hash);
    if dest.exists() {
        contract::verified_artifact(&root, &hash)?;
        std::fs::remove_dir_all(&temporary)?;
    } else {
        std::fs::rename(&temporary, &dest)?;
    }
    let existing = sqlx::query(
        "SELECT id,image_id,official_version FROM releases WHERE app_id=$1 AND version=$2",
    )
    .bind(&app)
    .bind(&manifest.version)
    .fetch_optional(pool)
    .await?;
    let release = if let Some(row) = existing {
        anyhow::ensure!(
            row.get::<Option<&str>, _>("image_id") == Some(image.as_str())
                && row.get::<Option<&str>, _>("official_version") == official_version,
            RuntimeFailure::new(FailureCode::ImmutableReleaseConflict)
        );
        row.get::<Uuid, _>("id")
    } else {
        let release = Uuid::new_v4();
        sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id,source_commit,official_version,shared_api) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(release).bind(&app).bind(&manifest.version).bind(&hash)
            .bind(serde_json::to_value(&manifest)?).bind(&image).bind(commit).bind(official_version).bind(receipt.get::<Option<Value>,_>("shared_api"))
            .execute(pool).await?;
        release
    };
    sqlx::query(
        "INSERT INTO installations(id,app_id,environment,release_id)
         SELECT CASE WHEN $2='dev' THEN initial_dev_installation_id ELSE gen_random_uuid() END,id,$2,$3
         FROM apps WHERE id=$1 ON CONFLICT(app_id,environment) DO NOTHING",
    )
    .bind(&app)
    .bind(&env)
    .bind(release)
    .execute(pool)
    .await?;
    let inst = sqlx::query("SELECT * FROM installations WHERE app_id=$1 AND environment=$2")
        .bind(&app)
        .bind(&env)
        .fetch_one(pool)
        .await?;
    let installation: Uuid = inst.get("id");
    sqlx::query("UPDATE runtime_jobs SET installation_id=$2,release_id=$3 WHERE id=$1")
        .bind(id)
        .bind(installation)
        .bind(release)
        .execute(pool)
        .await?;
    // An installation lock also excludes standalone DB jobs.
    let mut lock = pool.acquire().await?;
    lock.close_on_drop();
    sqlx::query("SELECT pg_advisory_lock(hashtextextended($1,0))")
        .bind(installation.to_string())
        .execute(&mut *lock)
        .await?;
    // A replay may already have committed the candidate's migrations. Only
    // pin the predecessor before the first stop, never during a replay.
    let prior_db = expected.as_ref().and_then(|s| s.database.as_ref());
    if !resuming_preparation && inst.get::<Option<&str>, _>("runtime_image").is_some() {
        anyhow::ensure!(
            prior_db.is_some_and(|db| db.schema_fingerprint.is_some()),
            RuntimeFailure::new(FailureCode::DatabaseNotReady)
        );
    }
    if !resuming_preparation
        && let Some(database) = prior_db
        && let Some(fingerprint) = database.schema_fingerprint.as_deref()
    {
        let migrations = dest.join(&manifest.migrations.directory);
        step(pool, id, "checking_migrations").await?;
        crate::worker::verify_migrations(pool, &app, &env, &migrations, Some(fingerprint))
            .await
            .map_err(classify_database_prepare_failure)?;
        if env == "prod"
            && inst.get::<Option<&str>, _>("runtime_image") == Some(image.as_str())
            && database.status == crate::runtime_contract::DbStatus::Failed
        {
            let desired = sqlx::migrate::Migrator::new(migrations.as_path()).await?;
            anyhow::ensure!(
                crate::worker::desired_fingerprint(&desired)? == fingerprint,
                RuntimeFailure::new(FailureCode::MigrationHistoryMismatch)
            );
        }
    }
    // Image extraction and waiting for the installation lock can take time.
    // Recheck before entering the branch whose failure cleanup may stop the
    // existing application; a revoked grant must leave that runtime intact.
    policy::recheck_queued(
        pool,
        &actor,
        job.get("delegation_id"),
        &app,
        &env,
        action
            .parse()
            .map_err(|_| RuntimeFailure::new(FailureCode::InvalidRequest))?,
    )
    .await?;
    check_company_switch(pool, &app, guard_enabled).await?;
    let result = deploy_installation(
        pool,
        job,
        &inst,
        release,
        &image,
        guard_enabled,
        expected.as_ref(),
    )
    .await;
    if let Err(error) = &result {
        // An unproven database outcome must not stop a container that a committed row
        // may describe as running, nor the previous release before it was replaced
        // (V1-O4). Keep the previous desired state until a replacement exists so
        // reconciliation cannot turn this skipped compensation into a later stop.
        if crate::db_outcome::uncertain(error) {
            tracing::warn!(event = "deploy_compensation_skipped", installation_id = %installation);
        } else if finish_failed_deployment(
            pool,
            &inst,
            Some(release),
            expected.as_ref(),
            error.downcast_ref::<UnconfirmedPreparation>().is_none(),
        )
        .await
        .is_err()
        {
            tracing::warn!(event="deploy_compensation_incomplete",installation_id=%installation);
        }
    }
    sqlx::query("SELECT pg_advisory_unlock(hashtextextended($1,0))")
        .bind(installation.to_string())
        .execute(&mut *lock)
        .await?;
    result
}
// Server-side dependencies (such as a Node converter) stay in the image.
pub(crate) const IMAGE_CONTRACT_MEMBERS: [&str; 4] =
    ["manifest.json", "build.json", "migrations", "ui"];

async fn copy_image_contract(container: &str, destination: &std::path::Path) -> Result<()> {
    let mut wire_budget =
        contract::MAX_ARTIFACT_BYTES + contract::MAX_ARTIFACT_ENTRIES as u64 * 2048;
    let mut entry_budget = contract::MAX_ARTIFACT_ENTRIES;
    for member in IMAGE_CONTRACT_MEMBERS {
        let (bytes, entries) =
            copy_image_member(container, member, destination, wire_budget, entry_budget).await?;
        wire_budget -= bytes;
        entry_budget -= entries;
    }
    Ok(())
}

async fn copy_image_member(
    container: &str,
    member: &str,
    destination: &std::path::Path,
    limit: u64,
    entry_budget: usize,
) -> Result<(u64, usize)> {
    use tokio::io::AsyncReadExt;
    let invalid = || RuntimeFailure::new(FailureCode::InvalidImageContract);
    let archive = destination.with_extension("tar");
    let _archive_cleanup = RemoveFileOnDrop(archive.clone());
    let mut command = tokio::process::Command::new("docker");
    command
        .args(["cp", &format!("{container}:/miy/{member}"), "-"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let (mut child, _process_guard) = crate::owned_process::spawn(&mut command)
        .await
        .map_err(|_| RuntimeFailure::new(FailureCode::DockerUnavailable))?;
    let stdout = child.stdout.take().context("docker_output_unavailable")?;
    let transfer = async {
        let mut file = tokio::fs::File::create(&archive).await?;
        let bytes = tokio::io::copy(&mut stdout.take(limit + 1), &mut file).await?;
        file.sync_all().await?;
        anyhow::Ok(bytes)
    };
    let bytes = tokio::time::timeout(std::time::Duration::from_secs(90), transfer)
        .await
        .map_err(|_| RuntimeFailure::new(FailureCode::DockerTimeout))??;
    if bytes > limit {
        // Dropping the child ends the copy; the rest of the stream is never read.
        anyhow::bail!(invalid());
    }
    let status = tokio::time::timeout(std::time::Duration::from_secs(30), child.wait())
        .await
        .map_err(|_| RuntimeFailure::new(FailureCode::DockerTimeout))??;
    anyhow::ensure!(status.success(), invalid());
    let destination = destination.to_owned();
    let entries = tokio::task::spawn_blocking(move || {
        let mut tar = tar::Archive::new(std::fs::File::open(&archive)?);
        let mut count = 0;
        for member in tar.entries_with_seek()? {
            member?;
            count += 1;
            anyhow::ensure!(count <= entry_budget, "artifact_entry_limit");
        }
        contract::unpack_artifact(std::fs::File::open(&archive)?, &destination)?;
        Ok::<_, anyhow::Error>(count)
    })
    .await?
    .map_err(|_| invalid())?;
    Ok((bytes, entries))
}

/// Preserve failures classified at their origin. Migration errors are terminal,
/// including connection errors raised while executing a migration.
pub(crate) fn classify_database_prepare_failure(error: anyhow::Error) -> RuntimeFailure {
    if let Some(failure) = error.downcast_ref::<RuntimeFailure>() {
        return failure.clone();
    }
    let code = match error.downcast_ref::<sqlx::migrate::MigrateError>() {
        Some(
            sqlx::migrate::MigrateError::VersionMissing(_)
            | sqlx::migrate::MigrateError::VersionMismatch(_),
        ) => FailureCode::MigrationHistoryMismatch,
        Some(_) => FailureCode::MigrationFailed,
        None => FailureCode::DatabasePrepareFailed,
    };
    RuntimeFailure::new(code)
}

#[derive(Debug)]
struct UnconfirmedPreparation;
impl std::fmt::Display for UnconfirmedPreparation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("database_receipt_unconfirmed")
    }
}

// Only worker bookkeeping is retried. The child job is the transaction's
// receipt: a lost COMMIT reply must not downgrade an already verified DB.
async fn record_failed_prepare(
    pool: &sqlx::PgPool,
    db_job: Uuid,
    inst: &sqlx::postgres::PgRow,
    expected: Option<&ExpectedState>,
    failure: &RuntimeFailure,
) -> Result<()> {
    let installation: Uuid = inst.get("id");
    let mut tx = pool.begin().await?;
    let changed = sqlx::query(
        "UPDATE jobs SET status='failed',step='failed',error_code=$3,updated_at=now()
        WHERE id=$1 AND installation_id=$2 AND status='running'",
    )
    .bind(db_job)
    .bind(installation)
    .bind(failure.code())
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() == 0 {
        let committed:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM jobs WHERE id=$1 AND installation_id=$2 AND status='failed' AND step='failed' AND error_code=$3)")
            .bind(db_job).bind(installation).bind(failure.code()).fetch_one(&mut *tx).await?;
        anyhow::ensure!(committed, "database_receipt_state_changed");
        tx.commit().await?;
        return Ok(());
    }
    // A rollback is useful only with the exact previously ready database.
    let mut intact = false;
    if failure
        .migration_failure
        .as_ref()
        .is_some_and(|m| m.rolled_back)
        && let Some(before) = expected.and_then(|s| s.database.as_ref())
        && before.status == crate::runtime_contract::DbStatus::Ready
        && inst.get::<&str, _>("db_status") == "ready"
    {
        intact = sqlx::query(
            "UPDATE db_resources SET status='ready'
                WHERE id=$1 AND installation_id=$2 AND status='failed'
                AND schema_generation=$3 AND schema_fingerprint=$4",
        )
        .bind(before.database_id)
        .bind(installation)
        .bind(i64::try_from(before.schema_generation)?)
        .bind(&before.schema_fingerprint)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
    }
    sqlx::query("UPDATE installations SET db_status=$2 WHERE id=$1")
        .bind(installation)
        .bind(if intact { "ready" } else { "failed" })
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn deploy_installation(
    pool: &sqlx::PgPool,
    job_row: &sqlx::postgres::PgRow,
    inst: &sqlx::postgres::PgRow,
    release: Uuid,
    image: &str,
    guard_enabled: bool,
    expected: Option<&ExpectedState>,
) -> Result<()> {
    let job: Uuid = job_row.get("id");
    let installation: Uuid = inst.get("id");
    let actor: &str = job_row.get("actor");
    let app: &str = inst.get("app_id");
    runtime_health::record(pool, installation, Observation::Inactive).await?;
    if !resuming_database_step(job_row) {
        step(pool, job, "stopping_previous").await?;
    }
    // Deployment is a replacement, not a request to stop the previous release.
    // If this write commits but its response is lost, retain the old release,
    // image and desired state so reconciliation preserves the running container.
    sqlx::query("UPDATE installations SET runtime_status='deploying' WHERE id=$1")
        .bind(installation)
        .execute(pool)
        .await?;
    #[cfg(test)]
    crate::runtime_regression::deployment_write_ack(job, "before_stop")?;
    let name = format!("miy-app-{}", installation.simple());
    let previous = format!("{name}-previous");
    if let Some(meta) = removable_container(&name, installation).await? {
        let id = meta["Id"].as_str().context("missing_container_id")?;
        docker(&["stop", "--time", "10", id]).await?;
        if inst.get::<Uuid, _>("release_id") != release && container_matches(&meta, inst) {
            // The stopped, previously active container retains its exact image,
            // environment and credentials for a schema-compatible recovery.
            remove_owned_container(&previous, installation).await?;
            docker(&["rename", id, &previous]).await?;
        } else {
            // A worker may be replaying an attempt that already staged its candidate.
            docker(&["rm", id]).await?;
        }
    }
    check_company_switch(pool, app, guard_enabled).await?;
    step(pool, job, "preparing_database").await?;
    let db_job = Uuid::new_v4();
    sqlx::query("INSERT INTO jobs(id,installation_id,release_id,actor,idempotency_key,input_hash,status,delegation_id,delegation_action) VALUES($1,$2,$3,$4,$5,$6,'running',(SELECT delegation_id FROM runtime_jobs WHERE id=$7),(SELECT action FROM runtime_jobs WHERE id=$7))").bind(db_job).bind(installation).bind(release).bind(actor).bind(format!("runtime-{job}-{}",Uuid::new_v4())).bind(contract::hash(job.to_string())).bind(job).execute(pool).await?;
    let db = crate::worker::prepare(pool, db_job, installation, release)
        .await
        .map_err(classify_database_prepare_failure);
    if let Err(failure) = db {
        // Keep the original diagnostic. A transient error writing the outcome
        // is not a reason to retry user SQL or to run an unverified image.
        for attempt in 0..=4 {
            match record_failed_prepare(pool, db_job, inst, expected, &failure).await {
                Ok(()) => return Err(failure.into()),
                Err(_) if attempt < 4 => {
                    tracing::warn!(event="retry_database_receipt",job_id=%job,attempt);
                    tokio::time::sleep(Duration::from_millis(250 << attempt)).await;
                }
                Err(_) => {
                    tracing::error!(event="database_receipt_unconfirmed",job_id=%job);
                    // A failed recovery write must never turn into a success.
                    // Best effort: close the internal job independently and leave
                    // the DB for explicit review. Do not replay any user SQL.
                    let _ = sqlx::query("UPDATE jobs SET status='failed',step='failed',error_code=$2,updated_at=now() WHERE id=$1 AND status='running'")
                        .bind(db_job).bind(failure.code()).execute(pool).await;
                    let _ = sqlx::query("UPDATE installations SET db_status='failed' WHERE id=$1 AND db_status='provisioning'")
                        .bind(installation).execute(pool).await;
                    return Err(anyhow::Error::new(failure).context(UnconfirmedPreparation));
                }
            }
        }
        unreachable!();
    }
    sqlx::query("UPDATE jobs SET status='succeeded',step='ready',updated_at=now() WHERE id=$1")
        .bind(db_job)
        .execute(pool)
        .await?;
    let resource = sqlx::query("SELECT * FROM db_resources WHERE installation_id=$1")
        .bind(installation)
        .fetch_one(pool)
        .await?;
    let password = auth::decrypt(resource.get("runtime_secret"))?;
    let db_url = format!(
        "postgres://{}:{}@postgres:5432/{}?application_name={}",
        resource.get::<String, _>("runtime_role"),
        password,
        resource.get::<String, _>("database_name"),
        app_connection_name(
            &resource.get::<String, _>("app_id"),
            &resource.get::<String, _>("environment")
        )
    );
    let secret = match inst.get::<Option<String>, _>("runtime_secret") {
        Some(value) => auth::decrypt(&value)?,
        None => auth::random(),
    };
    // Secrets are passed through a private temporary env file, never Docker argv or job output.
    use std::os::unix::fs::OpenOptionsExt;
    let env_path = std::env::temp_dir().join(format!("miy-runtime-{}.env", Uuid::new_v4()));
    let _secret_cleanup = RemoveFileOnDrop(env_path.clone());
    let mut env = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&env_path)?;
    let core_origin = crate::server_origin::validate(
        &std::env::var("MIY_ORIGIN")?,
        std::env::var("MIY_ALLOW_HTTP").as_deref() == Ok("1"),
    )?;
    let allow_http = if core_origin.starts_with("http://") {
        "1"
    } else {
        "0"
    };
    std::io::Write::write_all(&mut env,format!("DATABASE_URL={db_url}\nMIY_GATEWAY_SECRET={secret}\nMIY_INSTALLATION_ID={installation}\nMIY_RELEASE_ID={release}\nMIY_CORE_ORIGIN={core_origin}\nMIY_CORE_ALLOW_HTTP={allow_http}\n").as_bytes())?;
    drop(env);
    step(pool, job, "creating_container").await?;
    let network = installation_network(installation).await?;
    let created = docker(&[
        "create",
        "--name",
        &name,
        "--network",
        &network,
        "--publish",
        "127.0.0.1::8080",
        "--env-file",
        env_path.to_str().unwrap(),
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
        "--restart",
        "unless-stopped",
        "--label",
        &format!("org.miy.installation={installation}"),
        "--label",
        &format!("org.miy.release={release}"),
        "--log-opt",
        "max-size=5m",
        "--log-opt",
        "max-file=2",
        image,
    ])
    .await;
    std::fs::remove_file(&env_path)?;
    created?;
    // A server-built image runs under its own ID. `runtime_local_image` differs only on
    // installations last deployed from an imported archive, before server-only builds.
    sqlx::query("UPDATE installations SET runtime_container=$2,runtime_secret=$3,desired_state='running',runtime_status='starting' WHERE id=$1").bind(installation).bind(&name).bind(auth::encrypt(&secret)?).execute(pool).await?;
    #[cfg(test)]
    crate::runtime_regression::deployment_write_ack(job, "before_start")?;
    step(pool, job, "starting_container").await?;
    check_company_switch(pool, app, guard_enabled).await?;
    docker(&["start", &name]).await?;
    let meta = owned(&name, installation).await?;
    anyhow::ensure!(
        meta["Image"] == image,
        RuntimeFailure::new(FailureCode::InvalidImageContract)
    );
    let port = published_port(&meta)?;
    #[cfg(test)]
    crate::runtime_regression::deployment_write_ack(job, "after_start")?;
    step(pool, job, "health_check").await?;
    healthy(port, release)
        .await
        .map_err(|_| RuntimeFailure::new(FailureCode::AppHealthFailed))?;
    activate(
        pool,
        installation,
        release,
        (image, image),
        port,
        guard_enabled,
        job_row.get::<&str, _>("action") == "promote",
    )
    .await?;
    if let Err(_error) = remove_owned_container(&previous, installation).await {
        // The new active release is already committed; a later replacement or
        // explicit remove can clean up an uncollected stopped predecessor.
        tracing::warn!(event="previous_container_cleanup_failed",installation_id=%installation);
    }
    Ok(())
}
pub(crate) fn database_container() -> String {
    std::env::var("MIY_DATABASE_CONTAINER")
        .unwrap_or_else(|_| "miy-v2-validation-postgres-1".into())
}

async fn installation_bridge(
    name: &str,
    installation: Uuid,
) -> Result<Option<crate::docker::OwnedBridge>> {
    crate::docker::owned_bridge(name, "org.miy.installation", &installation.to_string()).await
}

fn expected_app_peer(
    peer: &Value,
    id: &str,
    installation: Uuid,
    network: &str,
    bridge: &str,
) -> bool {
    let name = format!("/miy-app-{}", installation.simple());
    peer["Id"] == id
        && (peer["Name"] == name || peer["Name"] == format!("{name}-previous"))
        && peer["Config"]["Labels"]["org.miy.installation"] == installation.to_string()
        && peer["NetworkSettings"]["Networks"][network]["NetworkID"] == bridge
}

// A label alone does not establish that the bridge is still dedicated to the
// installation. Check existing peers before attaching the shared database.
async fn verify_peers(
    bridge: &crate::docker::OwnedBridge,
    name: &str,
    installation: Uuid,
    database: &Value,
) -> Result<()> {
    for id in &bridge.peers {
        if database["Id"] == *id {
            anyhow::ensure!(
                database_attached(database, name, &bridge.id),
                "database_network_mismatch"
            );
        } else {
            anyhow::ensure!(
                expected_app_peer(&inspect(id).await?, id, installation, name, &bridge.id),
                RuntimeFailure::new(FailureCode::ContainerOwnershipMismatch)
            );
        }
    }
    Ok(())
}

async fn installation_network(installation: Uuid) -> Result<String> {
    let name = format!("miy-runtime-{}", installation.simple());
    let meta = inspect(&database_container()).await?;
    let network = match installation_bridge(&name, installation).await? {
        Some(bridge) => {
            verify_peers(&bridge, &name, installation, &meta).await?;
            bridge.id
        }
        None => {
            crate::docker::create_bridge(&name, &format!("org.miy.installation={installation}"))
                .await
                .map_err(|error| {
                    error
                        .downcast::<RuntimeFailure>()
                        .unwrap_or_else(|_| RuntimeFailure::new(FailureCode::NetworkUnavailable))
                })?
        }
    };
    connect_database(&name, &network, &meta).await?;
    Ok(name)
}

fn database_attached(meta: &Value, name: &str, id: &str) -> bool {
    let endpoint = &meta["NetworkSettings"]["Networks"][name];
    endpoint["NetworkID"] == id
        && endpoint["Aliases"]
            .as_array()
            .is_some_and(|aliases| aliases.iter().any(|alias| alias == "postgres"))
}

fn removable_endpoint(
    name: &str,
    bridge: &crate::docker::OwnedBridge,
    database: &Value,
) -> Result<()> {
    let [only] = bridge.peers.as_slice() else {
        anyhow::bail!("unexpected_network_peer")
    };
    anyhow::ensure!(
        database["Id"] == *only && database_attached(database, name, &bridge.id),
        "database_network_mismatch"
    );
    // Disconnect only a secondary endpoint. Removing the active gateway can
    // break unrelated installations and the worker's own held connection.
    let networks = &database["NetworkSettings"]["Networks"];
    let priority = networks[name]["GwPriority"]
        .as_i64()
        .context("missing_network_priority")?;
    anyhow::ensure!(
        networks.as_object().is_some_and(|all| all
            .values()
            .any(|other| other["GwPriority"].as_i64().is_some_and(|v| v > priority))),
        "cannot_remove_database_gateway"
    );
    Ok(())
}

// Only remove (never stop/restart) retires the dedicated installation bridge.
// Database, storage, release and the installation identity survive a redeploy.
async fn release_installation_network(installation: Uuid) -> Result<()> {
    let name = format!("miy-runtime-{}", installation.simple());
    let Some(bridge) = installation_bridge(&name, installation).await? else {
        return Ok(());
    };
    if let Some(peer) = bridge.peers.first() {
        let meta = inspect(&database_container()).await?;
        removable_endpoint(&name, &bridge, &meta)?;
        docker(&["network", "disconnect", &bridge.id, peer]).await?;
    }
    // The daemon also refuses to remove a bridge with an active endpoint.
    docker(&["network", "rm", &bridge.id]).await?;
    Ok(())
}

async fn connect_database(name: &str, network: &str, meta: &Value) -> Result<()> {
    if meta["NetworkSettings"]["Networks"].get(name).is_none() {
        // Docker can change the default gateway (and the published-port target)
        // when a network is attached with the same priority as existing ones.
        // That closes held Core/advisory-lock connections mid-deployment. A new
        // app endpoint must rank below every currently selected gateway.
        let priority = database_network_priority(meta)?.to_string();
        let database = meta["Id"].as_str().context("missing_database_id")?;
        let result = docker(&[
            "network",
            "connect",
            "--gw-priority",
            &priority,
            "--alias",
            "postgres",
            network,
            database,
        ])
        .await;
        if let Err(error) = result {
            // A start/restart and the monitor may connect the same endpoint.
            // Check the exact database container before treating it as a failure.
            let attached = inspect(database)
                .await
                .is_ok_and(|current| database_attached(&current, name, network));
            if !attached {
                return Err(error);
            }
        }
    } else {
        anyhow::ensure!(
            database_attached(meta, name, network),
            "database_network_mismatch"
        );
    }
    Ok(())
}

fn database_network_priority(metadata: &Value) -> Result<i64> {
    let networks = metadata["NetworkSettings"]["Networks"]
        .as_object()
        .context(
            "database_gateway_priority_unavailable: Docker Engine and CLI 28 or newer are required",
        )?;
    let mut minimum = None;
    for network in networks.values() {
        let priority = network["GwPriority"].as_i64().context(
            "database_gateway_priority_unavailable: Docker Engine and CLI 28 or newer are required",
        )?;
        minimum = Some(minimum.map_or(priority, |current: i64| current.min(priority)));
    }
    minimum
        .and_then(|priority| priority.checked_sub(1))
        .context("database_gateway_priority_unavailable")
}
/// A recreated database container (for example by `compose up` after a change to
/// its configuration) loses its attachment to every installation network, and the
/// apps there can no longer resolve `postgres`. Reattach it for installations that
/// should be running, but only to networks that still exist: a missing network
/// means the app container lost its own attachment too, which a restart repairs.
/// Start and restart reattach before starting as well.
async fn reattach_database(pool: &sqlx::PgPool) -> Result<()> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM installations WHERE runtime_container IS NOT NULL AND desired_state='running'",
    )
    .fetch_all(pool)
    .await?;
    if ids.is_empty() {
        return Ok(());
    }
    let database = database_container();
    let mut meta = inspect(&database).await?;
    for id in ids {
        let name = format!("miy-runtime-{}", id.simple());
        if meta["NetworkSettings"]["Networks"].get(&name).is_some() {
            continue;
        }
        let bridge = match installation_bridge(&name, id).await {
            Ok(Some(bridge)) => bridge,
            Ok(None) => continue,
            Err(_) => {
                tracing::error!(event = "database_network_lookup_failed", installation_id = %id);
                continue;
            }
        };
        let result = async {
            // Re-read the endpoint addresses and priorities after other connects.
            meta = inspect(&database).await?;
            verify_peers(&bridge, &name, id, &meta).await?;
            connect_database(&name, &bridge.id, &meta).await
        }
        .await;
        match result {
            Ok(()) => tracing::info!(event = "database_network_reattached", installation_id = %id),
            Err(_) => {
                tracing::error!(event = "database_network_reattach_failed", installation_id = %id)
            }
        }
    }
    Ok(())
}

pub(crate) async fn monitor_database(pool: &sqlx::PgPool) -> Result<()> {
    let mut interval = tokio::time::interval(Duration::from_secs(5));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        if reattach_database(pool).await.is_err() {
            tracing::warn!(event = "database_network_check_unavailable");
        }
    }
}

/// Reconcile externally stopped/restarted containers. Database state is not fabricated.
pub async fn reconcile(pool: &sqlx::PgPool) -> Result<()> {
    let rows=sqlx::query("SELECT i.* FROM installations i WHERE runtime_container IS NOT NULL AND runtime_status NOT IN ('removed','failed','recovery_required') AND NOT EXISTS(SELECT 1 FROM runtime_jobs j WHERE j.app_id=i.app_id AND j.environment=i.environment AND j.status IN ('queued','running'))").fetch_all(pool).await?;
    for row in rows {
        let id: Uuid = row.get("id");
        let name: String = row.get("runtime_container");
        let interrupted = matches!(
            row.get::<&str, _>("runtime_status"),
            "deploying" | "starting"
        ) && row.get::<Option<&str>, _>("runtime_image").is_some();
        match owned(&name, id).await {
            Ok(meta) if interrupted && !container_matches(&meta, &row) => {
                // The previous release remains recorded. A candidate whose activation
                // wasn't acknowledged must never be routed as that previous release.
                sqlx::query("UPDATE installations SET runtime_status='recovery_required',desired_state='stopped',runtime_port=NULL WHERE id=$1")
                    .bind(id).execute(pool).await?;
                runtime_health::record(pool, id, Observation::Inactive).await?;
                docker(&[
                    "stop",
                    "--time",
                    "5",
                    meta["Id"].as_str().context("missing_container_id")?,
                ])
                .await?;
            }
            Ok(meta) if meta["State"]["Running"] == true => {
                if !container_matches(&meta, &row)
                    || row.get::<String, _>("desired_state") != "running"
                {
                    let _ = docker(&["stop", "--time", "5", &name]).await;
                    sqlx::query("UPDATE installations SET runtime_status='failed',desired_state='stopped' WHERE id=$1").bind(id).execute(pool).await?;
                    runtime_health::record(pool, id, Observation::Inactive).await?;
                } else {
                    let port = published_port(&meta)?;
                    sqlx::query("UPDATE installations SET runtime_port=$2,runtime_status='running' WHERE id=$1").bind(id).bind(port).execute(pool).await?;
                }
            }
            Err(_) if interrupted => {
                // Docker may be temporarily unreachable. Keep the in-progress
                // marker for a later inspection unless the exact name is absent.
                if matches!(removable_container(&name, id).await, Ok(None)) {
                    sqlx::query("UPDATE installations SET runtime_status='recovery_required',desired_state='stopped',runtime_port=NULL WHERE id=$1")
                        .bind(id).execute(pool).await?;
                    runtime_health::record(pool, id, Observation::Inactive).await?;
                }
            }
            Ok(_) => {
                sqlx::query("UPDATE installations SET runtime_status='stopped' WHERE id=$1")
                    .bind(id)
                    .execute(pool)
                    .await?;
                runtime_health::record(pool, id, Observation::Inactive).await?;
            }
            Err(_) => {
                sqlx::query("UPDATE installations SET runtime_status='unreachable' WHERE id=$1")
                    .bind(id)
                    .execute(pool)
                    .await?;
                runtime_health::record(pool, id, Observation::Unknown("container_unavailable"))
                    .await?;
            }
        }
    }
    Ok(())
}
fn published_port(meta: &Value) -> Result<i32> {
    Ok(meta["NetworkSettings"]["Ports"]["8080/tcp"][0]["HostPort"]
        .as_str()
        .context("missing_runtime_port")?
        .parse()?)
}
/// What both app gateways (JSON API and files) decide before a request reaches
/// the owning app: the app is running, a write names the current release, the
/// path stays inside the app, the credential may still act, and the app gets a
/// signed identity. Returns the app's loopback port and that identity token.
pub(crate) async fn app_target(
    state: &State,
    p: &Principal,
    id: Uuid,
    parts: &axum::http::request::Parts,
    path: &str,
    invalid_path: &str,
) -> ApiResult<(i32, String)> {
    let (inst, app_owner) = domain::installation_access(state, p, id).await?;
    if inst.get::<String, _>("runtime_status") != "running"
        || inst.get::<String, _>("desired_state") != "running"
    {
        return Err(ApiError::unavailable("app_runtime_not_running"));
    }
    let release: Uuid = inst.get("release_id");
    let write = !matches!(parts.method, Method::GET | Method::HEAD);
    let token_in_prod = inst.get::<&str, _>("environment") == "prod" && p.frame_id().is_none();
    if write && token_in_prod {
        return Err(ApiError::forbidden());
    }
    if write
        && parts
            .headers
            .get("x-miy-release")
            .and_then(|v| v.to_str().ok())
            != Some(release.to_string().as_str())
    {
        return Err(ApiError::conflict("release_changed_reload_required"));
    }
    if path.contains('\\') || path.split('/').any(|p| p == ".." || p == ".") {
        return Err(ApiError::bad(invalid_path));
    }
    let port: i32 = inst
        .get::<Option<i32>, _>("runtime_port")
        .ok_or_else(|| ApiError::unavailable("app_runtime_not_running"))?;
    let secret = auth::decrypt(
        inst.get::<Option<&str>, _>("runtime_secret")
            .ok_or_else(ApiError::not_found)?,
    )?;
    crate::delegations::check(
        state,
        p,
        inst.get("app_id"),
        inst.get("environment"),
        if write {
            crate::delegations::Action::AppWrite
        } else {
            crate::delegations::Action::AppRead
        },
    )
    .await?;
    // A continuation hop authenticates without a browser purpose. Carry the
    // original credential instead: a portal-originated chain is never admin.
    let forward = parts.extensions.get::<crate::app_calls::ForwardContext>();
    let mut context = crate::app_calls::identity(
        state,
        p,
        &inst,
        forward,
        parts.extensions.get::<crate::app_calls::Origin>(),
        !token_in_prod,
    )
    .await?;
    // Only the original, verified app frame. An app calling a second app,
    // a preview callback or a platform request never inherits owner authority.
    context.interactive = p.frame_id().is_some() && context.callers.is_empty();
    context.app_owner = app_owner && context.interactive;
    let browser_chain = p.browser_purpose.is_some()
        || forward.is_some_and(|f| crate::app_calls::browser_origin(&f.0));
    let token = crate::identity::sign_identity_context(
        &p.id,
        !browser_chain && domain::admin(state, p).await.is_ok(),
        id,
        release,
        &secret,
        &context,
    )?;
    Ok((port, token))
}

pub async fn proxy(
    S(state): S<State>,
    Extension(p): Extension<Principal>,
    Path((id, path)): Path<(Uuid, String)>,
    request: Request,
) -> ApiResult<Response> {
    let (parts, body) = request.into_parts();
    let body = tokio::time::timeout(Duration::from_secs(15), to_bytes(body, 4 * 1024 * 1024))
        .await
        .map_err(|_| ApiError::bad("request_body_timeout"))?
        .map_err(|_| ApiError::bad("request_too_large"))?;
    // Authorization and every upstream approval are checked after bounded body
    // collection, immediately before issuing the signed target identity.
    let (port, token) = app_target(&state, &p, id, &parts, &path, "invalid_api_path").await?;
    send_api(parts, &path, body, port, token, ApiRoute::Direct).await
}

pub(crate) enum ApiRoute {
    Direct,
    Shared,
    Confirmed,
}

/// Source identity and credentials never travel to the receiving application.
pub(crate) async fn send_api(
    parts: axum::http::request::Parts,
    path: &str,
    body: axum::body::Bytes,
    port: i32,
    token: String,
    route: ApiRoute,
) -> ApiResult<Response> {
    let shared = !matches!(route, ApiRoute::Direct);
    let prefix = if matches!(route, ApiRoute::Confirmed) {
        crate::change_wire::PREFIX
    } else {
        ""
    };
    let query = parts
        .uri
        .query()
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    let method = parts.method.clone();
    let content_type = parts.headers.get(header::CONTENT_TYPE).cloned();
    let client = reqwest::Client::builder()
        .no_proxy()
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| ApiError::unavailable("app_gateway_failed"))?;
    let url = reqwest::Url::parse(&format!(
        "http://127.0.0.1:{port}/api{prefix}/{path}{query}"
    ))
    .map_err(|_| ApiError::bad("invalid_api_path"))?;
    if shared
        && (url.path() != format!("/api{prefix}/{path}")
            || url.fragment().is_some()
            || crate::shared_route::route(&format!("/{path}"), method.as_str()).is_none())
    {
        return Err(ApiError::bad("invalid_shared_path"));
    }
    let mut target = client
        .request(method, url)
        .header("x-miy-identity", token)
        .body(body);
    if let Some(content_type) = content_type {
        target = target.header(header::CONTENT_TYPE, content_type);
    }
    let response = target
        .send()
        .await
        .map_err(|_| ApiError::unavailable("app_runtime_unreachable"))?;
    let status = response.status();
    let content_type = response.headers().get(header::CONTENT_TYPE).cloned();
    if shared && status.is_redirection() {
        return Err(ApiError::bad_gateway("shared_redirect_refused"));
    }
    let bytes = crate::app_response::read(response, "app").await?;
    Ok(crate::app_response::api(status, content_type, bytes))
}

#[cfg(test)]
mod tests {
    use super::image_id;
    use crate::runtime_contract::{FailureCode, JobStatus, RetryClass, RuntimeFailure, can_retry};

    #[test]
    fn database_prepare_preserves_typed_failures_and_retry_policy() {
        for code in [
            FailureCode::DatabaseUnavailable,
            FailureCode::MigrationFailed,
            FailureCode::MigrationHistoryMismatch,
            FailureCode::InvalidImageContract,
        ] {
            let original = RuntimeFailure::new(code);
            let wrapped = anyhow::Error::new(original.clone()).context("database preparation");
            let classified = super::classify_database_prepare_failure(wrapped);
            assert_eq!(classified, original);
            // Deploy propagates this typed error to the normal runtime job
            // classifier, which persists the failure code and retry policy.
            let propagated = crate::runtime_contract::classify_failure(&classified.into());
            assert_eq!(propagated, original);
            assert_eq!(
                can_retry(JobStatus::Failed, &propagated),
                code == FailureCode::DatabaseUnavailable
            );
        }
    }

    #[test]
    fn database_prepare_distinguishes_history_from_execution_failures() {
        use sqlx::migrate::MigrateError;
        for (error, expected) in [
            (
                MigrateError::VersionMissing(1),
                FailureCode::MigrationHistoryMismatch,
            ),
            (
                MigrateError::VersionMismatch(2),
                FailureCode::MigrationHistoryMismatch,
            ),
            (
                MigrateError::ExecuteMigration(sqlx::Error::Protocol("invalid SQL".into()), 3),
                FailureCode::MigrationFailed,
            ),
            (
                MigrateError::Execute(sqlx::Error::Io(std::io::ErrorKind::ConnectionReset.into())),
                FailureCode::MigrationFailed,
            ),
        ] {
            let classified = super::classify_database_prepare_failure(
                anyhow::Error::new(error).context("migration_failed"),
            );
            assert_eq!(classified.code, expected);
            assert_eq!(classified.retry_class(), RetryClass::Never);
        }
    }

    #[test]
    fn database_prepare_unknown_errors_do_not_grant_retry_by_message() {
        for error in [
            anyhow::anyhow!("database_unavailable"),
            anyhow::anyhow!("migration_history_mismatch"),
            anyhow::Error::new(sqlx::Error::PoolTimedOut),
        ] {
            let classified = super::classify_database_prepare_failure(error);
            assert_eq!(classified.code, FailureCode::DatabasePrepareFailed);
            assert_eq!(classified.retry_class(), RetryClass::Never);
        }
    }

    #[test]
    fn image_references_are_immutable() {
        assert!(image_id(&format!("sha256:{}", "a".repeat(64))));
        for value in [
            "latest",
            "--privileged",
            "sha256:abc",
            "registry/app:latest",
        ] {
            assert!(!image_id(value));
        }
    }
    #[test]
    fn database_reattachment_requires_an_owned_peer_on_the_same_bridge() {
        use serde_json::json;
        let app = uuid::Uuid::new_v4();
        let name = format!("/miy-app-{}", app.simple());
        let mut peer = json!({"Id":"one","Name":name,"Config":{"Labels":{"org.miy.installation":app}},
            "NetworkSettings":{"Networks":{"app":{"NetworkID":"bridge"}}}});
        let valid =
            |peer: &serde_json::Value| super::expected_app_peer(peer, "one", app, "app", "bridge");
        assert!(valid(&peer));
        peer["Name"] = json!(format!("{name}-previous"));
        assert!(valid(&peer));
        assert!(!super::expected_app_peer(
            &peer, "two", app, "app", "bridge"
        ));
        assert!(!super::expected_app_peer(
            &peer,
            "one",
            app,
            "app",
            "different"
        ));
        peer["Name"] = json!("unrelated");
        assert!(!valid(&peer));
        peer["Name"] = json!(name);
        peer["Config"]["Labels"]["org.miy.installation"] = json!(uuid::Uuid::new_v4());
        assert!(!valid(&peer));
    }

    #[test]
    fn removing_an_installation_only_detaches_its_secondary_database_endpoint() {
        use serde_json::json;
        let mut bridge = crate::docker::OwnedBridge {
            id: "a".repeat(64),
            peers: vec!["b".repeat(64)],
        };
        let db = json!({"Id":bridge.peers[0], "NetworkSettings":{"Networks":{
            "core":{"GwPriority":0}, "app":{"Aliases":["postgres"],"NetworkID":bridge.id,"GwPriority":-1}
        }}});
        let validate = |meta| super::removable_endpoint("app", &bridge, &meta);
        validate(db.clone()).unwrap();
        for (key, invalid) in [
            ("Aliases", json!(["another"])),
            ("GwPriority", json!(0)),
            ("GwPriority", json!(null)),
            ("NetworkID", json!("c".repeat(64))),
        ] {
            let mut changed = db.clone();
            changed["NetworkSettings"]["Networks"]["app"][key] = invalid;
            assert!(validate(changed).is_err());
        }
        let mut changed = db.clone();
        changed["Id"] = json!("d".repeat(64));
        assert!(validate(changed).is_err());
        bridge.peers.push("foreign".to_owned());
        assert!(super::removable_endpoint("app", &bridge, &db).is_err());
    }

    #[test]
    fn new_database_endpoints_rank_below_the_existing_gateway() {
        use serde_json::json;
        for (priorities, expected) in [(vec![0, 0], -1), (vec![-7, -3], -8), (vec![4, -2], -3)] {
            let networks: serde_json::Map<String, serde_json::Value> = priorities
                .into_iter()
                .enumerate()
                .map(|(index, priority)| (index.to_string(), json!({"GwPriority":priority})))
                .collect();
            assert_eq!(
                super::database_network_priority(&json!({"NetworkSettings":{"Networks":networks}}))
                    .unwrap(),
                expected
            );
        }
        for networks in [
            json!({}),
            json!({"old":{}}),
            json!({"minimum":{"GwPriority":i64::MIN}}),
        ] {
            assert!(
                super::database_network_priority(&json!({"NetworkSettings":{"Networks":networks}}))
                    .is_err()
            );
        }
    }
}

#[cfg(test)]
#[path = "runtime_network_regression.rs"]
mod network_regression;

#[cfg(test)]
mod connection_name_tests {
    #[test]
    fn app_connection_names_are_bounded_and_url_safe() {
        assert_eq!(
            super::app_connection_name("todo-win-20261029", "dev"),
            "miy-app-todo-win-20261029-dev"
        );
        let long = super::app_connection_name(&"a".repeat(80), "prod");
        assert_eq!(long.len(), 63);
        assert!(long.starts_with("miy-app-aaaa"));
        assert_eq!(
            super::app_connection_name("x&y=z", "dev"),
            "miy-app-xyz-dev"
        );
    }
}

#[cfg(test)]
mod acceptance_tests {
    use super::*;
    #[test]
    fn acceptance_scope_is_explicit_and_failure_is_not_approval() {
        let mut checks = vec![AcceptanceCheck {
            scope: "browser navigation".into(),
            actor: "developer".into(),
            result: "passed".into(),
            evidence: "cancelled shell/back/forward navigation preserved draft".into(),
        }];
        assert!(validate_checks(&checks).is_ok());
        checks[0].result = "failed".into();
        assert!(validate_checks(&checks).is_err());
        checks[0].result = "not_run".into();
        assert!(validate_checks(&checks).is_err());
        assert!(validate_checks(&[]).is_ok()); // Legacy CLI remains supported, explicitly unstructured.
    }
}
