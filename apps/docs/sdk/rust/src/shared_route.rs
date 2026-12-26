//! Used by Core and the SDK before URL parsing. Route segments are canonical
//! ASCII identifiers. Send free text, including Unicode, as query parameters.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Access {
    Shared,
    Common,
}

pub(crate) fn route(path: &str, method: &str) -> Option<Access> {
    let mut segments = path.strip_prefix('/')?.split('/');
    let access = match (segments.next()?, method) {
        ("shared", "GET" | "POST" | "PUT" | "PATCH" | "DELETE") => Access::Shared,
        ("common", "GET") => Access::Common,
        _ => return None,
    };
    let version = segments.next()?.strip_prefix('v')?;
    if version.starts_with('0')
        || !version.bytes().all(|c| c.is_ascii_digit())
        || version.parse::<u32>().is_err()
        || path.len() > 2048
    {
        return None;
    }
    let valid = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
    };
    (valid(segments.next()?) && segments.all(valid)).then_some(access)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_versioned_paths_and_explicit_verbs() {
        assert_eq!(route("/shared/v17/item/AX.2", "GET"), Some(Access::Shared));
        assert_eq!(route("/common/v2/codes", "GET"), Some(Access::Common));
        for method in ["POST", "PUT", "PATCH", "DELETE"] {
            assert_eq!(route("/shared/v1/items", method), Some(Access::Shared));
            assert_eq!(route("/common/v1/items", method), None);
        }
        for method in ["HEAD", "OPTIONS", "TRACE", "CONNECT"] {
            assert_eq!(route("/shared/v1/items", method), None);
        }
        for path in [
            "/v1/internal",
            "/common/v0/x",
            "/common/v01/x",
            "/shared/v/x",
            "/shared/v+2/x",
            "/shared/v1",
            "/shared/v1/",
            "/shared/v1/x//b",
            "/shared/v1//",
            "//shared/v1/x",
            "/shared/v1/./x",
            "/common/v1/../private",
            "/shared/v1/%252e%252e/private",
            "/shared/v1/x%2Fy",
            "/shared/v1/x%5cy",
            "/shared/v1/x\\y",
            "/common/v1/x;y",
            "/shared/v1/items#x",
            "/shared/v1/x?y",
        ] {
            assert_eq!(route(path, "GET"), None, "{path}");
        }
    }
}
