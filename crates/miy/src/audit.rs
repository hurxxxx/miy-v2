//! Administrator audit queries (V1-A1). Rows are written by the request middleware
//! (`METHOD:status` with the request path) and by domain changes in the same
//! transaction (for example `group.member_added`). Newest first, paged by id.
//! Retention is not decided yet (PRD open item); nothing is deleted.
use crate::{
    State,
    api_contract::{AuditEntry, AuditPage},
    auth::Principal,
    domain,
    http::{ApiError, ApiResult},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuditQuery {
    /// Inclusive lower bound (RFC 3339).
    pub from: Option<DateTime<Utc>>,
    /// Exclusive upper bound (RFC 3339).
    pub to: Option<DateTime<Utc>>,
    /// Exact actor user ID.
    pub actor: Option<String>,
    /// Action prefix, for example `group.` or `app.`.
    pub action: Option<String>,
    /// Include HTTP method/status rows as well as domain changes. Defaults to true.
    pub include_requests: Option<bool>,
    /// `nextCursor` of the previous page.
    pub cursor: Option<i64>,
    /// 1-200, default 50.
    pub limit: Option<i64>,
}

/// Record a domain change in the caller's transaction, so a rolled-back change
/// leaves no audit row and a committed one always has its row.
pub(crate) async fn record(
    tx: &mut sqlx::PgConnection,
    actor: &str,
    action: &str,
    target: &str,
) -> ApiResult<()> {
    sqlx::query("INSERT INTO audit(actor,action,target,request_id) VALUES($1,$2,$3,$4)")
        .bind(actor)
        .bind(action)
        .bind(target)
        .bind(uuid::Uuid::new_v4().to_string())
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// Denials are separate from committed changes. Do not retain arbitrary
/// request data, account names or exception text from an untrusted caller.
pub(crate) async fn rejected_grant(state: &State, actor: &str, grant: &domain::Grant, code: &str) {
    let action = if grant.enabled {
        "grant.enable_denied"
    } else {
        "grant.disable_denied"
    };
    let reason = match code {
        "reauthentication_required" => "console_sign_in",
        "cli_reauthentication_required" => "cli_sign_in",
        "cli_upgrade_required" => "cli_upgrade",
        "deploy_requires_prod" => "deploy_requires_prod",
        _ => "forbidden",
    };
    // Use stored identifiers only. No lookup result is returned to the caller.
    let recorded = sqlx::query(
        "INSERT INTO audit(actor,action,target,request_id)
         VALUES ($1,$2,COALESCE((
           SELECT CASE WHEN u.id IS NULL THEN 'app:'||a.id||':user-unverified'
                       WHEN a.id IS NULL THEN 'user:'||u.id||':app-unverified'
                       ELSE 'user:'||u.id||':app:'||a.id END||':'||$5::text||':'||$6::text
           FROM (SELECT 1) lookup LEFT JOIN users u ON u.id=$3 LEFT JOIN apps a ON a.id=$4
           WHERE $5 IN ('dev','prod') AND $6 IN ('use','develop','deploy')
         ), 'target:unverified')||':reason:'||$7::text,$8)",
    )
    .bind(actor)
    .bind(action)
    .bind(&grant.user_id)
    .bind(&grant.app_id)
    .bind(&grant.environment)
    .bind(&grant.permission)
    .bind(reason)
    .bind(uuid::Uuid::new_v4().to_string())
    .execute(&state.pool)
    .await;
    if recorded.is_err() {
        tracing::error!(event = "grant_denial_audit_failed");
    }
}

fn action_prefix(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}

pub async fn list(state: &State, p: &Principal, q: AuditQuery) -> ApiResult<Value> {
    domain::admin(state, p).await?;
    let limit = q.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return Err(ApiError::bad("invalid_page_limit"));
    }
    if q.action.as_deref().is_some_and(|a| !action_prefix(a)) {
        return Err(ApiError::bad("invalid_audit_action"));
    }
    // Use only fixed SQL fragments. A bound boolean in an OR prevents
    // generic plans from using the partial index in migration 0058.
    let kind = if q.include_requests.unwrap_or(true) {
        "true"
    } else {
        "a.action !~ '^[A-Z]+:[0-9]{3}$'"
    };
    // Guard casts of historical text, keeping indexed UUID lookups on the
    // right-hand tables. Other actions and incomplete records have no version.
    let uuid = "^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$";
    let query = format!(
        // Page before looking up current display names. The audit target is
        // immutable and remains available even after a rename or removal.
        r#"WITH page AS (
             SELECT a.id,a.created_at,a.actor,a.action,a.target,a.request_id,string_to_array(a.target,':') AS part
             FROM audit a
             WHERE ($1::timestamptz IS NULL OR a.created_at >= $1) AND ($2::timestamptz IS NULL OR a.created_at < $2)
             AND ($3::text IS NULL OR a.actor=$3) AND ($4::text IS NULL OR starts_with(a.action,$4))
             AND ($5::bigint IS NULL OR a.id < $5) AND {kind}
             ORDER BY a.id DESC LIMIT $6
         )
         SELECT p.*,u.name AS actor_name,
                CASE WHEN link.kind='invitation' THEN link.name
                     WHEN signup.id IS NOT NULL THEN signup.name ELSE person.name END AS target_user_name,
                app.name AS target_app_name,g.name AS target_group_name,old_group.name AS previous_group_name,
                COALESCE(health.app_id,job.app_id,permission.app_id) AS target_app_id,
                COALESCE(health.environment,job.environment,
                    CASE WHEN permission.id IS NOT NULL THEN p.part[4] END) AS target_environment,
                COALESCE(requested.version,permission.version) AS target_version, previous.version AS previous_version
         FROM page p
         LEFT JOIN users u ON u.id=p.actor
         LEFT JOIN signup_requests signup ON signup.id=CASE
             WHEN p.action IN ('signup.approved','signup.rejected') AND p.target ~ '{uuid}'
             THEN p.target::uuid END AND p.action='signup.'||signup.status
         LEFT JOIN account_links link ON link.id=CASE
             WHEN p.action IN ('account_link.created','account_link.revoked')
             AND p.part[1] IN ('invitation','password_reset') AND p.part[2] ~ '{uuid}'
             THEN p.part[2]::uuid END AND link.kind=p.part[1]
             AND p.target=link.kind||':'||link.id::text||CASE
                 WHEN p.action='account_link.revoked' THEN ''
                 WHEN link.kind='invitation' THEN ':developer:'||link.can_develop::text
                 ELSE ':user:'||link.user_id END
         LEFT JOIN users person ON person.id=CASE
             WHEN link.kind='password_reset' THEN link.user_id
             WHEN p.part[1]='user' THEN p.part[2]
             WHEN p.part[1]='group' AND p.part[3]='user' THEN p.part[4] END
         LEFT JOIN installations health ON health.id=CASE
             WHEN starts_with(p.action,'runtime_health.') AND p.target ~ '{uuid}' THEN p.target::uuid END
         LEFT JOIN apps app ON app.id=CASE
             WHEN health.id IS NOT NULL THEN health.app_id
             WHEN p.part[1]='app' THEN p.part[2]
             WHEN p.part[1] IN ('group','user') AND p.part[3]='app' THEN p.part[4] END
         LEFT JOIN groups g ON g.id::text=CASE
             WHEN p.part[1]='group' THEN p.part[2]
             WHEN p.action='user.primary_group_set' AND p.part[5]='to' THEN p.part[6] END
         LEFT JOIN groups old_group ON p.action='user.primary_group_set'
             AND p.part[3]='from' AND old_group.id::text=p.part[4]
         LEFT JOIN promotion_requests pr ON pr.app_id=p.part[2] AND pr.id=CASE
             WHEN p.action IN ('promotion.submitted','promotion.withdrawn','promotion.approved','promotion.rejected')
             AND p.part[1]='app' AND p.part[3]='promotion' AND p.part[4] ~ '{uuid}' AND cardinality(p.part)=4
             THEN p.part[4]::uuid END
         LEFT JOIN runtime_jobs job ON job.app_id=p.part[2] AND job.environment=p.part[4]
             AND ((job.action='promote' AND job.environment='prod'
                   AND p.action IN ('runtime.promote.requested','runtime.promote.succeeded','runtime.promote.failed'))
               OR (job.action='deploy' AND job.environment='dev'
                   AND p.action IN ('runtime.deploy.requested','runtime.deploy.succeeded','runtime.deploy.failed','runtime.deploy.cancelled')))
             AND job.id=CASE WHEN p.part[1]='app' AND p.part[3]='environment' AND p.part[5]='job'
             AND p.part[6] ~ '{uuid}' AND cardinality(p.part)=6 THEN p.part[6]::uuid END
         LEFT JOIN releases permission ON permission.app_id=p.part[2] AND permission.id=CASE
             WHEN p.action IN ('permission.approved','permission.revoked','permission.declined')
             AND p.part[1]='app' AND p.part[3]='environment' AND p.part[4] IN ('dev','prod')
             AND p.part[5]='installation' AND p.part[6] ~ '{uuid}'
             AND p.part[7]='release' AND p.part[8] ~ '{uuid}' AND p.part[9]='revision'
             AND p.part[10] ~ '^[1-9][0-9]*$' AND p.part[11]='permission' AND p.part[12] IS NOT NULL
             THEN p.part[8]::uuid END
         LEFT JOIN releases requested ON requested.app_id=p.part[2] AND requested.id=COALESCE(pr.release_id,job.release_id)
         LEFT JOIN releases previous ON previous.app_id=job.app_id AND previous.id=CASE
             WHEN (job.expected_state->'installation'->>'releaseId') ~ '{uuid}'
             THEN (job.expected_state->'installation'->>'releaseId')::uuid END
         ORDER BY p.id DESC"#,
    );
    let rows = sqlx::query(&query)
        .bind(q.from)
        .bind(q.to)
        .bind(&q.actor)
        .bind(&q.action)
        .bind(q.cursor)
        .bind(limit + 1)
        .fetch_all(&state.pool)
        .await?;
    let more = rows.len() as i64 > limit;
    let entries: Vec<AuditEntry> = rows
        .iter()
        .take(limit as usize)
        .map(|r| {
            let previous_version: Option<String> = r.get("previous_version");
            let target_version: Option<String> = r.get("target_version");
            let version_downgrade = previous_version
                .as_deref()
                .and_then(crate::contract::stored_version_key)
                .zip(
                    target_version
                        .as_deref()
                        .and_then(crate::contract::stored_version_key),
                )
                .map(|(from, to)| to < from);
            AuditEntry {
                id: r.get("id"),
                at: r.get("created_at"),
                actor: r.get("actor"),
                actor_name: r.get("actor_name"),
                action: r.get("action"),
                target: r.get("target"),
                target_user_name: r.get("target_user_name"),
                target_app_name: r.get("target_app_name"),
                target_app_id: r.get("target_app_id"),
                target_environment: r
                    .get::<Option<&str>, _>("target_environment")
                    .and_then(|x| x.parse().ok()),
                target_group_name: r.get("target_group_name"),
                previous_group_name: r.get("previous_group_name"),
                request_id: r.get("request_id"),
                target_version,
                previous_version,
                version_downgrade,
            }
        })
        .collect();
    let next_cursor = if more {
        entries.last().map(|e| e.id)
    } else {
        None
    };
    Ok(serde_json::to_value(AuditPage {
        entries,
        next_cursor,
    })?)
}

pub fn catalog() -> Value {
    json!({"id":"list_audit","method":"GET","path":"/api/v1/audit","permission":"admin","description":"Newest-first audit entries filtered by period, actor and action prefix, paged by nextCursor; request rows are METHOD:status with the path, domain rows name the change. Use includeRequests=false for domain changes only. Display names reflect the current directory, except for the names provided on signup requests and invitations. The original target is preserved. Health events resolve the installation to its app and environment when available. Deployment and promotion events can include targetVersion, previousVersion and versionDowngrade from the recorded release references. Use the action to distinguish requests from completed changes.","input":schemars::schema_for!(AuditQuery)})
}

#[cfg(test)]
mod tests {
    #[test]
    fn action_prefixes_are_plain_identifiers() {
        assert!(super::action_prefix("group."));
        assert!(super::action_prefix("POST:403"));
        assert!(!super::action_prefix(""));
        assert!(!super::action_prefix("group%"));
        assert!(!super::action_prefix(&"a".repeat(65)));
    }
}
