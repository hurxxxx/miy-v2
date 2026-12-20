//! Read-only learning materials selected by the operator. The private catalog
//! never becomes a static web root. A route parameter cannot select a file path.
use crate::{
    State,
    auth::{BrowserPurpose, Principal},
    http::{ApiError, ApiResult},
};
use axum::{
    Extension, Json,
    extract::{Path, State as S},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path as FsPath, PathBuf};
use tokio::io::AsyncReadExt;

mod guide;
pub(crate) mod tutorial;

const MAX_FILE: u64 = 32 * 1024 * 1024;
const MAX_INDEX: u64 = 2 * 1024 * 1024;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Catalog {
    version: u8,
    items: Vec<Item>,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Demo,
    Image,
    Pdf,
    Markdown,
    Json,
    Csv,
    Text,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    id: String,
    title: String,
    summary: String,
    topic: String,
    date: String,
    kind: Kind,
    filename: String,
    size: u64,
    digest: String,
    cover: Option<String>,
    #[serde(default)]
    pages: Vec<String>,
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

impl Item {
    fn valid(&self) -> bool {
        let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
        (1..=100).contains(&self.id.len())
            && self.id.bytes().all(allowed)
            && (1..=180).contains(&self.filename.len())
            && !self.filename.starts_with('.')
            && self.filename.bytes().all(|b| allowed(b) || b == b'.')
            && (1..=MAX_FILE).contains(&self.size)
            && !self.title.trim().is_empty()
            && valid_digest(&self.digest)
            && self.cover.as_deref().is_none_or(valid_digest)
            && self.pages.iter().all(|d| valid_digest(d))
            && (self.kind == Kind::Pdf) != self.pages.is_empty()
    }

    fn summary(&self) -> Value {
        json!({"id":self.id, "title":self.title, "summary":self.summary,
            "topic":self.topic, "date":self.date, "kind":self.kind,
            "filename":self.filename, "size":self.size,
            "cover":self.cover.is_some(), "pages":self.pages.len()})
    }

    fn part(&self, part: &str) -> Option<&str> {
        match part {
            "file" => Some(&self.digest),
            "cover" => self.cover.as_deref(),
            _ => {
                let page = part.strip_prefix("page-")?.parse::<usize>().ok()?;
                self.pages.get(page.checked_sub(1)?).map(String::as_str)
            }
        }
    }
}

fn browser(p: &Principal) -> bool {
    p.browser_purpose == Some(BrowserPurpose::Portal)
        && p.delegation_id.is_none()
        && p.preview_login.is_none()
        && p.cli_session_id.is_none()
        && p.scopes.iter().any(|scope| scope == "miy.dev")
}

async fn authorize(state: &State, p: &Principal) -> ApiResult<()> {
    // Mirror the admin destination on /me/workspaces. A portal user does
    // not acquire any of the console's administration capabilities here.
    if !browser(p)
        || !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT FROM users WHERE id=$1 AND enabled AND admin)",
        )
        .bind(&p.id)
        .fetch_one(&state.pool)
        .await?
    {
        return Err(ApiError::forbidden());
    }
    Ok(())
}

fn root() -> Option<PathBuf> {
    std::env::var_os("MIY_STATE_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|path| path.join("portal-materials"))
}

fn unavailable() -> ApiError {
    ApiError::unavailable("materials_unavailable")
}

async fn read_file(path: &FsPath, limit: u64) -> std::io::Result<Vec<u8>> {
    let meta = tokio::fs::symlink_metadata(path).await?;
    if !meta.is_file() || meta.len() > limit {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    tokio::fs::File::open(path)
        .await?
        .take(limit + 1)
        .read_to_end(&mut data)
        .await?;
    if data.len() as u64 > limit {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}

async fn catalog(root: &FsPath) -> ApiResult<Catalog> {
    let bytes = match read_file(&root.join("catalog.json"), MAX_INDEX).await {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Catalog::default()),
        Err(_) => return Err(unavailable()),
    };
    let index: Catalog = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
    let mut ids = std::collections::HashSet::new();
    if index.version != 1 || !index.items.iter().all(|i| i.valid() && ids.insert(&i.id)) {
        return Err(unavailable());
    }
    Ok(index)
}

pub async fn list(
    S(state): S<State>,
    Extension(p): Extension<Principal>,
) -> ApiResult<Json<Value>> {
    authorize(&state, &p).await?;
    let Some(dir) = root() else {
        return Ok(Json(json!({"items": []})));
    };
    let index = catalog(&dir).await?;
    let mut result = json!({"items": index.items.iter().map(Item::summary).collect::<Vec<_>>() });
    if let Some(guide) = guide::load(&dir, &index).await {
        result["guide"] = json!(guide);
    }
    Ok(Json(result))
}

pub async fn content(
    S(state): S<State>,
    Extension(p): Extension<Principal>,
    Path((id, part)): Path<(String, String)>,
) -> ApiResult<Response> {
    authorize(&state, &p).await?;
    serve(&root().ok_or_else(ApiError::not_found)?, &id, &part).await
}

async fn serve(root: &FsPath, id: &str, part: &str) -> ApiResult<Response> {
    let index = catalog(root).await?;
    let item = index
        .items
        .iter()
        .find(|i| i.id == id)
        .ok_or_else(ApiError::not_found)?;
    let digest = item.part(part).ok_or_else(ApiError::not_found)?;
    let bytes = read_file(&root.join("objects").join(digest), MAX_FILE)
        .await
        .map_err(|_| unavailable())?;
    if hex::encode(Sha256::digest(&bytes)) != digest
        || (part == "file" && bytes.len() as u64 != item.size)
    {
        return Err(unavailable());
    }
    // Only raster previews render directly. Even the approved interactive
    // documents are inert downloads on the portal origin.
    let mime = if part == "file" {
        "application/octet-stream"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else {
        return Err(unavailable());
    };
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    if part == "file" {
        let attachment = format!("attachment; filename=\"{}\"", item.filename);
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&attachment).map_err(|_| unavailable())?,
        );
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox; frame-ancestors 'none'"),
    );
    headers.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser_boundary::{Access, access, allowed};
    use axum::http::{Method, StatusCode};
    use uuid::Uuid;

    #[test]
    fn only_the_production_browser_can_request_a_material() {
        for path in ["/api/v1/me/materials", "/api/v1/me/materials/{id}/{part}"] {
            for method in [Method::GET, Method::HEAD] {
                let rule = access(path, &method).unwrap();
                assert_eq!(rule, Access::ProductionPortalBrowser);
                assert!(allowed(rule, BrowserPurpose::Portal, false, false));
                assert!(!allowed(rule, BrowserPurpose::Portal, true, false));
                assert!(!allowed(rule, BrowserPurpose::DevPortal, false, false));
                assert!(!allowed(rule, BrowserPurpose::Console, false, false));
            }
            for method in [Method::POST, Method::PUT, Method::DELETE, Method::PATCH] {
                assert!(access(path, &method).is_none());
            }
        }
        let p = Principal {
            direct_browser: false,
            browser_purpose: Some(BrowserPurpose::Portal),
            preview_login: None,
            cli_session_id: None,
            delegation_id: None,
            id: "viewer".into(),
            scopes: vec!["miy.dev".into()],
            csrf: None,
            development: false,
        };
        assert!(browser(&p));
        assert!(!browser(&Principal {
            scopes: Vec::new(),
            ..p.clone()
        }));
        assert!(!browser(&Principal {
            browser_purpose: None,
            ..p.clone()
        }));
        assert!(!browser(&Principal {
            cli_session_id: Some(Uuid::new_v4()),
            ..p.clone()
        }));
        assert!(!browser(&Principal {
            delegation_id: Some(Uuid::new_v4()),
            ..p.clone()
        }));
        assert!(!browser(&Principal {
            preview_login: Some(Uuid::new_v4()),
            ..p
        }));
    }

    #[tokio::test]
    async fn only_catalogued_verified_bytes_are_served_and_html_is_inert() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let bytes = b"<p>example</p>";
        let digest = hex::encode(Sha256::digest(bytes));
        let objects = root.join("objects");
        std::fs::create_dir(&objects).unwrap();
        let object = objects.join(&digest);
        std::fs::write(&object, bytes).unwrap();
        let item = json!({"id":"example","title":"Example","summary":"","topic":"demo",
            "date":"2026-12-01","kind":"demo","filename":"example.html","size":bytes.len(),"digest":digest});
        let path = root.join("catalog.json");
        std::fs::write(&path, json!({"version":1,"items":[item]}).to_string()).unwrap();
        let response = serve(root, "example", "file").await.unwrap();
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/octet-stream"
        );
        assert!(
            response.headers()[header::CONTENT_DISPOSITION]
                .to_str()
                .unwrap()
                .starts_with("attachment;")
        );
        assert!(
            response.headers()[header::CACHE_CONTROL]
                .to_str()
                .unwrap()
                .contains("no-store")
        );
        assert!(
            response.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains("sandbox")
        );
        assert!(
            !catalog(root).await.unwrap().items[0]
                .summary()
                .to_string()
                .contains(&digest)
        );
        for (id, part) in [
            ("../anything", "file"),
            ("example", "cover"),
            ("example", "page-0"),
            ("example", "page-1"),
            ("example", ".."),
            ("example", digest.as_str()),
        ] {
            assert_eq!(
                serve(root, id, part).await.unwrap_err().status,
                StatusCode::NOT_FOUND
            );
        }
        let mut unsafe_cover = item.clone();
        unsafe_cover["cover"] = json!(digest);
        std::fs::write(
            &path,
            json!({"version":1,"items":[unsafe_cover]}).to_string(),
        )
        .unwrap();
        assert_eq!(
            serve(root, "example", "cover").await.unwrap_err().status,
            StatusCode::SERVICE_UNAVAILABLE
        );
        std::fs::write(&object, b"modified").unwrap();
        assert_eq!(
            serve(root, "example", "file").await.unwrap_err().status,
            StatusCode::SERVICE_UNAVAILABLE
        );
        std::fs::write(&path, json!({"version":1,"items":[item,item]}).to_string()).unwrap();
        assert!(catalog(root).await.is_err());
        let mut invalid = item;
        invalid["digest"] = json!("../other");
        std::fs::write(&path, json!({"version":1,"items":[invalid]}).to_string()).unwrap();
        assert!(catalog(root).await.is_err());
    }

    #[test]
    fn pdf_indexes_are_one_based_and_bounded() {
        let page = "3".repeat(64);
        let item: Item =
            serde_json::from_value(json!({"id":"manual","title":"Manual","summary":"",
            "topic":"docs","date":"2026-12-01","kind":"pdf","filename":"manual.pdf",
            "size":120,"digest":"2".repeat(64),"cover":page,"pages":[page]}))
            .unwrap();
        assert!(item.valid());
        assert_eq!(item.part("cover"), Some(page.as_str()));
        assert_eq!(item.part("page-1"), Some(page.as_str()));
        for part in [
            "page-0",
            "page--1",
            "page-2",
            "page-1.pdf",
            "page-18446744073709551616",
        ] {
            assert!(item.part(part).is_none());
        }
    }
}
