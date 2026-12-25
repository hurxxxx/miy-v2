use super::*;
use tokio::sync::Semaphore;
const MAX_RESPONSE: usize = 768 * 1024;
static SLOTS: Semaphore = Semaphore::const_new(32);

/// No arbitrary path, host, URL, headers, admin bits, caller credentials
/// or continuations cross the provider boundary. Sign the exact body.
pub(super) async fn send(
    pool: &PgPool,
    actor: &str,
    installation: Uuid,
    release: Uuid,
    command: Value,
) -> ApiResult<Value> {
    let _slot = tokio::time::timeout(Duration::from_secs(1), SLOTS.acquire())
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
    let row=sqlx::query("SELECT i.environment,i.runtime_port,i.runtime_secret FROM installations i
       WHERE i.id=$1 AND i.release_id=$2 AND i.runtime_status='running' AND i.desired_state='running'
       AND NOT EXISTS(SELECT FROM app_controls c WHERE c.app_id=i.app_id AND c.disabled)")
        .bind(installation).bind(release).fetch_optional(pool).await?.ok_or_else(unavailable)?;
    let port = row
        .get::<Option<i32>, _>("runtime_port")
        .filter(|port| (1..=65535).contains(port))
        .ok_or_else(unavailable)?;
    let secret = crate::auth::decrypt(
        row.get::<Option<&str>, _>("runtime_secret")
            .ok_or_else(unavailable)?,
    )
    .map_err(|_| unavailable())?;
    let body = serde_json::to_vec(&command)?;
    if body.len() > 192 * 1024 {
        return Err(ApiError::bad("business_request_too_large"));
    }
    let signed = crate::identity::sign_identity_context(
        actor,
        false,
        installation,
        release,
        &secret,
        &crate::identity::IdentityContext {
            app_owner: false,
            platform: false,
            environment: row.get("environment"),
            callers: vec![],
            effective_permissions: vec![],
            delegation_token: None,
            business: Some(hash(&body)),
            interactive: false,
            groups: None,
        },
    )?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(7))
        .connect_timeout(Duration::from_secs(1))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| unavailable())?;
    let mut response = client
        .post(format!("http://127.0.0.1:{port}/api/_miy/business"))
        .header("x-miy-identity", signed)
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .map_err(|_| unavailable())?;
    let status = response.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if bytes.len() + chunk.len() > MAX_RESPONSE {
            return Err(unavailable());
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
    match status {
        StatusCode::OK if value.is_object() => Ok(value),
        StatusCode::BAD_REQUEST => Err(ApiError::bad("invalid_business_input")),
        StatusCode::FORBIDDEN => Err(denied()),
        StatusCode::NOT_FOUND => Err(ApiError::not_found()),
        StatusCode::PRECONDITION_FAILED => Err(ApiError {
            status,
            code: "record_changed".into(),
        }),
        StatusCode::CONFLICT => Err(ApiError::conflict(match value["error"]["code"].as_str() {
            Some("request_id_reused") => "request_id_reused",
            Some("transition_not_allowed") => "transition_not_allowed",
            Some("record_in_use") => "record_in_use",
            _ => "business_conflict",
        })),
        _ => Err(unavailable()),
    }
}

fn positive(value: &Value) -> ApiResult<i64> {
    value.as_i64().filter(|n| *n > 0).ok_or_else(unavailable)
}
fn uuid(value: &Value) -> ApiResult<Uuid> {
    id(value).map_err(|_| unavailable())
}
fn record(g: &Grant, row: &Value) -> ApiResult<Value> {
    let id = uuid(&row["id"])?;
    if !g.records.is_empty() && !g.records.contains(&id) {
        return Err(denied());
    }
    let mut data = json!({});
    for (key, value) in row["data"].as_object().ok_or_else(unavailable)? {
        if !g.fields.contains(key) || !g.resource.fields.get(key).is_some_and(|f| f.accepts(value))
        {
            return Err(unavailable());
        }
        data[key] = value.clone();
    }
    Ok(json!({"id":id,"revision":positive(&row["revision"])?,"data":data}))
}
fn items(value: &Value) -> ApiResult<&Vec<Value>> {
    value["items"]
        .as_array()
        .filter(|v| v.len() <= 100)
        .ok_or_else(unavailable)
}

fn version_page(input: &Value, value: &Value, rows: Vec<Value>, key: &str) -> ApiResult<Value> {
    let limit = input["limit"].as_u64().unwrap_or(100) as usize;
    let mut previous = input["before"].as_i64();
    if rows.len() > limit {
        return Err(unavailable());
    }
    for row in &rows {
        let revision = positive(&row[key])?;
        if previous.is_some_and(|n| n <= revision) {
            return Err(unavailable());
        }
        previous = Some(revision);
    }
    let next = if value["nextBefore"].is_null() {
        None
    } else {
        let next = positive(&value["nextBefore"])?;
        if rows.len() != limit || previous != Some(next) {
            return Err(unavailable());
        }
        Some(next)
    };
    Ok(json!({"items":rows,"nextBefore":next}))
}

/// Reconstruct the entire result from the allowed shape. An app cannot
/// add hidden columns, diagnostics or unreviewed URLs to the agent result.
pub(super) fn project(
    g: &Grant,
    op: &str,
    mode: &str,
    input: &Value,
    v: Value,
) -> ApiResult<Value> {
    match op {
        "search" => {
            let rows = items(&v)?
                .iter()
                .map(|row| record(g, row))
                .collect::<ApiResult<Vec<_>>>()?;
            if rows.len() > input["limit"].as_u64().unwrap_or(30) as usize {
                return Err(unavailable());
            }
            let cursor = if v["nextCursor"].is_null() {
                None
            } else {
                let end = model::page_end(rows.last().ok_or_else(unavailable)?, input);
                if v["nextCursor"] != end {
                    return Err(unavailable());
                }
                Some(end)
            };
            Ok(json!({"items":rows,"nextCursor":cursor}))
        }
        "get" if input["id"] == v["id"] => record(g, &v),
        "history" => {
            let mut history = vec![];
            for event in items(&v)? {
                let action = event["action"]
                    .as_str()
                    .filter(|op| model::identifier(op))
                    .ok_or_else(unavailable)?;
                let time = event["at"]
                    .as_str()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .ok_or_else(unavailable)?;
                history.push(
                    json!({"revision":positive(&event["revision"])?,"action":action,"at":time}),
                );
            }
            version_page(input, &v, history, "revision")
        }
        "files" => {
            let mut versions = vec![];
            for file in items(&v)? {
                let name = file["name"]
                    .as_str()
                    .filter(|s| s.len() <= 512 && !s.chars().any(char::is_control))
                    .ok_or_else(unavailable)?;
                let digest = file["sha256"]
                    .as_str()
                    .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                    .ok_or_else(unavailable)?;
                versions.push(
                    json!({"name":name,"size":file["size"].as_u64().ok_or_else(unavailable)?,
                    "sha256":digest,"version":positive(&file["version"])?}),
                );
            }
            version_page(input, &v, versions, "version")
        }
        "download" if input["version"] == v["version"] => Ok(json!({"fileId":uuid(&v["fileId"])?,
            "version":positive(&v["version"])?,"revision":positive(&v["revision"])?})),
        _ if model::is_write(op) && input["requestId"] == v["requestId"] => {
            let request = uuid(&v["requestId"])?;
            match v["status"].as_str() {
                Some("unknown") if mode == "status" => {
                    Ok(json!({"status":"unknown","requestId":request}))
                }
                Some("prepared") if mode == "prepare" => Ok(
                    json!({"status":"prepared","requestId":request,"nextRevision":positive(&v["nextRevision"])?}),
                ),
                Some("succeeded")
                    if (op == "create" || v["id"] == input["id"])
                        && (mode == "commit" || v["replayed"] == true) =>
                {
                    let version = if op == "attach" {
                        Some(positive(&v["fileVersion"])?)
                    } else {
                        None
                    };
                    Ok(
                        json!({"status":"succeeded","requestId":request,"id":uuid(&v["id"])?,
                        "revision":positive(&v["revision"])?,"fileVersion":version,"replayed":v["replayed"].as_bool().ok_or_else(unavailable)?}),
                    )
                }
                _ => Err(unavailable()),
            }
        }
        _ => Err(unavailable()),
    }
}
