//! Same-origin browser gateway. Only this process assigns the MIY subject to a request.
mod hosted;

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post, put},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};
use uuid::Uuid;

#[derive(Deserialize)]
struct Config {
    origin: String,
    issuer: String,
    client_id: String,
    allowlist: PathBuf,
    local_owner: String,
    state: PathBuf,
    runtime_socket: PathBuf,
    listen: std::net::SocketAddr,
}
struct App {
    cfg: Config,
    db: SqlitePool,
    client: reqwest::Client,
    enrollment: tokio::sync::Mutex<()>,
}
type Shared = Arc<App>;
type ErrCode = (StatusCode, &'static str);
fn denied() -> ErrCode {
    (StatusCode::FORBIDDEN, "access_denied")
}
fn ended() -> ErrCode {
    (StatusCode::UNAUTHORIZED, "sign_in_ended")
}
fn internal<E>(_: E) -> ErrCode {
    (StatusCode::SERVICE_UNAVAILABLE, "service_unavailable")
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn random() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
fn hash(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut matches = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|s| s.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|s| s.trim().split_once('='))
        .filter(|(n, _)| *n == name);
    let (_, v) = matches.next()?;
    (v.len() == 64 && matches.next().is_none()).then_some(v)
}
fn set_cookie(r: &mut Response, name: &str, value: &str, seconds: i64) {
    r.headers_mut().append(
        header::SET_COOKIE,
        HeaderValue::from_str(&format!(
            "{name}={value}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age={seconds}"
        ))
        .expect("cookie"),
    );
}
async fn allowed(s: &App, subject: &str) -> Result<bool, ErrCode> {
    let b = tokio::fs::read(&s.cfg.allowlist).await.map_err(internal)?;
    let ids: BTreeSet<String> = serde_json::from_slice(&b).map_err(internal)?;
    Ok(ids.contains(subject)
        || (ids.contains(&s.cfg.local_owner) && demo_names(s).await?.contains_key(subject)))
}
async fn launcher_allowed(
    State(s): State<Shared>,
    Path(id): Path<String>,
) -> Result<StatusCode, ErrCode> {
    if allowed(&s, &id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(denied())
    }
}
fn proof(browser: &str) -> String {
    hash(&format!("codex-status/{browser}"))
}
fn control_url(s: &App, endpoint: &str) -> Result<url::Url, ErrCode> {
    url::Url::parse(&s.cfg.issuer)
        .map_err(internal)?
        .join(&format!("/auth/codex/{endpoint}"))
        .map_err(internal)
}

async fn live(s: &App, browser: &str, id: &str, activity: bool) -> Result<(), ErrCode> {
    let result = s
        .client
        .post(control_url(s, "check")?)
        .json(&json!({"proof":proof(browser),"subject":id,"activity":activity}))
        .send()
        .await
        .map_err(internal)?;
    match result.status() {
        StatusCode::NO_CONTENT => Ok(()),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            sqlx::query("DELETE FROM sessions WHERE token=?")
                .bind(browser)
                .execute(&s.db)
                .await
                .map_err(internal)?;
            Err((StatusCode::UNAUTHORIZED, "login_required"))
        }
        _ => Err(internal(())),
    }
}
async fn sponsors(s: &App, browser: &str) -> Result<(), ErrCode> {
    let sponsor:Option<(String,String)>=sqlx::query_as("SELECT s.token,s.subject FROM demos d JOIN sessions s ON s.token=d.sponsor WHERE d.browser=? AND s.expires>?")
        .bind(browser).bind(now()).fetch_optional(&s.db).await.map_err(internal)?;
    if let Some((token, owner)) = sponsor {
        if !allowed(s, &owner).await? {
            return Err(denied());
        }
        live(s, &token, &owner, false).await?;
    }
    Ok(())
}

async fn activity(State(s): State<Shared>, h: HeaderMap) -> Result<StatusCode, ErrCode> {
    same_origin(&s, &h)?;
    let owner = subject(&s, &h).await?;
    live(
        &s,
        &hash(cookie(&h, "__Host-miycodex").ok_or_else(denied)?),
        &owner,
        true,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn subject(s: &App, h: &HeaderMap) -> Result<String, ErrCode> {
    let token = cookie(h, "__Host-miycodex").ok_or((StatusCode::UNAUTHORIZED, "login_required"))?;
    let id: String = sqlx::query_scalar("SELECT subject FROM sessions WHERE token=? AND expires>?")
        .bind(hash(token))
        .bind(now())
        .fetch_optional(&s.db)
        .await
        .map_err(internal)?
        .ok_or((StatusCode::UNAUTHORIZED, "login_required"))?;
    if !allowed(s, &id).await? {
        return Err(denied());
    }
    let browser = hash(token);
    live(s, &browser, &id, false).await?;
    if id != s.cfg.local_owner {
        sponsors(s, &browser).await?;
    }
    Ok(id)
}
const SESSION_TTL: i64 = 8 * 60 * 60;
const SIGNED_OUT: &str = "__Host-codex-signed-out";

// A silent check in a new tab must not replace an interactive login or a
// concurrent check. The opaque state is verified against the browser in flows.
fn flow_cookie(state: &str) -> String {
    if state.starts_with("sso.") {
        format!("__Host-codexflow-{}", hash(state))
    } else {
        "__Host-codexflow".into()
    }
}

#[derive(Deserialize)]
struct LoginOptions {
    prompt: Option<String>,
}

async fn login(
    State(s): State<Shared>,
    h: HeaderMap,
    Query(options): Query<LoginOptions>,
) -> Result<Response, ErrCode> {
    let checking = match options.prompt.as_deref() {
        None => false,
        Some("none") => true,
        Some(_) => return Err((StatusCode::BAD_REQUEST, "invalid_prompt")),
    };
    if checking && cookie(&h, SIGNED_OUT).is_some() {
        return Ok(Redirect::to("/?login=signed-out").into_response());
    }
    let browser = random();
    let state = if checking {
        format!("sso.{}", random())
    } else {
        random()
    };
    let verifier = random();
    sqlx::query("DELETE FROM flows WHERE expires<=?")
        .bind(now())
        .execute(&s.db)
        .await
        .map_err(internal)?;
    sqlx::query("INSERT INTO flows VALUES(?,?,?,?)")
        .bind(hash(&browser))
        .bind(&state)
        .bind(&verifier)
        .bind(now() + 300)
        .execute(&s.db)
        .await
        .map_err(internal)?;
    let mut url = url::Url::parse(&format!("{}/protocol/openid-connect/auth", s.cfg.issuer))
        .map_err(internal)?;
    url.query_pairs_mut()
        .append_pair("client_id", &s.cfg.client_id)
        .append_pair("redirect_uri", &format!("{}/auth/callback", s.cfg.origin))
        .append_pair("response_type", "code")
        .append_pair("scope", "openid")
        .append_pair("state", &state)
        .append_pair("nonce", &hash(&verifier))
        .append_pair("code_challenge_method", "S256")
        .append_pair(
            "code_challenge",
            &URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
        );
    if checking {
        url.query_pairs_mut().append_pair("prompt", "none");
    }
    let mut r = Redirect::to(url.as_str()).into_response();
    set_cookie(&mut r, &flow_cookie(&state), &browser, 300);
    Ok(r)
}
#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: String,
    error: Option<String>,
}
async fn callback(
    State(s): State<Shared>,
    h: HeaderMap,
    Query(q): Query<Callback>,
) -> Result<Response, ErrCode> {
    let checking = q.state.starts_with("sso.");
    let cookie_name = flow_cookie(&q.state);
    let browser = cookie(&h, &cookie_name).ok_or_else(denied)?;
    let verifier: String = sqlx::query_scalar(
        "DELETE FROM flows WHERE browser=? AND state=? AND expires>? RETURNING verifier",
    )
    .bind(hash(browser))
    .bind(q.state)
    .bind(now())
    .fetch_optional(&s.db)
    .await
    .map_err(internal)?
    .ok_or_else(denied)?;
    // A cancelled check is a normal anonymous landing only after consuming
    // this browser's exact one-time flow. Never retry from the callback.
    let mut r = match (q.code, q.error.as_deref()) {
        _ if checking && cookie(&h, SIGNED_OUT).is_some() => {
            Redirect::to("/?login=signed-out").into_response()
        }
        (
            None,
            Some(
                "login_required"
                | "interaction_required"
                | "account_selection_required"
                | "consent_required",
            ),
        ) if checking => Redirect::to("/?login=checked").into_response(),
        (Some(code), None) if !code.is_empty() => match exchange(&s, &code, &verifier).await {
            Ok(session) => {
                let mut r = Redirect::to("/?login=checked").into_response();
                set_cookie(&mut r, "__Host-miycodex", &session, SESSION_TTL);
                if !checking {
                    set_cookie(&mut r, SIGNED_OUT, "", 0);
                }
                r
            }
            // Only after the provider has confirmed it, so this cannot go in circles.
            Err(error) if error == ended() => Redirect::to(if checking {
                "/?login=checked"
            } else {
                "/auth/login"
            })
            .into_response(),
            Err((StatusCode::FORBIDDEN, _)) if checking => {
                Redirect::to("/?login=denied").into_response()
            }
            Err(_) if checking => Redirect::to("/?login=failed").into_response(),
            Err(error) => return Err(error),
        },
        _ if checking => Redirect::to("/?login=failed").into_response(),
        _ => return Err(denied()),
    };
    set_cookie(&mut r, &cookie_name, "", 0);
    Ok(r)
}

async fn exchange(s: &App, code: &str, verifier: &str) -> Result<String, ErrCode> {
    let base = format!("{}/protocol/openid-connect", s.cfg.issuer);
    let token: Value = s
        .client
        .post(format!("{base}/token"))
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &s.cfg.client_id),
            ("redirect_uri", &format!("{}/auth/callback", s.cfg.origin)),
            ("code", code),
            ("code_verifier", verifier),
        ])
        .send()
        .await
        .map_err(internal)?
        .error_for_status()
        .map_err(|_| denied())?
        .json()
        .await
        .map_err(internal)?;
    let session = random();
    // The issuer is hosted on the trusted Core management origin. Only Core
    // verifies the ID token and binds its sid, nonce and subject to the gateway.
    let bound = s
        .client
        .post(control_url(s, "bind")?)
        .json(
            &json!({"token":token["id_token"].as_str().ok_or_else(denied)?,
            "nonce":hash(verifier), "proof":proof(&hash(&session))}),
        )
        .send()
        .await
        .map_err(internal)?;
    if bound.status() == StatusCode::UNAUTHORIZED {
        let answer: Value = bound.json().await.unwrap_or_default();
        let over = answer["error"]["code"] == "sso_session_ended";
        return Err(if over && end_sign_in(s, &token).await {
            ended()
        } else {
            denied()
        });
    }
    let user: Value = bound
        .error_for_status()
        .map_err(|_| denied())?
        .json()
        .await
        .map_err(internal)?;
    let id = user["subject"].as_str().ok_or_else(denied)?;
    if !allowed(s, id).await? {
        return Err(denied());
    }
    sqlx::query("DELETE FROM sessions WHERE expires<=?")
        .bind(now())
        .execute(&s.db)
        .await
        .map_err(internal)?;
    sqlx::query("INSERT INTO sessions VALUES(?,?,?)")
        .bind(hash(&session))
        .bind(id)
        .bind(now() + SESSION_TTL)
        .execute(&s.db)
        .await
        .map_err(internal)?;
    Ok(session)
}
/// Core has ended this sign-in, but the identity provider still offers it.
/// End it there as well, so that the person gets the sign-in form again.
async fn end_sign_in(s: &App, token: &Value) -> bool {
    let Some(refresh) = token["refresh_token"].as_str() else {
        return false;
    };
    s.client
        .post(format!("{}/protocol/openid-connect/logout", s.cfg.issuer))
        .form(&[
            ("client_id", s.cfg.client_id.as_str()),
            ("refresh_token", refresh),
        ])
        .send()
        .await
        .is_ok_and(|r| r.status() == StatusCode::NO_CONTENT)
}
fn same_origin(s: &App, h: &HeaderMap) -> Result<(), ErrCode> {
    if h.get(header::ORIGIN).and_then(|v| v.to_str().ok()) != Some(s.cfg.origin.as_str()) {
        return Err(denied());
    }
    Ok(())
}
async fn logout(State(s): State<Shared>, h: HeaderMap) -> Result<Response, ErrCode> {
    same_origin(&s, &h)?;
    if let Some(t) = cookie(&h, "__Host-miycodex") {
        sqlx::query("DELETE FROM sessions WHERE token=?")
            .bind(hash(t))
            .execute(&s.db)
            .await
            .map_err(internal)?;
    }
    let mut r = Json(json!({"ok":true})).into_response();
    set_cookie(&mut r, "__Host-miycodex", "", 0);
    // A local logout must survive a reload even if the MIY IdP is still
    // signed in. This marker can only suppress a check, never grant access.
    set_cookie(&mut r, SIGNED_OUT, &random(), SESSION_TTL);
    Ok(r)
}
// Only the gateway knows which authenticated browser a pairing belongs to.
const DEMO_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS demos(
    browser TEXT PRIMARY KEY REFERENCES sessions(token) ON DELETE CASCADE,
    code TEXT UNIQUE, deadline INTEGER NOT NULL,
    sponsor TEXT REFERENCES sessions(token) ON DELETE CASCADE)";
async fn demo_names(s: &App) -> Result<BTreeMap<String, String>, ErrCode> {
    let mut names = BTreeMap::new();
    for name in ["testadmin1", "testadmin2"] {
        match tokio::fs::read_to_string(demo_dir(s).join(name)).await {
            Ok(id) => {
                names.insert(
                    Uuid::parse_str(id.trim()).map_err(internal)?.to_string(),
                    name.to_string(),
                );
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(internal(e)),
        }
    }
    Ok(names)
}
fn demo_dir(s: &App) -> PathBuf {
    s.cfg.state.with_file_name("miy-codex-demo")
}
async fn demo_action(
    s: &App,
    owner: &str,
    browser: &str,
    action: &str,
    input: &Value,
) -> Result<Value, ErrCode> {
    if action == "demoEnroll" && owner == s.cfg.local_owner {
        let _lock = s.enrollment.lock().await;
        let names = demo_names(s).await?;
        let name = input["name"].as_str().unwrap_or("");
        let id = Uuid::parse_str(input["subject"].as_str().unwrap_or(""))
            .map_err(|_| (StatusCode::BAD_REQUEST, "MIY 사용자 UUID를 확인해 주세요."))?
            .to_string();
        if !["testadmin1", "testadmin2"].contains(&name) || id == owner {
            return Err(denied());
        }
        if names.get(&id).map(String::as_str) == Some(name) {
            return Ok(json!({"registered":true}));
        }
        if names.contains_key(&id) {
            return Err((StatusCode::CONFLICT, "이미 등록된 사용자입니다."));
        }
        // Publish the complete pin once. Concurrent registrations cannot replace it.
        let dir = demo_dir(s);
        let tmp = dir.join(random());
        tokio::fs::write(&tmp, &id).await.map_err(internal)?;
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o640))
            .await
            .map_err(internal)?;
        let linked = tokio::fs::hard_link(&tmp, dir.join(name)).await;
        let _ = tokio::fs::remove_file(&tmp).await;
        linked.map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                (
                    StatusCode::CONFLICT,
                    "이 이름에는 이미 MIY 계정이 등록되어 있습니다.",
                )
            } else {
                internal(e)
            }
        })?;
        return Ok(json!({"registered":true}));
    }
    if action == "demoEnd" {
        sqlx::query("DELETE FROM demos WHERE browser=? OR sponsor=?")
            .bind(browser)
            .bind(browser)
            .execute(&s.db)
            .await
            .map_err(internal)?;
        return Ok(json!({"ended":true}));
    }
    let names = demo_names(s).await?;
    if action == "demoRequest" && names.contains_key(owner) {
        let code = Uuid::new_v4().simple().to_string()[..16].to_uppercase();
        sqlx::query("INSERT INTO demos(browser,code,deadline) VALUES(?,?,?) ON CONFLICT(browser) DO UPDATE SET code=excluded.code,deadline=excluded.deadline,sponsor=NULL")
            .bind(browser).bind(hash(&code)).bind(now()+300).execute(&s.db).await.map_err(internal)?;
        return Ok(json!({"code":code}));
    }
    if action == "demoApprove" && owner == s.cfg.local_owner {
        let target = input["target"].as_str().ok_or_else(denied)?;
        let code = input["code"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        if !names.contains_key(target) || !allowed(s, target).await? {
            return Err(denied());
        }
        let r=sqlx::query("UPDATE demos SET sponsor=?,code=NULL WHERE code=? AND sponsor IS NULL AND deadline>? AND browser IN (SELECT token FROM sessions WHERE subject=? AND expires>?)")
            .bind(browser).bind(hash(&code)).bind(now()).bind(target).bind(now()).execute(&s.db).await.map_err(internal)?;
        if r.rows_affected() != 1 {
            return Err((StatusCode::CONFLICT, "코드 또는 대상 계정을 확인해 주세요."));
        }
        return Ok(json!({"active":true}));
    }
    Err(denied())
}
async fn api(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(action): Path<String>,
    Json(input): Json<Value>,
) -> Result<Response, ErrCode> {
    same_origin(&s, &h)?;
    let owner = subject(&s, &h).await?;
    let browser = hash(cookie(&h, "__Host-miycodex").ok_or_else(denied)?);
    if matches!(
        action.as_str(),
        "demoRequest" | "demoApprove" | "demoEnd" | "demoEnroll"
    ) {
        return Ok(Json(demo_action(&s, &owner, &browser, &action, &input).await?).into_response());
    }
    let mut sock = UnixStream::connect(&s.cfg.runtime_socket)
        .await
        .map_err(internal)?;
    let body =
        serde_json::to_vec(&json!({"owner":owner,"browser":browser,"action":action,"input":input}))
            .map_err(internal)?;
    sock.write_all(&body).await.map_err(internal)?;
    sock.shutdown().await.map_err(internal)?;
    let mut reply = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(145),
        sock.take(4 * 1024 * 1024).read_to_end(&mut reply),
    )
    .await
    .map_err(internal)?
    .map_err(internal)?;
    let r: Value = serde_json::from_slice(&reply).map_err(internal)?;
    subject(&s, &h).await?;
    let status =
        StatusCode::from_u16(r["status"].as_u64().unwrap_or(503) as u16).map_err(internal)?;
    if action == "previewOpen" && status.is_success() {
        return hosted::issue(&s, &browser, &r["body"]).await;
    }
    Ok((status, Json(r["body"].clone())).into_response())
}
#[derive(Deserialize)]
struct UploadName {
    name: String,
}

async fn upload(
    State(s): State<Shared>,
    h: HeaderMap,
    Path((room, id)): Path<(String, String)>,
    Query(query): Query<UploadName>,
    mut body: axum::body::Body,
) -> Result<Response, ErrCode> {
    use http_body_util::BodyExt;
    same_origin(&s, &h)?;
    let owner = subject(&s, &h).await?;
    let size: usize = h
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .ok_or((StatusCode::LENGTH_REQUIRED, "content_length_required"))?;
    if size > 50 * 1024 * 1024 {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, "file_too_large"));
    }
    let mut socket = UnixStream::connect(&s.cfg.runtime_socket)
        .await
        .map_err(internal)?;
    let mut meta = vec![b'R'];
    serde_json::to_writer(
        &mut meta,
        &json!({"owner":owner,"room":room.to_string(),
        "id":id.to_string(),"name":query.name,"size":size}),
    )
    .map_err(internal)?;
    meta.push(b'\n');
    socket.write_all(&meta).await.map_err(internal)?;
    // Authenticate workspace ownership before accepting a potentially large body.
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut admission = String::new();
    tokio::time::timeout(
        Duration::from_secs(10),
        BufReader::new(&mut socket).read_line(&mut admission),
    )
    .await
    .map_err(internal)?
    .map_err(internal)?;
    if admission != "OK\n" {
        let denied: Value = serde_json::from_str(&admission).map_err(internal)?;
        let status = StatusCode::from_u16(denied["status"].as_u64().unwrap_or(503) as u16)
            .map_err(internal)?;
        return Ok((status, Json(denied["body"].clone())).into_response());
    }
    let mut received = 0;
    while let Some(frame) = body.frame().await {
        if let Ok(bytes) = frame.map_err(internal)?.into_data() {
            received += bytes.len();
            if received > size {
                return Err((StatusCode::BAD_REQUEST, "invalid_size"));
            }
            socket.write_all(&bytes).await.map_err(internal)?;
        }
    }
    if received != size {
        return Err((StatusCode::BAD_REQUEST, "invalid_size"));
    }
    subject(&s, &h).await?;
    socket.write_all(b"!").await.map_err(internal)?;
    socket.shutdown().await.map_err(internal)?;
    let mut reply = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(30),
        socket.take(8192).read_to_end(&mut reply),
    )
    .await
    .map_err(internal)?
    .map_err(internal)?;
    let reply: Value = serde_json::from_slice(&reply).map_err(internal)?;
    let status =
        StatusCode::from_u16(reply["status"].as_u64().unwrap_or(503) as u16).map_err(internal)?;
    Ok((status, Json(reply["body"].clone())).into_response())
}
async fn save_file(
    state: State<Shared>,
    h: HeaderMap,
    body: Json<Value>,
) -> Result<Response, ErrCode> {
    api(state, h, Path("fileSave".into()), body).await
}

#[derive(Deserialize)]
struct FileQuery {
    path: String,
    version: Option<String>,
}

async fn download(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(room): Path<String>,
    Query(q): Query<FileQuery>,
) -> Result<Response, ErrCode> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let owner = subject(&s, &h).await?;
    let mut socket = UnixStream::connect(&s.cfg.runtime_socket)
        .await
        .map_err(internal)?;
    let request = json!({"download":true,"room":room.to_string(),"owner":owner,"path":q.path,"version":q.version});
    socket
        .write_all(&serde_json::to_vec(&request).map_err(internal)?)
        .await
        .map_err(internal)?;
    socket.shutdown().await.map_err(internal)?;
    let mut reader = BufReader::new(socket);
    let mut line = String::new();
    tokio::time::timeout(Duration::from_secs(10), reader.read_line(&mut line))
        .await
        .map_err(internal)?
        .map_err(internal)?;
    let meta: Value = serde_json::from_str(&line).map_err(internal)?;
    if let Some(code) = meta["status"].as_u64() {
        return Ok((
            StatusCode::from_u16(code as u16).map_err(internal)?,
            Json(meta["body"].clone()),
        )
            .into_response());
    }
    let size = meta["size"].as_u64().ok_or_else(|| internal("size"))?;
    subject(&s, &h).await?;
    let name = meta["name"]
        .as_str()
        .unwrap_or_else(|| q.path.rsplit('/').next().unwrap_or("download"));
    let encoded: String = url::form_urlencoded::byte_serialize(name.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    let stream = tokio_util::io::ReaderStream::new(reader.take(size));
    let mut r = Response::new(axum::body::Body::from_stream(stream));
    let headers = r.headers_mut();
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename*=UTF-8''{encoded}"))
            .map_err(internal)?,
    );
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(header::CONTENT_LENGTH, size.into());
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(r)
}

#[tokio::main]
async fn main() -> Result<()> {
    let cfg: Config = serde_json::from_slice(&std::fs::read(
        std::env::args_os().nth(1).context("config file required")?,
    )?)?;
    anyhow::ensure!(
        cfg.listen.ip().is_loopback()
            && cfg.origin.starts_with("https://")
            && cfg.issuer.starts_with("https://"),
        "invalid origins or listener"
    );
    let addr = cfg.listen;
    let db = SqlitePool::connect_with(
        SqliteConnectOptions::new()
            .filename(cfg.state.join("browser.db"))
            .foreign_keys(true)
            .create_if_missing(true),
    )
    .await?;
    sqlx::raw_sql("CREATE TABLE IF NOT EXISTS sessions(token TEXT PRIMARY KEY,subject TEXT NOT NULL,expires INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS flows(browser TEXT PRIMARY KEY,state TEXT,verifier TEXT,expires INTEGER);").execute(&db).await?;
    sqlx::query(DEMO_SCHEMA).execute(&db).await?;
    sqlx::raw_sql(hosted::SCHEMA).execute(&db).await?;
    let mut client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none());
    if let Some(path) = std::env::var_os("MIY_CODEX_ISSUER_CA") {
        client =
            client.add_root_certificate(reqwest::Certificate::from_pem(&std::fs::read(path)?)?);
    }
    let app = Arc::new(App {
        cfg,
        db,
        enrollment: Default::default(),
        client: client.build()?,
    });
    // A separate loopback listener, never mounted on the public browser router.
    // The portal asks about its authenticated subject; this grants no session.
    let launcher = match std::env::var("MIY_CODEX_LAUNCHER_PORT") {
        Ok(port) => {
            let listener = tokio::net::TcpListener::bind((
                std::net::Ipv4Addr::LOCALHOST,
                port.parse::<u16>()?,
            ))
            .await?;
            let routes = Router::new()
                .route("/allowed/{id}", get(launcher_allowed))
                .with_state(app.clone());
            Some((listener, routes))
        }
        Err(std::env::VarError::NotPresent) => None,
        Err(error) => return Err(error.into()),
    };
    let router = Router::new()
        .route("/auth/login", get(login))
        .route("/auth/callback", get(callback))
        .route("/auth/logout", post(logout))
        .route("/auth/activity", post(activity))
        .route("/auth/preview", get(hosted::confirm))
        .route("/api/{action}", post(api))
        .layer(DefaultBodyLimit::max(48 * 1024))
        .route(
            "/api/fileSave",
            post(save_file).layer(DefaultBodyLimit::max(3 * 1024 * 1024)),
        )
        .route("/api/references/{room}/{id}", put(upload))
        .route("/files/{room}", get(download))
        .layer(middleware::map_response(|mut r: Response| async move {
            r.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            r
        }))
        .layer(middleware::from_fn_with_state(
            app.clone(),
            hosted::dispatch,
        ))
        .with_state(app.clone());
    // Expire sponsor links even when their browser has no open tab.
    let watcher = app.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(10));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            if let Ok(rows) = sqlx::query_as::<_, (String, String)>(
                "SELECT token,subject FROM sessions WHERE expires>?
                AND token IN (SELECT browser FROM demos UNION SELECT sponsor FROM demos)",
            )
            .bind(now())
            .fetch_all(&watcher.db)
            .await
            {
                for (browser, id) in rows {
                    let _ = live(&watcher, &browser, &id, false).await;
                }
            }
        }
    });
    let web = axum::serve(tokio::net::TcpListener::bind(addr).await?, router);
    if let Some((listener, routes)) = launcher {
        tokio::try_join!(
            web.into_future(),
            axum::serve(listener, routes).into_future()
        )?;
    } else {
        web.await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    mod sso;

    pub(super) async fn mock_control() -> Result<String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        let router = Router::new().route(
            "/auth/codex/check",
            post(|| async { StatusCode::NO_CONTENT }),
        );
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        Ok(base)
    }
    async fn test_app(issuer: &str) -> Result<(Shared, PathBuf, String, String)> {
        let folder = std::env::temp_dir().join(format!("miy-codex-test-{}", Uuid::new_v4()));
        std::fs::create_dir(&folder)?;
        let allowlist = folder.join("allow.json");
        let alice = Uuid::new_v4().to_string();
        let bob = Uuid::new_v4().to_string();
        std::fs::write(&allowlist, serde_json::to_vec(&[&alice, &bob])?)?;
        let app = Arc::new(App {
            cfg: Config {
                origin: "https://codex.example".into(),
                issuer: issuer.into(),
                client_id: "test-client".into(),
                allowlist,
                local_owner: alice.clone(),
                state: folder.join("web"),
                runtime_socket: folder.join("unused"),
                listen: "127.0.0.1:0".parse()?,
            },
            db: SqlitePoolOptions::new()
                .max_connections(1)
                .connect("sqlite::memory:")
                .await?,
            client: reqwest::Client::new(),
            enrollment: Default::default(),
        });
        sqlx::raw_sql("CREATE TABLE sessions(token TEXT PRIMARY KEY, subject TEXT, expires INTEGER); CREATE TABLE flows(browser TEXT,state TEXT,verifier TEXT,expires INTEGER);").execute(&app.db).await?;
        sqlx::query(DEMO_SCHEMA).execute(&app.db).await?;
        Ok((app, folder, alice, bob))
    }

    #[tokio::test]
    async fn browser_cookie_allowlist_and_callback_state_are_independent() -> Result<()> {
        let (app, folder, alice, bob) = test_app(&mock_control().await?).await?;
        let mut headers = HeaderMap::new();
        for who in [&alice, &bob] {
            let token = random();
            sqlx::query("INSERT INTO sessions VALUES(?,?,?)")
                .bind(hash(&token))
                .bind(who)
                .bind(now() + 60)
                .execute(&app.db)
                .await?;
            headers.insert(header::COOKIE, format!("__Host-miycodex={token}").parse()?);
            assert_eq!(&subject(&app, &headers).await.unwrap(), who);
        }
        std::fs::write(&app.cfg.allowlist, serde_json::to_vec(&[&alice])?)?;
        assert_eq!(subject(&app, &headers).await.unwrap_err(), denied());
        headers.insert(header::ORIGIN, "https://another.example".parse()?);
        assert_eq!(same_origin(&app, &headers), Err(denied()));
        headers.insert(header::ORIGIN, "https://codex.example".parse()?);
        assert_eq!(same_origin(&app, &headers), Ok(()));
        let browser = random();
        let state = random();
        sqlx::query("INSERT INTO flows VALUES(?,?,?,?)")
            .bind(hash(&browser))
            .bind(&state)
            .bind(random())
            .bind(now() + 60)
            .execute(&app.db)
            .await?;
        headers.insert(
            header::COOKIE,
            format!("__Host-codexflow={browser}").parse()?,
        );
        for (returned, expected_rows) in [(random(), 1_i64), (state, 0)] {
            // A denial from the provider consumes only a matching browser and state.
            assert_eq!(
                callback(
                    State(app.clone()),
                    headers.clone(),
                    Query(Callback {
                        code: None,
                        error: None,
                        state: returned
                    })
                )
                .await
                .unwrap_err(),
                denied()
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM flows")
                    .fetch_one(&app.db)
                    .await?,
                expected_rows
            );
        }
        std::fs::create_dir(demo_dir(&app))?;
        let first = json!({"name":"testadmin1","subject":bob});
        let second = json!({"name":"testadmin2","subject":bob});
        let (a, b) = tokio::join!(
            demo_action(&app, &alice, "", "demoEnroll", &first),
            demo_action(&app, &alice, "", "demoEnroll", &second)
        );
        assert_ne!(a.is_ok(), b.is_ok());
        assert_eq!(demo_names(&app).await.unwrap().len(), 1);
        assert!(allowed(&app, &bob).await.unwrap());
        sqlx::query(DEMO_SCHEMA).execute(&app.db).await?;
        let viewer: String = sqlx::query_scalar("SELECT token FROM sessions WHERE subject=?")
            .bind(&bob)
            .fetch_one(&app.db)
            .await?;
        let sponsor: String = sqlx::query_scalar("SELECT token FROM sessions WHERE subject=?")
            .bind(&alice)
            .fetch_one(&app.db)
            .await?;
        let issued = demo_action(&app, &bob, &viewer, "demoRequest", &Value::Null)
            .await
            .unwrap();
        let grant = json!({"target":bob,"code":issued["code"]});
        assert_eq!(
            demo_action(&app, &bob, &viewer, "demoApprove", &grant)
                .await
                .unwrap_err(),
            denied()
        );
        demo_action(&app, &alice, &sponsor, "demoApprove", &grant)
            .await
            .unwrap();
        assert_eq!(
            demo_action(&app, &alice, &sponsor, "demoApprove", &grant)
                .await
                .unwrap_err()
                .0,
            StatusCode::CONFLICT
        );
        sqlx::query("DELETE FROM sessions WHERE token=?")
            .bind(sponsor)
            .execute(&app.db)
            .await?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM demos")
                .fetch_one(&app.db)
                .await?,
            0
        );
        std::fs::remove_dir_all(folder)?;
        Ok(())
    }
}
