//! Compile the exact same business model in both the trusted builder and
//! the application. No SQL or executable code from a project runs in Core.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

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

fn digest(value: &impl serde::Serialize) -> String {
    crate::contract::hash(serde_json::to_vec(value).expect("business schema is JSON"))
}

/// Titles, descriptions and aliases only tell people and agents what the parts
/// of a contract are. They decide no access, so correcting them must not cut
/// every approved connection.
fn without_wording(r: &model::Resource) -> model::Resource {
    let mut contract = r.clone();
    contract.title.clear();
    contract.description.clear();
    contract.aliases.clear();
    for field in contract.fields.values_mut() {
        field.title.clear();
    }
    for transition in contract.transitions.values_mut() {
        transition.description.clear();
    }
    contract
}

/// One version of a whole contract: fields, kinds, visibility, access and the
/// operations with their rules. A review names the version that was read.
pub fn fingerprint(r: &model::Resource) -> String {
    digest(&without_wording(r))
}

/// The part of a contract that an approval is bound to: the approved fields
/// and operations as they were reviewed and every rule of the resource itself.
/// A field or an operation that the provider adds later was never approved.
/// It stays out of reach, so it ends no connection.
#[cfg(feature = "server")]
pub fn covered(
    r: &model::Resource,
    fields: &BTreeSet<String>,
    operations: &BTreeSet<String>,
) -> String {
    let mut part = without_wording(r);
    // These two only decide which operations exist.
    let mut offered = r.operations();
    offered.retain(|op| operations.contains(*op));
    (part.files, part.read_only) = (false, false);
    // What operations do with an approved field belongs to it, even if they
    // are not approved themselves. One that moves the field takes it away from
    // ordinary changes. One that is reserved for the person named in the field
    // turns its value into a permission.
    let roles = (r.transitions.values())
        .flat_map(|t| {
            [
                ("moved", Some(&t.field)),
                ("person", t.actor_field.as_ref()),
            ]
        })
        .filter(|(_, name)| name.is_some_and(|name| fields.contains(name)))
        .collect::<BTreeSet<_>>();
    part.transitions.retain(|op, _| operations.contains(op));
    // A new mandatory value would make every approved creation fail.
    let creates = operations.contains("create");
    part.fields
        .retain(|name, f| fields.contains(name) || (creates && f.required && f.initial.is_none()));
    digest(&json!([part, offered, roles]))
}

/// An import as it takes part in a call, small enough for a request header.
/// Generated code depends on the shape of these fields, each known by a digest.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pin {
    pub provider: String,
    pub resource: String,
    pub contract_hash: String,
    pub operations: BTreeSet<String>,
    pub fields: BTreeMap<String, String>,
}

fn shape(fields: &BTreeMap<String, model::ImportedField>) -> BTreeMap<String, String> {
    (fields.iter())
        .map(|(name, f)| (name.clone(), digest(f)[..12].to_owned()))
        .collect()
}

impl From<model::Import> for Pin {
    fn from(import: model::Import) -> Self {
        Self {
            fields: shape(&import.projection),
            provider: import.provider,
            resource: import.resource,
            contract_hash: import.contract_hash,
            operations: import.operations,
        }
    }
}

#[cfg(feature = "server")]
impl Pin {
    /// Whether the generated code still suits the provider, as far as an
    /// approval reaches. Nothing else is ever exchanged with that code.
    pub fn fits(
        &self,
        r: &model::Resource,
        fields: &BTreeSet<String>,
        operations: &BTreeSet<String>,
    ) -> bool {
        // An import can leave out its fields. Then only the version of the
        // contract that was reviewed is known to suit the code.
        if self.fields.is_empty() {
            return self.contract_hash == fingerprint(r);
        }
        let offered = r.projection();
        let current = shape(&offered);
        let creates = self.operations.contains("create") && operations.contains("create");
        (self.fields.iter())
            .all(|(name, field)| !fields.contains(name) || current.get(name) == Some(field))
            && (offered.iter())
                .all(|(name, f)| !(creates && f.required) || self.fields.contains_key(name))
    }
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
                    .filter_map(|f| item[f].as_str().map(str::trim))
                    .find(|s| !s.is_empty());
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
                // A search finds an app without a model by these words.
                operations.push(
                    json!({"operationId":id,"method":method,"path":path,"managed":managed,
                    "hasDescription":summary.is_some(),
                    "summary":summary.map(|s|s.chars().take(80).collect::<String>())}),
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

    /// Changes every value of a resource in turn. A property added later is
    /// part of the contract unless it is one of the three kinds of wording.
    #[test]
    fn only_wording_is_outside_the_contract() {
        fn leaves(value: &Value, path: String, found: &mut Vec<String>) {
            match value.as_object().filter(|v| !v.is_empty()) {
                Some(object) => object
                    .iter()
                    .for_each(|(key, value)| leaves(value, format!("{path}/{key}"), found)),
                None => found.push(path),
            }
        }
        let mut spec: Value =
            serde_json::from_str(include_str!("../tests/business-model.json")).unwrap();
        spec["resources"]["parts"]["fields"]["buyer"] =
            json!({"kind":"user","title":"Buyer","required":true,"immutable":true});
        spec["resources"]["parts"]["transitions"]["publish"]["actorField"] = json!("buyer");
        let parts = |spec: &Value| -> model::Resource {
            serde_json::from_value(spec["resources"]["parts"].clone()).unwrap()
        };
        let original = parts(&spec);
        // Includes the defaults that the sample leaves out.
        let full = json!({"resources":{"parts":original}});
        let mut paths = vec![];
        leaves(&full, String::new(), &mut paths);
        let mut words = 0;
        for path in &paths {
            let mut changed = full.clone();
            let value = changed.pointer_mut(path).unwrap();
            let name = path.rsplit('/').next().unwrap();
            let other = |a: &str, b: &str| json!(if *value == json!(a) { b } else { a });
            *value = match (name, &*value) {
                ("kind", _) => other("boolean", "date"),
                ("exposure", _) => other("shared", "local"),
                ("read" | "write", _) => other("owner", "workspace"),
                ("maxLength", _) => json!(7),
                (_, Value::Bool(set)) => json!(!set),
                (_, Value::Array(items)) => {
                    let mut items = items.clone();
                    items.push(json!("another"));
                    json!(items)
                }
                _ => json!("another"),
            };
            let wording = matches!(name, "title" | "description" | "aliases");
            words += usize::from(wording);
            assert_eq!(
                fingerprint(&parts(&changed)) == fingerprint(&original),
                wording,
                "{path}"
            );
        }
        assert!(words == 12 && paths.len() > 80, "{words} of {paths:#?}");
        for (group, name) in [("fields", "price"), ("transitions", "publish")] {
            let mut changed = full.clone();
            changed["resources"]["parts"][group]
                .as_object_mut()
                .unwrap()
                .remove(name);
            assert_ne!(fingerprint(&parts(&changed)), fingerprint(&original));
        }
    }

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }
    fn import(r: &model::Resource, operations: &BTreeSet<String>) -> Pin {
        Pin::from(model::Import {
            provider: uuid::Uuid::nil().to_string(),
            resource: "parts".into(),
            contract_hash: fingerprint(r),
            operations: operations.clone(),
            projection: r.projection(),
        })
    }

    /// What ends the approval of a reader and of a writer (first), and what
    /// makes their generated code unfit even after a new approval (second).
    #[test]
    fn a_provider_can_grow_without_ending_an_approval() {
        let fields = set(&["name", "quantity", "phase", "keeper"]);
        let reader = set(&["get", "search"]);
        let writer = set(&["get", "create", "update", "publish", "download"]);
        let mut original: Value =
            serde_json::from_str(include_str!("../tests/business-model.json")).unwrap();
        original["resources"]["parts"]["fields"]["phase"] =
            json!({"kind":"text","title":"Phase","choices":["new","old"],"initial":"new"});
        original["resources"]["parts"]["fields"]["keeper"] =
            json!({"kind":"user","title":"Keeper","required":true,"immutable":true});
        let parts = |change: fn(&mut Value)| {
            let mut spec = original.clone();
            change(&mut spec["resources"]["parts"]);
            let mut model = Model::parse(&serde_json::to_vec(&spec).unwrap()).unwrap();
            model.resources.remove("parts").unwrap()
        };
        let before = parts(|_| {});
        fn drop_field(r: &mut Value, name: &str) {
            r["fields"].as_object_mut().unwrap().remove(name);
        }
        type Case = (&'static str, fn(&mut Value), &'static str, &'static str);
        let cases: &[Case] = &[
            (
                "wording",
                |r| r["fields"]["name"]["title"] = json!("X"),
                "",
                "",
            ),
            (
                "optional field",
                |r| r["fields"]["color"] = json!({"kind":"text","title":"Color"}),
                "",
                "",
            ),
            (
                "mandatory field",
                |r| r["fields"]["color"] = json!({"kind":"text","title":"Color","required":true}),
                "writer",
                "writer",
            ),
            (
                "mandatory field with an initial value",
                |r| {
                    r["fields"]["color"] = json!({"kind":"text","title":"Color","required":true,
                        "choices":["red"],"initial":"red"})
                },
                "",
                "",
            ),
            (
                "another field",
                |r| r["fields"]["price"]["kind"] = json!("integer"),
                "",
                "",
            ),
            ("another field is gone", |r| drop_field(r, "price"), "", ""),
            (
                "another operation",
                |r| {
                    r["fields"]["stage"] =
                        json!({"kind":"text","title":"Stage","choices":["a","b"],"initial":"a"});
                    r["transitions"]["archive"] =
                        json!({"description":"Archive","field":"stage","from":["a"],"to":"b"});
                },
                "",
                "",
            ),
            (
                "kind",
                |r| r["fields"]["quantity"]["kind"] = json!("number"),
                "reader writer",
                "reader writer",
            ),
            (
                "choices",
                |r| r["fields"]["phase"]["choices"] = json!(["new", "old", "lost"]),
                "reader writer",
                "reader writer",
            ),
            (
                "length",
                |r| r["fields"]["name"]["maxLength"] = json!(9),
                "reader writer",
                "",
            ),
            (
                "visibility",
                |r| r["fields"]["quantity"]["exposure"] = json!("internal"),
                "reader writer",
                "",
            ),
            (
                "field is gone",
                |r| drop_field(r, "quantity"),
                "reader writer",
                "reader writer",
            ),
            (
                "an operation takes a field over",
                |r| {
                    r["transitions"]["age"] =
                        json!({"description":"Age","field":"phase","from":["new"],"to":"old"})
                },
                "reader writer",
                "reader writer",
            ),
            (
                "a field decides who may perform an operation",
                |r| {
                    r["fields"]["stage"] =
                        json!({"kind":"text","title":"Stage","choices":["a","b"],"initial":"a"});
                    r["transitions"]["archive"] = json!({"description":"Archive","field":"stage",
                        "from":["a"],"to":"b","actorField":"keeper"});
                },
                "reader writer",
                "",
            ),
            (
                "rule of an operation",
                |r| r["transitions"]["publish"]["separateCreator"] = json!(false),
                "writer",
                "",
            ),
            (
                "who reads",
                |r| (r["read"], r["write"]) = (json!("owner"), json!("owner")),
                "reader writer",
                "",
            ),
            (
                "who writes",
                |r| r["write"] = json!("owner"),
                "reader writer",
                "",
            ),
            ("no files", |r| r["files"] = json!(false), "writer", ""),
            (
                "no changes",
                |r| (r["readOnly"], r["transitions"]) = (json!(true), json!({})),
                "writer",
                "",
            ),
        ];
        for (name, change, ended, unfit) in cases {
            let after = parts(*change);
            for (user, operations) in [("reader", &reader), ("writer", &writer)] {
                let kept =
                    covered(&before, &fields, operations) == covered(&after, &fields, operations);
                assert_eq!(kept, !ended.contains(user), "{user}: {name}");
                let code = import(&before, operations);
                let fits = code.fits(&after, &fields, operations);
                assert_eq!(fits, !unfit.contains(user), "{user}: {name}");
                // Only a change that the review shows can cut a consumer.
                assert!(fits || !kept, "{user}: {name}");
            }
            assert_eq!(
                fingerprint(&before) == fingerprint(&after),
                *name == "wording"
            );
        }
        // An import may use more than was approved for it.
        let code = import(&before, &writer);
        let after = parts(|r| {
            r["fields"]["color"] = json!({"kind":"text","title":"Color","required":true})
        });
        assert!(code.fits(&after, &fields, &reader) && !code.fits(&after, &fields, &writer));
        // An import without its fields suits the reviewed version only.
        let code = Pin {
            fields: BTreeMap::new(),
            ..import(&before, &reader)
        };
        let after = parts(|r| r["fields"]["color"] = json!({"kind":"text","title":"Color"}));
        assert!(code.fits(&before, &fields, &reader) && !code.fits(&after, &fields, &reader));
    }

    #[test]
    fn the_largest_import_fits_a_request_header() {
        let long = |n: usize| format!("{:a<48}", format!("field{n}x"));
        let field = json!({"kind":"text","title":"제목","choices":vec!["가".repeat(40); 100]});
        let fields = (0..96).map(|n| (long(n), field.clone()));
        let r: model::Resource = serde_json::from_value(json!({"title":"T","description":"D",
            "fields":fields.collect::<serde_json::Map<_, _>>()}))
        .unwrap();
        let header = serde_json::to_string(&import(&r, &set(&[&long(1)]))).unwrap();
        assert!(header.is_ascii() && header.len() < 8000, "{}", header.len());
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
