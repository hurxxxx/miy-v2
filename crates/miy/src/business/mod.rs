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

fn field_key(index: usize) -> String {
    if index == 0 {
        "confirm".into()
    } else {
        format!("confirm_{:02}", index + 1)
    }
}

// Some terminal clients show only three message lines and clip long rows.
// Keep one short change in the message. For multiple fields show each pair
// beside its own explicit choice in the same form. Never apply a subset.
fn ask(header: String, changes: &[String], state: String) -> ApiResult<CallToolResponse> {
    let n = changes.len();
    let warning = "값이 잘리면 거절하세요. / Decline if any value is clipped.";
    let message = match changes {
        [] => return Err(invalid()),
        [only] => format!("{header}\n{only}"),
        _ => format!("{header}\n{n}개 모두 확인 / Review all {n}. {warning}"),
    };
    let mut properties = serde_json::Map::new();
    let mut required = Vec::with_capacity(n);
    for (i, pair) in changes.iter().enumerate() {
        let (title, description) = if n == 1 {
            ("승인 / Confirm".to_owned(), warning)
        } else {
            (format!("확인 {}/{n}", i + 1), pair.as_str())
        };
        let name = field_key(i);
        properties.insert(
            name.clone(),
            json!({
                "type":"boolean","title":title,"description":description,"default":false
            }),
        );
        required.push(name);
    }
    let schema = serde_json::from_value(
        json!({"type":"object","properties":properties,"required":required}),
    )
    .map_err(|_| invalid())?;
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

fn decision(request: &CallToolRequestParams, count: usize) -> ApiResult<bool> {
    let responses = request
        .input_responses
        .as_ref()
        .filter(|m| m.len() == 1)
        .ok_or_else(invalid)?;
    let reply = responses.get("decision").ok_or_else(invalid)?;
    match reply["action"].as_str() {
        Some("accept") => {
            let fields = reply["content"]
                .as_object()
                .filter(|m| m.len() == count && count > 0)
                .ok_or_else(invalid)?;
            let mut approved = true;
            for i in 0..count {
                approved &= fields
                    .get(&field_key(i))
                    .and_then(Value::as_bool)
                    .ok_or_else(invalid)?;
            }
            Ok(approved)
        }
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
        const PROBE: &str = "confirmation-test-v2";
        let samples = [
            r#""Revision"  "A" → "B""#.to_owned(),
            r#""State"  "Draft" → "Ready""#.to_owned(),
        ];
        return match (
            request.request_state.as_deref(),
            request.input_responses.as_ref(),
        ) {
            (None, None) => ask(
                "연결 시험 · 실제 변경 없음 / Test only · No changes\n대상 / Target  \"Example\""
                    .into(),
                &samples,
                PROBE.into(),
            ),
            (Some(PROBE), Some(_)) => Ok(CallToolResult::structured(
                json!({"confirmed":decision(&request, samples.len())?,"changed":false}),
            )
            .into()),
            _ => Err(invalid()),
        };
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
