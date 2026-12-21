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
         WHERE c.installation_id=$1 AND c.release_id=$2 AND c.permissions ? $3",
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
    let candidates: Vec<Value> = if admin {
        let keys: Vec<&str> = requested
            .iter()
            .filter_map(|p| p.strip_prefix("app:")?.split_once(':').map(|(key, _)| key))
            .collect();
        sqlx::query_scalar("SELECT jsonb_build_object('appKey',app_key,'appInstanceId',app_instance_id,'ownerSubject',owner_subject,'ownerName',u.name,'name',a.name)
             FROM apps a LEFT JOIN users u ON u.id=a.owner_subject WHERE app_key=ANY($1) ORDER BY app_key,owner_subject NULLS FIRST,app_instance_id")
           .bind(keys).fetch_all(&mut *connection).await?
    } else {
        vec![]
    };
    let review = review_state(&requested, current.as_ref());
    Ok(
        json!({"connectionCandidates":candidates,"unreviewedPermissions":review.unreviewed,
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
    // A delegated administrator is still limited; it cannot mint app grants.
    if p.delegation_id.is_some() || !p.scopes.iter().any(|v| v == "miy.dev") {
        return Err(ApiError::forbidden());
    }
    domain::admin(s, p).await?;
    let requested = requested(&s.pool, installation, input.release_id).await?;
    let approved = approved_subset(&requested, &input.permissions)?;
    let revision = i64::try_from(input.expected_revision)
        .ok()
        .and_then(|v| v.checked_add(1))
        .ok_or_else(|| ApiError::bad("invalid_revision"))?;
    let tx = policy::Write::begin(&s.pool).await?;
    let mut tx = tx
        .decide_platform(p, policy::PlatformAction::Administer)
        .await?;
    // Serialize the reviewed manifest and revision with all release activations.
    let active: Uuid =
        sqlx::query_scalar("SELECT release_id FROM installations WHERE id=$1 FOR UPDATE")
            .bind(installation)
            .fetch_one(&mut *tx)
            .await?;
    if active != input.release_id {
        return Err(ApiError::conflict("installation_release_changed"));
    }
    let previous = sqlx::query(
        "SELECT revision,connection_targets FROM installation_permissions WHERE installation_id=$1 AND release_id=$2",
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
    if input
        .connection_targets
        .keys()
        .any(|k| !k.starts_with("app:") || !approved.contains(k))
    {
        return Err(ApiError::bad("invalid_connection_target"));
    }
    let prior: BTreeMap<String, Uuid> = match previous {
        Some(row) => serde_json::from_value(row.get("connection_targets"))?,
        None => BTreeMap::new(),
    };
    let mut targets = BTreeMap::new();
    for permission in &approved {
        let Some(key) = permission
            .strip_prefix("app:")
            .and_then(|p| p.split_once(':'))
            .map(|(key, _)| key)
        else {
            continue;
        };
        let selected = input
            .connection_targets
            .get(permission)
            .or(prior.get(permission))
            .copied();
        let id: Option<Uuid> = if let Some(id) = selected {
            sqlx::query_scalar("SELECT app_instance_id FROM apps WHERE app_instance_id=$1 AND app_key=$2 FOR KEY SHARE")
                .bind(id).bind(key).fetch_optional(&mut *tx).await?
        } else {
            // Old clients can consent to an unambiguous legacy/catalog key only.
            sqlx::query_scalar("SELECT app_instance_id FROM apps a WHERE id=$1 AND app_key=$1
                AND NOT EXISTS(SELECT 1 FROM apps other WHERE other.app_key=a.app_key AND other.id<>a.id) FOR KEY SHARE")
                .bind(key).fetch_optional(&mut *tx).await?
        };
        targets.insert(
            permission,
            id.ok_or_else(|| ApiError::bad("connection_target_required"))?,
        );
    }
    sqlx::query("INSERT INTO installation_permissions(installation_id,release_id,revision,permissions,approved_by,connection_targets) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(installation_id,release_id) DO UPDATE SET revision=excluded.revision,permissions=excluded.permissions,reviewed_permissions=NULL,connection_targets=excluded.connection_targets,approved_by=excluded.approved_by,approved_at=clock_timestamp()")
        .bind(installation).bind(input.release_id).bind(revision).bind(json!(approved)).bind(&p.id).bind(json!(targets)).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO installation_permission_history(installation_id,release_id,revision,permissions,actor,connection_targets) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(installation).bind(input.release_id).bind(revision).bind(json!(approved)).bind(&p.id).bind(json!(targets)).execute(&mut *tx).await?;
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
