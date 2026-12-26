//! Resolve immutable operation IDs to the provider's actual OpenAPI paths.
//! Neither an app URL, credentials, headers nor arbitrary query names are inputs.
use super::*;
use crate::{business_tools::Read, shared_route};
use serde_json::Map;
use std::collections::BTreeSet;

fn invalid() -> ApiError {
    ApiError::bad("invalid_business_parameters")
}

fn scalar(value: &Value) -> ApiResult<String> {
    match value {
        Value::String(s) if s.len() <= 4096 && !s.chars().any(char::is_control) => Ok(s.clone()),
        Value::Bool(_) | Value::Number(_) => Ok(value.to_string()),
        _ => Err(invalid()),
    }
}

pub(super) fn path_for(
    op: &Value,
    path: &Map<String, Value>,
    query: &Map<String, Value>,
) -> ApiResult<String> {
    let raw = op["path"].as_str().ok_or_else(invalid)?;
    let method = op["method"].as_str().ok_or_else(invalid)?;
    let mut used = BTreeSet::new();
    let mut path_out = String::new();
    for part in raw.strip_prefix('/').ok_or_else(invalid)?.split('/') {
        path_out.push('/');
        if let Some(name) = part.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
            let v = scalar(path.get(name).ok_or_else(invalid)?)?;
            if v.contains('/') || !used.insert(name) {
                return Err(invalid());
            }
            path_out.push_str(&v);
        } else {
            path_out.push_str(part);
        }
    }
    if path.len() != used.len() || shared_route::route(&path_out, method).is_none() {
        return Err(invalid());
    }
    let mut names = BTreeSet::new();
    for item in op["parameters"].as_array().ok_or_else(invalid)? {
        let param = if let Some(pointer) = item["$ref"].as_str() {
            op.pointer(pointer.strip_prefix('#').ok_or_else(invalid)?)
                .ok_or_else(invalid)?
        } else {
            item
        };
        let name = param["name"].as_str().ok_or_else(invalid)?;
        match param["in"].as_str() {
            Some("path") if used.contains(name) => {}
            Some("query") => {
                if param["required"] == true && !query.contains_key(name) {
                    return Err(invalid());
                }
                names.insert(name);
            }
            Some("cookie" | "header") if param["required"] != true => {}
            _ => return Err(invalid()),
        }
    }
    if !query.is_empty() {
        let mut encoded = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in query {
            if !names.contains(k.as_str()) {
                return Err(invalid());
            }
            encoded.append_pair(k, &scalar(v)?);
        }
        path_out.push('?');
        path_out.push_str(&encoded.finish());
    }
    if path_out.len() > 8192 {
        return Err(invalid());
    }
    Ok(path_out)
}

// A dynamic parameter must never select a more specific operation with
// different semantics. Fail closed for overlapping paths, including old specs.
fn unique_operation(spec: &Value, op: &Value, path: &str) -> bool {
    let path = path.split('?').next().unwrap_or_default();
    let Some(ops) = spec["operations"].as_array() else {
        return false;
    };
    let mut found = 0;
    for other in ops {
        if other["operationId"] == op["operationId"] {
            found += 1;
            continue;
        }
        if op["method"] != other["method"] {
            continue;
        }
        let Some(pattern) = other["path"].as_str() else {
            return false;
        };
        if pattern.split('/').count() != path.split('/').count() {
            continue;
        }
        if pattern
            .split('/')
            .zip(path.split('/'))
            .all(|(p, v)| p == v || p.starts_with('{'))
        {
            // The selected literal path wins over a parameter at the same position.
            let selected = op["path"].as_str().unwrap_or_default();
            if selected
                .split('/')
                .zip(pattern.split('/'))
                .any(|(a, b)| a.starts_with('{') && !b.starts_with('{'))
            {
                return false;
            }
            if selected
                .split('/')
                .zip(pattern.split('/'))
                .all(|(a, b)| a == b || a.starts_with('{') && b.starts_with('{'))
            {
                return false;
            }
        }
    }
    found == 1
}

pub(super) struct Provider {
    pub row: sqlx::postgres::PgRow,
    pub key: String,
    pub op: Value,
    pub path: String,
}

pub(super) async fn provider(s: &State, subject: &Subject, input: &Read) -> ApiResult<Provider> {
    let found:Option<(Uuid,Uuid,Value,String)>=sqlx::query_as("SELECT i.id,i.release_id,r.shared_api,a.app_key
        FROM apps a JOIN installations i ON i.app_id=a.id JOIN releases r ON i.release_id=r.id AND r.app_id=a.id
        WHERE a.app_instance_id=$1 AND i.environment=$2 AND i.agent_read AND r.shared_api IS NOT NULL
        AND NOT EXISTS(SELECT FROM app_controls WHERE app_id=a.id AND disabled)")
        .bind(input.provider).bind(input.environment.name()).fetch_optional(&s.pool).await?;
    let (id, release, spec, key) = found.ok_or_else(denied)?;
    let row = crate::domain::installation(s, &subject.user, id).await?;
    if !row.get::<bool, _>("agent_read") {
        return Err(denied());
    }
    if release != input.release_id || row.get::<Uuid, _>("release_id") != release {
        return Err(ApiError::conflict("business_release_changed"));
    }
    let op = crate::shared_contract::describe(&spec, &input.operation).ok_or_else(denied)?;
    let path = path_for(&op, &input.path, &input.query)?;
    if !unique_operation(&spec, &op, &path) {
        return Err(invalid());
    }
    Ok(Provider { row, op, path, key })
}

pub(super) async fn read(s: &State, subject: &Subject, input: Read) -> ApiResult<Value> {
    let Provider { row, op, path, .. } = provider(s, subject, &input).await?;
    if op["method"] != "GET" || op.get("requestBody").is_some() {
        return Err(denied());
    }
    let (port, token) = signed(s, subject, &row, crate::change_wire::Agent::Read).await?;
    let id = row.get::<Uuid, _>("id");
    let release = input.release_id;
    let person = &subject.user;
    let (parts, _) = axum::http::Request::get(&path)
        .body(())
        .map_err(|_| invalid())?
        .into_parts();
    crate::audit::record(&mut *s.pool.acquire().await?,&person.id,"agent.read",
      &json!({"provider":input.provider,"installation":id,"release":release,"operation":input.operation,"client":subject.client}).to_string()).await?;
    let result = crate::runtime::send_api(
        parts,
        path[1..].split('?').next().unwrap(),
        Default::default(),
        port,
        token,
        crate::runtime::ApiRoute::Shared,
    )
    .await?;
    let payload = output(result).await?;
    Ok(
        json!({"provider":input.provider,"environment":input.environment,"operation":input.operation,"releaseId":release,"data":payload}),
    )
}

pub(super) async fn signed(
    s: &State,
    subject: &Subject,
    row: &sqlx::postgres::PgRow,
    agent: crate::change_wire::Agent,
) -> ApiResult<(i32, String)> {
    let id = row.get::<Uuid, _>("id");
    let release = row.get::<Uuid, _>("release_id");
    let person = &subject.user;
    let groups = crate::platform_calls::signed_groups(s, &person.id, id, release)
        .await
        .map_err(|_| ApiError::unavailable("directory_unavailable"))?;
    let origin = subject.origin(row.get("agent_revision"));
    let issue = !matches!(&agent,crate::change_wire::Agent::Change(cmd) if matches!(cmd.phase,crate::change_wire::Phase::Status));
    let mut actor = crate::app_calls::identity(s, person, row, None, Some(&origin), issue).await?;
    // A read on behalf of the user uses the signed ACL group snapshot. Only the
    // scoped one-hop continuation is issued. It cannot call platform services.
    actor.platform = matches!(agent, crate::change_wire::Agent::Read);
    actor.agent = Some(agent);
    actor.groups = groups;
    crate::connections::sign_shared(row, &person.id, &actor)
}

pub(super) async fn output(response: Response) -> ApiResult<Value> {
    match response.status() {
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => return Err(invalid()),
        StatusCode::NOT_FOUND => return Err(ApiError::not_found()),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(denied()),
        StatusCode::CONFLICT | StatusCode::PRECONDITION_FAILED => {
            return Err(ApiError::conflict("business_conflict"));
        }
        StatusCode::NO_CONTENT => return Ok(Value::Null),
        s if !s.is_success() => return Err(ApiError::bad_gateway("business_provider_failed")),
        _ => {}
    }
    let bad = || ApiError::bad_gateway("invalid_business_response");
    if !response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
    {
        return Err(bad());
    }
    let body = axum::body::to_bytes(response.into_body(), 768 * 1024)
        .await
        .map_err(|_| bad())?;
    serde_json::from_slice(&body).map_err(|_| bad())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parameter_cannot_select_a_different_operation() {
        let dynamic = json!({"operationId":"byId","method":"GET","path":"/shared/v3/a/{id}"});
        let fixed = json!({"operationId":"current","method":"GET","path":"/shared/v3/a/current"});
        let spec = json!({"operations":[dynamic,fixed]});
        assert!(unique_operation(&spec, &dynamic, "/shared/v3/a/AX-7"));
        assert!(unique_operation(&spec, &fixed, "/shared/v3/a/current"));
        assert!(!unique_operation(
            &spec,
            &dynamic,
            "/shared/v3/a/current?q=abc"
        ));
        assert!(!unique_operation(
            &json!({"operations":[dynamic,dynamic]}),
            &dynamic,
            "/shared/v3/a/AX-7"
        ));
    }
    #[test]
    fn only_named_scalar_arguments_can_enter_a_versioned_operation() {
        let operation = json!({"path":"/shared/v2/parts/{id}","method":"GET",
           "parameters":[{"in":"path","name":"id"},{"$ref":"#/components/parameters/Search"}],
           "components":{"parameters":{"Search":{"in":"query","name":"q","required":true}}}});
        let path = |id: &str, q: Value| {
            path_for(
                &operation,
                json!({"id":id}).as_object().unwrap(),
                q.as_object().unwrap(),
            )
        };
        assert_eq!(
            path("AX-7", json!({"q":"A & B"})).unwrap(),
            "/shared/v2/parts/AX-7?q=A+%26+B"
        );
        for bad in [
            "../x",
            "..",
            "/",
            "a/b",
            "%2e%2e",
            "%252e%252e",
            "x?a=b",
            "a#b",
            "",
        ] {
            assert!(path(bad, json!({"q":"ok"})).is_err());
        }
        for bad in [
            json!({}),
            json!({"q":null}),
            json!({"q":[]}),
            json!({"q":"x","extra":1}),
        ] {
            assert!(path("A", bad).is_err());
        }
    }
}
