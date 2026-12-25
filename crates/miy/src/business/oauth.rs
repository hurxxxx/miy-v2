use super::*;
use axum::{extract::Request, middleware::Next};
use grants::Authority;
pub(super) const REST: &str = "/api/v1/business";
pub(super) const MCP: &str = "/mcp/business";
const READ: &str = "miy.business.read";
const WRITE: &str = "miy.business.write";
const FILES: &str = "miy.business.files";

// Only HTTP clients use OAuth. A stdio tool cannot request OAuth or
// transfer a user's credentials to its parent process.
pub(crate) fn tool_scopes(name: &str) -> &'static [&'static str] {
    match name {
        "prepare_change" | "commit_change" | "get_operation_status" => &[READ, WRITE],
        "get_file_link" => &[READ, FILES],
        _ => &[READ],
    }
}

pub(super) fn insufficient(op: &str) -> ApiError {
    ApiError::forbidden_code(match op {
        "download" => "business_file_scope_required",
        "attach" => "business_attachment_scope_required",
        _ => "business_write_scope_required",
    })
}

/// Never ask for OAuth consent to override an app, administrator or user
/// denial. Only an otherwise approved operation can produce these codes.
pub(crate) fn tool_challenge(origin: &str, code: &str) -> Option<String> {
    let scopes = match code {
        "business_file_scope_required" => tool_scopes("get_file_link"),
        "business_write_scope_required" => tool_scopes("commit_change"),
        "business_attachment_scope_required" => &[READ, WRITE, FILES],
        _ => return None,
    };
    Some(format!(
        r#"Bearer resource_metadata="{origin}/.well-known/oauth-protected-resource{MCP}", error="insufficient_scope", scope="{}""#,
        scopes.join(" ")
    ))
}

#[derive(Deserialize)]
struct Claims {
    typ: String,
    sub: String,
    azp: String,
    scope: String,
    iat: i64,
    auth_time: Option<i64>,
    sid: Option<String>,
    miy_channel: String,
}
fn valid(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 200
        && !value.chars().any(|c| c.is_control() || c.is_whitespace())
}
async fn authenticate(state: &State, r: &str, token: &str) -> ApiResult<Subject> {
    if token.starts_with("miy_access_") {
        // The local adapter is deliberately opt-in per session in Settings.
        let p = crate::auth_sessions::principal(state, token).await?;
        crate::delegations::unrestricted(&p)?;
        return Ok(Subject {
            actor: p.id,
            client: "miy-cli".into(),
            authority: Authority::Local(p.cli_session_id.ok_or_else(denied)?),
        });
    }
    let audience = format!("{}{r}", state.auth.origin);
    let c: Claims = state.auth.signed(token, &[&audience]).await?;
    if c.typ != "Bearer"
        || !valid(&c.azp)
        || !valid(&c.sub)
        || c.iat > chrono::Utc::now().timestamp() + 30
    {
        return Err(ApiError::unauthorized());
    }
    let secret = std::env::var(if r == MCP {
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
    let scopes = c.scope.split_ascii_whitespace().collect::<BTreeSet<_>>();
    if !scopes.contains(READ) || scopes.contains("miy.dev") || scopes.contains("miy.read") {
        return Err(denied());
    }
    let write = scopes.contains(WRITE);
    let files = scopes.contains(FILES);
    let (actor, authority) = match c.miy_channel.as_str() {
        "agent" => {
            let auth_time = c
                .auth_time
                .filter(|t| *t > 0 && *t <= c.iat + 30)
                .ok_or_else(ApiError::unauthorized)?;
            let sid = c
                .sid
                .as_deref()
                .filter(|s| valid(s))
                .ok_or_else(ApiError::unauthorized)?;
            let sso = crate::session_control::key(&state.auth.issuer, sid);
            (
                c.sub,
                Authority::Agent {
                    auth_time,
                    sso,
                    write,
                    files,
                },
            )
        }
        "service" if r == REST => {
            // Signed, dedicated client-credentials client, additionally pinned
            // by subject and azp in each approval. Never construct a user.
            (
                format!("service:{}", c.sub),
                Authority::Service {
                    subject: c.sub,
                    write,
                    files,
                },
            )
        }
        _ => return Err(denied()),
    };
    Ok(Subject {
        actor,
        client: c.azp,
        authority,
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
        let s = authenticate(&state, resource, token.ok_or_else(ApiError::unauthorized)?).await?;
        s.active(&state.pool).await?;
        crate::auth_sessions::limits(
            &state.pool,
            &[
                ("business_all", "*", 12000),
                ("business_subject", &s.actor, 600),
            ],
        )
        .await?;
        Ok::<Subject, ApiError>(s)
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
fn metadata(s: State, path: &str) -> Json<Value> {
    Json(
        json!({"resource":format!("{}{path}",s.auth.origin),"authorization_servers":[s.auth.issuer],
        "scopes_supported":[READ,WRITE,FILES],"bearer_methods_supported":["header"]}),
    )
}
pub(super) async fn mcp_meta(S(s): S<State>) -> Json<Value> {
    metadata(s, MCP)
}
pub(super) async fn api_meta(S(s): S<State>) -> Json<Value> {
    metadata(s, REST)
}
