//! Owned file operations share the attachment pipeline. The key is scoped
//! to an installation, its immutable release and one resource. This registry
//! entry is only a receipt namespace. Revalidate the manifest and effective
//! installation decision at every use including redemption of a download.
use super::*;
use grants::Authority;

pub(super) fn resource(s: &Subject) -> Option<&str> {
    match &s.authority {
        Authority::App { alias, .. } => alias.strip_prefix("self."),
        Authority::Preview {
            native: true,
            import,
            ..
        } => Some(&import.resource),
        _ => None,
    }
}

async fn installed(
    pool: &PgPool,
    s: &Subject,
    key: &str,
) -> ApiResult<(String, Uuid, Uuid, Resource)> {
    let (env, installation, release) = match &s.authority {
        Authority::App {
            env,
            installation,
            release,
            ..
        } => (env.as_str(), Some(*installation), Some(*release)),
        Authority::Preview { native: true, .. } => ("dev", None, None),
        _ => return Err(denied()),
    };
    let row = sqlx::query(&format!(
        "SELECT a.id,i.id AS installation,i.release_id,
        r.business_contract->'model'->'resources'->$4::text AS resource
        FROM apps a JOIN installations i ON i.app_id=a.id AND i.environment=$3
        JOIN releases r ON r.app_id=a.id AND r.id=i.release_id WHERE a.app_instance_id::text=$2
        AND ($5::uuid IS NULL OR i.id=$5) AND ($6::uuid IS NULL OR i.release_id=$6)
        AND i.runtime_status='running' AND i.desired_state='running' AND {}",
        grants::use_sql("$1")
    ))
    .bind(&s.actor)
    .bind(&s.client)
    .bind(env)
    .bind(key)
    .bind(installation)
    .bind(release)
    .fetch_optional(pool)
    .await?
    .ok_or_else(denied)?;
    let file: Resource =
        serde_json::from_value(row.get::<Option<Value>, _>("resource").ok_or_else(denied)?)?;
    if !file.files {
        return Err(denied());
    }
    if let Authority::Preview { import, .. } = &s.authority
        && import.contract_hash != fingerprint(&file)
    {
        return Err(stale());
    }
    Ok((
        row.get("id"),
        row.get("installation"),
        row.get("release_id"),
        file,
    ))
}

pub(super) async fn ensure(state: &State, p: &Principal, s: &Subject, op: &str) -> ApiResult<()> {
    let key = resource(s).ok_or_else(denied)?;
    s.active(&state.pool).await?;
    let (app, installation, release, r) = installed(&state.pool, s, key).await?;
    let permission = match op {
        "attach" => "platform:files:write",
        "download" => "platform:files:read",
        _ => return Err(denied()),
    };
    crate::permissions::require(&state.pool, installation, release, permission).await?;
    if let Authority::App { proof, .. } = &s.authority {
        crate::app_calls::require(state, p, &proof.context, installation, permission).await?;
    }
    let env = match &s.authority {
        Authority::App { env, .. } => env.as_str(),
        _ => "dev",
    };
    let mut tx = crate::policy::Write::begin(&state.pool).await?;
    sqlx::query("INSERT INTO business_connections(installation_id,environment,resource,contract_hash,channel,client,label,operations,fields,approved_by)
        SELECT installation_id,$3,$4,$5,'native',release_id::text,$6,ARRAY['attach','download'],ARRAY['id'],approved_by
        FROM installation_permissions WHERE installation_id=$1 AND release_id=$2 AND permissions ? $7
        ON CONFLICT DO NOTHING")
        .bind(installation).bind(release).bind(env).bind(key).bind(fingerprint(&r)).bind(&r.title).bind(permission)
        .execute(&mut *tx).await?;
    tx.decide(p, &app, env, crate::policy::AppAction::Use)
        .await?
        .commit()
        .await?;
    Ok(())
}

pub(super) async fn grants(
    pool: &PgPool,
    s: &Subject,
    key: &str,
    connection: Option<Uuid>,
) -> ApiResult<Vec<Grant>> {
    let (_, installation, release, resource) = installed(pool, s, key).await?;
    let row=sqlx::query("SELECT c.id,c.environment,a.name,a.app_instance_id FROM business_connections c
        JOIN installations i ON i.id=c.installation_id AND i.environment=c.environment
        JOIN apps a ON a.id=i.app_id WHERE c.installation_id=$1 AND c.client=$2 AND c.resource=$3
        AND c.channel='native' AND c.contract_hash=$4 AND c.revoked_at IS NULL AND ($5::uuid IS NULL OR c.id=$5)")
        .bind(installation).bind(release.to_string()).bind(key).bind(fingerprint(&resource)).bind(connection)
        .fetch_optional(pool).await?.ok_or_else(denied)?;
    let permissions = crate::permissions::effective(pool, installation, release).await?;
    let mut operations = BTreeSet::new();
    for (op, permission) in [
        ("attach", "platform:files:write"),
        ("download", "platform:files:read"),
    ] {
        if permissions.iter().any(|v| v == permission) && resource.operations().contains(&op) {
            operations.insert(op.to_owned());
        }
    }
    Ok(vec![Grant {
        id: row.get("id"),
        link: None,
        installation,
        release,
        provider: row.get("app_instance_id"),
        name: row.get("name"),
        env: row.get("environment"),
        key: key.into(),
        resource,
        fields: BTreeSet::new(),
        operations,
        records: vec![],
        external: false,
    }])
}
