//! Public app UUIDs stay bound to one registration across environments.
//! Internal IDs address existing rows and are never resolved from a display key.
use crate::{
    State,
    api_error::{ApiError, ApiResult},
    auth::Principal,
    delegations::Action,
    policy::{AppAction, Facts},
};
use axum::{
    Extension, Json,
    extract::{Path, Request, State as S},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Clone, Copy)]
pub struct MissingInstance;

pub async fn key(pool: &PgPool, internal: &str) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("SELECT app_key FROM apps WHERE id=$1")
        .bind(internal)
        .fetch_one(pool)
        .await
}

pub(crate) async fn storage_id(
    pool: &PgPool,
    instance: Uuid,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM apps WHERE app_instance_id=$1")
        .bind(instance)
        .fetch_optional(pool)
        .await
}

// Rewrite only this reserved namespace before normal routing. All body,
// method, browser-purpose, CSRF and delegation checks run on the canonical handler.
pub async fn route(S(state): S<State>, mut request: Request, next: Next) -> Response {
    let Some(rest) = request.uri().path().strip_prefix("/api/v1/app-instances/") else {
        return next.run(request).await;
    };
    let (instance, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let resolved = match Uuid::parse_str(instance) {
        Ok(instance) => match storage_id(&state.pool, instance).await {
            Ok(id) => id,
            Err(e) => return ApiError::from(e).into_response(),
        },
        Err(_) => None,
    };
    // Preserve the same authentication and browser listener boundary for a
    // missing UUID. session_guard returns 404 before invoking any app handler.
    let id = resolved.as_deref().unwrap_or("~missing");
    let mut path = format!("/api/v1/apps/{id}");
    if !tail.is_empty() {
        path.push('/');
        path.push_str(tail);
    }
    if let Some(q) = request.uri().query() {
        path.push('?');
        path.push_str(q);
    }
    let Ok(uri) = path.parse() else {
        return ApiError::bad("invalid_app_route").into_response();
    };
    // Dispatch this HTTP API request as a fresh match. The outer route contains
    // UUID/wildcard parameters, while the inner route extracts its own tuple.
    // Listener purpose, principal and limits are installed by the inner router.
    request.extensions_mut().clear();
    if resolved.is_none() {
        request.extensions_mut().insert(MissingInstance);
    }
    *request.uri_mut() = uri;
    next.run(request).await
}

pub async fn by_key(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(key): Path<String>,
) -> ApiResult<Json<Value>> {
    let id = sqlx::query_scalar("SELECT id FROM apps WHERE owner_subject=$1 AND app_key=$2")
        .bind(&p.id)
        .bind(key)
        .fetch_optional(&s.pool)
        .await?
        .ok_or_else(ApiError::not_found)?;
    context(S(s), Extension(p), Path(id)).await
}

pub async fn context(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    load_context(&s, &p, &id).await.map(Json)
}

pub(crate) async fn development_context(
    s: &State,
    p: &Principal,
    instance: Uuid,
) -> ApiResult<Value> {
    let id = storage_id(&s.pool, instance)
        .await?
        .ok_or_else(ApiError::not_found)?;
    load_context(s, p, &id).await
}

async fn load_context(s: &State, p: &Principal, id: &str) -> ApiResult<Value> {
    let facts = Facts::load(&s.pool, p, Some(id)).await?;
    facts
        .decide(id, "dev", AppAction::Observe)
        .map_err(|_| ApiError::forbidden())?;
    let row = sqlx::query("SELECT app_key,app_instance_id,owner_subject FROM apps WHERE id=$1")
        .bind(id)
        .fetch_optional(&s.pool)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let lease: Option<(Uuid,String,bool)> = sqlx::query_as(
        "SELECT id,status,(actor=$2 AND parent_session_id IS NOT DISTINCT FROM $3) FROM app_dev_sessions
         WHERE app_id=$1 AND status IN ('queued','preparing','ready') AND expires_at>now() LIMIT 1",
    )
    .bind(id)
    .bind(&p.id)
    .bind(p.cli_session_id)
    .fetch_optional(&s.pool)
    .await?;
    let snapshot = crate::runtime_preflight::snapshot(&s.pool, id, "dev").await?;
    let review = match &snapshot.installation {
        Some(installation) => {
            Some(crate::permissions::development_review(&s.pool, installation).await?)
        }
        None => None,
    };
    let mut database = snapshot.database.map(serde_json::to_value).transpose()?;
    let mut database_blocker = None;
    if let Some(database) = database.as_mut() {
        let lifecycle = sqlx::query_as::<_, (String, bool)>(
            "SELECT classification, coalesce(archive_state <> 'restored',false)
             FROM admin_database_inventory WHERE internal_app=$1 AND environment='dev'",
        )
        .bind(id)
        .fetch_optional(&s.pool)
        .await?;
        if let Some((status, held)) = lifecycle {
            database_blocker = match status.as_str() {
                "mismatch" | "missing" => Some("database_not_ready"),
                _ if held => Some("database_archived"),
                _ => None,
            };
            database["lifecycleStatus"] = json!(status);
        }
    }
    let preview = match lease {
        Some((session, state, true)) => json!({"status":"owned","sessionId":session,"state":state}),
        Some(_) => json!({"status":"busy"}),
        None if database_blocker.is_some() => {
            json!({"status":"unavailable","reason":database_blocker})
        }
        None => json!({"status":"available"}),
    };
    let can = |action| facts.decide(id, "dev", AppAction::Request(action)).is_ok();
    let latest_build = if can(Action::Build) {
        sqlx::query_scalar::<_,Value>("SELECT jsonb_build_object('id',id,'requestId',request_id,'status',status,'step',step,
             'sourceCommit',source_commit,'version',version,'imageId',image_id,'errorCode',error_code,'updatedAt',updated_at)
             FROM app_builds WHERE app_id=$1 AND actor=$2 AND ($3::uuid IS NULL OR delegation_id=$3)
             ORDER BY created_at DESC,id DESC LIMIT 1")
            .bind(id).bind(&p.id).bind(p.delegation_id).fetch_optional(&s.pool).await?
    } else {
        None
    };
    Ok(json!({
        "latestBuild":latest_build,
        "target":{"appId":id,"appKey":row.get::<String,_>("app_key"),
            "appInstanceId":row.get::<Uuid,_>("app_instance_id"),"ownerSubject":row.get::<Option<String>,_>("owner_subject"),"environment":"dev"},
        "actions":{"read":true,"build":can(Action::Build),"dev_session":can(Action::DevSession),"deploy":can(Action::Deploy)},
        "installation":snapshot.installation,"database":database,"permissionReview":review,
        "preview":preview
    }))
}
