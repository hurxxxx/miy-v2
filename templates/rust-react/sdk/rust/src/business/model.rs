//! Shared contract for the installed SDK, CLI and Core. Pure data and validation.
//! A schema describes the original app, never grants a caller access.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const MODEL: &str = "src/business.json";
pub const FORMAT: u32 = 1;
pub const READ: &[&str] = &["search", "get", "history"];
pub const WRITE: &[&str] = &["create", "update", "delete"];
pub const FILE: &[&str] = &["files", "download", "attach"];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Model {
    pub version: u32,
    #[serde(default)]
    pub resources: BTreeMap<String, Resource>,
    #[serde(default)]
    pub imports: BTreeMap<String, Import>,
    #[serde(default)]
    pub internal_tables: BTreeSet<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Import {
    /// Immutable application instance UUID. The environment comes from the caller.
    pub provider: String,
    pub resource: String,
    /// The version of the contract that was reviewed for this import.
    pub contract_hash: String,
    pub operations: BTreeSet<String>,
    /// What the code was generated from. Core compares it with the provider's
    /// contract to tell whether the code still suits it. It grants no access.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub projection: BTreeMap<String, ImportedField>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportedField {
    pub kind: Kind,
    pub required: bool,
    pub create: bool,
    pub update: bool,
    pub searchable: bool,
    pub choices: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Resource {
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub fields: BTreeMap<String, Field>,
    #[serde(default)]
    pub read: Access,
    #[serde(default)]
    pub write: Access,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub files: bool,
    #[serde(default)]
    pub transitions: BTreeMap<String, Transition>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Transition {
    pub description: String,
    pub field: String,
    pub from: BTreeSet<String>,
    pub to: String,
    /// Optional frozen user reference required to perform this transition.
    pub actor_field: Option<String>,
    #[serde(default)]
    pub separate_creator: bool,
}

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    #[default]
    Owner,
    Workspace,
}
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Exposure {
    Local,
    Internal,
    #[default]
    Shared,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Text,
    Integer,
    Number,
    Boolean,
    Date,
    Timestamp,
    Reference,
    User,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Field {
    pub title: String,
    pub kind: Kind,
    #[serde(default)]
    pub exposure: Exposure,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub searchable: bool,
    #[serde(default)]
    pub immutable: bool,
    pub reference: Option<String>,
    #[serde(default)]
    pub choices: Vec<String>,
    pub initial: Option<String>,
    pub max_length: Option<usize>,
}

pub fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name.as_bytes()[0].is_ascii_lowercase()
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        && !matches!(
            name,
            "constructor" | "prototype" | "self" | "super" | "crate" | "true" | "false" | "null"
        )
}
/// A search continues behind the last row that it returned: its id and, if
/// another order was asked for, the value shown there. The row itself can
/// change or disappear meanwhile. Neither part tells the caller anything new.
pub fn page_end(row: &Value, input: &Value) -> String {
    let id = row["id"].as_str().unwrap_or_default();
    let value = input["sort"]
        .as_str()
        .and_then(|name| row["data"].get(name));
    match value.filter(|v| !v.is_null()) {
        Some(Value::String(text)) => format!("{id}:{text}"),
        Some(value) => format!("{id}:{value}"),
        None => id.into(),
    }
}
fn text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}

impl Model {
    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(data.len() <= 512 * 1024, "business_model_too_large");
        let model: Self = serde_json::from_slice(data).context("invalid_business_model")?;
        model.validate()?;
        Ok(model)
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == FORMAT && self.resources.len() <= 100 && self.imports.len() <= 200,
            "invalid_business_model_version_or_size"
        );
        ensure!(
            self.internal_tables.iter().all(|n| text(n, 63)),
            "invalid_internal_table"
        );
        for (key, dep) in &self.imports {
            ensure!(
                identifier(key)
                    && !key.contains('_')
                    && identifier(&dep.resource)
                    && uuid::Uuid::parse_str(&dep.provider)
                        .is_ok_and(|v| v.to_string() == dep.provider)
                    && dep.contract_hash.len() == 64
                    && dep
                        .contract_hash
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    && !dep.operations.is_empty()
                    && dep.operations.len() <= 64
                    && dep.operations.iter().all(|op| identifier(op))
                    && dep.projection.len() <= 96
                    && dep.projection.iter().all(|(name, f)| identifier(name)
                        && f.choices.len() <= 128
                        && f.choices.iter().all(|v| text(v, 128))),
                "invalid_business_import: {key}"
            );
        }
        for (name, r) in &self.resources {
            ensure!(
                identifier(name)
                    && text(&r.title, 120)
                    && text(&r.description, 800)
                    && !r.fields.is_empty()
                    && r.fields.len() <= 96
                    && r.aliases.len() <= 16
                    && r.aliases.iter().all(|s| text(s, 120))
                    && r.transitions.len() <= 32
                    && !(r.read == Access::Owner && r.write == Access::Workspace),
                "invalid_business_resource: {name}"
            );
            for (key, f) in &r.fields {
                ensure!(
                    identifier(key)
                        && !matches!(
                            key.as_str(),
                            "id" | "revision"
                                | "deleted"
                                | "created_at"
                                | "updated_at"
                                | "owner_id"
                        )
                        && text(&f.title, 120)
                        && f.max_length
                            .is_none_or(|n| (1..=65536).contains(&n) && f.kind == Kind::Text),
                    "invalid_business_field: {name}.{key}"
                );
                ensure!(
                    f.exposure == Exposure::Local
                        || ![
                            "password",
                            "access_token",
                            "private_key",
                            "secret",
                            "api_key",
                            "refresh_token",
                            "credential",
                            "passwd"
                        ]
                        .iter()
                        .any(|x| key.contains(x)),
                    "private_field_must_be_local: {name}.{key}"
                );
                ensure!(
                    (f.kind == Kind::Reference) == f.reference.is_some()
                        && f.reference
                            .as_ref()
                            .is_none_or(|n| self.resources.contains_key(n)),
                    "invalid_business_reference: {name}.{key}"
                );
                ensure!(
                    f.choices.len() <= 100
                        && (f.choices.is_empty() || f.kind == Kind::Text)
                        && f.choices
                            .iter()
                            .all(|v| text(v, 128) && v.len() <= f.max_length.unwrap_or(4096))
                        && f.initial.as_ref().is_none_or(|v| f.choices.contains(v)),
                    "invalid_business_choices: {name}.{key}"
                );
            }
            for (op, t) in &r.transitions {
                ensure!(
                    identifier(op)
                        && !READ.contains(&op.as_str())
                        && !WRITE.contains(&op.as_str())
                        && !FILE.contains(&op.as_str())
                        && text(&t.description, 800)
                        && !r.read_only
                        && !t.from.is_empty()
                        && !t.from.contains(&t.to)
                        && r.fields.get(&t.field).is_some_and(|f| f.initial.is_some()
                            && f.choices.contains(&t.to)
                            && t.from.iter().all(|v| f.choices.contains(v)))
                        && t.actor_field
                            .as_ref()
                            .is_none_or(|a| r.fields.get(a).is_some_and(|f| f.kind == Kind::User
                                && f.required
                                && f.immutable)),
                    "invalid_business_transition: {name}.{op}"
                );
            }
        }
        Ok(())
    }
}

impl Resource {
    pub fn operations(&self) -> Vec<&str> {
        let mut ops = READ.to_vec();
        if !self.read_only {
            ops.extend(WRITE);
            ops.extend(self.transitions.keys().map(String::as_str));
        }
        if self.files {
            ops.extend(
                FILE.iter()
                    .copied()
                    .filter(|op| !self.read_only || *op != "attach"),
            );
        }
        ops
    }
    pub fn projection(&self) -> BTreeMap<String, ImportedField> {
        self.fields
            .iter()
            .filter(|(_, f)| f.exposure != Exposure::Local)
            .map(|(k, f)| {
                (
                    k.clone(),
                    ImportedField {
                        kind: f.kind,
                        required: f.required && f.initial.is_none(),
                        searchable: f.searchable,
                        choices: f.choices.clone(),
                        create: !self.controlled(k),
                        update: !self.controlled(k) && !f.immutable,
                    },
                )
            })
            .collect()
    }
    pub fn controlled(&self, field: &str) -> bool {
        self.transitions.values().any(|t| t.field == field)
    }
    pub fn shareable(&self, external: bool) -> BTreeSet<String> {
        self.fields
            .iter()
            .filter(|(_, f)| {
                f.exposure == Exposure::Shared || (!external && f.exposure == Exposure::Internal)
            })
            .map(|(n, _)| n.clone())
            .collect()
    }
    pub fn describe(&self, op: &str, fields: &BTreeSet<String>) -> Value {
        let schema=self.fields.iter().filter(|(n,_)| fields.contains(*n))
            .map(|(n,f)|(n,json!({"title":f.title,"schema":f.schema(),"searchable":f.searchable,
            "required":f.required && f.initial.is_none(),"create":!self.controlled(n),"update":!self.controlled(n)&&!f.immutable})))
            .collect::<BTreeMap<_,_>>();
        json!({"title":self.title,"description":self.description,"aliases":self.aliases,
            "operation":op,"effect":if is_write(op){"write"}else if op=="download"{"download"}else{"read"},
            "summary":self.summary(op),"fields":schema,"revisionRequired":is_write(op)&&op!="create",
            "requestIdRequired":is_write(op),"inputSchema":self.schema(op,fields),"outputSchema":self.output(op,fields)})
    }
    pub fn output(&self, op: &str, fields: &BTreeSet<String>) -> Value {
        let id = json!({"type":"string","format":"uuid"});
        let count = json!({"type":"integer","minimum":1});
        let text = json!({"type":"string"});
        let time = json!({"type":"string","format":"date-time"});
        let props = self
            .fields
            .iter()
            .filter(|(k, _)| fields.contains(*k))
            .map(|(k, f)| (k, f.schema()))
            .collect::<BTreeMap<_, _>>();
        let row = json!({"type":"object","required":["id","revision","data"],"properties":{"id":id,"revision":count,
            "data":{"type":"object","properties":props,"additionalProperties":false}}});
        let items = |item: Value| json!({"type":"object","required":["items"],"properties":{"items":{"type":"array","items":item}}});
        let versions = |item: Value| {
            let mut page = items(item);
            page["properties"]["nextBefore"] = json!({"type":["integer","null"],"minimum":1});
            page
        };
        match op {
            "get" => row,
            "search" => {
                let mut result = items(row);
                result["properties"]["nextCursor"] = json!({"type":["string","null"],"description":"Pass as cursor with the same query, filter and order. Only null ends the search."});
                result
            }
            "history" => versions(
                json!({"type":"object","required":["revision","action","at"],"properties":{"revision":count,"action":text,"at":time}}),
            ),
            "files" => versions(
                json!({"type":"object","required":["version","name","size","sha256"],"properties":{"version":count,"name":text,"size":{"type":"integer","minimum":0},"sha256":text}}),
            ),
            "download" => {
                json!({"type":"object","required":["url","expiresAt","requiresAuthentication","version"],"properties":{
                "url":text,"authenticatedPath":text,"expiresAt":time,"version":count,"requiresAuthentication":{"const":true}}})
            }
            _ => {
                json!({"type":"object","required":["id","revision","requestId","status","replayed"],"properties":{
                "id":id,"revision":count,"requestId":id,"status":{"const":"succeeded"},"replayed":{"type":"boolean"},"fileVersion":{"type":["integer","null"]}}})
            }
        }
    }
    pub fn summary(&self, op: &str) -> String {
        match self.transitions.get(op) {
            Some(action) => action.description.clone(),
            None => format!(
                "{} · {}",
                self.title,
                match op {
                    "get" => "상세 조회",
                    "search" => "검색",
                    "history" => "변경 이력",
                    "files" => "첨부파일 버전 조회",
                    "download" => "첨부파일 내려받기",
                    "attach" => "새 파일 버전 추가",
                    "create" => "생성",
                    "update" => "수정",
                    "delete" => "삭제",
                    _ => op,
                }
            ),
        }
    }
    /// Where a search continues: an id and the value of the requested order.
    pub fn position(&self, input: &Value) -> Option<(uuid::Uuid, Option<Value>)> {
        let cursor = input["cursor"].as_str()?;
        let (id, value) = match cursor.split_once(':') {
            Some((id, value)) => (id, Some(value)),
            None => (cursor, None),
        };
        let id = uuid::Uuid::parse_str(id)
            .ok()
            .filter(|v| v.to_string() == id)?;
        let Some(value) = value else {
            return Some((id, None));
        };
        let value = match self.fields.get(input["sort"].as_str()?)?.kind {
            Kind::Integer => json!(value.parse::<i64>().ok()?),
            Kind::Number => json!(value.parse::<f64>().ok().filter(|n| n.is_finite())?),
            Kind::Boolean => json!(value.parse::<bool>().ok()?),
            _ if value.contains('\0') => return None,
            _ => json!(value),
        };
        Some((id, Some(value)))
    }
    pub fn schema(&self, op: &str, allowed: &BTreeSet<String>) -> Value {
        let mut required: Vec<&str> = vec![];
        let mut props = json!({});
        let id = json!({"type":"string","format":"uuid"});
        if !matches!(op, "search" | "create") {
            props["id"] = id.clone();
            required.push("id");
        }
        if is_write(op) {
            props["requestId"] = id.clone();
            required.push("requestId");
            if op != "create" {
                props["revision"] = json!({"type":"integer","minimum":1});
                required.push("revision");
            }
        }
        if op == "search" {
            let cursor = json!({"type":"string","description":"nextCursor of the previous page"});
            let terms = self
                .fields
                .iter()
                .filter(|(n, f)| allowed.contains(*n) && f.searchable)
                .map(|(k, f)| (k, f.schema()))
                .collect::<BTreeMap<_, _>>();
            let mut keys: Vec<&str> = terms.keys().map(|n| n.as_str()).collect();
            keys.push("id");
            props = json!({"query":{"type":"string","maxLength":160},"filter":{"type":"object","properties":terms,"additionalProperties":false},
                "limit":{"type":"integer","minimum":1,"maximum":100},"cursor":cursor,"sort":{"enum":keys},"descending":{"type":"boolean"}});
        }
        if matches!(op, "create" | "update") {
            let mut values = json!({});
            let mut req = vec![];
            for (n, f) in &self.fields {
                if allowed.contains(n) && !self.controlled(n) && (op == "create" || !f.immutable) {
                    values[n] = f.schema();
                    if op == "create" && f.required && f.initial.is_none() {
                        req.push(n);
                    }
                }
            }
            props["values"] = json!({"type":"object","properties":values,"required":req,"additionalProperties":false});
            required.push("values");
        }
        if matches!(op, "history" | "files") {
            props["before"] = json!({"type":"integer","minimum":1,"description":"Exclusive revision or file version from nextBefore"});
            props["limit"] = json!({"type":"integer","minimum":1,"maximum":100});
        }
        if op == "download" {
            props["version"] = json!({"type":"integer","minimum":1});
            required.push("version");
        }
        if op == "attach" {
            props["fileId"] = id;
            required.push("fileId");
        }
        json!({"type":"object","additionalProperties":false,"properties":props,"required":required})
    }
}
pub fn is_write(op: &str) -> bool {
    !READ.contains(&op) && !matches!(op, "files" | "download")
}

impl Field {
    pub fn schema(&self) -> Value {
        let mut schema = match self.kind {
            Kind::Text => json!({"type":"string","maxLength":self.max_length.unwrap_or(4096)}),
            Kind::Integer => json!({"type":"integer"}),
            Kind::Number => json!({"type":"number"}),
            Kind::Boolean => json!({"type":"boolean"}),
            Kind::Date => json!({"type":"string","format":"date"}),
            Kind::Timestamp => json!({"type":"string","format":"date-time"}),
            Kind::Reference => json!({"type":"string","format":"uuid"}),
            Kind::User => json!({"type":"string","minLength":1,"maxLength":255}),
        };
        if !self.choices.is_empty() {
            schema["enum"] = json!(self.choices);
        }
        if let Some(reference) = &self.reference {
            schema["x-miy-reference"] = json!(reference);
        }
        schema
    }
    pub fn accepts(&self, v: &Value) -> bool {
        match self.kind {
            Kind::Text => v.as_str().is_some_and(|s| {
                !s.contains('\0')
                    && s.chars().count() <= self.max_length.unwrap_or(4096)
                    && (!self.required || !s.trim().is_empty())
                    && (self.choices.is_empty() || self.choices.iter().any(|c| c == s))
            }),
            Kind::Integer => v.as_i64().is_some(),
            Kind::Number => v.as_f64().is_some_and(f64::is_finite),
            Kind::Boolean => v.is_boolean(),
            Kind::Date => v.as_str().is_some_and(|s| {
                chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok_and(|d| d.to_string() == s)
            }),
            Kind::Timestamp => v
                .as_str()
                .is_some_and(|s| s.len() <= 64 && instant(s).is_some()),
            Kind::User => v.as_str().is_some_and(|v| v.trim() == v && text(v, 255)),
            Kind::Reference => v
                .as_str()
                .is_some_and(|s| uuid::Uuid::parse_str(s).is_ok_and(|v| v.to_string() == s)),
        }
    }
}

/// The one form of a point in time: UTC with a fixed width, so that equal
/// moments are equal text and text order is time order. None outside the
/// years for which that holds.
pub fn instant(s: &str) -> Option<String> {
    use chrono::Datelike;
    let time = chrono::DateTime::parse_from_rfc3339(s).ok()?.to_utc();
    (1..=9999)
        .contains(&time.year())
        .then(|| time.to_rfc3339_opts(chrono::SecondsFormat::Micros, true))
}

/// Public DTOs never accept identity, authority, SQL, URLs or storage paths.
pub fn validate_input(
    r: &Resource,
    op: &str,
    allowed: &BTreeSet<String>,
    input: &Value,
) -> Result<()> {
    ensure!(r.operations().contains(&op), "unknown_operation");
    let obj = input.as_object().context("expected_object")?;
    let schema = r.schema(op, allowed);
    ensure!(
        obj.keys().all(|k| schema["properties"].get(k).is_some())
            && schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .all(|k| obj.contains_key(k.as_str().unwrap())),
        "invalid_operation_arguments"
    );
    if obj.contains_key("cursor") {
        ensure!(r.position(input).is_some(), "invalid_cursor");
    }
    for name in ["id", "requestId", "fileId"] {
        if let Some(v) = obj.get(name) {
            ensure!(
                v.as_str()
                    .is_some_and(|s| uuid::Uuid::parse_str(s).is_ok_and(|u| u.to_string() == s)),
                "invalid_uuid"
            );
        }
    }
    for name in ["revision", "version", "limit", "before"] {
        if let Some(v) = obj.get(name) {
            ensure!(
                v.as_i64()
                    .is_some_and(|v| v > 0 && (name != "limit" || v <= 100)),
                "invalid_positive_number"
            );
        }
    }
    if let Some(v) = obj.get("descending") {
        ensure!(v.is_boolean(), "invalid_order");
    }
    if let Some(v) = obj.get("sort") {
        ensure!(
            v == "id"
                || v.as_str().is_some_and(
                    |s| allowed.contains(s) && r.fields.get(s).is_some_and(|f| f.searchable)
                ),
            "invalid_sort"
        );
    }
    if let Some(v) = obj.get("query") {
        ensure!(
            v.as_str()
                .is_some_and(|s| s.chars().count() <= 160 && !s.contains('\0')),
            "invalid_query"
        );
    }
    for name in ["filter", "values"] {
        if let Some(v) = obj.get(name) {
            let values = v.as_object().context("expected_fields")?;
            ensure!(op != "update" || !values.is_empty(), "empty_change");
            for (k, v) in values {
                ensure!(
                    allowed.contains(k)
                        && schema["properties"][name]["properties"].get(k).is_some()
                        && r.fields.get(k).is_some_and(|f| f.accepts(v)),
                    "field_not_allowed_or_invalid"
                );
            }
            if op == "create" {
                ensure!(
                    r.fields.iter().all(|(key, f)| !f.required
                        || f.initial.is_some()
                        || values.contains_key(key)),
                    "required_field_missing"
                );
            }
        }
    }
    ensure!(
        serde_json::to_vec(input)?.len() <= 128 * 1024,
        "input_too_large"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equal_moments_are_equal_text_and_text_order_is_time_order() {
        for same in [
            "2026-12-25T00:00:00Z",
            "2026-12-25T09:00:00+09:00",
            "2026-12-24T19:00:00.000-05:00",
            "2026-12-25t00:00:00.0000009z",
        ] {
            let expected = Some("2026-12-25T00:00:00.000000Z".to_owned());
            assert_eq!(instant(same), expected, "{same}");
        }
        let ordered = [
            "0001-01-01T00:00:00Z",
            "2026-12-25T08:59:59.999999+09:00",
            "2026-12-25T00:00:00Z",
            "2026-12-25T00:00:00.5Z",
            "2026-12-24T23:00:00-05:00",
            "9999-12-31T23:59:59Z",
        ]
        .map(|moment| instant(moment).unwrap());
        assert!(ordered.is_sorted_by(|a, b| a < b), "{ordered:?}");
        let field = |kind: &str| -> Field {
            serde_json::from_value(json!({"title":kind,"kind":kind})).unwrap()
        };
        for (kind, value, accepted) in [
            ("timestamp", "2026-12-25T00:00:00.123456789+09:00", true),
            ("timestamp", "2026-12-25T00:00:00", false),
            ("timestamp", "2026-12-25", false),
            // Outside these years text order would not be time order.
            ("timestamp", "0001-01-01T00:00:00+09:00", false),
            ("timestamp", "9999-12-31T23:59:59-01:00", false),
            ("date", "2026-02-28", true),
            ("date", "2026-02-29", false),
            ("date", "2026-2-3", false),
            ("date", "+2026-02-03", false),
        ] {
            assert_eq!(field(kind).accepts(&json!(value)), accepted, "{value}");
        }
    }
    #[test]
    fn a_page_end_names_the_last_row_and_its_order_only() {
        let kinds = ["text", "number", "integer", "boolean", "timestamp"];
        let fields = kinds
            .map(|k| (k, json!({"title":k,"kind":k,"searchable":true})))
            .into_iter()
            .collect::<BTreeMap<_, _>>();
        let spec = json!({"version":1,"resources":{"items":{"title":"Items","description":"Sample","fields":fields}}});
        let model = Model::parse(&serde_json::to_vec(&spec).unwrap()).unwrap();
        let r = &model.resources["items"];
        let id = uuid::Uuid::new_v4();
        let check = |input: &Value| validate_input(r, "search", &r.shareable(true), input);
        for (sort, value, position) in [
            ("text", json!("a:\"b\" 가"), json!("a:\"b\" 가")),
            ("text", json!("12"), json!("12")),
            ("text", json!(""), json!("")),
            ("number", json!(0.1), json!(0.1)),
            ("number", json!(1e22), json!(1e22)),
            // The same double that a caller and the database order see.
            (
                "number",
                json!(9007199254740993_i64),
                json!(9007199254740992.0),
            ),
            (
                "integer",
                json!(9007199254740993_i64),
                json!(9007199254740993_i64),
            ),
            ("boolean", json!(false), json!(false)),
            (
                "timestamp",
                json!("2026-01-01T00:00:00+09:00"),
                json!("2026-01-01T00:00:00+09:00"),
            ),
        ] {
            let mut input = json!({"sort":sort,"descending":true});
            input["cursor"] = json!(page_end(&json!({"id":id,"data":{sort:value}}), &input));
            assert!(check(&input).is_ok(), "{input}");
            assert_eq!(r.position(&input), Some((id, Some(position))));
        }
        for (input, data) in [
            (json!({}), json!({"text":"a"})),
            (json!({"sort":"id"}), json!({"text":"a"})),
            (json!({"sort":"text"}), json!({"number":1})),
            (json!({"sort":"text"}), json!({"text":null})),
        ] {
            let mut input = input;
            input["cursor"] = json!(page_end(&json!({"id":id,"data":data}), &input));
            assert_eq!(input["cursor"], json!(id));
            assert_eq!(r.position(&input), Some((id, None)));
        }
        for input in [
            json!({"cursor":7}),
            json!({"cursor":""}),
            json!({"cursor":"x"}),
            json!({"cursor":id.simple().to_string()}),
            json!({"cursor":format!("{id}:a")}),
            json!({"cursor":format!("{id}:a"),"sort":"id"}),
            json!({"cursor":format!("{id}:a\0"),"sort":"text"}),
            json!({"cursor":format!("{id}:a"),"sort":"number"}),
            json!({"cursor":format!("{id}:1e999"),"sort":"number"}),
            json!({"cursor":format!("{id}:1.5"),"sort":"integer"}),
            json!({"cursor":format!("{id}:1"),"sort":"boolean"}),
            json!({"cursor":format!("{id}:a"),"sort":"missing"}),
        ] {
            assert!(check(&input).is_err(), "{input}");
        }
    }
    #[test]
    fn typed_and_filtered_inputs_cannot_set_private_or_controlled_fields() {
        let mut spec = json!({"version":1, "resources":{"items":{
            "title":"Items","description":"Sample","fields":{
              "name":{"title":"Name","kind":"text","searchable":true,"required":true},
              "cost":{"title":"Cost","kind":"number","exposure":"internal","searchable":true},
              "status":{"title":"State","kind":"text","choices":["open","done"],"initial":"open"}},
            "transitions":{"complete":{"description":"Complete","field":"status","from":["open"],"to":"done"}}}}});
        let model = Model::parse(&serde_json::to_vec(&spec).unwrap()).unwrap();
        let r = &model.resources["items"];
        let names = r.shareable(true);
        let id = uuid::Uuid::new_v4();
        assert!(
            validate_input(
                r,
                "create",
                &names,
                &json!({"requestId":id,"values":{"name":"a"}})
            )
            .is_ok()
        );
        for v in [
            json!({"status":"done","name":"a"}),
            json!({"name":42}),
            json!({"name":"a","cost":20}),
            json!({}),
        ] {
            assert!(
                validate_input(r, "create", &names, &json!({"requestId":id,"values":v})).is_err()
            );
        }
        for query in [
            json!({"sort":"cost"}),
            json!({"filter":{"cost":20}}),
            json!({"user":"x"}),
            json!({"limit":101}),
        ] {
            assert!(validate_input(r, "search", &names, &query).is_err());
        }
        assert!(
            validate_input(
                r,
                "complete",
                &names,
                &json!({"id":id,"revision":1,"requestId":id})
            )
            .is_ok()
        );
        spec["resources"]["items"]["fields"]["secret"] = json!({"title":"Secret","kind":"text"});
        assert!(Model::parse(&serde_json::to_vec(&spec).unwrap()).is_err());
    }
}
