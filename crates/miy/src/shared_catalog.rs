//! Development discovery exposes metadata, never application rows or app credentials.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, clap::Args, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Search {
    /// Search approved development metadata by app, operation, summary or path.
    #[arg(long)]
    pub query: Option<String>,
    /// Exact provider app instance UUID from a previous result.
    #[arg(long)]
    pub provider: Option<Uuid>,
    /// With --provider, return one operation's input, responses and referenced schemas.
    #[arg(long, requires = "provider")]
    pub operation: Option<String>,
    /// Start at a returned nextOffset.
    #[arg(long)]
    pub offset: Option<u32>,
}

pub async fn client(query: Search) -> anyhow::Result<Value> {
    crate::app_cli::api(
        &crate::app_cli::session()?,
        "/api/v1/shared-apis/search",
        Some(serde_json::to_value(query)?),
    )
    .await
}

#[cfg(feature = "server")]
pub async fn search(
    axum::extract::State(state): axum::extract::State<crate::State>,
    axum::Extension(p): axum::Extension<crate::auth::Principal>,
    axum::Json(q): axum::Json<Search>,
) -> crate::api_error::ApiResult<axum::Json<Value>> {
    developer(&state, &p, q).await.map(axum::Json)
}

#[cfg(feature = "server")]
pub async fn developer(
    s: &crate::State,
    p: &crate::auth::Principal,
    mut q: Search,
) -> crate::api_error::ApiResult<Value> {
    use crate::{api_error::ApiError, delegations};
    if p.browser_purpose.is_some() || p.development || !p.scopes.iter().any(|v| v == "miy.dev") {
        return Err(ApiError::forbidden());
    }
    let mut provider = q.provider;
    if let Some(id) = p.delegation_id {
        let scope = delegations::active(&s.pool, &p.id, id).await?;
        delegations::check_id(
            &s.pool,
            &p.id,
            id,
            &scope.app_id,
            "dev",
            delegations::Action::Read,
        )
        .await?;
        if provider.is_some_and(|x| x != scope.app_instance_id) {
            return Err(ApiError::forbidden());
        }
        provider = Some(scope.app_instance_id);
    }
    q.provider = provider;
    catalog(s, p, q, "dev", Access::Developer).await
}

/// Both the provider approval page and personal discovery use the same SQL
/// for an operation from an immutable, validated release document.
#[cfg(feature = "server")]
pub(crate) const AGENT_GET: &str = "(op->>'method'='GET' AND NOT (op ? 'requestBody'))";
#[cfg(feature = "server")]
pub(crate) const AGENT_CHANGE: &str = "(op->>'method' IN ('POST','PUT','PATCH','DELETE')
    AND op->>'path' LIKE '/shared/v%' AND op->'x-miy-change-preview'='true'::jsonb)";

/// What a release, or the build it will come from, changes in the shared API installed in
/// this environment. `None` when neither publishes one or the build is unknown. A reviewer
/// may not know the approved apps, so only their number is given.
#[cfg(feature = "server")]
pub(crate) async fn changes(
    pool: &sqlx::PgPool,
    app: &str,
    environment: &str,
    release: Option<Uuid>,
    build: Option<&sqlx::postgres::PgRow>,
) -> crate::api_error::ApiResult<Option<Value>> {
    use sqlx::Row;
    // An official image can have multiple receipts. Use the one selected by
    // preflight with the same publisher pin as the deployment worker.
    let candidate: Option<Option<Value>> = match release {
        Some(id) => {
            sqlx::query_scalar("SELECT shared_api FROM releases WHERE app_id=$1 AND id=$2")
                .bind(app)
                .bind(id)
                .fetch_optional(pool)
                .await?
        }
        None => build.map(|row| row.get("shared_api")),
    };
    let Some(after) = candidate else {
        return Ok(None);
    };
    #[derive(Default, sqlx::FromRow)]
    struct Installed {
        shared_api: Option<Value>,
        agent_read: bool,
        agent_write: bool,
        agent_ops: Vec<String>,
        apps: i64,
        read_apps: i64,
        write_apps: i64,
    }
    let installed = sqlx::query_as::<_, Installed>(&format!(
        "SELECT r.shared_api,i.agent_read,i.agent_write,grants.*,
          ARRAY(SELECT op->>'operationId' FROM jsonb_array_elements(r.shared_api->'operations') op
                WHERE i.agent_read AND ({AGENT_GET} OR (i.agent_write AND {AGENT_CHANGE}))) AS agent_ops
         FROM installations i JOIN apps a ON a.id=i.app_id JOIN releases r ON r.id=i.release_id
         CROSS JOIN LATERAL (
            SELECT count(DISTINCT c.id) AS apps,
                   count(*) FILTER (WHERE t.key LIKE '%:read') AS read_apps,
                   count(*) FILTER (WHERE t.key LIKE '%:write') AS write_apps
            FROM installations c
            JOIN installation_permissions p ON p.installation_id=c.id AND p.release_id=c.release_id
            CROSS JOIN LATERAL jsonb_each_text(p.connection_targets) t
            WHERE c.environment=i.environment AND c.id<>i.id AND c.runtime_status<>'removed'
              AND t.value=a.app_instance_id::text AND p.permissions ? t.key
              AND t.key IN ('app:'||a.app_key||':read','app:'||a.app_key||':write')
         ) grants
         WHERE i.app_id=$1 AND i.environment=$2"
    ))
    .bind(app)
    .bind(environment)
    .fetch_optional(pool)
    .await?
    .unwrap_or_default();
    if installed.shared_api.is_none() && after.is_none() {
        return Ok(None);
    }
    let mut report = crate::shared_contract::changes(
        &installed.shared_api.unwrap_or_default(),
        &after.unwrap_or_default(),
    )?;
    report["approvals"] = serde_json::json!({
        "apps":installed.apps, "readApps":installed.read_apps, "writeApps":installed.write_apps,
        "agent":installed.agent_read, "agentWrite":installed.agent_write,
    });
    // These are possible callers, not a history of actual invocations. Count
    // only permissions that could have reached the operation before removal.
    let agent_ops: std::collections::BTreeSet<_> = installed.agent_ops.into_iter().collect();
    let affected = report["removed"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|op| {
            let apps = if op["method"] == "GET" {
                installed.read_apps
            } else {
                installed.write_apps
            };
            apps > 0
                || op["operation"]
                    .as_str()
                    .is_some_and(|id| agent_ops.contains(id))
        });
    report["removalMayAffectCallers"] = Value::Bool(affected);
    Ok(Some(report))
}

#[cfg(feature = "server")]
pub(crate) enum Access {
    Developer,
    Read,
    Confirmed,
}

#[cfg(feature = "server")]
pub(crate) async fn catalog(
    s: &crate::State,
    p: &crate::auth::Principal,
    q: Search,
    environment: &str,
    access: Access,
) -> crate::api_error::ApiResult<Value> {
    use crate::{api_error::ApiError, policy};
    use serde_json::json;
    use sqlx::Row;
    let personal = !matches!(access, Access::Developer);
    let provider = q.provider;
    let offset = q.offset.unwrap_or(0);
    let query = q.query.as_deref().unwrap_or_default();
    if offset > 1_000_000
        || query.len() > 320
        || q.operation
            .as_ref()
            .is_some_and(|op| op.len() > 128 || provider.is_none())
    {
        return Err(ApiError::bad("invalid_shared_query"));
    }
    let sql=format!("SELECT a.app_instance_id,a.app_key,a.name,r.id,r.version,
         op->>'method' AS verb,op->>'path' AS path,op->>'operationId' AS operation,
         left(op->>'summary',500) AS summary, CASE WHEN $3::text IS NOT NULL THEN r.shared_api END AS spec
         FROM installations i JOIN apps a ON a.id=i.app_id JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
         CROSS JOIN LATERAL jsonb_array_elements(r.shared_api->'operations') op
         WHERE i.environment=$6 AND ($2::uuid IS NULL OR a.app_instance_id=$2)
         AND (NOT $7 OR (i.agent_read AND i.runtime_status='running' AND i.desired_state='running'
            AND ({AGENT_GET} OR ($8 AND i.agent_write AND {AGENT_CHANGE}))))
         AND ($3::text IS NULL OR op->>'operationId'=$3)
         AND strpos(lower(concat_ws(' ',a.name,a.app_key,op->>'summary',op->>'operationId',op->>'path')),lower($4))>0
         AND NOT EXISTS(SELECT FROM app_controls WHERE app_id=i.app_id AND disabled)
         AND {} ORDER BY a.app_instance_id,op->>'operationId' OFFSET $5 LIMIT 31",
         policy::may_use_sql("$1","i.app_id","i.environment"));
    let rows = sqlx::query(&sql)
        .bind(&p.id)
        .bind(provider)
        .bind(&q.operation)
        .bind(query)
        .bind(i64::from(offset))
        .bind(environment)
        .bind(personal)
        .bind(matches!(access, Access::Confirmed))
        .fetch_all(&s.pool)
        .await?;
    let mut items = vec![];
    for row in rows.iter().take(30) {
        let operation = row.get::<&str, _>("operation");
        let mut item = json!({"provider":row.get::<Uuid,_>("app_instance_id"),"appKey":row.get::<&str,_>("app_key"),
            "name":row.get::<&str,_>("name"),"releaseId":row.get::<Uuid,_>("id"),"version":row.get::<&str,_>("version"),
            "method":row.get::<&str,_>("verb"),"path":row.get::<&str,_>("path"),"operation":operation,"summary":row.get::<Option<&str>,_>("summary")});
        if !personal {
            let access = if row.get::<&str, _>("verb") == "GET" {
                "read"
            } else {
                "write"
            };
            item["requiredPermission"] =
                json!(format!("app:{}:{access}", row.get::<&str, _>("app_key")));
        }
        if let Some(spec) = row.get::<Option<Value>, _>("spec") {
            item["contract"] = crate::shared_contract::describe(&spec, operation)
                .ok_or_else(ApiError::not_found)?;
        }
        items.push(item);
    }
    Ok(
        json!({"environment":environment,"metadataOnly":true,"items":items,"nextOffset":(rows.len()>30).then_some(offset+30)}),
    )
}
