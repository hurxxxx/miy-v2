//! The CLI starts a preview. Its browser authenticates separately on the dev portal.
use crate::{
    State,
    auth::{BrowserPurpose, Principal, random},
    contract::hash,
    http::{ApiError, ApiResult},
    policy::{self, AppAction},
};
use axum::{
    Extension, Json,
    extract::{Path, State as S},
    http::{HeaderMap, Method},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Row, postgres::PgRow};
use uuid::Uuid;

pub const PREFIX: &str = "miy_preview_";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Start {
    instance: Uuid,
    port: std::num::NonZeroU16,
    state: String,
    challenge: String,
    #[serde(default)]
    hosted_session_id: Option<Uuid>,
}

pub async fn start(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(app): Path<String>,
    Json(v): Json<Start>,
) -> ApiResult<Json<Value>> {
    crate::connections::require_host(&s, &p, &app).await?;
    if !crate::preview::valid_nonce(&v.state) || !crate::preview::valid_nonce(&v.challenge) {
        return Err(ApiError::bad("invalid_preview_challenge"));
    }
    if let Some(session) = v.hosted_session_id {
        crate::preview::hosted_origin(&s.auth.dev_portal_origin, session)
            .ok_or_else(|| ApiError::bad("hosted_preview_unavailable"))?;
        let owned: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM app_dev_sessions WHERE id=$1 AND app_id=$2 AND actor=$3 AND parent_session_id=$4 AND status='ready')")
            .bind(session).bind(&app).bind(&p.id).bind(p.cli_session_id).fetch_one(&s.pool).await?;
        if !owned || !crate::development::session_valid(&s.pool, session).await? {
            return Err(ApiError::forbidden());
        }
    }
    sqlx::query("DELETE FROM preview_browser_logins WHERE expires_at<=now()")
        .execute(&s.pool)
        .await?;
    let id: Uuid = sqlx::query_scalar("INSERT INTO preview_browser_logins(app_id,instance_id,host_user,cli_session,delegation,port,state,challenge,hosted_session_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING id")
        .bind(app).bind(v.instance).bind(p.id).bind(p.cli_session_id).bind(p.delegation_id)
        .bind(i32::from(v.port.get())).bind(v.state).bind(v.challenge).bind(v.hosted_session_id).fetch_one(&s.pool).await?;
    Ok(Json(
        json!({"authorizationUrl":format!("{}/preview/login/{id}",s.auth.dev_portal_origin)}),
    ))
}

fn host(row: &PgRow) -> Principal {
    Principal {
        id: row.get("host_user"),
        cli_session_id: row.get("cli_session"),
        delegation_id: row.get("delegation"),
        browser_source: None,
        browser_purpose: None,
        preview_login: None,
        scopes: vec!["miy.read".into(), "miy.dev".into()],
        development: false,
        csrf: None,
    }
}

async fn check_access(s: &State, row: &PgRow, viewer: &Principal) -> ApiResult<()> {
    let app: &str = row.get("app_id");
    if let Some(session) = row.get::<Option<Uuid>, _>("hosted_session_id")
        && (row.get::<&str, _>("host_user") != viewer.id
            || !crate::development::session_valid(&s.pool, session).await?)
    {
        return Err(ApiError::forbidden());
    }
    crate::connections::require_host(s, &host(row), app).await?;
    // A local preview has its own admission checks. Do not reuse a
    // deployment manager's interactive access to the hosted dev portal.
    let mut preview = viewer.clone();
    preview.browser_source = None;
    policy::require(s, &preview, app, "dev", AppAction::Use).await?;
    // Before deployment only developers (including platform admins) may open this scope.
    let installed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM installations WHERE app_id=$1 AND environment='dev')",
    )
    .bind(app)
    .fetch_one(&s.pool)
    .await?;
    if !installed {
        let mut developer = viewer.clone();
        developer.browser_purpose = None;
        policy::require(s, &developer, app, "dev", AppAction::Develop).await?;
    }
    Ok(())
}

pub async fn authorize(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    if p.browser_purpose != Some(BrowserPurpose::DevPortal) || p.csrf.is_none() {
        return Err(ApiError::forbidden());
    }
    let row = sqlx::query("SELECT * FROM preview_browser_logins WHERE id=$1 AND expires_at>now() AND session_hash IS NULL")
        .bind(id).fetch_optional(&s.pool).await?.ok_or_else(ApiError::unauthorized)?;
    check_access(&s, &row, &p).await?;
    let digest = s
        .auth
        .session_hash(&headers, BrowserPurpose::DevPortal)
        .ok_or_else(ApiError::unauthorized)?;
    let code = random();
    let changed=sqlx::query("UPDATE preview_browser_logins SET session_hash=$2,development=$3,code_hash=$4,expires_at=now()+interval '60 seconds' WHERE id=$1 AND session_hash IS NULL AND expires_at>now()")
        .bind(id).bind(digest).bind(p.development).bind(hash(&code)).execute(&s.pool).await?;
    if changed.rows_affected() != 1 {
        return Err(ApiError::unauthorized());
    }
    let mut reply =
        json!({"port":row.get::<i32,_>("port"),"state":row.get::<String,_>("state"),"code":code});
    if let Some(session) = row.get::<Option<Uuid>, _>("hosted_session_id") {
        reply["callbackUrl"] = json!(format!(
            "{}/__miy/login/callback",
            crate::preview::hosted_origin(&s.auth.dev_portal_origin, session)
                .ok_or_else(|| ApiError::bad("hosted_preview_unavailable"))?
        ));
    }
    Ok(Json(reply))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    instance: Uuid,
    code: String,
    verifier: String,
}
pub async fn exchange(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(app): Path<String>,
    Json(v): Json<Exchange>,
) -> ApiResult<Json<Value>> {
    crate::connections::require_host(&s, &p, &app).await?;
    if !crate::preview::valid_nonce(&v.code) || !crate::preview::valid_nonce(&v.verifier) {
        return Err(ApiError::unauthorized());
    }
    let grant = format!("{PREFIX}{}", random());
    let changed=sqlx::query("UPDATE preview_browser_logins SET code_hash=NULL,grant_hash=$1,expires_at=now()+interval '8 hours' WHERE app_id=$2 AND instance_id=$3 AND host_user=$4 AND cli_session IS NOT DISTINCT FROM $5 AND delegation IS NOT DISTINCT FROM $6 AND code_hash=$7 AND challenge=$8 AND expires_at>clock_timestamp()")
        .bind(hash(&grant)).bind(app).bind(v.instance).bind(p.id).bind(p.cli_session_id).bind(p.delegation_id)
        .bind(hash(&v.code)).bind(crate::preview::challenge(&v.verifier)).execute(&s.pool).await?;
    if changed.rows_affected() != 1 {
        return Err(ApiError::unauthorized());
    }
    Ok(Json(json!({"grant":grant})))
}

/// This bearer is accepted exclusively on matched preview data routes. Each handler
/// checks its path app against the grant (including after streaming/body waits).
pub fn data_route(route: &str, method: &Method) -> bool {
    match route.strip_prefix("/api/v1").unwrap_or(route) {
        "/preview/apps/{app}/browser/viewer"
        | "/preview/apps/{app}/platform/directory"
        | "/preview/apps/{app}/platform/file-access/{action}" => method == Method::GET,
        "/preview/apps/{app}/connections/{target}/api/{*path}"
        | "/preview/apps/{app}/platform/files"
        | "/preview/apps/{app}/platform/files/{*path}" => true,
        _ => false,
    }
}

async fn subject(s: &State, row: &PgRow) -> ApiResult<Principal> {
    let mut p = s
        .auth
        .session_by_hash(
            s,
            BrowserPurpose::DevPortal,
            row.get("session_hash"),
            row.get("development"),
        )
        .await?;
    check_access(s, row, &p).await?;
    p.csrf = None;
    p.preview_login = Some(row.get("id"));
    Ok(p)
}

pub async fn authenticate(
    s: &State,
    token: &str,
    instance: Uuid,
    app: &str,
) -> ApiResult<Principal> {
    let row=sqlx::query("SELECT * FROM preview_browser_logins WHERE grant_hash=$1 AND instance_id=$2 AND app_id=$3 AND expires_at>now()")
        .bind(hash(token)).bind(instance).bind(app).fetch_optional(&s.pool).await?.ok_or_else(ApiError::unauthorized)?;
    subject(s, &row).await
}

pub async fn recheck(s: &State, p: &Principal, app: &str) -> ApiResult<()> {
    let id = p.preview_login.ok_or_else(ApiError::forbidden)?;
    let row=sqlx::query("SELECT * FROM preview_browser_logins WHERE id=$1 AND app_id=$2 AND grant_hash IS NOT NULL AND expires_at>now()")
        .bind(id).bind(app).fetch_optional(&s.pool).await?.ok_or_else(ApiError::unauthorized)?;
    if subject(s, &row).await?.id != p.id {
        return Err(ApiError::forbidden());
    }
    Ok(())
}

pub async fn viewer(S(s): S<State>, Extension(p): Extension<Principal>) -> ApiResult<Json<Value>> {
    let login = p.preview_login.ok_or_else(ApiError::forbidden)?;
    // A direct owner can test owner features on their own preview. Never
    // sign owner access for a switched viewer or another developer's host.
    let (name, owner): (String, bool) = sqlx::query_as(
        "SELECT u.name,COALESCE(a.owner_subject=u.id AND l.host_user=u.id AND l.delegation IS NULL,false)
         FROM users u JOIN preview_browser_logins l ON l.id=$2
         JOIN apps a ON a.id=l.app_id
         WHERE u.id=$1 AND u.enabled AND l.expires_at>clock_timestamp()"
    )
        .bind(&p.id)
        .bind(login)
        .fetch_optional(&s.pool)
        .await?
        .ok_or_else(ApiError::forbidden)?;
    let mut user = json!({"id":p.id,"name":name,"admin":false});
    if owner && p.browser_source == Some(crate::auth::BrowserSource::Direct) {
        user["appOwner"] = json!(true);
    }
    Ok(Json(user))
}
