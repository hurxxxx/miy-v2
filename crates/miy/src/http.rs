use crate::policy::{self, AppAction};
use crate::{
    State,
    auth::{BrowserPurpose, LoginAction, Principal, login_cookie_kind},
    contract, domain,
};
use axum::{
    Json, Router,
    extract::{Path, Query, Request, State as S},
    http::{HeaderMap, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

pub use crate::api_error::{ApiError, ApiResult};

async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response
}

#[cfg(test)]
pub fn router(state: State) -> Router {
    router_for(state, BrowserPurpose::Portal)
}

pub fn portal_router(state: State, listener: std::net::SocketAddr) -> Router {
    routes(state, BrowserPurpose::Portal, Some(listener))
}

pub fn router_for(state: State, purpose: BrowserPurpose) -> Router {
    routes(state, purpose, None)
}

fn routes(
    state: State,
    purpose: BrowserPurpose,
    portal_listener: Option<std::net::SocketAddr>,
) -> Router {
    let api = Router::new()
        .route(
            "/me/tutorial/{key}",
            axum::routing::get(crate::materials::tutorial::read)
                .layer(middleware::map_response(no_store)),
        )
        .route(
            "/apps/{app}/dev-sessions",
            axum::routing::post(crate::development::create)
                .layer(axum::extract::DefaultBodyLimit::max(
                    crate::development::MAX_BODY,
                ))
                .layer(middleware::map_response(no_store)),
        )
        .route(
            "/dev-sessions/{id}",
            axum::routing::get(crate::development::get).delete(crate::development::close),
        )
        .route(
            "/dev-sessions/{id}/heartbeat",
            axum::routing::post(crate::development::heartbeat),
        )
        .route(
            "/apps/{app}/dev-sessions/by-request/{request}",
            axum::routing::get(crate::development::by_request),
        )
        .route(
            "/shared-apis/search",
            axum::routing::post(crate::shared_catalog::search),
        )
        .route(
            "/components",
            axum::routing::get(crate::component_registry::catalog)
                .post(crate::component_registry::publish)
                .layer(axum::extract::DefaultBodyLimit::max(
                    crate::component_registry::MAX_PACKAGE,
                )),
        )
        .route(
            "/components/{name}/{version}",
            axum::routing::get(crate::component_registry::get),
        )
        .route(
            "/installations/{id}/platform/directory",
            axum::routing::get(crate::connections::directory),
        )
        .route(
            "/installations/{id}/platform/files",
            axum::routing::post(crate::storage::reserve),
        )
        .route(
            "/installations/{id}/platform/files/by-request/{request}",
            axum::routing::get(crate::storage::by_request),
        )
        .route(
            "/installations/{id}/platform/files/{file}",
            axum::routing::get(crate::storage::metadata).delete(crate::storage::cancel),
        )
        .route(
            "/installations/{id}/platform/files/{file}/content",
            axum::routing::get(crate::storage::download)
                .put(crate::storage::upload)
                .layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route(
            "/installations/{id}/platform/files/{file}/parts",
            axum::routing::put(crate::storage::upload_part)
                .layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route(
            "/installations/{id}/platform/files/{file}/complete",
            axum::routing::post(crate::storage::complete),
        )
        .route(
            "/installations/{id}/platform/files/{file}/download",
            axum::routing::post(crate::storage::download_link),
        )
        .route(
            "/installations/{id}/steward-assignment",
            axum::routing::get(crate::installation_stewards::view)
                .put(crate::installation_stewards::nominate),
        )
        .route(
            "/installations/{id}/platform/steward-assignment",
            axum::routing::get(crate::installation_stewards::pending)
                .post(crate::installation_stewards::claim),
        )
        .route(
            "/installations/{id}/platform/steward-assignment/applied",
            axum::routing::post(crate::installation_stewards::applied),
        )
        .route(
            "/installations/{id}/file-quota",
            axum::routing::get(crate::storage::quota)
                .put(crate::storage::set_quota)
                .delete(crate::storage::set_quota),
        )
        .route(
            "/installations/{id}/platform/files/{file}/attach",
            axum::routing::post(crate::storage::attach),
        )
        .route(
            "/installations/{id}/platform/files/{file}/detach",
            axum::routing::post(crate::storage::detach),
        )
        .route(
            "/installations/{id}/files/{*path}",
            axum::routing::any(crate::file_gateway::proxy)
                .layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route(
            "/preview/apps/{app}/platform/file-access/{action}",
            axum::routing::get(crate::storage::preview_access),
        )
        .route(
            "/preview/apps/{app}/platform/files",
            axum::routing::post(crate::storage::preview_reserve),
        )
        .route(
            "/preview/apps/{app}/platform/files/{*path}",
            axum::routing::any(crate::storage::preview_file)
                .layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route(
            "/installations/{id}/connections/{target}/api/{*path}",
            axum::routing::any(crate::connections::connect),
        )
        .route(
            "/preview/apps/{app}/browser/context",
            axum::routing::get(crate::connections::preview_context)
                .layer(middleware::map_response(no_store)),
        )
        .route(
            "/preview/apps/{app}/platform/directory",
            axum::routing::get(crate::connections::preview_directory),
        )
        .route(
            "/preview/apps/{app}/connections/{target}/api/{*path}",
            axum::routing::any(crate::connections::preview_connect),
        )
        .route(
            "/preview/apps/{app}/context",
            axum::routing::get(|| async { ApiError::gone("preview_cli_upgrade_required") }),
        )
        .route(
            "/preview/apps/{app}/browser/start",
            axum::routing::post(crate::preview_auth::start),
        )
        .route(
            "/preview/browser/{id}/authorize",
            axum::routing::post(crate::preview_auth::authorize),
        )
        .route(
            "/preview/apps/{app}/browser/exchange",
            axum::routing::post(crate::preview_auth::exchange),
        )
        .route(
            "/preview/apps/{app}/browser/viewer",
            axum::routing::get(crate::preview_auth::viewer),
        )
        .route("/me", axum::routing::get(me))
        .route(
            "/me/workspaces",
            axum::routing::get(crate::workspaces::list).layer(middleware::map_response(no_store)),
        )
        .route(
            "/me/making",
            axum::routing::get(crate::workspaces::making).layer(middleware::map_response(no_store)),
        )
        .route(
            "/me/inspections/{id}/{release}",
            axum::routing::post(crate::inspection::read)
                .layer(axum::extract::DefaultBodyLimit::max(4096))
                .layer(middleware::map_response(no_store)),
        )
        .route(
            "/me/inspections/{id}/{release}/files/{file}",
            axum::routing::get(crate::inspection::download)
                .layer(middleware::map_response(no_store)),
        )
        .route("/me/materials", axum::routing::get(crate::materials::list))
        .route(
            "/me/materials/{id}/{part}",
            axum::routing::get(crate::materials::content),
        )
        .route("/me/memberships", axum::routing::get(my_memberships))
        .route("/me/preferences", axum::routing::patch(update_preferences))
        .route(
            "/me/activity",
            axum::routing::post(crate::session_control::activity),
        )
        .route("/me/sessions", axum::routing::get(browser_sessions))
        .route("/live", axum::routing::get(crate::notifications::live))
        .route(
            "/app-instances/{id}/developer-settings",
            axum::routing::get(crate::registration::get_settings)
                .patch(crate::registration::update_settings),
        )
        .route(
            "/me/recent-work",
            axum::routing::get(crate::home::recent).layer(middleware::map_response(no_store)),
        )
        .route("/home/cards", axum::routing::get(crate::home::cards))
        .route("/search", axum::routing::get(crate::search::search))
        .route(
            "/notifications",
            axum::routing::get(crate::notifications::list),
        )
        .route(
            "/notifications/unread-count",
            axum::routing::get(crate::notifications::unread),
        )
        .route(
            "/notifications/read-all",
            axum::routing::post(crate::notifications::mark_all_read),
        )
        .route(
            "/notifications/settings",
            axum::routing::get(crate::notifications::settings)
                .put(crate::notifications::set_settings),
        )
        .route(
            "/notifications/{id}/read",
            axum::routing::post(crate::notifications::mark_read),
        )
        .route(
            "/installations/{id}/platform/notifications",
            axum::routing::post(crate::notifications::publish),
        )
        .route(
            "/installations/{id}/platform/notifications/retract",
            axum::routing::post(crate::notifications::retract),
        )
        .route(
            "/installations/{id}/platform/notifications/read",
            axum::routing::post(crate::notifications::mark_group_read),
        )
        .route(
            "/installations/{id}/platform/notifications/by-request/{request}",
            axum::routing::get(crate::notifications::by_request),
        )
        .route(
            "/launcher/categories",
            axum::routing::get(launcher_categories).post(create_launcher_category),
        )
        .route(
            "/launcher/categories/layout",
            axum::routing::put(set_launcher_layout),
        )
        .route(
            "/launcher/categories/{id}",
            axum::routing::patch(update_launcher_category).delete(delete_launcher_category),
        )
        .route(
            "/me/sessions/{id}",
            axum::routing::delete(revoke_browser_session),
        )
        .route(
            "/delegations",
            axum::routing::get(crate::delegations::list).post(crate::delegations::create),
        )
        .route(
            "/delegations/{id}",
            axum::routing::delete(crate::delegations::revoke),
        )
        .route(
            "/installations/{id}/agent-access",
            axum::routing::put(crate::permissions::agent),
        )
        .route(
            "/installations/{id}/sharing",
            axum::routing::put(crate::permissions::share),
        )
        .route(
            "/installations/{id}/permissions",
            axum::routing::get(crate::permissions::get).put(crate::permissions::put),
        )
        .route(
            "/cli-authorizations/{id}/approve",
            axum::routing::post(crate::cli_auth::approve),
        )
        .route("/cli/logout", axum::routing::post(crate::cli_auth::revoke))
        .route(
            "/cli/devices/{id}",
            axum::routing::get(crate::auth_sessions::device_status),
        )
        .route(
            "/cli/devices/{id}/decision",
            axum::routing::post(crate::auth_sessions::approve),
        )
        .route(
            "/cli/authorizations/{id}",
            axum::routing::get(crate::auth_sessions::browser_status),
        )
        .route(
            "/cli/authorizations/{id}/decision",
            axum::routing::post(crate::auth_sessions::decide_browser),
        )
        .route(
            "/cli/sessions",
            axum::routing::get(crate::auth_sessions::list_sessions),
        )
        .route(
            "/cli/sessions/{id}",
            axum::routing::delete(crate::auth_sessions::revoke_session),
        )
        .route(
            "/cli/legacy-sessions",
            axum::routing::get(crate::cli_auth::list_legacy),
        )
        .route(
            "/cli/legacy-sessions/{id}",
            axum::routing::delete(crate::cli_auth::revoke_legacy),
        )
        .route(
            "/apps/{app}/test-acceptance",
            axum::routing::post(check_release),
        )
        .route(
            "/apps/{app}/builds",
            axum::routing::post(crate::server_build::upload)
                .layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route(
            "/apps/{app}/releases/{release}/source",
            axum::routing::get(crate::release_source::download).put(crate::release_source::upload),
        )
        .route(
            "/builds/{id}",
            axum::routing::get(crate::server_build::status),
        )
        .route(
            "/builds/{id}/logs",
            axum::routing::get(crate::server_build::logs),
        )
        .route(
            "/apps/{app}/build-requests/{request}",
            axum::routing::get(crate::server_build::by_request),
        )
        .route(
            "/apps",
            axum::routing::get(crate::read_api::apps).post(create_app),
        )
        .route("/apps/{app}", axum::routing::get(crate::read_api::app))
        .route(
            "/apps/{app}/development-context",
            axum::routing::get(crate::app_identity::context),
        )
        .route(
            "/app-keys/{key}/development-context",
            axum::routing::get(crate::app_identity::by_key),
        )
        .route("/apps/{app}/name", axum::routing::post(rename_app))
        .route(
            "/app-registrations",
            axum::routing::get(registrations).post(request_registration),
        )
        .route(
            "/app-registrations/{id}/decision",
            axum::routing::post(decide_registration),
        )
        .route("/users", axum::routing::get(users).post(register_user))
        .route(
            "/users/directory",
            axum::routing::get(crate::read_api::user_directory),
        )
        .route("/users/{id}", axum::routing::patch(update_user))
        .route("/users/{id}/state", axum::routing::post(set_user_state))
        .route(
            "/users/{id}/app-access",
            axum::routing::get(account_app_access),
        )
        .route(
            "/users/{id}/sign-in-as",
            axum::routing::post(crate::user_switch::start),
        )
        .route(
            "/account-links",
            axum::routing::get(crate::accounts::list).post(crate::accounts::create),
        )
        .route(
            "/signup-requests/{id}/reject",
            axum::routing::post(crate::accounts::reject_signup),
        )
        .route(
            "/account-links/{id}/revoke",
            axum::routing::post(crate::accounts::revoke),
        )
        .route("/apps/{app}/releases", axum::routing::post(create_release))
        .route(
            "/installations",
            axum::routing::get(installations).post(create_installation),
        )
        .route(
            "/grants",
            axum::routing::get(crate::read_api::grants).put(grant),
        )
        .route("/audit", axum::routing::get(audit_list))
        .route(
            "/admin/apps/{app}/official-release",
            axum::routing::get(crate::read_api::official_release),
        )
        .route(
            "/admin/databases",
            axum::routing::get(crate::database_lifecycle::list),
        )
        .route(
            "/admin/databases/preflight",
            axum::routing::post(crate::database_lifecycle::preflight),
        )
        .route(
            "/admin/databases/jobs",
            axum::routing::post(crate::database_lifecycle::submit),
        )
        .route(
            "/admin/databases/jobs/{id}",
            axum::routing::get(crate::database_lifecycle::get_job),
        )
        .route(
            "/admin/overview",
            axum::routing::get(crate::admin_overview::read),
        )
        .route("/support/reports", axum::routing::get(crate::support::list))
        .route(
            "/support/reports/{id}",
            axum::routing::patch(crate::support::update),
        )
        .route(
            "/groups",
            axum::routing::get(groups_list).post(groups_create),
        )
        .route("/groups/{id}", axum::routing::patch(groups_update))
        .route("/groups/{id}/parent", axum::routing::put(groups_parent))
        .route(
            "/groups/{id}/members",
            axum::routing::get(groups_members).put(groups_set_member),
        )
        .route(
            "/users/{id}/primary-group",
            axum::routing::put(user_primary_group),
        )
        .route(
            "/group-grants",
            axum::routing::get(group_grants_list).put(group_grants_set),
        )
        .route("/apps/{app}/access", axum::routing::get(app_access))
        .route("/apps/{app}/admission", axum::routing::put(app_admission))
        .route("/apps/{app}/control", axum::routing::put(app_control))
        .route("/contracts", axum::routing::get(get_contract))
        .route(
            "/contracts/validate",
            axum::routing::post(validate_manifest),
        )
        .route("/catalog", axum::routing::get(catalog))
        .route("/openapi.json", axum::routing::get(openapi))
        .route("/database/prepare", axum::routing::post(prepare))
        .route("/jobs/{id}", axum::routing::get(get_job))
        .route(
            "/apps/{app}/promotion-requests",
            axum::routing::get(crate::promotion::history).post(crate::promotion::create),
        )
        .route(
            "/apps/{app}/promotion-requests/{id}/resolve",
            axum::routing::post(crate::promotion::resolve),
        )
        .route("/apps/{app}/runtime", axum::routing::post(runtime_request))
        .route(
            "/apps/{app}/runtime/preflight",
            axum::routing::post(runtime_preflight),
        )
        .route(
            "/apps/{app}/logs",
            axum::routing::post(crate::runtime_logs::request),
        )
        .route(
            "/runtime/logs/{id}",
            axum::routing::get(crate::runtime_logs::get),
        )
        .route("/dev/jobs", axum::routing::get(crate::dev_jobs::recent))
        .route(
            "/dev/jobs/{id}/cancel",
            axum::routing::post(crate::dev_jobs::withdraw),
        )
        .route(
            "/runtime/production-notices",
            axum::routing::get(crate::promotion::notices),
        )
        .route(
            "/runtime/production-reviews",
            axum::routing::get(crate::promotion::inbox),
        )
        .route("/runtime/jobs", axum::routing::get(crate::read_api::jobs))
        .route(
            "/runtime/installations",
            axum::routing::get(managed_installations),
        )
        .route("/runtime/jobs/{id}", axum::routing::get(runtime_job))
        .route(
            "/runtime/jobs/{id}/events",
            axum::routing::get(crate::job_api::events),
        )
        .route(
            "/runtime/jobs/{id}/retry",
            axum::routing::post(crate::job_api::retry),
        )
        .route(
            "/installations/{id}/api/{*path}",
            axum::routing::any(crate::runtime::proxy),
        )
        .route(
            "/app-frames",
            axum::routing::post(crate::app_frames::launch_code),
        )
        .route(
            "/app-frames/{id}/renew",
            axum::routing::post(crate::app_frames::renew_code),
        )
        .route(
            "/app-frames/{id}",
            axum::routing::get(crate::app_frames::active_features).delete(crate::app_frames::close),
        )
        .route_layer(middleware::from_fn_with_state(state.clone(), session_guard));
    let artifacts = Router::new()
        .route("/artifacts/{hash}/ui/{*path}", axum::routing::get(ui_asset))
        .route_layer(middleware::from_fn_with_state(state.clone(), session_guard));
    let app = Router::new()
        .nest("/api/v1", api)
        .route(
            "/api/v1/dev-sessions/{id}/database",
            axum::routing::get(crate::development::database),
        )
        .route("/api/v1/capabilities", axum::routing::get(capabilities))
        .merge(crate::cli_install::router(state.auth.origin.clone()))
        .merge(crate::support::public_router())
        .merge(crate::business::router(state.clone(), portal_listener))
        .merge(crate::accounts::public_router())
        .route(
            "/auth/cli/device",
            axum::routing::post(crate::auth_sessions::start),
        )
        .route(
            "/auth/cli/authorize",
            axum::routing::post(crate::auth_sessions::start_browser),
        )
        .route(
            "/auth/cli/token",
            axum::routing::post(crate::auth_sessions::token),
        )
        .route(
            "/auth/cli/revoke",
            axum::routing::post(crate::auth_sessions::revoke),
        )
        .route(
            "/auth/cli/start",
            axum::routing::post(crate::cli_auth::start),
        )
        .route(
            "/auth/cli/exchange",
            axum::routing::post(crate::cli_auth::exchange),
        )
        .route("/auth/login", axum::routing::get(login))
        .route("/auth/password", axum::routing::get(change_password))
        .route("/auth/options", axum::routing::get(login_options))
        .route("/auth/development", axum::routing::post(development_login))
        .route("/auth/callback", axum::routing::get(callback))
        .route(
            "/auth/backchannel",
            axum::routing::post(crate::session_control::backchannel)
                .layer(axum::extract::DefaultBodyLimit::max(32768)),
        )
        .route(
            "/auth/codex/bind",
            axum::routing::post(crate::session_control::bind_codex)
                .layer(axum::extract::DefaultBodyLimit::max(32768)),
        )
        .route(
            "/auth/codex/check",
            axum::routing::post(crate::session_control::check_codex)
                .layer(axum::extract::DefaultBodyLimit::max(1024)),
        )
        .route("/auth/logout", axum::routing::post(logout))
        .route(
            "/auth/switch",
            axum::routing::post(crate::user_switch::exchange),
        )
        .route("/cli/authorize/{id}", axum::routing::get(approval_redirect))
        .route("/cli/device/{id}", axum::routing::get(approval_redirect))
        .route(
            "/.well-known/oauth-protected-resource",
            axum::routing::get(metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            axum::routing::get(metadata),
        )
        .route(
            "/api/health",
            axum::routing::get(|| async { Json(json!({"status":"ok"})) }),
        )
        .merge(crate::mcp::router(state.clone(), portal_listener))
        .merge(artifacts)
        .layer(middleware::from_fn_with_state(purpose, browser_boundary))
        .layer(axum::Extension(purpose))
        .with_state(state.clone());
    let instances = axum::routing::any_service(app.clone()).layer(middleware::from_fn_with_state(
        state,
        crate::app_identity::route,
    ));
    app.route("/api/v1/app-instances/{uuid}", instances.clone())
        .route("/api/v1/app-instances/{uuid}/{*rest}", instances)
}

/// Static file services mounted with `nest_service` (CLI downloads and installers)
/// carry no `MatchedPath`. Only these fixed public prefixes are classified by the
/// request path; every other unmatched request stays denied.
fn static_route(path: &str) -> Option<&str> {
    ["/cli/downloads", "/cli/installers"]
        .iter()
        .any(|prefix| {
            path.strip_prefix(prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
        .then_some(path)
}

async fn browser_boundary(S(purpose): S<BrowserPurpose>, request: Request, next: Next) -> Response {
    let route = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map(|p| p.as_str())
        .or_else(|| static_route(request.uri().path()));
    let rule = route.and_then(|route| crate::browser_boundary::access(route, request.method()));
    let bearer = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("Bearer "));
    let allowed = rule.is_some_and(|rule| {
        crate::browser_boundary::allowed(
            rule,
            purpose,
            bearer,
            request.headers().contains_key(header::ORIGIN),
        )
    }) && !request.headers().contains_key("service-worker");
    let mut response = if allowed {
        next.run(request).await
    } else {
        ApiError::forbidden().into_response()
    };
    response
        .headers_mut()
        .insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    response
        .headers_mut()
        .insert(header::X_FRAME_OPTIONS, "DENY".parse().unwrap());
    response
        .headers_mut()
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(
            "frame-ancestors 'none'; object-src 'none'; base-uri 'none'"
                .parse()
                .unwrap(),
        );
    response
        .headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert("no-store".parse().unwrap());
    response
}

async fn approval_redirect(
    S(s): S<State>,
    axum::Extension(purpose): axum::Extension<BrowserPurpose>,
    Path(id): Path<Uuid>,
    uri: axum::http::Uri,
) -> ApiResult<Redirect> {
    if purpose != BrowserPurpose::Portal {
        return Err(ApiError::not_found());
    }
    let kind = if uri.path().starts_with("/cli/device/") {
        "device"
    } else {
        "authorize"
    };
    Ok(Redirect::to(&format!(
        "{}/cli/{kind}/{id}",
        s.auth.console_origin
    )))
}
async fn ui_asset(
    S(s): S<State>,
    axum::Extension(p): axum::Extension<Principal>,
    Path((hash, path)): Path<(String, String)>,
) -> ApiResult<Response> {
    if hash.len() != 64
        || !hash.bytes().all(|c| c.is_ascii_hexdigit())
        || !contract::safe_relative(&path)
    {
        return Err(ApiError::not_found());
    }
    let installations=sqlx::query("SELECT i.app_id,i.environment FROM installations i JOIN releases r ON r.id=i.release_id WHERE r.artifact_hash=$1").bind(&hash).fetch_all(&s.pool).await?;
    let mut allowed = false;
    for row in installations {
        if policy::require(
            &s,
            &p,
            row.get("app_id"),
            row.get("environment"),
            AppAction::Use,
        )
        .await
        .is_ok()
        {
            allowed = true;
            break;
        }
    }
    if !allowed {
        return Err(ApiError::forbidden());
    }
    let (mime, bytes) = artifact_file(&s, &hash, &path).await?;
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "private, no-cache"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}
/// One file of an imported release artifact's UI directory. `hash` and `path` are
/// validated here as well; callers decide access first.
pub(crate) async fn artifact_file(
    s: &State,
    hash: &str,
    path: &str,
) -> ApiResult<(&'static str, Vec<u8>)> {
    if hash.len() != 64
        || !hash.bytes().all(|c| c.is_ascii_hexdigit())
        || !contract::safe_relative(path)
    {
        return Err(ApiError::not_found());
    }
    let file = s.artifacts.join(hash).join("ui").join(path);
    let bytes = tokio::fs::read(&file)
        .await
        .map_err(|_| ApiError::not_found())?;
    Ok((mime(&file), bytes))
}
pub(crate) fn mime(file: &std::path::Path) -> &'static str {
    match file.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        _ => "application/octet-stream",
    }
}
/// Browser cookies are shared by every port of a host and SameSite treats those
/// ports as one site, so another origin's code can make a cookie-bearing request
/// to this listener. Reject such requests before any session lookup: only this
/// listener's own pages (or a user-typed navigation) may use its cookies. A
/// separate development web server is allowed only in the explicit development
/// login profile. Browsers without Fetch Metadata that omit Origin remain a
/// documented limit.
fn foreign_cookie_request(own: &str, development: Option<&str>, headers: &HeaderMap) -> bool {
    let value = |name: &str| {
        headers
            .get(name)
            .map(|value| value.to_str().unwrap_or("\u{0}"))
    };
    let origin = value("origin");
    let trusted = |origin: &str| origin == own || development == Some(origin);
    if origin.is_some_and(|origin| !trusted(origin)) {
        return true;
    }
    match value("sec-fetch-site") {
        None | Some("same-origin" | "none") => false,
        Some(_) => !origin.is_some_and(trusted),
    }
}

async fn session_guard(S(state): S<State>, mut request: Request, next: Next) -> Response {
    let Some(purpose) = request.extensions().get::<BrowserPurpose>().copied() else {
        return ApiError::forbidden().into_response();
    };
    let bearer = request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let development = (purpose == BrowserPurpose::Portal && state.auth.development_login)
        .then_some(state.auth.development_origin.as_str());
    if bearer.is_none()
        && foreign_cookie_request(
            state.auth.browser_origin(purpose),
            development,
            request.headers(),
        )
    {
        return ApiError::forbidden().into_response();
    }
    let result = if let Some(token) = bearer {
        // CLI credentials cannot be used as a browser cross-origin authentication bypass.
        if request.headers().contains_key("origin") {
            return ApiError::forbidden().into_response();
        }
        if token.starts_with(crate::preview_auth::PREFIX) {
            let route = request
                .extensions()
                .get::<axum::extract::MatchedPath>()
                .map(|p| p.as_str())
                .unwrap_or("");
            if !crate::preview_auth::data_route(route, request.method()) {
                return ApiError::forbidden().into_response();
            }
            let path = request.uri().path();
            let app = path
                .strip_prefix("/api/v1")
                .unwrap_or(path)
                .strip_prefix("/preview/apps/")
                .and_then(|tail| tail.split('/').next())
                .unwrap_or("");
            let Some(instance) = request
                .headers()
                .get("x-miy-preview-instance")
                .and_then(|h| h.to_str().ok())
                .and_then(|v| Uuid::parse_str(v).ok())
            else {
                return ApiError::forbidden().into_response();
            };
            crate::preview_auth::authenticate(&state, token, instance, app).await
        } else if token.starts_with(crate::app_calls::PREFIX) {
            match crate::app_calls::authenticate(&state, token).await {
                Ok((p, context)) => {
                    let path = request
                        .extensions()
                        .get::<axum::extract::OriginalUri>()
                        .map(|u| u.0.path())
                        .unwrap_or(request.uri().path());
                    if !crate::app_calls::allowed_route(&context, path, request.method()) {
                        crate::app_calls::audit_rejected(&state, token, path).await;
                        return ApiError::forbidden().into_response();
                    }
                    request.extensions_mut().insert(context);
                    Ok(p)
                }
                Err(e) => {
                    let path = request
                        .extensions()
                        .get::<axum::extract::OriginalUri>()
                        .map(|u| u.0.path())
                        .unwrap_or(request.uri().path());
                    crate::app_calls::audit_rejected(&state, token, path).await;
                    Err(e)
                }
            }
        } else {
            crate::cli_auth::principal(&state, token).await
        }
    } else {
        state.auth.session(&state, request.headers(), purpose).await
    };
    match result {
        Ok(p) => {
            if let Some(origin) = crate::app_calls::origin(&state.auth, &p, request.headers()) {
                request.extensions_mut().insert(origin);
            }
            if let Err(error) = crate::auth_sessions::ensure_active(&state.pool, &p.id).await {
                return error.into_response();
            }
            if !matches!(
                *request.method(),
                axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS
            ) && p.csrf.is_some()
                && (request
                    .headers()
                    .get("x-miy-csrf")
                    .and_then(|v| v.to_str().ok())
                    != p.csrf.as_deref()
                    || !state
                        .auth
                        .allowed_origin(request.headers(), p.development, purpose))
            {
                return ApiError::forbidden().into_response();
            }
            let actor = p.id.clone();
            let path = request.uri().path().to_owned();
            let method = request.method().to_string();
            let route = request
                .extensions()
                .get::<axum::extract::MatchedPath>()
                .map(|p| p.as_str())
                .unwrap_or("");
            let allowed = p.delegation_id.is_none() || delegated_route(route, request.method());
            if p.verified_browser()
                && p.browser_purpose == Some(BrowserPurpose::Console)
                && !matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS")
                && needs_recent_sign_in(route)
                && let Err(e) = crate::session_control::recent(&state, &p, request.headers()).await
            {
                return e.into_response();
            }
            let audited_read = audited_read_route(route);
            request.extensions_mut().insert(p);
            let mut response = if request
                .extensions()
                .get::<crate::app_identity::MissingInstance>()
                .is_some()
            {
                ApiError::not_found().into_response()
            } else if allowed {
                next.run(request).await
            } else {
                ApiError::forbidden().into_response()
            };
            let id = response
                .headers()
                .get("x-request-id")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            response
                .headers_mut()
                .insert("x-request-id", id.parse().unwrap());
            tracing::info!(event="api_request",request_id=%id,actor=%actor,method=%method,path=%path,status=response.status().as_u16());
            if (method != "GET" || !response.status().is_success() || audited_read)
                && sqlx::query(
                    "INSERT INTO audit(actor,action,target,request_id) VALUES($1,$2,$3,$4)",
                )
                .bind(actor)
                .bind(format!("{method}:{}", response.status().as_u16()))
                .bind(path)
                .bind(id)
                .execute(&state.pool)
                .await
                .is_err()
            {
                tracing::error!(event = "audit_write_failed");
            }
            response
        }
        Err(e) => e.into_response(),
    }
}
/// Console decisions about accounts, groups, access and what an installation may
/// do, and credentials that act without this browser. A handler that depends on
/// the request body checks this itself.
pub(crate) fn needs_recent_sign_in(route: &str) -> bool {
    matches!(
        route.strip_prefix("/api/v1").unwrap_or(route),
        "/users/{id}/sign-in-as"
            | "/users"
            | "/users/{id}"
            | "/users/{id}/primary-group"
            | "/users/{id}/state"
            | "/account-links"
            | "/groups"
            | "/groups/{id}"
            | "/groups/{id}/members"
            | "/groups/{id}/parent"
            | "/group-grants"
            | "/apps/{app}/admission"
            | "/apps/{app}/control"
            | "/app-registrations/{id}/decision"
            | "/installations/{id}/permissions"
            | "/installations/{id}/sharing"
            | "/installations/{id}/agent-access"
            | "/installations/{id}/steward-assignment"
            | "/installations/{id}/file-quota"
            | "/components"
            | "/delegations"
            | "/admin/databases/jobs"
            | "/runtime/jobs/{id}/retry"
    )
}
/// Audit preview startup and reads of directory, file and app connection data.
/// Match the route template so a caller-chosen path cannot select an audit rule.
fn audited_read_route(route: &str) -> bool {
    matches!(
        route.strip_prefix("/api/v1").unwrap_or(route),
        "/installations/{id}/platform/directory"
            | "/apps/{app}/releases/{release}/source"
            | "/preview/apps/{app}/browser/context"
            | "/preview/apps/{app}/platform/directory"
            | "/preview/apps/{app}/platform/file-access/{action}"
            | "/installations/{id}/platform/files/by-request/{request}"
            | "/installations/{id}/platform/files/{file}"
            | "/installations/{id}/platform/files/{file}/content"
            | "/installations/{id}/files/{*path}"
            | "/preview/apps/{app}/platform/files/{*path}"
            | "/installations/{id}/connections/{target}/api/{*path}"
            | "/preview/apps/{app}/connections/{target}/api/{*path}"
    )
}

// Only routes with explicit delegated action/resource checks may accept a
// restricted credential. A future unrelated account/admin API stays denied.
fn delegated_route(route: &str, method: &axum::http::Method) -> bool {
    use axum::http::Method;
    let route = route.strip_prefix("/api/v1").unwrap_or(route);
    match (method, route) {
        (
            &Method::GET,
            "/me"
            | "/contracts"
            | "/catalog"
            | "/openapi.json"
            | "/components"
            | "/components/{name}/{version}"
            | "/apps"
            | "/apps/{app}"
            | "/apps/{app}/development-context"
            | "/app-keys/{key}/development-context"
            | "/installations"
            | "/grants"
            | "/installations/{id}/permissions"
            | "/jobs/{id}"
            | "/runtime/jobs"
            | "/runtime/installations"
            | "/runtime/jobs/{id}"
            | "/runtime/jobs/{id}/events"
            | "/runtime/logs/{id}"
            | "/builds/{id}"
            | "/builds/{id}/logs"
            | "/apps/{app}/build-requests/{request}"
            | "/apps/{app}/promotion-requests"
            | "/dev-sessions/{id}"
            | "/apps/{app}/dev-sessions/by-request/{request}"
            | "/preview/apps/{app}/browser/context"
            | "/artifacts/{hash}/ui/{*path}",
        ) => true,
        (
            &Method::POST,
            "/contracts/validate"
            | "/shared-apis/search"
            | "/apps/{app}/runtime"
            | "/apps/{app}/runtime/preflight"
            | "/dev/jobs/{id}/cancel"
            | "/runtime/jobs/{id}/retry"
            | "/apps/{app}/logs"
            | "/apps/{app}/builds"
            | "/apps/{app}/dev-sessions"
            | "/dev-sessions/{id}/heartbeat"
            | "/apps/{app}/test-acceptance"
            | "/apps/{app}/promotion-requests"
            | "/apps/{app}/promotion-requests/{id}/resolve"
            | "/database/prepare"
            | "/preview/apps/{app}/browser/start"
            | "/preview/apps/{app}/browser/exchange"
            | "/cli/logout",
        ) => true,
        (&Method::DELETE, "/dev-sessions/{id}") => true,
        (
            &Method::GET,
            "/installations/{id}/platform/directory"
            | "/preview/apps/{app}/platform/directory"
            | "/preview/apps/{app}/platform/file-access/{action}",
        ) => true,
        (
            _,
            "/installations/{id}/api/{*path}"
            | "/installations/{id}/files/{*path}"
            | "/installations/{id}/platform/files"
            | "/installations/{id}/platform/files/by-request/{request}"
            | "/installations/{id}/platform/files/{file}"
            | "/installations/{id}/platform/files/{file}/content"
            | "/installations/{id}/platform/files/{file}/attach"
            | "/installations/{id}/platform/files/{file}/detach"
            | "/installations/{id}/platform/notifications"
            | "/installations/{id}/platform/notifications/retract"
            | "/installations/{id}/platform/notifications/read"
            | "/installations/{id}/platform/notifications/by-request/{request}"
            | "/preview/apps/{app}/platform/files"
            | "/preview/apps/{app}/platform/files/{*path}"
            | "/installations/{id}/connections/{target}/api/{*path}"
            | "/preview/apps/{app}/connections/{target}/api/{*path}",
        ) => matches!(
            *method,
            Method::GET
                | Method::HEAD
                | Method::POST
                | Method::PUT
                | Method::PATCH
                | Method::DELETE
        ),
        _ => false,
    }
}
type P = axum::Extension<Principal>;
async fn capabilities(S(s): S<State>) -> Json<Value> {
    let mut features = vec![
        "installation.permissions.v1",
        "installation.stewards.v1",
        "auth.delegations.v1",
        "app.calls.v1",
        "app.builds.v1",
        "app.instances.v1",
        "tutorial.progress.v1",
        "app.portal-links.v1",
        "app.release-source.v1",
        "apps.distribution.v1",
        "runtime.official-release.v1",
        "runtime.preflight.v2",
        "development.sessions.v1",
        "preview.browser.v1",
        "auth.sessions.v1",
        "auth.device.v1",
        "auth.browser.v1",
        "runtime.jobs.v1",
        "dev.jobs.cancel.v1",
        "runtime.events.v1",
        "runtime.retry.v1",
        "runtime.logs.v1",
        "lists.pagination.v1",
    ];
    // Offered only where this installation configured identity administration.
    if s.auth.accounts.is_some() {
        features.push("accounts.links.v1");
    }
    Json(
        json!({"schemaVersion":1,"cliContractVersion":1,"serverVersion":env!("CARGO_PKG_VERSION"),
        "runtimePlatform":crate::runtime_platform::server(),
        "browserOrigins":{"dev":s.auth.dev_portal_origin,"prod":s.auth.origin},
        "userActivationSource":"core.users.enabled",
        "userActivationPropagation":"each authenticated request and queued operation; no Keycloak synchronization implied",
        "features":features}),
    )
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct UserState {
    enabled: bool,
}
async fn set_user_state(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<String>,
    Json(input): Json<UserState>,
) -> ApiResult<Json<Value>> {
    domain::admin(&s, &p).await?;
    let mut tx = crate::policy::Write::begin(&s.pool).await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(crate::advisory_lock::Lock::Account as i64)
        .execute(&mut *tx)
        .await?;
    // Lock actor and target in one ID order, as primary-group changes do, so the
    // recheck holds the actor's authority until commit without a lock cycle.
    let users = sqlx::query(
        "SELECT id,admin,enabled FROM users WHERE id=ANY($1) ORDER BY id FOR NO KEY UPDATE",
    )
    .bind(vec![p.id.as_str(), id.as_str()])
    .fetch_all(&mut *tx)
    .await?;
    let target = users
        .iter()
        .find(|row| row.get::<String, _>("id") == id)
        .ok_or_else(ApiError::not_found)?;
    let (target_admin, before) = (
        target.get::<bool, _>("admin"),
        target.get::<bool, _>("enabled"),
    );
    // Before the update: an administrator may still disable their own account.
    let mut tx = tx
        .decide_platform(&p, crate::policy::PlatformAction::Administer)
        .await?;
    if !input.enabled && target_admin && before {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE admin AND enabled")
            .fetch_one(&mut *tx)
            .await?;
        if count <= 1 {
            return Err(ApiError::conflict("last_enabled_administrator"));
        }
    }
    if input.enabled
        && !before
        && let Some(identity) = &s.auth.accounts
    {
        identity.revoke_before_reactivation(&id).await?;
    }
    // Fence pending browser callbacks and IdP-signed access tokens across
    // state changes. Idempotent requests must not disturb active sessions.
    let fence: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar("UPDATE users SET enabled=$2, browser_login_after=CASE WHEN enabled<>$2 THEN clock_timestamp() ELSE browser_login_after END WHERE id=$1 RETURNING browser_login_after")
        .bind(&id)
        .bind(input.enabled)
        .fetch_one(&mut *tx)
        .await?;
    if !input.enabled {
        crate::user_switch::revoke_for_user(&mut tx, &id, true).await?;
    }
    let action = if input.enabled {
        "user.enabled"
    } else {
        "user.disabled"
    };
    let change = format!("user:{id}:from:{before}:to:{}", input.enabled);
    crate::audit::record(&mut tx, &p.id, action, &change).await?;
    tx.commit().await?;
    // OIDC auth_time has whole-second precision. Keep refusing the entire
    // transition second, including pending sign-ins. Only announce reactivation
    // once a new sign-in can clear that fence, without holding any DB locks.
    if input.enabled
        && !before
        && let Some(fence) = fence
    {
        let micros = 1_000_000 - fence.timestamp_subsec_micros();
        tokio::time::sleep(std::time::Duration::from_micros(micros.into())).await;
    }
    Ok(Json(
        json!({"userId":id,"enabled":input.enabled,"source":"core","sessionsRevoked":!input.enabled}),
    ))
}
async fn register_user(
    S(s): S<State>,
    axum::Extension(p): P,
    Json(input): Json<crate::user_admin::Registration>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::user_admin::register(&s, &p, input).await?))
}
async fn update_user(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<String>,
    Json(input): Json<crate::user_admin::Update>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::user_admin::update(&s, &p, &id, input).await?))
}
async fn registrations(
    S(s): S<State>,
    axum::Extension(p): P,
    Query(q): Query<crate::read_api::Page>,
) -> ApiResult<Json<Value>> {
    if q.limit.is_some()
        || q.cursor.is_some()
        || q.app_id.is_some()
        || q.environment.is_some()
        || q.request_id.is_some()
    {
        Ok(Json(
            crate::read_api::page(&s, &p, "registrations", q).await?,
        ))
    } else {
        Ok(Json(crate::registration::list(&s, &p).await?))
    }
}
async fn request_registration(
    S(s): S<State>,
    axum::Extension(p): P,
    Json(v): Json<crate::registration::Registration>,
) -> ApiResult<crate::registration::RegistrationResult> {
    crate::registration::request(&s, &p, v).await
}
async fn decide_registration(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<Uuid>,
    Json(v): Json<crate::registration::Decision>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::registration::decide(&s, &p, id, v).await?))
}
async fn users(
    S(s): S<State>,
    axum::Extension(p): P,
    Query(q): Query<crate::read_api::Page>,
) -> ApiResult<Json<Value>> {
    if q.limit.is_some()
        || q.cursor.is_some()
        || q.app_id.is_some()
        || q.environment.is_some()
        || q.request_id.is_some()
    {
        Ok(Json(crate::read_api::page(&s, &p, "users", q).await?))
    } else {
        Ok(Json(crate::registration::users(&s, &p).await?))
    }
}
async fn check_release(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(app): Path<String>,
    Json(v): Json<crate::runtime::ReleaseCheck>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::runtime::check_release(&s, &p, &app, v).await?))
}
async fn runtime_request(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(app): Path<String>,
    headers: HeaderMap,
    Json(v): Json<crate::runtime::RuntimeRequest>,
) -> ApiResult<Json<Value>> {
    if p.browser_purpose == Some(BrowserPurpose::Console)
        && matches!(v.action.as_str(), "promote" | "remove")
    {
        crate::session_control::recent(&s, &p, &headers).await?;
    }
    Ok(Json(crate::runtime::request(&s, &p, &app, v).await?))
}
async fn runtime_preflight(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(app): Path<String>,
    Json(input): Json<crate::runtime_contract::PreflightInput>,
) -> ApiResult<Json<crate::runtime_contract::PreflightResult>> {
    Ok(Json(
        crate::runtime_preflight::inspect(&s, &p, &app, input).await?,
    ))
}
async fn runtime_job(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::runtime::job(&s, &p, id).await?))
}
async fn me(S(s): S<State>, axum::Extension(p): P) -> ApiResult<Json<Value>> {
    Ok(Json(domain::me(&s, &p).await?))
}
async fn my_memberships(S(s): S<State>, axum::Extension(p): P) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::mine(&s, &p).await?))
}
async fn launcher_categories(
    S(s): S<State>,
    axum::Extension(p): P,
) -> ApiResult<Json<crate::api_contract::LauncherCategoryPage>> {
    Ok(Json(crate::launcher::list(&s, &p).await?))
}
async fn create_launcher_category(
    S(s): S<State>,
    axum::Extension(p): P,
    Json(input): Json<crate::launcher::NewCategory>,
) -> ApiResult<Json<crate::api_contract::LauncherCategoryPage>> {
    Ok(Json(crate::launcher::create(&s, &p, input).await?))
}
async fn update_launcher_category(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<Uuid>,
    Json(input): Json<crate::launcher::CategoryUpdate>,
) -> ApiResult<Json<crate::api_contract::LauncherCategoryPage>> {
    Ok(Json(crate::launcher::update(&s, &p, id, input).await?))
}
async fn delete_launcher_category(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<crate::api_contract::LauncherCategoryPage>> {
    Ok(Json(crate::launcher::delete(&s, &p, id).await?))
}
async fn set_launcher_layout(
    S(s): S<State>,
    axum::Extension(p): P,
    Json(input): Json<crate::launcher::Layout>,
) -> ApiResult<Json<crate::api_contract::LauncherCategoryPage>> {
    Ok(Json(crate::launcher::layout(&s, &p, input).await?))
}
async fn browser_sessions(
    S(s): S<State>,
    axum::Extension(p): P,
    headers: HeaderMap,
) -> ApiResult<Json<crate::api_contract::BrowserSessionPage>> {
    Ok(Json(crate::browser_sessions::list(&s, &p, &headers).await?))
}
async fn revoke_browser_session(
    S(s): S<State>,
    axum::Extension(p): P,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> ApiResult<axum::http::StatusCode> {
    crate::browser_sessions::revoke(&s, &p, &headers, id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
async fn update_preferences(
    S(s): S<State>,
    axum::Extension(p): P,
    Json(input): Json<crate::preferences::Update>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::preferences::update(&s, &p, input).await?))
}
async fn create_app(
    S(s): S<State>,
    axum::Extension(p): P,
    Json(v): Json<domain::NewApp>,
) -> ApiResult<Json<Value>> {
    Ok(Json(domain::create_app(&s, &p, v).await?))
}
async fn create_release(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(app): Path<String>,
    Json(v): Json<domain::NewRelease>,
) -> ApiResult<Json<Value>> {
    Ok(Json(domain::create_release(&s, &p, &app, v).await?))
}
async fn installations(
    S(s): S<State>,
    axum::Extension(p): P,
    Query(q): Query<crate::read_api::Page>,
) -> ApiResult<Json<Value>> {
    if q.limit.is_some()
        || q.cursor.is_some()
        || q.app_id.is_some()
        || q.environment.is_some()
        || q.request_id.is_some()
    {
        Ok(Json(
            crate::read_api::page(&s, &p, "installations", q).await?,
        ))
    } else {
        Ok(Json(domain::installations(&s, &p).await?))
    }
}
async fn managed_installations(S(s): S<State>, axum::Extension(p): P) -> ApiResult<Json<Value>> {
    Ok(Json(domain::managed_installations(&s, &p).await?))
}
async fn create_installation(
    S(s): S<State>,
    axum::Extension(p): P,
    Json(v): Json<domain::NewInstallation>,
) -> ApiResult<Json<Value>> {
    Ok(Json(domain::create_installation(&s, &p, v).await?))
}
async fn grant(
    S(s): S<State>,
    axum::Extension(p): P,
    headers: HeaderMap,
    Json(v): Json<domain::Grant>,
) -> ApiResult<Json<Value>> {
    Ok(Json(domain::grant(&s, &p, &headers, v).await?))
}
async fn audit_list(
    S(s): S<State>,
    axum::Extension(p): P,
    Query(q): Query<crate::audit::AuditQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::audit::list(&s, &p, q).await?))
}
async fn groups_list(S(s): S<State>, axum::Extension(p): P) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::list(&s, &p).await?))
}
async fn groups_create(
    S(s): S<State>,
    axum::Extension(p): P,
    Json(v): Json<crate::groups::NewGroup>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::create(&s, &p, v).await?))
}
async fn groups_update(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<Uuid>,
    Json(v): Json<crate::groups::GroupChange>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::update(&s, &p, id, v).await?))
}
async fn groups_parent(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<Uuid>,
    Json(v): Json<crate::groups::GroupParent>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::set_parent(&s, &p, id, v).await?))
}
async fn groups_members(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::members(&s, &p, id).await?))
}
async fn groups_set_member(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<Uuid>,
    Json(v): Json<crate::groups::Membership>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::set_member(&s, &p, id, v).await?))
}
async fn account_app_access(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<String>,
    Query(scope): Query<crate::policy::account_access::Scope>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        crate::policy::account_access::read(&s, &p, &id, scope).await?,
    ))
}
async fn user_primary_group(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<String>,
    Json(v): Json<crate::groups::PrimaryGroup>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        crate::groups::set_primary_group(&s, &p, &id, v).await?,
    ))
}
async fn group_grants_list(S(s): S<State>, axum::Extension(p): P) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::grants(&s, &p).await?))
}
async fn group_grants_set(
    S(s): S<State>,
    axum::Extension(p): P,
    Json(v): Json<crate::groups::GroupGrant>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::set_grant(&s, &p, v).await?))
}
async fn app_access(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(app): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::access(&s, &p, &app).await?))
}
async fn app_admission(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(app): Path<String>,
    Json(v): Json<crate::groups::Admission>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::set_admission(&s, &p, &app, v).await?))
}
async fn app_control(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(app): Path<String>,
    Json(v): Json<crate::groups::AppControl>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::groups::set_control(&s, &p, &app, v).await?))
}
async fn get_contract() -> Json<Value> {
    Json(domain::get_contract())
}
async fn catalog() -> Json<Value> {
    Json(domain::catalog())
}
async fn validate_manifest(Json(v): Json<Value>) -> ApiResult<Json<Value>> {
    let m: contract::Manifest = serde_json::from_value(v)?;
    contract::validate(&m).map_err(ApiError::bad_owned)?;
    Ok(Json(json!({"valid":true})))
}
async fn prepare(
    S(s): S<State>,
    axum::Extension(p): P,
    Json(v): Json<domain::Prepare>,
) -> ApiResult<Json<Value>> {
    Ok(Json(domain::prepare(&s, &p, v).await?))
}
async fn get_job(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    Ok(Json(domain::get_job(&s, &p, id).await?))
}
/// Sign-in is a top-level navigation. An image, script or fetch from another
/// origin must not create login flows or clear the development cookie.
fn login_navigation(headers: &HeaderMap) -> bool {
    headers
        .get("sec-fetch-mode")
        .is_none_or(|mode| mode.as_bytes() == b"navigate")
}

#[derive(Deserialize)]
struct LoginQuery {
    prompt: Option<String>,
}

async fn login(
    S(s): S<State>,
    axum::Extension(purpose): axum::Extension<BrowserPurpose>,
    headers: HeaderMap,
    Query(query): Query<LoginQuery>,
) -> ApiResult<Response> {
    let action = if query.prompt.as_deref() == Some("none") {
        LoginAction::CheckSession
    } else if query.prompt.as_deref() == Some("login") {
        LoginAction::Reauthenticate
    } else {
        LoginAction::SignIn
    };
    sign_in(s, purpose, headers, action).await
}
/// A person changes their own password on the identity provider's form, which
/// asks them to sign in again first when the last sign-in is not recent. The
/// platform never sees the password and issues a new session on return.
async fn change_password(
    S(s): S<State>,
    axum::Extension(purpose): axum::Extension<BrowserPurpose>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    sign_in(s, purpose, headers, LoginAction::ChangePassword).await
}
async fn sign_in(
    s: State,
    purpose: BrowserPurpose,
    headers: HeaderMap,
    action: LoginAction,
) -> ApiResult<Response> {
    if !login_navigation(&headers) {
        return Err(ApiError::forbidden());
    }
    if action == LoginAction::CheckSession
        && (foreign_cookie_request(s.auth.browser_origin(purpose), None, &headers)
            || headers
                .get("sec-fetch-dest")
                .is_some_and(|dest| dest != "document"))
    {
        return Err(ApiError::forbidden());
    }
    if action == LoginAction::CheckSession
        && crate::auth::cookie(&headers, &s.auth.cookie_name(purpose, "signed_out")).is_some()
    {
        return Ok(Redirect::to("/?login=signed-out").into_response());
    }
    let (url, value) = s.auth.login(&s, purpose, action).await?;
    let mut r = Redirect::to(&url).into_response();
    r.headers_mut().append(
        header::SET_COOKIE,
        s.auth
            .cookie(purpose, &login_cookie_kind(&value), &value, 300)
            .parse()
            .unwrap(),
    );
    if action != LoginAction::CheckSession {
        r.headers_mut().append(
            header::SET_COOKIE,
            s.auth
                .cookie(purpose, "development", "", 0)
                .parse()
                .unwrap(),
        );
    }
    Ok(r)
}
async fn login_options(
    S(s): S<State>,
    axum::Extension(purpose): axum::Extension<BrowserPurpose>,
) -> Json<Value> {
    let accounts = if s.auth.development_login {
        json!([
            {"account":"admin","label":"관리자로 시작","description":"전체 앱과 관리 기능"},
            {"account":"developer","label":"개발자","description":"앱 개발 권한 확인"},
            {"account":"alice","label":"사용자 A","description":"일반 사용자 권한 확인"},
            {"account":"bob","label":"사용자 B","description":"다른 사용자 접근 확인"}
        ])
    } else {
        json!([])
    };
    Json(
        json!({"developmentLogin":s.auth.development_login,"checkSso":!s.auth.development_login,
            "developmentOrigin":match purpose {
                BrowserPurpose::Portal => &s.auth.development_origin,
                BrowserPurpose::DevPortal => &s.auth.dev_portal_origin,
                BrowserPurpose::Console => &s.auth.console_origin,
            },
            "accounts":accounts,"oauthUrl":format!("{}/auth/login",s.auth.browser_origin(purpose)),
            // Where a signed-in person changes their own password, and whether an
            // administrator can issue invitation and password reset links here.
            "passwordUrl":format!("{}/auth/password",s.auth.browser_origin(purpose)),
            "accountLinks":s.auth.accounts.is_some(),
            "workspaceLauncher":purpose == BrowserPurpose::Portal,
            "surface":purpose,"portalOrigin":s.auth.origin,"consoleOrigin":s.auth.console_origin,
            "devPortalOrigin":s.auth.dev_portal_origin}),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DevelopmentLogin {
    account: String,
}
async fn development_login(
    S(s): S<State>,
    axum::Extension(purpose): axum::Extension<BrowserPurpose>,
    headers: HeaderMap,
    Json(v): Json<DevelopmentLogin>,
) -> ApiResult<Response> {
    if !s.auth.development_login {
        return Err(ApiError::not_found());
    }
    if !s.auth.allowed_origin(&headers, true, purpose) {
        return Err(ApiError::forbidden());
    }
    let session = s
        .auth
        .development_session(&s, &v.account, purpose, &headers)
        .await?;
    let mut response = Json(json!({"redirect":"/"})).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response.headers_mut().append(
        header::SET_COOKIE,
        s.auth
            .cookie(purpose, "development", &session, 28800)
            .parse()
            .unwrap(),
    );
    Ok(response)
}
#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}
async fn callback(
    S(s): S<State>,
    axum::Extension(purpose): axum::Extension<BrowserPurpose>,
    headers: HeaderMap,
    Query(v): Query<Callback>,
) -> ApiResult<Response> {
    let state = v.state.as_deref().unwrap_or_default();
    let checking = state.starts_with("sso.");
    let result = match (v.error.as_deref(), v.code, v.state.as_deref()) {
        (None, Some(code), Some(state)) => s
            .auth
            .callback(&s, purpose, &code, state, &headers)
            .await
            .map(Some),
        (
            Some(
                "login_required"
                | "interaction_required"
                | "consent_required"
                | "account_selection_required",
            ),
            None,
            Some(state),
        ) if checking => s
            .auth
            .consume_login_flow(&s, purpose, state, &headers)
            .await
            .map(|_| None),
        _ => Err(ApiError::unauthorized()),
    };
    let (target, session) = match result {
        Ok(session) => (if checking { "/?login=checked" } else { "/" }, session),
        // This browser signed out here before. A check finds nobody signed in,
        // and a person who asked to sign in continues at the sign-in form.
        Err(error) if error.code == crate::session_control::SIGN_OUT_PENDING => {
            ("/?login=signing-out", None)
        }
        Err(error) if error.code == crate::session_control::SSO_ENDED => (
            if checking {
                "/?login=checked"
            } else {
                "/auth/login?prompt=login"
            },
            None,
        ),
        Err(error) => {
            tracing::info!(event = "browser_login_failed", code = %error.code);
            let target = match error.status.as_u16() {
                401 => "/?login=expired",
                403 => "/?login=forbidden",
                503 => "/?login=unavailable",
                _ => return Err(error),
            };
            (target, None)
        }
    };
    let mut r = Redirect::to(target).into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    if let Some(session) = session {
        if checking
            && crate::auth::cookie(&headers, &s.auth.cookie_name(purpose, "signed_out")).is_some()
        {
            sqlx::query("DELETE FROM sessions WHERE id_hash=$1")
                .bind(crate::contract::hash(&session))
                .execute(&s.pool)
                .await?;
            return Ok(Redirect::to("/?login=signed-out").into_response());
        }
        if !checking
            && crate::auth::cookie(&headers, &s.auth.cookie_name(purpose, "signed_out")).is_some()
        {
            r.headers_mut().append(
                header::SET_COOKIE,
                s.auth.cookie(purpose, "signed_out", "", 0).parse().unwrap(),
            );
        }
        r.headers_mut().append(
            header::SET_COOKIE,
            s.auth
                .cookie(purpose, "session", &session, 28800)
                .parse()
                .unwrap(),
        );
    }
    r.headers_mut().append(
        header::SET_COOKIE,
        s.auth
            .cookie(purpose, &login_cookie_kind(state), "", 0)
            .parse()
            .unwrap(),
    );
    Ok(r)
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum SignOutScope {
    Local,
    Browser,
    All,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SignOutQuery {
    scope: Option<SignOutScope>,
}
async fn logout(
    S(s): S<State>,
    Query(q): Query<SignOutQuery>,
    axum::Extension(purpose): axum::Extension<BrowserPurpose>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let p = s.auth.session(&s, &headers, purpose).await?;
    if headers.get("x-miy-csrf").and_then(|v| v.to_str().ok()) != p.csrf.as_deref()
        || !s.auth.allowed_origin(&headers, p.development, purpose)
    {
        return Err(ApiError::forbidden());
    }
    let local = matches!(q.scope, Some(SignOutScope::Local));
    let all = matches!(q.scope, Some(SignOutScope::All));
    if all && (!p.verified_browser() || s.auth.accounts.is_none()) {
        return Err(ApiError::forbidden_code("account_revocation_unavailable"));
    }
    let url = if all {
        crate::session_control::emergency(&s.pool, &p.id).await?;
        format!("{}/?login=signed-out", s.auth.browser_origin(purpose))
    } else {
        s.auth.logout(&s, &headers, purpose, local).await?
    };
    let mut r = Json(json!({"redirect":url, "revocationPending":all})).into_response();
    if local || all {
        r.headers_mut().append(
            header::SET_COOKIE,
            s.auth
                .cookie(purpose, "signed_out", "1", 28800)
                .parse()
                .unwrap(),
        );
    }
    r.headers_mut().append(
        header::SET_COOKIE,
        s.auth.cookie(purpose, "session", "", 0).parse().unwrap(),
    );
    r.headers_mut().append(
        header::SET_COOKIE,
        s.auth
            .cookie(purpose, "development", "", 0)
            .parse()
            .unwrap(),
    );
    Ok(r)
}
async fn metadata(S(s): S<State>) -> Json<Value> {
    Json(
        json!({"resource":format!("{}/mcp",s.auth.origin),"authorization_servers":[s.auth.issuer],"scopes_supported":["miy.read","miy.dev"],"bearer_methods_supported":["header"]}),
    )
}
async fn openapi(
    S(s): S<State>,
    axum::Extension(purpose): axum::Extension<BrowserPurpose>,
) -> Json<Value> {
    Json(openapi_document(
        purpose,
        &s.auth.cookie_name(purpose, "session"),
    ))
}

fn openapi_document(purpose: BrowserPurpose, session_cookie: &str) -> Value {
    let mut paths = serde_json::Map::new();
    for item in domain::catalog().as_array().unwrap() {
        let method = item["method"].as_str().unwrap().to_lowercase();
        let path = item["path"].as_str().unwrap();
        let mut operation = json!({"operationId":item["id"],"summary":item["description"],"security":[{"session":[]},{"bearer":[]}],"responses":{"200":{"description":"Success","content":{"application/json":{"schema":{}}}},"400":{"description":"Invalid contract/input"},"401":{"description":"Authentication required"},"403":{"description":"Permission denied"},"409":{"description":"Conflict"}}});
        if item["cookieOnly"] == true {
            operation["security"] = json!([{"session":[]}]);
        }
        if item["consoleAdmin"] == true {
            operation["description"] = item["permission"].clone();
            operation["security"] = if purpose == BrowserPurpose::Console {
                json!([{"session":[]},{"bearer":[]}])
            } else {
                json!([{"bearer":[]}])
            };
        }
        if !item["output"].is_null() {
            operation["responses"]["200"]["content"]["application/json"]["schema"] =
                item["output"].clone();
        }
        if let Some(status) = item["successStatus"].as_str() {
            operation["responses"]
                .as_object_mut()
                .unwrap()
                .remove("200");
            operation["responses"][status] = json!({"description":"Success"});
        }
        if !item["input"].is_null() {
            operation["requestBody"] =
                json!({"required":true,"content":{"application/json":{"schema":item["input"]}}});
        }
        if item["binary"] == true {
            operation["requestBody"] = json!({"required":true,"content":{"application/x-tar":{"schema":{"type":"string","format":"binary"}}}});
        }
        let mut parameters=path.split('/').filter(|p|p.starts_with('{')).map(|p|json!({"name":p.trim_matches(&['{','}'][..]),"in":"path","required":true,"schema":{"type":"string"}})).collect::<Vec<_>>();
        if let Some(query) = item["parameters"].as_array() {
            parameters.extend(query.iter().cloned());
        }
        if !parameters.is_empty() {
            operation["parameters"] = json!(parameters);
        }
        paths.entry(path.to_owned()).or_insert_with(|| json!({}))[method] = operation;
    }
    // Each request embeds a standalone JSON Schema. Move local definitions to
    // OpenAPI components and rewrite references so generated clients resolve them.
    let mut definitions = serde_json::Map::new();
    fn normalize(value: &mut Value, definitions: &mut serde_json::Map<String, Value>) {
        match value {
            Value::Object(obj) => {
                obj.remove("$schema");
                if let Some(Value::Object(defs)) = obj.remove("$defs") {
                    for (k, mut v) in defs {
                        normalize(&mut v, definitions);
                        definitions.insert(k, v);
                    }
                }
                if let Some(Value::String(r)) = obj.get_mut("$ref") {
                    *r = r.replace("#/$defs/", "#/components/schemas/");
                }
                for v in obj.values_mut() {
                    normalize(v, definitions);
                }
            }
            Value::Array(a) => {
                for v in a {
                    normalize(v, definitions);
                }
            }
            _ => {}
        }
    }
    let mut doc = json!({"openapi":"3.1.0","info":{"title":"miy V0-V1 validation API","version":"0.1.0"},"paths":paths});
    normalize(&mut doc, &mut definitions);
    doc["components"] = json!({"schemas":definitions,"securitySchemes":{"session":{"type":"apiKey","in":"cookie","name":session_cookie},"bearer":{"type":"http","scheme":"bearer"}}});
    doc
}

async fn rename_app(
    S(s): S<State>,
    axum::Extension(p): P,
    Path(app): Path<String>,
    Json(v): Json<crate::registration::DisplayName>,
) -> ApiResult<Json<Value>> {
    Ok(Json(crate::registration::rename(&s, &p, &app, v).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_read_api_documents_its_wire_types_and_credentials() {
        let console = openapi_document(BrowserPurpose::Console, "console-session");
        let portal = openapi_document(BrowserPurpose::Portal, "portal-session");
        let catalog = domain::catalog();
        for (path, cursor, item_schema) in [
            (
                "/admin/overview",
                "approvalNextCursor",
                "AdminApprovalExample",
            ),
            ("/users/directory", "nextCursor", "AdminDirectoryUser"),
        ] {
            let path = format!("/api/v1{path}");
            let operation = &console["paths"][&path]["get"];
            let response = &operation["responses"]["200"]["content"]["application/json"]["schema"];
            assert_eq!(
                response["properties"][cursor]["type"],
                json!(["string", "null"])
            );
            assert_eq!(
                console["components"]["schemas"][item_schema]["type"],
                "object"
            );
            assert!(
                response
                    .to_string()
                    .contains(&format!("#/components/schemas/{item_schema}"))
            );
            assert_eq!(
                operation["security"],
                json!([{"session": []}, {"bearer": []}])
            );
            assert_eq!(
                portal["paths"][&path]["get"]["security"],
                json!([{"bearer": []}])
            );
            let entry = catalog
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["path"] == path)
                .unwrap();
            assert_eq!(operation["description"], entry["permission"]);
            assert!(
                entry["permission"]
                    .as_str()
                    .unwrap()
                    .contains("non-delegated CLI bearer")
            );
            assert!(entry["output"]["properties"].get(cursor).is_some());
        }
        assert_eq!(
            console["components"]["securitySchemes"]["session"]["name"],
            "console-session"
        );
    }

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.insert(
                axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                value.parse().unwrap(),
            );
        }
        headers
    }

    #[test]
    fn successful_reads_are_audited_by_route_template_not_by_path_text() {
        for route in [
            "/api/v1/installations/{id}/platform/directory",
            "/api/v1/installations/{id}/platform/files/{file}/content",
            "/api/v1/installations/{id}/files/{*path}",
            "/installations/{id}/connections/{target}/api/{*path}",
        ] {
            assert!(audited_read_route(route));
        }
        // A request below these templates may carry `/files/` or `/connections/`
        // in its own path; that text selects nothing.
        for route in [
            "/api/v1/installations/{id}/api/{*path}",
            "/artifacts/{hash}/ui/{*path}",
            "/api/v1/me",
            "",
        ] {
            assert!(!audited_read_route(route));
        }
    }

    #[test]
    fn cookie_requests_from_another_origin_on_the_same_host_are_rejected() {
        let own = "https://192.168.10.20:8443";
        let other = "https://192.168.10.20:9443";
        let dev = "http://127.0.0.1:5173";
        for allowed in [
            headers(&[]),
            headers(&[("sec-fetch-site", "same-origin")]),
            headers(&[("sec-fetch-site", "same-origin"), ("origin", own)]),
            headers(&[("sec-fetch-site", "none")]),
            headers(&[("origin", own)]),
        ] {
            assert!(!foreign_cookie_request(own, None, &allowed));
        }
        for rejected in [
            headers(&[("sec-fetch-site", "same-site")]),
            headers(&[("sec-fetch-site", "cross-site")]),
            headers(&[("sec-fetch-site", "same-site"), ("origin", other)]),
            headers(&[("origin", other)]),
            headers(&[("origin", "null")]),
            // A top-level navigation from another origin still carries cookies.
            headers(&[
                ("sec-fetch-site", "same-site"),
                ("sec-fetch-mode", "navigate"),
            ]),
            headers(&[("sec-fetch-site", "same-site"), ("origin", dev)]),
        ] {
            assert!(foreign_cookie_request(own, None, &rejected));
        }
        let development = headers(&[("sec-fetch-site", "same-site"), ("origin", dev)]);
        assert!(!foreign_cookie_request(own, Some(dev), &development));
        assert!(foreign_cookie_request(
            own,
            Some(dev),
            &headers(&[("sec-fetch-site", "same-site"), ("origin", other)])
        ));
    }

    #[test]
    fn only_the_fixed_static_prefixes_are_classified_without_a_matched_route() {
        for path in [
            "/cli/downloads",
            "/cli/downloads/a/b.tar.gz",
            "/cli/installers/x.exe",
        ] {
            assert_eq!(static_route(path), Some(path));
        }
        for path in [
            "/cli/downloadsx",
            "/api/v1/users",
            "/cli/device/1",
            "/",
            "/cli",
        ] {
            assert_eq!(static_route(path), None);
        }
    }

    // Regression: nested static services have no MatchedPath, which made the
    // published CLI downloads answer 403 behind the route boundary.
    #[tokio::test]
    async fn the_boundary_serves_nested_cli_downloads_and_denies_other_unmatched_paths() {
        let root = std::env::temp_dir().join(format!("miy-download-{}", Uuid::new_v4()));
        std::fs::create_dir_all(root.join("commit")).unwrap();
        std::fs::write(root.join("commit/miy.tar.gz"), "archive").unwrap();
        for purpose in [
            BrowserPurpose::Portal,
            BrowserPurpose::DevPortal,
            BrowserPurpose::Console,
        ] {
            let router: Router = Router::new()
                .nest_service("/cli/downloads", tower_http::services::ServeDir::new(&root))
                .layer(middleware::from_fn_with_state(purpose, browser_boundary));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move { axum::serve(listener, router).await });
            let file = reqwest::get(format!("http://{address}/cli/downloads/commit/miy.tar.gz"))
                .await
                .unwrap();
            assert_eq!(file.status(), 200);
            assert_eq!(file.text().await.unwrap(), "archive");
            let other = reqwest::get(format!("http://{address}/cli/downloadsx/commit/miy.tar.gz"))
                .await
                .unwrap();
            assert_ne!(other.status(), 200);
            server.abort();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sign_in_starts_only_from_a_navigation() {
        assert!(login_navigation(&headers(&[])));
        assert!(login_navigation(&headers(&[(
            "sec-fetch-mode",
            "navigate"
        )])));
        for mode in ["no-cors", "cors", "same-origin"] {
            assert!(!login_navigation(&headers(&[("sec-fetch-mode", mode)])));
        }
    }
}
