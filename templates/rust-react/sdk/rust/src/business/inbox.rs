//! Consume notifications inside the consumer app's own transaction.
//! Only identifiers and change metadata cross this boundary. Fetch current
//! record values separately with a caller authorized for the provider.
use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::{Postgres, Transaction, types::Json};
use uuid::Uuid;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub event_id: Uuid,
    pub resource: String,
    pub record_id: Uuid,
    pub revision: i64,
    pub action: String,
    pub time: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct Notification {
    pub origin: Uuid,
    pub subscription: Uuid,
    pub change: Change,
}

/// Claim one pending notification. Commit only after applying any local
/// work in the same transaction. Rollback returns the notification to the
/// queue. Consumers must handle out-of-order or superseded revisions.
pub async fn take(tx: &mut Transaction<'_, Postgres>) -> Result<Option<Notification>, sqlx::Error> {
    let row: Option<(Uuid, Uuid, Json<Change>)> = sqlx::query_as(
        "WITH pending AS (
            SELECT origin,event_id,subscription FROM app.miy_inbox
            WHERE processed_at IS NULL ORDER BY received_at,event_id,origin,subscription
            LIMIT 1 FOR UPDATE SKIP LOCKED
         )
         UPDATE app.miy_inbox i SET processed_at=clock_timestamp()
         FROM pending p
         WHERE (i.origin,i.event_id,i.subscription)=(p.origin,p.event_id,p.subscription)
         RETURNING i.origin,i.subscription,i.event",
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(
        row.map(|(origin, subscription, Json(change))| Notification {
            origin,
            subscription,
            change,
        }),
    )
}
