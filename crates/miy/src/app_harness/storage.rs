//! Local review of direct Storage SDK usage. Parse source only. Method names
//! alone do not establish receiver types, so these are advisory findings.
use super::Finding;
use anyhow::Result;
use std::{fs, path::Path};
use syn::{Expr, Lit, spanned::Spanned, visit::Visit};

const READ: &str = "This call needs platform:files:read. Check manifest.json and the current installation approval before reading metadata or bytes.";
const WRITE: &str = "This call needs platform:files:write. Check manifest.json and the current installation approval before reserving, uploading or attaching.";
const MIME: &str = "FileCreate.mime requires a media type such as text/plain without parameters. Do not include a charset.";
const ID: &str = "FileCreate.request_id needs a non-nil hyphenated UUID. Persist a UUID and the original reservation parameters before files_create. Reuse them on retry.";
const ATTACH: &str = "Check the result of files_attach before reporting success. Persist the app reference first. Retry an uncertain attach with the same file, reference and request UUID.";

pub(super) fn inspect(
    root: &Path,
    permissions: &[String],
    findings: &mut Vec<Finding>,
) -> Result<()> {
    let mut directories = vec![root.join("src")];
    while let Some(directory) = directories.pop() {
        crate::platform::reject_reparse(&directory)?;
        if !directory.is_dir() {
            continue;
        }
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                directories.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
                crate::platform::reject_reparse(&path)?;
                let source = fs::read_to_string(&path)?;
                if source.contains("files_") || source.contains("FileCreate") {
                    let relative = path
                        .strip_prefix(root)?
                        .to_string_lossy()
                        .replace('\\', "/");
                    review(&source, &relative, permissions, findings);
                }
            }
        }
    }
    Ok(())
}

fn review(source: &str, path: &str, permissions: &[String], findings: &mut Vec<Finding>) {
    let Ok(file) = syn::parse_file(source) else {
        return;
    };
    Review {
        path,
        findings,
        need_read: !permissions.iter().any(|p| p == "platform:files:read"),
        need_write: !permissions.iter().any(|p| p == "platform:files:write"),
        locals: vec![],
    }
    .visit_file(&file);
}

struct Review<'a> {
    path: &'a str,
    findings: &'a mut Vec<Finding>,
    need_read: bool,
    need_write: bool,
    // Limit local inference to immutable bindings in the current lexical scope.
    locals: Vec<(String, bool)>,
}

fn unwrapped(mut expr: &Expr) -> &Expr {
    loop {
        expr = match expr {
            Expr::Paren(e) => &e.expr,
            Expr::Reference(e) => &e.expr,
            Expr::MethodCall(e)
                if e.args.is_empty()
                    && matches!(
                        e.method.to_string().as_str(),
                        "to_owned" | "into" | "to_string" | "clone" | "as_str"
                    ) =>
            {
                &e.receiver
            }
            _ => return expr,
        };
    }
}

fn literal(expr: &Expr) -> Option<String> {
    match unwrapped(expr) {
        Expr::Lit(e) => match &e.lit {
            Lit::Str(s) => Some(s.value()),
            _ => None,
        },
        _ => None,
    }
}

fn invalid_id(expr: &Expr) -> bool {
    if let Some(value) = literal(expr) {
        return value.len() != 36 || !uuid::Uuid::parse_str(&value).is_ok_and(|id| !id.is_nil());
    }
    let Expr::Macro(call) = unwrapped(expr) else {
        return false;
    };
    if !call.mac.path.is_ident("format") {
        return false;
    }
    let Some(first) = call.mac.tokens.clone().into_iter().next() else {
        return false;
    };
    let Ok(pattern) = syn::parse2::<syn::LitStr>(first.into()) else {
        return false;
    };
    // The fixed prefix can prove a mismatch. Leave dynamic contents unknown.
    pattern
        .value()
        .bytes()
        .take_while(|&c| c != b'{')
        .enumerate()
        .any(|(i, c)| match i {
            8 | 13 | 18 | 23 => c != b'-',
            0..36 => !c.is_ascii_hexdigit(),
            _ => true,
        })
}

impl Review<'_> {
    fn add(&mut self, code: &'static str, message: &'static str, at: impl Spanned) {
        self.findings.push(Finding {
            code,
            path: self.path.into(),
            line: Some(at.span().start().line),
            message,
        });
    }
}

impl<'ast> Visit<'ast> for Review<'_> {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        let attrs = match item {
            syn::Item::Mod(m) => &m.attrs[..],
            syn::Item::Fn(f) => &f.attrs[..],
            _ => &[],
        };
        if attrs.iter().any(|a| {
            a.path().is_ident("test")
                || (a.path().is_ident("cfg")
                    && a.parse_args::<syn::Ident>().is_ok_and(|v| v == "test"))
        }) {
            return;
        }
        syn::visit::visit_item(self, item);
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        let depth = self.locals.len();
        syn::visit::visit_block(self, block);
        self.locals.truncate(depth);
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        syn::visit::visit_local(self, local);
        if let syn::Pat::Ident(name) = &local.pat {
            let bad = name.mutability.is_none()
                && local.init.as_ref().is_some_and(|i| invalid_id(&i.expr));
            self.locals.push((name.ident.to_string(), bad));
        }
        if let syn::Pat::Wild(_) = local.pat
            && let Some(init) = &local.init
            && let Expr::Await(result) = &*init.expr
            && let Expr::MethodCall(call) = &*result.base
            && call.method == "files_attach"
        {
            self.add("storage_attach_result_ignored", ATTACH, &call.method);
        }
    }

    fn visit_expr_struct(&mut self, e: &'ast syn::ExprStruct) {
        if e.path
            .segments
            .last()
            .is_some_and(|s| s.ident == "FileCreate")
        {
            for f in &e.fields {
                let syn::Member::Named(name) = &f.member else {
                    continue;
                };
                if name == "mime"
                    && literal(&f.expr).is_some_and(|s| !crate::storage_contract::valid_mime(&s))
                {
                    self.add("storage_mime_invalid", MIME, name);
                }
                if name == "request_id" {
                    let invalid = match unwrapped(&f.expr) {
                        Expr::Path(p) => self
                            .locals
                            .iter()
                            .rev()
                            .find(|(k, _)| p.path.is_ident(k.as_str()))
                            .is_some_and(|(_, bad)| *bad),
                        _ => invalid_id(&f.expr),
                    };
                    if invalid {
                        self.add("storage_request_id_invalid", ID, name);
                    }
                }
            }
        }
        syn::visit::visit_expr_struct(self, e);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        match call.method.to_string().as_str() {
            "files_get" | "files_by_request" | "files_download" | "files_download_link"
                if self.need_read =>
            {
                self.add("storage_read_permission_missing", READ, &call.method);
                self.need_read = false;
            }
            "files_create" | "files_create_parts" | "files_upload" | "files_upload_part"
            | "files_complete" | "files_attach" | "files_detach" | "files_cancel"
                if self.need_write =>
            {
                self.add("storage_write_permission_missing", WRITE, &call.method);
                self.need_write = false;
            }
            _ => {}
        }
        syn::visit::visit_expr_method_call(self, call);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issues(source: &str, permissions: &[&str]) -> Vec<Finding> {
        let mut result = vec![];
        let permissions = permissions
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>();
        review(source, "src/notes.rs", &permissions, &mut result);
        result
    }

    #[test]
    fn flags_missing_capabilities_once_per_file_without_disclosing_data() {
        let source = r#"async fn save() {
            let request_id = format!("snapshot-{user_id}");
            let req = sdk::FileCreate { request_id: request_id.clone(),
                mime: "text/plain; charset=utf-8".into(), name: "private".into() };
            let file = i.files_create(&req).await?;
            i.files_upload(&file, data).await?;
            let _ = i.files_attach(&file.id, "private", &request_id).await;
            i.files_download("private").await?;
        }"#;
        let found = issues(source, &[]);
        assert_eq!(
            found
                .iter()
                .map(|f| (f.code, f.line.unwrap()))
                .collect::<Vec<_>>(),
            [
                ("storage_request_id_invalid", 3),
                ("storage_mime_invalid", 4),
                ("storage_write_permission_missing", 5),
                ("storage_attach_result_ignored", 7),
                ("storage_read_permission_missing", 8),
            ]
        );
        let text = serde_json::to_string(&found).unwrap();
        assert!(found.iter().all(|f| f.path == "src/notes.rs"));
        assert!(!text.contains("private") && !text.contains("snapshot-"));
        assert_eq!(
            issues(source, &["platform:files:read", "platform:files:write"]).len(),
            3
        );
    }

    #[test]
    fn accepts_valid_and_dynamic_requests_and_skips_tests() {
        let source = r#"async fn save() {
            // i.files_get("a")
            let request_id = "invalid";
            let request_id = Uuid::new_v4().to_string();
            let _ = FileCreate { request_id, mime: "text/plain".into() };
            let _ = FileCreate { request_id: "f842ef21-09ca-4c76-93db-64104217b35e".to_owned(), mime: mime() };
            let _ = FileCreate { request_id: format!("{uuid}"), mime: "application/vnd.example+json".to_string() };
            let _ = i.files_attach(&id, reference, request_id).await?;
        }
        #[cfg(test)] mod tests { fn fixture() { i.files_download("id"); } }
        "#;
        assert!(issues(source, &["platform:files:write"]).is_empty());
        assert!(issues("fn unfinished( {", &[]).is_empty());
    }

    #[test]
    fn validates_only_observed_fields_including_nil_and_raw_literals() {
        for id in [
            "",
            "00000000-0000-0000-0000-000000000000",
            "prefix-id",
            "f842ef2109ca4c7693db64104217b35e",
        ] {
            let source = format!(r#"fn run() {{ FileCreate {{ request_id: "{id}".into() }} }}"#);
            assert_eq!(issues(&source, &[])[0].code, "storage_request_id_invalid");
        }
        let found = issues(
            r#"fn run() { let _ = FileCreate { mime: r"image/png; bad".to_string() }; }"#,
            &[],
        );
        assert_eq!(found[0].code, "storage_mime_invalid");
    }

    #[test]
    fn permission_checks_include_recovery_and_multipart_calls() {
        for (permission, methods) in [
            (
                "platform:files:read",
                &[
                    "files_get",
                    "files_by_request",
                    "files_download",
                    "files_download_link",
                ][..],
            ),
            (
                "platform:files:write",
                &[
                    "files_create",
                    "files_create_parts",
                    "files_upload",
                    "files_upload_part",
                    "files_complete",
                    "files_attach",
                    "files_detach",
                    "files_cancel",
                ][..],
            ),
        ] {
            for method in methods {
                let source = format!("async fn run() {{ identity.{method}().await?; }}");
                assert_eq!(issues(&source, &[]).len(), 1);
                assert!(issues(&source, &[permission]).is_empty());
            }
        }
    }
}
