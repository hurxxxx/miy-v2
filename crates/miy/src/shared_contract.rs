//! Index only the paths deliberately exposed by the provider. The published
//! document belongs to the immutable build, never to a periodic collector.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
#[cfg(feature = "server")]
use std::collections::BTreeMap;
use std::collections::BTreeSet;

fn referenced(value: &Value, todo: &mut BTreeSet<String>) -> Result<()> {
    match value {
        Value::Object(fields) => {
            if let Some(pointer) = fields.get("$ref") {
                let pointer = pointer.as_str().context("invalid_shared_reference")?;
                let mut parts = pointer.split('/');
                ensure!(
                    parts.next() == Some("#")
                        && parts.next() == Some("components")
                        && matches!(
                            parts.next(),
                            Some(
                                "schemas"
                                    | "parameters"
                                    | "responses"
                                    | "requestBodies"
                                    | "headers"
                                    | "examples"
                            )
                        )
                        && parts.next().is_some_and(|name| !name.is_empty()
                            && name
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)))
                        && parts.next().is_none(),
                    "shared_reference_must_name_a_local_component"
                );
                todo.insert(pointer.into());
            }
            for item in fields.values() {
                referenced(item, todo)?;
            }
        }
        Value::Array(values) => {
            for item in values {
                referenced(item, todo)?;
            }
        }
        _ => {}
    }
    Ok(())
}

// Copy precisely the component graph rooted at these operations. Keep references
// intact so recursive DTOs cannot cause unbounded expansion.
fn components(spec: &Value, selected: &Value) -> Result<Value> {
    let mut todo = BTreeSet::new();
    referenced(selected, &mut todo)?;
    let mut output = json!({});
    while let Some(key) = todo.pop_first() {
        let mut parts = key.split('/').skip(2);
        let (kind, name) = (parts.next().unwrap(), parts.next().unwrap());
        if output[kind].get(name).is_some() {
            continue;
        }
        let source = spec
            .pointer(&key[1..])
            .context("unresolved_shared_reference")?;
        output[kind][name] = source.clone();
        referenced(source, &mut todo)?;
    }
    Ok(output)
}

pub(crate) fn compile(spec: &Value) -> Result<Value> {
    let mut operations = vec![];
    let mut identifiers = BTreeSet::new();
    for (path, item) in spec["paths"].as_object().context("invalid_openapi_paths")? {
        if !path.starts_with("/shared/") && !path.starts_with("/common/") {
            continue;
        }
        let mut example = String::new();
        let mut params = BTreeSet::new();
        for segment in path.split('/').skip(1) {
            example.push('/');
            if let Some(name) = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                ensure!(
                    !name.is_empty()
                        && name
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
                        && params.insert(name),
                    "invalid_shared_path_parameter"
                );
                example.push('x');
            } else {
                example.push_str(segment);
            }
        }
        for method in [
            "get", "post", "put", "patch", "delete", "options", "head", "trace",
        ] {
            let Some(operation) = item.get(method) else {
                continue;
            };
            let verb = method.to_ascii_uppercase();
            ensure!(
                crate::shared_route::route(&example, &verb).is_some(),
                "invalid_shared_route: {verb} {path}"
            );
            let id = operation["operationId"]
                .as_str()
                .context("shared_operation_id_required")?;
            ensure!(
                !id.is_empty()
                    && identifiers.insert(id)
                    && id.len() <= 128
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)),
                "invalid_shared_operation_id"
            );
            ensure!(
                operation["responses"]
                    .as_object()
                    .is_some_and(|v| !v.is_empty()),
                "shared_responses_required"
            );
            if let Some(preview) = operation.get("x-miy-change-preview") {
                ensure!(
                    preview.is_boolean() && (method != "get" || preview == false),
                    "invalid_change_preview"
                );
            }
            let mut doc = json!({"path":path,"method":verb,"operationId":id,"responses":operation["responses"]});
            let mut parameters = vec![];
            for at in [item, operation] {
                if let Some(list) = at.get("parameters") {
                    parameters.extend(at_array(list)?.iter().cloned());
                }
            }
            doc["parameters"] = Value::Array(parameters);
            for key in [
                "summary",
                "description",
                "requestBody",
                "x-miy-change-preview",
            ] {
                if let Some(value) = operation.get(key) {
                    doc[key] = value.clone();
                }
            }
            operations.push(doc);
        }
    }
    if operations.is_empty() {
        return Ok(Value::Null);
    }
    let operations = Value::Array(operations);
    let reduced = json!({"openapi":spec["openapi"],"components":components(spec,&operations)?,"operations":operations});
    ensure!(
        serde_json::to_vec(&reduced)?.len() <= 1024 * 1024,
        "shared_contract_too_large"
    );
    Ok(reduced)
}

fn at_array(value: &Value) -> Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .context("invalid_shared_parameters")
}

#[cfg(feature = "server")]
pub(crate) fn describe(spec: &Value, id: &str) -> Option<Value> {
    let mut op = spec["operations"]
        .as_array()?
        .iter()
        .find(|item| item["operationId"] == id)?
        .clone();
    op["components"] = components(spec, &op).ok()?;
    Some(op)
}

/// What `after` changes for the callers of `before`. An operation also changes when a
/// component it reaches does. Either side is null for an app without a shared API.
#[cfg(feature = "server")]
pub(crate) fn changes(before: &Value, after: &Value) -> Result<Value> {
    // Components that differ, then the ones that refer to them. Nothing is copied per
    // operation, so a large contract stays cheap to compare.
    let mut differs = BTreeSet::new();
    let mut users: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (kind, items) in after["components"].as_object().into_iter().flatten() {
        for (name, item) in items.as_object().into_iter().flatten() {
            let pointer = format!("#/components/{kind}/{name}");
            let mut uses = BTreeSet::new();
            referenced(item, &mut uses)?;
            for used in uses {
                users.entry(used).or_default().push(pointer.clone());
            }
            if before["components"][kind].get(name) != Some(item) {
                differs.insert(pointer);
            }
        }
    }
    let mut todo: Vec<String> = differs.iter().cloned().collect();
    while let Some(pointer) = todo.pop() {
        for user in users.remove(&pointer).unwrap_or_default() {
            if differs.insert(user.clone()) {
                todo.push(user);
            }
        }
    }
    // A renamed path parameter is still the same URL.
    let key = |op: &Value| {
        let path = op["path"].as_str().unwrap_or_default().split('/');
        let path = path.map(|part| if part.starts_with('{') { "{}" } else { part });
        (path.collect::<Vec<_>>().join("/"), op["method"].to_string())
    };
    let entry = |op: &Value| json!({"method":op["method"],"path":op["path"],"operation":op["operationId"],"summary":op["summary"].as_str()});
    let mut old: BTreeMap<_, _> = before["operations"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|op| (key(op), op))
        .collect();
    let (mut added, mut changed) = (vec![], vec![]);
    for op in after["operations"].as_array().into_iter().flatten() {
        let Some(previous) = old.remove(&key(op)) else {
            added.push(entry(op));
            continue;
        };
        let mut uses = BTreeSet::new();
        referenced(op, &mut uses)?;
        if previous != op || !uses.is_disjoint(&differs) {
            changed.push(entry(op));
        }
    }
    let removed: Vec<Value> = old.into_values().map(entry).collect();
    Ok(json!({"added":added,"changed":changed,"removed":removed}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "server")]
    #[test]
    fn a_release_reports_what_its_callers_gain_lose_and_see_differently() {
        let read = |id: &str, schema: &str| {
            json!({"get":{"operationId":id,"responses":{"200":{"content":{"application/json":{
                "schema":{"$ref":format!("#/components/schemas/{schema}")}}}}}}})
        };
        let mut spec = json!({"openapi":"3.1.0","paths":{
            "/shared/v1/orders":read("listOrders","Order"),
            "/shared/v1/orders/{id}":read("readOrder","Order"),
            "/shared/v1/stock/{id}":read("readStock","Stock"),
            "/common/v1/codes":read("readCodes","Stock")},
            "components":{"schemas":{"Stock":{"type":"integer"},
                "Order":{"properties":{"line":{"$ref":"#/components/schemas/Line"}}},
                "Line":{"properties":{"order":{"$ref":"#/components/schemas/Order"}}}}}});
        let before = compile(&spec).unwrap();
        let empty = json!({"added":[],"changed":[],"removed":[]});
        assert_eq!(changes(&before, &before).unwrap(), empty);
        assert_eq!(changes(&Value::Null, &Value::Null).unwrap(), empty);
        let ids = |report: &Value, kind: &str| -> Vec<String> {
            let items = report[kind].as_array().unwrap().iter();
            items
                .map(|op| op["operation"].as_str().unwrap().to_string())
                .collect()
        };
        let mut localized = spec.clone();
        localized["paths"]["/common/v1/codes"]["get"]["summary"] = json!({"ko":"Codes"});
        let localized = compile(&localized).unwrap();
        let diff = changes(&before, &localized).unwrap();
        assert_eq!(diff["changed"][0]["operation"], "readCodes");
        assert_eq!(diff["changed"][0]["summary"], Value::Null);
        let first = changes(&Value::Null, &before).unwrap();
        assert_eq!(ids(&first, "added").len(), 4);
        assert_eq!(
            changes(&before, &Value::Null).unwrap()["removed"],
            first["added"]
        );

        // Only a nested component changes. A renamed parameter keeps its URL.
        spec["components"]["schemas"]["Line"]["properties"]["price"] = json!({"type":"number"});
        let paths = spec["paths"].as_object_mut().unwrap();
        let stock = paths.remove("/shared/v1/stock/{id}").unwrap();
        paths.insert("/shared/v1/stock/{item}".into(), stock);
        paths.remove("/common/v1/codes");
        paths.insert("/shared/v2/orders".into(), read("listOrdersV2", "Stock"));
        paths["/shared/v2/orders"]["get"]["summary"] = json!("Orders by month");
        let report = changes(&before, &compile(&spec).unwrap()).unwrap();
        assert_eq!(
            ids(&report, "changed"),
            ["listOrders", "readOrder", "readStock"]
        );
        assert_eq!(ids(&report, "removed"), ["readCodes"]);
        assert_eq!(
            report["added"],
            json!([{"method":"GET","path":"/shared/v2/orders","operation":"listOrdersV2","summary":"Orders by month"}])
        );
    }

    #[test]
    fn private_operations_and_unrelated_components_are_absent() {
        let mut original = json!({"openapi":"3.1.0","paths":{
            "/v1/internal":{"get":{"operationId":"secret"}},
            "/shared/v2/parts/{id}":{"parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"}}],
                "patch":{"operationId":"updatePart","x-miy-change-preview":true,
                "requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Input"}}}},
                "responses":{"200":{"description":"ok"},"409":{"description":"changed"}}}}},
            "components":{"schemas":{"Input":{"properties":{"child":{"$ref":"#/components/schemas/Nested"}}},
            "Nested":{"properties":{"parent":{"$ref":"#/components/schemas/Input"}}},"Secret":{"type":"string"}}}});
        let doc = compile(&original).unwrap();
        assert_eq!(
            doc["operations"][0]["responses"]["409"]["description"],
            "changed"
        );
        assert_eq!(doc["operations"][0]["parameters"][0]["name"], "id");
        assert_eq!(doc["operations"][0]["x-miy-change-preview"], true);
        assert_eq!(doc["components"]["schemas"].as_object().unwrap().len(), 2);
        assert!(!doc.to_string().to_lowercase().contains("secret"));
        original["components"]["schemas"]
            .as_object_mut()
            .unwrap()
            .remove("Nested");
        assert!(compile(&original).is_err());
        original["paths"]
            .as_object_mut()
            .unwrap()
            .remove("/shared/v2/parts/{id}");
        assert!(compile(&original).unwrap().is_null());
        original["paths"]["/common/v2/codes"] =
            json!({"post":{"operationId":"bad","responses":{"200":{}}}});
        assert!(compile(&original).is_err());
    }
}
