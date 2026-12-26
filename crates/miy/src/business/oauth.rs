//! Personal authorization. No app keys, cookies, delegated logins or client credentials.
use super::*;
use axum::{extract::Request, middleware::Next, response::IntoResponse};

pub(super) const REST: &str = "/api/v1/business";
pub(super) const MCP: &str = "/mcp/business";
pub(super) const READ: &str = "miy.business.read";

#[derive(Clone)]
pub(super) struct Subject {
    pub user: Principal,
    pub client: String,
    pub login: Option<Login>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Login {
    sso: String,
    auth_time: i64,
    expires: i64,
}

impl Login {
    async fn check(&self, conn: &mut sqlx::PgConnection, id: &str) -> ApiResult<()> {
        if self.expires <= chrono::Utc::now().timestamp() {
            return Err(ApiError::unauthorized());
        }
        crate::session_control::check_sign_in(conn, id, Some(&self.sso), Some(self.auth_time)).await
    }
}

/// Bound into the short-lived app continuation, never into a client-visible claim.
#[derive(Clone, Serialize, Deserialize)]
pub struct Approval {
    revision: i64,
    login: Option<Login>,
}

impl Subject {
    pub fn origin(&self, revision: i64) -> crate::app_calls::Origin {
        crate::app_calls::Origin {
            kind: "business".into(),
            digest: crate::contract::hash(&self.client),
            agent: Some(Approval {
                revision,
                login: self.login.clone(),
            }),
        }
    }
}

pub(crate) async fn revalidate(
    conn: &mut sqlx::PgConnection,
    p: &Principal,
    c: &crate::app_calls::Context,
    origin: &crate::app_calls::Origin,
) -> ApiResult<()> {
    let scope = origin.agent.as_ref().ok_or_else(ApiError::unauthorized)?;
    match (&scope.login, p.cli_session_id) {
        (Some(login), None) => login.check(conn, &p.id).await?,
        (None, Some(_)) => {} // current_origin has already checked the CLI session.
        _ => return Err(ApiError::unauthorized()),
    }
    let allowed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM installations
        WHERE id=$1 AND release_id=$2 AND environment=$3 AND agent_read AND agent_revision=$4
          AND runtime_status='running' AND desired_state='running')",
    )
    .bind(c.installation_id)
    .bind(c.release_id)
    .bind(&c.environment)
    .bind(scope.revision)
    .fetch_one(&mut *conn)
    .await?;
    if !allowed {
        return Err(denied());
    }
    Ok(())
}

#[derive(Deserialize)]
struct Claims {
    typ: String,
    sub: String,
    azp: String,
    scope: String,
    iat: i64,
    exp: i64,
    auth_time: i64,
    sid: String,
    miy_channel: String,
}
fn valid(v: &str) -> bool {
    !v.is_empty() && v.len() <= 200 && !v.chars().any(|c| c.is_control() || c.is_whitespace())
}
async fn authenticate(state: &State, resource: &str, token: &str) -> ApiResult<Subject> {
    if token.starts_with("miy_access_") {
        if resource != REST {
            return Err(ApiError::unauthorized());
        }
        let user = crate::auth_sessions::principal(state, token).await?;
        crate::delegations::unrestricted(&user)?;
        if user.cli_session_id.is_none() {
            return Err(denied());
        }
        return Ok(Subject {
            user,
            client: "miy-cli".into(),
            login: None,
        });
    }
    let audience = format!("{}{resource}", state.auth.origin);
    let c: Claims = state.auth.signed(token, &[&audience]).await?;
    if c.typ != "Bearer"
        || c.miy_channel != "agent"
        || !valid(&c.sub)
        || !valid(&c.azp)
        || !valid(&c.sid)
        || c.iat > chrono::Utc::now().timestamp() + 30
        || c.auth_time > c.iat.saturating_add(30)
    {
        return Err(ApiError::unauthorized());
    }
    let secret = std::env::var(if resource == MCP {
        "MIY_BUSINESS_MCP_SECRET"
    } else {
        "MIY_BUSINESS_API_SECRET"
    })
    .ok()
    .filter(|s| !s.is_empty())
    .ok_or_else(|| ApiError::unavailable("business_oauth_not_configured"))?;
    if state.auth.introspect_as(token, &audience, &secret).await? != c.sub {
        return Err(ApiError::unauthorized());
    }
    let scopes = c
        .scope
        .split_ascii_whitespace()
        .collect::<std::collections::BTreeSet<_>>();
    if !scopes.contains(READ) || scopes.iter().any(|s| s.starts_with("miy.") && *s != READ) {
        return Err(denied());
    }
    let login = Login {
        sso: crate::session_control::key(&state.auth.issuer, &c.sid),
        auth_time: c.auth_time,
        expires: c.exp,
    };
    crate::auth_sessions::active_mcp_identity(&state.pool, &c.sub, Some(c.auth_time)).await?;
    login
        .check(&mut *state.pool.acquire().await?, &c.sub)
        .await?;
    Ok(Subject {
        user: Principal {
            id: c.sub,
            browser_source: None,
            browser_purpose: None,
            csrf: None,
            preview_login: None,
            cli_session_id: None,
            delegation_id: None,
            development: false,
            scopes: vec!["miy.read".into()],
        },
        client: c.azp,
        login: Some(login),
    })
}

pub(super) async fn guard(S(state): S<State>, mut req: Request, next: Next) -> Response {
    let resource = if req.uri().path() == MCP { MCP } else { REST };
    let headers = req.headers();
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|t| {
            !t.is_empty()
                && t.len() <= 16384
                && headers.get_all("authorization").iter().count() == 1
        });
    let result = async {
        let subject =
            authenticate(&state, resource, token.ok_or_else(ApiError::unauthorized)?).await?;
        crate::auth_sessions::limits(
            &state.pool,
            &[
                ("business_all", "*", 12000),
                ("business_subject", &subject.user.id, 600),
            ],
        )
        .await?;
        Ok::<_, ApiError>(subject)
    }
    .await;
    let mut response = match result {
        Ok(s) => {
            req.extensions_mut().insert(s);
            next.run(req).await
        }
        Err(e) => {
            let mut r = e.into_response();
            if matches!(r.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                r.headers_mut().insert("www-authenticate",format!("Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource{resource}\", scope=\"{READ}\"",state.auth.origin).parse().unwrap());
            }
            r
        }
    };
    response
        .headers_mut()
        .insert("cache-control", "no-store".parse().unwrap());
    response
}
fn metadata(s: State, resource: &str) -> Json<Value> {
    Json(
        json!({"resource":format!("{}{resource}",s.auth.origin),"authorization_servers":[s.auth.issuer],
        "scopes_supported":[READ],"bearer_methods_supported":["header"]}),
    )
}
pub(super) async fn mcp_meta(S(s): S<State>) -> Json<Value> {
    metadata(s, MCP)
}
pub(super) async fn api_meta(S(s): S<State>) -> Json<Value> {
    metadata(s, REST)
}
