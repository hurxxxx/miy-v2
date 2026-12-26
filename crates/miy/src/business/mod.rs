//! Personal shared API access. No data model, database connection to an app,
//! developer authority, stored app credentials, or automatic discovery work.
use crate::{
    State,
    api_error::{ApiError, ApiResult},
    auth::Principal,
    business_tools::{self as tools, Backend},
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State as S},
    http::StatusCode,
    response::Response,
    routing::{get, post},
};
use rmcp::{
    RoleServer,
    model::*,
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

mod change;
mod dispatch;
mod oauth;
use oauth::Subject;
#[cfg(test)]
pub(crate) use oauth::test_change;
pub(crate) use oauth::{Approval, revalidate};

fn denied() -> ApiError {
    ApiError::forbidden_code("business_access_denied")
}
fn invalid() -> ApiError {
    ApiError::bad("invalid_business_tool_or_input")
}

pub fn router(state: State) -> Router<State> {
    let origin = url::Url::parse(&state.auth.origin).expect("configured origin");
    let host = origin[url::Position::BeforeHost..url::Position::AfterPort].to_owned();
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts([host, "localhost:18080".into(), "127.0.0.1:18080".into()])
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
        .route_layer(axum::middleware::from_fn_with_state(state, oauth::guard))
        .route(
            "/mcp/business/oauth-metadata",
            get(oauth::authorization_meta),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp/business",
            get(oauth::mcp_meta),
        )
        .route(
            "/.well-known/oauth-protected-resource/api/v1/business",
            get(oauth::api_meta),
        )
}

async fn execute(
    S(state): S<State>,
    Extension(subject): Extension<Subject>,
    Path(name): Path<String>,
    Json(input): Json<Value>,
) -> ApiResult<Json<Value>> {
    run(&state, &subject, &name, input, false).await.map(Json)
}

async fn run(
    state: &State,
    subject: &Subject,
    name: &str,
    input: Value,
    confirmed: bool,
) -> ApiResult<Value> {
    use crate::shared_catalog::{self, Search};
    let person = &subject.user;
    match name {
        "search_capabilities" => {
            let q: tools::Search = serde_json::from_value(input).map_err(|_| invalid())?;
            shared_catalog::catalog(
                state,
                person,
                Search {
                    provider: q.provider,
                    operation: None,
                    offset: q.offset,
                    query: q.query,
                },
                q.environment.name(),
                if confirmed {
                    shared_catalog::Access::Confirmed
                } else {
                    shared_catalog::Access::Read
                },
            )
            .await
        }
        "describe_operation" => {
            let q: tools::Describe = serde_json::from_value(input).map_err(|_| invalid())?;
            let mut page = shared_catalog::catalog(
                state,
                person,
                Search {
                    provider: Some(q.provider),
                    operation: Some(q.operation),
                    offset: None,
                    query: None,
                },
                q.environment.name(),
                if confirmed {
                    shared_catalog::Access::Confirmed
                } else {
                    shared_catalog::Access::Read
                },
            )
            .await?;
            let mut item = page["items"]
                .as_array_mut()
                .and_then(Vec::pop)
                .ok_or_else(denied)?;
            item["environment"] = json!(q.environment);
            Ok(item)
        }
        "invoke_read" => {
            dispatch::read(
                state,
                subject,
                serde_json::from_value(input).map_err(|_| invalid())?,
            )
            .await
        }
        _ => Err(invalid()),
    }
}

#[derive(schemars::JsonSchema)]
struct Empty {}

fn elicitation(ctx: &RequestContext<RoleServer>) -> bool {
    ctx.protocol_version()
        .is_some_and(|p| p == ProtocolVersion::V_2026_07_28)
        && ctx
            .client_capabilities()
            .and_then(|c| c.elicitation)
            .is_some_and(|v| v.form.is_some())
}

fn principal(ctx: &RequestContext<RoleServer>) -> Option<&Subject> {
    ctx.extensions
        .get::<axum::http::request::Parts>()?
        .extensions
        .get::<Subject>()
}
fn confirmed(ctx: &RequestContext<RoleServer>) -> bool {
    elicitation(ctx) && principal(ctx).is_some_and(|s| s.write && s.login.is_some())
}

pub(crate) fn descriptors(ctx: Option<&RequestContext<RoleServer>>) -> Vec<Tool> {
    let mut all = tools::tools();
    if ctx.is_none_or(elicitation) {
        all.push(tools::spec::<Empty>("check_confirmation","Only when the user asks to test confirmation. Shows a harmless form. No app data, approvals, or privileges are changed."));
    }
    if ctx.is_none_or(confirmed) {
        all.extend(change::tools());
    }
    for tool in &mut all {
        let scopes = if change::matches(&tool.name) {
            vec![oauth::READ, oauth::WRITE]
        } else {
            vec![oauth::READ]
        };
        tool.meta.get_or_insert_with(Default::default).insert(
            "securitySchemes".into(),
            json!([{"type":"oauth2","scopes":scopes}]),
        );
    }
    all
}

fn ask(message: String, state: String) -> ApiResult<CallToolResponse> {
    let schema=serde_json::from_value(json!({"type":"object","properties":{"confirm":{"type":"boolean","title":"Confirm","description":"Select only to approve the displayed action","default":false}},"required":["confirm"]})).map_err(|_|invalid())?;
    let mut requests = InputRequests::new();
    requests.insert(
        "decision".into(),
        InputRequest::Elicitation(ElicitRequest::new(
            ElicitRequestParams::FormElicitationParams {
                meta: None,
                message,
                requested_schema: schema,
            },
        )),
    );
    Ok(InputRequiredResult::new(Some(requests), Some(state)).into())
}

fn decision(request: &CallToolRequestParams) -> ApiResult<bool> {
    let responses = request
        .input_responses
        .as_ref()
        .filter(|m| m.len() == 1)
        .ok_or_else(invalid)?;
    let reply = responses.get("decision").ok_or_else(invalid)?;
    match reply["action"].as_str() {
        Some("accept") => reply["content"]["confirm"].as_bool().ok_or_else(invalid),
        Some("decline" | "cancel") => Ok(false),
        _ => Err(invalid()),
    }
}

pub(crate) async fn call(
    s: &State,
    ctx: &RequestContext<RoleServer>,
    request: CallToolRequestParams,
) -> ApiResult<CallToolResponse> {
    let person = principal(ctx).ok_or_else(ApiError::unauthorized)?;
    if change::matches(&request.name) {
        if !confirmed(ctx) {
            return Err(denied());
        }
        return change::call(s, person, request).await;
    }
    if request.name == "check_confirmation" {
        if person.login.is_none() || !elicitation(ctx) {
            return Err(ApiError::forbidden_code("confirmation_not_supported"));
        }
        if request.arguments.as_ref().is_some_and(|m| !m.is_empty()) {
            return Err(invalid());
        }
        // A protocol diagnostic, never a proof of consent for another call.
        const PROBE: &str = "confirmation-test-v1";
        match (request.request_state.as_deref(), request.input_responses.as_ref()){
            (None,None)=>return ask("MIY 연결 시험입니다. 확인하거나 거절해 주세요. 앱과 권한은 바뀌지 않습니다. / Confirmation test. No data or permission changes.".into(),PROBE.into()),
            (Some(PROBE),Some(_))=>return Ok(CallToolResult::structured(json!({"confirmed":decision(&request)?,"changed":false})).into()),
            _=>return Err(invalid()),
        }
    }
    if request.request_state.is_some() || request.input_responses.is_some() {
        return Err(invalid());
    }
    let input = Value::Object(request.arguments.unwrap_or_default());
    Ok(
        CallToolResult::structured(run(s, person, &request.name, input, confirmed(ctx)).await?)
            .into(),
    )
}
