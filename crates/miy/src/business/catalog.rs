use super::*;
use futures_util::TryStreamExt;

use crate::business_contract::CatalogQuery;

/// A project delegation may see just its own dev contract with the read
/// action. Cross-app discovery uses the developer's direct session.
pub(super) async fn search(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Json(q): Json<CatalogQuery>,
) -> ApiResult<Json<Value>> {
    developer(&s, &p, q).await.map(Json)
}

pub(crate) async fn developer(s: &State, p: &Principal, q: CatalogQuery) -> ApiResult<Value> {
    if p.browser_purpose.is_some()
        || p.development
        || !p.scopes.iter().any(|scope| scope == "miy.dev")
    {
        return Err(denied());
    }
    let provider = if let Some(id) = p.delegation_id {
        let scope = crate::delegations::active(&s.pool, &p.id, id).await?;
        crate::delegations::check_id(
            &s.pool,
            &p.id,
            id,
            &scope.app_id,
            "dev",
            crate::delegations::Action::Read,
        )
        .await?;
        if q.provider
            .is_some_and(|provider| provider != scope.app_instance_id)
        {
            return Err(denied());
        }
        Some(scope.app_instance_id)
    } else {
        q.provider
    };
    let limit = q.limit.unwrap_or(30);
    let offset = q.offset.unwrap_or_default();
    let query = q.query.unwrap_or_default().to_lowercase();
    if !(1..=200).contains(&limit)
        || offset > 1_000_000
        || query.len() > 320
        || q.resource.as_ref().is_some_and(|v| !model::identifier(v))
        || q.operation.as_ref().is_some_and(|v| !model::identifier(v))
    {
        return Err(ApiError::bad("invalid_catalog_query"));
    }
    let sql=format!("SELECT a.app_instance_id,a.name,i.release_id,r.version,
        r.business_contract->'model'->'resources' AS resources,
        jsonb_array_length(r.business_contract->'operations') AS operation_count
        FROM installations i JOIN apps a ON a.id=i.app_id JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
        WHERE i.environment='dev' AND ($2::uuid IS NULL OR a.app_instance_id=$2) AND {}
        ORDER BY a.name,a.app_instance_id",grants::use_sql("$1"));
    let mut rows = sqlx::query(&sql).bind(&p.id).bind(provider).fetch(&s.pool);
    let mut total = 0;
    let mut items = vec![];
    let mut bytes = 0;
    while let Some(row) = rows.try_next().await? {
        let provider: Uuid = row.get("app_instance_id");
        let name: String = row.get("name");
        let Some(spec) = row
            .get::<Option<Value>, _>("resources")
            .filter(|v| v.as_object().is_some_and(|r| !r.is_empty()))
        else {
            if q.resource.is_none() && q.operation.is_none() && name.to_lowercase().contains(&query)
            {
                total += 1;
                if total <= offset || items.len() >= limit || bytes >= 512 * 1024 {
                    continue;
                }
                let item = json!({"provider":provider,"name":name,"state":"inventory_only","operationCount":row.get::<Option<i32>,_>("operation_count")});
                bytes += item.to_string().len();
                if bytes <= 512 * 1024 || items.is_empty() {
                    items.push(item);
                }
            }
            continue;
        };
        let resources: std::collections::BTreeMap<String, Resource> = serde_json::from_value(spec)?;
        for (key, r) in resources {
            let allowed = r.shareable(false);
            if allowed.is_empty() || q.resource.as_ref().is_some_and(|v| v != &key) {
                continue;
            }
            let haystack = format!(
                "{name} {key} {} {} {} {}",
                r.title,
                r.description,
                r.aliases.join(" "),
                r.operations().join(" ")
            )
            .to_lowercase();
            if !query.split_whitespace().all(|w| haystack.contains(w)) {
                continue;
            }
            let operations = r.operations();
            if q.operation
                .as_ref()
                .is_some_and(|op| !operations.contains(&op.as_str()))
            {
                continue;
            }
            total += 1;
            if total <= offset || items.len() >= limit || bytes >= 512 * 1024 {
                continue;
            }
            let mut item = json!({"provider":provider,"name":name,"environment":"dev","version":row.get::<&str,_>("version"),
                "releaseId":row.get::<Uuid,_>("release_id"),"resource":key,"title":r.title,"description":r.description,
                "state":"contract","contractHash":fingerprint(&r),"operations":operations,"access":"requires_connection"});
            if q.provider.is_some() && q.resource.is_some() {
                item["projection"] = json!(r.projection());
            }
            if let Some(op) = q.operation.as_deref() {
                item["operation"] = r.describe(op, &allowed);
                let sample = r
                    .fields
                    .iter()
                    .filter(|(k, _)| allowed.contains(*k))
                    .map(|(k, f)| {
                        let v = match f.kind {
                            model::Kind::Text => {
                                json!(f.choices.first().cloned().unwrap_or_else(|| "X".into()))
                            }
                            model::Kind::Integer | model::Kind::Number => json!(1),
                            model::Kind::Boolean => json!(false),
                            model::Kind::Date => json!("2000-01-01"),
                            model::Kind::Timestamp => json!("2000-01-01T00:00:00Z"),
                            _ => json!(Uuid::nil()),
                        };
                        (k.clone(), v)
                    })
                    .collect::<serde_json::Map<_, _>>();
                item["syntheticExample"] = json!({"id":Uuid::nil(),"revision":1,"data":sample});
            }
            bytes += item.to_string().len();
            if bytes <= 512 * 1024 || items.is_empty() {
                items.push(item);
            }
        }
    }
    let next = offset + items.len();
    Ok(
        json!({"environment":"dev","items":items,"total":total,"nextOffset":(next<total).then_some(next),"containsBusinessData":false}),
    )
}

pub(super) async fn backfill(pool: &PgPool) -> anyhow::Result<()> {
    let rows:Vec<(Uuid,String)>=sqlx::query_as("SELECT r.id,r.app_id FROM releases r
        WHERE r.business_contract IS NULL AND (r.inventory_failed_at IS NULL OR r.inventory_failed_at<now()-interval '1 hour')
        AND EXISTS(SELECT FROM installations i WHERE i.release_id=r.id) ORDER BY r.id LIMIT 4")
        .fetch_all(pool).await?;
    for (release, app) in rows {
        match crate::release_source::inventory(pool, &app, release).await {
            Ok(contract) => {
                sqlx::query("UPDATE releases SET business_contract=$2,inventory_failed_at=NULL WHERE id=$1 AND business_contract IS NULL")
                    .bind(release).bind(contract).execute(pool).await?;
            }
            Err(_) => {
                tracing::warn!(event="business_inventory_unavailable",%release);
                sqlx::query("UPDATE releases SET inventory_failed_at=now() WHERE id=$1 AND business_contract IS NULL")
                    .bind(release).execute(pool).await?;
            }
        }
    }
    Ok(())
}
