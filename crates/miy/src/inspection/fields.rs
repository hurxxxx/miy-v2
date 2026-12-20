//! Project only built-in scalar types. Labels are optional, plain text and
//! never used as SQL. Protected columns never take part in reads or searches.
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Column {
    pub number: i16,
    pub name: String,
    pub label: Option<String>,
    pub kind: &'static str,
    pub primary: bool,
}

pub(super) fn kind(ty: &str) -> Option<&'static str> {
    Some(match ty {
        "text" | "varchar" | "bpchar" | "uuid" | "inet" | "cidr" | "macaddr" => "text",
        "int2" | "int4" | "int8" | "numeric" | "float4" | "float8" => "number",
        "date" | "timestamp" | "timestamptz" | "time" | "timetz" | "interval" => "date",
        "bool" => "boolean",
        "json" | "jsonb" => "json",
        "bytea" => "binary",
        _ => return None,
    })
}

pub(super) fn label(comment: &str) -> Option<String> {
    let name = comment
        .trim()
        .strip_prefix("miy:label ")?
        .lines()
        .next()?
        .trim();
    (!name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
}

pub(super) fn hidden(name: &str, comment: &str) -> bool {
    let name: String = name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    comment.trim().starts_with("miy:hidden")
        || [
            "password",
            "passwd",
            "passphrase",
            "credential",
            "apikey",
            "accesstoken",
            "token",
            "authorization",
            "secret",
            "privatekey",
            "accesskey",
            "encryptionkey",
            "signingkey",
            "connectionstring",
            "databaseurl",
            "cookie",
            "sessionid",
            "sessionkey",
            "clientkey",
            "recoverycode",
            "otpseed",
            "totp",
            "비밀번호",
            "암호키",
            "인증키",
            "토큰",
        ]
        .iter()
        .any(|blocked| name.contains(blocked))
        || matches!(
            name.as_str(),
            "auth"
                | "oauth"
                | "sessions"
                | "session"
                | "pwd"
                | "salt"
                | "hash"
                | "key"
                | "dsn"
                | "otp"
                | "pin"
                | "csrf"
                | "jwt"
                | "bearer"
                | "비번"
        )
}

fn scrub(value: &mut Value) {
    match value {
        Value::Object(object) => {
            object.retain(|key, _| !hidden(key, ""));
            for child in object.values_mut() {
                scrub(child);
            }
        }
        Value::Array(values) => values.iter_mut().for_each(scrub),
        Value::String(text) if looks_sensitive(text) || structured(text) => *value = Value::Null,
        _ => {}
    }
}
fn structured(text: &str) -> bool {
    let text = text.trim_start();
    text.starts_with('{')
        || text.strip_prefix('[').is_some_and(|tail| {
            tail.trim_start().starts_with(['{', '[', '"']) || text.contains("\":")
        })
}

fn looks_sensitive(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "-----begin private key",
        "-----begin rsa private key",
        "-----begin openssh private key",
        "bearer ",
        "postgresql://",
        "postgres://",
        "password=",
        "api_key=",
        "access_token=",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

// A partial or invalid JSON object must never fall back to its raw bytes.
pub(super) fn present(kind: &str, raw: &str, limit: usize) -> (String, bool) {
    if looks_sensitive(raw) {
        return (String::new(), true);
    }
    let sanitized;
    let text = if kind == "json" || structured(raw) {
        match serde_json::from_str::<Value>(raw) {
            Ok(mut doc) => {
                scrub(&mut doc);
                sanitized = if raw.len() > 32_768 {
                    serde_json::to_string(&doc)
                } else {
                    serde_json::to_string_pretty(&doc)
                }
                .unwrap_or_default();
                sanitized.as_str()
            }
            Err(_) => return (String::new(), true),
        }
    } else {
        raw
    };
    match text.char_indices().nth(limit) {
        Some((index, _)) => (text[..index].to_owned(), true),
        None => (text.to_owned(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comments_are_opt_in_and_credentials_stay_out() {
        assert_eq!(
            label("miy:label 자료 제목\nmore").as_deref(),
            Some("자료 제목")
        );
        assert!(label("internal note").is_none());
        assert!(hidden("expense", "miy:hidden"));
        for name in [
            "apiKey",
            "Private_Key",
            "password_hash",
            "비밀번호",
            "app_tokens",
        ] {
            assert!(hidden(name, "miy:label 공개"));
        }
        assert!(!hidden("customer_id", ""));
        assert!(kind("mytype").is_none());
        let json = r#"{"list":[{"title":"hello","apiKey":"value","nested":{"secret":"value"}}]}"#;
        for kind in ["text", "json"] {
            let (text, cut) = present(kind, json, 200);
            assert!(!cut && text.contains("hello") && !text.contains("value"));
            assert_eq!(
                present(kind, &json[..json.len() - 2], 200),
                (String::new(), true)
            );
        }
        assert_eq!(present("text", "관리자", 2), ("관리".into(), true));
        assert_eq!(
            present("text", "[업무] 알림", 20),
            ("[업무] 알림".into(), false)
        );
    }
}
