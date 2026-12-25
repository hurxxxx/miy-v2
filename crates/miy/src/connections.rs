//! Same-environment, user-authorized data connections. Never opens another app's DB.
use crate::policy::{self, AppAction};
use crate::{
    State,
    auth::Principal,
    domain,
    http::{ApiError, ApiResult},
};
use axum::{
    Json,
    extract::{Path, Request, State as S},
    response::Response,
};
use sqlx::Row;
use uuid::Uuid;

async fn source(
    s: &State,
    p: &Principal,
    id: Uuid,
    permission: &str,
) -> ApiResult<sqlx::postgres::PgRow> {
    let inst = domain::installation(s, p, id).await?;
    crate::permissions::require(&s.pool, id, inst.get("release_id"), permission).await?;
    let action = if permission == "platform:directory:read" {
        crate::delegations::Action::DirectoryRead
    } else if permission.ends_with(":write") {
        crate::delegations::Action::AppWrite
    } else {
        crate::delegations::Action::AppRead
    };
    crate::delegations::check(s, p, inst.get("app_id"), inst.get("environment"), action).await?;
    Ok(inst)
}
pub async fn directory(
    S(s): S<State>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<Uuid>,
    req: Request,
) -> ApiResult<Json<crate::api_contract::DirectoryPage>> {
    let inst = source(&s, &p, id, "platform:directory:read").await?;
    if let Some(c) = req.extensions().get::<crate::app_calls::Context>() {
        crate::app_calls::require(&s, &p, c, id, "platform:directory:read").await?;
    }
    let query = crate::directory::DirectoryQuery::from_uri(req.uri())?;
    let environment = inst
        .get::<&str, _>("environment")
        .parse()
        .map_err(|_| ApiError::unavailable("invalid_installation_environment"))?;
    let page =
        crate::directory::read(&s, &p.id, id, inst.get("release_id"), environment, query).await?;
    let current = source(&s, &p, id, "platform:directory:read").await?;
    if current.get::<Uuid, _>("release_id") != inst.get::<Uuid, _>("release_id") {
        return Err(ApiError::conflict("release_changed_reload_required"));
    }
    if let Some(c) = req.extensions().get::<crate::app_calls::Context>() {
        crate::app_calls::require(&s, &p, c, id, "platform:directory:read").await?;
    }
    Ok(Json(page))
}
pub async fn connect(
    S(s): S<State>,
    axum::Extension(p): axum::Extension<Principal>,
    Path((id, alias, path)): Path<(Uuid, String, String)>,
    req: Request,
) -> ApiResult<Response> {
    crate::business::app_call(&s, &p, Some(id), None, alias, &path, req).await
}
pub async fn preview_connect(
    S(s): S<State>,
    axum::Extension(p): axum::Extension<Principal>,
    Path((app, alias, path)): Path<(String, String, String)>,
    req: Request,
) -> ApiResult<Response> {
    crate::business::app_call(&s, &p, None, Some(app), alias, &path, req).await
}
pub async fn preview_context(
    S(s): S<State>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(app): Path<String>,
) -> ApiResult<Json<crate::api_contract::PreviewContext>> {
    require_host(&s, &p, &app).await?;
    let installation_id = sqlx::query_scalar(
        "SELECT COALESCE(i.id,a.initial_dev_installation_id) FROM apps a
         LEFT JOIN installations i ON i.app_id=a.id AND i.environment='dev' WHERE a.id=$1",
    )
    .bind(&app)
    .fetch_optional(&s.pool)
    .await?
    .ok_or_else(ApiError::not_found)?;
    Ok(Json(crate::api_contract::PreviewContext {
        app_id: app,
        subject_id: p.id,
        environment: crate::runtime_contract::Environment::Dev,
        installation_id,
    }))
}

pub async fn preview_directory(
    S(s): S<State>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(app): Path<String>,
    req: Request,
) -> ApiResult<Json<crate::api_contract::DirectoryPage>> {
    crate::preview_auth::recheck(&s, &p, &app).await?;
    let id = dev_installation(&s, &app).await?;
    let inst = source(&s, &p, id, "platform:directory:read").await?;
    let query = crate::directory::DirectoryQuery::from_uri(req.uri())?;
    let page = crate::directory::read(
        &s,
        &p.id,
        id,
        inst.get("release_id"),
        crate::runtime_contract::Environment::Dev,
        query,
    )
    .await?;
    crate::preview_auth::recheck(&s, &p, &app).await?;
    let current = source(&s, &p, id, "platform:directory:read").await?;
    if current.get::<Uuid, _>("release_id") != inst.get::<Uuid, _>("release_id") {
        return Err(ApiError::conflict("release_changed_reload_required"));
    }
    Ok(Json(page))
}
/// The local preview carries a CLI or scoped delegation credential. Recheck the
/// actual credential after body reads, not just the user's still-existing grants.
pub(crate) async fn require_host(s: &State, p: &Principal, app: &str) -> ApiResult<()> {
    if p.browser_purpose.is_some() {
        return Err(ApiError::forbidden());
    }
    if let Some(session) = p.cli_session_id {
        let live: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM cli_sessions WHERE id=$1 AND user_id=$2 AND revoked_at IS NULL AND expires_at>clock_timestamp())")
            .bind(session).bind(&p.id).fetch_one(&s.pool).await?;
        if !live {
            return Err(ApiError::unauthorized());
        }
    } else if p.delegation_id.is_none() {
        return Err(ApiError::forbidden());
    }
    policy::require(
        s,
        p,
        app,
        "dev",
        AppAction::Manage(crate::delegations::Action::DevSession),
    )
    .await
}

async fn dev_installation(s: &State, app: &str) -> ApiResult<Uuid> {
    sqlx::query_scalar("SELECT id FROM installations WHERE app_id=$1 AND environment='dev'")
        .bind(app)
        .fetch_optional(&s.pool)
        .await?
        .ok_or_else(ApiError::forbidden)
}
