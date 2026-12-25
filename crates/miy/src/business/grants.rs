use super::*;

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub(super) enum Channel {
    Workspace,
    App,
    Agent,
    Local,
    Service,
}
impl Channel {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::App => "app",
            Self::Agent => "agent",
            Self::Local => "local",
            Self::Service => "service",
        }
    }
    pub(super) fn external(self) -> bool {
        matches!(self, Self::Agent | Self::Local | Self::Service)
    }
}

#[cfg(test)]
pub(crate) async fn check_agent_sign_in(
    pool: &PgPool,
    user: &str,
    sso: &str,
    cutoff: i64,
) -> anyhow::Result<()> {
    let login = |auth_time| Subject {
        actor: user.to_owned(),
        client: "test-mcp".to_owned(),
        authority: Authority::Agent {
            auth_time,
            sso: sso.to_owned(),
            write: true,
            files: true,
        },
    };
    let fresh = login(cutoff + 1);
    anyhow::ensure!(
        fresh.active(pool).await.is_ok(),
        "MCP rejected a new sign-in on the same sid"
    );
    for old in [login(cutoff - 1), login(cutoff)] {
        anyhow::ensure!(
            matches!(old.active(pool).await, Err(e) if e.status == StatusCode::UNAUTHORIZED)
        );
        anyhow::ensure!(
            old.caller() != fresh.caller(),
            "pending changes survived reauthentication"
        );
    }
    anyhow::ensure!(fresh.caller() == login(cutoff + 1).caller());
    Ok(())
}

// Actor provenance is constructed only by the bearer verifier or the app
// gateway. No actor, app, environment or effective permission in tool input.
#[derive(Clone)]
pub(super) struct Subject {
    pub actor: String,
    pub client: String,
    pub authority: Authority,
}
#[derive(Clone)]
pub(super) enum Authority {
    Agent {
        auth_time: i64,
        sso: String,
        write: bool,
        files: bool,
    },
    Service {
        subject: String,
        write: bool,
        files: bool,
    },
    Local(Uuid),
    App {
        installation: Uuid,
        release: Uuid,
        alias: String,
        env: String,
        proof: Box<application::Proof>,
    },
    Preview {
        session: Uuid,
        app: String,
        native: bool,
        import: Box<Pin>,
        state: State,
        p: Box<Principal>,
    },
}
impl Subject {
    pub(super) fn channel(&self) -> Channel {
        match self.authority {
            Authority::Agent { .. } => Channel::Agent,
            Authority::Service { .. } => Channel::Service,
            Authority::Local(_) => Channel::Local,
            Authority::App { .. } | Authority::Preview { .. } => Channel::App,
        }
    }
    pub(super) fn caller(&self) -> String {
        match &self.authority {
            Authority::Local(session) => format!("local/{session}"),
            // A user can have several simultaneous sessions with one OAuth
            // client. Bind pending writes and file receipts to the verified
            // sign-in, including a new authentication with a reused sid,
            // without pinning a rotating access token.
            Authority::Agent { sso, auth_time, .. } => {
                format!("agent/{}/{sso}/{auth_time}", self.client)
            }
            Authority::App {
                installation,
                release,
                alias,
                ..
            } => format!("app/{installation}/{release}/{alias}"),
            Authority::Preview { session, .. } => format!("preview/{session}"),
            Authority::Service { .. } => format!("service/{}", self.client),
        }
    }
    fn permits(&self, op: &str) -> bool {
        match self.authority {
            Authority::Agent { write, files, .. } | Authority::Service { write, files, .. } => {
                (!model::is_write(op) || write) && (!matches!(op, "attach" | "download") || files)
            }
            _ => true,
        }
    }
    pub(super) async fn active(&self, pool: &PgPool) -> ApiResult<()> {
        match &self.authority {
            Authority::Agent { auth_time, sso, .. } => {
                crate::auth_sessions::active_mcp_identity(pool, &self.actor, Some(*auth_time))
                    .await?;
                crate::session_control::check_sign_in(
                    pool,
                    &self.actor,
                    Some(sso),
                    Some(*auth_time),
                )
                .await?;
            }
            Authority::Local(session) => {
                let active:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM cli_sessions s JOIN users u ON u.id=s.user_id AND u.enabled
                    WHERE s.id=$1 AND s.user_id=$2 AND s.delegation_id IS NULL AND s.revoked_at IS NULL AND s.expires_at>now())")
                    .bind(session).bind(&self.actor).fetch_one(pool).await?;
                if !active {
                    return Err(ApiError::unauthorized());
                }
            }
            Authority::Preview { app, state, p, .. } => {
                crate::preview_auth::recheck(state, p, app).await?;
            }
            Authority::App {
                installation,
                release,
                env,
                proof,
                ..
            } => {
                proof.active(pool).await?;
                let active:bool=sqlx::query_scalar(&format!("SELECT EXISTS(SELECT FROM installations i JOIN apps a ON a.id=i.app_id
                    WHERE i.id=$2 AND i.release_id=$3 AND i.environment=$4 AND a.app_instance_id::text=$5 AND {})",use_sql("$1")))
                    .bind(&self.actor).bind(installation).bind(release).bind(env).bind(&self.client).fetch_one(pool).await?;
                if !active {
                    return Err(denied());
                }
            }
            Authority::Service { .. } => {}
        }
        Ok(())
    }
}

/// An interactive administrator preview is never inherited by an agent,
/// external system or consuming application. Explicit admission and ownership
/// remain effective, subject to the provider's own row policy.
pub(super) fn use_sql(user: &str) -> String {
    format!(
        "EXISTS(SELECT FROM users u WHERE u.id={user} AND u.enabled
        AND (a.owner_subject=u.id OR EXISTS(SELECT FROM effective_grants g
            WHERE g.user_id=u.id AND g.app_id=i.app_id AND g.environment=i.environment
            AND (g.permission='use' OR (i.environment='dev' AND g.permission='develop')))))
        AND NOT EXISTS(SELECT FROM app_controls ac WHERE ac.app_id=i.app_id AND ac.disabled)"
    )
}

pub(super) struct Grant {
    pub id: Uuid,
    pub link: Option<Uuid>,
    pub installation: Uuid,
    pub release: Uuid,
    pub provider: Uuid,
    pub name: String,
    pub env: String,
    pub key: String,
    pub resource: Resource,
    pub fields: BTreeSet<String>,
    pub operations: BTreeSet<String>,
    pub records: Vec<Uuid>,
    pub external: bool,
}
impl Grant {
    pub(super) fn describe(&self, op: &str) -> ApiResult<Value> {
        if !self.operations.contains(op) {
            return Err(denied());
        }
        let mut spec = self.resource.describe(op, &self.fields);
        let out = spec.as_object_mut().unwrap();
        out.insert("connectionId".into(), json!(self.id));
        out.insert("provider".into(), json!(self.provider));
        out.insert("app".into(), json!(self.name));
        out.insert("resource".into(), json!(self.key));
        out.insert("environment".into(), json!(self.env));
        out.insert("contractHash".into(), json!(fingerprint(&self.resource)));
        out.insert("recordRestricted".into(), json!(!self.records.is_empty()));
        Ok(spec)
    }
    pub(super) fn validate(&self, op: &str, input: &Value) -> ApiResult<()> {
        if !self.operations.contains(op) {
            return Err(denied());
        }
        model::validate_input(&self.resource, op, &self.fields, input)
            .map_err(|_| ApiError::bad("invalid_business_input"))?;
        if !self.records.is_empty()
            && op != "search"
            && (op == "create" || !self.records.contains(&id(&input["id"])?))
        {
            return Err(denied());
        }
        Ok(())
    }
}

/// The fields and operations of an approval while the provider still offers
/// them as they were reviewed. Any difference there ends the connection.
pub(super) fn approved(
    row: &sqlx::postgres::PgRow,
    r: &Resource,
) -> Option<(BTreeSet<String>, BTreeSet<String>)> {
    let names = |list| row.get::<Vec<String>, _>(list).into_iter().collect();
    let (fields, operations) = (names("fields"), names("operations"));
    (covered(r, &fields, &operations) == row.get::<&str, _>("contract_hash"))
        .then_some((fields, operations))
}

/// A person can link less than the administrator approved.
fn linked(row: &sqlx::postgres::PgRow, list: &str, items: &mut BTreeSet<String>) {
    if let Some(chosen) = row.get::<Option<Vec<String>>, _>(list) {
        items.retain(|item| chosen.contains(item));
    }
}

/// Fetch a filtered set in one query. A link is tied to one CLI session
/// or one personal OAuth client. The wildcard can authorize only an import
/// of the same environment, with no change or file-byte operations.
pub(super) async fn list(
    pool: &PgPool,
    s: &Subject,
    connection: Option<Uuid>,
) -> ApiResult<Vec<Grant>> {
    matching(pool, s, connection, None).await
}

async fn matching(
    pool: &PgPool,
    s: &Subject,
    connection: Option<Uuid>,
    requested: Option<&str>,
) -> ApiResult<Vec<Grant>> {
    s.active(pool).await?;
    if let Some(key) = native::resource(s) {
        return native::grants(pool, s, key, connection).await;
    }
    let mut source = None;
    let mut alias = None;
    let mut preview = None;
    let mut service = None;
    let mut local = None;
    match &s.authority {
        Authority::Service { subject, .. } => service = Some(subject),
        Authority::App {
            installation,
            alias: a,
            ..
        } => {
            source = Some(*installation);
            alias = Some(a);
        }
        Authority::Preview { import, .. } => preview = Some(import.as_ref()),
        Authority::Local(session) => local = Some(*session),
        Authority::Agent { .. } => {}
    }
    let rows=sqlx::query(&format!("SELECT c.id,c.installation_id,i.release_id,a.app_instance_id,a.name,c.environment,c.resource,c.contract_hash,c.fields,c.operations,c.record_ids,
        r.business_contract->'model'->'resources'->c.resource AS spec, l.id AS link,l.operations AS user_ops,l.fields AS user_fields,
        sr.business_contract->'model'->'imports'->$8::text AS dep
        FROM business_connections c JOIN installations i ON i.id=c.installation_id AND i.environment=c.environment
        JOIN apps a ON a.id=i.app_id JOIN releases r ON r.id=i.release_id AND r.app_id=i.app_id
        LEFT JOIN business_user_links l ON l.connection_id=c.id AND l.user_id=$1 AND l.revoked_at IS NULL
            AND l.cli_session IS NOT DISTINCT FROM $5::uuid AND c.channel IN ('agent','local')
        LEFT JOIN installations si ON si.id=$7 AND si.environment=c.environment
        LEFT JOIN releases sr ON sr.id=si.release_id AND sr.app_id=si.app_id
        WHERE c.revoked_at IS NULL AND (c.expires_at IS NULL OR c.expires_at>now())
        AND ($4::uuid IS NULL OR c.id=$4)
        AND ((c.channel=$2 AND c.client=$3) OR (c.channel='workspace' AND $2='app'))
        AND ($2 NOT IN ('agent','local') OR l.id IS NOT NULL)
        AND (($2='service' AND c.service_subject=$6 AND NOT EXISTS(SELECT FROM app_controls d WHERE d.app_id=i.app_id AND d.disabled))
             OR ($2<>'service' AND {}))
        AND i.runtime_status='running' AND i.desired_state='running'
        ORDER BY c.channel='workspace',i.environment,a.name,c.resource,c.id",use_sql("$1")))
        .bind(&s.actor).bind(s.channel().name()).bind(&s.client).bind(connection).bind(local).bind(service)
        .bind(source).bind(alias).fetch_all(pool).await?;
    let mut result = Vec::new();
    let mut outdated = false;
    for row in rows {
        let Some(spec) = row.get::<Option<Value>, _>("spec") else {
            continue;
        };
        let resource: Resource = serde_json::from_value(spec)?;
        let Some((mut fields, mut operations)) = approved(&row, &resource) else {
            continue;
        };
        let provider: Uuid = row.get("app_instance_id");
        let key: String = row.get("resource");
        if source.is_some() || preview.is_some() {
            let import = if let Some(pin) = preview {
                if row.get::<&str, _>("environment") != "dev" {
                    continue;
                }
                pin.clone()
            } else {
                let Some(dep) = row.get::<Option<Value>, _>("dep") else {
                    continue;
                };
                serde_json::from_value::<model::Import>(dep)?.into()
            };
            if import.provider != provider.to_string() || import.resource != key {
                continue;
            }
            operations.retain(|op| import.operations.contains(op));
            if !import.fits(&resource, &fields, &operations) {
                outdated |= !operations.is_empty();
                continue;
            }
        }
        let external = s.channel().external();
        linked(&row, "user_fields", &mut fields);
        if fields.is_empty() || !fields.is_subset(&resource.shareable(external)) {
            continue;
        }
        linked(&row, "user_ops", &mut operations);
        let valid = resource.operations();
        operations.retain(|op| valid.contains(&op.as_str()));
        if let Some(op) = requested
            && s.channel() == Channel::Agent
            && operations.contains(op)
            && !s.permits(op)
        {
            return Err(oauth::insufficient(op));
        }
        operations.retain(|op| s.permits(op));
        if operations.is_empty() {
            continue;
        }
        result.push(Grant {
            link: row.get("link"),
            id: row.get("id"),
            installation: row.get("installation_id"),
            release: row.get("release_id"),
            provider,
            name: row.get("name"),
            env: row.get("environment"),
            key,
            resource,
            fields,
            operations,
            records: row.get("record_ids"),
            external,
        });
    }
    // The developer of a preview can refresh the import at once.
    if result.is_empty() && outdated && preview.is_some() {
        return Err(stale());
    }
    Ok(result)
}
pub(super) async fn for_operation(
    pool: &PgPool,
    s: &Subject,
    connection: Uuid,
    operation: &str,
) -> ApiResult<Grant> {
    matching(pool, s, Some(connection), Some(operation))
        .await?
        .into_iter()
        .next()
        .ok_or_else(denied)
}
