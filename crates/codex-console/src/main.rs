//! Same-origin browser gateway. Only this process assigns the MIY subject to a request.
use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};
use std::{
    collections::BTreeSet,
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
    state: PathBuf,
    runtime_socket: PathBuf,
    listen: std::net::SocketAddr,
}
struct App {
    cfg: Config,
    db: SqlitePool,
    client: reqwest::Client,
}
type Shared = Arc<App>;
type ErrCode = (StatusCode, &'static str);
fn denied() -> ErrCode {
    (StatusCode::FORBIDDEN, "access_denied")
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
    Ok(ids.contains(subject))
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
    Ok(id)
}
async fn login(State(s): State<Shared>) -> Result<Response, ErrCode> {
    let browser = random();
    let state = random();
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
        .append_pair("code_challenge_method", "S256")
        .append_pair(
            "code_challenge",
            &URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
        );
    let mut r = Redirect::to(url.as_str()).into_response();
    set_cookie(&mut r, "__Host-codexflow", &browser, 300);
    Ok(r)
}
#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: String,
}
async fn callback(
    State(s): State<Shared>,
    h: HeaderMap,
    Query(q): Query<Callback>,
) -> Result<Response, ErrCode> {
    let browser = cookie(&h, "__Host-codexflow").ok_or_else(denied)?;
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
    let code = q.code.ok_or_else(denied)?;
    let base = format!("{}/protocol/openid-connect", s.cfg.issuer);
    let token: Value = s
        .client
        .post(format!("{base}/token"))
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &s.cfg.client_id),
            ("redirect_uri", &format!("{}/auth/callback", s.cfg.origin)),
            ("code", &code),
            ("code_verifier", &verifier),
        ])
        .send()
        .await
        .map_err(internal)?
        .error_for_status()
        .map_err(|_| denied())?
        .json()
        .await
        .map_err(internal)?;
    let user: Value = s
        .client
        .get(format!("{base}/userinfo"))
        .bearer_auth(token["access_token"].as_str().ok_or_else(denied)?)
        .send()
        .await
        .map_err(internal)?
        .error_for_status()
        .map_err(|_| denied())?
        .json()
        .await
        .map_err(internal)?;
    let id = user["sub"].as_str().ok_or_else(denied)?;
    if !allowed(&s, id).await? {
        return Err(denied());
    }
    let session = random();
    sqlx::query("DELETE FROM sessions WHERE expires<=?")
        .bind(now())
        .execute(&s.db)
        .await
        .map_err(internal)?;
    sqlx::query("INSERT INTO sessions VALUES(?,?,?)")
        .bind(hash(&session))
        .bind(id)
        .bind(now() + 28800)
        .execute(&s.db)
        .await
        .map_err(internal)?;
    let mut r = Redirect::to("/").into_response();
    set_cookie(&mut r, "__Host-codexflow", "", 0);
    set_cookie(&mut r, "__Host-miycodex", &session, 28800);
    Ok(r)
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
    Ok(r)
}
async fn api(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(action): Path<String>,
    Json(input): Json<Value>,
) -> Result<Response, ErrCode> {
    same_origin(&s, &h)?;
    let owner = subject(&s, &h).await?;
    let mut sock = UnixStream::connect(&s.cfg.runtime_socket)
        .await
        .map_err(internal)?;
    let body = serde_json::to_vec(&json!({"owner":owner,"action":action,"input":input}))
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
    Ok((status, Json(r["body"].clone())).into_response())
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
            .create_if_missing(true),
    )
    .await?;
    sqlx::raw_sql("CREATE TABLE IF NOT EXISTS sessions(token TEXT PRIMARY KEY,subject TEXT NOT NULL,expires INTEGER NOT NULL); CREATE TABLE IF NOT EXISTS flows(browser TEXT PRIMARY KEY,state TEXT,verifier TEXT,expires INTEGER);").execute(&db).await?;
    let app = Arc::new(App {
        cfg,
        db,
        client: reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()?,
    });
    let router = Router::new()
        .route("/auth/login", get(login))
        .route("/auth/callback", get(callback))
        .route("/auth/logout", post(logout))
        .route("/api/{action}", post(api))
        .layer(DefaultBodyLimit::max(48 * 1024))
        .layer(middleware::map_response(|mut r: Response| async move {
            r.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            r
        }))
        .with_state(app);
    axum::serve(tokio::net::TcpListener::bind(addr).await?, router).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    #[tokio::test]
    async fn browser_cookie_allowlist_and_callback_state_are_independent() -> Result<()> {
        let folder = std::env::temp_dir().join(format!("miy-codex-test-{}", Uuid::new_v4()));
        std::fs::create_dir(&folder)?;
        let allowlist = folder.join("allow.json");
        let alice = Uuid::new_v4().to_string();
        let bob = Uuid::new_v4().to_string();
        std::fs::write(&allowlist, serde_json::to_vec(&[&alice, &bob])?)?;
        let app = Arc::new(App {
            cfg: Config {
                origin: "https://codex.example".into(),
                issuer: "https://id.example".into(),
                client_id: "test-client".into(),
                allowlist: allowlist.clone(),
                state: folder.clone(),
                runtime_socket: folder.join("unused"),
                listen: "127.0.0.1:0".parse()?,
            },
            db: SqlitePoolOptions::new()
                .max_connections(1)
                .connect("sqlite::memory:")
                .await?,
            client: reqwest::Client::new(),
        });
        sqlx::raw_sql("CREATE TABLE sessions(token TEXT, subject TEXT, expires INTEGER); CREATE TABLE flows(browser TEXT,state TEXT,verifier TEXT,expires INTEGER);").execute(&app.db).await?;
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
        std::fs::write(&allowlist, serde_json::to_vec(&[alice])?)?;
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
        std::fs::remove_dir_all(folder)?;
        Ok(())
    }
}
