//! One embedded source of truth for CLI scaffolding, checks and MCP guidance.
use crate::contract;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
pub const VERSION: &str = "0.24.0";
// The contextual Rust SDK changes independently of the compatible browser/UI
// component contract. SDK bundle upgrades remain explicit and hash checked.
pub fn component_compatible(version: &str) -> bool {
    version == VERSION
        || matches!(
            version,
            "0.6.0"
                | "0.6.1"
                | "0.6.2"
                | "0.7.0"
                | "0.7.1"
                | "0.8.0"
                | "0.10.0"
                | "0.11.0"
                | "0.12.0"
                | "0.13.0"
                | "0.14.0"
                | "0.15.0"
                | "0.16.0"
                | "0.17.0"
                | "0.17.1"
                | "0.17.2"
                | "0.18.0"
                | "0.18.1"
                | "0.18.2"
                | "0.18.3"
                | "0.19.0"
                | "0.23.0"
                | "0.22.0"
                | "0.21.0"
        )
}
pub const GUIDANCE: &str = include_str!("../../../templates/rust-react/docs/CONTRACT.md");
pub const AGENT_GUIDANCE: &str = include_str!("../../../templates/rust-react/AGENTS.md");
include!(concat!(env!("OUT_DIR"), "/template.rs"));
pub fn template() -> &'static [(&'static str, &'static str)] {
    TEMPLATE
}
/// The scaffold revision identifies the embedded files from which an app was created.
pub fn template_version() -> String {
    let content = serde_json::to_vec(TEMPLATE).expect("template entries are strings");
    format!("sha256:{}", contract::hash(content))
}
fn protected(path: &str) -> bool {
    path.starts_with("sdk/")
        || path.starts_with(".agents/skills/")
        || path.starts_with(".claude/skills/")
        || matches!(
            path,
            "Dockerfile"
                | "miy.components.json"
                | "rust-toolchain.toml"
                | "AGENTS.md"
                | "CLAUDE.md"
                | "GEMINI.md"
                | "docs/CONTRACT.md"
                | "docs/CLI.md"
                | "docs/ACCEPTANCE.md"
                | "migrations/0001_initial.sql"
        )
}
pub fn protected_hashes() -> BTreeMap<&'static str, String> {
    TEMPLATE
        .iter()
        .filter(|(p, _)| protected(p))
        .map(|(p, c)| (*p, contract::hash(c)))
        .collect()
}
pub fn verify(root: &Path) -> Result<()> {
    ensure!(
        verify_for_build(root)? == VERSION,
        crate::cli_error::CliError::new(
            crate::cli_error::Category::Environment,
            "bundle_version_mismatch",
            "bundle_version_mismatch: review and commit the current source, then run the global miy app upgrade. It also prepares the project MCP. Do not edit miy.components.json to change the installed UI.",
        ).with_recovery("miy", &["app", "upgrade"])
    );
    Ok(())
}
pub(crate) fn modified_file(path: &str) -> crate::cli_error::CliError {
    let hint = if path == "miy.components.json" {
        " This file defines protected template defaults. Use miy component update ui --version VERSION for an installed UI after any required SDK upgrade."
    } else {
        ""
    };
    crate::cli_error::CliError::new(
        crate::cli_error::Category::Environment,
        "protected_bundle_modified",
        format!(
            "protected_bundle_modified: {path}. Review the difference and restore the exact protected file from a trusted baseline. Preserve unrelated changes.{hint}"
        ),
    )
}

pub(crate) fn retired_bundle() -> anyhow::Error {
    crate::cli_error::CliError::new(
        crate::cli_error::Category::Environment,
        "record_model_retired",
        "Bundle 0.20.0 used the retired record model. Keep the original project and its SQL. Use miy app init in a separate directory and port your app code to private tables and explicit APIs. Do not overwrite existing data or edit the bundle lock.",
    ).into()
}

pub(crate) fn invalid_lock() -> crate::cli_error::CliError {
    crate::cli_error::CliError::new(
        crate::cli_error::Category::Environment,
        "bundle_invalid",
        "miy.bundle.json is missing, invalid or inconsistent with this CLI's SDK bundle. Preserve your changes and compare the lock and CLI with a trusted copy for this SDK version. Restore the original lock if changed. Do not edit hashes or overwrite the project.",
    )
}

/// The previous SDK remains a build input while existing projects explicitly upgrade.
pub fn verify_for_build(root: &Path) -> Result<String> {
    let file = root.join("miy.bundle.json");
    crate::platform::reject_reparse(&file)?;
    let bytes = std::fs::read(file).map_err(|_| invalid_lock())?;
    let lock: Value = serde_json::from_slice(&bytes).map_err(|_| invalid_lock())?;
    let version = lock["bundleVersion"].as_str().ok_or_else(invalid_lock)?;
    let hashes: Value = match version {
        VERSION => serde_json::to_value(protected_hashes())?,
        "0.21.0" => {
            serde_json::from_str::<Value>(include_str!("../bundles/0.21.0.json"))?["protectedFiles"]
                .clone()
        }
        "0.22.0" => {
            serde_json::from_str::<Value>(include_str!("../bundles/0.22.0.json"))?["protectedFiles"]
                .clone()
        }
        "0.23.0" => {
            serde_json::from_str::<Value>(include_str!("../bundles/0.23.0.json"))?["protectedFiles"]
                .clone()
        }
        "0.19.0" => {
            serde_json::from_str::<Value>(include_str!("../bundles/0.19.0.json"))?["protectedFiles"]
                .clone()
        }
        "0.18.3" => {
            serde_json::from_str::<Value>(include_str!("../bundles/0.18.3.json"))?["protectedFiles"]
                .clone()
        }
        "0.18.2" => {
            serde_json::from_str::<Value>(include_str!("../bundles/0.18.2.json"))?["protectedFiles"]
                .clone()
        }
        "0.18.1" => {
            serde_json::from_str::<Value>(include_str!("../bundles/0.18.1.json"))?["protectedFiles"]
                .clone()
        }
        "0.18.0" => {
            serde_json::from_str::<Value>(include_str!("../bundles/0.18.0.json"))?["protectedFiles"]
                .clone()
        }
        "0.17.2" => {
            serde_json::from_str::<Value>(include_str!("../bundles/0.17.2.json"))?["protectedFiles"]
                .clone()
        }
        "0.17.1" => {
            serde_json::from_str::<Value>(include_str!("../bundles/0.17.1.json"))?["protectedFiles"]
                .clone()
        }
        "0.20.0" => return Err(retired_bundle()),
        _ => return Err(crate::cli_error::CliError::new(
            crate::cli_error::Category::Environment,
            "bundle_version_mismatch",
            "This CLI does not recognize the SDK version in miy.bundle.json. Use a trusted CLI for this project and review the SDK version before upgrading. Do not edit the lock.",
        ).into()),
    };
    ensure!(lock["protectedFiles"] == hashes, invalid_lock());
    for (path, expected) in hashes.as_object().expect("embedded protected file map") {
        let mut actual = root.to_path_buf();
        for part in path.split('/') {
            actual.push(part);
            crate::platform::reject_reparse(&actual)?;
        }
        let metadata = std::fs::symlink_metadata(&actual).map_err(|_| modified_file(path))?;
        ensure!(metadata.is_file(), modified_file(path));
        let content = std::fs::read(actual).map_err(|_| modified_file(path))?;
        ensure!(
            Some(contract::hash(content).as_str()) == expected.as_str(),
            modified_file(path)
        );
    }
    Ok(version.to_owned())
}
fn identifier_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || matches!(b, b'_' | 0x80..=0xff)
}

fn identifier_byte(b: u8) -> bool {
    identifier_start(b) || b.is_ascii_digit() || b == b'$'
}

// A newline between two quoted fragments joins them into one PostgreSQL
// string, retaining the first fragment's escape rules.
fn continued_string(bytes: &[u8], mut i: usize) -> Option<usize> {
    let mut newline = false;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' | b'\r' => newline = true,
            b' ' | b'\t' | b'\x0c' => {}
            b'-' if bytes[i..].starts_with(b"--") => {
                i += 2;
                while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
                    i += 1;
                }
                continue;
            }
            b'\'' if newline => return Some(i + 1),
            _ => break,
        }
        i += 1;
    }
    None
}

// Lex top-level statement tokens, skipping SQL comments, strings and dollar-quoted
// procedural bodies. This checks the supported migration contract, not SQL semantics.
fn statements(sql: &str) -> Result<Vec<Vec<String>>> {
    let bytes = sql.as_bytes();
    let mut i = 0;
    let mut result = vec![vec![]];
    while i < bytes.len() {
        if bytes[i..].starts_with(b"--") {
            while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
                i += 1;
            }
        } else if bytes[i..].starts_with(b"/*") {
            i += 2;
            let mut depth = 1;
            while i < bytes.len() && depth > 0 {
                if bytes[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if bytes[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            ensure!(depth == 0, "unterminated_migration_comment");
        } else if matches!(bytes[i], b'\'' | b'"') {
            let quote = bytes[i];
            // PostgreSQL standard strings treat a backslash as data. Only
            // the E'...' prefix enables backslash escapes in a string literal.
            let escaped = quote == b'\''
                && i > 0
                && matches!(bytes[i - 1], b'e' | b'E')
                && (i == 1 || !identifier_byte(bytes[i - 2]));
            i += 1;
            let mut closed = false;
            while i < bytes.len() {
                if bytes[i] == quote {
                    i += 1;
                    if i < bytes.len() && bytes[i] == quote {
                        i += 1;
                    } else if quote == b'\''
                        && let Some(next) = continued_string(bytes, i)
                    {
                        i = next;
                    } else {
                        closed = true;
                        break;
                    }
                } else if escaped && bytes[i] == b'\\' {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            ensure!(closed, "unterminated_migration_string");
            result.last_mut().unwrap().push("<quoted>".into());
        } else if bytes[i] == b'$' {
            let start = i;
            i += 1;
            if i < bytes.len() && identifier_start(bytes[i]) {
                i += 1;
                while i < bytes.len() && (identifier_start(bytes[i]) || bytes[i].is_ascii_digit()) {
                    i += 1;
                }
            }
            if i < bytes.len() && bytes[i] == b'$' {
                i += 1;
                let delimiter = &sql[start..i];
                let end = sql[i..]
                    .find(delimiter)
                    .context("unterminated_migration_body")?;
                i += end + delimiter.len();
                result.last_mut().unwrap().push("<body>".into());
            }
        } else if bytes[i] == b';' {
            result.push(vec![]);
            i += 1;
        } else if identifier_start(bytes[i]) {
            let start = i;
            while i < bytes.len() && identifier_byte(bytes[i]) {
                i += 1;
            }
            result
                .last_mut()
                .unwrap()
                .push(sql[start..i].to_ascii_uppercase());
        } else {
            i += 1;
        }
    }
    Ok(result)
}
pub fn validate_sql(sql: &str) -> Result<()> {
    ensure!(
        !sql.contains("-- no-transaction"),
        "nontransactional_migration_unsupported"
    );
    for tokens in statements(sql)? {
        let first = tokens.first().map(String::as_str).unwrap_or("");
        ensure!(
            !tokens
                .windows(2)
                .any(|pair| pair[0] == "BEGIN" && pair[1] == "ATOMIC"),
            "unsupported_migration_body: use a dollar-quoted ($$) function body instead of BEGIN ATOMIC"
        );
        ensure!(
            !matches!(
                first,
                "BEGIN" | "COMMIT" | "END" | "ROLLBACK" | "ABORT" | "SAVEPOINT" | "RELEASE"
            ) && !(matches!(first, "START" | "PREPARE" | "SET")
                && tokens.iter().any(|t| t == "TRANSACTION")),
            "explicit_migration_transaction: SQLx owns transactions; remove BEGIN/COMMIT/ROLLBACK and transaction-control statements"
        );
    }
    Ok(())
}
/// A short, printable basename for operator-facing migration summaries.
/// Other supported names (including names with control characters) are omitted.
pub(crate) fn public_migration_name(name: &str) -> Option<&str> {
    (name.len() <= 96
        && name.ends_with(".sql")
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)))
    .then_some(name)
}

pub fn migrations(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut hashes = BTreeMap::new();
    let mut versions = BTreeSet::new();
    for file in std::fs::read_dir(root)? {
        let file = file?;
        ensure!(file.file_type()?.is_file(), "invalid_migration_file");
        let name = file
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("invalid_migration_name"))?;
        let (number, description) = name.split_once('_').context("invalid_migration_name")?;
        let version: i64 = number.parse().context("invalid_migration_version")?;
        ensure!(
            number.bytes().all(|c| c.is_ascii_digit())
                && version > 0
                && description.ends_with(".sql")
                && description.len() > 4
                && !description.ends_with(".down.sql")
                && !description.ends_with(".up.sql"),
            "invalid_migration_name: {name}"
        );
        ensure!(
            versions.insert(version),
            "duplicate_migration_version: {version}"
        );
        let sql = std::fs::read_to_string(file.path())?;
        validate_sql(&sql).with_context(|| format!("migration_contract: {name}"))?;
        hashes.insert(name, contract::hash(sql));
    }
    ensure!(!hashes.is_empty(), "missing_migrations");
    Ok(hashes)
}
pub fn ui(root: &Path) -> Result<()> {
    let v: Value = serde_json::from_slice(&std::fs::read(root.join("mf-manifest.json"))?)?;
    ensure!(
        v["metaData"]["remoteEntry"]["type"] == "module",
        "invalid_ui_module_type"
    );
    let entry = v["metaData"]["remoteEntry"]["name"]
        .as_str()
        .context("missing_ui_remote_entry")?;
    ensure!(
        contract::safe_relative(entry) && root.join(entry).is_file(),
        "missing_ui_remote_entry"
    );
    let exposes = v["exposes"].as_array().context("missing_ui_exposes")?;
    ensure!(
        exposes.iter().any(|e| e["path"] == "./AppRoot"),
        "missing_ui_AppRoot"
    );
    for item in exposes
        .iter()
        .chain(v["shared"].as_array().into_iter().flatten())
    {
        for kind in ["js", "css"] {
            for loading in ["sync", "async"] {
                if let Some(files) = item["assets"][kind][loading].as_array() {
                    for file in files {
                        let path = file.as_str().context("invalid_ui_asset")?;
                        ensure!(
                            contract::safe_relative(path) && root.join(path).is_file(),
                            "missing_ui_asset: {path}"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_transaction_control_is_rejected_without_rejecting_function_bodies() {
        for sql in [
            "-- comment\n begin; SELECT 1; commit;",
            "/* nested /* x */ x */ COMMIT;",
            "SELECT 1; START /*x*/ TRANSACTION;",
            "ROLLBACK TO SAVEPOINT x;",
            "SELECT 1; /* closing */ cOmMiT AND CHAIN;",
            "-- first line\rCOMMIT;",
            "END WORK;",
            "ABORT TRANSACTION;",
            "SAVEPOINT x;",
            "RELEASE SAVEPOINT x;",
            "PREPARE TRANSACTION 'batch';",
            "SET TRANSACTION READ WRITE;",
            "SET LOCAL TRANSACTION ISOLATION LEVEL SERIALIZABLE;",
            "SELECT 1 AS 금액$원$; COMMIT;",
            "SELECT E'part' -- join\n'it\\'s valid'; COMMIT;",
            "SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY;",
            "-- no-transaction\nCREATE TABLE x(id int);",
        ] {
            assert!(validate_sql(sql).is_err(), "{sql}");
        }
        for sql in [
            "CREATE TABLE x(message text DEFAULT 'BEGIN;COMMIT');",
            "DO $body$ BEGIN RAISE NOTICE 'COMMIT'; END $body$;",
            "-- BEGIN\n/* COMMIT */ SELECT 'x'';BEGIN';",
            "CREATE FUNCTION x() RETURNS void AS $$ BEGIN RETURN; END $$ LANGUAGE plpgsql;",
            r"SELECT '창고\' AS suffix;",
            r"SELECT E'escaped\';COMMIT;' AS label;",
            "-- comment\rSELECT 'BEGIN;';",
            "SELECT 1 AS 금액$원$;",
            "SELECT E'part' -- join\n'it\\'s valid; COMMIT;';",
            "DO $본문$ BEGIN RAISE NOTICE 'COMMIT'; END $본문$;",
        ] {
            assert!(validate_sql(sql).is_ok(), "{sql}");
        }
    }
    #[test]
    fn unsupported_sql_function_bodies_suggest_a_quoted_form() {
        let sql = "CREATE FUNCTION n() RETURNS int LANGUAGE SQL BEGIN ATOMIC SELECT 1; END;";
        assert!(
            validate_sql(sql)
                .unwrap_err()
                .to_string()
                .contains("dollar-quoted")
        );
    }
    #[test]
    fn published_bundle_keeps_its_protected_files() {
        // SHA-256 of the sorted compact protectedFiles map from the CLI
        // 0.35.1 scaffold. Add a new bundle version before changing these bytes.
        assert_eq!(VERSION, "0.24.0");
        assert_eq!(
            contract::hash(serde_json::to_vec(&protected_hashes()).unwrap()),
            "df9a96c39298c77071f980d8fe256b54e32472cfa0105324c5bf1c9fd349451a"
        );
    }
    #[test]
    fn invalid_lock_is_a_recoverable_environment_error_without_disclosing_contents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("miy.bundle.json");
        let mismatch = serde_json::json!({"bundleVersion": VERSION, "protectedFiles": {"private": "untrusted-content"}});
        for bytes in [
            None,
            Some("untrusted-content".into()),
            Some(mismatch.to_string()),
        ] {
            if let Some(value) = bytes {
                std::fs::write(&path, value).unwrap();
            }
            let error = verify_for_build(dir.path()).unwrap_err();
            let typed = error.downcast_ref::<crate::cli_error::CliError>().unwrap();
            assert_eq!(typed.category, crate::cli_error::Category::Environment);
            assert_eq!(typed.code, "bundle_invalid");
            assert!(typed.message.contains("miy.bundle.json"));
            assert!(!typed.message.contains("untrusted-content"));
        }
    }
    #[test]
    fn duplicate_migration_versions_are_rejected() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("0001_a.sql"), "SELECT 1;").unwrap();
        std::fs::write(d.path().join("1_b.sql"), "SELECT 2;").unwrap();
        assert!(
            migrations(d.path())
                .unwrap_err()
                .to_string()
                .contains("duplicate_migration_version")
        );
    }
}
