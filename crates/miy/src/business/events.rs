//! At-least-once delivery to explicitly approved same-environment inboxes.
//! Consumers deduplicate the event transactionally. No egress webhooks.
use super::*;
use chrono::{DateTime, Utc};
use futures_util::{StreamExt, stream};

pub(crate) async fn tick(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM business_changes WHERE expires_at<now()-interval '1 day'")
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM business_downloads WHERE expires_at<=now()")
        .execute(pool)
        .await?;
    let producers:Vec<(Uuid,Uuid,Uuid,DateTime<Utc>)>=sqlx::query_as(
        "SELECT i.id,i.release_id,a.app_instance_id,min(c.created_at)
        FROM installations i JOIN apps a ON a.id=i.app_id
        JOIN business_connections c ON c.installation_id=i.id AND c.environment=i.environment
        WHERE i.runtime_status='running' AND i.desired_state='running' AND c.subscribe
          AND c.channel='app' AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
        GROUP BY i.id,i.release_id,a.app_instance_id")
        .fetch_all(pool).await?;
    stream::iter(producers)
        .for_each_concurrent(4, |(inst, release, origin, since)| async move {
            if deliver(pool, inst, release, origin, since).await.is_err() {
                tracing::warn!(event="business_delivery_pending",%inst);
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
    let providers: Vec<(Uuid,Uuid,DateTime<Utc>)> = sqlx::query_as(
        "SELECT i.id,i.release_id,coalesce(min(c.created_at),now()) FROM installations i
         JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
         LEFT JOIN business_connections c ON c.installation_id=i.id AND c.environment=i.environment
            AND c.subscribe AND c.channel='app' AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
         WHERE i.runtime_status='running' AND i.desired_state='running'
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
async fn deliver(
    pool: &PgPool,
    installation: Uuid,
    release: Uuid,
    origin: Uuid,
    since: DateTime<Utc>,
) -> ApiResult<()> {
    let delayed:Vec<Uuid>=sqlx::query_scalar("SELECT DISTINCT event_id FROM business_delivery d JOIN business_connections c ON c.id=d.connection_id
        WHERE d.installation_id=$1 AND d.retry_at>now() AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
        ORDER BY event_id LIMIT 500").bind(installation).fetch_all(pool).await?;
    let batch = exchange(
        pool,
        installation,
        release,
        "events.pull",
        json!({"skip":delayed,"since":since}),
    )
    .await?;
    let events: Vec<Event> =
        serde_json::from_value(batch["items"].clone()).map_err(|_| unavailable())?;
    if events.len() > 50 {
        return Err(unavailable());
    }
    let mut ack = Vec::new();
    for e in events {
        if !model::identifier(&e.resource) || !model::identifier(&e.action) || e.revision < 1 {
            return Err(unavailable());
        }
        let rows=sqlx::query("SELECT c.id,c.contract_hash,c.client, d.retry_at>now() AS delayed, r.business_contract->'model'->'resources'->c.resource AS spec,
           dest.id AS target,dest.release_id AS target_release,s.business_contract->'model'->'imports' AS imports
           FROM business_connections c JOIN installations i ON i.id=c.installation_id AND i.environment=c.environment
           JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
           JOIN apps a ON a.app_instance_id::text=c.client
           LEFT JOIN installations dest ON dest.app_id=a.id AND dest.environment=c.environment
           LEFT JOIN releases s ON s.id=dest.release_id AND s.app_id=dest.app_id
           LEFT JOIN business_delivery d ON d.installation_id=i.id AND d.connection_id=c.id AND d.event_id=$6
           WHERE c.installation_id=$1 AND i.release_id=$2 AND c.resource=$3 AND c.created_at<=$4
           AND c.channel='app' AND c.subscribe AND c.operations @> ARRAY['get']::text[]
           AND (cardinality(c.record_ids)=0 OR $5=ANY(c.record_ids))
           AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
           AND d.delivered_at IS NULL")
            .bind(installation).bind(release).bind(&e.resource).bind(e.time).bind(e.record_id).bind(e.event_id)
            .fetch_all(pool).await?;
        let mut complete = true;
        for row in rows {
            let Some(spec) = row.get::<Option<Value>, _>("spec") else {
                continue;
            };
            let resource: Resource = serde_json::from_value(spec)?;
            let digest = fingerprint(&resource);
            if resource.read != model::Access::Workspace
                || digest != row.get::<&str, _>("contract_hash")
            {
                continue;
            }
            if row.get::<Option<bool>, _>("delayed") == Some(true) {
                complete = false;
                continue;
            }
            let connection: Uuid = row.get("id");
            let eligible = row.get::<Option<Value>, _>("imports").is_some_and(|v| {
                v.as_object().is_some_and(|imports| {
                    imports.values().any(|dep| {
                        dep["provider"] == origin.to_string()
                            && dep["resource"] == e.resource
                            && dep["contractHash"] == digest
                            && dep["operations"]
                                .as_array()
                                .is_some_and(|ops| ops.contains(&json!("get")))
                    })
                })
            });
            let success = if eligible {
                let still_active:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM business_connections c JOIN installations i ON i.id=c.installation_id
                    WHERE c.id=$1 AND i.release_id=$2 AND c.subscribe AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now()))")
                    .bind(connection).bind(release).fetch_one(pool).await?;
                if !still_active {
                    continue;
                }
                exchange(
                    pool,
                    row.get("target"),
                    row.get("target_release"),
                    "events.deliver",
                    json!({"subscription":connection,"origin":origin,"event":e}),
                )
                .await
                .is_ok_and(|v| v["received"] == true)
            } else {
                false
            };
            let done = success.then(Utc::now);
            sqlx::query("INSERT INTO business_delivery(installation_id,event_id,connection_id,attempts,retry_at,delivered_at)
                VALUES($1,$2,$3,1,CASE WHEN $4::timestamptz IS NULL THEN now()+interval '5 seconds' END,$4)
                ON CONFLICT(installation_id,event_id,connection_id) DO UPDATE SET attempts=business_delivery.attempts+1,
                retry_at=CASE WHEN $4 IS NULL THEN now()+make_interval(secs=>least(300,5*power(2,least(business_delivery.attempts,6)))) END,delivered_at=$4")
                .bind(installation).bind(e.event_id).bind(connection).bind(done).execute(pool).await?;
            complete &= success;
        }
        if complete {
            ack.push(e.event_id);
        }
    }
    if !ack.is_empty() {
        let result = exchange(
            pool,
            installation,
            release,
            "events.ack",
            json!({"eventIds":ack}),
        )
        .await?;
        if result["acknowledged"] != true {
            return Err(unavailable());
        }
        sqlx::query("DELETE FROM business_delivery WHERE installation_id=$1 AND event_id=ANY($2)")
            .bind(installation)
            .bind(ack)
            .execute(pool)
            .await?;
    }
    Ok(())
}
