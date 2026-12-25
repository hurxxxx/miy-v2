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
    let query = q.query.as_deref().unwrap_or_default();
    if !(1..=200).contains(&limit)
        || offset > 1_000_000
        || query.len() > 320
        || q.resource.as_ref().is_some_and(|v| !model::identifier(v))
        || q.operation.as_ref().is_some_and(|v| !model::identifier(v))
    {
        return Err(ApiError::bad("invalid_catalog_query"));
    }
    // An app without a model is only known by its own API descriptions.
    let sql=format!("SELECT a.app_instance_id,a.name,i.release_id,r.version,
        r.business_contract->'model'->'resources' AS resources,
        jsonb_array_length(r.business_contract->'operations') AS operation_count,
        CASE WHEN coalesce(r.business_contract->'model'->'resources','{{}}')='{{}}' THEN
            (SELECT string_agg(concat_ws(' ',o->>'operationId',o->>'path',o->>'summary'),' ')
             FROM jsonb_array_elements(r.business_contract->'operations') o) END AS mentions
        FROM installations i JOIN apps a ON a.id=i.app_id JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
        WHERE i.environment='dev' AND ($2::uuid IS NULL OR a.app_instance_id=$2) AND {}
        ORDER BY a.name,a.app_instance_id",grants::use_sql("$1"));
    let mut page = lookup::Page::new(query, offset, limit);
    loop {
        let mut rows = sqlx::query(&sql).bind(&p.id).bind(provider).fetch(&s.pool);
        while let Some(row) = rows.try_next().await? {
            offer(&mut page, &q, row)?;
        }
        if !page.again() {
            break;
        }
    }
    let mut found = page.finish();
    found["environment"] = json!("dev");
    found["containsBusinessData"] = json!(false);
    Ok(found)
}

/// Every resource of one app that the query may select.
fn offer(page: &mut lookup::Page, q: &CatalogQuery, row: sqlx::postgres::PgRow) -> ApiResult<()> {
    let provider: Uuid = row.get("app_instance_id");
    let name: String = row.get("name");
    let Some(spec) = row
        .get::<Option<Value>, _>("resources")
        .filter(|v| v.as_object().is_some_and(|r| !r.is_empty()))
    else {
        if q.resource.is_none() && q.operation.is_none() {
            let text = lookup::Text {
                names: name.clone(),
                mentions: row.get::<Option<String>, _>("mentions").unwrap_or_default(),
            };
            page.offer(&text, || {
                json!({"provider":provider,"name":name,"state":"inventory_only",
                    "operationCount":row.get::<Option<i32>,_>("operation_count")})
            });
        }
        return Ok(());
    };
    let resources: std::collections::BTreeMap<String, Resource> = serde_json::from_value(spec)?;
    for (key, r) in resources {
        let allowed = r.shareable(false);
        let operations = r.operations();
        if allowed.is_empty()
            || q.resource.as_ref().is_some_and(|v| v != &key)
            || q.operation
                .as_ref()
                .is_some_and(|op| !operations.contains(&op.as_str()))
        {
            continue;
        }
        let text = lookup::Text::of(&name, &key, &r, operations.iter().copied());
        page.offer(&text, || {
            let mut item = json!({"provider":provider,"name":name,"environment":"dev","version":row.get::<&str,_>("version"),
                "releaseId":row.get::<Uuid,_>("release_id"),"resource":key,"title":r.title,"description":r.description,
                "state":"contract","contractHash":fingerprint(&r),"operations":operations,"access":"requires_connection"});
            if q.provider.is_some() && q.resource.is_some() {
                item["projection"] = json!(r.projection());
            }
            if let Some(op) = q.operation.as_deref() {
                item["operation"] = r.describe(op, &allowed);
                item["syntheticExample"] =
                    json!({"id":Uuid::nil(),"revision":1,"data":sample(&r, &allowed)});
            }
            item
        });
    }
    Ok(())
}

fn sample(r: &Resource, fields: &BTreeSet<String>) -> Value {
    r.fields
        .iter()
        .filter(|(k, _)| fields.contains(*k))
        .map(|(k, f)| {
            let v = match f.kind {
                model::Kind::Text => {
                    json!(f.choices.first().cloned().unwrap_or_else(|| "X".into()))
                }
                model::Kind::Integer | model::Kind::Number => json!(1),
                model::Kind::Boolean => json!(false),
                model::Kind::Date => json!("2000-01-01"),
                model::Kind::Timestamp => json!("2000-01-01T00:00:00.000000Z"),
                _ => json!(Uuid::nil()),
            };
            (k.clone(), v)
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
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
