//! Wire types used by generated import helpers. Record projections always
//! respect the current connection, which can expose a subset of the schema.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record<T> {
    pub id: Uuid,
    pub revision: i64,
    pub data: T,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct History {
    pub revision: i64,
    pub action: String,
    pub at: chrono::DateTime<chrono::Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileVersion {
    pub version: i64,
    pub name: String,
    pub size: i64,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileLink {
    pub url: String,
    pub authenticated_path: String,
    pub expires_at: chrono::DateTime<chrono::Utc>,
    pub version: i64,
    pub requires_authentication: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub id: Uuid,
    pub revision: i64,
    pub request_id: Uuid,
    pub status: String,
    pub replayed: bool,
    pub file_version: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Get {
    pub id: Uuid,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Versions {
    pub id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionPage<T> {
    pub items: Vec<T>,
    pub next_before: Option<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Search<T> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub descending: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Download {
    pub id: Uuid,
    pub version: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Create<T> {
    pub values: T,
    pub request_id: Uuid,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub id: Uuid,
    pub revision: i64,
    pub request_id: Uuid,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Update<T> {
    #[serde(flatten)]
    pub change: Change,
    pub values: T,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attach {
    #[serde(flatten)]
    pub change: Change,
    pub file_id: Uuid,
}
