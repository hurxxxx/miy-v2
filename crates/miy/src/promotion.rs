//! Dev submits evidence. Only the existing, separately authorized prod runtime
//! operation can consume a pending request. Both actions have durable receipts.
use crate::{
    State,
    acceptance_contract::PromotionSubmission,
    api_error::{ApiError, ApiResult},
    auth::Principal,
    contract::hash,
    delegations::Action,
    policy::{self, AppAction, Write},
    runtime,
    runtime_contract::{ExpectedState, ReviewPin},
};
use axum::{
    Extension, Json,
    extract::{Path, State as S},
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
        'database',d.id,'icon',a.dev_icon_key,'digest',r.business_contract->>'sourceHash')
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
        sqlx::query_scalar("INSERT INTO promotion_requests(app_id,release_id,actor,delegation_id,request_id,summary,evidence_hash)
            VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING RETURNING id")
            .bind(app).bind(release).bind(&p.id).bind(p.delegation_id).bind(input.request_id).bind(summary)
            .bind(hash(serde_json::to_vec(&value)?)).fetch_optional(&mut *tx).await?
            .ok_or_else(||ApiError::conflict("promotion_request_exists"))?
    };
    let result = record(&mut tx, id).await?;
    tx.decide(p, app, "dev", REQUEST).await?.commit().await?;
    Ok(result)
}

const VIEW:&str="jsonb_build_object('id',q.id,'requestId',q.request_id,'releaseId',q.release_id,
    'actor',q.actor,'summary',q.summary,'submittedAt',q.submitted_at,
    'status',CASE WHEN q.decision='approved' THEN j.status ELSE coalesce(q.decision,'pending') END,
    'decision',q.decision,'decidedBy',q.resolved_by,'decidedAt',q.resolved_at,'reason',q.reason,
    'nextAction',CASE WHEN q.decision IS NULL THEN 'await_review' WHEN q.decision='rejected' THEN 'revise'
        WHEN j.status='failed' THEN 'contact_reviewer' WHEN j.status IN ('queued','running') THEN 'wait' ELSE 'none' END)";
async fn record(conn: &mut PgConnection, id: Uuid) -> ApiResult<Value> {
    Ok(sqlx::query_scalar(&format!("SELECT {VIEW} FROM promotion_requests q LEFT JOIN runtime_jobs j ON j.id=q.job_id WHERE q.id=$1"))
        .bind(id).fetch_one(conn).await?)
}

pub async fn history(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(app): Path<String>,
) -> ApiResult<Json<Value>> {
    list(&s, &p, &app).await.map(Json)
}
pub(crate) async fn list(s: &State, p: &Principal, app: &str) -> ApiResult<Value> {
    policy::require(s, p, app, "dev", AppAction::Observe).await?;
    let requests:Vec<Value>=sqlx::query_scalar(&format!("SELECT {VIEW} FROM promotion_requests q
        LEFT JOIN runtime_jobs j ON j.id=q.job_id WHERE q.app_id=$1 ORDER BY q.submitted_at DESC,q.id DESC LIMIT 25"))
        .bind(app).fetch_all(&s.pool).await?;
    Ok(json!({"requests":requests}))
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
    }
    let v = record(&mut tx, id).await?;
    tx.decide(&p, &app, env, action).await?.commit().await?;
    Ok(Json(v))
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
    let candidate: Option<Value> = if let Some(id) = release {
        sqlx::query_scalar("SELECT business_contract FROM releases WHERE app_id=$1 AND id=$2")
            .bind(app)
            .bind(id)
            .fetch_optional(pool)
            .await?
            .flatten()
    } else if let Some(image) = image {
        sqlx::query_scalar("SELECT business_contract FROM app_builds WHERE app_id=$1 AND image_id=$2 AND status='succeeded' ORDER BY id LIMIT 1")
            .bind(app).bind(image).fetch_optional(pool).await?.flatten()
    } else {
        return Ok(None);
    };
    let impact = crate::business::impact::inspect(pool, app, env, candidate.as_ref()).await?;
    let mut details = impact.summary;
    let mut blocked = impact.blocked;
    let mut inputs = json!({"app":app,"environment":env,"release":release,"image":image,"contract":impact.revision});
    let mut pending = None;
    if env == "prod" {
        let id = release.ok_or_else(changed)?;
        let evidence = evidence(pool, app, id).await?;
        // Going back needs no new proof from dev, which may already run the
        // next release. Everything else below still applies.
        let returning = runtime::returning_image(pool, app, id).await?.is_some();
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
    if env == "prod" || details["resources"] != json!([]) || details["dependencies"] != json!([]) {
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
    }
    Ok(())
}
