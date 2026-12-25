//! One source for provider routes, OpenAPI and generated domain types.
use super::model::*;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub const MIGRATION: &str = include_str!("schema.sql");
pub const RUST_TYPES: &str = "src/business_types.rs";
pub const WEB_TYPES: &str = "web/src/business.generated.ts";

fn type_name(name: &str) -> String {
    name.split('_')
        .filter(|s| !s.is_empty())
        .map(|s| s[..1].to_ascii_uppercase() + &s[1..])
        .collect()
}
pub fn generated(model: &Model) -> Result<(String, String)> {
    let heading = "// Generated from src/business.json by pnpm api:generate.\n";
    let mut rs = String::from(heading);
    let mut ts = String::from(heading);
    let mut names = std::collections::BTreeSet::new();
    for (name, r) in &model.resources {
        let ty = format!("{}Fields", type_name(name));
        ensure!(
            names.insert(ty.clone()),
            "duplicate_generated_business_type"
        );
        rs.push_str(&format!(
            "#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]\npub struct {ty} {{\n"
        ));
        ts.push_str(&format!("export type {ty} = {{\n"));
        for (key, f) in &r.fields {
            let (rust, web) = match f.kind {
                Kind::Integer => ("i64", "number"),
                Kind::Number => ("f64", "number"),
                Kind::Boolean => ("bool", "boolean"),
                _ => ("String", "string"),
            };
            let web = if f.choices.is_empty() {
                web.to_string()
            } else {
                f.choices
                    .iter()
                    .map(|x| json!(x).to_string())
                    .collect::<Vec<_>>()
                    .join(" | ")
            };
            let rt = if f.required || f.initial.is_some() {
                rust.to_string()
            } else {
                format!("Option<{rust}>")
            };
            let optional = if f.required || f.initial.is_some() {
                ""
            } else {
                "?"
            };
            rs.push_str(&format!("    pub r#{key}: {rt},\n"));
            ts.push_str(&format!("  {key}{optional}: {web};\n"));
        }
        ts.push_str("};\n");
        rs.push_str("}\n");
    }
    if !model.imports.is_empty() {
        ts.push_str(r#"import type { AppRuntime } from "@miy/sdk";
type RecordView<T> = { id: string; revision: number; data: T };
type RecordPage<T> = { items: RecordView<T>[]; nextCursor: string | null };
type Query<T> = { query?: string; filter?: T; sort?: Extract<keyof T, string> | "id"; descending?: boolean; cursor?: string; limit?: number };
type Identity = { id: string };
type Change = Identity & { revision: number; requestId: string };
type Receipt = Change & { status: "succeeded"; replayed: boolean; fileVersion?: number | null };
type VersionQuery = Identity & { before?: number; limit?: number };
type History = { nextBefore: number | null; items: { action: string; revision: number; at: string }[] };
type Versions = { nextBefore: number | null; items: { version: number; name: string; size: number; sha256: string }[] };
type Download = { url: string; authenticatedPath: string; version: number; expiresAt: string; requiresAuthentication: true };
"#);
        let mut pins = model.imports.clone();
        for dep in pins.values_mut() {
            dep.projection.clear();
        }
        ts.push_str("export const businessImports = ");
        ts.push_str(&serde_json::to_string_pretty(&pins)?);
        ts.push_str(" as const;\n");
        rs.push_str("use miy_app_sdk::business::dto as wire;\n");
        for (alias, import) in &model.imports {
            let base = format!("Imported{}", type_name(alias));
            rs.push_str(&format!(
                "pub const {}: &str = \"{}\";\n",
                alias.to_uppercase(),
                alias
            ));
            for (suffix, operation) in [
                ("Row", "get"),
                ("Filter", "search"),
                ("New", "create"),
                ("Patch", "update"),
            ] {
                if suffix != "Row" && !import.operations.contains(operation) {
                    continue;
                }
                let name = format!("{base}{suffix}");
                ensure!(
                    names.insert(name.clone()),
                    "duplicate_generated_business_type"
                );
                rs.push_str(&format!("#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]\npub struct {name} {{\n"));
                ts.push_str(&format!("export type {name} = {{\n"));
                for (key, f) in &import.projection {
                    if !match operation {
                        "search" => f.searchable,
                        "create" => f.create,
                        "update" => f.update,
                        _ => true,
                    } {
                        continue;
                    }
                    let required = operation == "create" && f.required;
                    let (rust, web) = match f.kind {
                        Kind::Integer => ("i64", "number"),
                        Kind::Number => ("f64", "number"),
                        Kind::Boolean => ("bool", "boolean"),
                        Kind::Reference => ("uuid::Uuid", "string"),
                        _ => ("String", "string"),
                    };
                    let choices = if f.choices.is_empty() {
                        web.to_owned()
                    } else {
                        f.choices
                            .iter()
                            .map(|s| json!(s).to_string())
                            .collect::<Vec<_>>()
                            .join(" | ")
                    };
                    if required {
                        rs.push_str(&format!("    pub r#{key}: {rust},\n"));
                        ts.push_str(&format!("  {key}: {choices};\n"));
                    } else {
                        rs.push_str(&format!("    #[serde(skip_serializing_if = \"Option::is_none\")]\n    pub r#{key}: Option<{rust}>,\n"));
                        ts.push_str(&format!("  {key}?: {choices};\n"));
                    }
                }
                rs.push_str("}\n");
                ts.push_str("};\n");
            }
            for op in &import.operations {
                let (input, output, web_input, web_output) = match op.as_str() {
                    "search" => (
                        format!("Search<{base}Filter>"),
                        format!("Page<wire::Record<{base}Row>>"),
                        format!("Query<{base}Filter>"),
                        format!("RecordPage<{base}Row>"),
                    ),
                    "get" => (
                        "Get".into(),
                        format!("Record<{base}Row>"),
                        "Identity".into(),
                        format!("RecordView<{base}Row>"),
                    ),
                    "files" => (
                        "Versions".into(),
                        "VersionPage<wire::FileVersion>".into(),
                        "VersionQuery".into(),
                        "Versions".into(),
                    ),
                    "history" => (
                        "Versions".into(),
                        "VersionPage<wire::History>".into(),
                        "VersionQuery".into(),
                        "History".into(),
                    ),
                    "download" => (
                        "Download".into(),
                        "FileLink".into(),
                        "Identity & { version: number }".into(),
                        "Download".into(),
                    ),
                    "create" => (
                        format!("Create<{base}New>"),
                        "Receipt".into(),
                        format!("{{ requestId: string; values: {base}New }}"),
                        "Receipt".into(),
                    ),
                    "update" => (
                        format!("Update<{base}Patch>"),
                        "Receipt".into(),
                        format!("Change & {{ values: {base}Patch }}"),
                        "Receipt".into(),
                    ),
                    "attach" => (
                        "Attach".into(),
                        "Receipt".into(),
                        "Change & { fileId: string }".into(),
                        "Receipt".into(),
                    ),
                    _ => (
                        "Change".into(),
                        "Receipt".into(),
                        "Change".into(),
                        "Receipt".into(),
                    ),
                };
                rs.push_str(&format!("pub async fn {alias}_{op}(identity: &miy_app_sdk::Identity, input: &wire::{input}) -> Result<wire::{output}, miy_app_sdk::CallError> {{\n    identity.business_as(\"{alias}\", \"{op}\", input).await\n}}\n"));
                ts.push_str(&format!("export function {alias}_{op}(runtime: Pick<AppRuntime, \"business\">, input: {web_input}): Promise<{web_output}> {{\n  return runtime.business(\"{alias}\", \"{op}\", input);\n}}\n"));
            }
        }
    }
    Ok((rs, ts))
}

/// Only append a migration when the first resource is introduced. Never
/// renumber, edit or overwrite an existing application migration.
pub fn sync(root: &Path, model: &Model, write: bool) -> Result<()> {
    if !model.resources.is_empty() || !model.imports.is_empty() {
        let dir = root.join("migrations");
        let mut found = false;
        let mut max = 0u64;
        for item in fs::read_dir(&dir)? {
            let item = item?;
            ensure!(item.file_type()?.is_file(), "invalid_migration_file");
            let name = item
                .file_name()
                .into_string()
                .ok()
                .context("invalid_migration_name")?;
            let num = name
                .split_once('_')
                .context("invalid_migration_name")?
                .0
                .parse::<u64>()?;
            max = max.max(num);
            if name.ends_with("_miy_business.sql") {
                ensure!(
                    !found && fs::read_to_string(item.path())? == MIGRATION,
                    "invalid_business_migration"
                );
                found = true;
            }
        }
        if !found {
            ensure!(write, "missing_business_migration: run pnpm api:generate");
            use std::io::Write;
            let file = dir.join(format!(
                "{:04}_miy_business.sql",
                max.checked_add(1).context("migration_overflow")?
            ));
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(file)?
                .write_all(MIGRATION.as_bytes())?;
        }
    }
    let (rs, ts) = generated(model)?;
    for (name, source) in [(RUST_TYPES, rs), (WEB_TYPES, ts)] {
        let path = root.join(name);
        if fs::read_to_string(&path).is_ok_and(|s| s.replace("\r\n", "\n") == source) {
            continue;
        }
        ensure!(
            write && !path.is_symlink(),
            "stale_business_types: {name}. Run pnpm api:generate"
        );
        fs::write(path, source)?;
    }
    Ok(())
}

pub fn extend(document: &mut Value, model: &Model) -> Result<()> {
    if model.resources.is_empty() && model.imports.is_empty() {
        return Ok(());
    }
    document["x-miy-business"] = json!(model);
    for (name, r) in &model.resources {
        let fields = r.fields.keys().cloned().collect();
        for op in r.operations() {
            let path = format!("/resources/{name}/{op}");
            ensure!(
                document["paths"].get(&path).is_none(),
                "reserved_business_path"
            );
            let id = format!("business.{name}.{op}");
            document["paths"][path] = json!({"post":{
                "operationId":id,"summary":r.summary(op),"description":r.description,
                "x-miy-resource":name,"x-miy-effect":if is_write(op){"write"}else if op=="download"{"download"}else{"read"},
                "requestBody":{"required":true,"content":{"application/json":{"schema":r.schema(op,&fields)}}},
                "responses":{"200":{"description":"Operation result","content":{"application/json":{"schema":r.output(op,&fields)}}},
                    "403":{"description":"Denied"},"404":{"description":"Unavailable record"},"409":{"description":"Business rule conflict"},
                    "412":{"description":"The resource changed. Read it again before writing."}}
            }});
        }
    }
    Ok(())
}
