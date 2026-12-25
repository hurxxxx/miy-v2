//! Local checks for common SDK and UI integration mistakes.
pub(crate) mod api_handlers;
mod storage;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path};

const OPENAPI: &str = "docs/openapi.json";
const GENERATED_TYPES: &str = "web/src/api.generated.ts";
const GENERATE: &str = "Run pnpm api:generate.";

pub(crate) fn verify_api_files(root: &Path, manifest: &crate::contract::Manifest) -> Result<()> {
    crate::business_contract::verify(root, manifest.api_contract.is_some())?;
    if crate::business_contract::read(root)?.is_some() {
        ensure!(
            !manifest
                .requested_permissions
                .iter()
                .any(|v| v.starts_with("app:")),
            "use_business_import: replace app: permissions with typed imports and remove raw cross-app calls. See docs/BUSINESS.md."
        );
    }
    if manifest.api_contract.is_none() {
        return Ok(());
    }
    for file in [
        OPENAPI,
        GENERATED_TYPES,
        "web/api-tools/package.json",
        "web/api-tools/generate.mjs",
    ] {
        crate::cli_guidance::safe_target(root, file)?;
        ensure!(root.join(file).is_file(), "Missing {file}. {GENERATE}");
    }
    let spec: Value = serde_json::from_slice(&fs::read(root.join(OPENAPI))?)
        .with_context(|| format!("Invalid JSON in {OPENAPI}. {GENERATE}"))?;
    ensure!(
        spec["openapi"]
            .as_str()
            .is_some_and(|version| version.starts_with("3.1.")),
        "{OPENAPI} must use OpenAPI 3.1. {GENERATE}"
    );
    ensure!(
        local_references(&spec),
        "{OPENAPI} must use in-document references."
    );
    let paths = spec["paths"]
        .as_object()
        .with_context(|| format!("{OPENAPI} must define paths. {GENERATE}"))?;
    let mut operations = BTreeSet::new();
    for (path, item) in paths {
        ensure!(
            path.starts_with('/') && !path.starts_with("//"),
            "Invalid path in {OPENAPI}: {path}"
        );
        let item = item
            .as_object()
            .with_context(|| format!("Invalid path item in {OPENAPI}: {path}"))?;
        for (method, operation) in item {
            if !matches!(
                method.as_str(),
                "get" | "put" | "post" | "delete" | "options" | "head" | "patch" | "trace"
            ) {
                continue;
            }
            let id = operation["operationId"]
                .as_str()
                .filter(|id| !id.trim().is_empty())
                .with_context(|| format!("Missing operationId in {OPENAPI}: {method} {path}."))?;
            ensure!(
                operations.insert(id),
                "Duplicate operationId in {OPENAPI}: {id}."
            );
        }
    }
    ensure!(
        !operations.is_empty(),
        "{OPENAPI} must declare at least one operation."
    );
    Ok(())
}

fn local_references(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().all(|(key, value)| {
            if key == "$ref" {
                value
                    .as_str()
                    .is_some_and(|target| target.starts_with("#/"))
            } else {
                local_references(value)
            }
        }),
        Value::Array(items) => items.iter().all(local_references),
        _ => true,
    }
}

#[derive(Serialize)]
pub(crate) struct Finding {
    code: &'static str,
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<usize>,
    message: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Word(&'a str),
    Text(&'a str),
    Punct(u8),
}

fn tokens(source: &str) -> Vec<(Token<'_>, usize)> {
    let bytes = source.as_bytes();
    let mut output = Vec::new();
    let mut offset = 0;
    let mut line = 1;
    while let Some(&byte) = bytes.get(offset) {
        let rest = &bytes[offset..];
        if byte.is_ascii_whitespace() {
            line += usize::from(byte == b'\n');
            offset += 1;
        } else if rest.starts_with(b"//") {
            offset += rest
                .iter()
                .position(|&value| value == b'\n')
                .unwrap_or(rest.len());
        } else if rest.starts_with(b"/*") {
            let length = rest[2..]
                .windows(2)
                .position(|end| end == b"*/")
                .map_or(rest.len(), |i| i + 4);
            line += rest[..length]
                .iter()
                .filter(|&&value| value == b'\n')
                .count();
            offset += length;
        } else if matches!(byte, b'\'' | b'"' | b'`') {
            let start = offset + 1;
            let start_line = line;
            offset = start;
            while let Some(&value) = bytes.get(offset).filter(|&&value| value != byte) {
                if value == b'\\' && offset + 1 < bytes.len() {
                    offset += 1;
                }
                line += usize::from(bytes[offset] == b'\n');
                offset += 1;
            }
            output.push((Token::Text(&source[start..offset]), start_line));
            offset += 1;
        } else if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') {
            let length = rest
                .iter()
                .take_while(|&&value| value.is_ascii_alphanumeric() || matches!(value, b'_' | b'$'))
                .count();
            output.push((Token::Word(&source[offset..offset + length]), line));
            offset += length;
        } else {
            output.push((Token::Punct(byte), line));
            offset += 1;
        }
    }
    output
}

const UUID: &str = "Browser crypto.randomUUID() needs a secure context. Use requestId() from @miy/components/ui for app and request IDs on internal HTTP as well as HTTPS.";
const FILE_PATH: &str = "fileApi adds /api/files itself. Check this /files prefix against the app backend route to avoid a duplicated segment.";
const UI: &str = "The synced UI package is not imported by the app's web sources. Review DirectoryPicker, ShareEditor and FileTransferPanel for the flows this app uses.";
const STORAGE: &str = "Persist reservation intent before calling Storage. Reuse the request UUID after uncertain writes and retain cleanup work until confirmed. Test resource ACLs, zero approvals and revocation. For delegation_unavailable without a status, check Identity.context.effective_permissions for the required permission. See describe --topic harness.";

fn examine(source: &str, path: &str, findings: &mut Vec<Finding>) -> (bool, bool) {
    use Token::{Punct, Text, Word};
    let parsed = tokens(source);
    let mut uses_ui = false;
    let mut uses_directory_or_files = false;
    let mut add = |code, line, message| {
        findings.push(Finding {
            code,
            path: path.into(),
            line: Some(line),
            message,
        })
    };
    for (index, &(token, line)) in parsed.iter().enumerate() {
        let next = |n| parsed.get(index + n).map(|&(value, _)| value);
        match (token, next(1), next(2), next(3)) {
            (Word("crypto"), Some(Punct(b'.')), Some(Word("randomUUID")), Some(Punct(b'('))) => {
                add("browser_uuid_secure_context", line, UUID)
            }
            (Punct(b'.'), Some(Word("fileApi")), Some(Punct(b'(')), argument) => {
                uses_directory_or_files = true;
                if matches!(argument, Some(Text(value)) if value.starts_with("/files/")) {
                    add("file_api_route_prefix", line, FILE_PATH);
                }
            }
            (Punct(b'.'), Some(Word("directory")), _, _) => uses_directory_or_files = true,
            (Word("from" | "import"), Some(Text(value)), _, _)
            | (Word("import"), Some(Punct(b'(')), Some(Text(value)), _) => {
                uses_ui |= value == "@miy/ui"
                    || value == "@miy/components/ui"
                    || value.starts_with("@miy/components/ui/")
                    || value.contains("/platform-components/ui");
            }
            _ => {}
        }
    }
    (uses_ui, uses_directory_or_files)
}

// This is a review hint for the starter layout, not a proof of route coverage.
// A manually maintained Utoipa list can serialize successfully while the Axum
// router mounts different paths or methods.
fn separate_api_router(source: &str) -> Option<usize> {
    use Token::{Punct, Word};
    let rust = tokens(source);
    let document = rust.windows(4).any(|parts| {
        matches!(
            parts,
            [
                (Punct(b':'), _),
                (Punct(b':'), _),
                (Word("openapi"), _),
                (Punct(b'('), _)
            ]
        )
    });
    if !document {
        return None;
    }
    rust.windows(3).find_map(|parts| match parts {
        [
            (Punct(b'.'), _),
            (Word("route" | "route_service"), line),
            (Punct(b'('), _),
        ] => Some(*line),
        _ => None,
    })
}

pub(crate) fn inspect(root: &Path, manifest: &crate::contract::Manifest) -> Result<Vec<Finding>> {
    let mut findings = Vec::new();
    if manifest.api_contract.is_some() {
        let api = "src/api.rs";
        crate::cli_guidance::safe_target(root, api)?;
        if root.join(api).is_file() {
            let source = fs::read_to_string(root.join(api))?;
            findings.extend(api_handlers::review(&source));
            if let Some(line) = separate_api_router(&source) {
                findings.push(Finding {
                code: "api_router_contract_review",
                path: api.into(),
                line: Some(line),
                message: "Check for separately maintained Axum routes and OpenAPI definitions. Use OpenApiRouter with routes! and get_openapi() from the same router, then run pnpm api:generate. See docs/API.md.",
            });
            }
        }
    }
    let mut uses_ui = false;
    let mut uses_directory_or_files = false;
    storage::inspect(root, &manifest.requested_permissions, &mut findings)?;
    crate::platform::reject_reparse(&root.join("web"))?;
    let mut directories = vec![root.join("web/src")];
    while let Some(directory) = directories.pop() {
        crate::platform::reject_reparse(&directory)?;
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() && entry.file_name() != "node_modules" {
                directories.push(path);
            } else if kind.is_file()
                && matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("ts" | "tsx" | "js" | "jsx")
                )
            {
                crate::platform::reject_reparse(&path)?;
                let relative = path
                    .strip_prefix(root)?
                    .to_string_lossy()
                    .replace('\\', "/");
                let (ui, context) = examine(&fs::read_to_string(path)?, &relative, &mut findings);
                uses_ui |= ui;
                uses_directory_or_files |= context;
            }
        }
    }
    if uses_directory_or_files
        && !uses_ui
        && root.join("platform-components/ui/index.tsx").is_file()
    {
        findings.push(Finding {
            code: "synced_ui_reuse_review",
            path: "web/src".into(),
            line: None,
            message: UI,
        });
    }
    if manifest
        .requested_permissions
        .iter()
        .any(|permission| permission.starts_with("platform:files:"))
    {
        findings.push(Finding {
            code: "storage_recovery_review",
            path: "manifest.json".into(),
            line: None,
            message: STORAGE,
        });
    }
    findings.sort_by(|a, b| (&a.path, a.line, a.code).cmp(&(&b.path, b.line, b.code)));
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_about_independent_routes_and_api_documentation() {
        let manual = r#"fn router() -> Router {
    Router::new().route("/items", get(list_items))
}
fn document() { let _ = ApiDoc::openapi(); }"#;
        assert_eq!(separate_api_router(manual), Some(2));
        assert_eq!(
            separate_api_router(
                "OpenApiRouter::new().routes(routes!(list_items)); router().get_openapi();"
            ),
            None
        );
        assert_eq!(
            separate_api_router("// ApiDoc::openapi()\nrouter.route(path, f)"),
            None
        );
        assert_eq!(
            separate_api_router("ApiDoc::openapi(); /* .route(path, f) */"),
            None
        );
        assert_eq!(
            separate_api_router("let example = \".route(\"; ApiDoc::openapi()"),
            None
        );
    }

    #[test]
    fn declared_api_contract_requires_local_openapi_and_unique_operations() {
        let root = tempfile::tempdir().unwrap();
        let mut manifest: crate::contract::Manifest = serde_json::from_str(
            crate::bundle::template()
                .iter()
                .find(|(path, _)| *path == "manifest.json")
                .unwrap()
                .1,
        )
        .unwrap();
        assert!(verify_api_files(root.path(), &manifest).is_err());
        for path in [
            OPENAPI,
            GENERATED_TYPES,
            "web/api-tools/package.json",
            "web/api-tools/generate.mjs",
        ] {
            let path = root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
        }
        let spec = root.path().join(OPENAPI);
        fs::write(
            &spec,
            r##"{"openapi":"3.1.0","paths":{"/example":{"get":{"operationId":"readExample"}}}}"##,
        )
        .unwrap();
        assert!(verify_api_files(root.path(), &manifest).is_ok());
        fs::write(&spec, r##"{"openapi":"3.1.0","paths":{"/example":{"get":{"operationId":"same"},"post":{"operationId":"same"}}}}"##).unwrap();
        assert!(
            verify_api_files(root.path(), &manifest)
                .unwrap_err()
                .to_string()
                .contains("Duplicate operationId")
        );
        fs::write(
            &spec,
            r##"{"openapi":"3.1.0","paths":{"/example":{"$ref":"outside.json"}}}"##,
        )
        .unwrap();
        assert!(
            verify_api_files(root.path(), &manifest)
                .unwrap_err()
                .to_string()
                .contains("in-document references")
        );
        manifest.api_contract = None;
        assert!(verify_api_files(root.path(), &manifest).is_ok());
    }

    #[test]
    fn advises_on_direct_browser_calls_and_prefixed_paths_without_scanning_comments() {
        let mut findings = Vec::new();
        let (ui, uses_platform) = examine(
            "// crypto.randomUUID()\nconst docs = 'crypto.randomUUID()'; /* ignored\n crypto.randomUUID() */\nconst id = window.crypto /* browser */ .randomUUID();\nruntime.fileApi(\x60/files/\x24{id}/content\x60);\nruntime.fileApi('/records/42/content');\nimport { FileTransferPanel } from '@miy/components/ui';",
            "web/src/AppRoot.tsx",
            &mut findings,
        );
        assert!(ui && uses_platform);
        assert_eq!(
            findings
                .iter()
                .map(|finding| (finding.code, finding.line))
                .collect::<Vec<_>>(),
            [
                ("browser_uuid_secure_context", Some(4)),
                ("file_api_route_prefix", Some(5)),
            ]
        );
    }
}
