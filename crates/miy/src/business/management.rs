use super::*;
use crate::{
    auth::BrowserPurpose,
    policy::{PlatformAction, Write},
};
use chrono::{DateTime, Utc};

pub fn private_router() -> Router<State> {
    Router::new()
        .route("/catalog/search", post(catalog::search))
        .route("/business-admin", get(overview))
        .route(
            "/business-admin/installations/{installation}/releases/{release}/operations",
            get(operations),
        )
        .route("/business-admin/connections", post(approve))
        .route(
            "/business-admin/connections/{id}",
            axum::routing::delete(revoke),
        )
        .route(
            "/me/business/downloads/{ticket}",
            get(files::browser_download),
        )
        .route("/me/business", get(personal).post(link))
        .route("/me/business/{id}", axum::routing::delete(unlink))
}

async fn console(s: &State, p: &Principal) -> ApiResult<()> {
    if !p.verified_browser() || p.browser_purpose != Some(BrowserPurpose::Console) {
        return Err(denied());
    }
    crate::domain::admin(s, p).await
}
async fn personal_browser(s: &State, p: &Principal, h: &HeaderMap) -> ApiResult<()> {
    if !p.direct_portal("prod") {
        return Err(denied());
    }
    // User switching is a support feature, not authority to grant
    // durable access to a terminal or third party in that person's name.
    let own: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM sessions WHERE id_hash=$1 AND user_id=$2
        AND browser_purpose='portal' AND impersonator_user_id IS NULL AND parent_session IS NULL)",
    )
    .bind(s.auth.session_hash(h, BrowserPurpose::Portal))
    .bind(&p.id)
    .fetch_one(&s.pool)
    .await?;
    if !own {
        return Err(denied());
    }
    Ok(())
}

/// Return only the fixed shape compiled from the verified OpenAPI archive.
/// Never forward routes, parameter values, examples or tokens to a provider.
async fn operations(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path((installation, release)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    console(&s, &p).await?;
    let items: Option<Value> = sqlx::query_scalar(
        "SELECT r.business_contract->'operations' FROM installations i
         JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
         WHERE i.id=$1 AND i.release_id=$2 AND r.business_contract IS NOT NULL",
    )
    .bind(installation)
    .bind(release)
    .fetch_optional(&s.pool)
    .await?;
    let items = items.filter(Value::is_array).ok_or_else(stale)?;
    Ok(Json(
        json!({"installationId":installation,"releaseId":release,"items":items}),
    ))
}

async fn overview(S(s): S<State>, Extension(p): Extension<Principal>) -> ApiResult<Json<Value>> {
    console(&s, &p).await?;
    let rows=sqlx::query("SELECT i.id,i.environment,i.release_id,a.app_instance_id,a.name,r.version,i.runtime_status,r.business_contract,
            r.inventory_failed_at IS NOT NULL AS failed FROM installations i JOIN apps a ON a.id=i.app_id
            JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id ORDER BY a.name,i.environment,i.id")
        .fetch_all(&s.pool).await?;
    let mut apps = Vec::new();
    let mut active = std::collections::HashMap::new();
    for row in rows {
        let inst: Uuid = row.get("id");
        let mut resources = Vec::new();
        let contract = row.get::<Option<Value>, _>("business_contract");
        let mut count = 0;
        let mut undocumented = 0;
        let mut managed = 0;
        let mut imports = json!({});
        if let Some(contract) = &contract {
            if let Some(ops) = contract["operations"].as_array() {
                count = ops.len();
                undocumented = ops.iter().filter(|o| o["hasDescription"] != true).count();
                managed = ops.iter().filter(|o| o["managed"] == true).count();
            }
            if let Some(items) = contract["model"]["resources"].as_object() {
                for (key, value) in items {
                    let r: Resource = serde_json::from_value(value.clone())?;
                    let fields=r.fields.iter().filter(|(_,f)|f.exposure!=model::Exposure::Local).map(|(name,f)|json!({
                        "name":name,"title":f.title,"external":f.exposure==model::Exposure::Shared,
                        "required":f.required && f.initial.is_none()
                    })).collect::<Vec<_>>();
                    if !fields.is_empty() {
                        let operations=r.operations().iter().map(|op|json!({"name":op,"summary":r.summary(op),
                           "effect":if model::is_write(op){"write"}else if *op=="download"{"download"}else{"read"}})).collect::<Vec<_>>();
                        resources.push(json!({"name":key,"title":r.title,"description":r.description,"read":r.read,"write":r.write,"readOnly":r.read_only,
                            "hash":fingerprint(&r),"fields":fields,"operations":operations}));
                    }
                    active.insert((inst, key.to_owned()), r);
                }
                imports = contract["model"]["imports"].clone();
            }
        }
        apps.push(json!({"installationId":inst,"provider":row.get::<Uuid,_>("app_instance_id"),"name":row.get::<&str,_>("name"),
            "version":row.get::<&str,_>("version"),"environment":row.get::<&str,_>("environment"),"releaseId":row.get::<Uuid,_>("release_id"),
            "running":row.get::<&str,_>("runtime_status")=="running","imports":imports,"resources":resources,
            "indexed":contract.is_some(),"indexFailed":row.get::<bool,_>("failed"),"operationCount":count,"managedCount":managed,"undocumented":undocumented}));
    }
    let mut connections:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',c.id,'channel',c.channel,'client',c.client,'label',c.label,
        'installationId',c.installation_id,'resource',c.resource,'hash',c.contract_hash,'environment',c.environment,'fields',c.fields,
        'recordCount',cardinality(c.record_ids),'operations',c.operations,'approvedBy',c.approved_by,'expiresAt',c.expires_at,
        'expired',coalesce(c.expires_at<=now(),false),'createdAt',c.created_at,'events',c.subscribe,
        'delayedEvents',coalesce(d.delayed,0),'nextAttemptAt',d.next_attempt)
        FROM business_connections c LEFT JOIN (
             SELECT connection_id,count(*) AS delayed,min(retry_at) AS next_attempt FROM business_delivery
             GROUP BY connection_id HAVING min(retry_at) IS NOT NULL
        ) d ON d.connection_id=c.id WHERE c.channel<>'native' AND c.revoked_at IS NULL ORDER BY c.created_at DESC")
        .fetch_all(&s.pool).await?;
    for c in &mut connections {
        let current = active.get(&(
            id(&c["installationId"])?,
            c["resource"].as_str().unwrap_or_default().to_owned(),
        ));
        let names = |list: &str| serde_json::from_value::<BTreeSet<String>>(c[list].clone());
        let (fields, operations) = (names("fields")?, names("operations")?);
        let unchanged = current.is_some_and(|r| covered(r, &fields, &operations) == c["hash"]);
        c["changed"] = json!(!unchanged);
    }
    let access:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'at',created_at,'actor',actor,'channel',channel,'client',client,
        'installationId',installation_id,'resource',resource,'operation',operation,'outcome',outcome) FROM business_access ORDER BY created_at DESC LIMIT 100")
        .fetch_all(&s.pool).await?;
    let consumers: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('provider',app_instance_id,'name',name,'appKey',app_key)
        FROM apps ORDER BY name,app_instance_id",
    )
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(
        json!({"apps":apps,"consumers":consumers,"connections":connections,"recentAccess":access}),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Approval {
    installation_id: Uuid,
    release_id: Uuid,
    resource: String,
    contract_hash: String,
    channel: Channel,
    client: String,
    service_subject: Option<String>,
    label: String,
    fields: BTreeSet<String>,
    operations: BTreeSet<String>,
    #[serde(default)]
    record_ids: BTreeSet<Uuid>,
    expires_at: Option<DateTime<Utc>>,
    #[serde(default)]
    events: bool,
}
fn valid_client(client: &str) -> bool {
    !client.is_empty()
        && client.len() <= 120
        && client
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}
fn validate(r: &Resource, req: &Approval) -> ApiResult<()> {
    let ok = match req.channel {
        Channel::Workspace => {
            req.client == "*"
                && req
                    .operations
                    .iter()
                    .all(|v| matches!(v.as_str(), "get" | "search" | "history" | "files"))
        }
        Channel::App => Uuid::parse_str(&req.client).is_ok_and(|id| id.to_string() == req.client),
        Channel::Agent => valid_client(&req.client),
        Channel::Service => {
            valid_client(&req.client)
                && req.service_subject.as_deref().is_some_and(valid_client)
                && req.expires_at.is_some()
        }
        Channel::Local => req.client == "miy-cli",
    };
    if !ok
        || (req.channel == Channel::Service) != req.service_subject.is_some()
        || req.label.trim().is_empty()
        || req.label.len() > 120
        || req.label.chars().any(char::is_control)
        || req.record_ids.len() > 500
        || (!req.record_ids.is_empty() && req.operations.contains("create"))
        || req.operations.is_empty()
        || !req
            .operations
            .iter()
            .all(|op| r.operations().contains(&op.as_str()))
        || req.fields.is_empty()
        || !req.fields.is_subset(&r.shareable(req.channel.external()))
        || req.expires_at.is_some_and(|t| t <= Utc::now())
        || (req.events
            && (req.channel != Channel::App
                || !req.operations.contains("get")
                || r.read != model::Access::Workspace))
    {
        return Err(ApiError::bad("invalid_business_approval"));
    }
    if req.operations.contains("create")
        && r.fields
            .iter()
            .any(|(key, f)| f.required && f.initial.is_none() && !req.fields.contains(key))
    {
        return Err(ApiError::bad("required_business_field_missing"));
    }
    Ok(())
}

async fn approve(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    h: HeaderMap,
    Json(req): Json<Approval>,
) -> ApiResult<Json<Value>> {
    console(&s, &p).await?;
    crate::session_control::recent(&s, &p, &h).await?;
    let mut tx = Write::begin(&s.pool).await?;
    let row=sqlx::query("SELECT i.environment,i.app_id,r.business_contract->'model'->'resources'->$3::text AS spec FROM installations i
        JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id WHERE i.id=$1 AND i.release_id=$2 FOR SHARE OF i")
        .bind(req.installation_id).bind(req.release_id).bind(&req.resource).fetch_optional(&mut *tx).await?.ok_or_else(stale)?;
    let r: Resource =
        serde_json::from_value(row.get::<Option<Value>, _>("spec").ok_or_else(stale)?)?;
    if req.contract_hash != fingerprint(&r) {
        return Err(stale());
    }
    validate(&r, &req)?;
    let env: &str = row.get("environment");
    if req.channel == Channel::App {
        // A consumer can be approved before its first deployment.
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM apps WHERE app_instance_id::text=$1 AND id<>$2)",
        )
        .bind(&req.client)
        .bind(row.get::<&str, _>("app_id"))
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            return Err(ApiError::bad("invalid_consumer"));
        }
    }
    sqlx::query("UPDATE business_connections SET revoked_at=now() WHERE installation_id=$1 AND resource=$2 AND channel=$3 AND client=$4
        AND revoked_at IS NULL AND expires_at<=now()")
        .bind(req.installation_id).bind(&req.resource).bind(req.channel.name()).bind(&req.client).execute(&mut *tx).await?;
    let connection:Uuid=sqlx::query_scalar("INSERT INTO business_connections(installation_id,environment,resource,contract_hash,channel,client,
        service_subject,label,operations,fields,record_ids,approved_by,expires_at,subscribe)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14) ON CONFLICT DO NOTHING RETURNING id")
        .bind(req.installation_id).bind(env).bind(&req.resource).bind(covered(&r, &req.fields, &req.operations))
        .bind(req.channel.name()).bind(req.client)
        .bind(req.service_subject).bind(req.label.trim()).bind(req.operations.into_iter().collect::<Vec<_>>())
        .bind(req.fields.into_iter().collect::<Vec<_>>()).bind(req.record_ids.into_iter().collect::<Vec<_>>()).bind(&p.id)
        .bind(req.expires_at).bind(req.events).fetch_optional(&mut *tx).await?.ok_or_else(||ApiError::conflict("business_connection_exists"))?;
    tx.decide_platform(&p, PlatformAction::Administer)
        .await?
        .commit()
        .await?;
    Ok(Json(json!({"connectionId":connection,"environment":env})))
}
async fn revoke(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    h: HeaderMap,
    Path(conn): Path<Uuid>,
) -> ApiResult<StatusCode> {
    console(&s, &p).await?;
    crate::session_control::recent(&s, &p, &h).await?;
    let mut tx = Write::begin(&s.pool).await?;
    sqlx::query("UPDATE business_connections SET revoked_at=coalesce(revoked_at,clock_timestamp()) WHERE id=$1 AND channel<>'native'")
        .bind(conn).execute(&mut *tx).await?;
    tx.decide_platform(&p, PlatformAction::Administer)
        .await?
        .commit()
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn personal(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    h: HeaderMap,
) -> ApiResult<Json<Value>> {
    personal_browser(&s, &p, &h).await?;
    let rows=sqlx::query(&format!("SELECT c.id,c.client,c.channel,c.environment,c.label,c.operations,c.fields,c.resource,
        c.expires_at,cardinality(c.record_ids) AS record_count,a.name,c.contract_hash,
        r.business_contract->'model'->'resources'->c.resource AS spec
        FROM business_connections c JOIN installations i ON i.id=c.installation_id AND i.environment=c.environment
        JOIN apps a ON a.id=i.app_id JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
        WHERE c.channel IN ('agent','local') AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
        AND {} ORDER BY c.label,i.environment,a.name", grants::use_sql("$1"))).bind(&p.id).fetch_all(&s.pool).await?;
    let mut offers = Vec::new();
    for row in rows {
        let Some(spec) = row.get::<Option<Value>, _>("spec") else {
            continue;
        };
        let resource: Resource = serde_json::from_value(spec)?;
        if grants::approved(&row, &resource).is_none() {
            continue;
        }
        let ops = row
            .get::<Vec<String>, _>("operations")
            .into_iter()
            .map(|op| {
                json!({"name":op,"summary":resource.summary(&op),
            "write":model::is_write(&op),"bytes":matches!(op.as_str(),"download"|"attach")})
            })
            .collect::<Vec<_>>();
        let fields=row.get::<Vec<String>,_>("fields").into_iter().filter_map(|key|{
            resource.fields.get(&key).map(|f|json!({"name":key,"title":f.title,"required":f.required&&f.initial.is_none()}))
        }).collect::<Vec<_>>();
        offers.push(json!({"id":row.get::<Uuid,_>("id"),"label":row.get::<&str,_>("label"),"channel":row.get::<&str,_>("channel"),
            "client":row.get::<&str,_>("client"),"environment":row.get::<&str,_>("environment"),"app":row.get::<&str,_>("name"),
            "resource":row.get::<&str,_>("resource"),"title":resource.title,"operations":ops,"fields":fields,
            "recordCount":row.get::<i32,_>("record_count"),"expiresAt":row.get::<Option<DateTime<Utc>>,_>("expires_at")}));
    }
    let sessions:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'name',client_name,'createdAt',created_at,'expiresAt',expires_at)
        FROM cli_sessions WHERE user_id=$1 AND delegation_id IS NULL AND revoked_at IS NULL AND expires_at>now() ORDER BY created_at DESC")
        .bind(&p.id).fetch_all(&s.pool).await?;
    let links:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',l.id,'connectionId',c.id,'label',c.label,'sessionId',l.cli_session,
        'operations',l.operations,'fields',l.fields,'linkedAt',l.linked_at) FROM business_user_links l JOIN business_connections c ON l.connection_id=c.id
        WHERE l.user_id=$1 AND l.revoked_at IS NULL AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
        AND (l.cli_session IS NULL OR EXISTS(SELECT FROM cli_sessions s WHERE s.id=l.cli_session AND s.revoked_at IS NULL AND s.expires_at>now())) ORDER BY l.linked_at DESC")
        .bind(&p.id).fetch_all(&s.pool).await?;
    let recent:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('at',created_at,'client',client,'resource',resource,'operation',operation,'outcome',outcome)
        FROM business_access WHERE actor=$1 AND channel IN ('local','agent') ORDER BY created_at DESC LIMIT 30").bind(&p.id).fetch_all(&s.pool).await?;
    Ok(Json(
        json!({"offers":offers,"links":links,"sessions":sessions,"recentAccess":recent}),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Link {
    connection_id: Uuid,
    session_id: Option<Uuid>,
    operations: BTreeSet<String>,
    fields: BTreeSet<String>,
}
async fn link(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    h: HeaderMap,
    Json(req): Json<Link>,
) -> ApiResult<Json<Value>> {
    personal_browser(&s, &p, &h).await?;
    if req.operations.is_empty() || req.fields.is_empty() {
        return Err(denied());
    }
    let mut tx = Write::begin(&s.pool).await?;
    let row=sqlx::query(&format!("SELECT c.contract_hash,c.fields,c.operations,r.business_contract->'model'->'resources'->c.resource AS spec
       FROM business_connections c JOIN installations i ON i.id=c.installation_id AND i.environment=c.environment
       JOIN apps a ON a.id=i.app_id JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
       WHERE c.id=$2 AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
       AND ((c.channel='agent' AND $3::uuid IS NULL) OR (c.channel='local' AND EXISTS(SELECT FROM cli_sessions
            WHERE id=$3 AND user_id=$1 AND revoked_at IS NULL AND expires_at>now() AND delegation_id IS NULL)))
       AND $4::text[] <@ c.operations AND $5::text[] <@ c.fields AND {} FOR SHARE OF c,i",grants::use_sql("$1")))
        .bind(&p.id).bind(req.connection_id).bind(req.session_id).bind(req.operations.iter().cloned().collect::<Vec<_>>())
        .bind(req.fields.iter().cloned().collect::<Vec<_>>()).fetch_optional(&mut *tx).await?.ok_or_else(denied)?;
    let resource: Resource =
        serde_json::from_value(row.get::<Option<Value>, _>("spec").ok_or_else(stale)?)?;
    grants::approved(&row, &resource).ok_or_else(stale)?;
    if req.operations.contains("create")
        && resource
            .fields
            .iter()
            .any(|(key, f)| f.required && f.initial.is_none() && !req.fields.contains(key))
    {
        return Err(ApiError::bad("required_business_field_missing"));
    }
    let id:Uuid=sqlx::query_scalar("INSERT INTO business_user_links(connection_id,user_id,cli_session,operations,fields) VALUES($1,$2,$3,$4,$5)
        ON CONFLICT(connection_id,user_id,cli_session) DO UPDATE SET id=gen_random_uuid(),linked_at=clock_timestamp(),revoked_at=NULL,
        operations=excluded.operations,fields=excluded.fields RETURNING id")
        .bind(req.connection_id).bind(&p.id).bind(req.session_id).bind(req.operations.into_iter().collect::<Vec<_>>())
        .bind(req.fields.into_iter().collect::<Vec<_>>()).fetch_one(&mut *tx).await?;
    tx.decide_platform(&p, PlatformAction::Personal)
        .await?
        .commit()
        .await?;
    Ok(Json(json!({"id":id})))
}
async fn unlink(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    h: HeaderMap,
    Path(link): Path<Uuid>,
) -> ApiResult<StatusCode> {
    personal_browser(&s, &p, &h).await?;
    let mut tx = Write::begin(&s.pool).await?;
    sqlx::query("UPDATE business_user_links SET revoked_at=clock_timestamp() WHERE id=$1 AND user_id=$2 AND revoked_at IS NULL")
        .bind(link).bind(&p.id).execute(&mut *tx).await?;
    tx.decide_platform(&p, PlatformAction::Personal)
        .await?
        .commit()
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
