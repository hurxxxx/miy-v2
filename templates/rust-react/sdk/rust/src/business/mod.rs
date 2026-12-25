//! Provider-owned records. Both direct application calls and managed business
//! calls use the same row policy, field validation and transaction boundary.
pub mod dto;
pub mod generate;
pub mod inbox;
pub mod model;
mod records;
use crate::Identity;
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use model::{Access, Model, Resource};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Row};
use std::{collections::BTreeSet, sync::Arc};
use uuid::Uuid;

type Result<T> = std::result::Result<T, Failure>;
#[derive(Debug)]
struct Failure(StatusCode, &'static str);
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":{"code":self.1}}))).into_response()
    }
}
impl From<sqlx::Error> for Failure {
    fn from(_: sqlx::Error) -> Self {
        Self(
            StatusCode::SERVICE_UNAVAILABLE,
            "business_database_unavailable",
        )
    }
}
fn invalid() -> Failure {
    Failure(StatusCode::BAD_REQUEST, "invalid_business_input")
}
fn denied() -> Failure {
    Failure(StatusCode::FORBIDDEN, "business_access_denied")
}
fn absent() -> Failure {
    Failure(StatusCode::NOT_FOUND, "record_unavailable")
}
fn stale() -> Failure {
    Failure(StatusCode::PRECONDITION_FAILED, "record_changed")
}
fn conflict(code: &'static str) -> Failure {
    Failure(StatusCode::CONFLICT, code)
}
fn uuid(v: &Value) -> Result<Uuid> {
    v.as_str().and_then(|s| s.parse().ok()).ok_or_else(invalid)
}
fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[derive(Clone)]
struct Provider {
    pool: PgPool,
    model: Model,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Command {
    resource: String,
    operation: String,
    mode: String,
    connection: String,
    fields: BTreeSet<String>,
    #[serde(default)]
    record_ids: Vec<Uuid>,
    #[serde(default)]
    external: bool,
    input: Value,
    #[serde(default)]
    asset: Option<Value>,
}

pub(crate) async fn mount(api: Router) -> anyhow::Result<Router> {
    // The SDK ships inside an app bundle. Compile the exact contract that
    // the builder indexed. A custom app router cannot forget to mount it.
    let model = Model::parse(include_bytes!("../../../../src/business.json"))?;
    if model.resources.is_empty() && model.imports.is_empty() {
        return Ok(api);
    }
    let pool = crate::database().await?;
    // Verify the managed migration and the local database boundary without
    // reading any records. Dynamic DDL cannot silently opt a table into sharing.
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT tablename::text FROM pg_catalog.pg_tables WHERE schemaname='app'",
    )
    .fetch_all(&pool)
    .await?;
    let required_tables = [
        "miy_records",
        "miy_history",
        "miy_change_receipts",
        "miy_record_files",
        "miy_inbox",
        "miy_outbox",
    ];
    anyhow::ensure!(
        required_tables
            .iter()
            .all(|name| tables.iter().any(|v| v == name)),
        "missing_business_migration"
    );
    // A newer release can have added tables to this same development
    // database. Raw tables never participate in this router, including
    // during a rollback to a previous release.
    let provider = Arc::new(Provider { pool, model });
    let business = Router::new()
        .route("/_miy/business", post(managed))
        .route("/resources/{resource}/{operation}", post(local))
        .layer(axum::extract::DefaultBodyLimit::max(192 * 1024))
        .layer(Extension(provider));
    Ok(api.merge(business))
}

async fn local(
    Extension(p): Extension<Arc<Provider>>,
    Extension(actor): Extension<Identity>,
    Path((resource, operation)): Path<(String, String)>,
    Json(input): Json<Value>,
) -> Result<Json<Value>> {
    if !actor.context.interactive
        || actor.context.platform
        || actor.context.business.is_some()
        || !actor.context.callers.is_empty()
    {
        return Err(denied());
    }
    let r = p.model.resources.get(&resource).ok_or_else(absent)?;
    if matches!(operation.as_str(), "attach" | "download") {
        model::validate_input(r, &operation, &r.fields.keys().cloned().collect(), &input)
            .map_err(|_| invalid())?;
        return actor
            .call(
                &crate::app_suffix("self", &format!("{resource}/{operation}"))
                    .map_err(|_| invalid())?,
                reqwest::Method::POST,
                Some(&input),
            )
            .await
            .map(Json)
            .map_err(|err| {
                Failure(
                    err.status
                        .and_then(|s| StatusCode::from_u16(s).ok())
                        .unwrap_or(StatusCode::SERVICE_UNAVAILABLE),
                    err.code,
                )
            });
    }
    let cmd = Command {
        resource,
        operation,
        mode: "invoke".into(),
        connection: "self".into(),
        record_ids: vec![],
        fields: r.fields.keys().cloned().collect(),
        input,
        asset: None,
        external: false,
    };
    dispatch(&p, &actor, &cmd).await.map(Json)
}

async fn managed(
    Extension(p): Extension<Arc<Provider>>,
    Extension(actor): Extension<Identity>,
    body: Bytes,
) -> Result<Json<Value>> {
    if actor.context.business.as_ref() != Some(&digest(&body))
        || actor.context.platform
        || actor.admin
        || actor.is_app_owner()
        || actor.delegation_token().is_some()
    {
        return Err(denied());
    }
    let cmd: Command = serde_json::from_slice(&body).map_err(|_| invalid())?;
    if cmd.connection.is_empty() || cmd.connection == "self" {
        return Err(denied());
    }
    if cmd.mode.contains('.') {
        return platform(&p, &cmd).await.map(Json);
    }
    let r = p.model.resources.get(&cmd.resource).ok_or_else(absent)?;
    if !cmd.fields.is_subset(&r.shareable(cmd.external)) {
        return Err(denied());
    }
    dispatch(&p, &actor, &cmd).await.map(Json)
}

async fn dispatch(p: &Provider, actor: &Identity, c: &Command) -> Result<Value> {
    let r = p.model.resources.get(&c.resource).ok_or_else(absent)?;
    model::validate_input(r, &c.operation, &c.fields, &c.input).map_err(|_| invalid())?;
    if !c.record_ids.is_empty()
        && c.operation != "search"
        && (c.operation == "create" || !c.record_ids.contains(&uuid(&c.input["id"])?))
    {
        return Err(denied());
    }
    let write = model::is_write(&c.operation);
    if !matches!(
        (write, c.mode.as_str()),
        (false, "invoke") | (true, "prepare" | "commit" | "status")
    ) && c.connection != "self"
    {
        return Err(denied());
    }
    let mut tx = p.pool.begin().await?;
    sqlx::query("SET LOCAL statement_timeout='4s'")
        .execute(&mut *tx)
        .await?;
    let result = if write {
        records::change(&mut tx, actor, c, r, &p.model).await?
    } else {
        records::read(&mut tx, actor, c, r).await?
    };
    if c.mode == "prepare" {
        tx.rollback().await?;
    } else {
        tx.commit().await?;
    }
    Ok(result)
}

/// Core's own upkeep. It signs the whole command, so no app or client can ask.
async fn platform(p: &Provider, c: &Command) -> Result<Value> {
    let since = || {
        serde_json::from_value::<chrono::DateTime<chrono::Utc>>(c.input["since"].clone())
            .map_err(|_| invalid())
    };
    match c.mode.as_str() {
        "events.prune" => {
            let pruned = sqlx::query(
                "DELETE FROM app.miy_outbox WHERE event_id IN (
                   SELECT event_id FROM app.miy_outbox
                   WHERE delivered_at < now()-interval '1 day'
                      OR occurred_at < least($1,now()-interval '1 day')
                   ORDER BY occurred_at LIMIT 2000
                )",
            )
            .bind(since()?)
            .execute(&p.pool)
            .await?;
            Ok(json!({"pruned":pruned.rows_affected()}))
        }
        "events.pull" => {
            let events: Vec<Value> = sqlx::query_scalar(
                "SELECT jsonb_build_object('eventId',event_id,'resource',resource,'recordId',id,
                'revision',revision,'action',action,'time',occurred_at) FROM app.miy_outbox
                WHERE delivered_at IS NULL AND occurred_at>=$1 ORDER BY occurred_at,event_id LIMIT 50",
            ).bind(since()?)
            .fetch_all(&p.pool)
            .await?;
            Ok(json!({"items":events}))
        }
        "events.ack" => {
            let ids: Vec<Uuid> =
                serde_json::from_value(c.input["eventIds"].clone()).map_err(|_| invalid())?;
            if ids.len() > 50 {
                return Err(invalid());
            }
            sqlx::query("UPDATE app.miy_outbox SET delivered_at=clock_timestamp() WHERE event_id=ANY($1) AND delivered_at IS NULL")
                .bind(ids).execute(&p.pool).await?;
            Ok(json!({"acknowledged":true}))
        }
        "events.deliver" => {
            let subscription = uuid(&c.input["subscription"])?;
            let origin = uuid(&c.input["origin"])?;
            let event = &c.input["event"];
            let id = uuid(&event["eventId"])?;
            let result=sqlx::query("INSERT INTO app.miy_inbox(origin,event_id,subscription,event) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
                .bind(origin).bind(id).bind(subscription).bind(event).execute(&p.pool).await?;
            Ok(json!({"received":true,"duplicate":result.rows_affected()==0}))
        }
        // Asked before Core reclaims an upload whose commit gave no answer.
        "files.attached" => {
            let ids: Vec<Uuid> =
                serde_json::from_value(c.input["fileIds"].clone()).map_err(|_| invalid())?;
            if ids.len() > 50 {
                return Err(invalid());
            }
            let attached: Vec<Uuid> = sqlx::query_scalar(
                "SELECT file_id FROM app.miy_record_files WHERE file_id=ANY($1)",
            )
            .bind(ids)
            .fetch_all(&p.pool)
            .await?;
            Ok(json!({"fileIds":attached}))
        }
        _ => Err(invalid()),
    }
}
