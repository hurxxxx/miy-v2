//! Local checks of the standard Rust API module. Inspect syntax only, never
//! execute macros. Do not parse uploaded projects in the Core HTTP process.
use super::Finding;
use crate::cli_error::{Category, CliError};
use anyhow::Result;
use proc_macro2::TokenTree;
use std::{collections::BTreeMap, fs, path::Path};
use syn::{Expr, ExprMethodCall, Item, Lit, Macro, Token, punctuated::Punctuated, visit::Visit};

const API: &str = "src/api.rs";
const WRITE: &str = "A GET or HEAD handler directly executes a SQL write. Keep reads free of business changes. Send private values in a JSON body to a separate POST, PUT, PATCH or DELETE operation. See docs/API.md.";
const OVERLAP: &str = "Two handlers with the same HTTP method share one routes! macro. Register each separately, for example OpenApiRouter::new().routes(routes!(ping)).routes(routes!(list_items)). Then run pnpm api:generate.";

fn finding(code: &'static str, message: &'static str, line: usize) -> Finding {
    Finding {
        code,
        path: API.into(),
        line: Some(line),
        message,
    }
}

fn inspect(root: &Path) -> Result<Vec<Finding>> {
    crate::cli_guidance::safe_target(root, API)?;
    if !root.join(API).is_file() {
        return Ok(vec![]);
    }
    Ok(review(&fs::read_to_string(root.join(API))?))
}

pub(crate) fn check(root: &Path, manifest: &crate::contract::Manifest) -> Result<()> {
    if manifest.api_contract.is_some()
        && let Some(first) = inspect(root)?.into_iter().next()
    {
        return Err(
            CliError::new(Category::Environment, first.code, first.message)
                .with_details(serde_json::json!({"path":API, "line":first.line}))
                .with_recovery("miy", &["app", "check", "--harness-only"])
                .into(),
        );
    }
    Ok(())
}

fn method(handler: &syn::ItemFn) -> Option<String> {
    let attr = handler.attrs.iter().find(|a| {
        let mut parts = a.path().segments.iter();
        matches!((parts.next(), parts.next(), parts.next()), (Some(ns), Some(name), None)
            if ns.ident == "utoipa" && name.ident == "path")
    })?;
    let TokenTree::Ident(verb) = attr
        .meta
        .require_list()
        .ok()?
        .tokens
        .clone()
        .into_iter()
        .next()?
    else {
        return None;
    };
    let verb = verb.to_string();
    matches!(
        verb.as_str(),
        "get" | "head" | "post" | "put" | "patch" | "delete" | "options" | "trace"
    )
    .then_some(verb)
}

pub(super) fn review(source: &str) -> Vec<Finding> {
    // Let rustc report syntax errors. Only diagnose direct, statically visible
    // handlers. Helper functions and runtime SQL still need behavioral tests.
    let Ok(file) = syn::parse_file(source) else {
        return vec![];
    };
    let mut review = Routes::default();
    for item in &file.items {
        let Item::Fn(handler) = item else { continue };
        let Some(verb) = method(handler) else {
            continue;
        };
        if matches!(verb.as_str(), "get" | "head") {
            Writes(&mut review.findings).visit_block(&handler.block);
        }
        review.methods.insert(handler.sig.ident.to_string(), verb);
    }
    // Only resolve unqualified handler names within this module.
    for item in &file.items {
        if let Item::Fn(function) = item {
            review.visit_block(&function.block);
        }
    }
    review.findings
}

#[derive(Default)]
struct Routes {
    methods: BTreeMap<String, String>,
    findings: Vec<Finding>,
}

impl<'ast> Visit<'ast> for Routes {
    fn visit_macro(&mut self, call: &'ast Macro) {
        if !call
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident == "routes")
        {
            return;
        }
        let Ok(names) = call.parse_body_with(Punctuated::<syn::Path, Token![,]>::parse_terminated)
        else {
            return;
        };
        let mut seen = std::collections::BTreeSet::new();
        for path in names {
            if let Some(name) = path.get_ident()
                && let Some(method) = self.methods.get(&name.to_string())
                && !seen.insert(method)
            {
                self.findings.push(finding(
                    "api_routes_method_overlap",
                    OVERLAP,
                    name.span().start().line,
                ));
                break;
            }
        }
    }
}

/// Only flag actual execution chains with a direct SQLx literal. In particular
/// do not infer writes from names, comments, query parameters or error messages.
struct Writes<'a>(&'a mut Vec<Finding>);

impl<'ast> Visit<'ast> for Writes<'_> {
    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        if matches!(
            call.method.to_string().as_str(),
            "execute"
                | "execute_many"
                | "fetch"
                | "fetch_one"
                | "fetch_all"
                | "fetch_optional"
                | "fetch_many"
        ) && let Some(literal) = sql_literal(&call.receiver)
        {
            let sql = literal.value();
            let mut words = sql.split_ascii_whitespace();
            let command = words.next().unwrap_or_default().to_ascii_uppercase();
            let next = words.next().unwrap_or_default().to_ascii_uppercase();
            if matches!(
                (command.as_str(), next.as_str()),
                ("INSERT" | "MERGE", "INTO") | ("DELETE", "FROM") | ("TRUNCATE", _)
            ) || (command == "UPDATE" && words.any(|w| w.eq_ignore_ascii_case("SET")))
            {
                self.0.push(finding(
                    "api_read_handler_sql_write",
                    WRITE,
                    literal.span().start().line,
                ));
            }
        }
        syn::visit::visit_expr_method_call(self, call);
    }
}

fn sql_literal(mut value: &Expr) -> Option<&syn::LitStr> {
    while let Expr::MethodCall(method) = value {
        if method.method != "bind" && method.method != "persistent" {
            return None;
        }
        value = &method.receiver;
    }
    let Expr::Call(call) = value else { return None };
    let Expr::Path(path) = &*call.func else {
        return None;
    };
    let mut parts = path.path.segments.iter();
    if parts.next()?.ident != "sqlx"
        || !matches!(
            parts.next()?.ident.to_string().as_str(),
            "query" | "query_as" | "query_scalar" | "query_with"
        )
        || parts.next().is_some()
    {
        return None;
    }
    let Expr::Lit(literal) = call.args.first()? else {
        return None;
    };
    let Lit::Str(sql) = &literal.lit else {
        return None;
    };
    Some(sql)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_get_writes_reach_the_read_handler_check_without_disclosing_sql() {
        for sql in [
            "INSERT INTO personal",
            "update personal SET body = $1",
            "DELETE FROM personal",
            "truncate personal",
        ] {
            let source = format!(
                r##"#[utoipa::path(get, path = "/doc")]
                async fn read() {{
                    if flag {{ sqlx::query(r#"{sql}"#).bind(&text).execute(&pool).await?; }}
                }}"##
            );
            let result = review(&source);
            assert_eq!(result.len(), 1);
            assert_eq!(result[0].code, "api_read_handler_sql_write");
            assert_eq!(result[0].line, Some(3));
            assert!(!serde_json::to_string(&result).unwrap().contains("personal"));
            assert!(review(&source.replace("path(get,", "path(put,")).is_empty());
        }
        let safe = r#"#[utoipa::path(get, path="/items")]
            async fn list() {
                // sqlx::query("INSERT INTO items").execute(&pool)
                let ignored = "DELETE FROM items";
                sqlx::query_scalar::<_, String>("SELECT 'UPDATE items SET'").fetch_one(&pool).await?;
            }
            #[utoipa::path(post, path="/items")]
            async fn save() { sqlx::query("INSERT INTO items").execute(&pool).await?; }
            fn router() { api.routes(routes!(list, save)); }"#;
        assert!(review(safe).is_empty());
    }

    #[test]
    fn repeated_methods_belong_in_separate_router_calls() {
        let source = r#"#[utoipa::path(get, path="/ping")] async fn ping(){}
            #[utoipa::path(get, path="/memo")] async fn read(){}
            #[utoipa::path(put, path="/memo")] async fn save(){}
            fn router() { api.routes(routes!(ping, read, save)); }"#;
        let result = review(source);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].code, "api_routes_method_overlap");
        assert!(
            review(&source.replace(
                "routes!(ping, read, save)",
                "routes!(ping)).routes(routes!(read, save)"
            ))
            .is_empty()
        );
    }
}
