//! An enabled creator registers a new app with access to its dev environment.
pub use crate::api_contract::AppRegistrationInput as Registration;
use crate::{
    State,
    api_contract::DevVisibility,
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
    visibility: DevVisibility,
) -> ApiResult<()> {
    let app: &str = row.get("app_id");
    let requester: &str = row.get("actor");
    if app == row.get::<&str, _>("app_key") {
        // A legacy administrator can reserve a not-yet-created ID by assigning
        // its dev/develop grant. The grant writer takes this same advisory lock.
        domain::reserve_organization_id(tx, app).await?;
        let preassigned: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM grants WHERE app_id=$1) AND NOT EXISTS(
                SELECT FROM grants WHERE app_id=$1 AND user_id=$2 AND environment='dev' AND permission='develop')",
        ).bind(app).bind(requester).fetch_one(&mut *tx).await?;
        if preassigned {
            return Err(ApiError::conflict("app_id_preassigned"));
        }
        // Never recycle the original CLI URL, even after permanent resource cleanup.
        let instance: Uuid = row.get("app_instance_id");
        sqlx::query("INSERT INTO legacy_app_aliases(app_key,app_instance_id) VALUES($1,$2) ON CONFLICT(app_key) DO NOTHING")
            .bind(app).bind(instance).execute(&mut *tx).await?;
        let reserved: Uuid =
            sqlx::query_scalar("SELECT app_instance_id FROM legacy_app_aliases WHERE app_key=$1")
                .bind(app)
                .fetch_one(&mut *tx)
                .await?;
        if reserved != instance {
            return Err(ApiError::conflict("registration_conflict"));
        }
    }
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
    if visibility == DevVisibility::Shared {
        sqlx::query("INSERT INTO app_admission(app_id,environment,mode,changed_by) VALUES($1,'dev','all',$2)")
            .bind(app).bind(actor).execute(&mut *tx).await?;
        crate::audit::record(
            tx,
            actor,
            "app.admission_set",
            &format!("app:{app}:dev:all"),
        )
        .await?;
    }
    let added = sqlx::query("INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,'dev','develop') ON CONFLICT DO NOTHING")
        .bind(requester).bind(app).execute(&mut *tx).await?.rows_affected();
    if added == 1 {
        let target = domain::grant_audit_target(requester, app, "dev", "develop", false, true);
        crate::audit::record(tx, actor, "grant.enabled", &target).await?;
    }
    Ok(())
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
    let (key, name, previous, visibility, legacy) = match &v {
        Registration::Owner(input) => (
            &input.app_key,
            &input.name,
            input.previous_app_instance_id,
            input.dev_visibility,
            false,
        ),
        Registration::Legacy(input) => (
            &input.id,
            &input.name,
            input.previous_app_instance_id,
            input.dev_visibility,
            input.previous_app_instance_id.is_none(),
        ),
    };
    if !contract::valid_id(key) || name.trim().is_empty() || name.len() > 120 {
        return Err(ApiError::bad("invalid_app"));
    }
    let mut tx = crate::policy::Write::begin(&s.pool)
        .await?
        .decide_platform(p, crate::policy::PlatformAction::RequestApp)
        .await?;
    // Global clients cannot distinguish two generations or prepend an owner to their URLs.
    // Serialize allocating a legacy address with both namespace modes and catalog imports.
    crate::official_catalog::lock_app(&mut tx, key).await?;
    let retired: Option<(Uuid,bool)> = sqlx::query_as(
        "SELECT id,storage_cleanup <> '{}'::jsonb FROM retired_app_instances WHERE owner_subject=$1 AND app_key=$2 ORDER BY deleted_at DESC,id DESC LIMIT 1",
    ).bind(&p.id).bind(key).fetch_optional(&mut *tx).await?;
    if retired.is_some_and(|(_, pending)| pending) {
        return Err(ApiError::conflict("deletion_in_progress"));
    }
    let retired = retired.map(|(id, _)| id);
    if retired != previous {
        return match (retired, previous) {
            (Some(previous), None) => Ok(RegistrationResult::Retired(previous)),
            _ => Err(ApiError::conflict("stale_app_generation")),
        };
    }
    let existing =
        sqlx::query("SELECT * FROM app_registrations WHERE actor=$1 AND app_key=$2 FOR UPDATE")
            .bind(&p.id)
            .bind(key)
            .fetch_optional(&mut *tx)
            .await?;
    let row = if let Some(row) = existing {
        if legacy && row.get::<&str, _>("app_id") != key {
            return Err(ApiError::conflict("app_instance_cli_required"));
        }
        row
    } else {
        let instance = Uuid::new_v4();
        let internal = if legacy {
            let in_use: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM legacy_app_aliases WHERE app_key=$1)
                    OR EXISTS(SELECT FROM apps WHERE id=$1 OR app_key=$1)
                    OR EXISTS(SELECT FROM app_registrations WHERE app_id=$1 OR app_key=$1)
                    OR EXISTS(SELECT FROM retired_app_instances WHERE app_key=$1)",
            )
            .bind(key)
            .fetch_one(&mut *tx)
            .await?;
            if in_use
                || key
                    .strip_prefix("i-")
                    .is_some_and(|suffix| suffix.len() == 32 && Uuid::parse_str(suffix).is_ok())
            {
                domain::reserve_organization_id(&mut tx, key).await?;
                return Err(ApiError::conflict("registration_conflict"));
            }
            key.to_string()
        } else {
            format!("i-{}", instance.simple())
        };
        sqlx::query("INSERT INTO app_registrations(id,app_id,app_key,app_instance_id,name,actor) VALUES($1,$2,$3,$4,$5,$6) RETURNING *")
            .bind(Uuid::new_v4()).bind(internal).bind(key).bind(instance).bind(name).bind(&p.id).fetch_one(&mut *tx).await?
    };
    if row.get::<&str, _>("name") != name {
        return Err(ApiError::conflict("registration_conflict"));
    }
    let row = if row.get::<&str, _>("status") == "pending" {
        create_for_requester(
            &mut tx,
            &row,
            &p.id,
            visibility.unwrap_or(DevVisibility::Private),
        )
        .await?;
        sqlx::query("UPDATE app_registrations SET status='approved', updated_at=now() WHERE id=$1 RETURNING *")
            .bind(row.get::<Uuid, _>("id")).fetch_one(&mut *tx).await?
    } else {
        // Retries preserve both rejections and subsequent revocation of the dev grant.
        row
    };
    let mut result = view(&row);
    if row.get::<&str, _>("status") == "approved" {
        let shared: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM app_admission WHERE app_id=$1 AND environment='dev' AND mode='all')")
            .bind(row.get::<&str, _>("app_id")).fetch_one(&mut *tx).await?;
        let current = if shared {
            DevVisibility::Shared
        } else {
            DevVisibility::Private
        };
        // An idempotent registration can never reopen an app after its access was changed.
        if visibility.is_some_and(|requested| requested != current) {
            return Err(ApiError::conflict("app_dev_visibility_conflict"));
        }
        result["devVisibility"] = json!(current);
    }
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
    // Both approval and a self-service retry lock the key before the request row.
    let key: String = sqlx::query_scalar("SELECT app_key FROM app_registrations WHERE id=$1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::not_found)?;
    crate::official_catalog::lock_app(&mut tx, &key).await?;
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
        create_for_requester(&mut tx, &row, &p.id, DevVisibility::Private).await?;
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

const APP_ICONS: &[&str] = &[
    "book-open",
    "briefcase",
    "calendar",
    "chart-bar-increasing",
    "clipboard-list",
    "folder",
    "folder-code",
    "layout-grid",
    "message-square",
    "palette",
    "puzzle",
    "wrench",
];

#[derive(serde::Deserialize, serde::Serialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeveloperSettings {
    dev_visibility: crate::api_contract::DevVisibility,
    icon_key: Option<String>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditSettings {
    expected: DeveloperSettings,
    settings: DeveloperSettings,
}

async fn owner_settings(
    conn: &mut sqlx::PgConnection,
    p: &Principal,
    instance: Uuid,
) -> ApiResult<(String, String, DeveloperSettings)> {
    crate::delegations::unrestricted(p)?;
    let (app,name,icon_key): (String,String, Option<String>) = sqlx::query_as("SELECT id,name,dev_icon_key FROM apps WHERE app_instance_id=$1 AND owner_subject=$2 FOR UPDATE")
        .bind(instance).bind(&p.id).fetch_optional(&mut *conn).await?.ok_or_else(ApiError::not_found)?;
    let shared: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM app_admission WHERE app_id=$1 AND environment='dev' AND mode='all')")
        .bind(&app).fetch_one(conn).await?;
    use crate::api_contract::DevVisibility::*;
    Ok((
        app,
        name,
        DeveloperSettings {
            dev_visibility: if shared { Shared } else { Private },
            icon_key,
        },
    ))
}

pub async fn get_settings(
    axum::extract::State(s): axum::extract::State<State>,
    axum::Extension(p): axum::Extension<Principal>,
    axum::extract::Path(instance): axum::extract::Path<Uuid>,
) -> ApiResult<axum::Json<Value>> {
    let mut tx = crate::policy::Write::begin(&s.pool).await?;
    let (app, name, settings) = owner_settings(&mut tx, &p, instance).await?;
    tx.decide(&p, &app, "dev", crate::policy::AppAction::Develop)
        .await?
        .commit()
        .await?;
    Ok(axum::Json(
        json!({"settings":settings,"icons":APP_ICONS,"name":name,"appId":app}),
    ))
}

pub async fn update_settings(
    axum::extract::State(s): axum::extract::State<State>,
    axum::Extension(p): axum::Extension<Principal>,
    axum::extract::Path(instance): axum::extract::Path<Uuid>,
    axum::Json(input): axum::Json<EditSettings>,
) -> ApiResult<axum::Json<Value>> {
    if input
        .settings
        .icon_key
        .as_deref()
        .is_some_and(|key| !APP_ICONS.contains(&key))
    {
        return Err(ApiError::bad("invalid_app_icon"));
    }
    let mut tx = crate::policy::Write::begin(&s.pool).await?;
    let (app, name, old) = owner_settings(&mut tx, &p, instance).await?;
    if old != input.expected {
        tx.decide(&p, &app, "dev", crate::policy::AppAction::Develop)
            .await?;
        return Err(ApiError::conflict("developer_settings_changed"));
    }
    let mode = if input.settings.dev_visibility == crate::api_contract::DevVisibility::Shared {
        "all"
    } else {
        "selected"
    };
    if old.dev_visibility != input.settings.dev_visibility {
        sqlx::query("INSERT INTO app_admission(app_id,environment,mode,changed_by) VALUES($1,'dev',$2,$3)
            ON CONFLICT(app_id,environment) DO UPDATE SET mode=excluded.mode,changed_by=excluded.changed_by,changed_at=now()")
            .bind(&app).bind(mode).bind(&p.id).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE apps SET dev_icon_key=$2 WHERE id=$1")
        .bind(&app)
        .bind(&input.settings.icon_key)
        .execute(&mut *tx)
        .await?;
    let mut tx = tx
        .decide(&p, &app, "dev", crate::policy::AppAction::Develop)
        .await?;
    crate::audit::record(
        &mut tx,
        &p.id,
        "app.developer_settings",
        &format!(
            "{instance}:dev:{mode}:{}",
            input.settings.icon_key.as_deref().unwrap_or("default")
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(axum::Json(
        json!({"settings":input.settings,"icons":APP_ICONS,"name":name,"appId":app}),
    ))
}
