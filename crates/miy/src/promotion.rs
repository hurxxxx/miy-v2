//! Dev submits evidence. Only the existing, separately authorized prod runtime
//! operation can consume a pending request. Both actions have durable receipts.
use crate::{
    State,
    acceptance_contract::PromotionSubmission,
    api_error::{ApiError, ApiResult},
    auth::{BrowserPurpose, Principal},
    contract::hash,
    delegations::Action,
    policy::{self, AppAction, Write},
    runtime,
    runtime_contract::{ExpectedState, ReviewPin},
};
use axum::{
    Extension, Json,
    extract::{Path, Query, State as S},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

const REQUEST: AppAction = AppAction::Request(Action::Accept);
const APPROVE: AppAction = AppAction::Request(Action::Promote);

fn changed() -> ApiError {
    ApiError::conflict("promotion_review_changed")
}

// Only the immutable request identifier connects decisions. The summary,
// rejection reason and private verification notes stay outside the audit log.
async fn audit_request(
    conn: &mut PgConnection,
    actor: &str,
    app: &str,
    id: Uuid,
    event: &str,
) -> ApiResult<()> {
    crate::audit::record(conn, actor, event, &format!("app:{app}:promotion:{id}")).await
}

async fn lock(conn: &mut PgConnection, app: &str) -> ApiResult<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('promotion:'||$1,0))")
        .bind(app)
        .execute(conn)
        .await?;
    Ok(())
}

// This value is never returned to a dev caller. It binds the exact release,
// recorded acceptance, dev generation, schema and approved permissions.
async fn evidence(
    db: impl sqlx::PgExecutor<'_>,
    app: &str,
    release: Uuid,
) -> ApiResult<Option<Value>> {
    let row=sqlx::query_scalar("SELECT jsonb_build_object('release',r.id,'image',r.image_id,
        'source',r.source_commit,'artifact',r.artifact_hash,'checks',to_jsonb(c),
        'permissions',p.revision,'requested',r.manifest->'requestedPermissions',
        'installation',i.id,'generation',i.control_generation,'schema',d.schema_generation,
        'database',d.id,'icon',a.dev_icon_key)
        FROM installations i JOIN apps a ON a.id=i.app_id
        JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
        JOIN release_checks c ON c.release_id=r.id AND c.installation_id=i.id
        JOIN db_resources d ON d.app_id=i.app_id AND d.environment='dev' AND d.status='ready' AND d.schema_fingerprint=c.schema_fingerprint
        LEFT JOIN installation_permissions p ON p.installation_id=i.id AND p.release_id=r.id
        WHERE i.app_id=$1 AND r.id=$2 AND i.environment='dev' AND i.runtime_image=r.image_id
        AND i.db_status='ready' AND i.runtime_status='running' AND i.desired_state='running'
        AND i.health_status='healthy' AND NOT EXISTS (SELECT FROM runtime_jobs j WHERE j.app_id=i.app_id
            AND j.environment='dev' AND j.status IN ('queued','running'))")
        .bind(app).bind(release).fetch_optional(db).await?;
    Ok(row)
}

pub async fn create(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(app): Path<String>,
    Json(input): Json<PromotionSubmission>,
) -> ApiResult<Json<Value>> {
    submit(&s, &p, &app, input).await.map(Json)
}
pub(crate) async fn submit(
    s: &State,
    p: &Principal,
    app: &str,
    input: PromotionSubmission,
) -> ApiResult<Value> {
    policy::require(s, p, app, "dev", REQUEST).await?;
    let summary = input.summary.trim();
    if input.request_id.is_nil()
        || input.release_id.is_nil()
        || summary.is_empty()
        || summary.chars().count() > 2000
        || summary
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(ApiError::bad("invalid_promotion_request"));
    }
    let mut tx = Write::begin(&s.pool).await?;
    lock(&mut tx, app).await?;
    let existing=sqlx::query("SELECT id,app_id,release_id,summary,delegation_id FROM promotion_requests WHERE actor=$1 AND request_id=$2")
        .bind(&p.id).bind(input.request_id).fetch_optional(&mut *tx).await?;
    let id: Uuid = if let Some(row) = existing {
        if row.get::<&str, _>("app_id") != app
            || row.get::<Uuid, _>("release_id") != input.release_id
            || row.get::<&str, _>("summary") != summary
            || row.get::<Option<Uuid>, _>("delegation_id") != p.delegation_id
        {
            return Err(ApiError::conflict("idempotency_conflict"));
        }
        row.get("id")
    } else {
        let release = input.release_id;
        let image = runtime::tested_image(&s.pool, app, release)
            .await?
            .ok_or_else(|| ApiError::conflict("release_not_tested_in_dev"))?;
        let value = evidence(&s.pool, app, release).await?.ok_or_else(changed)?;
        if !runtime::server_built(&s.pool, app, &image).await?
            || !value["checks"]["checks"]
                .as_array()
                .is_some_and(|items| items.iter().any(|c| c["result"] == "passed"))
        {
            return Err(ApiError::conflict("structured_acceptance_required"));
        }
        let pending:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM runtime_jobs WHERE app_id=$1
            AND environment='prod' AND status IN ('queued','running')) OR EXISTS(SELECT FROM installations
            WHERE app_id=$1 AND environment='prod' AND release_id=$2 AND runtime_status='running')")
            .bind(app).bind(release).fetch_one(&mut *tx).await?;
        if pending {
            return Err(ApiError::conflict(
                "promotion_already_in_progress_or_current",
            ));
        }
        let id: Uuid = sqlx::query_scalar("INSERT INTO promotion_requests(app_id,release_id,actor,delegation_id,request_id,summary,evidence_hash)
            VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING RETURNING id")
            .bind(app).bind(release).bind(&p.id).bind(p.delegation_id).bind(input.request_id).bind(summary)
            .bind(hash(serde_json::to_vec(&value)?)).fetch_optional(&mut *tx).await?
            .ok_or_else(||ApiError::conflict("promotion_request_exists"))?;
        audit_request(&mut tx, &p.id, app, id, "promotion.submitted").await?;
        id
    };
    let result = record(&mut tx, id).await?;
    tx.decide(p, app, "dev", REQUEST).await?.commit().await?;
    Ok(result)
}

const VIEW:&str="jsonb_build_object('id',q.id,'requestId',q.request_id,'releaseId',q.release_id,
    'actor',q.actor,'actorName',(SELECT u.name FROM users u WHERE u.id=q.actor),'summary',q.summary,'submittedAt',q.submitted_at,
    'status',CASE WHEN q.decision='approved' THEN j.status ELSE coalesce(q.decision,'pending') END,
    'decision',q.decision,'decidedBy',q.resolved_by,'decidedByName',(SELECT u.name FROM users u WHERE u.id=q.resolved_by),'decidedAt',q.resolved_at,'reason',q.reason,
    'nextAction',CASE WHEN q.decision IS NULL THEN 'await_review' WHEN q.decision='rejected' THEN 'revise'
        WHEN j.status='failed' THEN 'contact_reviewer' WHEN j.status IN ('queued','running') THEN 'wait' ELSE 'none' END)";
async fn record(conn: &mut PgConnection, id: Uuid) -> ApiResult<Value> {
    Ok(sqlx::query_scalar(&format!("SELECT {VIEW} FROM promotion_requests q LEFT JOIN runtime_jobs j ON j.id=q.job_id WHERE q.id=$1"))
        .bind(id).fetch_one(conn).await?)
}

#[derive(Deserialize)]
pub struct HistoryPage {
    pub before: Option<Uuid>,
}

pub async fn history(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(app): Path<String>,
    Query(page): Query<HistoryPage>,
) -> ApiResult<Json<Value>> {
    history_page(&s, &p, &app, page.before).await.map(Json)
}
const MATCHING_JOB: &str = "q.decision='approved' AND j.app_id=q.app_id
    AND j.environment='prod' AND j.action='promote' AND j.release_id=q.release_id";

// Share the same positive field list across CLI request history and the console.
// No production job ID, database record, raw SQL or server error message.
const DIAGNOSTIC: &str = "CASE WHEN j.status='failed' AND j.error_code='migration_failed' AND j.migration_failure IS NOT NULL
    THEN jsonb_build_object('migrationFailure',jsonb_build_object(
        'version',j.migration_failure->'version','fileName',j.migration_failure->'fileName',
        'sqlState',j.migration_failure->'sqlState','rolledBack',j.migration_failure->'rolledBack'))
    ELSE '{}'::jsonb END";

/// The latest request supersedes earlier results, even when withdrawn or
/// submitted by someone else. The console list checks dev management read
/// (the same permission as request history). Only the matching submitter
/// gets diagnostic fields. $1 is absent outside the direct management console.
pub(crate) fn latest_outcome() -> String {
    format!(
        "CASE WHEN $1::text IS NOT NULL AND t.environment='dev' THEN (
        SELECT CASE WHEN q.release_id=t.release_id AND {MATCHING_JOB}
            THEN jsonb_build_object('status',j.status,'releaseId',q.release_id) ||
                CASE WHEN q.actor=$1 THEN {DIAGNOSTIC} ELSE '{{}}'::jsonb END END
        FROM promotion_requests q LEFT JOIN runtime_jobs j ON j.id=q.job_id
        WHERE q.app_id=t.app_id ORDER BY q.submitted_at DESC,q.id DESC LIMIT 1
    ) END"
    )
}

// A production deployer can decide a pending request without managing dev.
// Only the review summary is intended for the recipient. Never reuse VIEW,
// acceptance notes, tester identities, diagnostics, grants or dev job details.
// For each requested platform permission, expose only its current production
// state. A prior release or a dev approval cannot establish production access.
async fn pending(pool: &PgPool, approved_apps: &[String]) -> ApiResult<Value> {
    let requests: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'id',q.id,'appId',q.app_id,'appInstanceId',a.app_instance_id,'name',a.name,
             'releaseId',q.release_id,'version',r.version,'sourceCommit',r.source_commit,
             'imageId',r.image_id,'submittedAt',q.submitted_at,'summary',q.summary,
             'status','pending','requestedPermissions',coalesce(r.manifest->'requestedPermissions','[]'),
             'productionReleaseId',current_prod.id,
             'productionPlatformPermissions',coalesce((
                 SELECT jsonb_object_agg(k,CASE
                     WHEN NOT (coalesce(current_prod.manifest->'requestedPermissions','[]') ? k) THEN 'new'
                     WHEN consent.permissions ? k THEN 'approved'
                     WHEN consent.installation_id IS NULL OR (consent.reviewed_permissions ? k) IS FALSE THEN 'pending'
                     ELSE 'excluded' END)
                 FROM jsonb_array_elements_text(r.manifest->'requestedPermissions') AS keys(k)
                 WHERE starts_with(k,'platform:')
             ),'{}'::jsonb),
             'passed',(SELECT count(*) FROM jsonb_array_elements(c.checks) AS check_row
                 WHERE check_row->>'result'='passed'),
             'notRun',(SELECT count(*) FROM jsonb_array_elements(c.checks) AS check_row
                 WHERE check_row->>'result'='not_run'))
         FROM promotion_requests q JOIN apps a ON a.id=q.app_id
         JOIN releases r ON r.id=q.release_id AND r.app_id=q.app_id
         LEFT JOIN release_checks c ON c.release_id=q.release_id
         LEFT JOIN installations prod ON prod.app_id=q.app_id AND prod.environment='prod'
         LEFT JOIN releases current_prod ON current_prod.id=prod.release_id AND current_prod.app_id=q.app_id
         LEFT JOIN installation_permissions consent ON consent.installation_id=prod.id AND consent.release_id=current_prod.id
         WHERE q.decision IS NULL AND q.app_id=ANY($1)
         ORDER BY q.submitted_at DESC,q.id DESC",
    )
    .bind(approved_apps)
    .fetch_all(pool)
    .await?;
    Ok(json!({"requests": requests}))
}

fn direct_console(p: &Principal) -> bool {
    p.verified_browser() && p.browser_purpose == Some(BrowserPurpose::Console)
}

/// The console may have a review to show before a production installation exists.
pub async fn inbox(S(s): S<State>, Extension(p): Extension<Principal>) -> ApiResult<Json<Value>> {
    if !direct_console(&p) {
        return Err(ApiError::forbidden());
    }
    let mut apps: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT app_id FROM promotion_requests WHERE decision IS NULL")
            .fetch_all(&s.pool)
            .await?;
    let facts = policy::Facts::load(&s.pool, &p, None).await?;
    apps.retain(|app| facts.decide(app, "prod", APPROVE).is_ok());
    pending(&s.pool, &apps).await.map(Json)
}

/// A console-only view for the header. No portal inbox records, delivery
/// callbacks or stored read receipts. Review eligibility and authorship are
/// independent, and neither can substitute for current dev management access.
pub async fn notices(S(s): S<State>, Extension(p): Extension<Principal>) -> ApiResult<Json<Value>> {
    if !direct_console(&p) {
        return Err(ApiError::forbidden());
    }
    let apps: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT app_id FROM promotion_requests
         WHERE decision IS NULL OR (actor=$1 AND delegation_id IS NULL)",
    )
    .bind(&p.id)
    .fetch_all(&s.pool)
    .await?;
    let facts = policy::Facts::load(&s.pool, &p, None).await?;
    let eligible = |env, action| {
        apps.iter()
            .filter(|app| facts.decide(app, env, action).is_ok())
            .cloned()
            .collect::<Vec<_>>()
    };
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM promotion_requests WHERE app_id=ANY($1) AND decision IS NULL",
    )
    .bind(eligible("prod", APPROVE))
    .fetch_one(&s.pool)
    .await?;
    let submissions: Vec<Value> = sqlx::query_scalar(
        "WITH latest AS (
             SELECT DISTINCT ON (app_id) app_id,id,release_id,submitted_at,decision,resolved_at,job_id
             FROM promotion_requests WHERE actor=$1 AND delegation_id IS NULL AND app_id=ANY($2)
             ORDER BY app_id,submitted_at DESC,id DESC
         )
         SELECT jsonb_build_object(
             'appInstanceId',a.app_instance_id,'name',a.name,'releaseVersion',r.version,
             'status',CASE WHEN q.decision='approved' THEN coalesce(j.status,'unknown')
                           ELSE coalesce(q.decision,'pending') END,
             'updatedAt',coalesce(j.updated_at,q.resolved_at,q.submitted_at))
         FROM latest q JOIN apps a ON a.id=q.app_id
         JOIN releases r ON r.app_id=q.app_id AND r.id=q.release_id
         LEFT JOIN runtime_jobs j ON j.id=q.job_id AND q.decision='approved'
             AND j.app_id=q.app_id AND j.release_id=q.release_id
             AND j.environment='prod' AND j.action='promote'
         ORDER BY coalesce(j.updated_at,q.resolved_at,q.submitted_at) DESC,q.id DESC LIMIT 10",
    )
    .bind(&p.id)
    .bind(eligible("dev", AppAction::Observe))
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(json!({"pending":pending,"submissions":submissions})))
}

pub(crate) async fn list(s: &State, p: &Principal, app: &str) -> ApiResult<Value> {
    history_page(s, p, app, None).await
}

async fn history_page(
    s: &State,
    p: &Principal,
    app: &str,
    before: Option<Uuid>,
) -> ApiResult<Value> {
    let facts = policy::Facts::load(&s.pool, p, Some(app)).await?;
    if let Err(denial) = facts.decide(app, "dev", AppAction::Observe) {
        let direct_cli = p.cli_session_id.is_some()
            && p.delegation_id.is_none()
            && p.browser_source.is_none()
            && p.preview_login.is_none();
        if !(direct_console(p) || direct_cli) || facts.decide(app, "prod", APPROVE).is_err() {
            return Err(denial.into());
        }
        return pending(&s.pool, &[app.to_owned()]).await;
    }
    // An undelegated submitter with current dev read access can diagnose a
    // migration failure on their exact request without prod job or log access.
    // A pending-only reviewer never reaches this query. Restrict account
    // state to the administrator reviewing a pending item in their own console.
    let admin = direct_console(p) && facts.user.is_some_and(|u| u.enabled && u.admin);
    let mut requests: Vec<Value> = sqlx::query_scalar(&format!(
        "SELECT {VIEW} ||
         jsonb_build_object('releaseVersion',r.version,'followsRejection',coalesce((
             SELECT prior.decision='rejected' FROM promotion_requests prior
             WHERE prior.app_id=q.app_id AND (prior.submitted_at,prior.id)<(q.submitted_at,q.id)
             ORDER BY prior.submitted_at DESC,prior.id DESC LIMIT 1),false)) ||
         CASE WHEN $3 AND q.decision IS NULL THEN
             jsonb_build_object('actorEnabled',(SELECT u.enabled FROM users u WHERE u.id=q.actor))
             ELSE '{{}}'::jsonb END ||
         CASE WHEN q.actor=$2 AND {MATCHING_JOB} THEN {DIAGNOSTIC}
             ELSE '{{}}'::jsonb END
         FROM promotion_requests q
         JOIN releases r ON r.id=q.release_id AND r.app_id=q.app_id
         LEFT JOIN runtime_jobs j ON j.id=q.job_id
         WHERE q.app_id=$1 AND ($4::uuid IS NULL OR (q.submitted_at,q.id)<(
             SELECT anchor.submitted_at,anchor.id FROM promotion_requests anchor
             WHERE anchor.app_id=$1 AND anchor.id=$4))
         ORDER BY q.submitted_at DESC,q.id DESC LIMIT 26"
    ))
    .bind(app)
    .bind(p.delegation_id.is_none().then_some(&p.id))
    .bind(admin)
    .bind(before)
    .fetch_all(&s.pool)
    .await?;
    let more = requests.len() > 25;
    requests.truncate(25);
    let mut result = json!({"requests":requests});
    if more {
        result["nextBefore"] = requests[24]["id"].clone();
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolution {
    decision: String,
    reason: Option<String>,
}
pub async fn resolve(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path((app, id)): Path<(String, Uuid)>,
    headers: HeaderMap,
    Json(input): Json<Resolution>,
) -> ApiResult<Json<Value>> {
    let reason = input.reason.as_deref().map(str::trim);
    let (env, action) = match input.decision.as_str() {
        "withdrawn" if reason.is_none() => ("dev", REQUEST),
        "rejected"
            if reason.is_some_and(|v| !v.is_empty() && v.chars().count() <= 1000)
                && p.delegation_id.is_none() =>
        {
            ("prod", APPROVE)
        }
        _ => return Err(ApiError::bad("invalid_promotion_decision")),
    };
    policy::require(&s, &p, &app, env, action).await?;
    if env == "prod" && p.browser_purpose.is_some() {
        crate::session_control::recent(&s, &p, &headers).await?;
    }
    let mut tx = Write::begin(&s.pool).await?;
    lock(&mut tx, &app).await?;
    let row=sqlx::query("SELECT actor,delegation_id,decision,reason,resolved_by FROM promotion_requests WHERE app_id=$1 AND id=$2 FOR UPDATE")
        .bind(&app).bind(id).fetch_optional(&mut *tx).await?.ok_or_else(ApiError::not_found)?;
    if env == "dev"
        && (row.get::<&str, _>("actor") != p.id
            || p.delegation_id.is_some()
                && p.delegation_id != row.get::<Option<Uuid>, _>("delegation_id"))
    {
        return Err(ApiError::forbidden_code("promotion_withdraw_denied"));
    }
    if let Some(existing) = row.get::<Option<&str>, _>("decision") {
        if existing != input.decision
            || row.get::<Option<&str>, _>("resolved_by") != Some(p.id.as_str())
            || row.get::<Option<&str>, _>("reason") != reason
        {
            return Err(changed());
        }
    } else {
        sqlx::query("UPDATE promotion_requests SET decision=$2,reason=$3,resolved_by=$4,resolved_at=clock_timestamp() WHERE id=$1")
            .bind(id).bind(input.decision).bind(reason).bind(&p.id).execute(&mut *tx).await?;
        audit_request(
            &mut tx,
            &p.id,
            &app,
            id,
            if env == "prod" {
                "promotion.rejected"
            } else {
                "promotion.withdrawn"
            },
        )
        .await?;
    }
    // A production decision does not grant permission to read dev history.
    let v = if env == "prod" {
        json!({"id": id, "status": "rejected"})
    } else {
        record(&mut tx, id).await?
    };
    tx.decide(&p, &app, env, action).await?.commit().await?;
    Ok(Json(v))
}

// Compare the two server records, never a local manifest or a client flag.
// The same comparison runs on preflight, admission, and before worker changes.
async fn dev_downgrade(
    pool: &PgPool,
    app: &str,
    installed: Uuid,
    release: Option<Uuid>,
    image: Option<&str>,
) -> ApiResult<Option<(String, Value)>> {
    let version = |id| {
        sqlx::query_scalar::<_, String>("SELECT version FROM releases WHERE app_id=$1 AND id=$2")
            .bind(app)
            .bind(id)
            .fetch_optional(pool)
    };
    let (image, requested) = if let Some(id) = release {
        let Some(image) = crate::official_catalog::release_image(pool, app, id).await? else {
            return Ok(None); // reported by the official release check
        };
        (image, version(id).await?.ok_or_else(changed)?)
    } else if let Some(image) = image {
        let Some(build) = runtime::deployable_build(pool, app, image).await? else {
            return Ok(None); // reported by the build admission check
        };
        (
            image.to_owned(),
            build
                .get::<Option<String>, _>("version")
                .ok_or_else(|| ApiError::conflict("build_version_missing"))?,
        )
    } else {
        return Ok(None);
    };
    let current = version(installed).await?.ok_or_else(changed)?;
    let before = crate::contract::stored_version_key(&current).ok_or_else(changed)?;
    let after = crate::contract::version_key(&requested).ok_or_else(changed)?;
    if before == after && current != requested {
        return Err(ApiError::conflict("immutable_release_conflict"));
    }
    Ok((after < before).then(|| (image, json!({"current":current,"requested":requested}))))
}

/// Pin the inputs that the installation snapshot alone cannot cover. Only
/// aggregate impact and opaque identifiers cross the review boundary.
pub(crate) async fn review(
    pool: &PgPool,
    app: &str,
    current: &mut ExpectedState,
    release: Option<Uuid>,
    image: Option<&str>,
    job: Option<Uuid>,
) -> ApiResult<Option<Value>> {
    let env = current.target.environment.as_str();
    let image = if release.is_some() { None } else { image };
    if release.is_none() && image.is_none() {
        return Ok(None);
    }
    let mut details = json!({"environment":env,"copiesData":false});
    let mut blocked = false;
    let mut inputs = json!({"app":app,"environment":env,"release":release,"image":image});
    let mut pending = None;
    if env == "dev"
        && let Some(installation) = &current.installation
        && let Some((target_image, change)) =
            dev_downgrade(pool, app, installation.release_id, release, image).await?
    {
        // The CLI sees an image on retry. The server retains the original
        // official release selector. Both must pin the exact same build.
        inputs =
            json!({"app":app,"environment":env,"image":target_image,"versionDowngrade":change});
        details["versionDowngrade"] = change;
        details["nextAction"] = json!("review_version_downgrade");
    }
    if env == "prod" {
        let id = release.ok_or_else(changed)?;
        let evidence = evidence(pool, app, id).await?;
        // Going back needs no new proof from dev, which may already run the
        // next release. Everything else below still applies.
        let returning = runtime::returning_image(pool, app, id).await?.is_some();
        // Disclose versions only for a release with current evidence or a
        // verified previous production run. Both versions are stored records.
        if (returning || evidence.is_some())
            && let Some(installed) = current.installation.as_ref()
            && installed.release_id != id
        {
            let (running, requested): (String, String) = sqlx::query_as(
                "SELECT a.version, b.version FROM releases a JOIN releases b ON b.app_id=a.app_id
                 WHERE a.app_id=$1 AND a.id=$2 AND b.id=$3",
            )
            .bind(app)
            .bind(installed.release_id)
            .bind(id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(changed)?;
            if crate::contract::stored_version_key(&requested).ok_or_else(changed)?
                < crate::contract::stored_version_key(&running).ok_or_else(changed)?
            {
                let change = json!({"current":running,"requested":requested});
                inputs["versionDowngrade"] = change.clone();
                details["versionDowngrade"] = change;
                details["nextAction"] = json!("review_version_downgrade");
            }
        }
        // Do not expose notes, grants, user IDs or group membership to a
        // reviewer who can deploy but cannot read dev management details.
        let policy:Value=sqlx::query_scalar("SELECT jsonb_build_object(
            'controls',(SELECT to_jsonb(c) FROM app_controls c WHERE c.app_id=$1),
            'admission',(SELECT to_jsonb(c) FROM app_admission c WHERE c.app_id=$1 AND c.environment='prod'),
            'users',(SELECT jsonb_agg(g.user_id ORDER BY user_id) FROM grants g WHERE g.app_id=$1 AND g.environment='prod' AND g.permission='use'),
            'groups',(SELECT jsonb_agg(g.group_id ORDER BY group_id) FROM group_grants g WHERE g.app_id=$1 AND g.environment='prod' AND g.permission='use'),
            'permission',(SELECT p.revision FROM installations i JOIN installation_permissions p ON p.installation_id=i.id AND p.release_id=i.release_id WHERE i.app_id=$1 AND i.environment='prod'))")
            .bind(app).fetch_one(pool).await?;
        inputs["policy"] = policy;
        inputs["evidence"] = json!(evidence);
        inputs["ranInProduction"] = json!(returning);
        details["ranInProduction"] = json!(returning);
        // The worker follows the exact consumed request, never a newer one.
        if let Some(row) = sqlx::query(
            "SELECT id,release_id,evidence_hash FROM promotion_requests
           WHERE app_id=$1 AND (($2::uuid IS NULL AND decision IS NULL) OR job_id=$2)",
        )
        .bind(app)
        .bind(job)
        .fetch_optional(pool)
        .await?
        {
            let own = row.get::<Uuid, _>("release_id") == id;
            let same = own
                && evidence.is_some()
                && row.get::<&str, _>("evidence_hash") == hash(serde_json::to_vec(&evidence)?);
            // A request for another release stays open while production goes back.
            if own || !returning {
                let request: Uuid = row.get("id");
                pending = Some(request);
                details["requestId"] = json!(request);
                // A previous production run permits a return. It cannot
                // approve a new request after its submitted evidence changed.
                if !same {
                    blocked = true;
                    details["nextAction"] = json!("resubmit_evidence");
                }
            }
        }
        if evidence.is_none() && !returning {
            blocked = true;
            details["nextAction"] = json!("verify_development");
        }
        if inputs["policy"]["controls"]["disabled"] == true {
            blocked = true;
            details["nextAction"] = json!("app_disabled");
        }
    }
    if env == "prod" || details.get("versionDowngrade").is_some() {
        current.review = Some(ReviewPin {
            digest: hash(serde_json::to_vec(&inputs)?),
            promotion_request_id: pending,
        });
    }
    details["blocked"] = json!(blocked);
    Ok(Some(details))
}

/// Called inside the same decided transaction that inserts the runtime job.
pub(crate) async fn consume(
    tx: &mut Write,
    reviewer: &str,
    app: &str,
    expected: &ExpectedState,
    release: Uuid,
    job: Uuid,
) -> ApiResult<()> {
    lock(tx, app).await?;
    let open: Option<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT id,release_id FROM promotion_requests WHERE app_id=$1 AND decision IS NULL FOR UPDATE",
    )
    .bind(app)
    .fetch_optional(&mut **tx)
    .await?;
    let pending = match open {
        Some((_, wanted))
            if wanted != release
                && runtime::returning_image(&mut **tx, app, release)
                    .await?
                    .is_some() =>
        {
            None
        }
        open => open.map(|(id, _)| id),
    };
    if pending
        != expected
            .review
            .as_ref()
            .ok_or_else(changed)?
            .promotion_request_id
    {
        return Err(changed());
    }
    if let Some(id) = pending {
        // Waiting for the request can outlive a dev re-test. Serialize with
        // check_release and dev activation, then read the evidence again
        // after locking the installation (permission revisions) and icon.
        runtime::lock_request(tx, app, "dev").await?;
        sqlx::query(
            "SELECT i.id FROM installations i JOIN apps a ON a.id=i.app_id
            WHERE i.app_id=$1 AND i.environment='dev' AND i.release_id=$2 FOR SHARE OF i,a",
        )
        .bind(app)
        .bind(release)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(changed)?;
        let current = evidence(&mut **tx, app, release)
            .await?
            .ok_or_else(changed)?;
        let n=sqlx::query("UPDATE promotion_requests SET decision='approved',resolved_by=$3,resolved_at=clock_timestamp(),job_id=$4
            WHERE id=$1 AND release_id=$2 AND decision IS NULL AND evidence_hash=$5")
            .bind(id).bind(release).bind(reviewer).bind(job).bind(hash(serde_json::to_vec(&current)?))
            .execute(&mut **tx).await?.rows_affected();
        if n != 1 {
            return Err(changed());
        }
        audit_request(tx, reviewer, app, id, "promotion.approved").await?;
    }
    Ok(())
}
