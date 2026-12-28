//! A developer may withdraw their own dev build or deployment before its first worker claim.
use crate::{
    State, audit,
    auth::Principal,
    delegations::Action,
    http::{ApiError, ApiResult},
    policy::{AppAction, Write},
};
use axum::{
    Extension, Json,
    extract::{Path, Query, State as S},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scope {
    app_id: Option<String>,
}

pub enum Cancellation {
    Cancelled(Value),
    Conflict(Value),
}

pub async fn cancel(
    s: &State,
    p: &Principal,
    id: Uuid,
    app_id: Option<&str>,
) -> ApiResult<Cancellation> {
    let mut tx = Write::begin(&s.pool).await?;
    let build = sqlx::query("SELECT app_id, status, step, error_code, started_at IS NULL AS fresh FROM app_builds WHERE id=$1 AND actor=$2 AND ($3::uuid IS NULL OR delegation_id=$3) FOR UPDATE")
        .bind(id).bind(&p.id).bind(p.delegation_id).fetch_optional(&mut *tx).await?;
    let (row, kind, action) = match build {
        Some(row) => (row, "build", AppAction::Manage(Action::Build)),
        None => {
            let row = sqlx::query("SELECT id, actor, app_id, environment, action, status, step, error_code, expected_checked_at IS NULL AS fresh FROM runtime_jobs WHERE id=$1 AND actor=$2 AND ($3::uuid IS NULL OR delegation_id=$3) AND environment='dev' AND action='deploy' FOR UPDATE")
                .bind(id).bind(&p.id).bind(p.delegation_id).fetch_optional(&mut *tx).await?.ok_or_else(ApiError::not_found)?;
            (row, "deployment", AppAction::Request(Action::Deploy))
        }
    };
    let app: &str = row.get("app_id");
    let mut tx = tx.decide(p, app, "dev", action).await?;
    if app_id.is_some_and(|selected| selected != app) {
        return Err(ApiError::conflict("job_target_mismatch"));
    }
    let status: &str = row.get("status");
    let step: &str = row.get("step");
    let receipt = |status: &str, step: &str| json!({"id":id,"appId":app,"environment":"dev","kind":kind,"status":status,"step":step});
    if row.get::<Option<&str>, _>("error_code") != Some("job_cancelled") {
        if status != "queued" || step != "queued" || !row.get::<bool, _>("fresh") {
            return Ok(Cancellation::Conflict(
                json!({"error":{"code":"job_not_cancellable","requestId":Uuid::new_v4(),"details":receipt(status,step)}}),
            ));
        }
        let statement = if kind == "build" {
            "UPDATE app_builds SET status='failed',step='cancelled',error_code='job_cancelled',finished_at=now(),updated_at=now() WHERE id=$1"
        } else {
            "UPDATE runtime_jobs SET status='failed',step='cancelled',error_code='job_cancelled',failure_class='never',retryable=false,updated_at=now() WHERE id=$1"
        };
        sqlx::query(statement).bind(id).execute(&mut *tx).await?;
        if kind == "build" {
            audit::record(&mut tx, &p.id, "dev.job_cancelled", &format!("{kind}:{id}")).await?;
        } else {
            crate::runtime::audit_job(&mut tx, &row, "cancelled").await?;
        }
    }
    tx.commit().await?;
    if kind == "build" {
        match tokio::fs::remove_file(crate::server_build::archive_path(id)?).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(Cancellation::Cancelled(receipt("cancelled", "cancelled")))
}

pub async fn withdraw(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    Query(scope): Query<Scope>,
) -> ApiResult<Response> {
    Ok(match cancel(&s, &p, id, scope.app_id.as_deref()).await? {
        Cancellation::Cancelled(v) => Json(v).into_response(),
        Cancellation::Conflict(v) => (StatusCode::CONFLICT, Json(v)).into_response(),
    })
}

// Only list this user's currently manageable jobs, including builds before the first installation.
pub async fn recent(S(s): S<State>, Extension(p): Extension<Principal>) -> ApiResult<Json<Value>> {
    crate::delegations::unrestricted(&p)?;
    let rows = sqlx::query("SELECT j.*,a.name FROM (
        SELECT id,app_id,'build' AS kind,status,step,(status='queued' AND step='queued' AND started_at IS NULL) AS cancellable,created_at,finished_at,error_code,version FROM app_builds WHERE actor=$1
        UNION ALL SELECT d.id,d.app_id,'deployment',d.status,d.step,(d.status='queued' AND d.step='queued' AND d.expected_checked_at IS NULL),d.created_at,CASE WHEN d.status IN ('succeeded','failed') THEN d.updated_at END,d.error_code,r.version FROM runtime_jobs d LEFT JOIN releases r ON r.id=d.release_id WHERE d.actor=$1 AND d.environment='dev' AND d.action='deploy'
    ) j JOIN apps a ON a.id=j.app_id ORDER BY cancellable DESC,created_at DESC, id DESC LIMIT 30")
        .bind(&p.id).fetch_all(&s.pool).await?;
    let facts = crate::policy::Facts::load(&s.pool, &p, None).await?;
    let mut jobs = Vec::new();
    for row in rows {
        let app: &str = row.get("app_id");
        let kind: &str = row.get("kind");
        let action = if kind == "build" {
            AppAction::Manage(Action::Build)
        } else {
            AppAction::Request(Action::Deploy)
        };
        match facts.decide(app, "dev", action).map_err(ApiError::from) {
            Ok(()) => jobs.push(json!({"id":row.get::<Uuid,_>("id"),"appId":app,"name":row.get::<&str,_>("name"),"kind":kind,"status":row.get::<&str,_>("status"),"step":row.get::<&str,_>("step"),"canCancel":row.get::<bool,_>("cancellable"),
                "createdAt":row.get::<chrono::DateTime<chrono::Utc>,_>("created_at"),"finishedAt":row.get::<Option<chrono::DateTime<chrono::Utc>>,_>("finished_at"),
                "errorCode":row.get::<Option<&str>,_>("error_code"),"version":row.get::<Option<&str>,_>("version")})),
            Err(e) if e.status == StatusCode::FORBIDDEN => {}
            Err(e) => return Err(e)
        }
    }
    Ok(Json(json!({"jobs":jobs})))
}
