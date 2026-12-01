//! An enabled creator registers a new app with access to its dev environment.
use crate::{
    State,
    auth::Principal,
    contract, domain,
    http::{ApiError, ApiResult},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

fn view(row: &sqlx::postgres::PgRow) -> Value {
    json!({"id":row.get::<Uuid,_>("id"),"appId":row.get::<String,_>("app_id"),"appKey":row.get::<String,_>("app_key"),"appInstanceId":row.get::<Uuid,_>("app_instance_id"),"ownerSubject":row.get::<String,_>("actor"),"name":row.get::<String,_>("name"),"requestedBy":row.get::<String,_>("actor"),"status":row.get::<String,_>("status"),"decidedBy":row.get::<Option<String>,_>("decided_by")})
}
async fn create_for_requester(
    tx: &mut sqlx::PgConnection,
    row: &sqlx::postgres::PgRow,
    actor: &str,
) -> ApiResult<()> {
    let app: &str = row.get("app_id");
    let requester: &str = row.get("actor");
    sqlx::query(
        "INSERT INTO apps(id,name,app_instance_id,app_key,owner_subject) VALUES($1,$2,$3,$4,$5)",
    )
    .bind(app)
    .bind(row.get::<&str, _>("name"))
    .bind(row.get::<Uuid, _>("app_instance_id"))
    .bind(row.get::<&str, _>("app_key"))
    .bind(requester)
    .execute(&mut *tx)
    .await?;
    let added = sqlx::query("INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,'dev','develop') ON CONFLICT DO NOTHING")
        .bind(requester).bind(app).execute(&mut *tx).await?.rows_affected();
    if added == 1 {
        let target = domain::grant_audit_target(requester, app, "dev", "develop", false, true);
        crate::audit::record(tx, actor, "grant.enabled", &target).await?;
    }
    Ok(())
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Registration {
    pub id: String,
    pub name: String,
    pub previous_app_instance_id: Option<Uuid>,
}

pub enum RegistrationResult {
    Registered(Value),
    Retired(Uuid),
}

impl axum::response::IntoResponse for RegistrationResult {
    fn into_response(self) -> axum::response::Response {
        match self {
            Self::Registered(value) => axum::Json(value).into_response(),
            Self::Retired(instance) => {
                let request = Uuid::new_v4().to_string();
                (axum::http::StatusCode::CONFLICT, [("x-request-id", request.clone())],
                 axum::Json(json!({"error":{"code":"app_reregistration_required","requestId":request,
                     "details":{"previousAppInstanceId":instance},"message":"Confirm the retired app instance to register this key again."}}))).into_response()
            }
        }
    }
}

pub async fn request(s: &State, p: &Principal, v: Registration) -> ApiResult<RegistrationResult> {
    if !contract::valid_id(&v.id) || v.name.trim().is_empty() || v.name.len() > 120 {
        return Err(ApiError::bad("invalid_app"));
    }
    let mut tx = crate::policy::Write::begin(&s.pool)
        .await?
        .decide_platform(p, crate::policy::PlatformAction::RequestApp)
        .await?;
    let retired: Option<(Uuid,bool)> = sqlx::query_as(
        "SELECT id,storage_cleanup <> '{}'::jsonb FROM retired_app_instances WHERE owner_subject=$1 AND app_key=$2 ORDER BY deleted_at DESC,id DESC LIMIT 1",
    ).bind(&p.id).bind(&v.id).fetch_optional(&mut *tx).await?;
    if retired.is_some_and(|(_, pending)| pending) {
        return Err(ApiError::conflict("deletion_in_progress"));
    }
    let retired = retired.map(|(id, _)| id);
    if retired != v.previous_app_instance_id {
        return match (retired, v.previous_app_instance_id) {
            (Some(previous), None) => Ok(RegistrationResult::Retired(previous)),
            _ => Err(ApiError::conflict("stale_app_generation")),
        };
    }
    let instance = Uuid::new_v4();
    let internal = format!("i-{}", instance.simple());
    sqlx::query("INSERT INTO app_registrations(id,app_id,app_key,app_instance_id,name,actor) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(actor,app_key) DO NOTHING")
        .bind(Uuid::new_v4()).bind(internal).bind(&v.id).bind(instance).bind(&v.name).bind(&p.id)
        .execute(&mut *tx).await?;
    let row =
        sqlx::query("SELECT * FROM app_registrations WHERE actor=$1 AND app_key=$2 FOR UPDATE")
            .bind(&p.id)
            .bind(&v.id)
            .fetch_one(&mut *tx)
            .await?;
    if row.get::<String, _>("name") != v.name {
        return Err(ApiError::conflict("registration_conflict"));
    }
    let row = if row.get::<&str, _>("status") == "pending" {
        create_for_requester(&mut tx, &row, &p.id).await?;
        sqlx::query("UPDATE app_registrations SET status='approved', updated_at=now() WHERE id=$1 RETURNING *")
            .bind(row.get::<Uuid, _>("id")).fetch_one(&mut *tx).await?
    } else {
        // Retries preserve both rejections and subsequent revocation of the dev grant.
        row
    };
    let result = view(&row);
    tx.commit().await?;
    Ok(RegistrationResult::Registered(result))
}
pub async fn list(s: &State, p: &Principal) -> ApiResult<Value> {
    crate::delegations::unrestricted(p)?;
    let admin = domain::admin(s, p).await.is_ok();
    let rows =
        sqlx::query("SELECT * FROM app_registrations WHERE actor=$1 OR $2 ORDER BY created_at,id")
            .bind(&p.id)
            .bind(admin)
            .fetch_all(&s.pool)
            .await?;
    Ok(json!(rows.iter().map(view).collect::<Vec<_>>()))
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub approve: bool,
}
pub async fn decide(s: &State, p: &Principal, id: Uuid, decision: Decision) -> ApiResult<Value> {
    domain::admin(s, p).await?;
    let mut tx = crate::policy::Write::begin(&s.pool).await?;
    let row = sqlx::query("SELECT * FROM app_registrations WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let status = if decision.approve {
        "approved"
    } else {
        "rejected"
    };
    let prior: String = row.get("status");
    if prior != "pending" {
        if prior != status {
            return Err(ApiError::conflict("registration_already_decided"));
        }
        return Ok(view(&row));
    }
    if decision.approve {
        create_for_requester(&mut tx, &row, &p.id).await?;
    }
    let row = sqlx::query("UPDATE app_registrations SET status=$2,decided_by=$3,updated_at=now() WHERE id=$1 RETURNING *").bind(id).bind(status).bind(&p.id).fetch_one(&mut *tx).await?;
    // Recheck once the registration, app and grant rows are held: a decision whose
    // administrator was revoked meanwhile rolls back together with its grant.
    tx.decide_platform(p, crate::policy::PlatformAction::Administer)
        .await?
        .commit()
        .await?;
    Ok(view(&row))
}
pub async fn users(s: &State, p: &Principal) -> ApiResult<Value> {
    domain::admin(s, p).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('id',id,'name',name,'admin',admin,'canDevelop',can_develop,'enabled',enabled) FROM users ORDER BY name,id").fetch_all(&s.pool).await?;
    Ok(json!(rows))
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DisplayName {
    pub name: String,
}
pub async fn rename(s: &State, p: &Principal, app: &str, v: DisplayName) -> ApiResult<Value> {
    domain::admin(s, p).await?;
    let name = v.name.trim();
    if name.is_empty() || name.len() > 120 {
        return Err(ApiError::bad("invalid_app_name"));
    }
    let mut tx = crate::policy::Write::begin(&s.pool).await?;
    let changed = sqlx::query("UPDATE apps SET name=$2 WHERE id=$1")
        .bind(app)
        .bind(name)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found());
    }
    // The update may wait on the app row; decide after it, holding the actor row.
    tx.decide_platform(p, crate::policy::PlatformAction::Administer)
        .await?
        .commit()
        .await?;
    Ok(
        json!({"appId":app,"name":name,"policy":"Platform display name; release manifest and application source are unchanged"}),
    )
}
