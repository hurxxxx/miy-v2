//! Only the stateless OAuth MCP dispatcher may enter here. A signed phase and
//! a separate SDK route keep previews away from ordinary application writes.
use super::*;
use crate::{
    change_wire::{Agent, Change, Command, Phase, Reply},
    contract::hash,
    policy, runtime, shared_route,
};
use dispatch::Provider;

const CHANGE: &str = "invoke_change";
const STATUS: &str = "get_operation_status";

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    /// New UUID for one logical change. Reuse it and all inputs for status or retry.
    request_id: Uuid,
    /// Exact environment, provider UUID, releaseId, operation, path and query from discovery.
    target: tools::Read,
    /// Only the provider's declared application/json object. Include the expected revision.
    body: Option<serde_json::Map<String, Value>>,
}

pub(super) fn matches(name: &str) -> bool {
    matches!(name, CHANGE | STATUS)
}

pub(super) fn tools() -> [Tool; 2] {
    let mut change = tools::spec::<Input>(
        CHANGE,
        "Only for a user-requested change marked x-miy-change-preview. The server asks the user to confirm the provider's calculated changes. Do not answer on their behalf. If interrupted check status with the same arguments.",
    );
    change.annotations = Some(
        ToolAnnotations::default()
            .read_only(false)
            .destructive(true)
            .idempotent(true)
            .open_world(false),
    );
    [
        change,
        tools::spec::<Input>(
            STATUS,
            "Check the receipt for exactly the same change request and arguments without running it again. Unconfirmed does not mean failed. Never retry with a different requestId.",
        ),
    ]
}

fn body(op: &Value, input: &Input) -> ApiResult<Vec<u8>> {
    let Some(request) = op.get("requestBody") else {
        return if input.body.is_none() {
            Ok(vec![])
        } else {
            Err(invalid())
        };
    };
    let request = match request.get("$ref") {
        Some(ref_value) => op
            .pointer(
                ref_value
                    .as_str()
                    .and_then(|s| s.strip_prefix('#'))
                    .ok_or_else(invalid)?,
            )
            .ok_or_else(invalid)?,
        None => request,
    };
    if !request["content"]["application/json"].is_object() {
        return Err(invalid());
    }
    let Some(value) = &input.body else {
        return if request["required"] == true {
            Err(invalid())
        } else {
            Ok(vec![])
        };
    };
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > 64 * 1024 {
        return Err(invalid());
    }
    Ok(bytes)
}

fn input_hash(person: &Subject, installation: Uuid, input: &Input) -> String {
    // No session nonce here. A later login must still recover the same receipt.
    let mut v = json!([person.user.id, person.client, installation, input]);
    v.sort_all_objects();
    hash(v.to_string())
}

fn message(app: &str, input: &Input, change: &Change) -> (String, Vec<String>) {
    // Show all values without truncation. Preserve the distinction between an
    // absent value and a string. App data cannot insert lines or markdown links.
    fn quoted(text: &str) -> String {
        let mut result = String::new();
        for c in Value::String(text.into()).to_string().chars() {
            if matches!(c, '[' | ']' | '<' | '>' | '`' | '*' | '_' | '~' | '|') {
                result.push('\\')
            }
            result.push(c);
        }
        result
    }
    let show = |s: &Option<String>| s.as_deref().map(quoted).unwrap_or_else(|| "∅".to_string());
    let header = format!(
        "{} · {} · {}\n대상 / Target  {}",
        input.target.environment.name().to_uppercase(),
        app,
        input.target.operation,
        quoted(&change.target)
    );
    let pairs = change
        .fields
        .iter()
        .map(|field| {
            format!(
                "{}  {} → {}",
                quoted(&field.name),
                show(&field.before),
                show(&field.after)
            )
        })
        .collect();
    (header, pairs)
}

enum Form<'a> {
    Issue(&'a str, usize),
    Consume(&'a str, bool),
}

// The nonce does not authorize a request by itself. Every round trip also
// resolves the current release, permission revision, user and OAuth login.
async fn form(
    s: &State,
    person: &Subject,
    provider: &Provider,
    input: &Input,
    binding: &str,
    form: Form<'_>,
) -> ApiResult<String> {
    let row = &provider.row;
    let mut tx = policy::Write::begin(&s.pool)
        .await?
        .decide(
            &person.user,
            row.get("app_id"),
            input.target.environment.name(),
            policy::AppAction::Use,
        )
        .await?;
    let (result, event) = match form {
        Form::Issue(preview, count) => {
            // Hash the count with the nonce. Dropping a row or reducing the
            // count in a reply cannot turn a partial selection into consent.
            let state = format!("{count}.{}", crate::auth::random());
            sqlx::query("DELETE FROM agent_confirmations WHERE state_hash IN (
                SELECT state_hash FROM agent_confirmations WHERE expires_at<=clock_timestamp() LIMIT 500)")
                .execute(&mut *tx).await?;
            sqlx::query(
                "INSERT INTO agent_confirmations(state_hash,binding_hash,preview_hash,expires_at)
                VALUES ($1,$2,$3,clock_timestamp()+interval '3 minutes')",
            )
            .bind(hash(&state))
            .bind(binding)
            .bind(preview)
            .execute(&mut *tx)
            .await?;
            (state, "agent.preview")
        }
        Form::Consume(state, accepted) => {
            let value=sqlx::query_scalar::<_,String>("DELETE FROM agent_confirmations
                WHERE state_hash=$1 AND binding_hash=$2 AND expires_at>clock_timestamp() RETURNING preview_hash")
                .bind(hash(state)).bind(binding).fetch_optional(&mut *tx).await?
                .ok_or_else(||ApiError::conflict("confirmation_invalid_or_expired"))?;
            (
                value,
                if accepted {
                    "agent.confirmed"
                } else {
                    "agent.declined"
                },
            )
        }
    };
    crate::audit::record(&mut tx,&person.user.id,event,
        &json!({"provider":input.target.provider,"release":input.target.release_id,"environment":input.target.environment,
         "operation":input.target.operation,"client":person.client,"request":input.request_id}).to_string()).await?;
    tx.commit().await?;
    Ok(result)
}

async fn dispatch(
    s: &State,
    person: &Subject,
    provider: &Provider,
    command: Command,
    bytes: Vec<u8>,
) -> ApiResult<Reply> {
    let path = &provider.path;
    let method = provider.op["method"].as_str().ok_or_else(invalid)?;
    let mut request = axum::http::Request::builder().method(method).uri(path);
    if !bytes.is_empty() {
        request = request.header("content-type", "application/json")
    }
    let (parts, _) = request.body(()).map_err(|_| invalid())?.into_parts();
    let (port, token) = dispatch::signed(s, person, &provider.row, Agent::Change(command)).await?;
    let result = runtime::send_api(
        parts,
        path[1..].split('?').next().unwrap(),
        bytes.into(),
        port,
        token,
        runtime::ApiRoute::Confirmed,
    )
    .await?;
    serde_json::from_value(dispatch::output(result).await?)
        .map_err(|_| ApiError::bad_gateway("invalid_change_response"))
}

pub(super) async fn call(
    s: &State,
    person: &Subject,
    request: CallToolRequestParams,
) -> ApiResult<CallToolResponse> {
    let login = person.binding()?;
    let input: Input =
        serde_json::from_value(Value::Object(request.arguments.clone().unwrap_or_default()))
            .map_err(|_| invalid())?;
    if input.request_id.is_nil() {
        return Err(invalid());
    }
    let provider = dispatch::provider(s, person, &input.target).await?;
    let method = provider.op["method"].as_str().ok_or_else(invalid)?;
    if !provider.row.get::<bool, _>("agent_write")
        || provider.op["x-miy-change-preview"] != true
        || method == "GET"
        || shared_route::route(provider.path.split('?').next().unwrap(), method)
            != Some(shared_route::Access::Shared)
    {
        return Err(denied());
    }
    let bytes = body(&provider.op, &input)?;
    let id = provider.row.get::<Uuid, _>("id");
    let input_hash = input_hash(person, id, &input);
    let revision = provider.row.get::<i64, _>("agent_revision");
    let binding = hash(json!([input_hash, revision, login]).to_string());
    let finish = |status: &str, replayed: bool| {
        Ok(CallToolResult::structured(
            json!({"requestId":input.request_id,"status":status,"replayed":replayed}),
        )
        .into())
    };
    let phase = match (
        request.name.as_ref(),
        request.request_state.as_deref(),
        request.input_responses.as_ref(),
    ) {
        (STATUS, None, None) => Phase::Status,
        (CHANGE, None, None) => Phase::Preview,
        (CHANGE, Some(state), Some(_)) => {
            let count = state
                .split_once('.')
                .filter(|(n, nonce)| n.len() <= 2 && nonce.len() == 43)
                .and_then(|(n, _)| n.parse().ok())
                .filter(|n| (1..=12).contains(n))
                .ok_or_else(invalid)?;
            let accepted = decision(&request, count)?;
            let preview_hash = form(
                s,
                person,
                &provider,
                &input,
                &binding,
                Form::Consume(state, accepted),
            )
            .await?;
            if !accepted {
                return finish("declined", false);
            }
            Phase::Commit { preview_hash }
        }
        _ => return Err(invalid()),
    };
    let command = Command {
        operation: input.target.operation.clone(),
        request_id: input.request_id.to_string(),
        input_hash,
        phase: phase.clone(),
    };
    let reply = dispatch(s, person, &provider, command, bytes)
        .await
        .map_err(|e| {
            if matches!(phase, Phase::Commit { .. }) && e.status.is_server_error() {
                ApiError::bad_gateway("change_result_unknown_check_status")
            } else {
                e
            }
        })?;
    match (phase, reply) {
        (Phase::Preview, Reply::Preview { change }) => {
            let digest = change
                .digest()
                .ok_or_else(|| ApiError::bad_gateway("invalid_change_preview"))?;
            let (header, pairs) = message(&provider.key, &input, &change);
            let state = form(
                s,
                person,
                &provider,
                &input,
                &binding,
                Form::Issue(&digest, pairs.len()),
            )
            .await?;
            ask(header, &pairs, state)
        }
        (Phase::Status, Reply::Unconfirmed) => finish("unconfirmed", false),
        (Phase::Commit { .. }, Reply::Applied { replayed }) => finish("applied", replayed),
        (_, Reply::Applied { replayed: true }) => finish("applied", true),
        _ => Err(ApiError::bad_gateway("invalid_change_response")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changes_accept_only_declared_json_and_show_each_value() {
        let mut input:Input=serde_json::from_value(json!({
            "requestId":Uuid::new_v4(),"target":{"provider":Uuid::new_v4(),"releaseId":Uuid::new_v4(),
              "operation":"update","environment":"prod"}})).unwrap();
        let op = json!({"requestBody":{"$ref":"#/components/requestBodies/Patch"},
            "components":{"requestBodies":{"Patch":{"required":true,"content":{"application/json":{}}}}}});
        assert!(body(&op, &input).is_err());
        input.body = Some(serde_json::Map::new());
        assert_eq!(body(&op, &input).unwrap(), b"{}");
        assert!(body(&json!({}), &input).is_err());
        assert!(
            body(
                &json!({"requestBody":{"content":{"multipart/form-data":{}}}}),
                &input
            )
            .is_err()
        );
        let (header, pairs) = message(
            "provider",
            &input,
            &Change {
                target: "[link](example)".into(),
                fields: vec![crate::change_wire::Field {
                    name: "Rev".into(),
                    before: None,
                    after: Some("B".into()),
                }],
            },
        );
        assert!(header.contains("PROD · provider · update") && !header.contains("[link]"));
        let form = ask(header, &pairs, "example".into()).unwrap();
        let rendered = json!(rmcp::model::ServerResult::from(form));
        let prompt = &rendered["inputRequests"]["decision"]["params"];
        let visible = prompt["message"]
            .as_str()
            .unwrap()
            .lines()
            .take(3)
            .collect::<String>();
        assert!(visible.contains("∅ → \"B\""));
        assert_eq!(prompt["requestedSchema"]["required"], json!(["confirm"]));
    }
}
