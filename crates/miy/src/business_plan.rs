//! Read-only, offline migration inventory for a legacy app checkout.
//! Never execute the app, copy example values or infer authority from a DTO.
use crate::business_contract::{self as contract, model};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path};

#[derive(clap::Args, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Plan {
    /// A local OpenAPI component name from the inventory. Draft only scalar fields.
    #[arg(long)]
    schema: Option<String>,
    /// Resource key for the draft. No files are written.
    #[arg(long, requires = "schema")]
    resource: Option<String>,
}

fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 120
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.$-".contains(&c))
}

fn name(raw: &str) -> Option<String> {
    let mut key = String::new();
    let mut last_lower = false;
    for c in raw.chars() {
        if c.is_ascii_uppercase() && last_lower {
            key.push('_');
        }
        key.push(c.to_ascii_lowercase());
        last_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
    }
    if !model::identifier(&key)
        || matches!(
            key.as_str(),
            "id" | "revision" | "creator" | "deleted" | "created_at" | "updated_at" | "owner_id"
        )
        || [
            "password",
            "token",
            "private_key",
            "secret",
            "api_key",
            "credential",
            "passwd",
            "cookie",
            "authorization",
        ]
        .iter()
        .any(|s| key.contains(s))
    {
        None
    } else {
        Some(key)
    }
}

fn scalar(field: &Value) -> Option<&'static str> {
    if !field.is_object()
        || ["enum", "oneOf", "anyOf", "allOf", "$ref", "const"]
            .iter()
            .any(|k| field.get(k).is_some())
        || field["writeOnly"] == true
    {
        return None;
    }
    let kind = field["type"].as_str().or_else(|| {
        let parts = field["type"].as_array()?;
        (parts.len() == 2 && parts.contains(&json!("null"))).then_some(())?;
        parts.iter().find(|v| **v != "null")?.as_str()
    })?;
    match (kind, field["format"].as_str()) {
        ("integer", None | Some("int32" | "int64")) => Some("integer"),
        ("number", None | Some("float" | "double")) => Some("number"),
        ("boolean", None) => Some("boolean"),
        ("string", Some("date-time")) => Some("timestamp"),
        ("string", Some("date")) => Some("date"),
        ("string", None) => Some("text"),
        _ => None,
    }
}

fn draft(schema: &Value, resource: &str) -> Result<Value> {
    ensure!(model::identifier(resource), "invalid_resource_name");
    let props = schema["properties"]
        .as_object()
        .context("named_object_schema_required")?;
    let mut fields = json!({});
    let mut sources = json!({});
    let mut duplicates = BTreeSet::new();
    for (raw, field) in props {
        let Some(key) = name(raw) else { continue };
        let Some(kind) = scalar(field) else { continue };
        if fields.get(&key).is_some() {
            duplicates.insert(key);
            continue;
        }
        let required = schema["required"]
            .as_array()
            .is_some_and(|v| v.contains(&json!(raw)))
            && !field["type"]
                .as_array()
                .is_some_and(|v| v.contains(&json!("null")))
            && field["nullable"] != true;
        fields[&key] = json!({"title":key.replace('_'," "),"kind":kind,"required":required,
            "exposure":"local","immutable":field["readOnly"]==true});
        sources[&key] = json!(raw);
    }
    for key in duplicates {
        fields.as_object_mut().unwrap().remove(&key);
        sources.as_object_mut().unwrap().remove(&key);
    }
    let mapped = fields.as_object().unwrap().len();
    ensure!(
        (1..=96).contains(&mapped),
        "select_an_object_with_1_to_96_supported_fields"
    );
    let spec = json!({"title":resource.replace('_'," "),"description":"Draft for local review. Define the business purpose before use.",
        "read":"owner","write":"owner","readOnly":true,"fields":fields});
    // A suggested model must pass the exact compiler used at build time.
    let model = json!({"version":model::FORMAT,"resources":{(resource):spec}});
    model::Model::parse(&serde_json::to_vec(&model)?)?;
    Ok(
        json!({"model":model,"sourceFields":sources,"skippedFields":props.len()-mapped,
        "next":"Review identifiers, ownership, field limits, validation, attachments and workflow. Keep an explicit app-owned migration or adapter for existing rows. The draft has local fields only and no writes."}),
    )
}

pub fn inspect(root: &Path, args: Plan) -> Result<Value> {
    for target in ["manifest.json", "docs/openapi.json", model::MODEL] {
        crate::cli_guidance::safe_target(root, target)?;
        if root.join(target).try_exists()? {
            ensure!(
                root.join(target).metadata()?.len() <= 16 * 1024 * 1024,
                "data_plan_input_too_large"
            );
        }
    }
    ensure!(root.join("manifest.json").is_file(), "app_project_required");
    let tables = contract::internal_tables(root)?;
    let local = contract::read(root)?;
    let doc = root.join("docs/openapi.json");
    let api = if doc.is_file() {
        serde_json::from_slice(&fs::read(doc)?)?
    } else {
        Value::Null
    };
    let inventory = contract::inventory(&api, local.clone())?;
    let ops = inventory["operations"].as_array().unwrap();
    let models = &api["components"]["schemas"];
    let names = models
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, v)| safe_name(k) && v["properties"].is_object())
        .map(|(k, _)| k)
        .collect::<Vec<_>>();
    let proposed = if let Some(schema) = args.schema {
        ensure!(
            safe_name(&schema) && names.contains(&&schema),
            "unknown_schema"
        );
        let key = args.resource.as_deref().unwrap_or("records");
        ensure!(
            !local
                .as_ref()
                .is_some_and(|m| m.resources.contains_key(key)),
            "resource_exists"
        );
        draft(&models[&schema], key)?
    } else {
        ensure!(args.resource.is_none(), "schema_required");
        Value::Null
    };
    let empty = BTreeSet::new();
    let internal = local.as_ref().map(|m| &m.internal_tables).unwrap_or(&empty);
    let unclassified = tables.difference(internal).collect::<Vec<_>>();
    let report = json!({
        "hasModel":local.is_some(), "hasOpenApi":!api.is_null(),
        "resources":local.as_ref().map(|m|m.resources.keys().collect::<Vec<_>>()).unwrap_or_default(),
        "imports":local.as_ref().map(|m|m.imports.keys().collect::<Vec<_>>()).unwrap_or_default(),
        "internalTables":internal,"unclassifiedTables":unclassified,
        "operations":ops.len(),"managed":ops.iter().filter(|v|v["managed"]==true).count(),
        "missingDescriptions":ops.iter().filter(|v|v["hasDescription"]==false).count(),
        "schemas":names,"draft":proposed,"accessGranted":false,"containsBusinessData":false,"filesChanged":false,
        "next":"Read miy describe --topic business. Upgrade the bundle if needed. Choose a named schema to draft, review local tables, and verify the existing contract before planning migration."
    });
    ensure!(
        serde_json::to_vec(&report)?.len() <= 256 * 1024,
        "data_plan_too_large"
    );
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_has_no_authority_and_never_copies_examples_or_credentials() {
        let schema = json!({"required":["partNumber"],"properties":{
            "partNumber":{"type":"string","example":"PRIVATE","description":"PRIVATE"},
            "fullName":{"type":["string","null"]},"quantity":{"type":"integer"},
            "cycle":{"$ref":"#/components/schemas/Item"},"id":{"type":"string"},
            "accessToken":{"type":"string"},"password":{"type":"string"},"key":{"type":"string","format":"password"},
            "serial":{"type":"string","writeOnly":true},"isOk":{"type":"boolean"},"is_ok":{"type":"string"}
        }});
        let v = draft(&schema, "items").unwrap();
        let r = &v["model"]["resources"]["items"];
        assert_eq!(r["fields"].as_object().unwrap().len(), 3);
        assert_eq!(v["skippedFields"], 8);
        assert_eq!(v["sourceFields"]["part_number"], "partNumber");
        assert_eq!(r["fields"]["part_number"]["required"], true);
        assert!(
            r["fields"]
                .as_object()
                .unwrap()
                .values()
                .all(|f| f["exposure"] == "local")
        );
        assert_eq!(r["readOnly"], true);
        assert!(!v.to_string().contains("PRIVATE"));
        assert!(draft(&schema, "Bad Key").is_err());
    }
}
