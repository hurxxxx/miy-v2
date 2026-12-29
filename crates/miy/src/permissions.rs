//! Explicit external access approvals, kept within one installation across release changes.
use crate::{
    State,
    api_error::{ApiError, ApiResult},
    auth::Principal,
    domain,
    policy::{self, AppAction},
};
use axum::{
    Extension, Json,
    extract::{Path, Query, State as S},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PermissionUpdate {
    pub release_id: Uuid,
    pub expected_revision: u64,
    pub permissions: Vec<String>,
    #[serde(default)]
    #[schemars(skip)]
    pub connection_targets: BTreeMap<String, Uuid>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleaseQuery {
    pub release_id: Option<Uuid>,
}

pub fn external(permission: &str) -> bool {
    permission != "database" && crate::contract::valid_permission(permission)
}

fn approved_subset(requested: &[String], permissions: &[String]) -> ApiResult<Vec<String>> {
    if permissions.len() > 128
        || permissions
            .iter()
            .any(|p| !external(p) || !requested.contains(p))
    {
        return Err(ApiError::bad("invalid_installation_permissions"));
    }
    let mut values = permissions.to_vec();
    values.sort();
    values.dedup();
    if values.len() != permissions.len() {
        return Err(ApiError::bad("duplicate_permission"));
    }
    Ok(values)
}

pub async fn requested(
    pool: &sqlx::PgPool,
    installation: Uuid,
    release: Uuid,
) -> ApiResult<Vec<String>> {
    let manifest: Option<Value> = sqlx::query_scalar("SELECT r.manifest FROM installations i JOIN releases r ON r.app_id=i.app_id WHERE i.id=$1 AND r.id=$2")
        .bind(installation).bind(release).fetch_optional(pool).await?;
    let manifest: crate::contract::Manifest =
        serde_json::from_value(manifest.ok_or_else(|| ApiError::bad("release_app_mismatch"))?)?;
    Ok(manifest
        .requested_permissions
        .into_iter()
        .filter(|p| external(p))
        .collect())
}

/// Resolve the installation decision in one read, including any still-existing
/// app bindings. The effective set is always limited by the immutable release.
async fn decision<'a>(
    pool: &sqlx::PgPool,
    installation: Uuid,
    release: Uuid,
    requested: &'a [String],
) -> ApiResult<(Vec<String>, Review<'a>)> {
    let current = sqlx::query(
        "SELECT revision, reviewed_permissions,
                ARRAY(SELECT p FROM jsonb_array_elements_text(c.permissions) p
                      WHERE p NOT LIKE 'app:%' OR EXISTS (
                        SELECT 1 FROM apps a WHERE a.app_instance_id=(c.connection_targets->>p)::uuid
                      )) AS permissions
         FROM installation_permissions c WHERE c.installation_id=$1 AND c.release_id=$2",
    )
    .bind(installation)
    .bind(release)
    .fetch_optional(pool)
    .await?;
    let mut allowed: Vec<String> = current
        .as_ref()
        .map(|row| row.get("permissions"))
        .unwrap_or_default();
    allowed.retain(|permission| requested.contains(permission));
    let review = review_state(requested, current.as_ref());
    allowed.extend(review.automatic.iter().copied().cloned());
    allowed.sort_unstable();
    allowed.dedup();
    Ok((allowed, review))
}

/// Every use re-intersects the immutable manifest with the current approval.
pub async fn effective(
    pool: &sqlx::PgPool,
    installation: Uuid,
    release: Uuid,
) -> ApiResult<Vec<String>> {
    let requested = requested(pool, installation, release).await?;
    let (mut permissions, _) = decision(pool, installation, release, &requested).await?;
    // A browser directive never authorizes a backend call or mints a call token.
    permissions.retain(|p| crate::contract::frame_feature(p).is_none());
    Ok(permissions)
}

pub(crate) async fn browser_features(
    pool: &sqlx::PgPool,
    installation: Uuid,
    release: Uuid,
) -> ApiResult<Vec<String>> {
    let requested = requested(pool, installation, release).await?;
    let (allowed, _) = decision(pool, installation, release, &requested).await?;
    Ok(allowed
        .iter()
        .filter_map(|p| crate::contract::frame_feature(p).map(str::to_owned))
        .collect())
}

struct Review<'a> {
    revision: i64,
    automatic: Vec<&'a String>,
    unreviewed: Vec<&'a String>,
}

// A saved choice covers the entire manifest, including unchecked features.
// An inherited choice covers only the permissions carried into this release.
// A new browser declaration is available without giving any other permission
// or fabricating an administrator approval or a row in the audit history.
fn review_state<'a>(
    requested: &'a [String],
    current: Option<&sqlx::postgres::PgRow>,
) -> Review<'a> {
    let reviewed = current
        .map(|row| row.get::<Option<sqlx::types::Json<Vec<String>>>, _>("reviewed_permissions"));
    let (automatic, unreviewed) = requested
        .iter()
        .filter(|permission| match &reviewed {
            None => true,
            Some(None) => false,
            Some(Some(subset)) => !subset.contains(permission),
        })
        .partition(|p| crate::contract::frame_feature(p).is_some());
    Review {
        revision: current.map_or(0, |r| r.get("revision")),
        automatic,
        unreviewed,
    }
}

/// The caller has already checked Observe for this development installation.
/// Return no reviewers, connection UUIDs, candidates or audit history.
pub(crate) async fn development_review(
    pool: &sqlx::PgPool,
    installation: &crate::runtime_contract::InstallationState,
) -> ApiResult<Value> {
    let (id, release) = (installation.installation_id, installation.release_id);
    let requested = requested(pool, id, release).await?;
    let (effective, review) = decision(pool, id, release, &requested).await?;
    Ok(json!({
        "installationId": id, "releaseId": release,
        "revision": review.revision,
        "automaticPermissions": review.automatic,
        "requestedPermissions": requested,
        "effectivePermissions": effective,
        "unreviewedPermissions": review.unreviewed
    }))
}

/// The approved UUID and both installations are resolved in one environment.
pub async fn connection_target(
    pool: &sqlx::PgPool,
    installation: Uuid,
    release: Uuid,
    permission: &str,
) -> ApiResult<Uuid> {
    sqlx::query_scalar(
        "SELECT target.id FROM installation_permissions c
         JOIN installations source ON source.id=c.installation_id AND source.release_id=c.release_id
         JOIN apps a ON a.app_instance_id=(c.connection_targets->>$3)::uuid
         JOIN installations target ON target.app_id=a.id AND target.environment=source.environment
         WHERE c.installation_id=$1 AND c.release_id=$2 AND c.permissions ? $3
           AND a.app_key=split_part($3,':',2) AND target.id<>source.id
           AND NOT EXISTS (SELECT FROM app_controls ac WHERE ac.app_id IN (source.app_id,target.app_id) AND ac.disabled)",
    )
    .bind(installation)
    .bind(release)
    .bind(permission)
    .fetch_optional(pool)
    .await?
    .ok_or_else(denied)
}

pub async fn require(
    pool: &sqlx::PgPool,
    installation: Uuid,
    release: Uuid,
    permission: &str,
) -> ApiResult<()> {
    if effective(pool, installation, release)
        .await?
        .iter()
        .any(|p| p == permission)
    {
        Ok(())
    } else {
        Err(denied())
    }
}

pub(crate) fn denied() -> ApiError {
    ApiError::forbidden_code("installation_permission_denied")
}

/// Approvals are an installation's operating record ([`AppAction::Observe`]): readable
/// with management read that keeps a company-disabled prod app in the
/// administrator's runtime management list. Returns the installation's current release.
pub async fn observable(s: &State, p: &Principal, installation: Uuid) -> ApiResult<Uuid> {
    let row = sqlx::query("SELECT app_id,environment,release_id FROM installations WHERE id=$1")
        .bind(installation)
        .fetch_optional(&s.pool)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (app, env): (String, String) = (row.get("app_id"), row.get("environment"));
    policy::require(s, p, &app, &env, AppAction::Observe).await?;
    Ok(row.get("release_id"))
}

pub async fn read(s: &State, p: &Principal, installation: Uuid, release: Uuid) -> ApiResult<Value> {
    observable(s, p, installation).await?;
    let requested = requested(&s.pool, installation, release).await?;
    let admin = p.delegation_id.is_none() && domain::admin(s, p).await.is_ok();
    let mut connection = s.pool.acquire().await?;
    record(&mut connection, installation, release, requested, admin).await
}

/// The approval record. Callers decide first; a change builds its answer in its own
/// transaction, so the answer never depends on a decision made after the commit.
async fn record(
    connection: &mut sqlx::PgConnection,
    installation: Uuid,
    release: Uuid,
    requested: Vec<String>,
    admin: bool,
) -> ApiResult<Value> {
    let current=sqlx::query("SELECT revision,permissions,reviewed_permissions,approved_by,approved_at,connection_targets FROM installation_permissions WHERE installation_id=$1 AND release_id=$2")
        .bind(installation).bind(release).fetch_optional(&mut *connection).await?;
    let history:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('revision',revision,'permissions',permissions,'connectionTargets',connection_targets,'actor',CASE WHEN inherited_from_release_id IS NULL THEN actor END,'inheritedFromReleaseId',inherited_from_release_id,'createdAt',created_at) FROM installation_permission_history WHERE installation_id=$1 AND release_id=$2 ORDER BY revision DESC LIMIT 100")
        .bind(installation).bind(release).fetch_all(&mut *connection).await?;
    let sharing = if admin {
        sharing(connection, installation, release).await?
    } else {
        None
    };
    let review = review_state(&requested, current.as_ref());
    Ok(
        json!({"sharing":sharing,"unreviewedPermissions":review.unreviewed,
        "automaticPermissions":review.automatic,"installationId":installation,"releaseId":release,"requestedPermissions":requested,
        "connectionTargets":current.as_ref().map(|r|r.get::<Value,_>("connection_targets")).unwrap_or_else(||json!({})),
        "approvedPermissions":current.as_ref().map(|r|r.get::<Value,_>("permissions")).unwrap_or_else(||json!([])),
        "revision":review.revision,
        "approvedBy":current.as_ref().map(|r|r.get::<String,_>("approved_by")),
        "approvedAt":current.as_ref().map(|r|r.get::<chrono::DateTime<chrono::Utc>,_>("approved_at")),"history":history}),
    )
}

pub async fn update(
    s: &State,
    p: &Principal,
    installation: Uuid,
    input: PermissionUpdate,
) -> ApiResult<Value> {
    apply(s, p, installation, input, None).await
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SharingUpdate {
    provider_release_id: Uuid,
    consumer_installation_id: Uuid,
    consumer_release_id: Uuid,
    expected_revision: u64,
    read: bool,
    write: bool,
}

pub async fn share(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(provider): Path<Uuid>,
    Json(v): Json<SharingUpdate>,
) -> ApiResult<Json<Value>> {
    if p.browser_purpose != Some(crate::auth::BrowserPurpose::Console) || p.delegation_id.is_some()
    {
        return Err(ApiError::forbidden());
    }
    let input = PermissionUpdate {
        release_id: v.consumer_release_id,
        expected_revision: v.expected_revision,
        permissions: vec![],
        connection_targets: BTreeMap::new(),
    };
    apply(
        &s,
        &p,
        v.consumer_installation_id,
        input,
        Some((provider, v)),
    )
    .await?;
    Ok(Json(json!({"saved":true})))
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentUpdate {
    #[serde(default)]
    write: bool,
    release_id: Uuid,
    expected_revision: u64,
    read: bool,
}

// Personal tools are not a consumer app. Store this decision on the provider,
// independently of the provider's outgoing permissions and of other environments.
pub async fn agent(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    Json(v): Json<AgentUpdate>,
) -> ApiResult<Json<Value>> {
    if p.browser_purpose != Some(crate::auth::BrowserPurpose::Console)
        || p.delegation_id.is_some()
        || !p.scopes.iter().any(|s| s == "miy.dev")
    {
        return Err(ApiError::forbidden());
    }
    let revision =
        i64::try_from(v.expected_revision).map_err(|_| ApiError::bad("invalid_revision"))?;
    let mut tx = policy::Write::begin(&s.pool)
        .await?
        .decide_platform(&p, policy::PlatformAction::Administer)
        .await?;
    if v.write && !v.read {
        return Err(ApiError::bad("agent_write_requires_read"));
    }
    use crate::shared_catalog::{AGENT_CHANGE, AGENT_GET};
    let changed=sqlx::query_scalar::<_,i64>(&format!("UPDATE installations i SET agent_read=$4,agent_write=$5,agent_revision=i.agent_revision+1
        FROM releases r WHERE i.id=$1 AND i.release_id=$2 AND i.agent_revision=$3 AND r.id=i.release_id AND r.app_id=i.app_id
        AND (NOT $4 OR EXISTS (SELECT FROM jsonb_array_elements(r.shared_api->'operations') op
               WHERE {AGENT_CHANGE} OR (NOT $5 AND {AGENT_GET})))
        RETURNING i.agent_revision"))
        .bind(id).bind(v.release_id).bind(revision).bind(v.read).bind(v.write)
        .fetch_optional(&mut *tx).await?.ok_or_else(||ApiError::conflict("agent_approval_changed"))?;
    crate::audit::record(
        &mut tx,
        &p.id,
        "agent.approval",
        &json!({"installation":id,"release":v.release_id,"revision":changed,"read":v.read,"write":v.write})
            .to_string(),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"revision":changed})))
}

async fn sharing(
    conn: &mut sqlx::PgConnection,
    id: Uuid,
    release: Uuid,
) -> ApiResult<Option<Value>> {
    use crate::shared_catalog::{AGENT_CHANGE, AGENT_GET};
    let Some(row) = sqlx::query(&format!(
        "SELECT a.app_key,a.app_instance_id,i.environment,i.agent_read,i.agent_write,i.agent_revision,
        EXISTS(SELECT FROM jsonb_array_elements(r.shared_api->'operations') op WHERE {AGENT_GET}) AS readable,
        EXISTS(SELECT FROM jsonb_array_elements(r.shared_api->'operations') op WHERE {AGENT_CHANGE}) AS writable,
        jsonb_array_length(r.shared_api->'operations') AS operation_count
        FROM installations i JOIN apps a ON a.id=i.app_id JOIN releases r ON r.id=i.release_id
        WHERE i.id=$1 AND i.release_id=$2",
    ))
    .bind(id)
    .bind(release)
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    let key = row.get::<&str, _>("app_key");
    let app = row.get::<Uuid, _>("app_instance_id");
    let env = row.get::<&str, _>("environment");
    let consumers:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object(
        'installationId',i.id,'releaseId',i.release_id,'appKey',a.app_key,'name',a.name,
        'appInstanceId',a.app_instance_id,'owner',u.name,'revision',coalesce(c.revision,0),
        'pending',c.revision IS NULL OR (c.reviewed_permissions IS NOT NULL AND EXISTS (
          SELECT FROM jsonb_array_elements_text(r.manifest->'requestedPermissions') requested
          WHERE requested IN ($3,$4) AND NOT c.reviewed_permissions ? requested)),
        'requestRead',r.manifest->'requestedPermissions' ? $3,'requestWrite',r.manifest->'requestedPermissions' ? $4,
        'read',coalesce(c.permissions ? $3 AND c.connection_targets->>$3=$5,false),
        'write',coalesce(c.permissions ? $4 AND c.connection_targets->>$4=$5,false),
        'boundElsewhere',EXISTS(SELECT FROM jsonb_each_text(c.connection_targets) t WHERE t.key IN ($3,$4) AND t.value<>$5))
        FROM installations i JOIN apps a ON a.id=i.app_id LEFT JOIN users u ON u.id=a.owner_subject
        JOIN releases r ON r.id=i.release_id LEFT JOIN installation_permissions c ON c.installation_id=i.id AND c.release_id=i.release_id
        WHERE i.id<>$1 AND i.environment=$2 AND i.runtime_status<>'removed' AND (r.manifest->'requestedPermissions' ? $3 OR r.manifest->'requestedPermissions' ? $4)
        ORDER BY a.name,i.id")
        .bind(id).bind(env).bind(format!("app:{key}:read")).bind(format!("app:{key}:write"))
        .bind(app.to_string()).fetch_all(conn).await?;
    Ok(Some(
        json!({"consumers":consumers,"environment":env,"appKey":key,"appInstanceId":app,
         "agent":{"read":row.get::<bool,_>("agent_read"),"write":row.get::<bool,_>("agent_write"),
             "revision":row.get::<i64,_>("agent_revision"),"canRead":row.get::<bool,_>("readable") || row.get::<bool,_>("writable"),
             "canWrite":row.get::<bool,_>("writable")},
         "operationCount":row.get::<Option<i32>,_>("operation_count").unwrap_or_default()}),
    ))
}

// Compare explicit decisions only. Manifest defaults and permissions inherited
// on activation are not new administrator decisions. A save can leave the
// separately managed provider permissions unchanged.
fn permission_changes<'a>(
    previous_review: &[String],
    previous_approval: &[String],
    reviewed: &'a [String],
    approved: &[String],
) -> Vec<(&'a str, &'static str)> {
    reviewed
        .iter()
        .filter_map(|permission| {
            let before = previous_approval.contains(permission);
            let after = approved.contains(permission);
            let action = match (before, after) {
                (false, true) => "permission.approved",
                (true, false) => "permission.revoked",
                (false, false) if !previous_review.contains(permission) => "permission.declined",
                _ => return None,
            };
            Some((permission.as_str(), action))
        })
        .collect()
}

async fn apply(
    s: &State,
    p: &Principal,
    installation: Uuid,
    input: PermissionUpdate,
    selection: Option<(Uuid, SharingUpdate)>,
) -> ApiResult<Value> {
    // A delegated administrator is still limited; it cannot mint app grants.
    if p.delegation_id.is_some() || !p.scopes.iter().any(|v| v == "miy.dev") {
        return Err(ApiError::forbidden());
    }
    domain::admin(s, p).await?;
    let requested = requested(&s.pool, installation, input.release_id).await?;
    let mut approved = approved_subset(&requested, &input.permissions)?;
    if !input.connection_targets.is_empty() || approved.iter().any(|v| v.starts_with("app:")) {
        return Err(ApiError::bad("use_provider_sharing"));
    }
    let revision = i64::try_from(input.expected_revision)
        .ok()
        .and_then(|v| v.checked_add(1))
        .ok_or_else(|| ApiError::bad("invalid_revision"))?;
    let tx = policy::Write::begin(&s.pool).await?;
    let mut tx = tx
        .decide_platform(p, policy::PlatformAction::Administer)
        .await?;
    // Serialize the reviewed manifest and revision with all release activations.
    let (active, app, environment): (Uuid, String, String) = sqlx::query_as(
        "SELECT release_id,app_id,environment FROM installations WHERE id=$1 FOR UPDATE",
    )
    .bind(installation)
    .fetch_one(&mut *tx)
    .await?;
    if active != input.release_id {
        return Err(ApiError::conflict("installation_release_changed"));
    }
    let previous = sqlx::query(
        "SELECT revision,connection_targets,permissions,reviewed_permissions FROM installation_permissions WHERE installation_id=$1 AND release_id=$2",
    )
    .bind(installation)
    .bind(input.release_id)
    .fetch_optional(&mut *tx)
    .await?;
    if previous
        .as_ref()
        .map(|r| r.get::<i64, _>("revision"))
        .unwrap_or(0)
        != revision - 1
    {
        return Err(ApiError::conflict("permission_revision_changed"));
    }
    let mut targets: BTreeMap<String, Uuid> = previous
        .as_ref()
        .map(|r| serde_json::from_value(r.get("connection_targets")))
        .transpose()?
        .unwrap_or_default();
    let prior: Vec<String> = previous
        .as_ref()
        .map(|r| serde_json::from_value(r.get("permissions")))
        .transpose()?
        .unwrap_or_default();
    let mut reviewed: Vec<String> = match previous.as_ref() {
        None => vec![],
        Some(r) => r
            .get::<Option<sqlx::types::Json<Vec<String>>>, _>("reviewed_permissions")
            .map(|list| list.0)
            .unwrap_or_else(|| requested.clone()),
    };
    let previous_review = reviewed.clone();
    if let Some((provider, v)) = selection {
        let target = sqlx::query(
            "SELECT a.app_key,a.app_instance_id,r.shared_api IS NOT NULL AS published
              FROM installations t JOIN apps a ON t.app_id=a.id JOIN releases r ON r.id=t.release_id
              JOIN installations c ON c.environment=t.environment AND c.id<>t.id
              WHERE t.id=$1 AND t.release_id=$2 AND c.id=$3 FOR SHARE OF t",
        )
        .bind(provider)
        .bind(v.provider_release_id)
        .bind(installation)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::conflict("installation_release_changed"))?;
        let key = target.get::<&str, _>("app_key");
        let instance = target.get::<Uuid, _>("app_instance_id");
        let prefix = format!("app:{key}:");
        if !requested.iter().any(|k| k.starts_with(&prefix))
            || (v.read || v.write) && !target.get::<bool, _>("published")
        {
            return Err(ApiError::bad("invalid_connection_target"));
        }
        approved = prior.clone();
        for (action, on) in [("read", v.read), ("write", v.write)] {
            let permission = format!("{prefix}{action}");
            if targets.get(&permission).is_some_and(|t| *t != instance) {
                return Err(ApiError::conflict("connection_bound_elsewhere"));
            }
            if !requested.contains(&permission) {
                if on {
                    return Err(ApiError::bad("permission_not_requested"));
                }
                continue;
            }
            reviewed.push(permission.clone());
            approved.retain(|v| v != &permission);
            targets.remove(&permission);
            if on {
                targets.insert(permission.clone(), instance);
                approved.push(permission);
            }
        }
    } else {
        // Reviewing files, devices, etc. cannot grant, revoke or mark the
        // separate provider-side app permissions reviewed.
        approved.extend(prior.iter().filter(|k| k.starts_with("app:")).cloned());
        reviewed.extend(requested.iter().filter(|k| !k.starts_with("app:")).cloned());
    }
    approved = approved_subset(&requested, &approved)?;
    reviewed.sort();
    reviewed.dedup();
    reviewed.retain(|v| requested.contains(v));
    targets.retain(|k, _| approved.contains(k));
    sqlx::query("INSERT INTO installation_permissions(installation_id,release_id,revision,permissions,approved_by,connection_targets,reviewed_permissions) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(installation_id,release_id) DO UPDATE SET revision=excluded.revision,permissions=excluded.permissions,reviewed_permissions=excluded.reviewed_permissions,connection_targets=excluded.connection_targets,approved_by=excluded.approved_by,approved_at=clock_timestamp()")
        .bind(installation).bind(input.release_id).bind(revision).bind(json!(approved)).bind(&p.id).bind(json!(targets)).bind(json!(reviewed)).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO installation_permission_history(installation_id,release_id,revision,permissions,actor,connection_targets) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(installation).bind(input.release_id).bind(revision).bind(json!(approved)).bind(&p.id).bind(json!(targets)).execute(&mut *tx).await?;
    for (permission, action) in permission_changes(&previous_review, &prior, &reviewed, &approved) {
        let target = format!(
            "app:{app}:environment:{environment}:installation:{installation}:release:{active}:revision:{revision}:permission:{permission}"
        );
        crate::audit::record(&mut tx, &p.id, action, &target).await?;
    }
    let answer = record(&mut tx, installation, input.release_id, requested, true).await?;
    tx.commit().await?;
    Ok(answer)
}
pub async fn get(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    Query(q): Query<ReleaseQuery>,
) -> ApiResult<Json<Value>> {
    let release = match q.release_id {
        Some(r) => r,
        None => observable(&s, &p, id).await?,
    };
    Ok(Json(read(&s, &p, id, release).await?))
}
pub async fn put(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    Path(id): Path<Uuid>,
    Json(v): Json<PermissionUpdate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(update(&s, &p, id, v).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn audit_distinguishes_first_decision_from_repeated_and_separate_reviews() {
        let directory = "platform:directory:read".to_owned();
        let files = "platform:files:write".to_owned();
        let shared = "app:orders:read".to_owned();
        let requested = vec![directory.clone(), files.clone(), shared.clone()];
        let first = &requested[..2];
        let allowed = std::slice::from_ref(&directory);
        assert_eq!(
            permission_changes(&[], &[], first, allowed),
            vec![
                (directory.as_str(), "permission.approved"),
                (files.as_str(), "permission.declined"),
            ]
        );
        assert!(permission_changes(first, allowed, first, allowed).is_empty());
        assert_eq!(
            permission_changes(first, allowed, first, &[]),
            vec![(directory.as_str(), "permission.revoked")]
        );
        let both = [directory.clone(), shared.clone()];
        assert_eq!(
            permission_changes(first, allowed, &requested, &both),
            vec![(shared.as_str(), "permission.approved")]
        );
        assert_eq!(
            permission_changes(&requested, &both, &requested, std::slice::from_ref(&shared)),
            vec![(directory.as_str(), "permission.revoked")]
        );
    }

    #[test]
    fn automatic_access_is_exclusive_to_declared_browser_features() {
        let requested = [
            "frame:microphone".to_owned(),
            "platform:files:read".to_owned(),
            "app:tasks:write".to_owned(),
            "platform:directory:read".to_owned(),
            "platform:stewards:claim".to_owned(),
            "frame:*".to_owned(),
        ];
        let initial = review_state(&requested, None);
        assert_eq!(initial.automatic, vec![&requested[0]]);
        assert_eq!(
            initial.unreviewed,
            requested[1..].iter().collect::<Vec<_>>()
        );
        assert_eq!(initial.revision, 0);
        assert!(approved_subset(&requested, &["frame:camera".into()]).is_err());
        assert!(approved_subset(&requested, &["frame:*".into()]).is_err());
    }

    #[test]
    fn approvals_are_explicit_external_subsets() {
        let requested = vec!["platform:directory:read".into(), "app:other:read".into()];
        assert_eq!(
            approved_subset(&requested, &[]).unwrap(),
            Vec::<String>::new()
        );
        for p in ["database", "app:other:write", "platform:admin"] {
            assert!(approved_subset(&requested, &[p.into()]).is_err());
        }
        assert!(
            approved_subset(&requested, &[requested[0].clone(), requested[0].clone()]).is_err()
        );
        assert_eq!(
            approved_subset(&requested, &[requested[1].clone()]).unwrap(),
            vec![requested[1].clone()]
        );
    }
}
