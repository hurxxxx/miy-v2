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
    Path((id, target, path)): Path<(Uuid, String, String)>,
    req: Request,
) -> ApiResult<Response> {
    // Only the server has a Core-issued continuation proof. A CLI session,
    // browser cookie or frame token alone can never stand for the caller.
    if req
        .extensions()
        .get::<crate::app_calls::Context>()
        .is_none()
    {
        return Err(ApiError::forbidden());
    }
    forward(&s, &p, id, &target, &path, None, req).await
}

pub async fn preview_connect(
    S(s): S<State>,
    axum::Extension(p): axum::Extension<Principal>,
    Path((app, target, path)): Path<(String, String, String)>,
    req: Request,
) -> ApiResult<Response> {
    crate::preview_auth::recheck(&s, &p, &app).await?;
    let id = dev_installation(&s, &app).await?;
    forward(&s, &p, id, &target, &path, Some(&app), req).await
}

async fn forward(
    s: &State,
    p: &Principal,
    id: Uuid,
    target: &str,
    path: &str,
    preview: Option<&str>,
    req: Request,
) -> ApiResult<Response> {
    use crate::shared_route::{Access, route};
    let (parts, body) = req.into_parts();
    let route_path = format!("/{path}");
    if !crate::contract::valid_id(target)
        || !parts
            .uri
            .path()
            .ends_with(&format!("/connections/{target}/api{route_path}"))
        || parts.uri.path().contains('%')
    {
        return Err(ApiError::bad("invalid_shared_path"));
    }
    let access = route(&route_path, parts.method.as_str()).ok_or_else(ApiError::forbidden)?;
    let read = parts.method == axum::http::Method::GET;
    let permission = format!("app:{target}:{}", if read { "read" } else { "write" });
    let bytes = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        axum::body::to_bytes(body, crate::app_response::LIMIT),
    )
    .await
    .map_err(|_| ApiError::bad("request_body_timeout"))?
    .map_err(|_| ApiError::bad("request_too_large"))?;
    if read && !bytes.is_empty() {
        return Err(ApiError::bad("get_body_not_supported"));
    }
    let inst = source(s, p, id, &permission).await?;
    let environment = inst.get::<&str, _>("environment");
    let current = inst.get::<Uuid, _>("release_id");
    if let Some(app) = preview {
        if environment != "dev" {
            return Err(ApiError::forbidden());
        }
        crate::preview_auth::recheck(s, p, app).await?;
    } else {
        let proof = parts
            .extensions
            .get::<crate::app_calls::Context>()
            .ok_or_else(ApiError::forbidden)?;
        if !proof.callers.is_empty() || proof.release_id != current {
            return Err(ApiError::forbidden());
        }
        if !read
            && parts
                .headers
                .get("x-miy-release")
                .and_then(|h| h.to_str().ok())
                != Some(current.to_string().as_str())
        {
            return Err(ApiError::conflict("release_changed_reload_required"));
        }
        crate::app_calls::require(s, p, proof, id, &permission).await?;
    }
    let to = crate::permissions::connection_target(&s.pool, id, current, &permission).await?;
    if to == id {
        return Err(ApiError::forbidden());
    }
    let row = match access {
        Access::Shared => domain::installation(s, p, to).await?,
        Access::Common => sqlx::query("SELECT * FROM installations WHERE id=$1")
            .bind(to)
            .fetch_optional(&s.pool)
            .await?
            .ok_or_else(ApiError::not_found)?,
    };
    if row.get::<&str, _>("environment") != environment {
        return Err(ApiError::forbidden());
    }
    let release = row.get::<Uuid, _>("release_id");
    let groups = if access == Access::Shared {
        crate::platform_calls::signed_groups(s, &p.id, to, release)
            .await
            .map_err(|_| ApiError::unavailable("directory_unavailable"))?
    } else {
        None
    };
    let actor = crate::identity::IdentityContext {
        agent: None,
        app_owner: false,
        environment: environment.into(),
        callers: vec![crate::identity::Caller {
            app_id: inst.get("app_id"),
            installation_id: id,
            release_id: current,
        }],
        effective_permissions: vec![],
        delegation_token: None,
        platform: false,
        interactive: false,
        groups,
    };
    // An approval withdrawn during validation invalidates subsequent requests.
    if crate::permissions::connection_target(&s.pool, id, current, &permission).await? != to {
        return Err(ApiError::forbidden());
    }
    let (port, token) = sign_shared(&row, &p.id, &actor)?;
    crate::runtime::send_api(
        parts,
        path,
        bytes,
        port,
        token,
        crate::runtime::ApiRoute::Shared,
    )
    .await
}

pub(crate) fn sign_shared(
    row: &sqlx::postgres::PgRow,
    user: &str,
    actor: &crate::identity::IdentityContext,
) -> ApiResult<(i32, String)> {
    if row.get::<&str, _>("runtime_status") != "running"
        || row.get::<&str, _>("desired_state") != "running"
    {
        return Err(ApiError::unavailable("app_runtime_not_running"));
    }
    let port = row
        .get::<Option<i32>, _>("runtime_port")
        .ok_or_else(|| ApiError::unavailable("app_runtime_not_running"))?;
    let secret = crate::auth::decrypt(
        row.get::<Option<&str>, _>("runtime_secret")
            .ok_or_else(ApiError::not_found)?,
    )?;
    let token = crate::identity::sign_identity_context(
        user,
        false,
        row.get("id"),
        row.get("release_id"),
        &secret,
        actor,
    )?;
    Ok((port, token))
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
