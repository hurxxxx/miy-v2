use super::*;
use crate::app_calls;
use axum::extract::Request;
use grants::Authority;

#[derive(Clone)]
pub(super) struct Proof {
    pub principal: Principal,
    pub context: app_calls::Context,
    pub development_login: bool,
}
impl Proof {
    pub(super) async fn active(&self, pool: &PgPool) -> ApiResult<()> {
        let mut conn = pool.acquire().await?;
        app_calls::current_origin(
            &mut conn,
            self.development_login,
            &self.principal,
            &self.context,
        )
        .await
    }
}

pub async fn app_call(
    state: &State,
    p: &Principal,
    source: Option<Uuid>,
    preview: Option<String>,
    alias: String,
    path: &str,
    req: Request,
) -> ApiResult<Response> {
    // Do not fall through to the earlier arbitrary target API proxy.
    let Some(operation) = path.strip_prefix("business/") else {
        return Err(ApiError::gone("use_business_import"));
    };
    if req.method() != axum::http::Method::POST || p.delegation_id.is_some() {
        return Err(denied());
    }
    let (native_key, operation, alias) = if alias == "self" {
        let (key, op) = operation
            .split_once('/')
            .filter(|(key, _)| model::identifier(key))
            .ok_or_else(denied)?;
        (Some(key), op, format!("self.{key}"))
    } else {
        if !crate::contract::valid_id(&alias) || !model::identifier(&alias) {
            return Err(denied());
        }
        (None, operation, alias)
    };
    let upload = operation == "_upload";
    let op = if upload { "attach" } else { operation };
    if !model::identifier(op)
        || (!upload && req.uri().query().is_some())
        || (native_key.is_some() && !matches!(op, "attach" | "download"))
    {
        return Err(denied());
    }
    let (parts, body) = req.into_parts();
    let (client, authority) = match (source, preview) {
        (Some(installation), None) => {
            let c = parts
                .extensions
                .get::<app_calls::Context>()
                .ok_or_else(denied)?;
            if c.installation_id != installation
                || !c.callers.is_empty()
                || c.origin.as_ref().is_none_or(|o| o.kind != "frame")
            {
                return Err(denied());
            }
            if parts
                .headers
                .get("x-miy-release")
                .and_then(|h| h.to_str().ok())
                != Some(c.release_id.to_string().as_str())
            {
                return Err(ApiError::conflict("release_changed_reload_required"));
            }
            let inst = crate::domain::installation(state, p, installation).await?;
            let client: String =
                sqlx::query_scalar("SELECT app_instance_id::text FROM apps WHERE id=$1")
                    .bind(inst.get::<&str, _>("app_id"))
                    .fetch_one(&state.pool)
                    .await?;
            let proof = Box::new(Proof {
                principal: p.clone(),
                context: c.clone(),
                development_login: state.auth.development_login,
            });
            (
                client,
                Authority::App {
                    installation,
                    release: c.release_id,
                    env: c.environment.clone(),
                    alias,
                    proof,
                },
            )
        }
        (None, Some(app)) => {
            // The local import is a request. It can neither select a prod
            // provider nor expand a grant on the real dev app instance.
            crate::preview_auth::recheck(state, p, &app).await?;
            let client: String =
                sqlx::query_scalar("SELECT app_instance_id::text FROM apps WHERE id=$1")
                    .bind(&app)
                    .fetch_one(&state.pool)
                    .await?;
            let raw = api::header(&parts.headers, "x-miy-preview-import")?;
            if raw.len() > 4096 {
                return Err(denied());
            }
            let import: model::Import = serde_json::from_str(raw).map_err(|_| denied())?;
            if !import.operations.contains(op)
                || native_key.is_some_and(|key| key != import.resource)
            {
                return Err(denied());
            }
            (
                client,
                Authority::Preview {
                    app,
                    native: native_key.is_some(),
                    session: p.preview_login.ok_or_else(denied)?,
                    import: Box::new(import),
                    state: state.clone(),
                    p: Box::new(p.clone()),
                },
            )
        }
        _ => return Err(denied()),
    };
    let s = Subject {
        actor: p.id.clone(),
        client,
        authority,
    };
    if native_key.is_some() {
        native::ensure(state, p, &s, op).await?;
    }
    let g = grants::list(&state.pool, &s, None)
        .await?
        .into_iter()
        .find(|g| g.operations.contains(op))
        .ok_or_else(denied)?;
    if upload {
        let q = axum::extract::Query::<files::FileQuery>::try_from_uri(&parts.uri)
            .map_err(|_| ApiError::bad("invalid_business_input"))?;
        return Ok(files::upload(
            S(state.clone()),
            Extension(s),
            Path(g.id),
            q,
            Request::from_parts(parts, body),
        )
        .await?
        .into_response());
    }
    let bytes = tokio::time::timeout(
        Duration::from_secs(5),
        axum::body::to_bytes(body, 144 * 1024),
    )
    .await
    .map_err(|_| ApiError::bad("business_request_timeout"))?
    .map_err(|_| ApiError::bad("business_request_too_large"))?;
    let input =
        serde_json::from_slice(&bytes).map_err(|_| ApiError::bad("invalid_business_input"))?;
    let value = dispatch::direct(state, &s, g.id, op, input).await?;
    Ok(Json(value).into_response())
}
