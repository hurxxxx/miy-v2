use super::*;
use crate::business_tools::{self as tools, Action, Backend};
use dispatch::Mode;
use rmcp::{
    RoleServer,
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};

pub fn public_router(state: State) -> Router<State> {
    let origin = url::Url::parse(&state.auth.origin).expect("configured origin");
    let authority = origin[url::Position::BeforeHost..url::Position::AfterPort].to_string();
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts([
            authority,
            "localhost:18080".into(),
            "127.0.0.1:18080".into(),
        ])
        .with_allowed_origins([state.auth.origin.clone()]);
    let cloned = state.clone();
    let service = StreamableHttpService::new(
        move || Ok(Backend::Http(cloned.clone())),
        LocalSessionManager::default().into(),
        config,
    );
    Router::new()
        .route_service(oauth::MCP, service)
        .route("/api/v1/business/{tool}", post(execute))
        .route("/api/v1/business/openapi.json", get(super::spec::openapi))
        .route(
            "/api/v1/business/invoke/{connection}/{operation}",
            post(direct),
        )
        .route("/api/v1/business/files/{ticket}", get(files::download))
        .route(
            "/api/v1/business/uploads/{connection}",
            axum::routing::put(files::upload),
        )
        .route_layer(axum::middleware::from_fn_with_state(state, oauth::guard))
        .route(
            "/.well-known/oauth-protected-resource/mcp/business",
            get(oauth::mcp_meta),
        )
        .route(
            "/.well-known/oauth-protected-resource/api/v1/business",
            get(oauth::api_meta),
        )
}

pub async fn tool(
    state: &State,
    ctx: &RequestContext<RoleServer>,
    name: &str,
    input: Value,
) -> ApiResult<Value> {
    let subject = ctx
        .extensions
        .get::<axum::http::request::Parts>()
        .and_then(|p| p.extensions.get::<Subject>())
        .ok_or_else(ApiError::unauthorized)?;
    run(state, subject, name, input).await
}

async fn execute(
    S(state): S<State>,
    Extension(s): Extension<Subject>,
    Path(name): Path<String>,
    Json(input): Json<Value>,
) -> ApiResult<Json<Value>> {
    run(&state, &s, &name, input).await.map(Json)
}

pub(super) async fn run(state: &State, s: &Subject, name: &str, args: Value) -> ApiResult<Value> {
    match tools::parse(name, args).ok_or_else(|| ApiError::bad("invalid_business_tool_or_input"))? {
        Action::Search(q) => {
            let term = q.query.unwrap_or_default().to_lowercase();
            let limit = q.limit.unwrap_or(30);
            let offset = q.offset.unwrap_or_default();
            if !(1..=200).contains(&limit)
                || term.len() > 320
                || offset > 1_000_000
                || q.environment
                    .as_deref()
                    .is_some_and(|e| !matches!(e, "dev" | "prod"))
            {
                return Err(ApiError::bad("invalid_business_query"));
            }
            let matched = grants::list(&state.pool, s, None)
                .await?
                .into_iter()
                .filter(|g| {
                    if q.environment.as_ref().is_some_and(|e| &g.env != e) {
                        return false;
                    }
                    let r = &g.resource;
                    let text = format!(
                        "{} {} {} {} {} {}",
                        g.name,
                        g.key,
                        r.title,
                        r.description,
                        r.aliases.join(" "),
                        g.operations.iter().cloned().collect::<Vec<_>>().join(" ")
                    )
                    .to_lowercase();
                    term.split_whitespace().all(|w| text.contains(w))
                })
                .collect::<Vec<_>>();
            let total = matched.len();
            let items=matched.into_iter().skip(offset).take(limit).map(|g|json!({
                "connectionId":g.id,"provider":g.provider,"app":g.name,"environment":g.env,"resource":g.key,"title":g.resource.title,
                "description":g.resource.description,"operations":g.operations,"contractHash":fingerprint(&g.resource)
            })).collect::<Vec<_>>();
            let next = offset + items.len();
            Ok(json!({"items":items,"total":total,"nextOffset":(next<total).then_some(next)}))
        }
        Action::Describe(q) => grants::for_operation(&state.pool, s, q.connection_id, &q.operation)
            .await?
            .describe(&q.operation),
        Action::Read(op, q) => {
            dispatch::invoke(
                state,
                s,
                q.connection_id,
                op,
                Mode::Read,
                Value::Object(q.input),
            )
            .await
        }
        Action::Prepare(q) => {
            dispatch::invoke(
                state,
                s,
                q.connection_id,
                &q.operation,
                Mode::Prepare,
                Value::Object(q.input),
            )
            .await
        }
        Action::Commit(q) => {
            dispatch::invoke(
                state,
                s,
                q.connection_id,
                &q.operation,
                Mode::Commit(q.change_id),
                Value::Object(q.input),
            )
            .await
        }
        Action::Status(q) => {
            dispatch::invoke(
                state,
                s,
                q.connection_id,
                &q.operation,
                Mode::Status,
                Value::Object(q.input),
            )
            .await
        }
    }
}

pub(super) fn header<'a>(h: &'a HeaderMap, name: &str) -> ApiResult<&'a str> {
    h.get(name)
        .and_then(|v| v.to_str().ok())
        .filter(|_| h.get_all(name).iter().count() == 1)
        .ok_or_else(|| ApiError::bad("business_precondition_required"))
}
pub(super) fn revision(h: &HeaderMap) -> ApiResult<i64> {
    header(h, "if-match")?
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| ApiError::bad("business_precondition_required"))
}
fn preconditions(h: &HeaderMap, op: &str, input: &mut Value) -> ApiResult<()> {
    let data = input
        .as_object_mut()
        .ok_or_else(|| ApiError::bad("invalid_business_input"))?;
    if model::is_write(op) {
        let request = Uuid::parse_str(header(h, "idempotency-key")?)
            .map_err(|_| ApiError::bad("invalid_request_id"))?;
        if data.insert("requestId".into(), json!(request)).is_some() {
            return Err(ApiError::bad("duplicate_business_precondition"));
        }
        if op != "create"
            && data
                .insert("revision".into(), json!(revision(h)?))
                .is_some()
        {
            return Err(ApiError::bad("duplicate_business_precondition"));
        }
    }
    Ok(())
}
async fn direct(
    S(state): S<State>,
    Extension(s): Extension<Subject>,
    Path((connection, op)): Path<(Uuid, String)>,
    h: HeaderMap,
    Json(mut input): Json<Value>,
) -> ApiResult<Response> {
    if model::is_write(&op) && s.channel() != Channel::Service {
        return Err(ApiError::forbidden_code("prepare_change_required"));
    }
    preconditions(&h, &op, &mut input)?;
    let v = dispatch::direct(&state, &s, connection, &op, input).await?;
    let revision = v["revision"].as_i64();
    let mut response = Json(v).into_response();
    if let Some(n) = revision {
        response
            .headers_mut()
            .insert("etag", format!("\"{n}\"").parse().unwrap());
    }
    Ok(response)
}
