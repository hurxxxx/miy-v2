use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Read,
    Prepare,
    Commit(Uuid),
    Status,
}
impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Read => "invoke",
            Self::Prepare => "prepare",
            Self::Commit(_) => "commit",
            Self::Status => "status",
        }
    }
}

pub(super) async fn begin(pool: &PgPool, s: &Subject, g: &Grant, op: &str) -> ApiResult<Uuid> {
    Ok(sqlx::query_scalar("INSERT INTO business_access(connection_id,installation_id,actor,channel,client,resource,operation)
        VALUES($1,$2,$3,$4,$5,$6,$7) RETURNING id")
        .bind(g.id).bind(g.installation).bind(&s.actor).bind(s.channel().name()).bind(&s.client)
        .bind(&g.key).bind(op).fetch_one(pool).await?)
}
pub(super) async fn finish<T>(pool: &PgPool, audit: Uuid, result: ApiResult<T>) -> ApiResult<T> {
    let outcome = match &result {
        Ok(_) => "succeeded",
        Err(e) if e.status.is_server_error() => "unconfirmed",
        Err(e) if e.status == StatusCode::FORBIDDEN || e.status == StatusCode::UNAUTHORIZED => {
            "denied"
        }
        Err(_) => "rejected",
    };
    sqlx::query("UPDATE business_access SET outcome=$2 WHERE id=$1")
        .bind(audit)
        .bind(outcome)
        .execute(pool)
        .await?;
    result
}
pub(super) async fn recheck(pool: &PgPool, s: &Subject, g: &Grant, op: &str) -> ApiResult<()> {
    let current = grants::for_operation(pool, s, g.id, op).await?;
    if current.release != g.release || current.link != g.link || !current.operations.contains(op) {
        return Err(denied());
    }
    Ok(())
}

pub(super) async fn invoke(
    state: &State,
    s: &Subject,
    connection: Uuid,
    op: &str,
    mode: Mode,
    input: Value,
) -> ApiResult<Value> {
    if !model::identifier(op) {
        return Err(ApiError::bad("invalid_business_operation"));
    }
    let g = grants::for_operation(&state.pool, s, connection, op).await?;
    let audit = begin(&state.pool, s, &g, &format!("{}.{op}", mode.name())).await?;
    let result = execute(state, s, &g, op, mode, input).await;
    finish(&state.pool, audit, result).await
}

/// Automatic application/REST writes use the identical preparation and
/// final checks. No retry with another request ID or a new revision.
pub(super) async fn direct(
    state: &State,
    s: &Subject,
    connection: Uuid,
    op: &str,
    input: Value,
) -> ApiResult<Value> {
    if !model::is_write(op) {
        return invoke(state, s, connection, op, Mode::Read, input).await;
    }
    let preview = invoke(state, s, connection, op, Mode::Prepare, input.clone()).await?;
    if preview["status"] == "succeeded" {
        return Ok(preview);
    }
    invoke(
        state,
        s,
        connection,
        op,
        Mode::Commit(id(&preview["changeId"])?),
        input,
    )
    .await
}

fn receipt_key(s: &Subject, g: &Grant) -> String {
    // One user's per-app idempotency namespace survives a consumer upgrade.
    // A prepared change, however, is also bound to the exact caller release.
    let caller = match s.authority {
        grants::Authority::App { installation, .. } => installation.to_string(),
        _ => s.client.clone(),
    };
    format!("{}/{caller}", g.id)
}
pub(super) async fn provider(
    state: &State,
    s: &Subject,
    g: &Grant,
    op: &str,
    mode: Mode,
    input: &Value,
    asset: Option<&Value>,
) -> ApiResult<Value> {
    let command = json!({"resource":g.key,"operation":op,"mode":mode.name(),"connection":receipt_key(s,g),
        "fields":g.fields,"recordIds":g.records,"external":g.external,"input":input,"asset":asset});
    recheck(&state.pool, s, g, op).await?;
    let value = transport::send(&state.pool, &s.actor, g.installation, g.release, command).await?;
    let output = transport::project(g, op, mode.name(), input, value)?;
    recheck(&state.pool, s, g, op).await?;
    Ok(output)
}
async fn execute(
    state: &State,
    s: &Subject,
    g: &Grant,
    op: &str,
    mode: Mode,
    input: Value,
) -> ApiResult<Value> {
    g.validate(op, &input)?;
    if (mode == Mode::Read) == model::is_write(op) {
        return Err(ApiError::bad("wrong_business_effect"));
    }
    let pool = &state.pool;
    if mode == Mode::Read {
        let v = provider(state, s, g, op, mode, &input, None).await?;
        return if op == "download" {
            files::issue(state, s, g, &input, &v).await
        } else {
            Ok(v)
        };
    }
    let request = id(&input["requestId"])?;
    let caller = s.caller();
    let digest = hash(serde_json::to_vec(&json!([
        g.id, g.link, g.release, op, input
    ]))?);
    if let Mode::Commit(change) = mode {
        let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM business_changes
            WHERE id=$1 AND connection_id=$2 AND actor=$3 AND caller=$4 AND release_id=$5 AND operation=$6
                AND request_id=$7 AND input_hash=$8 AND expires_at>clock_timestamp())")
            .bind(change).bind(g.id).bind(&s.actor).bind(&caller).bind(g.release).bind(op).bind(request)
            .bind(&digest).fetch_one(pool).await?;
        if !valid {
            return Err(ApiError::conflict("prepare_change_again"));
        }
    }
    let asset = if op == "attach" && mode != Mode::Status {
        Some(files::asset(pool, s, g, &input, mode).await?)
    } else {
        None
    };
    let mut result = provider(state, s, g, op, mode, &input, asset.as_ref()).await?;
    if op == "attach" && result["status"] == "succeeded" {
        files::confirm(pool, s, g, &input).await?;
    }
    if mode == Mode::Prepare && result["status"] == "prepared" {
        // Duplicates share a short-lived receipt. Only an identical preview
        // can reuse it. The business app persists the real commit receipt.
        let change=sqlx::query("INSERT INTO business_changes(connection_id,actor,caller,release_id,operation,request_id,input_hash)
           VALUES($1,$2,$3,$4,$5,$6,$7)
           ON CONFLICT(connection_id,actor,caller,request_id) DO UPDATE SET
           id=CASE WHEN business_changes.expires_at<=now() THEN gen_random_uuid() ELSE business_changes.id END,
           expires_at=CASE WHEN business_changes.expires_at<=now() THEN excluded.expires_at ELSE business_changes.expires_at END
           WHERE business_changes.input_hash=excluded.input_hash RETURNING id,expires_at")
            .bind(g.id).bind(&s.actor).bind(caller).bind(g.release).bind(op).bind(request).bind(digest)
            .fetch_optional(pool).await?.ok_or_else(||ApiError::conflict("request_id_reused"))?;
        result["changeId"] = json!(change.get::<Uuid, _>("id"));
        result["expiresAt"] = json!(change.get::<chrono::DateTime<chrono::Utc>, _>("expires_at"));
        result["summary"] = json!({"app":g.name,"environment":g.env,"resource":g.key,"operation":op,
            "recordId":input["id"],"expectedRevision":input["revision"],
            "fields":input["values"].as_object().map(|v|v.keys().collect::<Vec<_>>()).unwrap_or_default()});
    }
    Ok(result)
}
