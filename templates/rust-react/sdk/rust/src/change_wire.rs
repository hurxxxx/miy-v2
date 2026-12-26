//! The same typed preview is hashed by Core and the application SDK.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(crate) const PREFIX: &str = "/_miy/changes";

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Agent {
    Read,
    Change(Command),
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Command {
    pub operation: String,
    pub request_id: String,
    pub input_hash: String,
    pub phase: Phase,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    Preview,
    Commit { preview_hash: String },
    Status,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Reply {
    Preview { change: Change },
    Applied { replayed: bool },
    Unconfirmed,
}

/// A small human-readable change computed by the app using its current data.
/// Include every material field and the record version. Keep the order stable.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub target: String,
    pub fields: Vec<Field>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

impl Change {
    pub(crate) fn digest(&self) -> Option<String> {
        let clean = |s: &str| {
            s.chars().count() <= 160
                && !s.chars().any(|c| {
                    c.is_control()
                        || matches!(c,
                        '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                        | '\u{2060}'..='\u{206f}' | '\u{feff}')
                })
        };
        if !clean(&self.target)
            || self.target.trim().is_empty()
            || !(1..=12).contains(&self.fields.len())
        {
            return None;
        }
        let mut seen = std::collections::BTreeSet::new();
        for f in &self.fields {
            if !clean(&f.name)
                || f.name.trim().is_empty()
                || !seen.insert(f.name.trim())
                || f.before == f.after
                || !f.before.iter().chain(&f.after).all(|s| clean(s))
            {
                return None;
            }
        }
        let bytes = serde_json::to_vec(self).ok()?;
        (bytes.len() <= 2400).then(|| format!("{:x}", Sha256::digest(bytes)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_small_unambiguous_diffs_are_confirmable() {
        let field = || Field {
            name: "Revision".into(),
            before: Some("A".into()),
            after: Some("B".into()),
        };
        let mut v = Change {
            target: "Part A".into(),
            fields: vec![field()],
        };
        let hash = v.digest().unwrap();
        v.fields[0].after = Some("C".into());
        assert_ne!(hash, v.digest().unwrap());
        v.fields.push(field());
        assert!(v.digest().is_none());
        v.fields.pop();
        for bad in [
            "A",
            "B\nApprove",
            "\u{202e}A",
            "\u{200b}",
            "C\u{2029}D",
            &"x".repeat(161),
        ] {
            v.fields[0].after = Some(bad.into());
            assert!(v.digest().is_none());
        }
        v.fields.clear();
        assert!(v.digest().is_none());
    }
}
