//! Compile the exact same business model in both the trusted builder and
//! the application. No SQL or executable code from a project runs in Core.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};

#[path = "../../../templates/rust-react/sdk/rust/src/business/generate.rs"]
pub(crate) mod generate;
#[cfg_attr(not(feature = "server"), allow(dead_code))]
#[path = "../../../templates/rust-react/sdk/rust/src/business/model.rs"]
pub mod model;
use model::Model;

pub(crate) fn read(root: &Path) -> Result<Option<Model>> {
    crate::cli_guidance::safe_target(root, model::MODEL)?;
    if !root.join(model::MODEL).is_file() {
        return Ok(None);
    }
    Ok(Some(Model::parse(&fs::read(root.join(model::MODEL))?)?))
}

fn current_bundle(root: &Path) -> Result<Option<bool>> {
    let path = root.join("miy.bundle.json");
    crate::cli_guidance::safe_target(root, "miy.bundle.json")?;
    if !path.is_file() {
        return Ok(None);
    }
    let lock: Value = serde_json::from_slice(&fs::read(path)?)?;
    Ok(Some(lock["bundleVersion"] == crate::bundle::VERSION))
}

pub fn verify(root: &Path, has_api: bool) -> Result<()> {
    let current = current_bundle(root)?;
    let Some(model) = read(root)? else {
        ensure!(
            current != Some(true),
            "business_model_missing: restore src/business.json"
        );
        return Ok(());
    };
    ensure!(
        current != Some(false),
        "business_sdk_required: upgrade the project before adding data capabilities"
    );
    for table in internal_tables(root)? {
        ensure!(
            model.internal_tables.contains(&table),
            "unclassified_table: {table}. Use a business resource or list this table in internalTables. Raw tables are never callable."
        );
    }
    // Tool recovery for an older project may precede wiring OpenAPI.
    // The source build gate independently requires the current contract.
    if !has_api && model.resources.is_empty() && model.imports.is_empty() {
        return Ok(());
    }
    ensure!(has_api, "business_requires_openapi");
    for target in [
        generate::RUST_TYPES,
        generate::WEB_TYPES,
        "docs/openapi.json",
        "migrations/.miy-business",
    ] {
        crate::cli_guidance::safe_target(root, target)?;
    }
    generate::sync(root, &model, false)?;
    let actual: Value = serde_json::from_slice(&fs::read(root.join("docs/openapi.json"))?)?;
    let mut want = json!({"paths":{}});
    generate::extend(&mut want, &model)?;
    ensure!(
        actual["x-miy-business"] == want["x-miy-business"]
            && want["paths"]
                .as_object()
                .unwrap()
                .iter()
                .all(|(k, v)| actual["paths"][k] == *v),
        "business_contract_stale: run pnpm api:generate"
    );
    Ok(())
}

/// Classify static DDL for early feedback. No raw table (including a
/// dynamically created one) ever becomes a callable operation by inference.
pub(crate) fn internal_tables(root: &Path) -> Result<std::collections::BTreeSet<String>> {
    crate::cli_guidance::safe_target(root, "migrations/.miy-business")?;
    let mut names = std::collections::BTreeSet::new();
    for item in fs::read_dir(root.join("migrations"))? {
        let item = item?;
        ensure!(item.file_type()?.is_file(), "invalid_migration_file");
        ensure!(
            item.metadata()?.len() <= 16 * 1024 * 1024,
            "migration_too_large"
        );
        let sql = fs::read_to_string(item.path())?;
        if item
            .file_name()
            .to_string_lossy()
            .ends_with("_miy_business.sql")
        {
            ensure!(sql == generate::MIGRATION, "invalid_business_migration");
            continue;
        }
        for tokens in crate::bundle::table_statements(&sql)? {
            if let Some(name) = table_name(&tokens)? {
                names.insert(name);
            }
        }
    }
    Ok(names)
}
fn table_name(tokens: &[String]) -> Result<Option<String>> {
    let mut it = tokens.iter().map(String::as_str).peekable();
    if it.next() != Some("CREATE") {
        return Ok(None);
    }
    while it
        .next_if(|v| {
            matches!(
                *v,
                "UNLOGGED" | "GLOBAL" | "LOCAL" | "TEMP" | "TEMPORARY" | "FOREIGN"
            )
        })
        .is_some()
    {}
    if it.next() != Some("TABLE") {
        return Ok(None);
    }
    if it.next_if_eq(&"IF").is_some() {
        ensure!(
            it.next() == Some("NOT") && it.next() == Some("EXISTS"),
            "invalid_table_name"
        );
    }
    let first = it.next().context("table_classification_missing")?;
    let name = if it.next_if_eq(&".").is_some() {
        it.next().context("table_classification_missing")?
    } else {
        first
    };
    Ok(Some(
        name.strip_prefix('@')
            .map(str::to_owned)
            .unwrap_or_else(|| name.to_ascii_lowercase()),
    ))
}

pub fn fingerprint(r: &model::Resource) -> String {
    crate::contract::hash(serde_json::to_vec(r).expect("business schema is JSON"))
}

pub fn inventory(spec: &Value, model: Option<Model>) -> Result<Value> {
    let mut operations = Vec::new();
    if let Some(paths) = spec["paths"].as_object() {
        for (path, methods) in paths {
            for method in [
                "get", "put", "post", "delete", "options", "head", "patch", "trace",
            ] {
                let item = &methods[method];
                let Some(id) = item["operationId"].as_str() else {
                    continue;
                };
                let summary = ["summary", "description"]
                    .into_iter()
                    .filter_map(|f| item[f].as_str())
                    .find(|s| !s.trim().is_empty());
                let managed = method == "post"
                    && item["x-miy-resource"].as_str().is_some_and(|key| {
                        model
                            .as_ref()
                            .and_then(|m| m.resources.get(key))
                            .is_some_and(|r| {
                                r.operations().iter().any(|op| {
                                    path == &format!("/resources/{key}/{op}")
                                        && id == format!("business.{key}.{op}")
                                })
                            })
                    });
                operations.push(
                    json!({"operationId":id,"method":method,"path":path,"managed":managed,
                    "hasDescription":summary.is_some()}),
                );
            }
        }
    }
    let contract = json!({"model":model,"operations":operations,"sourceHash":crate::contract::hash(serde_json::to_vec(spec)?)});
    ensure!(
        serde_json::to_vec(&contract)?.len() <= 2 * 1024 * 1024,
        "business_contract_too_large"
    );
    Ok(contract)
}

#[cfg(feature = "server")]
pub fn compile(root: &Path) -> Result<Value> {
    let spec = root.join("docs/openapi.json");
    verify(root, spec.is_file())?;
    let doc = if spec.is_file() {
        serde_json::from_slice(&fs::read(spec)?)?
    } else {
        Value::Null
    };
    let model = read(root)?;
    if let Some(m) = model.as_ref()
        && (!m.resources.is_empty() || !m.imports.is_empty())
    {
        ensure!(doc["x-miy-business"] == json!(m), "business_contract_stale");
    }
    inventory(&doc, model)
}

#[cfg(all(feature = "server", test))]
mod tests {
    use super::*;
    #[test]
    fn documentation_is_never_an_implicit_data_grant() {
        let doc = json!({"paths":{"/resources/x/get":{"post":{"operationId":"business.x.get","x-miy-resource":"x"}}}});
        let inventory = inventory(&doc, None).unwrap();
        assert_eq!(inventory["operations"][0]["managed"], false);
        assert!(inventory["model"].is_null());
    }
}

#[derive(serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CatalogQuery {
    pub query: Option<String>,
    pub provider: Option<uuid::Uuid>,
    pub resource: Option<String>,
    pub operation: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}
