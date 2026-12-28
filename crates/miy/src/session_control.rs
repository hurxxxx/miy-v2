//! Session revocation shared by the three surfaces and the separate Codex gateway.
//! A gateway proof identifies a revocable binding only. It can never log in to Core.
use crate::{
    State,
    auth::{BrowserPurpose, Principal},
    contract::hash,
    http::{ApiError, ApiResult},
};
use axum::{
    Extension, Form, Json,
    extract::State as S,
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

const CODEX: &str = "miy-codex-web";
const EVENT: &str = "http://schemas.openid.net/event/backchannel-logout";
/// The identity provider still holds a sign-in that was ended here. It opens
/// nothing any more, but the person can sign in again right away.
pub const SSO_ENDED: &str = "sso_session_ended";
pub const SIGN_OUT_PENDING: &str = "sign_out_pending";
fn valid(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 512 && !value.chars().any(char::is_control)
}
pub(crate) fn key(issuer: &str, id: &str) -> String {
    hash(format!("{issuer}\0{id}"))
}

pub async fn serialize(conn: &mut PgConnection) -> ApiResult<()> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(crate::advisory_lock::Lock::Sso as i64)
        .execute(conn)
        .await?;
    Ok(())
}

/// `auth_time` is when the person last proved who they are. The provider keeps
/// one session ID when they do so again, so only a sign-in from before the
/// sign-out (or one that does not say when it happened) stays refused.
pub async fn accept_login(
    conn: &mut PgConnection,
    issuer: &str,
    user: &str,
    sid: Option<&str>,
    iat: Option<i64>,
    auth_time: Option<i64>,
) -> ApiResult<Option<String>> {
    if !valid(user) || sid.is_some_and(|s| !valid(s)) {
        return Err(ApiError::unauthorized());
    }
    let sso = sid.map(|s| key(issuer, s));
    serialize(conn).await?;
    if let (Some(auth), Some(issued)) = (auth_time, iat)
        && auth > issued.saturating_add(30)
    {
        return Err(ApiError::unauthorized());
    }
    check_sign_in(conn, user, sso.as_deref(), auth_time).await?;
    Ok(sso)
}

/// Browser, gateway and agent must agree about the *original sign-in*. A
/// refreshed token has a newer iat, even if no one authenticated again.
pub(crate) async fn check_sign_in(
    db: impl sqlx::PgExecutor<'_>,
    user: &str,
    sso: Option<&str>,
    auth_time: Option<i64>,
) -> ApiResult<()> {
    // Do not let a future sign-in survive a local logout made right now.
    if auth_time.is_some_and(|t| t <= 0 || t > Utc::now().timestamp()) {
        return Err(ApiError::unauthorized());
    }
    let (blocked, ended): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT FROM identity_revocations WHERE user_id=$1),
            EXISTS(SELECT FROM users WHERE id=$1 AND browser_login_after>=to_timestamp($3))
            OR EXISTS(SELECT FROM sso_logout_events WHERE issued_at>=to_timestamp($3)
                AND ((sso_key=$2 AND (user_id IS NULL OR user_id=$1))
                    OR (sso_key IS NULL AND user_id=$1)))",
    )
    .bind(user)
    .bind(sso)
    .bind(auth_time.unwrap_or_default() as f64)
    .fetch_one(db)
    .await?;
    if blocked {
        return Err(ApiError {
            status: StatusCode::UNAUTHORIZED,
            code: SIGN_OUT_PENDING.into(),
        });
    }
    if ended {
        return Err(ApiError {
            status: StatusCode::UNAUTHORIZED,
            code: SSO_ENDED.into(),
        });
    }
    Ok(())
}

async fn apply_logout(
    conn: &mut PgConnection,
    event_key: &str,
    sso: Option<&str>,
    user: Option<&str>,
    iat: i64,
) -> ApiResult<()> {
    sqlx::query(
        "DELETE FROM sso_logout_events WHERE received_at<clock_timestamp()-interval '1 day'",
    )
    .execute(&mut *conn)
    .await?;
    let result = sqlx::query(
        "INSERT INTO sso_logout_events(event_key,sso_key,user_id,issued_at)
        VALUES($1,$2,$3,to_timestamp($4)) ON CONFLICT DO NOTHING",
    )
    .bind(event_key)
    .bind(sso)
    .bind(user)
    .bind(iat as f64)
    .execute(&mut *conn)
    .await?;
    if result.rows_affected() == 0 {
        return Ok(());
    }
    sqlx::query(
        "DELETE FROM sessions WHERE impersonator_user_id IS NULL
        AND ($1::text IS NULL OR sso_key=$1) AND ($2::text IS NULL OR user_id=$2)
        AND (verified_at IS NULL OR verified_at<to_timestamp($3)+interval '1 second')",
    )
    .bind(sso)
    .bind(user)
    .bind(iat as f64)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE codex_browser_sessions SET revoked_at=clock_timestamp() WHERE revoked_at IS NULL
        AND ($1::text IS NULL OR sso_key=$1) AND ($2::text IS NULL OR user_id=$2)
        AND (verified_at IS NULL OR verified_at<to_timestamp($3)+interval '1 second')",
    )
    .bind(sso)
    .bind(user)
    .bind(iat as f64)
    .execute(conn)
    .await?;
    Ok(())
}

/// Every sign-out here is its own event. Only a repeated notification from the
/// provider has no further effect.
pub async fn revoke_browser(conn: &mut PgConnection, sso: &str, user: &str) -> ApiResult<()> {
    apply_logout(
        conn,
        &hash(format!("browser:{}", crate::auth::random())),
        Some(sso),
        Some(user),
        Utc::now().timestamp(),
    )
    .await
}

#[derive(Deserialize)]
pub struct LogoutForm {
    logout_token: String,
}

fn logout_fields(data: &Value, now: i64) -> ApiResult<(&str, Option<&str>, Option<&str>, i64)> {
    let field = |k: &str| -> ApiResult<Option<&str>> {
        data.get(k)
            .map(|v| {
                v.as_str()
                    .filter(|s| valid(s))
                    .ok_or_else(ApiError::unauthorized)
            })
            .transpose()
    };
    let jti = field("jti")?.ok_or_else(ApiError::unauthorized)?;
    let sid = field("sid")?;
    let sub = field("sub")?;
    let iat = data["iat"].as_i64().ok_or_else(ApiError::unauthorized)?;
    if !(now - 300..=now + 30).contains(&iat)
        || data.get("nonce").is_some()
        || !data["events"][EVENT].is_object()
        || (sid.is_none() && sub.is_none())
    {
        return Err(ApiError::unauthorized());
    }
    Ok((jti, sid, sub, iat))
}

pub async fn backchannel(S(s): S<State>, Form(form): Form<LogoutForm>) -> ApiResult<StatusCode> {
    let data: Value = s
        .auth
        .signed(&form.logout_token, &["miy-web", CODEX])
        .await?;
    let (jti, sid, sub, iat) = logout_fields(&data, Utc::now().timestamp())?;
    let mut tx = s.pool.begin().await?;
    serialize(&mut tx).await?;
    apply_logout(
        &mut tx,
        &key(&s.auth.issuer, jti),
        sid.map(|id| key(&s.auth.issuer, id)).as_deref(),
        sub,
        iat,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::OK)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bind {
    token: String,
    nonce: String,
    proof: String,
}

fn proof_hash(proof: &str) -> ApiResult<String> {
    if proof.len() != 64 || !proof.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(ApiError::bad("invalid_proof"));
    }
    Ok(hash(proof))
}

pub async fn bind_codex(S(s): S<State>, Json(req): Json<Bind>) -> ApiResult<Json<Value>> {
    let proof = proof_hash(&req.proof)?;
    let claims: Value = s.auth.signed(&req.token, &[CODEX]).await?;
    let user = claims["sub"].as_str().ok_or_else(ApiError::unauthorized)?;
    let iat = claims["iat"].as_i64().ok_or_else(ApiError::unauthorized)?;
    if !valid(&req.nonce)
        || claims["nonce"] != req.nonce
        || !(Utc::now().timestamp() - 300..=Utc::now().timestamp() + 30).contains(&iat)
    {
        return Err(ApiError::unauthorized());
    }
    let verified = claims["auth_time"].as_i64();
    let mut tx = s.pool.begin().await?;
    let eligible: Option<bool>=sqlx::query_scalar("SELECT enabled AND (browser_login_after IS NULL OR browser_login_after<to_timestamp($2)) FROM users WHERE id=$1 FOR SHARE")
        .bind(user).bind(iat as f64).fetch_optional(&mut *tx).await?;
    if eligible != Some(true) || crate::accounts::reset_pending(&mut tx, user).await? {
        return Err(ApiError::forbidden());
    }
    let sso = accept_login(
        &mut tx,
        &s.auth.issuer,
        user,
        claims["sid"].as_str(),
        Some(iat),
        verified,
    )
    .await?
    .ok_or_else(ApiError::unauthorized)?;
    sqlx::query(
        "DELETE FROM codex_browser_sessions WHERE created_at<clock_timestamp()-interval '1 day'",
    )
    .execute(&mut *tx)
    .await?;
    if sqlx::query(
        "INSERT INTO codex_browser_sessions(proof_hash,token_hash,user_id,sso_key,verified_at)
            VALUES($1,$2,$3,$4,to_timestamp($5)) ON CONFLICT DO NOTHING",
    )
    .bind(proof)
    .bind(hash(req.token))
    .bind(user)
    .bind(sso)
    .bind(verified.map(|at| at as f64))
    .execute(&mut *tx)
    .await?
    .rows_affected()
        != 1
    {
        return Err(ApiError::unauthorized());
    }
    tx.commit().await?;
    Ok(Json(json!({"subject":user})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    proof: String,
    subject: String,
    #[serde(default)]
    activity: bool,
}

pub async fn check_codex(S(s): S<State>, Json(req): Json<Probe>) -> ApiResult<StatusCode> {
    let sql = "FROM codex_browser_sessions c JOIN users u ON u.id=c.user_id WHERE c.proof_hash=$1
        AND c.user_id=$2 AND u.enabled AND c.revoked_at IS NULL
        AND c.created_at>clock_timestamp()-interval '8 hours'
        AND c.last_input_at>clock_timestamp()-interval '15 minutes'
        AND NOT EXISTS(SELECT FROM password_resets r WHERE r.user_id=c.user_id)";
    let check = if req.activity {
        format!(
            "UPDATE codex_browser_sessions SET last_input_at=clock_timestamp() WHERE proof_hash IN (SELECT c.proof_hash {sql}) AND revoked_at IS NULL RETURNING true"
        )
    } else {
        format!("SELECT true {sql}")
    };
    if sqlx::query_scalar::<_, bool>(&check)
        .bind(proof_hash(&req.proof)?)
        .bind(req.subject)
        .fetch_optional(&s.pool)
        .await?
        .is_none()
    {
        return Err(ApiError::unauthorized());
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn activity(
    S(s): S<State>,
    Extension(p): Extension<Principal>,
    h: HeaderMap,
) -> ApiResult<StatusCode> {
    if !p.verified_browser() || p.browser_purpose != Some(BrowserPurpose::Console) {
        return Err(ApiError::forbidden());
    }
    if sqlx::query(
        "UPDATE sessions SET last_input_at=clock_timestamp() WHERE id_hash=$1 AND user_id=$2
        AND browser_purpose='console' AND last_input_at>clock_timestamp()-interval '15 minutes'",
    )
    .bind(s.auth.session_hash(&h, BrowserPurpose::Console))
    .bind(p.id)
    .execute(&s.pool)
    .await?
    .rows_affected()
        != 1
    {
        return Err(ApiError::unauthorized());
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn recent(s: &State, p: &Principal, h: &HeaderMap) -> ApiResult<()> {
    if !p.verified_browser() || p.browser_purpose != Some(BrowserPurpose::Console) {
        return Err(ApiError::forbidden());
    }
    let fresh:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM sessions WHERE user_id=$1 AND id_hash=$2
        AND impersonator_user_id IS NULL AND browser_purpose='console' AND verified_at BETWEEN now()-interval '10 minutes' AND now()+interval '30 seconds')")
        .bind(&p.id).bind(s.auth.session_hash(h,BrowserPurpose::Console)).fetch_one(&s.pool).await?;
    if !fresh {
        return Err(ApiError::forbidden_code("reauthentication_required"));
    }
    Ok(())
}

/// Call inside the grant transaction, after locking the administrator. A
/// refresh, another device's login or the session creation time cannot extend
/// the original console sign-in. Keep the session locked through commit.
pub async fn recent_cli(tx: &mut sqlx::PgConnection, p: &Principal) -> ApiResult<()> {
    let session = p.cli_session_id.ok_or_else(ApiError::forbidden)?;
    let fresh: Option<bool> = sqlx::query_scalar(
        "SELECT COALESCE(verified_at BETWEEN clock_timestamp()-interval '10 minutes'
                                     AND clock_timestamp()+interval '30 seconds', false)
         FROM cli_sessions WHERE id=$1 AND user_id=$2 AND delegation_id IS NULL
         AND revoked_at IS NULL AND expires_at>clock_timestamp() FOR SHARE",
    )
    .bind(session)
    .bind(&p.id)
    .fetch_optional(tx)
    .await?;
    match fresh {
        Some(true) => Ok(()),
        Some(false) => Err(ApiError::forbidden_code("cli_reauthentication_required")),
        None => Err(ApiError::forbidden()),
    }
}

pub async fn emergency(pool: &PgPool, user: &str) -> ApiResult<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE users SET browser_login_after=clock_timestamp() WHERE id=$1")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO identity_revocations(user_id) VALUES($1) ON CONFLICT(user_id) DO UPDATE SET requested_at=clock_timestamp(),retry_at=clock_timestamp()")
        .bind(user).execute(&mut *tx).await?;
    crate::audit::record(&mut tx, user, "user.revoke_all", "personal_sessions").await?;
    tx.commit().await?;
    Ok(())
}

pub async fn reconcile(state: &State) -> ApiResult<()> {
    let Some(identity) = &state.auth.accounts else {
        return Ok(());
    };
    let pending:Vec<(String,DateTime<Utc>)>=sqlx::query_as("UPDATE identity_revocations SET retry_at=clock_timestamp()+interval '60 seconds'
        WHERE user_id IN (SELECT user_id FROM identity_revocations WHERE retry_at<=clock_timestamp() ORDER BY retry_at LIMIT 4 FOR UPDATE SKIP LOCKED)
        RETURNING user_id,requested_at").fetch_all(&state.pool).await?;
    for (id, at) in pending {
        if identity.revoke_before_reactivation(&id).await.is_ok() {
            sqlx::query("DELETE FROM identity_revocations WHERE user_id=$1 AND requested_at=$2")
                .bind(&id)
                .bind(at)
                .execute(&state.pool)
                .await?;
        } else {
            tracing::warn!(event = "identity_revocation_retry");
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Exercise the same transaction used after verification of a signed
    // provider event, without depending on the provider's delivery timing.
    pub(crate) async fn notify(
        pool: &PgPool,
        event: &str,
        sso: Option<&str>,
        user: &str,
        issued_at: i64,
    ) -> ApiResult<()> {
        let mut tx = pool.begin().await?;
        serialize(&mut tx).await?;
        apply_logout(&mut tx, event, sso, Some(user), issued_at).await?;
        tx.commit().await?;
        Ok(())
    }

    #[test]
    fn logout_requires_fresh_event_and_specific_subject_or_browser() {
        let mut body = json!({"iat":1500,"jti":"once","sid":"first","events":{(EVENT):{}}});
        assert!(logout_fields(&body, 1500).is_ok());
        assert!(logout_fields(&body, 1801).is_err());
        assert!(logout_fields(&body, 1469).is_err());
        for (name, value) in [
            ("jti", json!("")),
            ("sid", Value::Null),
            ("events", json!({})),
            ("nonce", Value::Null),
        ] {
            let mut other = body.clone();
            other[name] = value;
            assert!(logout_fields(&other, 1500).is_err());
        }
        body.as_object_mut().unwrap().remove("sid");
        assert!(logout_fields(&body, 1500).is_err());
        body["sub"] = json!("person");
        assert!(logout_fields(&body, 1500).is_ok());
        assert_ne!(key("a", "id"), key("b", "id"));
    }
}
