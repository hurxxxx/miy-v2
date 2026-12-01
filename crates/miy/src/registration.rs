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
    json!({"id":row.get::<Uuid,_>("id"),"appId":row.get::<String,_>("app_id"),"name":row.get::<String,_>("name"),"requestedBy":row.get::<String,_>("actor"),"status":row.get::<String,_>("status"),"decidedBy":row.get::<Option<String>,_>("decided_by")})
}
async fn create_for_requester(
    tx: &mut sqlx::PgConnection,
    row: &sqlx::postgres::PgRow,
    actor: &str,
) -> ApiResult<()> {
    let app: &str = row.get("app_id");
    let requester: &str = row.get("actor");
    sqlx::query("INSERT INTO apps(id,name) VALUES($1,$2)")
        .bind(app)
        .bind(row.get::<&str, _>("name"))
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

pub async fn request(s: &State, p: &Principal, v: domain::NewApp) -> ApiResult<Value> {
    if !contract::valid_id(&v.id) || v.name.trim().is_empty() || v.name.len() > 120 {
        return Err(ApiError::bad("invalid_app"));
    }
    let mut tx = crate::policy::Write::begin(&s.pool)
        .await?
        .decide_platform(p, crate::policy::PlatformAction::RequestApp)
        .await?;
    domain::reserve_organization_id(&mut tx, &v.id, true).await?;
    // The unique app ID serializes competing requests without giving the loser access.
    sqlx::query("INSERT INTO app_registrations(id,app_id,name,actor) VALUES($1,$2,$3,$4) ON CONFLICT(app_id) DO NOTHING").bind(Uuid::new_v4()).bind(&v.id).bind(&v.name).bind(&p.id).execute(&mut *tx).await?;
    let row = sqlx::query("SELECT * FROM app_registrations WHERE app_id=$1 FOR UPDATE")
        .bind(&v.id)
        .fetch_one(&mut *tx)
        .await?;
    if row.get::<String, _>("actor") != p.id || row.get::<String, _>("name") != v.name {
        return Err(ApiError::conflict("registration_conflict"));
    }
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM apps WHERE id=$1)")
        .bind(&v.id)
        .fetch_one(&mut *tx)
        .await?;
    if exists && row.get::<String, _>("status") != "approved" {
        return Err(ApiError::conflict("app_already_registered"));
    }
    let row = if row.get::<&str, _>("status") == "pending" {
        // Catalog and pre-registration grants share the per-app lock above.
        // An unclaimed name with preassigned permissions belongs to its designated developer.
        if crate::official_catalog::bundled_id(&v.id) {
            return Err(ApiError::conflict("official_app_id_reserved"));
        }
        let reserved: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM grants WHERE app_id=$1)
             AND NOT EXISTS(SELECT 1 FROM grants WHERE app_id=$1 AND user_id=$2
                            AND environment='dev' AND permission='develop')",
        )
        .bind(&v.id)
        .bind(&p.id)
        .fetch_one(&mut *tx)
        .await?;
        if reserved {
            return Err(ApiError::conflict("app_id_preassigned"));
        }
        create_for_requester(&mut tx, &row, &p.id).await?;
        sqlx::query("UPDATE app_registrations SET status='approved', updated_at=now() WHERE id=$1 RETURNING *")
            .bind(row.get::<Uuid, _>("id")).fetch_one(&mut *tx).await?
    } else {
        // Retries preserve both rejections and subsequent revocation of the dev grant.
        row
    };
    let result = view(&row);
    tx.commit().await?;
    Ok(result)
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
