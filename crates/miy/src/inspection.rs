//! Read-only administrator surface. A direct portal session can inspect one
//! installation at a time, including older apps. No app code, frame token, Use
//! grant, file capability or caller-supplied database identifier is involved.
mod data;
mod fields;

use crate::{
    State,
    app_calls::Origin,
    auth::Principal,
    http::{ApiError, ApiResult},
    policy::{self, AppAction},
};
use axum::{
    Extension, Json,
    extract::{Path, State as S},
    http::HeaderMap,
    response::Response,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

const PAGE: i64 = 25;

#[derive(Deserialize)]
#[serde(tag = "view", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum View {
    Overview {},
    Rows {
        table: u32,
        #[serde(default)]
        page: u32,
        #[serde(default)]
        query: String,
    },
    Field {
        table: u32,
        row: String,
        column: i16,
        part: u32,
    },
    Record {
        table: u32,
        row: String,
    },
    Files {
        #[serde(default)]
        page: u32,
        #[serde(default)]
        query: String,
    },
}

fn filter(query: &str) -> ApiResult<&str> {
    let q = query.trim();
    if q.chars().count() > 120 || q.chars().any(char::is_control) {
        return Err(ApiError::bad("invalid_inspection_filter"));
    }
    Ok(q)
}

struct Target<'a> {
    p: &'a Principal,
    digest: String,
    installation: Uuid,
    release: Uuid,
    app: String,
    environment: &'static str,
    // A database can be absent while an app still has attachments.
    resource: Option<Uuid>,
}

impl<'a> Target<'a> {
    async fn check(
        s: &State,
        p: &'a Principal,
        origin: Option<Extension<Origin>>,
        installation: Uuid,
        release: Uuid,
    ) -> ApiResult<Self> {
        let env = p
            .browser_purpose
            .and_then(|purpose| purpose.environment())
            .filter(|env| p.direct_portal(env))
            .ok_or_else(ApiError::forbidden)?;
        let origin = origin
            .filter(|o| o.kind == "browser")
            .ok_or_else(ApiError::forbidden)?
            .0;
        let row = sqlx::query(
            "SELECT i.app_id,d.id AS resource FROM installations i
             LEFT JOIN db_resources d ON i.id=d.installation_id AND i.app_id=d.app_id
                AND i.environment=d.environment AND i.db_status='ready' AND d.status='ready'
             WHERE i.id=$1 AND i.release_id=$2 AND i.environment=$3 AND i.runtime_status<>'removed'
             AND EXISTS (SELECT FROM sessions WHERE id_hash=$4 AND user_id=$5 AND impersonator_user_id IS NULL
                 AND browser_purpose=$6 AND expires_at>clock_timestamp() AND created_at>clock_timestamp()-interval '8 hours')"
        ).bind(installation).bind(release).bind(env).bind(&origin.digest).bind(&p.id)
         .bind(p.browser_purpose.map(|v| v.as_str())).fetch_optional(&s.pool).await?
         .ok_or_else(ApiError::forbidden)?;
        let app: String = row.get("app_id");
        policy::require(s, p, &app, env, AppAction::Inspect).await?;
        Ok(Self {
            p,
            digest: origin.digest,
            installation,
            release,
            app,
            environment: env,
            resource: row.get("resource"),
        })
    }

    /// Recheck after the possibly slow app DB/file read, before returning any
    /// bytes. Losing a role, session, installation, release or database binding
    /// cancels the read. Successful disclosure requires a committed audit row.
    async fn disclose(
        &self,
        s: &State,
        action: &str,
        detail: &str,
        database: bool,
    ) -> ApiResult<()> {
        let mut tx = policy::Write::begin(&s.pool)
            .await?
            .decide(self.p, &self.app, self.environment, AppAction::Inspect)
            .await?;
        let live = sqlx::query(
            "SELECT 1 FROM sessions s JOIN installations i ON i.id=$1
             WHERE s.id_hash=$2 AND s.user_id=$3 AND s.browser_purpose=$4 AND s.impersonator_user_id IS NULL
             AND s.expires_at>clock_timestamp() AND s.created_at>clock_timestamp()-interval '8 hours'
             AND i.release_id=$5 AND i.app_id=$6 AND i.environment=$7 AND i.runtime_status<>'removed'
             AND NOT EXISTS(SELECT FROM app_controls c WHERE c.app_id=i.app_id AND c.disabled)
             FOR SHARE OF s,i"
        ).bind(self.installation).bind(&self.digest).bind(&self.p.id)
         .bind(self.p.browser_purpose.map(|v|v.as_str())).bind(self.release).bind(&self.app)
         .bind(self.environment).fetch_optional(&mut *tx).await?;
        if live.is_none() || crate::accounts::reset_pending(&mut tx, &self.p.id).await? {
            return Err(ApiError::forbidden());
        }
        if database && let Some(resource) = self.resource {
            let bound = sqlx::query(
                "SELECT 1 FROM db_resources d JOIN installations i ON d.installation_id=i.id
                 WHERE d.id=$1 AND i.id=$2 AND d.app_id=i.app_id AND d.environment=i.environment
                 AND i.db_status='ready' AND d.status='ready' AND NOT EXISTS(
                    SELECT FROM admin_database_inventory a WHERE a.internal_app=i.app_id AND a.environment=i.environment
                    AND (archive_state<>'restored' OR classification IN ('mismatch','missing','archive_only')))
                 FOR SHARE OF d"
            ).bind(resource).bind(self.installation).fetch_optional(&mut *tx).await?;
            if bound.is_none() {
                return Err(ApiError::forbidden());
            }
        }
        let target = format!(
            "{} / {} / {} / {}{}",
            self.app, self.environment, self.installation, self.release, detail
        );
        crate::audit::record(&mut tx, &self.p.id, action, &target).await?;
        tx.commit().await
    }
}

pub(super) async fn read(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    origin: Option<Extension<Origin>>,
    Path((installation, release)): Path<(Uuid, Uuid)>,
    Json(view): Json<View>,
) -> ApiResult<Json<Value>> {
    let target = Target::check(&s, &p, origin, installation, release).await?;
    let (action, detail, response, database) = match &view {
        View::Overview {} => {
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM app_files WHERE installation_id=$1 AND status IN ('ready','attached')"
            ).bind(installation).fetch_one(&s.pool).await?;
            let catalog = if target.resource.is_some() {
                // Keep file inspection available if the app database is offline.
                data::read(&s, &target, &view).await.ok()
            } else {
                None
            };
            let database = catalog.is_some();
            (
                "inspection.open",
                String::new(),
                json!({"tables":catalog,"fileCount":count}),
                database,
            )
        }
        View::Rows { table, page, .. } => (
            "inspection.rows",
            format!(" / {table} / page {}", i64::from(*page) + 1),
            data::read(&s, &target, &view).await?,
            true,
        ),
        View::Field {
            table,
            row,
            column,
            part,
        } => (
            "inspection.field",
            format!(
                " / {table} / {row} / column {column} / part {}",
                i64::from(*part) + 1
            ),
            data::read(&s, &target, &view).await?,
            true,
        ),
        View::Record { table, row } => (
            "inspection.record",
            format!(" / {table} / {row}"),
            data::read(&s, &target, &view).await?,
            true,
        ),
        View::Files { page, query } => (
            "inspection.files",
            format!(" / page {}", i64::from(*page) + 1),
            files(&s, installation, *page, filter(query)?).await?,
            false,
        ),
    };
    target.disclose(&s, action, &detail, database).await?;
    Ok(Json(response))
}

async fn files(s: &State, installation: Uuid, page: u32, query: &str) -> ApiResult<Value> {
    let rows = sqlx::query(
        "SELECT id,name,size,mime,status,created_at,corrupt_at IS NOT NULL AS corrupt
         FROM app_files WHERE installation_id=$1 AND status IN ('ready','attached')
           AND ($2='' OR strpos(lower(name),lower($2))>0 OR id::text=$2)
         ORDER BY created_at DESC,id DESC LIMIT $3 OFFSET $4",
    )
    .bind(installation)
    .bind(query)
    .bind(PAGE + 1)
    .bind(PAGE * i64::from(page))
    .fetch_all(&s.pool)
    .await?;
    let items: Vec<_> = rows.iter().take(PAGE as usize).map(|row| json!({
        "id":row.get::<Uuid,_>("id"),"name":row.get::<&str,_>("name"),
        "size":row.get::<i64,_>("size"),"mime":row.get::<&str,_>("mime"),
        "attached":row.get::<&str,_>("status")=="attached","corrupt":row.get::<bool,_>("corrupt"),
        "createdAt":row.get::<DateTime<Utc>,_>("created_at"),
    })).collect();
    Ok(json!({"items":items,"more":rows.len()>PAGE as usize}))
}

pub(super) async fn download(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    origin: Option<Extension<Origin>>,
    Path((installation, release, file)): Path<(Uuid, Uuid, Uuid)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    // Only a link followed from the portal itself. App frames are same-site
    // but cross-origin. No query token and no transferable download URL.
    if headers.get("sec-fetch-site").and_then(|h| h.to_str().ok()) != Some("same-origin") {
        return Err(ApiError::forbidden());
    }
    let target = Target::check(&s, &p, origin, installation, release).await?;
    let response = crate::storage::inspection_download(&s, installation, file, &headers).await?;
    target
        .disclose(&s, "inspection.download", &format!(" / {file}"), false)
        .await?;
    Ok(response)
}
