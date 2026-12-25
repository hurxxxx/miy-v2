use super::*;
use crate::storage_contract::{FileTransfer, ReserveFile, validate_reservation};
use axum::extract::{Query, Request};
use dispatch::Mode;
use grants::Authority;

fn binding(s: &Subject, g: &Grant) -> String {
    hash(json!([s.caller(), g.link]).to_string())
}
pub(crate) struct Upload<'a> {
    s: &'a Subject,
    g: &'a Grant,
    pub value: ReserveFile,
    pub sha256: String,
    pub record: Uuid,
    pub revision: i64,
}
impl Upload<'_> {
    pub fn installation(&self) -> Uuid {
        self.g.installation
    }
    pub fn connection(&self) -> Uuid {
        self.g.id
    }
    pub fn release(&self) -> Uuid {
        self.g.release
    }
    pub fn resource(&self) -> &str {
        &self.g.key
    }
    pub fn actor(&self) -> &str {
        &self.s.actor
    }
    pub fn caller(&self) -> String {
        binding(self.s, self.g)
    }
    pub fn digest(&self) -> ApiResult<String> {
        Ok(hash(serde_json::to_vec(&json!([
            self.g.id,
            self.g.release,
            self.s.actor,
            self.caller(),
            self.record,
            self.revision,
            self.sha256,
            self.value
        ]))?))
    }
    pub async fn recheck(&self, pool: &PgPool) -> ApiResult<()> {
        dispatch::recheck(pool, self.s, self.g, "attach").await
    }
    pub async fn authorize(&self, conn: &mut sqlx::PgConnection) -> ApiResult<()> {
        let guard=sqlx::query_scalar::<_,Uuid>(&format!("SELECT c.id FROM business_connections c
            JOIN installations i ON i.id=c.installation_id AND i.environment=c.environment
            JOIN apps a ON a.id=i.app_id WHERE c.id=$2 AND i.release_id=$3 AND c.revoked_at IS NULL
            AND (c.expires_at IS NULL OR c.expires_at>now()) AND 'attach'=ANY(c.operations) AND i.runtime_status='running'
            AND i.desired_state='running' AND NOT EXISTS(SELECT FROM app_controls d WHERE d.app_id=i.app_id AND d.disabled)
            AND ((c.channel='service' AND 'service:'||c.service_subject=$1 AND c.client=$5)
              OR (c.channel='app' AND c.client=$5 AND {can_use})
              OR (c.channel='native' AND a.app_instance_id::text=$5 AND c.client=i.release_id::text AND {can_use}
                  AND EXISTS(SELECT FROM installation_permissions ap WHERE ap.installation_id=i.id
                  AND ap.release_id=i.release_id AND ap.permissions ? 'platform:files:write'))
              OR (c.channel IN ('agent','local') AND c.client=$5 AND {can_use}
               AND EXISTS(SELECT FROM business_user_links l WHERE l.id=$4 AND l.user_id=$1 AND l.connection_id=c.id
                   AND l.revoked_at IS NULL AND 'attach'=ANY(l.operations)
                   AND (l.cli_session IS NULL OR EXISTS(SELECT FROM cli_sessions s WHERE s.id=l.cli_session AND s.user_id=$1
                       AND s.revoked_at IS NULL AND s.expires_at>now() AND s.delegation_id IS NULL)))))
            FOR SHARE OF c,i",can_use=grants::use_sql("$1")))
            .bind(self.actor()).bind(self.connection()).bind(self.release()).bind(self.g.link).bind(&self.s.client).fetch_optional(conn).await?;
        guard.map(|_| ()).ok_or_else(denied)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct FileQuery {
    record_id: Uuid,
    name: String,
}
pub(super) async fn upload(
    S(state): S<State>,
    Extension(s): Extension<Subject>,
    Path(connection): Path<Uuid>,
    Query(q): Query<FileQuery>,
    req: Request,
) -> ApiResult<Json<Value>> {
    let g = grants::for_operation(&state.pool, &s, connection, "attach").await?;
    let (parts, body) = req.into_parts();
    let h = &parts.headers;
    let size = api::header(h, "content-length")?
        .parse::<u64>()
        .map_err(|_| ApiError::bad("invalid_size"))?;
    if s.channel() == Channel::App && size > 8 * 1024 * 1024 {
        return Err(ApiError::bad("business_upload_too_large"));
    }
    let sha256 = api::header(h, "x-content-sha256")?.to_owned();
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(ApiError::bad("invalid_file_hash"));
    }
    let mut value = ReserveFile {
        request_id: api::header(h, "idempotency-key")?
            .parse()
            .map_err(|_| ApiError::bad("invalid_request_id"))?,
        size,
        name: q.name,
        mime: "application/octet-stream".into(),
        transfer: if size > crate::storage::MAX_FILE_BYTES {
            FileTransfer::Parts
        } else {
            FileTransfer::Single
        },
    };
    validate_reservation(&mut value)?;
    let revision = api::revision(h)?;
    let input = json!({"id":q.record_id,"revision":revision,"requestId":Uuid::new_v4(),"fileId":Uuid::new_v4()});
    g.validate("attach", &input)?;
    let audit = dispatch::begin(&state.pool, &s, &g, "upload").await?;
    let result = async {
        // Check record visibility and revision before accepting bytes.
        dispatch::provider(&state, &s, &g, "attach", Mode::Prepare, &input, None).await?;
        let permit = Upload {
            s: &s,
            g: &g,
            value,
            sha256,
            record: q.record_id,
            revision,
        };
        let result = crate::storage::upload_business(&state, &permit, body).await?;
        dispatch::recheck(&state.pool, &s, &g, "attach").await?;
        Ok(Json(result))
    }
    .await;
    dispatch::finish(&state.pool, audit, result).await
}

pub(super) async fn asset(
    pool: &PgPool,
    s: &Subject,
    g: &Grant,
    input: &Value,
    mode: Mode,
) -> ApiResult<Value> {
    let request = id(&input["requestId"])?;
    // Reserve the upload for this change before starting the provider
    // transaction: nothing reclaims it until the app has answered. If its
    // response is lost, status, replay or `settle` reconciles the attachment.
    let metadata=sqlx::query_scalar::<_,Value>("UPDATE app_files SET
            business_change=CASE WHEN $10 THEN $9 ELSE business_change END,
            updated_at=CASE WHEN $10 THEN clock_timestamp() ELSE updated_at END
        WHERE id=$1 AND installation_id=$2 AND business_actor=$3 AND business_connection=$4
          AND business_release=$5 AND business_record=$6 AND business_revision=$7 AND business_caller=$8
          AND (business_change IS NULL OR business_change=$9) AND sha256 IS NOT NULL AND corrupt_at IS NULL
          AND (status='attached' OR (status='pending' AND (expires_at>now() OR business_change=$9)))
        RETURNING jsonb_build_object('name',name,'size',size,'sha256',sha256)")
        .bind(id(&input["fileId"])?).bind(g.installation).bind(&s.actor).bind(g.id).bind(g.release)
        .bind(id(&input["id"])?).bind(input["revision"].as_i64()).bind(binding(s,g)).bind(request)
        .bind(matches!(mode,Mode::Commit(_))).fetch_optional(pool).await?.ok_or_else(denied)?;
    Ok(metadata)
}
pub(super) async fn confirm(pool: &PgPool, s: &Subject, g: &Grant, input: &Value) -> ApiResult<()> {
    let request = id(&input["requestId"])?;
    let result=sqlx::query("UPDATE app_files SET status='attached',expires_at=NULL,attach_request_id=$1,
        reference='business/'||business_resource||'/'||business_record::text,updated_at=clock_timestamp()
        WHERE id=$2 AND installation_id=$3 AND business_actor=$4 AND business_connection=$5 AND business_change=$1
        AND business_record=$6 AND status IN ('pending','attached')")
        .bind(request).bind(id(&input["fileId"])?).bind(g.installation).bind(&s.actor).bind(g.id)
        .bind(id(&input["id"])?).execute(pool).await?;
    if result.rows_affected() != 1 {
        return Err(unavailable());
    }
    Ok(())
}

/// The app answered that this change can never be made. Give the upload back
/// at once: it expires as reserved, or now if its record has moved on. Any
/// other failure can hide an earlier attachment and waits for `settle`.
pub(super) async fn refused(
    pool: &PgPool,
    g: &Grant,
    input: &Value,
    error: &ApiError,
) -> ApiResult<()> {
    let outdated = error.status == StatusCode::PRECONDITION_FAILED;
    if !outdated && !matches!(error.status, StatusCode::BAD_REQUEST | StatusCode::CONFLICT) {
        return Ok(());
    }
    sqlx::query(
        "UPDATE app_files SET business_change=NULL,updated_at=clock_timestamp(),
        expires_at=CASE WHEN $4 THEN clock_timestamp() ELSE expires_at END
        WHERE id=$1 AND installation_id=$2 AND business_change=$3 AND status='pending'",
    )
    .bind(id(&input["fileId"])?)
    .bind(g.installation)
    .bind(id(&input["requestId"])?)
    .bind(outdated)
    .execute(pool)
    .await?;
    Ok(())
}

/// Commits without a usable answer leave their uploads reserved. Ask the app
/// itself, long after such a commit can still be running, whether it has the
/// file. Without an answer the bytes stay.
pub(crate) async fn settle(pool: &PgPool) -> anyhow::Result<()> {
    let waiting: Vec<(Uuid, Uuid, Vec<Uuid>)> = sqlx::query_as(
        "SELECT i.id,i.release_id,f.ids FROM installations i CROSS JOIN LATERAL (
            SELECT array_agg(id) AS ids FROM (SELECT id FROM app_files WHERE installation_id=i.id
                AND status='pending' AND business_change IS NOT NULL AND updated_at<now()-interval '15 minutes'
                ORDER BY updated_at LIMIT 50) oldest) f
        WHERE i.runtime_status='running' AND i.desired_state='running' AND f.ids IS NOT NULL")
        .fetch_all(pool).await?;
    for (installation, release, ids) in waiting {
        let answer = transport::send(pool,"platform:files",installation,release,json!({
            "connection":"files","mode":"files.attached","resource":"","operation":"","fields":[],"external":false,
            "input":{"fileIds":ids}})).await;
        let Some(attached) = answer
            .ok()
            .and_then(|v| serde_json::from_value::<Vec<Uuid>>(v["fileIds"].clone()).ok())
        else {
            tracing::warn!(event="business_upload_unsettled",%installation);
            continue;
        };
        // A repeated commit in the meantime starts the wait again.
        sqlx::query("UPDATE app_files SET status=CASE WHEN id=ANY($2) THEN 'attached' ELSE status END,
            expires_at=CASE WHEN id=ANY($2) THEN NULL ELSE expires_at END,
            attach_request_id=CASE WHEN id=ANY($2) THEN business_change END,
            reference=CASE WHEN id=ANY($2) THEN 'business/'||business_resource||'/'||business_record::text END,
            business_change=CASE WHEN id=ANY($2) THEN business_change END,updated_at=clock_timestamp()
            WHERE id=ANY($1) AND status='pending' AND business_change IS NOT NULL AND updated_at<now()-interval '15 minutes'")
            .bind(&ids).bind(attached).execute(pool).await?;
    }
    Ok(())
}

fn browser_context(s: &Subject) -> Option<Value> {
    let data = match &s.authority {
        Authority::Service { .. } => return None,
        Authority::Local(session) => json!({"session":session}),
        Authority::Agent { auth_time, sso, .. } => json!({"authTime":auth_time,"sso":sso}),
        Authority::App { proof, alias, .. } => {
            json!({"alias":alias,"frame":proof.context.origin.as_ref()?.digest,
            "installation":proof.context.installation_id,"release":proof.context.release_id})
        }
        Authority::Preview {
            session,
            app,
            import,
            native,
            ..
        } => json!({"preview":session,"app":app,"import":import,"native":native}),
    };
    Some(json!({"channel":s.channel(),"client":s.client,"data":data}))
}

pub(super) async fn issue(
    state: &State,
    s: &Subject,
    g: &Grant,
    input: &Value,
    value: &Value,
) -> ApiResult<Value> {
    let file = id(&value["fileId"])?;
    let record = id(&input["id"])?;
    let context = browser_context(s);
    let row=sqlx::query("INSERT INTO business_downloads(connection_id,link_id,actor,caller,release_id,record_id,version,file_id,browser_context)
       SELECT $1,$2,$3,$4,$5,$6,$7,f.id,$9 FROM app_files f WHERE f.id=$8 AND f.installation_id=$10 AND f.status='attached'
       AND f.business_resource=$11 AND f.business_record=$6 AND f.corrupt_at IS NULL
       RETURNING ticket,expires_at")
        .bind(g.id).bind(g.link).bind(&s.actor).bind(binding(s,g)).bind(g.release).bind(record)
        .bind(input["version"].as_i64()).bind(file).bind(&context).bind(g.installation).bind(&g.key)
        .fetch_optional(&state.pool).await?.ok_or_else(denied)?;
    let ticket: Uuid = row.get("ticket");
    let path = format!("/api/v1/business/files/{ticket}");
    let portal = if g.env == "dev" {
        &state.auth.dev_portal_origin
    } else {
        &state.auth.origin
    };
    let link = if context.is_some() {
        // A direct cookie request from an app frame or an external agent
        // is rejected by the portal. Open a first-party page, then recheck
        // the ticket from that same origin. Keep it out of referrers.
        format!("{portal}/business/download#{ticket}")
    } else {
        format!("{}{path}", state.auth.origin)
    };
    Ok(
        json!({"url":link,"authenticatedPath":path,"expiresAt":row.get::<chrono::DateTime<chrono::Utc>,_>("expires_at"),
        "version":input["version"],"requiresAuthentication":true}),
    )
}

pub(super) async fn download(
    S(state): S<State>,
    Extension(s): Extension<Subject>,
    Path(ticket): Path<Uuid>,
    h: HeaderMap,
) -> ApiResult<Response> {
    redeem(&state, &s, ticket, &h).await
}
fn text<'a>(v: &'a Value, key: &str) -> ApiResult<&'a str> {
    v[key].as_str().ok_or_else(denied)
}
pub(super) async fn browser_download(
    S(state): S<State>,
    Extension(mut p): Extension<Principal>,
    Path(ticket): Path<Uuid>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let (env, ctx, ttl): (String, Value, i32) = sqlx::query_as(
        "SELECT c.environment,d.browser_context,ceil(extract(epoch FROM d.expires_at-now()))::int FROM business_downloads d
        JOIN business_connections c ON c.id=d.connection_id WHERE ticket=$1 AND actor=$2
        AND d.expires_at>now() AND d.browser_context IS NOT NULL",
    )
    .bind(ticket)
    .bind(&p.id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(denied)?;
    if !p.direct_portal(&env) {
        return Err(denied());
    }
    let actor = p.id.clone();
    let client = text(&ctx, "client")?.to_owned();
    let data = &ctx["data"];
    let authority = match text(&ctx, "channel")? {
        "agent" => Authority::Agent {
            auth_time: data["authTime"].as_i64().ok_or_else(denied)?,
            sso: text(data, "sso")?.into(),
            write: false,
            files: true,
        },
        "local" => Authority::Local(id(&data["session"])?),
        "app" if data.get("preview").is_some() => {
            let session = id(&data["preview"])?;
            p.preview_login = Some(session);
            Authority::Preview {
                session,
                app: text(data, "app")?.into(),
                native: data["native"] == true,
                import: Box::new(serde_json::from_value(data["import"].clone())?),
                state: state.clone(),
                p: Box::new(p),
            }
        }
        "app" => {
            let installation = id(&data["installation"])?;
            let release = id(&data["release"])?;
            let context = crate::app_calls::Context {
                installation_id: installation,
                release_id: release,
                environment: env.clone(),
                callers: vec![],
                permissions_used: vec![],
                effective_permissions: vec![],
                expires_at: chrono::Utc::now() + chrono::Duration::seconds(30),
                origin: Some(crate::app_calls::Origin {
                    kind: "frame".into(),
                    digest: text(data, "frame")?.to_owned(),
                }),
            };
            let proof = Box::new(application::Proof {
                principal: p,
                context,
                development_login: state.auth.development_login,
            });
            Authority::App {
                installation,
                release,
                env,
                alias: text(data, "alias")?.into(),
                proof,
            }
        }
        _ => return Err(denied()),
    };
    let mut response = redeem(
        &state,
        &Subject {
            actor,
            client,
            authority,
        },
        ticket,
        &h,
    )
    .await?;
    response
        .headers_mut()
        .insert("x-miy-link-ttl", ttl.to_string().parse().unwrap());
    Ok(response)
}
async fn redeem(state: &State, s: &Subject, ticket: Uuid, h: &HeaderMap) -> ApiResult<Response> {
    let row=sqlx::query("SELECT connection_id,link_id,release_id,caller,record_id,version,file_id FROM business_downloads
        WHERE ticket=$1 AND actor=$2 AND expires_at>clock_timestamp()")
        .bind(ticket).bind(&s.actor).fetch_optional(&state.pool).await?.ok_or_else(denied)?;
    let g = grants::for_operation(&state.pool, s, row.get("connection_id"), "download").await?;
    let record: Uuid = row.get("record_id");
    let file: Uuid = row.get("file_id");
    if row.get::<Option<Uuid>, _>("link_id") != g.link
        || row.get::<Uuid, _>("release_id") != g.release
        || row.get::<&str, _>("caller") != binding(s, &g)
    {
        return Err(denied());
    }
    let audit = dispatch::begin(&state.pool, s, &g, "download.bytes").await?;
    let result=async{
        let input=json!({"id":record,"version":row.get::<i64,_>("version")});
        g.validate("download",&input)?;
        let value=dispatch::provider(state,s,&g,"download",Mode::Read,&input,None).await?;
        if id(&value["fileId"])?!=file{return Err(denied());}
        let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM app_files WHERE installation_id=$1 AND id=$2
            AND business_resource=$3 AND business_record=$4 AND status='attached' AND corrupt_at IS NULL)")
            .bind(g.installation).bind(file).bind(&g.key).bind(record).fetch_one(&state.pool).await?;
        if !valid{return Err(denied());}
        crate::storage::inspection_download(state,g.installation,file,h).await
    }.await;
    dispatch::finish(&state.pool, audit, result).await
}
