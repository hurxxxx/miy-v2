//! Administrator-only explanation of a person's portal permissions.
//! This never creates a session or acts as the subject. Runtime, file and
//! application checks still use their original principal and fresh decisions.
use super::{AppAction, Facts};
use crate::{
    State,
    auth::Principal,
    domain,
    http::{ApiError, ApiResult},
};
use serde_json::{Value, json};
use sqlx::Row;

#[derive(serde::Deserialize, schemars::JsonSchema, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Scope {
    app_id: Option<String>,
    environment: Option<crate::runtime_contract::Environment>,
}

fn can_use(facts: &Facts, app: &str, env: &str) -> bool {
    facts.decide(app, env, AppAction::Use).is_ok() || facts.role_allows_app(app)
}

/// The caller already has a fresh Administer decision. Report the remaining
/// direct grants even for a preassignment, but never imply an unregistered
/// app can be opened or managed. Business rules are evaluated by each app.
pub(crate) async fn grant_summary(
    tx: &mut super::Decided,
    grant: &domain::Grant,
) -> ApiResult<(Option<String>, Value)> {
    let (app, env) = (grant.app_id.as_str(), grant.environment.as_str());
    let (name, runtime, direct): (Option<String>, Option<String>, Vec<String>) = sqlx::query_as(
        "SELECT (SELECT name FROM apps WHERE id=$2),
            (SELECT runtime_status FROM installations WHERE app_id=$2 AND environment=$3),
            ARRAY(SELECT permission FROM grants WHERE user_id=$1 AND app_id=$2
                  AND environment=$3 ORDER BY permission)",
    )
    .bind(&grant.user_id)
    .bind(app)
    .bind(env)
    .fetch_one(&mut **tx)
    .await?;
    let facts = Facts::read(tx, &grant.user_id, Some(app), None, None).await?;
    let user = facts.user.ok_or_else(ApiError::not_found)?;
    let manager = facts.portal.deployment_manager;
    let access = json!({
        "accountEnabled":user.enabled,"admin":user.admin,"deploymentManager":manager,
        "appDisabled":facts.disabled.contains(app),"runtimeStatus":runtime,
        "installed":runtime.as_deref().is_some_and(|s| s!="removed"),
        "canUseAllActiveApps":user.enabled && (user.admin || manager),
        "canUse":name.is_some() && can_use(&facts, app, env),
        "canManage":name.is_some() && facts.manages(app, env),"direct":direct
    });
    Ok((name, access))
}

pub(crate) async fn read(
    state: &State,
    p: &Principal,
    subject: &str,
    scope: Scope,
) -> ApiResult<Value> {
    domain::admin(state, p).await?;
    let app = scope.app_id.as_deref();
    let environment = scope.environment.map(|e| e.as_str());
    if app.is_some() != environment.is_some()
        || app.is_some_and(|id| !crate::contract::valid_id(id))
    {
        return Err(ApiError::bad("invalid_access_scope"));
    }
    let mut tx = state.pool.begin().await?;
    // Display grants and the policy decision from the same point in time.
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    let authorized: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM users WHERE id=$1 AND enabled AND admin)")
            .bind(&p.id)
            .fetch_one(&mut *tx)
            .await?;
    if !authorized {
        return Err(ApiError::forbidden());
    }
    let facts = Facts::read(&mut tx, subject, app, None, None).await?;
    let user = facts.user.ok_or_else(ApiError::not_found)?;
    let memberships: Vec<(uuid::Uuid, Value)> = sqlx::query_as(
        r#"SELECT g.id,jsonb_build_object('id',g.id,'name',g.name,'source',g.source,'active',g.active)
         FROM groups g JOIN users u ON u.id=$1
         WHERE ((g.source='hr' AND g.id=u.primary_group_id) OR
               (g.source='local' AND EXISTS(SELECT FROM group_members m WHERE m.group_id=g.id AND m.user_id=u.id)))
           AND ($2::text IS NULL OR EXISTS(SELECT FROM group_grants gg
                WHERE gg.app_id=$2 AND gg.environment=$3 AND gg.group_id=g.id))
         ORDER BY g.source,g.name,g.id"#)
        .bind(subject).bind(app).bind(environment).fetch_all(&mut *tx).await?;
    let (groups, memberships): (Vec<_>, Vec<_>) = memberships.into_iter().unzip();
    let rows = sqlx::query(
        r#"SELECT a.id,a.name,a.app_instance_id,e.environment,coalesce(ad.mode='all',false) AS everyone,
          EXISTS(SELECT FROM installations i WHERE i.app_id=a.id AND i.environment=e.environment
                 AND i.runtime_status IS DISTINCT FROM 'removed') AS installed,
          ARRAY(SELECT permission FROM grants d WHERE d.app_id=a.id AND d.environment=e.environment
                AND d.user_id=$1 ORDER BY permission) AS direct,
          coalesce((SELECT jsonb_agg(jsonb_build_object('id',gg.group_id,'permission',gg.permission)
                   ORDER BY gg.group_id,gg.permission) FROM group_grants gg WHERE gg.app_id=a.id
                   AND gg.environment=e.environment AND gg.group_id=ANY($2)), '[]') AS inherited
        FROM apps a CROSS JOIN (VALUES ('prod'),('dev')) AS e(environment)
        LEFT JOIN app_admission ad ON ad.app_id=a.id AND ad.environment=e.environment
        WHERE ($3::text IS NULL OR (a.id=$3 AND e.environment=$4))
        ORDER BY a.name,a.id,e.environment DESC"#)
        .bind(subject).bind(&groups).bind(app).bind(environment).fetch_all(&mut *tx).await?;
    if app.is_some() && rows.len() != 1 {
        return Err(ApiError::not_found());
    }
    tx.commit().await?;

    let mut entries = Vec::new();
    for row in rows {
        let app: &str = row.get("id");
        let env: &str = row.get("environment");
        let direct: Vec<String> = row.get("direct");
        let inherited: Value = row.get("inherited");
        let all: bool = row.get("everyone");
        let owner = facts.portal.owned.contains(app);
        if environment.is_none()
            && !user.admin
            && !facts.portal.deployment_manager
            && !owner
            && !all
            && direct.is_empty()
            && inherited.as_array().is_some_and(Vec::is_empty)
        {
            continue;
        }
        // Match the personal portal, including role-based access without a
        // personal use grant. Inspection, management and in-app roles differ.
        let can_use = can_use(&facts, app, env);
        entries.push(json!({
            "appId":app, "appInstanceId":row.get::<uuid::Uuid,_>("app_instance_id"),
            "name":row.get::<&str,_>("name"), "environment":env, "appDisabled":facts.disabled.contains(app),
            "canUse":can_use, "canManage":facts.manages(app,env), "installed":row.get::<bool,_>("installed"),
            "owner":owner, "everyone":all, "direct":direct, "groupGrants":inherited
        }));
    }
    Ok(
        json!({"userId":subject, "enabled":user.enabled, "admin":user.admin,
        "deploymentManager":facts.portal.deployment_manager, "memberships":memberships, "entries":entries}),
    )
}
