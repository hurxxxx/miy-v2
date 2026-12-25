//! A live, actor-specific description. Never cache this across users.
//! The dispatcher repeats the exact checks when the client invokes it.
use super::*;
use crate::business_tools as tools;
use axum::extract::Query;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Filter {
    connection_id: Option<Uuid>,
}

fn header(name: &str, schema: Value) -> Value {
    json!({"in":"header","name":name,"required":true,"schema":schema})
}
fn preconditions(create: bool) -> Vec<Value> {
    let mut headers = vec![header(
        "Idempotency-Key",
        json!({"type":"string","format":"uuid"}),
    )];
    if !create {
        headers.push(header(
            "If-Match",
            json!({"type":"string","pattern":r#"^"[1-9][0-9]*"$"#}),
        ));
    }
    headers
}
fn operation(g: &Grant, op: &str) -> Value {
    let mut input = g.resource.schema(op, &g.fields);
    let mut headers = vec![];
    if model::is_write(op) {
        for field in ["requestId", "revision"] {
            input["properties"].as_object_mut().unwrap().remove(field);
            input["required"]
                .as_array_mut()
                .unwrap()
                .retain(|key| key != field);
        }
        headers = preconditions(op == "create");
    }
    let output = g.resource.output(op, &g.fields);
    let mut success = json!({"description":"Approved projection","content":{"application/json":{"schema":output}}});
    if matches!(op, "get") || model::is_write(op) {
        success["headers"] =
            json!({"ETag":{"description":"Quoted record revision","schema":{"type":"string"}}});
    }
    json!({"post":{"operationId":format!("invoke_{}_{}_{}",g.key,op,g.id.simple()),
        "summary":g.resource.summary(op),"description":g.resource.description,"x-miy-environment":g.env,"x-miy-provider":g.provider,
        "x-miy-contract-hash":fingerprint(&g.resource),"x-miy-record-restricted":!g.records.is_empty(),
        "parameters":headers,"requestBody":{"required":true,"content":{"application/json":{"schema":input}}},
        "responses":{"200":success,"400":{"description":"Invalid input or precondition"},
            "401":{"description":"Authentication required"},"403":{"description":"Denied"},
            "404":{"description":"Record unavailable"},"409":{"description":"Change conflict"},
            "412":{"description":"Refresh revision"},"503":{"description":"Provider unavailable. Check the original request status."}}}})
}

fn upload() -> Value {
    let mut params = preconditions(false);
    let digest = json!({"type":"string","pattern":"^[a-f0-9]{64}$"});
    let id = json!({"type":"string","format":"uuid"});
    let size = json!({"type":"integer","minimum":0,"maximum":crate::storage_contract::MAX_LARGE_FILE_BYTES});
    params.extend([
        header("X-Content-SHA256", digest.clone()),
        header("Content-Length", size.clone()),
        json!({"in":"query","name":"recordId","required":true,"schema":id}),
        json!({"in":"query","name":"name","required":true,"schema":{"type":"string"}}),
    ]);
    json!({"put":{"operationId":"stage_file",
        "description":"Stage bytes against the current record revision. Use the returned fileId for a separately authorized attach change.",
        "parameters":params,"requestBody":{"required":true,"content":{"application/octet-stream":{"schema":{"type":"string","format":"binary"}}}},
        "responses":{"200":{"description":"Staged file","content":{"application/json":{"schema":{"type":"object",
            "required":["fileId","size","name","sha256"],"properties":{"fileId":id,"size":size,"name":{"type":"string"},"sha256":digest,
            "operation":{"const":"attach"},"next":{"const":"prepare_change"}}}}}},
            "403":{"description":"Denied"},"409":{"description":"Conflict"},"412":{"description":"Refresh revision"}}}})
}
fn download() -> Value {
    let data = json!({"application/octet-stream":{"schema":{"type":"string","format":"binary"}}});
    json!({"get":{"operationId":"download_file","description":"Redeem an unexpired authenticatedPath with the original identity.",
        "parameters":[{"in":"path","name":"ticket","required":true,"schema":{"type":"string","format":"uuid"}},
          {"in":"header","name":"Range","schema":{"type":"string"}},{"in":"header","name":"If-Range","schema":{"type":"string"}}],
        "responses":{"200":{"description":"Complete file","content":data},"206":{"description":"Single byte range","content":data},
            "403":{"description":"Expired or denied"},"416":{"description":"Unsatisfiable range"}}}})
}

pub(super) async fn openapi(
    S(state): S<State>,
    Extension(s): Extension<Subject>,
    Query(filter): Query<Filter>,
) -> ApiResult<Json<Value>> {
    let grants = grants::list(&state.pool, &s, filter.connection_id).await?;
    if filter.connection_id.is_some() && grants.is_empty() {
        return Err(denied());
    }
    let mut doc = json!({"openapi":"3.1.0","info":{"title":"Business API","version":"1.0.0"},
        "servers":[{"url":format!("{}{}",state.auth.origin,oauth::REST)}],"paths":{},
        "x-miy-resource-metadata":format!("{}/.well-known/oauth-protected-resource{}",state.auth.origin,oauth::REST),
        "security":[{"business":[]}],"components":{"securitySchemes":{"business":{"type":"http","scheme":"bearer"}}}});
    for tool in tools::tools() {
        doc["paths"][format!("/{}", tool.name)] = json!({"post":{"operationId":tool.name,"description":tool.description,
            "requestBody":{"required":true,"content":{"application/json":{"schema":&*tool.input_schema}}},
            "responses":{"200":{"description":"Scoped business result","content":{"application/json":{"schema":{"type":"object"}}}}}}});
    }
    // Offer a bounded alternative when many capabilities are installed.
    if grants.len() > 250 {
        return Err(ApiError::bad("specify_business_connection_id"));
    }
    let mut bytes = 0;
    for g in grants {
        for op in &g.operations {
            if op == "download" {
                doc["paths"]["/files/{ticket}"] = download();
            } else if op == "attach" {
                let mut stage = upload();
                stage["put"]["operationId"] = json!(format!("stage_file_{}", g.id.simple()));
                doc["paths"][format!("/uploads/{}", g.id)] = stage;
            }
            if !model::is_write(op) || s.channel() == Channel::Service {
                let description = operation(&g, op);
                bytes += serde_json::to_vec(&description)?.len();
                if bytes > 8 * 1024 * 1024 {
                    return Err(ApiError::bad("specify_business_connection_id"));
                }
                doc["paths"][format!("/invoke/{}/{op}", g.id)] = description;
            }
        }
    }
    Ok(Json(doc))
}
