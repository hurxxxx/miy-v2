//! Inventory is read from the cluster catalog, the live registry and the independent archive ledger.
use crate::{
    State,
    api_error::{ApiError, ApiResult},
    auth::Principal,
    cli_databases::Operation,
    policy::{PlatformAction, Write},
};
use anyhow::{Context, Result, ensure};
use axum::{
    Extension, Json,
    extract::{Path, State as S},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use std::{path::PathBuf, time::Duration};
use uuid::Uuid;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    pub operation: Operation,
    pub target: Uuid,
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Submit {
    operation: Operation,
    target: Uuid,
    request_id: Uuid,
    snapshot: String,
    reason: String,
    confirmed: bool,
}

const INVENTORY: &str = "SELECT jsonb_build_object('id',id,'appId',app_instance_id,'appKey',app_key,'environment',environment,
    'installationId',installation_id,'status',classification,'runtimeStatus',runtime_status,'physical',physical_oid IS NOT NULL,
    'verifiedAt',verified_at,'archiveSha256',sha256,'archivedAt',archived_at,'reason',reason)
    FROM admin_database_inventory ORDER BY app_key NULLS LAST,environment,id";
const JOB: &str = "SELECT jsonb_build_object('id',id,'target',target,'operation',operation,
    'state',state,'error',error_code,'actor',actor,'reason',reason,'requestId',request_id,'updatedAt',updated_at,
    'previousAppInstanceId',CASE WHEN operation='delete_app' AND state='succeeded' THEN target END) FROM database_lifecycle_jobs";

pub async fn list(
    S(state): S<State>,
    Extension(p): Extension<Principal>,
) -> ApiResult<Json<Value>> {
    crate::domain::admin(&state, &p).await?;
    let dbs: Vec<Value> = sqlx::query_scalar(INVENTORY).fetch_all(&state.pool).await?;
    let apps:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',app_instance_id,'key',app_key,'owner',owner_subject,'name',name) FROM (SELECT app_instance_id,app_key,owner_subject,name FROM apps WHERE owner_subject IS NOT NULL UNION ALL SELECT id,app_key,owner_subject,app_key FROM retired_app_instances WHERE storage_cleanup<>'{}') registered ORDER BY app_key,app_instance_id").fetch_all(&state.pool).await?;
    let jobs: Vec<Value> =
        sqlx::query_scalar(&format!("{JOB} ORDER BY created_at DESC,id LIMIT 30"))
            .fetch_all(&state.pool)
            .await?;
    let unclassified:Vec<i64>=sqlx::query_scalar("SELECT oid::bigint FROM pg_catalog.pg_database WHERE left(datname,8)='miy_app_' AND datname !~ '^miy_app_[0-9a-f]{32}$' ORDER BY oid").fetch_all(&state.pool).await?;
    Ok(Json(
        json!({"databases":dbs,"apps":apps,"jobs":jobs,"unclassifiedPhysicalOids":unclassified}),
    ))
}

pub async fn get_job(
    S(state): S<State>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    crate::domain::admin(&state, &p).await?;
    let row = sqlx::query_scalar(&format!("{JOB} WHERE id=$1"))
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(row))
}

/// Authorized preview, preparation and runtime paths all consult this gate before reusing a database.
pub(crate) async fn blocker(
    pool: &PgPool,
    app: &str,
    environment: &str,
) -> sqlx::Result<Option<crate::runtime_contract::FailureCode>> {
    use crate::runtime_contract::FailureCode;
    let state:Option<String>=sqlx::query_scalar("SELECT classification FROM admin_database_inventory WHERE internal_app=$1 AND environment=$2 AND (archive_state<>'restored' OR classification IN ('mismatch','missing','archive_only'))")
        .bind(app).bind(environment).fetch_optional(pool).await?;
    Ok(state.as_deref().map(|classification| match classification {
        "mismatch" | "missing" => FailureCode::DatabaseNotReady,
        _ => FailureCode::DatabaseArchived,
    }))
}

pub(crate) async fn require_available(pool: &PgPool, app: &str, environment: &str) -> Result<()> {
    if let Some(code) = blocker(pool, app, environment).await? {
        anyhow::bail!(crate::runtime_contract::RuntimeFailure::new(code));
    }
    Ok(())
}

async fn busy(pool: &PgPool, app: &str, env: Option<&str>) -> Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT FROM app_dev_sessions WHERE app_id=$1 AND ($2::text IS NULL OR $2='dev') AND (status IN ('queued','preparing','ready') OR cleaned_at IS NULL))
        OR EXISTS(SELECT FROM runtime_jobs WHERE app_id=$1 AND ($2 IS NULL OR environment=$2) AND status IN ('queued','running'))
        OR EXISTS(SELECT FROM jobs j JOIN installations i ON i.id=j.installation_id WHERE i.app_id=$1 AND ($2 IS NULL OR i.environment=$2) AND j.status IN ('queued','running'))
        OR EXISTS(SELECT FROM app_builds WHERE app_id=$1 AND status IN ('receiving','queued','running'))")
        .bind(app).bind(env).fetch_one(pool).await?)
}

async fn inspect(pool: &PgPool, operation: Operation, id: Uuid) -> ApiResult<Value> {
    let (summary, block) = if operation == Operation::DeleteApp {
        if let Some(previous)=sqlx::query("SELECT app_key,owner_subject,storage_cleanup FROM retired_app_instances WHERE id=$1 AND storage_cleanup<>'{}'").bind(id).fetch_optional(pool).await? {
            let details=json!({"appId":id,"appKey":previous.get::<String,_>("app_key"),"owner":previous.get::<String,_>("owner_subject"),"pendingCleanup":true});
            let snapshot=crate::contract::hash(serde_json::to_vec(&json!([operation,id,details]))?);
            return Ok(json!({"operation":operation,"target":id,"details":details,"canSubmit":true,"snapshot":snapshot}));
        }
        let a = sqlx::query("SELECT id,app_key,owner_subject FROM apps WHERE app_instance_id=$1")
            .bind(id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(ApiError::not_found)?;
        let app: String = a.get("id");
        let owner: Option<String> = a.get("owner_subject");
        let resources:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_array(id,classification,sha256) FROM admin_database_inventory WHERE app_instance_id=$1 ORDER BY id").bind(id).fetch_all(pool).await?;
        let installs:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_array(id,runtime_status,control_generation) FROM installations WHERE app_id=$1 ORDER BY id").bind(&app).fetch_all(pool).await?;
        let official: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT FROM official_apps WHERE app_id=$1)")
                .bind(&app)
                .fetch_one(pool)
                .await?;
        let block = if owner.is_none() || official {
            Some("official_app_protected")
        } else if busy(pool, &app, None).await? {
            Some("operation_in_progress")
        } else if installs
            .iter()
            .any(|i| !matches!(i[1].as_str(), Some("removed" | "not_deployed")))
        {
            Some("remove_runtime_first")
        } else if resources.iter().any(|r| r[1] != "purged") {
            Some("purge_databases_first")
        } else {
            None
        };
        (
            json!({"appId":id,"appKey":a.get::<String,_>("app_key"),"owner":owner,"installations":installs,"databases":resources}),
            block,
        )
    } else {
        let row = sqlx::query("SELECT * FROM admin_database_inventory WHERE id=$1")
            .bind(id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(ApiError::not_found)?;
        let status: String = row.get("classification");
        let env: Option<String> = row.get("environment");
        let app: Option<String> = row.get("internal_app");
        let running = match &app {
            Some(app) => busy(pool, app, env.as_deref()).await?,
            None => false,
        };
        let archived = row.get::<Option<String>, _>("sha256");
        let connected:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM pg_stat_activity WHERE datname='miy_app_'||replace($1::uuid::text,'-',''))").bind(id).fetch_one(pool).await?;
        let runtime: Option<String> = row.get("runtime_status");
        let block = match operation {
            Operation::Verify if archived.is_some() => None,
            _ if matches!(status.as_str(), "mismatch" | "missing" | "untracked") => {
                Some("database_identity_unverified")
            }
            _ if running => Some("operation_in_progress"),
            _ if connected => Some("database_in_use"),
            Operation::Archive
                if matches!(status.as_str(), "development" | "retained" | "capturing")
                    || (status == "installed"
                        && matches!(runtime.as_deref(), Some("stopped" | "not_deployed"))) =>
            {
                None
            }
            Operation::Purge
                if matches!(status.as_str(), "archived" | "archive_only" | "purging")
                    && archived.is_some() =>
            {
                None
            }
            Operation::Restore
                if status == "capturing"
                    && app.is_some()
                    && row.get::<Option<i64>, _>("physical_oid").is_some()
                    && row.get::<Option<i64>, _>("physical_oid")
                        == row.get::<Option<i64>, _>("archive_oid") =>
            {
                None
            }
            Operation::Restore
                if matches!(
                    status.as_str(),
                    "archived" | "archive_only" | "purged" | "restoring" | "reactivating"
                ) && archived.is_some() =>
            {
                None
            }
            _ => Some("invalid_database_state"),
        };
        (
            json!({"databaseId":id,"appId":row.get::<Option<Uuid>,_>("app_instance_id"),"appKey":row.get::<Option<String>,_>("app_key"),
            "environment":env,"status":status,"runtimeStatus":runtime,"physicalOid":row.get::<Option<i64>,_>("physical_oid"),
            "generation":row.get::<Option<i64>,_>("schema_generation"),"archiveSha256":archived}),
            block,
        )
    };
    let snapshot =
        crate::contract::hash(serde_json::to_vec(&json!([operation, id, summary, block]))?);
    Ok(
        json!({"operation":operation,"target":id,"details":summary,"canSubmit":block.is_none(),"blocker":block,"snapshot":snapshot}),
    )
}

pub async fn preflight(
    S(state): S<State>,
    Extension(p): Extension<Principal>,
    Json(input): Json<Target>,
) -> ApiResult<Json<Value>> {
    crate::domain::admin(&state, &p).await?;
    Ok(Json(
        inspect(&state.pool, input.operation, input.target).await?,
    ))
}

pub async fn submit(
    S(state): S<State>,
    Extension(p): Extension<Principal>,
    Json(input): Json<Submit>,
) -> ApiResult<Json<Value>> {
    crate::domain::admin(&state, &p).await?;
    if !p.scopes.iter().any(|scope| scope == "miy.dev") {
        return Err(ApiError::forbidden());
    }
    let reason = input.reason.trim();
    if !input.confirmed
        || reason.is_empty()
        || reason.chars().count() > 300
        || input.snapshot.len() != 64
    {
        return Err(ApiError::bad("database_confirmation_required"));
    }
    let operation = input.operation.as_str();
    let mut tx = Write::begin(&state.pool).await?;
    for key in [
        format!("database-request:{}:{}", p.id, input.request_id),
        format!("database-operation:{}", input.target),
    ] {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(key)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(job)=sqlx::query("SELECT id,operation,target,reason,snapshot FROM database_lifecycle_jobs WHERE actor=$1 AND request_id=$2").bind(&p.id).bind(input.request_id).fetch_optional(&mut *tx).await? {
        if job.get::<&str,_>("operation")!=operation || job.get::<Uuid,_>("target")!=input.target
            || job.get::<&str,_>("reason")!=reason || job.get::<&str,_>("snapshot")!=input.snapshot {return Err(ApiError::conflict("idempotency_conflict"))}
        return Ok(Json(json!({"id":job.get::<Uuid,_>("id")})));
    }
    let plan = inspect(&state.pool, input.operation, input.target).await?;
    if plan["snapshot"] != input.snapshot {
        return Err(ApiError::conflict("database_state_changed"));
    }
    if let Some(code) = plan["blocker"].as_str() {
        return Err(ApiError::conflict(code));
    }
    let job = Uuid::new_v4();
    let added=sqlx::query("INSERT INTO database_lifecycle_jobs(id,actor,request_id,operation,target,snapshot,reason) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING")
        .bind(job).bind(&p.id).bind(input.request_id).bind(operation).bind(input.target).bind(input.snapshot).bind(reason).execute(&mut *tx).await?;
    if added.rows_affected() != 1 {
        return Err(ApiError::conflict("operation_in_progress"));
    }
    crate::audit::record(
        &mut tx,
        &p.id,
        &format!("database.{operation}.requested"),
        &input.target.to_string(),
    )
    .await?;
    tx.decide_platform(&p, PlatformAction::Administer)
        .await?
        .commit()
        .await?;
    Ok(Json(json!({"id":job})))
}

async fn helper(
    operation: &str,
    id: Uuid,
    oid: Option<i64>,
    digest: &str,
    activate: bool,
) -> Result<Value> {
    let result = tokio::process::Command::new("python3")
        .args([
            "-I",
            "-c",
            include_str!("../../../ops/miy-works/database_archive.py"),
            operation,
        ])
        .arg(id.to_string())
        .arg(oid.unwrap_or(0).to_string())
        .arg(digest)
        .arg(if activate { "activate" } else { "quarantine" })
        .kill_on_drop(true)
        .output()
        .await?;
    let value: Value =
        serde_json::from_slice(&result.stdout).context("archive_operation_failed")?;
    if !result.status.success() {
        anyhow::bail!(
            "{}",
            value["error"]
                .as_str()
                .unwrap_or("archive_operation_failed")
        );
    }
    Ok(value)
}

async fn resource_operation(
    pool: &PgPool,
    op: Operation,
    id: Uuid,
    reason: &str,
    job: Uuid,
) -> Result<()> {
    let row = sqlx::query("SELECT * FROM admin_database_inventory WHERE id=$1")
        .bind(id)
        .fetch_one(pool)
        .await?;
    let oid: Option<i64> = row.get("physical_oid");
    let sha: Option<String> = row.get("sha256");
    let tracked = row.get::<Option<String>, _>("internal_app").is_some();
    if op == Operation::Restore && row.get::<Option<&str>, _>("archive_state") == Some("capturing")
    {
        ensure!(
            tracked && oid.is_some() && oid == row.get::<Option<i64>, _>("archive_oid"),
            "database_identity_changed"
        );
        helper("activate", id, oid, row.get("login_roles"), true).await?;
        sqlx::query("UPDATE database_archives SET state='restored',operation_job=$2,updated_at=clock_timestamp() WHERE resource_id=$1").bind(id).bind(job).execute(pool).await?;
        return Ok(());
    }
    if op == Operation::Archive {
        let logins:Option<String>=sqlx::query_scalar("SELECT CASE WHEN count(*)=2 THEN coalesce(string_agg(substr(rolname,5,1),'' ORDER BY rolname) FILTER(WHERE rolcanlogin),'') END FROM pg_catalog.pg_roles WHERE rolname IN ('miy_m_'||replace($1::uuid::text,'-',''),'miy_r_'||replace($1::uuid::text,'-',''))")
            .bind(id).fetch_one(pool).await?;
        sqlx::query("INSERT INTO database_archives(resource_id,app_instance_id,app_key,environment,installation_id,database_name,physical_oid,state,reason,operation_job,login_roles)
            VALUES($1,$2,$3,$4,$5,'miy_app_'||replace($1::uuid::text,'-',''),$6,'capturing',$7,$8,$9) ON CONFLICT(resource_id) DO UPDATE SET state='capturing',
              physical_oid=excluded.physical_oid, reason=excluded.reason,operation_job=excluded.operation_job,
              login_roles=CASE WHEN database_archives.state='capturing' THEN database_archives.login_roles ELSE excluded.login_roles END
              WHERE database_archives.state IN ('restored','capturing')")
            .bind(id).bind(row.get::<Option<Uuid>,_>("app_instance_id")).bind(row.get::<String,_>("app_key")).bind(row.get::<String,_>("environment")).bind(row.get::<Option<Uuid>,_>("installation_id")).bind(oid).bind(reason).bind(job).bind(logins.context("database_identity_changed")?).execute(pool).await?;
        let out = helper("archive", id, oid, "", false).await?;
        sqlx::query("UPDATE database_archives SET state='archived',sha256=$2,verified_at=clock_timestamp(),archived_at=clock_timestamp(),updated_at=clock_timestamp() WHERE resource_id=$1").bind(id).bind(out["digest"].as_str().context("archive_digest_missing")?).execute(pool).await?;
    } else {
        let sha = sha.context("archive_digest_missing")?;
        match op {
            Operation::Verify => {
                helper("verify", id, oid, &sha, false).await?;
            }
            Operation::Purge => {
                ensure!(
                    oid.is_none() || row.get::<Option<i64>, _>("archive_oid") == oid,
                    "database_identity_changed"
                );
                sqlx::query("UPDATE database_archives SET state='purging',operation_job=$2 WHERE resource_id=$1").bind(id).bind(job).execute(pool).await?;
                let purge_digest = if oid.is_some() {
                    // Verify the retained recovery file before taking the final frozen snapshot.
                    // Neither a corrupt backup nor a dump/restore failure authorizes a drop.
                    helper("verify", id, oid, &sha, false).await?;
                    let fresh = helper("archive", id, oid, "", false).await?;
                    let digest = fresh["digest"]
                        .as_str()
                        .context("archive_digest_missing")?
                        .to_owned();
                    sqlx::query("UPDATE database_archives SET sha256=$2,verified_at=clock_timestamp() WHERE resource_id=$1")
                        .bind(id).bind(&digest).execute(pool).await?;
                    digest
                } else {
                    sha.clone()
                };
                helper("purge", id, row.get("archive_oid"), &purge_digest, false).await?;
                sqlx::query("UPDATE database_archives SET state='purged',updated_at=clock_timestamp() WHERE resource_id=$1").bind(id).execute(pool).await?;
            }
            Operation::Restore => {
                let previous: Option<i64> = row.get("archive_oid");
                if row.get::<Option<&str>, _>("archive_state") != Some("reactivating") {
                    let restore_oid = if oid == previous { oid } else { None };
                    sqlx::query("UPDATE database_archives SET state='restoring',operation_job=$2 WHERE resource_id=$1").bind(id).bind(job).execute(pool).await?;
                    let out = helper("restore", id, restore_oid, &sha, tracked).await?;
                    sqlx::query("UPDATE database_archives SET state=$2,physical_oid=$3,updated_at=clock_timestamp() WHERE resource_id=$1").bind(id)
                        .bind(if tracked {"reactivating"}else{"archived"}).bind(out["oid"].as_i64().context("database_identity_changed")?).execute(pool).await?;
                }
                if tracked {
                    let confirmed: i64 = sqlx::query_scalar(
                        "SELECT physical_oid FROM database_archives WHERE resource_id=$1",
                    )
                    .bind(id)
                    .fetch_one(pool)
                    .await?;
                    helper(
                        "activate",
                        id,
                        Some(confirmed),
                        row.get("login_roles"),
                        true,
                    )
                    .await?;
                    sqlx::query("UPDATE database_archives SET state='restored',operation_job=$2,updated_at=clock_timestamp() WHERE resource_id=$1").bind(id).bind(job).execute(pool).await?;
                }
            }
            _ => anyhow::bail!("invalid_archive_operation"),
        }
        sqlx::query(
            "UPDATE database_archives SET verified_at=clock_timestamp() WHERE resource_id=$1",
        )
        .bind(id)
        .execute(pool)
        .await?;
    }
    Ok(())
}

async fn delete_app(pool: &PgPool, instance: Uuid, actor: &str, job: Uuid) -> Result<()> {
    // Recheck recoverability even when the physical purge happened hours ago.
    let archives=sqlx::query("SELECT resource_id,sha256 FROM database_archives WHERE app_instance_id=$1 AND state='purged' ORDER BY resource_id")
        .bind(instance).fetch_all(pool).await?;
    for archive in archives {
        helper(
            "verify",
            archive.get("resource_id"),
            None,
            archive.try_get("sha256")?,
            false,
        )
        .await?;
    }
    let mut tx = pool.begin().await?;
    let owner: String = sqlx::query_scalar(
        "SELECT owner_subject FROM apps WHERE app_instance_id=$1 AND owner_subject IS NOT NULL",
    )
    .bind(instance)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
        .bind(&owner)
        .fetch_one(&mut *tx)
        .await?;
    let app=sqlx::query("SELECT id,app_key,owner_subject,initial_dev_installation_id FROM apps WHERE app_instance_id=$1 FOR UPDATE").bind(instance).fetch_one(&mut *tx).await?;
    let internal: String = app.get("id");
    let key: String = app.get("app_key");
    ensure!(
        app.get::<Option<String>, _>("owner_subject").as_deref() == Some(&owner),
        "app_owner_changed"
    );
    crate::official_catalog::lock_app(&mut tx, &internal).await?;
    let admin: bool =
        sqlx::query_scalar("SELECT admin AND enabled FROM users WHERE id=$1 FOR SHARE")
            .bind(actor)
            .fetch_one(&mut *tx)
            .await?;
    ensure!(admin, "permission_revoked");
    let plan = inspect(pool, Operation::DeleteApp, instance)
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    ensure!(plan["canSubmit"] == true, "database_state_changed");
    // Preserve only identifiers needed to finish physical cleanup after a crash.
    let installs: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM installations WHERE app_id=$1")
        .bind(&internal)
        .fetch_all(&mut *tx)
        .await?;
    let builds: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM app_builds WHERE app_id=$1")
        .bind(&internal)
        .fetch_all(&mut *tx)
        .await?;
    let resources: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM db_resources WHERE app_id=$1")
        .bind(&internal)
        .fetch_all(&mut *tx)
        .await?;
    let cleanup =
        json!({"internal":internal,"installations":installs,"builds":builds,"resources":resources});
    sqlx::query("INSERT INTO retired_app_instances(id,app_key,owner_subject,job_id,storage_cleanup) VALUES($1,$2,$3,$4,$5)")
        .bind(instance).bind(&key).bind(&owner).bind(job).bind(cleanup).execute(&mut *tx).await?;
    // A concurrent approval could rebind just part of a JSON map; lock those rows
    // before deriving the keys to revoke in the following statement.
    sqlx::query("SELECT installation_id FROM installation_permissions WHERE EXISTS(
        SELECT FROM jsonb_each_text(connection_targets) WHERE value=$1) ORDER BY installation_id,release_id FOR UPDATE")
        .bind(instance.to_string()).fetch_all(&mut *tx).await?;
    // Additional approvals granted to callers also belong to this registration.
    // The immutable release manifests and prior approvals remain available for audit.
    sqlx::query("WITH revoked AS (
          SELECT installation_id,release_id,array_agg(key) AS rights FROM installation_permissions
          CROSS JOIN LATERAL jsonb_each_text(connection_targets) binding WHERE value=$1
          GROUP BY installation_id,release_id), changed AS (
          UPDATE installation_permissions p SET permissions=p.permissions-r.rights,reviewed_permissions=p.reviewed_permissions-r.rights,
            connection_targets=p.connection_targets-r.rights,revision=p.revision+1,approved_by=$2,approved_at=now()
          FROM revoked r WHERE (p.installation_id,p.release_id)=(r.installation_id,r.release_id)
            AND EXISTS(SELECT FROM unnest(r.rights) k WHERE p.connection_targets->>k=$1)
          RETURNING p.installation_id,p.release_id,p.revision,p.permissions,p.connection_targets)
        INSERT INTO installation_permission_history(installation_id,release_id,revision,permissions,actor,connection_targets)
          SELECT installation_id,release_id,revision,permissions,$2,connection_targets FROM changed")
        .bind(instance.to_string()).bind(actor).execute(&mut *tx).await?;
    sqlx::query(
        "UPDATE business_connections SET revoked_at=clock_timestamp()
        WHERE channel='app' AND client=$1 AND revoked_at IS NULL",
    )
    .bind(instance.to_string())
    .execute(&mut *tx)
    .await?;
    for statement in DELETE_APP {
        sqlx::query(statement)
            .bind(&internal)
            .execute(&mut *tx)
            .await?;
    }
    // Shortcut rows reference the immutable app instance and cascade on deletion.
    sqlx::query("UPDATE user_preferences SET
        pinned_panels=ARRAY(SELECT p FROM unnest(pinned_panels) p WHERE split_part(p,'/',1)<>ALL($1::text[]))
        WHERE EXISTS(SELECT FROM unnest(pinned_panels) p WHERE split_part(p,'/',1)=ANY($1))")
        .bind(vec![internal.clone(),instance.to_string()]).execute(&mut *tx).await?;
    crate::audit::record(&mut tx, actor, "app.deleted", &instance.to_string())
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    tx.commit().await?;
    finish_storage(pool, instance).await
}

// Delete every live association by immutable internal key or installation ID.
// Origin reservations deliberately survive installation deletion (ON DELETE SET NULL).
// A row that refers to another one goes first. The lifecycle test compares this
// order with every foreign key, so a new table cannot make deletion fail halfway.
const DELETE_APP: &[&str] = &[
    "DELETE FROM app_call_tokens WHERE installation_id IN (SELECT id FROM installations WHERE app_id=$1) OR delegation_id IN (SELECT id FROM delegations WHERE app_id=$1)",
    "DELETE FROM app_file_downloads WHERE installation_id IN (SELECT id FROM installations WHERE app_id=$1)",
    "DELETE FROM app_files WHERE installation_id IN (SELECT id FROM installations WHERE app_id=$1)",
    "DELETE FROM app_frame_sessions WHERE installation_id IN (SELECT id FROM installations WHERE app_id=$1)",
    "DELETE FROM app_frame_codes WHERE installation_id IN (SELECT id FROM installations WHERE app_id=$1)",
    "DELETE FROM installation_permission_history WHERE installation_id IN (SELECT id FROM installations WHERE app_id=$1)",
    "DELETE FROM installation_permissions WHERE installation_id IN (SELECT id FROM installations WHERE app_id=$1)",
    "DELETE FROM release_checks WHERE release_id IN (SELECT id FROM releases WHERE app_id=$1)",
    "DELETE FROM runtime_log_requests WHERE app_id=$1",
    "DELETE FROM promotion_requests WHERE app_id=$1",
    "DELETE FROM runtime_jobs WHERE app_id=$1",
    "DELETE FROM jobs WHERE installation_id IN (SELECT id FROM installations WHERE app_id=$1)",
    "DELETE FROM preview_browser_logins WHERE app_id=$1",
    "DELETE FROM app_dev_sessions WHERE app_id=$1",
    "DELETE FROM db_resources WHERE app_id=$1",
    "DELETE FROM installations WHERE app_id=$1",
    "DELETE FROM releases WHERE app_id=$1",
    "DELETE FROM image_imports WHERE app_id=$1",
    "DELETE FROM image_uploads WHERE app_id=$1",
    "DELETE FROM app_builds WHERE app_id=$1",
    "DELETE FROM cli_sessions WHERE delegation_id IN (SELECT id FROM delegations WHERE app_id=$1)",
    "DELETE FROM delegations WHERE app_id=$1",
    "DELETE FROM group_grants WHERE app_id=$1",
    "DELETE FROM grants WHERE app_id=$1",
    "DELETE FROM app_controls WHERE app_id=$1",
    "DELETE FROM app_admission WHERE app_id=$1",
    "DELETE FROM notification_mutes WHERE app_id=$1",
    "DELETE FROM app_registrations WHERE app_id=$1",
    "DELETE FROM apps WHERE id=$1",
];

async fn remove_owned(path: PathBuf) -> Result<()> {
    match tokio::fs::symlink_metadata(&path).await {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(m) if m.is_dir() && !m.is_symlink() => {
            tokio::fs::remove_dir_all(path).await?;
            Ok(())
        }
        Ok(_) => {
            tokio::fs::remove_file(path).await?;
            Ok(())
        }
    }
}
async fn finish_storage(pool: &PgPool, id: Uuid) -> Result<()> {
    let cleanup: Value =
        sqlx::query_scalar("SELECT storage_cleanup FROM retired_app_instances WHERE id=$1")
            .bind(id)
            .fetch_one(pool)
            .await?;
    if let Some(internal) = cleanup["internal"].as_str() {
        ensure!(
            crate::contract::valid_id(internal),
            "invalid_storage_identity"
        );
        let root = PathBuf::from(std::env::var("MIY_ARTIFACTS")?);
        for base in [
            root.clone(),
            root.join(".files"),
            root.join(".builds"),
            root.join(".builds/sources"),
        ] {
            match tokio::fs::symlink_metadata(base).await {
                Ok(meta) => ensure!(
                    meta.is_dir() && !meta.is_symlink(),
                    "invalid_storage_directory"
                ),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        for installation in serde_json::from_value::<Vec<Uuid>>(cleanup["installations"].clone())? {
            remove_owned(root.join(".files").join(installation.to_string())).await?;
        }
        for build in serde_json::from_value::<Vec<Uuid>>(cleanup["builds"].clone())? {
            for extension in ["tar", "part"] {
                remove_owned(root.join(".builds").join(format!("{build}.{extension}"))).await?;
            }
        }
        remove_owned(root.join(".builds/sources").join(internal)).await?;
        for resource in serde_json::from_value::<Vec<Uuid>>(cleanup["resources"].clone())? {
            helper("retire_roles", resource, None, "", false).await?;
        }
        sqlx::query("UPDATE retired_app_instances SET storage_cleanup='{}' WHERE id=$1")
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

async fn work(pool: &PgPool, row: &sqlx::postgres::PgRow) -> Result<()> {
    let actor: &str = row.get("actor");
    let job: Uuid = row.get("id");
    let id: Uuid = row.get("target");
    let op: Operation = serde_json::from_value(json!(row.get::<&str, _>("operation")))?;
    let allowed: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM users WHERE id=$1 AND enabled AND admin)")
            .bind(actor)
            .fetch_one(pool)
            .await?;
    ensure!(allowed, "permission_revoked");
    let mut guard = pool.acquire().await?;
    guard.close_on_drop();
    // Cross-lane serialization includes previews and environment control operations.
    let keys: Vec<String> = if op == Operation::DeleteApp {
        let retired: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM retired_app_instances WHERE id=$1 AND job_id=$2)",
        )
        .bind(id)
        .bind(job)
        .fetch_one(pool)
        .await?;
        if retired {
            return finish_storage(pool, id).await;
        }
        let pending:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM retired_app_instances WHERE id=$1 AND storage_cleanup<>'{}')").bind(id).fetch_one(pool).await?;
        if pending {
            let reviewed = inspect(pool, op, id)
                .await
                .map_err(|e| anyhow::anyhow!(e.code))?;
            ensure!(
                reviewed["snapshot"] == row.get::<&str, _>("snapshot"),
                "database_state_changed"
            );
            return finish_storage(pool, id).await;
        }
        let app: String = sqlx::query_scalar("SELECT id FROM apps WHERE app_instance_id=$1")
            .bind(id)
            .fetch_one(pool)
            .await?;
        vec![format!("runtime:{app}:dev"), format!("runtime:{app}:prod")]
    } else {
        let scope = sqlx::query(
            "SELECT internal_app,environment FROM admin_database_inventory WHERE id=$1",
        )
        .bind(id)
        .fetch_one(pool)
        .await?;
        if let (Some(app), Some(env)) = (
            scope.get::<Option<String>, _>("internal_app"),
            scope.get::<Option<String>, _>("environment"),
        ) {
            vec![format!("runtime:{app}:{env}")]
        } else {
            vec![format!("database-archive:{id}")]
        }
    };
    for key in keys {
        sqlx::query("SELECT pg_advisory_lock(hashtextextended($1,0))")
            .bind(key)
            .execute(&mut *guard)
            .await?;
    }
    if row.get::<bool, _>("checked") {
        let completed: Option<String> = sqlx::query_scalar(
            "SELECT state FROM database_archives WHERE resource_id=$1 AND operation_job=$2",
        )
        .bind(id)
        .bind(job)
        .fetch_optional(pool)
        .await?;
        if matches!(
            (op, completed.as_deref()),
            (Operation::Archive, Some("archived"))
                | (Operation::Purge, Some("purged"))
                | (Operation::Restore, Some("restored" | "archived"))
        ) {
            return Ok(());
        }
    }
    let reviewed = inspect(pool, op, id)
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    if !row.get::<bool, _>("checked") {
        ensure!(
            reviewed["snapshot"] == row.get::<&str, _>("snapshot"),
            "database_state_changed"
        );
    }
    if let Some(reason) = reviewed["blocker"].as_str() {
        anyhow::bail!("{reason}");
    }
    sqlx::query("UPDATE database_lifecycle_jobs SET state='running',checked=true,updated_at=clock_timestamp() WHERE id=$1").bind(job).execute(pool).await?;
    if op == Operation::DeleteApp {
        delete_app(pool, id, actor, job).await
    } else {
        resource_operation(pool, op, id, row.get("reason"), job).await
    }
}

pub async fn run(pool: &PgPool) -> Result<()> {
    loop {
        // worker::run holds the cluster-wide runner ownership lock while this
        // lane is alive. Durable checkpoints are reclaimed on its next startup.
        if let Some(job)=sqlx::query("SELECT * FROM database_lifecycle_jobs WHERE state IN ('queued','running') ORDER BY created_at,id LIMIT 1").fetch_optional(pool).await? {
            let result=work(pool,&job).await;
            let message=result.as_ref().err().map(ToString::to_string);
            let code=message.as_deref().map(|x|if x.len()<=64 && x.bytes().all(|b|b.is_ascii_lowercase()||b==b'_'){x}else{"database_operation_failed"});
            sqlx::query("UPDATE database_lifecycle_jobs SET state=$2,error_code=$3,updated_at=clock_timestamp() WHERE id=$1").bind(job.get::<Uuid,_>("id"))
                .bind(if result.is_ok(){"succeeded"}else{"failed"}).bind(code).execute(pool).await?;
        }else{
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// The app's databases are gone when these statements run. One reference
    /// that they leave behind would strand the app halfway, so compare their
    /// order with every foreign key of the migrated schema.
    async fn deletes_references_first(pool: &PgPool) -> Result<()> {
        let mut gone = DELETE_APP
            .iter()
            .enumerate()
            .map(|(step, statement)| (statement.split(' ').nth(2).unwrap().to_owned(), step))
            .collect::<HashMap<_, _>>();
        let keys: Vec<(String, String, bool)> = sqlx::query_as(
            "SELECT conrelid::regclass::text,confrelid::regclass::text,confdeltype='c'
            FROM pg_constraint WHERE contype='f' AND confdeltype IN ('a','r','c') AND conrelid<>confrelid",
        )
        .fetch_all(pool)
        .await?;
        // The database itself removes what cascades from a listed table.
        loop {
            let before = gone.clone();
            for (table, target, _) in keys.iter().filter(|key| key.2) {
                if let Some(step) = gone.get(target).copied() {
                    let own = gone.entry(table.clone()).or_insert(step);
                    *own = step.min(*own);
                }
            }
            if gone == before {
                break;
            }
        }
        for (table, target, _) in keys.iter().filter(|key| !key.2) {
            let Some(step) = gone.get(target) else {
                continue;
            };
            match (table.as_str(), target.as_str()) {
                // An official app is refused before anything is deleted.
                ("official_apps", "apps")
                // A delegated session cannot start another delegation.
                | ("delegations", "cli_sessions") => {}
                _ => assert!(
                    gone.get(table).is_some_and(|own| own <= step),
                    "deleting {target} fails while {table} refers to it"
                ),
            }
        }
        Ok(())
    }

    // Invoked by ops/miy-works/test_database_archive.py. The name, host and
    // container label prove that the caller constructed the disposable fixture.
    #[tokio::test]
    #[ignore = "requires the disposable PostgreSQL lifecycle fixture"]
    async fn delete_isolated_app_preserves_peers() -> Result<()> {
        let url = std::env::var("MIY_LIFECYCLE_TEST_URL")?;
        let parsed = url::Url::parse(&url)?;
        ensure!(
            parsed.host_str() == Some("127.0.0.1")
                && parsed.port().is_some()
                && parsed.path() == "/miy_lifecycle_test",
            "isolated_database_required"
        );
        let container = std::env::var("MIY_DATABASE_CONTAINER")?;
        ensure!(
            container.starts_with("miy-lifecycle-test-") && container.len() == 51,
            "isolated_container_required"
        );
        let label = tokio::process::Command::new("docker")
            .args([
                "inspect",
                "--format",
                "{{index .Config.Labels \"org.miy.lifecycle-test\"}}",
                &container,
            ])
            .output()
            .await?;
        ensure!(
            label.status.success() && std::str::from_utf8(&label.stdout)?.trim() == container,
            "isolated_container_required"
        );
        let pool = PgPool::connect(&url).await?;
        sqlx::query("INSERT INTO users(id,name,admin) VALUES('operator','operator',true),('alpha','alpha',false),('beta','beta',false)").execute(&pool).await?;
        let alpha = Uuid::new_v4();
        let beta = Uuid::new_v4();
        let app_a = format!("i-{}", alpha.simple());
        let app_b = format!("i-{}", beta.simple());
        for (app, instance, owner) in [(&app_a, alpha, "alpha"), (&app_b, beta, "beta")] {
            sqlx::query("INSERT INTO apps(id,app_instance_id,app_key,name,owner_subject) VALUES($1,$2,'shared','Shared',$3)")
                .bind(app).bind(instance).bind(owner).execute(&pool).await?;
            sqlx::query("INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,'dev','develop')")
                .bind(owner).bind(app).execute(&pool).await?;
        }
        // Two permissions of the same requested key were individually pinned to different app UUIDs.
        let rel = Uuid::new_v4();
        let install = Uuid::new_v4();
        sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest) VALUES($1,$2,'1.0.0','fixture',$3)")
            .bind(rel).bind(&app_b).bind(json!({"requestedPermissions":["app:shared:read","app:shared:write"]})).execute(&pool).await?;
        sqlx::query(
            "INSERT INTO installations(id,app_id,environment,release_id) VALUES($1,$2,'dev',$3)",
        )
        .bind(install)
        .bind(&app_b)
        .bind(rel)
        .execute(&pool)
        .await?;
        sqlx::query("INSERT INTO installation_permissions(installation_id,release_id,revision,permissions,reviewed_permissions,approved_by,connection_targets) VALUES($1,$2,1,$3,$3,'operator',$4)")
            .bind(install).bind(rel).bind(json!(["app:shared:read","app:shared:write"]))
            .bind(json!({"app:shared:read":alpha,"app:shared:write":beta})).execute(&pool).await?;
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        for (id, app) in [(a, &app_a), (b, &app_b)] {
            let u = id.simple();
            sqlx::query("INSERT INTO db_resources(id,app_id,environment,database_name,owner_role,migration_role,runtime_role,migration_secret,runtime_secret)
                VALUES($1,$2,'dev',$3,$4,$5,$6,'fixture','fixture')")
                .bind(id).bind(app).bind(format!("miy_app_{u}")).bind(format!("miy_o_{u}")).bind(format!("miy_m_{u}")).bind(format!("miy_r_{u}")).execute(&pool).await?;
            sqlx::raw_sql(&format!("CREATE ROLE miy_o_{u} NOLOGIN; CREATE ROLE miy_m_{u} LOGIN; CREATE ROLE miy_r_{u} LOGIN; GRANT miy_o_{u} TO miy_m_{u}")).execute(&pool).await?;
            sqlx::query(&format!("CREATE DATABASE miy_app_{u}"))
                .execute(&pool)
                .await?;
            let mut target = parsed.clone();
            target.set_path(&format!("miy_app_{u}"));
            let db = PgPool::connect(target.as_str()).await?;
            sqlx::raw_sql(&format!("REVOKE ALL ON DATABASE miy_app_{u} FROM PUBLIC; CREATE SCHEMA app AUTHORIZATION miy_o_{u}; SET ROLE miy_o_{u}; CREATE TABLE app.saved(x integer); INSERT INTO app.saved VALUES(7)")).execute(&db).await?;
            db.close().await;
        }
        async fn do_work(pool: &PgPool, op: Operation, id: Uuid) -> Result<Uuid> {
            let plan = inspect(pool, op, id)
                .await
                .map_err(|e| anyhow::anyhow!(e.code))?;
            ensure!(
                plan["canSubmit"] == true,
                "unexpected blocker {:?}",
                plan["blocker"]
            );
            let job = Uuid::new_v4();
            let row=sqlx::query("INSERT INTO database_lifecycle_jobs(id,actor,request_id,operation,target,snapshot,reason) VALUES($1,'operator',$1,$2,$3,$4,'fixture') RETURNING *")
                .bind(job).bind(op.as_str()).bind(id).bind(plan["snapshot"].as_str().unwrap()).fetch_one(pool).await?;
            work(pool, &row).await?;
            sqlx::query("UPDATE database_lifecycle_jobs SET state='succeeded' WHERE id=$1")
                .bind(job)
                .execute(pool)
                .await?;
            Ok(job)
        }
        assert_eq!(
            inspect(&pool, Operation::DeleteApp, alpha).await.unwrap()["blocker"],
            "purge_databases_first"
        );
        do_work(&pool, Operation::Archive, b).await?;
        sqlx::query(&format!("ALTER ROLE miy_r_{} NOLOGIN", a.simple()))
            .execute(&pool)
            .await?;
        do_work(&pool, Operation::Archive, a).await?;
        sqlx::query(
            "UPDATE database_archives SET state='capturing',sha256=NULL WHERE resource_id=$1",
        )
        .bind(a)
        .execute(&pool)
        .await?;
        do_work(&pool, Operation::Restore, a).await?;
        assert!(
            !sqlx::query_scalar::<_, bool>("SELECT rolcanlogin FROM pg_roles WHERE rolname=$1")
                .bind(format!("miy_r_{}", a.simple()))
                .fetch_one(&pool)
                .await?
        );
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT rolcanlogin FROM pg_roles WHERE rolname=$1")
                .bind(format!("miy_m_{}", a.simple()))
                .fetch_one(&pool)
                .await?
        );
        do_work(&pool, Operation::Archive, a).await?;
        do_work(&pool, Operation::Purge, a).await?;
        deletes_references_first(&pool).await?;
        // A release that a reviewer turned down, and a subscription that this
        // app has to an app which stays.
        let sent = Uuid::new_v4();
        sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest) VALUES($1,$2,'1.0.0','fixture','{}')")
            .bind(sent).bind(&app_a).execute(&pool).await?;
        sqlx::query("INSERT INTO promotion_requests(app_id,release_id,actor,request_id,summary,evidence_hash,resolved_at,resolved_by,decision,reason)
            VALUES($1,$2,'alpha',gen_random_uuid(),'fixture',repeat('a',64),now(),'operator','rejected','fixture')")
            .bind(&app_a).bind(sent).execute(&pool).await?;
        for client in [alpha, beta] {
            sqlx::query("INSERT INTO business_connections(installation_id,environment,resource,contract_hash,channel,client,label,operations,fields,subscribe,approved_by)
                VALUES($1,'dev','items',repeat('a',64),'app',$2,'fixture',ARRAY['get'],ARRAY['name'],true,'operator')")
                .bind(install).bind(client.to_string()).execute(&pool).await?;
        }
        do_work(&pool, Operation::DeleteApp, alpha).await?;
        let subscribed: Vec<String> = sqlx::query_scalar(
            "SELECT client FROM business_connections WHERE installation_id=$1 AND revoked_at IS NULL",
        )
        .bind(install)
        .fetch_all(&pool)
        .await?;
        assert_eq!(subscribed, [beta.to_string()]);
        assert!(sqlx::query_scalar::<_,bool>("SELECT storage_cleanup='{}' AND owner_subject='alpha' FROM retired_app_instances WHERE id=$1").bind(alpha).fetch_one(&pool).await?);
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM apps WHERE app_key='shared' AND app_instance_id=$1"
            )
            .bind(beta)
            .fetch_one(&pool)
            .await?,
            1
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM grants WHERE user_id='beta' AND app_id=$1"
            )
            .bind(&app_b)
            .fetch_one(&pool)
            .await?,
            1
        );
        let peer:Value=sqlx::query_scalar("SELECT connection_targets FROM installation_permission_history WHERE installation_id=$1 AND revision=2").bind(install).fetch_one(&pool).await?;
        assert_eq!(peer, json!({"app:shared:write":beta}));
        assert_eq!(
            sqlx::query_scalar::<_, String>(
                "SELECT classification FROM admin_database_inventory WHERE id=$1"
            )
            .bind(b)
            .fetch_one(&pool)
            .await?,
            "archived"
        );
        do_work(&pool, Operation::Restore, a).await?;
        assert!(sqlx::query_scalar::<_,bool>("SELECT classification='archived' AND internal_app IS NULL AND app_instance_id=$2 FROM admin_database_inventory WHERE id=$1").bind(a).bind(alpha).fetch_one(&pool).await?);
        assert!(
            !sqlx::query_scalar::<_, bool>("SELECT rolcanlogin FROM pg_roles WHERE rolname=$1")
                .bind(format!("miy_r_{}", a.simple()))
                .fetch_one(&pool)
                .await?
        );
        // Losing a previously archived physical database leaves an actionable
        // restore from the independently registered recovery copy.
        sqlx::query(&format!("DROP DATABASE miy_app_{}", b.simple()))
            .execute(&pool)
            .await?;
        assert_eq!(
            sqlx::query_scalar::<_, String>(
                "SELECT classification FROM admin_database_inventory WHERE id=$1"
            )
            .bind(b)
            .fetch_one(&pool)
            .await?,
            "archive_only"
        );
        assert!(blocker(&pool, &app_b, "dev").await?.is_some());
        do_work(&pool, Operation::Restore, b).await?;
        assert!(blocker(&pool, &app_b, "dev").await?.is_none());
        let untracked = Uuid::new_v4();
        sqlx::query(&format!("CREATE DATABASE miy_app_{}", untracked.simple()))
            .execute(&pool)
            .await?;
        assert_eq!(
            inspect(&pool, Operation::Purge, untracked).await.unwrap()["blocker"],
            "database_identity_unverified"
        );
        Ok(())
    }
}
