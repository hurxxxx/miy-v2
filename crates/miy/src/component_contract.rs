//! Immutable component formats and validation shared by client and registry.
use crate::contract;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path as FsPath};

pub const PROTOCOL: &str = "miy.component/v1";
pub const MAX_PACKAGE: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Package {
    pub protocol: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub ui_contract: String,
    pub bundle_versions: Vec<String>,
    /// npm packages the component's source imports, with the version the app
    /// must provide. A component carries text only, so the app's own
    /// package.json has to list them; the CLI reports the ones that are missing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dependencies: BTreeMap<String, String>,
    pub files: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Release {
    pub sha256: String,
    pub package: Package,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Source {
    protocol: String,
    name: String,
    version: String,
    description: String,
    ui_contract: String,
    bundle_versions: Vec<String>,
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
    files: Vec<String>,
}
pub fn version(v: &str) -> Result<[u32; 3]> {
    let parts = v
        .split('.')
        .map(|v| {
            ensure!(
                !v.is_empty()
                    && v.len() <= 9
                    && (v == "0" || !v.starts_with('0'))
                    && v.bytes().all(|b| b.is_ascii_digit()),
                "invalid_component_version"
            );
            Ok(v.parse()?)
        })
        .collect::<Result<Vec<u32>>>()?;
    parts
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid_component_version"))
}
/// An npm package name (optionally scoped) and a plain version requirement.
pub fn valid_dependency(name: &str, requirement: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && p.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
            })
    };
    let named = match name.strip_prefix('@').map(|scoped| scoped.split_once('/')) {
        Some(Some((scope, package))) => part(scope) && part(package),
        Some(None) => false,
        None => part(name),
    };
    named
        && name.len() <= 100
        && !requirement.is_empty()
        && requirement.len() <= 64
        && requirement
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'^' | b'~' | b'-' | b'+'))
}
pub fn valid_file(path: &str) -> bool {
    path.len() <= 180
        && path.split('/').all(|p| {
            !p.is_empty()
                && !p.starts_with('.')
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
        && [".ts", ".tsx", ".css", ".svg", ".json", ".md"]
            .iter()
            .any(|s| path.ends_with(s))
        && path.split('/').all(|p| p != "package.json")
}
pub fn validate(p: &Package) -> Result<()> {
    ensure!(p.protocol == PROTOCOL, "unsupported_component_protocol");
    ensure!(contract::valid_id(&p.name), "invalid_component_name");
    version(&p.version)?;
    ensure!(
        !p.description.trim().is_empty() && p.description.len() <= 1024,
        "invalid_component_description"
    );
    ensure!(
        p.ui_contract == "miy.ui/v1alpha1",
        "unsupported_component_ui_contract"
    );
    ensure!(
        !p.bundle_versions.is_empty() && p.bundle_versions.len() <= 32,
        "invalid_component_compatibility"
    );
    for v in &p.bundle_versions {
        version(v)?;
    }
    ensure!(
        p.dependencies.len() <= 64,
        "too_many_component_dependencies"
    );
    for (name, requirement) in &p.dependencies {
        ensure!(
            valid_dependency(name, requirement),
            "invalid_component_dependency: {name}"
        );
    }
    ensure!(
        p.files.len() <= 128
            && p.files.contains_key("README.md")
            && (p.files.contains_key("index.tsx") || p.files.contains_key("index.ts")),
        "component_entry_and_readme_required"
    );
    for (path, content) in &p.files {
        ensure!(valid_file(path), "invalid_component_path: {path}");
        ensure!(
            !p.files
                .keys()
                .any(|other| other.starts_with(&format!("{path}/"))),
            "component_file_directory_conflict"
        );
        ensure!(content.len() <= 512 * 1024, "component_file_too_large");
    }
    ensure!(
        serde_json::to_vec(p)?.len() <= MAX_PACKAGE,
        "component_package_too_large"
    );
    Ok(())
}
pub fn compatible(p: &Package) -> bool {
    p.bundle_versions
        .iter()
        .any(|v| crate::bundle::component_compatible(v))
        && p.ui_contract == "miy.ui/v1alpha1"
}
pub fn release(p: Package) -> Result<Release> {
    validate(&p)?;
    Ok(Release {
        sha256: contract::hash(serde_json::to_vec(&p)?),
        package: p,
    })
}
pub fn verify_release(r: &Release) -> Result<()> {
    ensure!(
        release(r.package.clone())?.sha256 == r.sha256,
        "component_digest_mismatch"
    );
    Ok(())
}
pub fn read_source(root: &FsPath) -> Result<Package> {
    crate::platform::reject_reparse(root)?;
    ensure!(
        std::fs::symlink_metadata(root)?.is_dir(),
        "invalid_component_source"
    );
    let metadata = root.join("component.json");
    crate::platform::reject_reparse(&metadata)?;
    ensure!(
        std::fs::symlink_metadata(&metadata)?.is_file(),
        "invalid_component_descriptor"
    );
    ensure!(
        std::fs::metadata(&metadata)?.len() <= MAX_PACKAGE as u64,
        "component_package_too_large"
    );
    let source: Source = serde_json::from_slice(&std::fs::read(metadata)?)?;
    ensure!(source.files.len() <= 128, "too_many_component_files");
    let mut files = BTreeMap::new();
    for name in source.files {
        ensure!(valid_file(&name), "invalid_component_path");
        let mut path = root.to_path_buf();
        for segment in name.split('/') {
            path.push(segment);
            crate::platform::reject_reparse(&path)?;
            ensure!(
                !std::fs::symlink_metadata(&path)?.is_symlink(),
                "component_symlink_forbidden"
            );
        }
        ensure!(
            std::fs::metadata(&path)?.len() <= 512 * 1024,
            "component_file_too_large"
        );
        ensure!(
            files.insert(name, std::fs::read_to_string(path)?).is_none(),
            "duplicate_component_file"
        );
    }
    let p = Package {
        protocol: source.protocol,
        name: source.name,
        version: source.version,
        description: source.description,
        ui_contract: source.ui_contract,
        bundle_versions: source.bundle_versions,
        dependencies: source.dependencies,
        files,
    };
    validate(&p)?;
    Ok(p)
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentId {
    pub name: String,
    /// Omit to select the highest compatible semantic version.
    pub version: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentSearch {
    #[serde(default)]
    pub query: String,
}

impl ComponentSearch {
    pub fn filter(&self, entries: &[Value]) -> Value {
        let query = self.query.to_lowercase();
        json!(
            entries
                .iter()
                .filter(
                    |entry| query.is_empty() || entry.to_string().to_lowercase().contains(&query)
                )
                .collect::<Vec<_>>()
        )
    }
}

/// Both MCP transports use the CLI's selection rules, independent of publication order.
pub(crate) fn latest_compatible(entries: &[Value], name: &str) -> Option<String> {
    entries
        .iter()
        .filter(|v| {
            v["name"] == name
                && v["uiContract"] == "miy.ui/v1alpha1"
                && v["bundleVersions"].as_array().is_some_and(|a| {
                    a.iter()
                        .any(|v| v.as_str().is_some_and(crate::bundle::component_compatible))
                })
        })
        .filter_map(|v| {
            let release = v["version"].as_str()?;
            Some((version(release).ok()?, release))
        })
        .max_by_key(|(key, _)| *key)
        .map(|(_, v)| v.to_owned())
}

pub fn guidance(release: Release) -> Value {
    let p = release.package;
    let name = p.name;
    let version = p.version;
    json!({
        "name":name,"version":version,"sha256":release.sha256,"description":p.description,
        "bundleVersions":p.bundle_versions,"uiContract":p.ui_contract,
        "usage":p.files.get("README.md"),"dependencies":p.dependencies,
        "installCommand":format!("miy component add {name} --version {version}"),
        "updateCommand":format!("miy component update {name} --version {version}"),
        "syncCommand":"miy component sync",
        "checkCommand":"miy component check",
        "instructions":"Use the project CLI. Sync installs template defaults or restores the lock. Add a new component or explicitly update an installed one, then check the result."
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_and_guidance_follow_the_project_cli() {
        let package = |v: &str| {
            json!({"name":"ui","version":v,"uiContract":"miy.ui/v1alpha1",
            "bundleVersions":[crate::bundle::VERSION],"description":"Controls","files":{"README.md":"use ui"}})
        };
        let mut incompatible = package("4.0.0");
        incompatible["bundleVersions"] = json!(["999.0.0"]);
        let mut other = package("6.0.0");
        other["name"] = json!("charts");
        let catalog = [
            package("2.10.0"),
            package("2.9.0"),
            incompatible,
            other,
            package("invalid"),
        ];
        let query: ComponentSearch = serde_json::from_value(json!({})).unwrap();
        assert_eq!(query.filter(&catalog).as_array().unwrap().len(), 5);
        assert_eq!(latest_compatible(&catalog, "ui").as_deref(), Some("2.10.0"));
        assert!(latest_compatible(&catalog, "absent").is_none());
        let mut metadata = package("2.10.0");
        metadata["protocol"] = json!(PROTOCOL);
        let guide = guidance(Release {
            sha256: "a".repeat(64),
            package: serde_json::from_value(metadata).unwrap(),
        });
        assert_eq!(
            guide["installCommand"],
            "miy component add ui --version 2.10.0"
        );
        assert_eq!(
            guide["updateCommand"],
            "miy component update ui --version 2.10.0"
        );
        for field in [
            "installCommand",
            "updateCommand",
            "syncCommand",
            "checkCommand",
        ] {
            use clap::Parser;
            let command = guide[field].as_str().unwrap();
            assert!(
                crate::Args::try_parse_from(command.split_ascii_whitespace()).is_ok(),
                "{command}"
            );
        }
    }

    #[test]
    fn untrusted_paths_versions_and_packages_are_rejected() {
        for path in [
            "../escape.tsx",
            "/escape.tsx",
            "a/../b.ts",
            "a\\b.ts",
            "a//b.ts",
            "a/package.json",
            ".hidden.ts",
            "script.sh",
        ] {
            assert!(!valid_file(path), "{path}");
        }
        for v in ["1", "1.0", "1.0.0.1", "01.0.0", "1.0.-1", "1.0.0-beta"] {
            assert!(version(v).is_err());
        }
        assert!(version("1.10.2").unwrap() > version("1.9.9").unwrap());
        let mut p = read_source(
            FsPath::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../registry/components/ui/1.0.0")
                .as_path(),
        )
        .unwrap();
        let mut r = release(p.clone()).unwrap();
        r.package.files.insert("index.tsx".into(), "changed".into());
        assert!(verify_release(&r).is_err());
        p.files.insert("../escape.tsx".into(), "bad".into());
        assert!(validate(&p).is_err());
    }
}
