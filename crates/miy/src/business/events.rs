//! At-least-once delivery to explicitly approved same-environment inboxes.
//! Core takes an event over from the producer's outbox once and keeps a row per
//! subscription until that consumer has it. A consumer that cannot receive
//! holds back its own rows only.
//! Consumers deduplicate the event transactionally. No egress webhooks.
use super::*;
use chrono::{DateTime, Utc};
use futures_util::{StreamExt, stream};
use std::collections::BTreeMap;
use tokio::time::Instant;

const BATCH: usize = 50;
/// The longest one producer or consumer keeps its place in a round.
const TURN: Duration = Duration::from_secs(2);
/// How long the use of connections stays on record, as long as notifications.
const ACCESS_DAYS: i32 = 90;

pub(crate) async fn tick(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM business_changes WHERE expires_at<now()-interval '1 day'")
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM business_downloads WHERE expires_at<=now()")
        .execute(pool)
        .await?;
    let producers:Vec<(Uuid,Uuid,DateTime<Utc>)>=sqlx::query_as(
        "SELECT i.id,i.release_id,min(c.created_at)
        FROM installations i JOIN business_connections c ON c.installation_id=i.id AND c.environment=i.environment
        WHERE i.runtime_status='running' AND i.desired_state='running' AND c.subscribe
          AND NOT EXISTS(SELECT FROM app_controls ac WHERE ac.app_id=i.app_id AND ac.disabled)
          AND c.channel='app' AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
        GROUP BY i.id,i.release_id")
        .fetch_all(pool).await?;
    stream::iter(producers)
        .for_each_concurrent(4, |(inst, release, since)| async move {
            if collect(pool, inst, release, since).await.is_err() {
                tracing::warn!(event="business_events_pending",%inst);
            }
        })
        .await;
    let waiting: Vec<Uuid> = sqlx::query_scalar(
        "SELECT c.id FROM business_connections c JOIN installations i ON i.id=c.installation_id
        CROSS JOIN LATERAL (SELECT retry_at FROM business_delivery WHERE connection_id=c.id
            ORDER BY occurred_at,event_id LIMIT 1) next
        WHERE i.runtime_status='running' AND i.desired_state='running'
          AND NOT EXISTS(SELECT FROM app_controls ac WHERE ac.app_id=i.app_id AND ac.disabled)
          AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
          AND (next.retry_at IS NULL OR next.retry_at<=now())",
    )
    .fetch_all(pool)
    .await?;
    stream::iter(waiting)
        .for_each_concurrent(8, |connection| async move {
            if deliver(pool, connection).await.is_err() {
                tracing::warn!(event="business_delivery_pending",%connection);
            }
        })
        .await;
    Ok(())
}

// Bound provider-side queues even when an app has no subscriptions. Only
// remove acknowledged events or events older than *every* active approval.
// An offline or slow consumer must be able to catch up without a time limit.
pub(crate) async fn prune(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "DELETE FROM business_delivery d USING business_connections c WHERE d.connection_id=c.id
        AND (c.revoked_at IS NOT NULL OR c.expires_at<=now())",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "DELETE FROM business_access WHERE created_at<clock_timestamp()-make_interval(days=>$1)",
    )
    .bind(ACCESS_DAYS)
    .execute(pool)
    .await?;
    let providers: Vec<(Uuid,Uuid,DateTime<Utc>)> = sqlx::query_as(
        "SELECT i.id,i.release_id,coalesce(min(c.created_at),now()) FROM installations i
         JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
         LEFT JOIN business_connections c ON c.installation_id=i.id AND c.environment=i.environment
            AND c.subscribe AND c.channel='app' AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
         WHERE i.runtime_status='running' AND i.desired_state='running'
            AND NOT EXISTS(SELECT FROM app_controls ac WHERE ac.app_id=i.app_id AND ac.disabled)
            AND r.business_contract->'model'->'resources' <> '{}'::jsonb
         GROUP BY i.id,i.release_id").fetch_all(pool).await?;
    stream::iter(providers)
        .for_each_concurrent(2, |(id, release, since)| async move {
            if exchange(pool, id, release, "events.prune", json!({"since":since}))
                .await
                .is_err()
            {
                tracing::warn!(event="business_prune_retry", %id);
            }
        })
        .await;
    Ok(())
}

async fn exchange(
    pool: &PgPool,
    id: Uuid,
    release: Uuid,
    mode: &str,
    input: Value,
) -> ApiResult<Value> {
    transport::send(pool,"platform:events",id,release,json!({
        "connection":"events","mode":mode,"resource":"","operation":"","fields":[],"external":false,"input":input
    })).await
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Event {
    event_id: Uuid,
    resource: String,
    record_id: Uuid,
    revision: i64,
    action: String,
    time: DateTime<Utc>,
}

/// The provider's resource, its approved fields and its approved operations,
/// while a subscription to it is still what an administrator reviewed.
type Subscribed = (Resource, BTreeSet<String>, BTreeSet<String>);
fn subscribed(row: &sqlx::postgres::PgRow) -> ApiResult<Option<Subscribed>> {
    let Some(spec) = row.get::<Option<Value>, _>("spec") else {
        return Ok(None);
    };
    let resource: Resource = serde_json::from_value(spec)?;
    Ok(grants::approved(row, &resource)
        .filter(|_| resource.read == model::Access::Workspace)
        .map(|(fields, operations)| (resource, fields, operations)))
}

/// The producer forgets an event only after every current subscription has its
/// own row here. A lost acknowledgement repeats this step without a gap.
async fn collect(
    pool: &PgPool,
    installation: Uuid,
    release: Uuid,
    since: DateTime<Utc>,
) -> ApiResult<()> {
    let until = Instant::now() + TURN;
    loop {
        let batch = exchange(
            pool,
            installation,
            release,
            "events.pull",
            json!({"since":since}),
        )
        .await?;
        let events: Vec<Event> =
            serde_json::from_value(batch["items"].clone()).map_err(|_| unavailable())?;
        if events.len() > BATCH
            || events.iter().any(|e| {
                !model::identifier(&e.resource) || !model::identifier(&e.action) || e.revision < 1
            })
        {
            return Err(unavailable());
        }
        if events.is_empty() {
            return Ok(());
        }
        let subscriptions=sqlx::query("SELECT c.id,c.resource,c.contract_hash,c.fields,c.operations,c.record_ids,c.created_at,
            r.business_contract->'model'->'resources'->c.resource AS spec
            FROM business_connections c JOIN installations i ON i.id=c.installation_id AND i.environment=c.environment
            JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
            JOIN apps a ON a.app_instance_id::text=c.client
            WHERE c.installation_id=$1 AND i.release_id=$2 AND c.channel='app' AND c.subscribe
              AND c.operations @> ARRAY['get']::text[] AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())")
            .bind(installation).bind(release).fetch_all(pool).await?;
        let (mut connections, mut ids, mut times, mut bodies) = (vec![], vec![], vec![], vec![]);
        for row in subscriptions {
            if subscribed(&row)?.is_none() {
                continue;
            }
            let records: Vec<Uuid> = row.get("record_ids");
            for e in events.iter().filter(|e| {
                e.resource == row.get::<&str, _>("resource")
                    && e.time >= row.get::<DateTime<Utc>, _>("created_at")
                    && (records.is_empty() || records.contains(&e.record_id))
            }) {
                connections.push(row.get::<Uuid, _>("id"));
                ids.push(e.event_id);
                times.push(e.time);
                bodies.push(json!(e));
            }
        }
        sqlx::query(
            "INSERT INTO business_delivery(connection_id,event_id,occurred_at,event)
            SELECT * FROM unnest($1::uuid[],$2::uuid[],$3::timestamptz[],$4::jsonb[]) ON CONFLICT DO NOTHING",
        )
        .bind(connections)
        .bind(ids)
        .bind(times)
        .bind(bodies)
        .execute(pool)
        .await?;
        let taken = events.iter().map(|e| e.event_id).collect::<Vec<_>>();
        let result = exchange(
            pool,
            installation,
            release,
            "events.ack",
            json!({"eventIds":taken}),
        )
        .await?;
        if result["acknowledged"] != true {
            return Err(unavailable());
        }
        if events.len() < BATCH || Instant::now() >= until {
            return Ok(());
        }
    }
}

/// The consumer's running release still has to import this resource.
/// The transport checks the consumer, so recheck the producer here as well.
async fn recipient(pool: &PgPool, connection: Uuid) -> ApiResult<Option<(Uuid, Uuid, Uuid)>> {
    let Some(row)=sqlx::query("SELECT c.resource,c.contract_hash,c.fields,c.operations,origin.app_instance_id AS origin,
        r.business_contract->'model'->'resources'->c.resource AS spec,
        dest.id AS target,dest.release_id AS target_release,s.business_contract->'model'->'imports' AS imports
        FROM business_connections c JOIN installations i ON i.id=c.installation_id AND i.environment=c.environment
        JOIN apps origin ON origin.id=i.app_id JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
        JOIN apps a ON a.app_instance_id::text=c.client
        JOIN installations dest ON dest.app_id=a.id AND dest.environment=c.environment
        JOIN releases s ON s.id=dest.release_id AND s.app_id=dest.app_id
        WHERE c.id=$1 AND c.channel='app' AND c.subscribe AND c.operations @> ARRAY['get']::text[]
          AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
          AND i.runtime_status='running' AND i.desired_state='running'
          AND NOT EXISTS(SELECT FROM app_controls ac WHERE ac.app_id=i.app_id AND ac.disabled)")
        .bind(connection).fetch_optional(pool).await?
    else {
        return Ok(None);
    };
    let (Some((resource, fields, operations)), Some(imports)) =
        (subscribed(&row)?, row.get::<Option<Value>, _>("imports"))
    else {
        return Ok(None);
    };
    let origin: Uuid = row.get("origin");
    let imports: BTreeMap<String, model::Import> = serde_json::from_value(imports)?;
    let imported = imports.into_values().map(Pin::from).any(|import| {
        import.provider == origin.to_string()
            && import.resource == row.get::<&str, _>("resource")
            && import.operations.contains("get")
            && import.fits(&resource, &fields, &operations)
    });
    Ok(imported.then(|| (origin, row.get("target"), row.get("target_release"))))
}

/// Hands one subscription its events, oldest first. The first failure ends its
/// turn and delays nobody else.
async fn deliver(pool: &PgPool, connection: Uuid) -> ApiResult<()> {
    let until = Instant::now() + TURN;
    loop {
        let events: Vec<(Uuid, Value)> = sqlx::query_as(
            "SELECT event_id,event FROM business_delivery WHERE connection_id=$1
            ORDER BY occurred_at,event_id LIMIT 50",
        )
        .bind(connection)
        .fetch_all(pool)
        .await?;
        let more = events.len() == BATCH;
        for (id, event) in events {
            // The approval and both installations can change between two events.
            let received = match recipient(pool, connection).await? {
                Some((origin, target, release)) => exchange(
                    pool,
                    target,
                    release,
                    "events.deliver",
                    json!({"subscription":connection,"origin":origin,"event":event}),
                )
                .await
                .is_ok_and(|v| v["received"] == true),
                None => false,
            };
            if !received {
                sqlx::query(
                    "UPDATE business_delivery SET attempts=attempts+1,
                    retry_at=now()+make_interval(secs=>least(300,5*power(2,least(attempts,6))))
                    WHERE connection_id=$1 AND event_id=$2",
                )
                .bind(connection)
                .bind(id)
                .execute(pool)
                .await?;
                return Err(unavailable());
            }
            sqlx::query("DELETE FROM business_delivery WHERE connection_id=$1 AND event_id=$2")
                .bind(connection)
                .bind(id)
                .execute(pool)
                .await?;
        }
        if !more || Instant::now() >= until {
            return Ok(());
        }
    }
}
