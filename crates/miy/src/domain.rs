use crate::{
    State,
    auth::{BrowserPurpose, Principal},
    contract::{self, Manifest},
    http::{ApiError, ApiResult},
    policy::{self, AppAction},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

pub async fn seed(pool: &sqlx::PgPool) -> anyhow::Result<()> {
    for (i, n) in ["admin", "developer", "alice", "bob"].iter().enumerate() {
        sqlx::query("INSERT INTO users(id,name,admin,can_develop) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
            .bind(format!("00000000-0000-4000-8000-{:012}", i + 1))
            .bind(n)
            .bind(i == 0)
            .bind(i == 1)
            .execute(pool)
            .await?;
    }
    Ok(())
}
pub async fn admin(state: &State, p: &Principal) -> ApiResult<()> {
    if p.browser_purpose.is_some_and(BrowserPurpose::portal) {
        return Err(ApiError::forbidden());
    }
    crate::delegations::unrestricted(p)?;
    let yes: bool = sqlx::query_scalar(
        "SELECT COALESCE((SELECT admin AND enabled FROM users WHERE id=$1),false)",
    )
    .bind(&p.id)
    .fetch_one(&state.pool)
    .await?;
    if yes {
        Ok(())
    } else {
        Err(ApiError::forbidden())
    }
}
pub async fn me(state: &State, p: &Principal) -> ApiResult<Value> {
    crate::auth_sessions::ensure_active(&state.pool, &p.id).await?;
    let row = sqlx::query("SELECT name,admin,can_develop FROM users WHERE id=$1")
        .bind(&p.id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(ApiError::forbidden)?;
    let delegation = if let Some(id) = p.delegation_id {
        Some(crate::delegations::active(&state.pool, &p.id, id).await?)
    } else {
        None
    };
    let grants:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('appId',app_id,'environment',environment,'permission',permission) FROM effective_grants WHERE user_id=$1 ORDER BY app_id,environment,permission")
        .bind(&p.id).fetch_all(&state.pool).await?;
    let grants: Vec<Value> = grants
        .into_iter()
        .filter(|g| {
            delegation
                .as_ref()
                .is_none_or(|d| g["appId"] == d.app_id && g["environment"] == d.environment)
        })
        .collect();
    let portal = p.browser_purpose.is_some_and(BrowserPurpose::portal);
    let administrator = row.get::<bool, _>("admin") && p.delegation_id.is_none();
    // This is a navigation hint, never authority. Each console operation still
    // checks the current account and app/environment permissions on the server.
    let can_manage_console = p.delegation_id.is_none()
        && p.scopes.iter().any(|scope| scope == "miy.dev")
        && (administrator
            || row.get::<bool, _>("can_develop")
            || grants
                .iter()
                .any(|grant| matches!(grant["permission"].as_str(), Some("develop" | "deploy"))));
    let developer_settings_apps: Vec<Uuid> = if can_manage_console {
        sqlx::query_scalar(
            "SELECT app_instance_id FROM apps a WHERE a.owner_subject=$1
            AND ($2 OR EXISTS (SELECT FROM effective_grants g WHERE g.user_id=$1 AND g.app_id=a.id
                AND g.environment='dev' AND g.permission='develop')) ORDER BY a.app_instance_id",
        )
        .bind(&p.id)
        .bind(administrator)
        .fetch_all(&state.pool)
        .await?
    } else {
        Vec::new()
    };
    let grants: Vec<Value> = grants
        .into_iter()
        .filter(|grant| !portal || grant["permission"] == "use")
        .collect();
    let preferences = crate::preferences::read(
        &state.pool,
        p,
        p.browser_purpose.and_then(|purpose| purpose.environment()),
    )
    .await?;
    Ok(json!({
        "id":p.id,"name":row.get::<String,_>("name"),"admin":administrator && !portal,
        "preferences":preferences,
        "grants":grants,"csrf":p.csrf,"development":p.development,"delegation":delegation,
        "browserPurpose":p.browser_purpose.map(|purpose| purpose.as_str()),
        "portalOrigin":state.auth.origin,"consoleOrigin":state.auth.console_origin,"devPortalOrigin":state.auth.dev_portal_origin,
        "canManageConsole":can_manage_console,"developerSettingsApps":developer_settings_apps,
    }))
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewApp {
    pub id: String,
    pub name: String,
}

/// Serialize a new organization ID with host-managed catalog imports. Reservations
/// in the shipped catalog also apply before the first catalog import.
pub(crate) async fn reserve_organization_id(
    tx: &mut sqlx::PgConnection,
    app: &str,
) -> ApiResult<()> {
    crate::official_catalog::lock_app(tx, app).await?;
    let reserved: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM official_apps WHERE app_id=$1)
             OR $2",
    )
    .bind(app)
    .bind(crate::official_catalog::bundled_id(app))
    .fetch_one(&mut *tx)
    .await?;
    if reserved {
        return Err(ApiError::conflict("official_app_id_reserved"));
    }
    Ok(())
}

/// Fixture routes have no server build receipt and must not create a release,
/// installation or database preparation job for an official product.
async fn require_fixture_app(pool: &sqlx::PgPool, app: &str) -> ApiResult<()> {
    let official: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM official_apps WHERE app_id=a.id) FROM apps a WHERE a.id=$1",
    )
    .bind(app)
    .fetch_optional(pool)
    .await?
    .ok_or_else(ApiError::not_found)?;
    if official {
        return Err(ApiError::conflict("official_app_requires_server_build"));
    }
    Ok(())
}

pub async fn create_app(state: &State, p: &Principal, v: NewApp) -> ApiResult<Value> {
    admin(state, p).await?;
    if !contract::valid_id(&v.id) || v.name.trim().is_empty() || v.name.len() > 120 {
        return Err(ApiError::bad("invalid_app"));
    }
    let mut tx = crate::policy::Write::begin(&state.pool).await?;
    reserve_organization_id(&mut tx, &v.id).await?;
    sqlx::query("INSERT INTO apps(id,name) VALUES($1,$2)")
        .bind(&v.id)
        .bind(&v.name)
        .execute(&mut *tx)
        .await?;
    // The insert may wait for a concurrent one with the same ID; decide after it.
    tx.decide_platform(p, crate::policy::PlatformAction::Administer)
        .await?
        .commit()
        .await?;
    Ok(json!({"id":v.id,"name":v.name}))
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewRelease {
    pub artifact_hash: String,
}
pub async fn create_release(
    state: &State,
    p: &Principal,
    app: &str,
    v: NewRelease,
) -> ApiResult<Value> {
    policy::require(state, p, app, "dev", AppAction::Develop).await?;
    require_fixture_app(&state.pool, app).await?;
    let path = contract::verified_artifact(&state.artifacts, &v.artifact_hash)
        .map_err(|_| ApiError::bad("invalid_artifact"))?;
    let m: Manifest = serde_json::from_slice(&std::fs::read(path.join("manifest.json"))?)
        .map_err(|_| ApiError::bad("invalid_manifest"))?;
    contract::validate(&m).map_err(ApiError::bad_owned)?;
    if m.id != crate::app_identity::key(&state.pool, app).await?
        || !path.join("ui").join(&m.ui.module_entry).is_file()
        || !path.join("migrations").is_dir()
    {
        return Err(ApiError::bad("invalid_artifact"));
    }
    let id = Uuid::new_v4();
    let mut tx = policy::Write::begin(&state.pool).await?;
    sqlx::query(
        "INSERT INTO releases(id,app_id,version,artifact_hash,manifest) VALUES($1,$2,$3,$4,$5)",
    )
    .bind(id)
    .bind(app)
    .bind(&m.version)
    .bind(&v.artifact_hash)
    .bind(serde_json::to_value(&m)?)
    .execute(&mut *tx)
    .await?;
    tx.decide(p, app, "dev", AppAction::Develop)
        .await?
        .commit()
        .await?;
    Ok(json!({"id":id,"artifactHash":v.artifact_hash,"manifest":m,"kind":"validation_fixture"}))
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewInstallation {
    pub app_id: String,
    pub environment: String,
    pub release_id: Uuid,
}
pub async fn create_installation(
    state: &State,
    p: &Principal,
    v: NewInstallation,
) -> ApiResult<Value> {
    if !["dev", "prod"].contains(&v.environment.as_str()) {
        return Err(ApiError::bad("invalid_environment"));
    }
    policy::require(state, p, &v.app_id, &v.environment, AppAction::Develop).await?;
    if v.environment == "prod" {
        return Err(ApiError::bad("use_checked_release_promotion_for_prod"));
    }
    require_fixture_app(&state.pool, &v.app_id).await?;
    let matches: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM releases WHERE id=$1 AND app_id=$2)")
            .bind(v.release_id)
            .bind(&v.app_id)
            .fetch_one(&state.pool)
            .await?;
    if !matches {
        return Err(ApiError::bad("release_app_mismatch"));
    }
    let mut tx = policy::Write::begin(&state.pool).await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO installations(id,app_id,environment,release_id)
         SELECT initial_dev_installation_id,id,'dev',$2 FROM apps WHERE id=$1 RETURNING id",
    )
    .bind(&v.app_id)
    .bind(v.release_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.decide(p, &v.app_id, &v.environment, AppAction::Develop)
        .await?
        .commit()
        .await?;
    Ok(
        json!({"id":id,"appId":v.app_id,"environment":v.environment,"runtimeStatus":"not_deployed","desiredState":"stopped"}),
    )
}
/// Installations the user may open now (rail, launcher, app detail).
pub async fn installations(state: &State, p: &Principal) -> ApiResult<Value> {
    installation_list(state, p, false).await
}
/// Per-app runtime management, including non-administrator developers/deployers.
/// The company switch blocks use, not runtime control, so disabled apps stay listed;
/// `canOpen` describes the user's portal admission, not a console app execution route.
pub async fn managed_installations(state: &State, p: &Principal) -> ApiResult<Value> {
    if p.browser_purpose.is_some_and(BrowserPurpose::portal) {
        return Err(ApiError::forbidden());
    }
    crate::auth_sessions::ensure_active(&state.pool, &p.id).await?;
    installation_list(state, p, true).await
}
async fn installation_list(state: &State, p: &Principal, managed: bool) -> ApiResult<Value> {
    let console_viewer = (managed
        && p.browser_purpose == Some(BrowserPurpose::Console)
        && p.delegation_id.is_none())
    .then_some(&p.id);
    let outcome = crate::promotion::latest_outcome();
    let rows: Vec<Value> = sqlx::query_scalar(&format!("SELECT {INSTALLATION_ROW} || jsonb_build_object('promotionOutcome',{outcome}) FROM installations t JOIN releases r ON r.id=t.release_id JOIN apps a ON a.id=t.app_id ORDER BY a.name,t.environment"))
        .bind(console_viewer)
        .fetch_all(&state.pool)
        .await?;
    let facts = policy::Facts::load(&state.pool, p, None).await?;
    let mut out = Vec::new();
    for row in rows {
        let item = installation_view(row, &facts)?;
        if !managed
            && item.runtime_status == "removed"
            && p.browser_purpose.is_some_and(BrowserPurpose::portal)
        {
            continue;
        }
        if (managed && item.can_manage) || (!managed && item.can_open) {
            out.push(item);
        }
    }
    Ok(serde_json::to_value(out)?)
}
/// One installation for [`installation_view`]; every installation list selects it
/// over `installations t JOIN releases r JOIN apps a`. The display values are set
/// from the policy afterwards.
pub(crate) const INSTALLATION_ROW: &str = "jsonb_build_object('appInstanceId',a.app_instance_id,'appKey',a.app_key,'ownerSubject',a.owner_subject,'ownerName',(SELECT u.name FROM users u WHERE u.id=a.owner_subject),'devVisibility',CASE WHEN t.environment='dev' AND a.owner_subject IS NOT NULL THEN CASE WHEN EXISTS(SELECT FROM app_admission adm WHERE adm.app_id=t.app_id AND adm.environment='dev' AND adm.mode='all') THEN 'shared' ELSE 'private' END END,'id',t.id,'appId',t.app_id,'name',a.name,'iconKey',CASE WHEN t.environment='dev' THEN a.dev_icon_key ELSE t.promoted_icon_key END,'manifestName',r.manifest->>'name','version',r.version,'environment',t.environment,'releaseId',t.release_id,'distribution',
    COALESCE((SELECT CASE WHEN o.default_install THEN 'default_official' ELSE 'optional_official' END
                FROM official_apps o WHERE o.app_id=t.app_id AND o.app_id=r.app_id AND r.official_version=r.version), 'organization'),
    'kind',CASE WHEN r.image_id IS NULL THEN 'validation_fixture' ELSE 'docker_app' END,'imageId',r.image_id,'sourceCommit',r.source_commit,'dbStatus',t.db_status,'runtimeStatus',t.runtime_status,'desiredState',t.desired_state,
    'updateInProgress',CASE WHEN t.runtime_status IN ('deploying','starting','recovery_required') AND EXISTS(
        SELECT FROM runtime_jobs active WHERE active.installation_id=t.id
          AND active.action IN ('deploy','promote','restart')
          AND (active.status='running' OR (active.status='queued' AND active.expected_checked_at IS NOT NULL
               AND active.step IN ('stopping_previous','preparing_database','creating_container','starting_container','health_check','restart')))
    ) THEN true END,'generation',t.control_generation,'health',jsonb_build_object('status',t.health_status,'consecutiveFailures',t.health_failures,'checkedAt',t.health_checked_at,'errorCode',t.health_error),'ui',jsonb_build_object('entry','/artifacts/'||r.artifact_hash||'/ui/'||(r.manifest->'ui'->>'moduleEntry'),'export',r.manifest->'ui'->>'moduleExport','contractVersion',r.manifest->'ui'->>'contractVersion'),'lastOperation',(SELECT jsonb_build_object('id',j.id,'releaseId',j.release_id,'action',j.action,'status',j.status,'step',j.step,'errorCode',j.error_code,'migrationFailure',j.migration_failure,'retryable',j.retryable) FROM runtime_jobs j WHERE j.app_id=t.app_id AND j.environment=t.environment ORDER BY j.created_at DESC,j.id DESC LIMIT 1),'promotionRequest',CASE WHEN t.environment='dev' THEN (SELECT jsonb_build_object('id',pr.id,'releaseId',pr.release_id,'actor',pr.actor,'actorName',(SELECT u.name FROM users u WHERE u.id=pr.actor),'submittedAt',pr.submitted_at,'summary',pr.summary) FROM promotion_requests pr WHERE pr.app_id=t.app_id AND pr.decision IS NULL) END,
    'acceptance',(SELECT jsonb_build_object('recordedBy',c.actor,'recordedByName',(SELECT u.name FROM users u WHERE u.id=c.actor),'note',c.note,'checks',c.checks,'structured',jsonb_array_length(c.checks)>0,'checkedAt',c.checked_at) FROM release_checks c WHERE c.release_id=r.id),'appDisabled',EXISTS(SELECT 1 FROM app_controls c WHERE c.app_id=t.app_id AND c.disabled),'canOpen',false,'canManage',false,'canPromote',false,'panels',CASE WHEN jsonb_typeof(r.manifest->'panels')='array' THEN r.manifest->'panels' ELSE '[]'::jsonb END)
    || COALESCE((SELECT CASE WHEN pr.release_id=t.release_id AND pr.decision IN ('withdrawn','rejected')
         THEN jsonb_build_object(
            'closedPromotionRequest',jsonb_build_object('id',pr.id,'releaseId',pr.release_id,'decision',pr.decision),
            'promotionRejection',CASE WHEN pr.decision='rejected' THEN pr.reason END)
         END
       FROM promotion_requests pr WHERE t.environment='dev' AND pr.app_id=t.app_id
       ORDER BY pr.submitted_at DESC, pr.id DESC LIMIT 1), '{}'::jsonb)";
/// The installation in `row` ([`INSTALLATION_ROW`]) with the decisions `facts` give:
/// the display values, and operational details only with management read. Preserve
/// the published field names/types for the SDK and older CLI clients.
pub(crate) fn installation_view(
    row: Value,
    facts: &policy::Facts,
) -> ApiResult<crate::api_contract::Installation> {
    let mut item: crate::api_contract::Installation = serde_json::from_value(row)?;
    let flags = facts.flags(&item.app_id, item.environment.as_str());
    item.can_open = flags.can_open;
    item.can_inspect = flags.can_inspect;
    item.inspection_only = flags.inspection_only;
    if item.runtime_status == "removed" {
        item.can_inspect = false;
        item.can_open &= !item.inspection_only;
        item.inspection_only = false;
    } else if item.inspection_only {
        item.panels.clear();
    }
    item.can_manage = flags.can_manage;
    item.can_promote = flags.can_promote;
    // A promoted release still points at the developer's original evidence.
    // Reading prod operations alone does not grant access to dev notes or names.
    if !flags.can_manage || !facts.flags(&item.app_id, "dev").can_manage {
        item.owner_name = None;
        item.acceptance = None;
    }
    // Application history belongs to the dev installation. A prod review
    // is a separate, deliberately smaller projection of a pending request.
    if !flags.can_manage || item.environment.as_str() != "dev" {
        item.promotion_request = None;
        item.promotion_rejection = None;
        item.closed_promotion_request = None;
        item.promotion_outcome = None;
    }
    if !flags.can_manage {
        item.last_operation = None;
        item.image_id = None;
        item.source_commit = None;
        item.health.error_code = None;
    }
    Ok(item)
}
/// Load an installation the principal may use ([`AppAction::Use`]).
pub async fn installation(
    state: &State,
    p: &Principal,
    id: Uuid,
) -> ApiResult<sqlx::postgres::PgRow> {
    Ok(installation_access(state, p, id).await?.0)
}

/// Use and the app-local owner claim must be based on the same user and scope.
pub(crate) async fn installation_access(
    state: &State,
    p: &Principal,
    id: Uuid,
) -> ApiResult<(sqlx::postgres::PgRow, bool)> {
    let row = sqlx::query("SELECT * FROM installations WHERE id=$1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (app, env): (String, String) = (row.get("app_id"), row.get("environment"));
    let facts = policy::Facts::load(&state.pool, p, Some(&app)).await?;
    facts.decide(&app, &env, AppAction::Use)?;
    Ok((row, facts.app_owner(&app, &env)))
}
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Prepare {
    pub installation_id: Uuid,
    pub release_id: Uuid,
    pub idempotency_key: String,
}
pub async fn prepare(state: &State, p: &Principal, v: Prepare) -> ApiResult<Value> {
    let inst = sqlx::query("SELECT * FROM installations WHERE id=$1")
        .bind(v.installation_id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (app, env): (String, String) = (inst.get("app_id"), inst.get("environment"));
    policy::require(
        state,
        p,
        &app,
        &env,
        // The receipt is the stored job, so admission also needs read (like runtime
        // requests): a read-less delegation is refused before anything is inserted.
        AppAction::Request(crate::delegations::Action::PrepareDatabase),
    )
    .await?;
    if inst.get::<String, _>("environment") != "dev" {
        return Err(ApiError::forbidden());
    }
    require_fixture_app(&state.pool, &app).await?;
    if inst.get::<Option<String>, _>("runtime_image").is_some() {
        return Err(ApiError::conflict("deploy_image_for_database_changes"));
    }
    if v.idempotency_key.is_empty() || v.idempotency_key.len() > 128 {
        return Err(ApiError::bad("invalid_idempotency_key"));
    }
    let yes: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM releases WHERE id=$1 AND app_id=$2)")
            .bind(v.release_id)
            .bind(inst.get::<String, _>("app_id"))
            .fetch_one(&state.pool)
            .await?;
    if !yes {
        return Err(ApiError::bad("release_app_mismatch"));
    }
    let input = contract::hash(format!("{}:{}", v.installation_id, v.release_id));
    let id = Uuid::new_v4();
    let mut tx = policy::Write::begin(&state.pool).await?;
    sqlx::query("INSERT INTO jobs(id,installation_id,release_id,actor,idempotency_key,input_hash,delegation_id) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(actor,idempotency_key) DO NOTHING")
        .bind(id).bind(v.installation_id).bind(v.release_id).bind(&p.id).bind(&v.idempotency_key).bind(&input).bind(p.delegation_id).execute(&mut *tx).await?;
    let row = sqlx::query("SELECT * FROM jobs WHERE actor=$1 AND idempotency_key=$2")
        .bind(&p.id)
        .bind(&v.idempotency_key)
        .fetch_one(&mut *tx)
        .await?;
    if row.get::<String, _>("input_hash") != input
        || row.get::<Option<Uuid>, _>("delegation_id") != p.delegation_id
    {
        return Err(ApiError::conflict("idempotency_conflict"));
    }
    // Decide after the insert waited on any competing request with this key; the
    // receipt is the row read here, not a second authorization after commit.
    let receipt = job_view(&row);
    tx.decide(
        p,
        &app,
        &env,
        AppAction::Request(crate::delegations::Action::PrepareDatabase),
    )
    .await?
    .commit()
    .await?;
    Ok(receipt)
}
pub async fn get_job(state: &State, p: &Principal, id: Uuid) -> ApiResult<Value> {
    let row = sqlx::query("SELECT j.*,t.app_id,t.environment FROM jobs j JOIN installations t ON t.id=j.installation_id WHERE j.id=$1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(ApiError::not_found)?;
    policy::require(
        state,
        p,
        row.get("app_id"),
        row.get("environment"),
        AppAction::Observe,
    )
    .await?;
    Ok(job_view(&row))
}
fn job_view(row: &sqlx::postgres::PgRow) -> Value {
    json!({"id":row.get::<Uuid,_>("id"),"installationId":row.get::<Uuid,_>("installation_id"),"releaseId":row.get::<Uuid,_>("release_id"),"status":row.get::<String,_>("status"),"step":row.get::<String,_>("step"),"errorCode":row.get::<Option<String>,_>("error_code")})
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Grant {
    pub user_id: String,
    pub app_id: String,
    pub environment: String,
    pub permission: String,
    pub enabled: bool,
}
pub async fn grant(
    state: &State,
    p: &Principal,
    headers: &axum::http::HeaderMap,
    v: Grant,
) -> ApiResult<Value> {
    let result = change_grant(state, p, headers, &v).await;
    if let Err(error) = &result
        && (error.status == axum::http::StatusCode::FORBIDDEN
            || error.code == "deploy_requires_prod")
    {
        // Only the refusal is recorded outside the failed transaction. A
        // successful assignment and its audit still commit together below.
        crate::audit::rejected_grant(state, &p.id, &v, &error.code).await;
    }
    result
}

async fn change_grant(
    state: &State,
    p: &Principal,
    headers: &axum::http::HeaderMap,
    v: &Grant,
) -> ApiResult<Value> {
    match p.browser_purpose {
        Some(BrowserPurpose::Console) if p.verified_browser() => {
            // All direct console access changes require a recent sign-in.
            crate::session_control::recent(state, p, headers).await?;
        }
        // Local development accounts can manage ordinary fixture permissions.
        // They cannot authorize production deployment access below.
        Some(BrowserPurpose::Console)
            if p.development
                && state.auth.development_login
                && p.csrf.is_some()
                && p.browser_source.is_none()
                && p.preview_login.is_none()
                && p.cli_session_id.is_none()
                && p.delegation_id.is_none() => {}
        None if p.cli_session_id.is_some()
            && p.browser_source.is_none()
            && p.preview_login.is_none() => {}
        // The retired CLI flow has no verifiable console sign-in. A device
        // session is required even if the old credential is still readable.
        None if p.cli_session_id.is_none()
            && p.browser_source.is_none()
            && !p.development
            && p.csrf.is_none()
            && p.preview_login.is_none()
            && p.delegation_id.is_none() =>
        {
            return Err(ApiError::forbidden_code("cli_upgrade_required"));
        }
        _ => return Err(ApiError::forbidden()),
    }
    admin(state, p).await?;
    if !["dev", "prod"].contains(&v.environment.as_str())
        || !["use", "develop", "deploy"].contains(&v.permission.as_str())
    {
        return Err(ApiError::bad("invalid_grant"));
    }
    // A development deployment is authorized by develop. Old dev/deploy
    // rows must stay revocable, even when the application was never claimed.
    if v.enabled && v.environment == "dev" && v.permission == "deploy" {
        return Err(ApiError::bad("deploy_requires_prod"));
    }
    if v.enabled && !contract::valid_id(&v.app_id) {
        return Err(ApiError::bad("invalid_app_id"));
    }
    let mut tx = crate::policy::Write::begin(&state.pool).await?;
    // Preassigned grants can exist before the app. Serialize them with the
    // catalog's first claim so an import never inherits an earlier grant.
    crate::official_catalog::lock_app(&mut tx, &v.app_id).await?;
    let user_name: String = sqlx::query_scalar("SELECT name FROM users WHERE id=$1 FOR KEY SHARE")
        .bind(&v.user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::bad("grant_user_not_found"))?;
    let changed = if v.enabled {
        sqlx::query("INSERT INTO grants VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
            .bind(&v.user_id)
            .bind(&v.app_id)
            .bind(&v.environment)
            .bind(&v.permission)
            .execute(&mut *tx)
            .await?
            .rows_affected()
    } else {
        sqlx::query("DELETE FROM grants WHERE user_id=$1 AND app_id=$2 AND environment=$3 AND permission=$4").bind(&v.user_id).bind(&v.app_id).bind(&v.environment).bind(&v.permission).execute(&mut *tx).await?.rows_affected()
    };
    let mut tx = tx
        .decide_platform(p, crate::policy::PlatformAction::Administer)
        .await?;
    if v.environment == "prod" && v.permission == "deploy" {
        match p.browser_purpose {
            // Direct console sessions passed the check above.
            Some(BrowserPurpose::Console) if p.verified_browser() => (),
            None => crate::session_control::recent_cli(&mut tx, p).await?,
            _ => return Err(ApiError::forbidden()),
        }
    }
    let before = if v.enabled {
        changed == 0
    } else {
        changed != 0
    };
    let action = if v.enabled {
        "grant.enabled"
    } else {
        "grant.disabled"
    };
    let target = grant_audit_target(
        &v.user_id,
        &v.app_id,
        &v.environment,
        &v.permission,
        before,
        v.enabled,
    );
    crate::audit::record(&mut tx, &p.id, action, &target).await?;
    // Return the resulting portal rights from the authorized transaction.
    // There is no follow-up request that could fail after a successful commit.
    let (app_name, access) = crate::policy::account_access::grant_summary(&mut tx, v).await?;
    tx.commit().await?;
    Ok(json!({
        "updated":changed!=0,"changed":changed!=0,"enabled":v.enabled,
        "userId":v.user_id,"userName":user_name,"appId":v.app_id,"appName":app_name,
        "environment":v.environment,"permission":v.permission,"access":access
    }))
}
/// Audit target of a personal grant change; registration approval uses it too.
pub(crate) fn grant_audit_target(
    user: &str,
    app: &str,
    environment: &str,
    permission: &str,
    before: bool,
    after: bool,
) -> String {
    format!("user:{user}:app:{app}:{environment}:{permission}:from:{before}:to:{after}")
}
pub use crate::contract::get_contract;

fn response_schema<T: schemars::JsonSchema>() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<T>()
}

pub fn catalog() -> Value {
    const CONSOLE_ADMIN: &str = "Enabled platform administrator using a console browser session or a non-delegated CLI bearer. Bearer requests must omit Origin and can use the portal or console API origin.";
    let mut catalog = json!([
        {"id":"development_session_create","method":"POST","path":"/api/v1/apps/{app}/dev-sessions","permission":"CLI session + develop in dev","description":"CLI app dev creates one leased server development DB session per app, with immutable SQL migration history; preparation is worker-owned","input":schemars::schema_for!(crate::development::NewSession)},
        {"id":"development_session_get","method":"GET","path":"/api/v1/dev-sessions/{id}","permission":"own CLI session + develop","description":"Inspect queued/preparing/ready/failed database preparation; no connection secrets returned"},
        {"id":"development_session_heartbeat","method":"POST","path":"/api/v1/dev-sessions/{id}/heartbeat","permission":"own CLI session + develop","description":"Renew a 120-second development lease every 30 seconds; revoked parent sessions or grants cannot renew"},
        {"id":"development_session_close","method":"DELETE","path":"/api/v1/dev-sessions/{id}","permission":"own CLI session + develop","description":"CLI app dev-stop closes its development tunnel; persistent development database and data are preserved"},
        {"id":"runtime_preflight","method":"POST","path":"/api/v1/apps/{app}/runtime/preflight","permission":"develop in dev or deploy in prod","description":"Read exact runtime and database/schema revision before an operation; does not mutate resources","input":schemars::schema_for!(crate::runtime_contract::PreflightInput)},
        {"id":"runtime_job_events","method":"GET","path":"/api/v1/runtime/jobs/{id}/events","permission":"authorized job reader","description":"Read ordered cursor-based persistent job events; use CLI job watch"},
        {"id":"runtime_job_retry","method":"POST","path":"/api/v1/runtime/jobs/{id}/retry","permission":"develop in dev or deploy in prod","description":"Explicit retry of a retryable failed job after fresh preflight. Use CLI job retry. A dev version downgrade requires the reviewed plan and explicit confirmation"},
        {"id":"runtime_logs","method":"POST","path":"/api/v1/apps/{app}/logs","permission":"develop in dev or deploy in prod","description":"Request bounded application log collection; use CLI app logs"},
        {"id":"cli_sessions","method":"GET","path":"/api/v1/cli/sessions","permission":"authenticated owner","description":"List your CLI sessions; credentials are never returned"},
        {"id":"cli_session_revoke","method":"DELETE","path":"/api/v1/cli/sessions/{id}","permission":"authenticated owner","description":"Revoke a CLI session and its development database connections"},
        {"id":"list_components","method":"GET","path":"/api/v1/components","permission":"authenticated","description":"Live versioned component catalog, independent of CLI releases; compatibility and sha256 included"},
        {"id":"get_component","method":"GET","path":"/api/v1/components/{name}/{version}","permission":"authenticated","description":"Exact immutable component package, usage README and SHA-256; used by CLI and MCP"},
        {"id":"publish_component","method":"POST","path":"/api/v1/components","permission":"admin","description":"Publish immutable component source (maximum 2 MiB). No install scripts, no implicit app updates, no platform restart.","input":schemars::schema_for!(crate::component_registry::Package)},
        {"id":"cli_approve","method":"POST","path":"/api/v1/cli-authorizations/{id}/approve","permission":"none (retired)","description":"Retired pre-0.5 CLI browser approval; always 410 cli_upgrade_required. Use auth login of a supported CLI"},
        {"id":"cli_logout","method":"POST","path":"/api/v1/cli/logout","permission":"CLI bearer","description":"Revoke the current CLI credential"},
        {"id":"accept_release","method":"POST","path":"/api/v1/apps/{app}/test-acceptance","permission":"develop in dev","description":"Record actual test acceptance for the currently healthy dev release; required for production promotion","input":schemars::schema_for!(crate::runtime::ReleaseCheck)},
        {"id":"shared_directory","method":"GET","path":"/api/v1/installations/{id}/platform/directory","permission":"source use and current release approval for platform:directory:read","description":"Bounded active user/group directory. kind=users|groups|memberships, literal name q or exact user login/email (up to 254 characters), limit 1..100, cursor, comma-separated ids (max100). Memberships always belong to the authenticated original user and reject q; no caller-supplied userId or hierarchy inheritance.","input":schemars::schema_for!(crate::directory::DirectoryQuery)},
        {"id":"request_production_review","method":"POST","path":"/api/v1/apps/{app}/promotion-requests","permission":"develop in dev and the required submission action","description":"Submit an accepted dev release for review using one requestId, releaseId and summary. Does not deploy to prod.","input":schemars::schema_for!(crate::acceptance_contract::PromotionSubmission)},
        {"id":"get_production_requests","method":"GET","path":"/api/v1/apps/{app}/promotion-requests","permission":"authorized app developer or reviewer","description":"Dev managers can read 25 requests per page and pass nextBefore as before for older submissions. Direct production reviewers without dev management receive only the pending review summary for this app."},
        {"id":"resolve_production_request","method":"POST","path":"/api/v1/apps/{app}/promotion-requests/{id}/resolve","permission":"requester for withdrawal, authorized reviewer for rejection","description":"Withdraw a request or reject it with a reason. Approval uses the checked promotion path."},
        {"id":"preview_context","method":"GET","path":"/api/v1/preview/apps/{app}/browser/context","permission":"CLI developer or dev_session delegation on app/dev","description":"Local preview startup identity. Available before first dev deployment. Directory and other data calls check their own release permissions.","output":schemars::schema_for!(crate::api_contract::PreviewContext)},
        {"id":"preview_directory","method":"GET","path":"/api/v1/preview/apps/{app}/platform/directory","permission":"scoped preview browser grant, dev app use and current dev installation directory approval","description":"Same bounded directory query and safe DTO as installed apps; directory subject follows the dev portal browser session","input":schemars::schema_for!(crate::directory::DirectoryQuery)},
        {"id":"rename_app","method":"POST","path":"/api/v1/apps/{app}/name","permission":"admin","description":"Update platform display name explicitly; deployment never renames apps or changes manifest names","input":schemars::schema_for!(crate::registration::DisplayName)},
        {"id":"request_registration","method":"POST","path":"/api/v1/app-registrations","permission":"active undelegated user with miy.dev","description":"Ask for devVisibility (private or shared) before registering. The creator gets dev build/deploy immediately without administrator approval. Shared grants signed-in staff dev use after deployment. CLI 0.25 users can choose at /cli/apps/new before miy app register. Register an owner-scoped app with appKey and name. Legacy CLI clients register an available global id and retain its original API paths. To reuse a retired key, confirm its previous UUID.","input":schemars::schema_for!(crate::registration::Registration)},
        {"id":"list_registrations","method":"GET","path":"/api/v1/app-registrations","permission":"requester sees own, admin sees all","description":"List registration requests"},
        {"id":"decide_registration","method":"POST","path":"/api/v1/app-registrations/{id}/decision","permission":"admin","description":"Approve and grant requester develop access in dev, or reject","input":schemars::schema_for!(crate::registration::Decision)},
        {"id":"list_users","method":"GET","path":"/api/v1/users","permission":"admin","description":"List user IDs for permission management"},
        {"id":"create_app","method":"POST","path":"/api/v1/apps","permission":"admin","description":"Register an application","input":schemars::schema_for!(NewApp)},
        {"id":"create_release","method":"POST","path":"/api/v1/apps/{app}/releases","permission":"develop on app/dev","description":"Register a hash-verified immutable validation artifact","input":schemars::schema_for!(NewRelease)},
        {"id":"create_installation","method":"POST","path":"/api/v1/installations","permission":"develop on app/environment","description":"Create an app/environment installation; runtime remains not_deployed","input":schemars::schema_for!(NewInstallation)},
        {"id":"set_grant","method":"PUT","path":"/api/v1/grants","permission":"admin","description":"Grant or revoke app/environment permissions. Use develop for dev deployment. New deploy grants require prod. Both changed and updated are false if the direct grant already matched. A personal prod deploy change requires a console sign-in within 10 minutes, including the sign-in used to approve a CLI session. A prod deploy grant on a registered app allows deployment of that app and use of all dev and prod apps, including private apps. Business permissions are separate.","input":schemars::schema_for!(Grant)},
        {"id":"get_contract","method":"GET","path":"/api/v1/contracts","permission":"authenticated","description":"App/UI contract and standalone JSON Schema"},
        {"id":"catalog","method":"GET","path":"/api/v1/catalog","permission":"authenticated","description":"All implemented public V0-V1 JSON APIs"},
        {"id":"openapi","method":"GET","path":"/api/v1/openapi.json","permission":"authenticated","description":"OpenAPI specification for the implemented V0-V1 API scope"},
        {"id":"workspace_launcher","method":"GET","path":"/api/v1/me/workspaces","permission":"active prod portal browser session","description":"Destinations available to the signed-in user. Each destination checks access on entry."},
        {"id":"making","method":"GET","path":"/api/v1/me/making","permission":"active prod portal browser session","description":"Apps the signed-in user registered, with their progress, and whether the user has an active CLI connection. Read only."},
        {"id":"me","method":"GET","path":"/api/v1/me","permission":"authenticated","description":"Current user, personal preferences and effective app/environment grants"},
        {"id":"installations","method":"GET","path":"/api/v1/installations","permission":"use or develop","description":"Visible app installations and runtime UI metadata"},
        {"id":"validate_manifest","method":"POST","path":"/api/v1/contracts/validate","permission":"authenticated","description":"Validate manifest against pinned contract","input":schemars::schema_for!(Manifest)},
        {"id":"prepare_database","method":"POST","path":"/api/v1/database/prepare","permission":"develop on installation","description":"Prepare one installation DB and apply a registered release's migrations","input":schemars::schema_for!(Prepare)},
        {"id":"get_job","method":"GET","path":"/api/v1/jobs/{id}","permission":"management read on installation","description":"Read persistent database job state; app use alone cannot read operating records"},
        {"id":"runtime_request","method":"POST","path":"/api/v1/apps/{app}/runtime","permission":"dev/develop or prod/deploy; administrator implicit","description":"For dev use miy app build, miy app deploy --environment dev --dry-run, then miy app deploy --environment dev and miy app status --environment dev. HTTP MCP offers preview_dev_deployment, deploy_dev_build and get_dev_deployment. If releaseImpact.alreadyRunning is true, skip redundant redeployment unless interruption is intended. When releaseImpact.versionDowngrade is present, show current and requested versions and obtain explicit consent before submitting confirmed=true with the exact reviewed expectedState. The database is preserved. Deploy this app's succeeded server build or reuse its registered official releaseId in dev. Promote a dev-accepted release unchanged to prod (otherwise 409 server_build_required), or return prod to a release that it already ran on its present database schema; start/stop/restart/remove without restarting the platform. Remove preserves database.","input":schemars::schema_for!(crate::runtime::RuntimeRequest)},
        {"id":"runtime_job","method":"GET","path":"/api/v1/runtime/jobs/{id}","permission":"management read on app/environment","description":"Read deployment or lifecycle job state, including company-disabled apps; app use alone is insufficient"},
        {"id":"production_notices","method":"GET","path":"/api/v1/runtime/production-notices","permission":"direct console, current review or development access","description":"Count of reviews awaiting the caller and the caller's latest direct production request per readable development app, ten most recently updated apps. No notes, reviewer details or rejection text."},
        {"id":"production_review_inbox","method":"GET","path":"/api/v1/runtime/production-reviews","permission":"direct console session with per-app production promotion authority","description":"Pending requests for authorized production reviewers with the current production state of each requested platform permission. Excludes developer notes and user identities."},
        {"id":"runtime_installations","method":"GET","path":"/api/v1/runtime/installations","permission":"per-app management read with miy.dev","description":"Installations this developer, deployer or administrator may manage, including company-disabled apps. canOpen is portal admission; console credentials cannot run app UI/API."},
        {"id":"app_api_get","method":"GET","path":"/api/v1/installations/{id}/api/{path}","permission":"use or develop on installation","description":"Forward app-relative API path with verified signed identity. App enforces record ownership."},
        {"id":"app_api_post","method":"POST","path":"/api/v1/installations/{id}/api/{path}","permission":"use or develop on installation","description":"Write with current x-miy-release. Production requires the signed interactive frame. CLI tokens can write dev only."},
        {"id":"app_api_patch","method":"PATCH","path":"/api/v1/installations/{id}/api/{path}","permission":"use or develop on installation","description":"Update with current release. Production requires an interactive frame."},
        {"id":"app_api_delete","method":"DELETE","path":"/api/v1/installations/{id}/api/{path}","permission":"use or develop on installation","description":"Delete with current release. Production requires an interactive frame."}
    ]);
    // Personal settings and sessions (kept out of the literal above, which is at
    // the json! macro recursion limit).
    let personal = [
        json!({"id":"get_official_release","method":"GET","path":"/api/v1/admin/apps/{app}/official-release","permission":"app management read","description":"Read the latest published version on this site, its matching successful server build, and the caller's environment permissions."}),
        json!({"id":"list_database_inventory","method":"GET","path":"/api/v1/admin/databases","permission":"enabled administrator","description":"Reconcile registered resources, physical databases, verified archives and recent single-target jobs."}),
        json!({"id":"preflight_database_operation","method":"POST","path":"/api/v1/admin/databases/preflight","permission":"enabled administrator","description":"Inspect the named database or app UUID, blockers and exact operation fingerprint.","input":schemars::schema_for!(crate::database_lifecycle::Target)}),
        json!({"id":"submit_database_operation","method":"POST","path":"/api/v1/admin/databases/jobs","permission":"enabled administrator","description":"Submit a confirmed archive, verification, restore, physical purge or application retirement using its reviewed snapshot.","input":schemars::schema_for!(crate::database_lifecycle::Submit)}),
        json!({"id":"get_database_operation","method":"GET","path":"/api/v1/admin/databases/jobs/{id}","permission":"enabled administrator","description":"Read the durable operation state, reason for failure or retired app UUID."}),
        json!({"id":"get_development_context","method":"GET","path":"/api/v1/app-instances/{appInstanceId}/development-context","permission":"dev management read on this app instance","description":"Read instance, owner, effective actions, current development database, installation, release permission review and preview lease availability"}),
        json!({"id":"get_owned_development_context","method":"GET","path":"/api/v1/app-keys/{appKey}/development-context","permission":"owner and dev management read","description":"Resolve a personal project key. For shared apps supply the instance UUID."}),
        json!({
            "id":"integrated_search","method":"GET","path":"/api/v1/search",
            "permission":"portal user (own apps in this environment)","cookieOnly":true,
            "description":"Integrated search: each usable app that declares a search endpoint answers for this person; an app that does not answer is marked unavailable",
            "parameters":[
                {"name":"q","in":"query","required":true,"schema":{"type":"string","minLength":1,"maxLength":200}},
                {"name":"limit","in":"query","required":false,"schema":{"type":"integer","minimum":1,"maximum":10,"default":5}}
            ]
        }),
        json!({
            "id":"list_notifications","method":"GET","path":"/api/v1/notifications",
            "permission":"portal session (own notifications in this environment)","cookieOnly":true,
            "description":"List notifications, optionally checking source access with the app. Send id and check=true before opening an entry.",
            "parameters":[
                {"name":"limit","in":"query","schema":{"type":"integer","minimum":1,"maximum":100,"default":30}},
                {"name":"cursor","in":"query","schema":{"type":"string"}},
                {"name":"check","in":"query","schema":{"type":"boolean"}},
                {"name":"id","in":"query","schema":{"type":"string","format":"uuid"}}
            ]
        }),
        json!({"id":"list_own_dev_jobs","method":"GET","path":"/api/v1/dev/jobs","permission":"undelegated developer","description":"List recent own dev builds and deployments with their request and finish times, result version and failure code, including whether they can still be cancelled."}),
        json!({"id":"cancel_dev_job","method":"POST","path":"/api/v1/dev/jobs/{id}/cancel","permission":"job owner with current dev build or deployment permission","description":"Cancel a queued dev build or deployment before the first worker claim. Use miy job cancel ID or HTTP MCP cancel_dev_job. A 409 includes the current step."}),
        json!({"id":"recent_work","method":"GET","path":"/api/v1/me/recent-work","permission":"signed-in portal user","description":"Recently opened apps and readable visited documents, PMS spaces and tasks in this environment"}),
        json!({"id":"get_developer_settings","method":"GET","path":"/api/v1/app-instances/{id}/developer-settings","permission":"owner with current dev/develop","description":"Read the current dev test audience and icon choices for your app instance"}),
        json!({"id":"update_developer_settings","method":"PATCH","path":"/api/v1/app-instances/{id}/developer-settings","permission":"owner with current dev/develop","description":"Edit this instance's dev test audience and icon. Send the settings read from get_developer_settings as expected.","input":schemars::schema_for!(crate::registration::EditSettings)}),
        json!({"id":"home_cards","method":"GET","path":"/api/v1/home/cards","permission":"portal user (own apps in this environment)","description":"Summary cards from the apps' declared homeCard endpoints; an app that does not answer is marked unavailable"}),
        json!({"id":"launcher_categories","method":"GET","path":"/api/v1/launcher/categories","permission":"undelegated user","description":"Launcher categories in display order with their app IDs; grouping only, never access"}),
        json!({"id":"create_launcher_category","method":"POST","path":"/api/v1/launcher/categories","permission":"admin","description":"Add a launcher category","input":schemars::schema_for!(crate::launcher::NewCategory)}),
        json!({"id":"update_launcher_category","method":"PATCH","path":"/api/v1/launcher/categories/{id}","permission":"admin","description":"Rename, re-icon or move a launcher category","input":schemars::schema_for!(crate::launcher::CategoryUpdate)}),
        json!({"id":"delete_launcher_category","method":"DELETE","path":"/api/v1/launcher/categories/{id}","permission":"admin","description":"Delete a launcher category; its apps stay in the launcher uncategorized"}),
        json!({"id":"set_launcher_layout","method":"PUT","path":"/api/v1/launcher/categories/layout","permission":"admin","description":"Replace the whole arrangement: categories in order and each app in at most one","input":schemars::schema_for!(crate::launcher::Layout)}),
        json!({"id":"my_memberships","method":"GET","path":"/api/v1/me/memberships","permission":"direct browser session, own active memberships only","description":"Names of the signed-in user's active primary department and manually assigned groups. For display only."}),
        json!({"id":"browser_sessions","method":"GET","path":"/api/v1/me/sessions","permission":"undelegated user (own sessions only)","description":"Live browser sessions of the signed-in person on the portals and console; current marks this request's session"}),
        json!({"id":"revoke_browser_session","method":"DELETE","path":"/api/v1/me/sessions/{id}","permission":"undelegated user (own sessions only)","description":"End one of one's own browser sessions and the app frames launched from it; the current session ends by signing out"}),
        json!({"id":"update_preferences","method":"PATCH","path":"/api/v1/me/preferences","permission":"undelegated, enabled user (own record only)","description":"Change one's own display name, job title, display settings and launcher pins; omitted fields stay","input":schemars::schema_for!(crate::preferences::Update)}),
    ];
    catalog
        .as_array_mut()
        .expect("catalog array")
        .extend(personal);
    catalog.as_array_mut().unwrap().extend([
        json!({"id":"preview_browser_start","method":"POST","path":"/api/v1/preview/apps/{app}/browser/start","permission":"CLI DevSession on app/dev","description":"Register the preview instance, loopback port, state and S256 challenge."}),
        json!({"id":"preview_browser_authorize","method":"POST","path":"/api/v1/preview/browser/{id}/authorize","permission":"dev portal browser session with CSRF and current dev access","description":"Bind the login to the active portal session and return a one-time loopback code."}),
        json!({"id":"preview_browser_exchange","method":"POST","path":"/api/v1/preview/apps/{app}/browser/exchange","permission":"same CLI host credential, instance, code and PKCE verifier","description":"Redeem a single-use code for a scoped preview grant."}),
        json!({"id":"preview_browser_viewer","method":"GET","path":"/api/v1/preview/apps/{app}/browser/viewer","permission":"scoped preview grant and matching instance","description":"Resolve the current dev portal user after checking host and browser access."}),

        json!({"id":"admin_overview","method":"GET","path":"/api/v1/admin/overview","permission":CONSOLE_ADMIN,"consoleAdmin":true,"description":"Counts pending registrations, current installation approvals and runtime issues; returns an independent page of up to five installations for each queue.","output":response_schema::<crate::api_contract::AdminOverviewResponse>(),"parameters":[
            {"in":"query","name":"approvalCursor","schema":{"type":"string","maxLength":4096},"description":"Opaque approvalNextCursor from this actor's preceding approval page on the same credential surface."},
            {"in":"query","name":"runtimeCursor","schema":{"type":"string","maxLength":4096},"description":"Opaque runtimeNextCursor from this actor's preceding runtime page on the same credential surface."}
        ]}),
        json!({"id":"admin_user_directory","method":"GET","path":"/api/v1/users/directory","permission":CONSOLE_ADMIN,"consoleAdmin":true,"description":"User accounts ordered by case-insensitive name and ID and filtered by name or ID, role, status and primary organization. Descendant matching is a directory filter only.","output":response_schema::<crate::api_contract::AdminUserDirectoryPage>(),"parameters":[
            {"in":"query","name":"q","schema":{"type":"string"},"description":"Case-insensitive substring of name or ID. Trims surrounding whitespace and accepts up to 120 Unicode characters after trimming."},
            {"in":"query","name":"role","schema":{"type":"string","enum":["admin","developer","member"]},"description":"admin selects administrators, developer selects accounts with canDevelop enabled, and member selects accounts with neither flag."},
            {"in":"query","name":"status","schema":{"type":"string","enum":["enabled","disabled"]}},
            {"in":"query","name":"organization","schema":{"type":"string"},"description":"Organization UUID or unassigned"},
            {"in":"query","name":"descendants","schema":{"type":"boolean","default":false},"description":"Include descendants when organization names a UUID. Ignored for an omitted organization or unassigned."},
            {"in":"query","name":"limit","schema":{"type":"integer","minimum":1,"maximum":200,"default":50}},
            {"in":"query","name":"cursor","schema":{"type":"string","maxLength":4096},"description":"Opaque nextCursor from the previous page with the same filters, actor and credential surface."}
        ]}),
        json!({"id":"register_user","method":"POST","path":"/api/v1/users","permission":"admin","description":"Register a person by the identity provider's subject ID so they can sign in. Grants no app permission; 409 user_exists when already registered","input":schemars::schema_for!(crate::user_admin::Registration)}),
        json!({"id":"get_steward_assignment","method":"GET","path":"/api/v1/installations/{id}/steward-assignment","permission":"console administrator session","cookieOnly":true,"description":"Read installation consent and the latest one-time steward nomination, status and recovery reason."}),
        json!({"id":"nominate_installation_steward","method":"PUT","path":"/api/v1/installations/{id}/steward-assignment","permission":"console administrator session","cookieOnly":true,"description":"Nominate one active user for this installation. Send the expected assignment ID and a reason for recovery. Does not grant app admission or business permissions.","input":schemars::schema_for!(crate::installation_stewards::Nomination)}),
        json!({"id":"pending_steward_assignment","method":"GET","path":"/api/v1/installations/{id}/platform/steward-assignment","permission":"approved platform:stewards:claim, backend proof from the user's direct deployed frame","description":"For the signed-in nominee only, return assignmentId or null. No administrator identity is returned."}),
        json!({"id":"claim_steward_assignment","method":"POST","path":"/api/v1/installations/{id}/platform/steward-assignment","permission":"approved platform:stewards:claim, direct frame backend","description":"SDK step under the app roster lock. Refuses recovery while any current steward is active.","input":schemars::schema_for!(crate::installation_stewards::Claim)}),
        json!({"id":"confirm_steward_assignment","method":"POST","path":"/api/v1/installations/{id}/platform/steward-assignment/applied","permission":"approved platform:stewards:claim, direct frame backend","description":"Idempotently acknowledge the committed app receipt.","input":schemars::schema_for!(crate::installation_stewards::Receipt)}),
        json!({"id":"file_quota","method":"GET, PUT, DELETE","path":"/api/v1/installations/{id}/file-quota","permission":"admin (console)","description":"An installation's file storage limits and use. PUT sets maxBytes/maxFiles, DELETE returns to the defaults; existing files stay, new reservations above the limit are refused. Audited as file.quota_set","input":schemars::schema_for!(crate::storage::QuotaInput)}),
        json!({"id":"sign_in_as_user","method":"POST","path":"/api/v1/users/{id}/sign-in-as","permission":"console administrator browser session","cookieOnly":true,"description":"Start a user switch: a 60-second one-time link that signs this browser in to the prod or dev portal as that person. Audited as user.sign_in_as; the session ends when the starting administrator is disabled or loses administration","input":schemars::schema_for!(crate::user_switch::Start)}),
        json!({"id":"update_user","method":"PATCH","path":"/api/v1/users/{id}","permission":"admin","description":"Change a registered person's display name, administrator role or app-registration eligibility. The last enabled administrator keeps the role","input":schemars::schema_for!(crate::user_admin::Update)}),
        json!({"id":"app_frame_launch","method":"POST","path":"/api/v1/app-frames","permission":"portal session; use on the installation in this portal's environment","description":"One-time code (60 s) that opens one cross-origin frame of a running installation. The portal posts it as a form to launchUrl inside a new iframe; the frame origin belongs to that installation only.","input":schemars::schema_for!(crate::app_frames::LaunchRequest)}),
        json!({"id":"app_frame_renew","method":"POST","path":"/api/v1/app-frames/{id}/renew","permission":"the portal session that opened the frame; current use","description":"One-time code that renews this frame's short API token on its own origin (POST /_miy/renew). Installation, environment, release and frame end never change."}),
        json!({"id":"app_frame_features","method":"GET","path":"/api/v1/app-frames/{id}","permission":"the portal session that opened the frame; current use","cookieOnly":true,"description":"Recheck the browser features allowed for this active frame. Returns only allow, without extending the session. A reduced set requires discarding the old document."}),
        json!({"id":"app_frame_close","method":"DELETE","path":"/api/v1/app-frames/{id}","permission":"the portal session that opened the frame","cookieOnly":true,"description":"Close a frame and release its slot. The same session may repeat the request.","successStatus":"204"}),
        json!({"id":"get_installation_permissions","method":"GET","path":"/api/v1/installations/{id}/permissions","permission":"management read on installation and token read scope; app use is insufficient","description":"Read requested and approved external permissions, revision and last 100 history entries; optional releaseId query."}),
        json!({"id":"set_installation_permissions","method":"PUT","path":"/api/v1/installations/{id}/permissions","permission":"non-delegated admin with miy.dev","description":"Review the active release and replace approvals for this installation using expectedRevision. Continuously requested permissions retain consent on update and rollback. New requests and other installations require approval. An empty list revokes platform permissions. Manage app connections from the provider.","input":schemars::schema_for!(crate::permissions::PermissionUpdate)}),
        json!({"id":"set_agent_access","method":"PUT","path":"/api/v1/installations/{id}/agent-access","permission":"administrator console session","cookieOnly":true,"description":"Review personal agent reads on this provider, release and environment.","input":schemars::schema_for!(crate::permissions::AgentUpdate)}),
        json!({"id":"set_provider_sharing","method":"PUT","path":"/api/v1/installations/{id}/sharing","permission":"administrator console session","cookieOnly":true,"description":"Review a consumer on the active provider in this environment. Confirm both release IDs and the consumer revision.","input":schemars::schema_for!(crate::permissions::SharingUpdate)}),
        json!({"id":"search_shared_apis","method":"POST","path":"/api/v1/shared-apis/search","permission":"miy.dev and use of the development app","description":"Find dev operations or describe one using provider UUID and operation ID. Returns metadata only.","input":schemars::schema_for!(crate::shared_catalog::Search)}),
        json!({"id":"create_delegation","method":"POST","path":"/api/v1/delegations","permission":"non-delegated user; current user grants intersect all requested actions","description":"Issue an app/environment/action-scoped user credential with fixed expiry and revocation. Credential returned once; use auth delegations create --credential-file.","input":schemars::schema_for!(crate::delegations::Create)}),
        json!({"id":"list_delegations","method":"GET","path":"/api/v1/delegations","permission":"non-delegated owner","description":"Read own delegation metadata without credentials."}),
        json!({"id":"revoke_delegation","method":"DELETE","path":"/api/v1/delegations/{id}","permission":"non-delegated owner","description":"Revoke a delegation, including queued work and app continuation proofs."}),
        json!({"id":"source_build","method":"POST","path":"/api/v1/apps/{app}/builds","permission":"develop in dev","description":"Queue a server Docker build from a bounded committed-source tar (64 MiB maximum). Headers: Content-Length, X-Miy-Source-Commit, X-Miy-Archive-Sha256, X-Miy-Platform, X-Miy-Request-Id. Use CLI app build. Only an image built here can be deployed.","binary":true}),
        json!({"id":"release_source_download","method":"GET","path":"/api/v1/apps/{app}/releases/{release}/source","permission":"undelegated develop in dev","description":"Download the exact build tar for this release; verify X-Miy-Archive-Sha256. Use CLI app source download."}),
        json!({"id":"release_source_upload","method":"PUT","path":"/api/v1/apps/{app}/releases/{release}/source","permission":"undelegated develop in dev","description":"Restore a missing release archive. Content-Length and SHA-256 must match the successful server build receipt. Use CLI app source upload.","binary":true}),
        json!({"id":"source_build_status","method":"GET","path":"/api/v1/builds/{id}","permission":"build owner with develop in dev","description":"Read durable build status and immutable image/source receipt; use CLI job get/watch/resume."}),
        json!({"id":"source_build_logs","method":"GET","path":"/api/v1/builds/{id}/logs","permission":"build owner with develop in dev","description":"Read bounded persistent build logs after a sequence; use CLI job logs."}),
        json!({"id":"source_build_request","method":"GET","path":"/api/v1/apps/{app}/build-requests/{request}","permission":"build owner with develop in dev","description":"Recover an original build request or deduplicated alias after a lost upload acknowledgement."}),
    ]);
    catalog
        .as_array_mut()
        .unwrap()
        .extend(crate::storage::catalog());
    catalog
        .as_array_mut()
        .unwrap()
        .extend(crate::groups::catalog());
    catalog
        .as_array_mut()
        .unwrap()
        .push(crate::audit::catalog());
    catalog
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    #[test]
    fn portal_installations_preserve_the_sdk_shape_without_operating_details() {
        let row = json!({
            "id":Uuid::nil(),"appId":"app","appInstanceId":Uuid::nil(),"appKey":"app","ownerSubject":null,"name":"App","manifestName":"App","version":"1.0.0",
            "environment":"dev","releaseId":Uuid::nil(),"kind":"docker_app","distribution":"default_official",
            "imageId":"internal-image","sourceCommit":"internal-source",
            "dbStatus":"ready","runtimeStatus":"running","desiredState":"running","generation":3,
            "health":{"status":"degraded","checkedAt":null,"consecutiveFailures":1,"errorCode":"internal-error"},
            "ui":{"entry":"/artifacts/hash/ui/mf-manifest.json","export":"./AppRoot","contractVersion":"miy.ui/v1alpha1"},
            "lastOperation":{"id":Uuid::nil(),"action":"deploy","status":"succeeded","step":"completed","errorCode":null,"retryable":false},
            "acceptance":{"recordedBy":"operator","recordedByName":"Reviewer","note":"internal-note","checks":[],"structured":false,"checkedAt":"2026-11-03T00:00:00Z"},
            "appDisabled":false,"canOpen":false,"canManage":false,"canPromote":false,
            "panels":[{"id":"todos","title":"할 일","path":"/widgets/todos"}],
        });
        let mut facts = policy::Facts {
            portal: policy::PortalAccess::default(),
            user: Some(policy::User {
                enabled: true,
                admin: true,
            }),
            direct_browser: false,
            browser_purpose: Some(BrowserPurpose::Portal),
            dev_scope: true,
            delegation: policy::Delegation::None,
            grants: HashMap::new(),
            disabled: HashSet::new(),
        };
        // The prod portal never opens this dev installation; the dev portal does.
        assert!(!installation_view(row.clone(), &facts).unwrap().can_open);
        facts.browser_purpose = Some(BrowserPurpose::DevPortal);
        let mut named = row.clone();
        named["ownerName"] = json!("Owner");
        named["promotionOutcome"] = json!({"releaseId":Uuid::nil(),"status":"failed"});
        let portal = installation_view(named.clone(), &facts).unwrap();
        assert!(portal.owner_name.is_none());
        assert!(portal.promotion_outcome.is_none());
        assert!(portal.can_open);
        assert_eq!(
            portal.distribution,
            crate::api_contract::AppDistribution::DefaultOfficial
        );
        assert!(!portal.can_manage && !portal.can_promote);
        assert_eq!(portal.ui.entry, "/artifacts/hash/ui/mf-manifest.json");
        assert_eq!(portal.runtime_status, "running");
        assert!(portal.image_id.is_none() && portal.source_commit.is_none());
        assert!(portal.last_operation.is_none() && portal.acceptance.is_none());
        assert!(portal.health.error_code.is_none());
        assert_eq!(portal.panels.len(), 1);
        let serialized = serde_json::to_value(&portal).unwrap();
        assert_eq!(
            serialized.as_object().unwrap().keys().collect::<Vec<_>>(),
            row.as_object().unwrap().keys().collect::<Vec<_>>()
        );
        facts.browser_purpose = Some(BrowserPurpose::Console);
        let managed = installation_view(named.clone(), &facts).unwrap();
        assert_eq!(managed.owner_name.as_deref(), Some("Owner"));
        assert_eq!(
            managed
                .acceptance
                .as_ref()
                .unwrap()
                .recorded_by_name
                .as_deref(),
            Some("Reviewer")
        );
        assert!(managed.can_manage && managed.can_promote);
        assert_eq!(managed.image_id.as_deref(), Some("internal-image"));
        assert!(managed.last_operation.is_some() && managed.acceptance.is_some());
        facts.browser_purpose = None;
        facts.user.as_mut().unwrap().admin = false;
        facts.grants.insert(
            ("app".into(), "dev".into()),
            policy::Grants {
                use_: true,
                ..Default::default()
            },
        );
        let mut prod = named;
        prod["environment"] = json!("prod");
        prod["promotionRejection"] = json!("private reason");
        prod["promotionRequest"] = json!({
            "id":Uuid::nil(),"releaseId":Uuid::nil(),"actor":"dev","actorName":"Developer",
            "submittedAt":"2026-11-03T00:00:00Z","summary":"private summary"
        });
        // A prod-only deployer may review the artifact but cannot read the
        // developer's notes or display names by looking up that same artifact.
        facts.grants.insert(
            ("app".into(), "prod".into()),
            policy::Grants {
                deploy: true,
                ..Default::default()
            },
        );
        let prod_only = installation_view(prod.clone(), &facts).unwrap();
        assert!(prod_only.can_manage && prod_only.can_promote);
        assert!(prod_only.acceptance.is_none() && prod_only.owner_name.is_none());
        assert_eq!(prod_only.image_id.as_deref(), Some("internal-image"));
        assert!(prod_only.last_operation.is_some());
        facts
            .grants
            .get_mut(&("app".into(), "dev".into()))
            .unwrap()
            .develop = true;
        let dual = installation_view(prod, &facts).unwrap();
        assert!(dual.acceptance.is_some() && dual.owner_name.is_some());
        for view in [prod_only, dual] {
            assert!(view.promotion_request.is_none());
            assert!(view.promotion_rejection.is_none());
            assert!(view.promotion_outcome.is_none());
        }
        facts
            .grants
            .get_mut(&("app".into(), "dev".into()))
            .unwrap()
            .develop = false;
        facts.grants.remove(&("app".into(), "prod".into()));
        let use_only_cli = installation_view(row, &facts).unwrap();
        assert!(use_only_cli.can_open && !use_only_cli.can_manage);
        assert!(use_only_cli.last_operation.is_none() && use_only_cli.source_commit.is_none());
    }
}
