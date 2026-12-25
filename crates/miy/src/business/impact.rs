//! Evaluate one immutable candidate against the destination's contracts.
//! No customer values, database connections or storage handles enter a plan.
use super::*;
use std::collections::BTreeMap;

pub(crate) struct Impact {
    pub summary: Value,
    pub blocked: bool,
    // Include grant identities even if equivalent replacements have the same UI.
    pub revision: String,
}

pub(crate) async fn inspect(
    pool: &PgPool,
    app: &str,
    env: &str,
    candidate: Option<&Value>,
) -> ApiResult<Impact> {
    let row = sqlx::query(
        "SELECT a.app_instance_id,i.id,r.business_contract FROM apps a
        LEFT JOIN installations i ON i.app_id=a.id AND i.environment=$2
        LEFT JOIN releases r ON r.app_id=a.id AND r.id=i.release_id WHERE a.id=$1",
    )
    .bind(app)
    .bind(env)
    .fetch_one(pool)
    .await?;
    let client: Uuid = row.get("app_instance_id");
    let installation: Option<Uuid> = row.get("id");
    let previous: Option<Value> = row.get("business_contract");
    let parse = |value: Option<&Value>| -> ApiResult<Option<model::Model>> {
        Ok(value
            .map(|v| &v["model"])
            .filter(|v| !v.is_null())
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?)
    };
    let before = parse(previous.as_ref())?;
    let after = parse(candidate)?;
    let empty = BTreeMap::new();
    let old = before.as_ref().map(|m| &m.resources).unwrap_or(&empty);
    let new = after.as_ref().map(|m| &m.resources).unwrap_or(&empty);
    let mut changes = Vec::new();
    let mut blocked = false;
    let mut revisions = Vec::new();
    let current = sqlx::query(
        "SELECT id,resource,contract_hash,fields,operations FROM business_connections
        WHERE installation_id=$1 AND environment=$2 AND channel<>'native' AND revoked_at IS NULL AND
        (expires_at IS NULL OR expires_at>now()) ORDER BY id",
    )
    .bind(installation)
    .bind(env)
    .fetch_all(pool)
    .await?;
    let mut disrupted = 0;
    let mut affected = BTreeSet::new();
    for row in &current {
        revisions.push(json!(row.get::<Uuid, _>("id")));
        let key: &str = row.get("resource");
        let holds = |r: &Resource| grants::approved(row, r).is_some();
        if old.get(key).is_some_and(holds) && !new.get(key).is_some_and(holds) {
            disrupted += 1;
            affected.insert(key.to_owned());
        }
    }
    for key in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        let (left, right) = (old.get(key), new.get(key));
        if json!(left) == json!(right) {
            continue;
        }
        // A reviewer sees every difference. Only `affected` stops a connection.
        let kind = if left.is_none() {
            "added"
        } else if right.is_none() {
            "removed"
        } else if left.map(fingerprint) == right.map(fingerprint) {
            "reworded"
        } else {
            "changed"
        };
        let fields = |r: Option<&Resource>| {
            r.map(|r| r.fields.keys().cloned().collect::<BTreeSet<_>>())
                .unwrap_or_default()
        };
        let (prior, next) = (fields(left), fields(right));
        let modified = prior
            .intersection(&next)
            .filter(|k| json!(left.unwrap().fields[*k]) != json!(right.unwrap().fields[*k]))
            .collect::<Vec<_>>();
        changes.push(json!({"resource":key,"change":kind,"activeConnectionsAffected":affected.contains(key),
            "added":next.difference(&prior).collect::<Vec<_>>(),"removed":prior.difference(&next).collect::<Vec<_>>(),"modified":modified}));
    }
    let mut dependencies = Vec::new();
    if let Some(m) = after.as_ref().filter(|m| !m.imports.is_empty()) {
        let providers = m
            .imports
            .values()
            .map(|d| d.provider.clone())
            .collect::<Vec<_>>();
        // Traverse distinct vertices, not paths, so a pre-existing cycle terminates.
        let cycles:Vec<String>=sqlx::query_scalar("WITH RECURSIVE graph(root,vertex) AS (
            SELECT unnest($1::text[]),unnest($1::text[])
            UNION SELECT g.root,e.value->>'provider' FROM graph g JOIN apps a ON a.app_instance_id::text=g.vertex
            JOIN installations i ON i.app_id=a.id AND i.environment=$2 JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
            CROSS JOIN LATERAL jsonb_each(r.business_contract->'model'->'imports') e
        ) SELECT DISTINCT root FROM graph WHERE vertex=$3")
            .bind(&providers).bind(env).bind(client.to_string()).fetch_all(pool).await?;
        let rows=sqlx::query("SELECT a.app_instance_id::text AS provider,i.id,i.release_id,i.control_generation,
            (i.runtime_status='running' AND i.desired_state='running' AND i.db_status='ready'
             AND NOT EXISTS(SELECT FROM app_controls d WHERE d.app_id=i.app_id AND d.disabled)) AS ready,
            r.business_contract->'model'->'resources' AS resources,c.id AS grant,c.resource,c.contract_hash,c.fields,c.operations
            FROM apps a JOIN installations i ON i.app_id=a.id AND i.environment=$2
            JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
            LEFT JOIN business_connections c ON c.installation_id=i.id AND c.environment=i.environment
            AND (c.channel='workspace' OR (c.channel='app' AND c.client=$3))
            AND c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
            WHERE a.app_instance_id::text=ANY($1) ORDER BY a.app_instance_id,c.id")
            .bind(&providers).bind(env).bind(client.to_string()).fetch_all(pool).await?;
        for (alias, dep) in &m.imports {
            let provider = rows
                .iter()
                .find(|r| r.get::<&str, _>("provider") == dep.provider);
            let spec = provider
                .and_then(|r| r.get::<Option<Value>, _>("resources"))
                .and_then(|r| r.get(&dep.resource).cloned())
                .map(serde_json::from_value::<Resource>)
                .transpose()?;
            let import = Pin::from(dep.clone());
            let mut allowed = BTreeSet::new();
            let mut parts = Vec::new();
            for r in rows.iter().filter(|r| {
                r.get::<&str, _>("provider") == dep.provider
                    && r.get::<Option<&str>, _>("resource") == Some(&dep.resource)
            }) {
                if let Some(part) = spec.as_ref().and_then(|s| grants::approved(r, s)) {
                    allowed.extend(part.1.iter().cloned());
                    revisions.push(json!(r.get::<Uuid, _>("grant")));
                    parts.push(part);
                }
            }
            if parts.is_empty() {
                // Before an approval every imported field has to suit.
                let every = import.fields.keys().cloned().collect();
                parts.push((every, dep.operations.clone()));
            }
            let suits = (spec.as_ref())
                .is_some_and(|s| parts.iter().all(|(names, ops)| import.fits(s, names, ops)));
            let missing = dep.operations.difference(&allowed).collect::<Vec<_>>();
            let state = if dep.provider == client.to_string() {
                "self_reference"
            } else if provider.is_none() {
                "provider_missing"
            } else if !provider.unwrap().get::<bool, _>("ready") {
                "provider_unavailable"
            } else if !suits {
                "contract_changed"
            } else if !dep
                .operations
                .iter()
                .all(|op| spec.as_ref().unwrap().operations().contains(&op.as_str()))
            {
                "operation_missing"
            } else if !missing.is_empty() {
                "approval_required"
            } else {
                "ready"
            };
            if let Some(r) = provider {
                revisions.push(json!([
                    r.get::<Uuid, _>("id"),
                    r.get::<Uuid, _>("release_id"),
                    r.get::<i64, _>("control_generation")
                ]));
            }
            // Dev may be installed before approval. The data path still fails
            // closed. Prod never silently takes a dependency on the dev grant.
            blocked |= state != "ready" && (env == "prod" || state != "approval_required");
            dependencies.push(json!({"alias":alias,"provider":dep.provider,"resource":dep.resource,"operations":dep.operations,
                "state":state,"needsApproval":missing,"cycle":cycles.contains(&dep.provider)}));
        }
    }
    blocked |= env == "prod" && disrupted != 0;
    let summary = json!({"environment":env,"resources":changes,"dependencies":dependencies,
        "connectionsAffected":disrupted,"blocked":blocked,"copiesData":false,
        "nextAction":if disrupted>0 && env=="prod"{"review_connections"}else if blocked{"resolve_dependencies"}else{"continue"}});
    let revision = hash(serde_json::to_vec(&json!([
        summary,
        revisions,
        candidate.map(|v| &v["sourceHash"])
    ]))?);
    Ok(Impact {
        summary,
        blocked,
        revision,
    })
}
