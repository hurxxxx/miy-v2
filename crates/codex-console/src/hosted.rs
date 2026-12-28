//! Authorize a browser at both the console and the lease's dedicated HTTPS origin.
//! The runtime publishes a Unix socket only for a verified, owned, live dev session.
use super::*;
use axum::{
    body::Body,
    extract::Request,
    http::{HeaderName, Method, Uri, Version},
    middleware::Next,
};
use hyper_util::rt::TokioIo;
use tokio::time::timeout;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS preview_tickets(
    token TEXT PRIMARY KEY, browser TEXT NOT NULL REFERENCES sessions(token) ON DELETE CASCADE,
    lease TEXT NOT NULL, challenge TEXT, expires INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS preview_browsers(
    token TEXT PRIMARY KEY, browser TEXT NOT NULL REFERENCES sessions(token) ON DELETE CASCADE,
    lease TEXT NOT NULL
);";
const GATE: &str = "__Host-miy-preview-gate";
const FLOW: &str = "__Host-miy-preview-flow";
const NATIVE: &str = "__Host-miy_preview";

fn suffix(origin: &str) -> Option<&str> {
    let host = origin.strip_prefix("https://codex.")?;
    (!host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.')))
    .then_some(host)
}
fn origin(s: &App, lease: Uuid) -> Result<String, ErrCode> {
    let suffix = suffix(&s.cfg.origin).ok_or_else(denied)?;
    Ok(format!("https://preview-{}.{suffix}", lease.simple()))
}
fn lease_for_host(host: &str, suffix: &str) -> Option<Uuid> {
    let (prefix, domain) = host.split_once('.')?;
    let key = prefix.strip_prefix("preview-")?;
    let id = Uuid::parse_str(key).ok()?;
    (domain == suffix && id.simple().to_string() == key).then_some(id)
}
fn secret(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
}
pub(super) async fn issue(s: &App, browser: &str, value: &Value) -> Result<Response, ErrCode> {
    let lease = Uuid::parse_str(value["lease"].as_str().ok_or_else(denied)?).map_err(internal)?;
    let origin = origin(s, lease)?;
    if Some(origin.as_str()) != value["origin"].as_str() {
        return Err(denied());
    }
    let raw = random();
    let mut tx = s.db.begin().await.map_err(internal)?;
    sqlx::query("DELETE FROM preview_tickets WHERE expires<=?")
        .bind(now())
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    sqlx::query("INSERT INTO preview_tickets(token,browser,lease,expires) VALUES(?,?,?,?)")
        .bind(hash(&raw))
        .bind(browser)
        .bind(lease.to_string())
        .bind(now() + 90)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    tx.commit().await.map_err(internal)?;
    Ok(Json(json!({"url":format!("{origin}/__miy/open?ticket={raw}")})).into_response())
}

#[derive(Deserialize)]
pub(super) struct Confirm {
    ticket: String,
    challenge: String,
}
/// Verify the actual console cookie before delivering a code bound to a preview host cookie.
pub(super) async fn confirm(
    State(s): State<Shared>,
    h: HeaderMap,
    Query(q): Query<Confirm>,
) -> Result<Response, ErrCode> {
    subject(&s, &h).await?;
    if !secret(&q.ticket) || !secret(&q.challenge) {
        return Err(denied());
    }
    let browser = hash(cookie(&h, "__Host-miycodex").ok_or_else(denied)?);
    let code = random();
    let lease: String = sqlx::query_scalar("UPDATE preview_tickets SET token=?,challenge=? WHERE token=? AND browser=? AND challenge IS NULL AND expires>? RETURNING lease")
        .bind(hash(&code)).bind(q.challenge).bind(hash(&q.ticket)).bind(browser).bind(now())
        .fetch_optional(&s.db).await.map_err(internal)?.ok_or_else(denied)?;
    let origin = origin(&s, Uuid::parse_str(&lease).map_err(internal)?)?;
    Ok(Redirect::to(&format!("{origin}/__miy/open?code={code}")).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    ticket: Option<String>,
    code: Option<String>,
}
async fn open(s: &App, lease: Uuid, req: Request) -> Result<Response, ErrCode> {
    let Query(q) = Query::<Open>::try_from_uri(req.uri()).map_err(|_| denied())?;
    match (q.ticket, q.code) {
        (Some(ticket), None) if secret(&ticket) => {
            let flow = random();
            let mut r = Redirect::to(&format!(
                "{}/auth/preview?ticket={ticket}&challenge={}",
                s.cfg.origin,
                hash(&flow)
            ))
            .into_response();
            set_cookie(&mut r, FLOW, &flow, 90);
            Ok(r)
        }
        (None, Some(code)) if secret(&code) => {
            let flow = cookie(req.headers(), FLOW).ok_or_else(denied)?;
            let lease = lease.to_string();
            let mut tx = s.db.begin().await.map_err(internal)?;
            let browser: String=sqlx::query_scalar("DELETE FROM preview_tickets WHERE token=? AND lease=? AND challenge=? AND expires>? RETURNING browser")
                .bind(hash(&code)).bind(&lease).bind(hash(flow)).bind(now()).fetch_optional(&mut *tx).await.map_err(internal)?.ok_or_else(denied)?;
            let owner: String =
                sqlx::query_scalar("SELECT subject FROM sessions WHERE token=? AND expires>?")
                    .bind(&browser)
                    .bind(now())
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(internal)?
                    .ok_or_else(denied)?;
            if !allowed(s, &owner).await? {
                return Err(denied());
            }
            let gate = random();
            sqlx::query("DELETE FROM preview_browsers WHERE browser=? AND lease=?")
                .bind(&browser)
                .bind(&lease)
                .execute(&mut *tx)
                .await
                .map_err(internal)?;
            sqlx::query("INSERT INTO preview_browsers(token,browser,lease) VALUES(?,?,?)")
                .bind(hash(&gate))
                .bind(browser)
                .bind(lease)
                .execute(&mut *tx)
                .await
                .map_err(internal)?;
            tx.commit().await.map_err(internal)?;
            let mut r = Redirect::to("/").into_response();
            set_cookie(&mut r, FLOW, "", 0);
            set_cookie(&mut r, GATE, &gate, 28800);
            Ok(r)
        }
        _ => Err(denied()),
    }
}
async fn check(s: &App, gate_hash: &str, lease: Uuid) -> Result<(), ErrCode> {
    let (owner, browser): (String, String) = sqlx::query_as(
        "SELECT s.subject,s.token FROM preview_browsers p JOIN sessions s ON s.token=p.browser
         WHERE p.token=? AND p.lease=? AND s.expires>?
         AND (s.subject=? OR EXISTS(
            SELECT 1 FROM demos d JOIN sessions sponsor ON sponsor.token=d.sponsor
            WHERE d.browser=s.token AND sponsor.subject=? AND sponsor.expires>?))",
    )
    .bind(gate_hash)
    .bind(lease.to_string())
    .bind(now())
    .bind(&s.cfg.local_owner)
    .bind(&s.cfg.local_owner)
    .bind(now())
    .fetch_optional(&s.db)
    .await
    .map_err(internal)?
    .ok_or_else(denied)?;
    live(s, &browser, &owner, false).await?;
    sponsors(s, &browser).await?;
    if !allowed(s, &owner).await? {
        return Err(denied());
    }
    Ok(())
}
fn native_cookie(name: &str) -> bool {
    name == NATIVE
        || name
            .strip_prefix("__Host-miy_preview_")
            .is_some_and(|nonce| {
                nonce.len() == 43
                    && nonce
                        .bytes()
                        .all(|x| x.is_ascii_alphanumeric() || matches!(x, b'_' | b'-'))
            })
}
fn request_headers(input: &HeaderMap, host: &str, ws: bool) -> Result<HeaderMap, ErrCode> {
    let mut out = HeaderMap::new();
    out.insert(header::HOST, HeaderValue::from_str(host).map_err(internal)?);
    for (k, v) in input {
        if matches!(
            k.as_str(),
            "accept"
                | "accept-encoding"
                | "accept-language"
                | "content-type"
                | "content-length"
                | "origin"
                | "range"
                | "if-range"
                | "if-none-match"
                | "if-modified-since"
                | "x-miy-csrf"
                | "sec-fetch-mode"
                | "sec-fetch-dest"
                | "sec-fetch-site"
        ) || ws
            && matches!(
                k.as_str(),
                "sec-websocket-key"
                    | "sec-websocket-version"
                    | "sec-websocket-protocol"
                    | "sec-websocket-extensions"
            )
        {
            out.append(k.clone(), v.clone());
        }
    }
    let mut cookies = BTreeMap::new();
    for line in input.get_all(header::COOKIE) {
        let line = line.to_str().map_err(|_| denied())?;
        for (k, v) in line
            .split(';')
            .filter_map(|part| part.trim().split_once('='))
        {
            if native_cookie(k) && cookies.insert(k, v).is_some() {
                return Err(denied());
            }
        }
    }
    if !cookies.is_empty() {
        let pairs = cookies
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        out.insert(
            header::COOKIE,
            HeaderValue::from_str(&pairs).map_err(|_| denied())?,
        );
    }
    if ws {
        out.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        out.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    } else {
        out.insert(header::CONNECTION, HeaderValue::from_static("close"));
    }
    Ok(out)
}
fn permitted_location(value: &str, host: &str, suffix: &str) -> bool {
    let Ok(base) = url::Url::parse(&format!("https://{host}")) else {
        return false;
    };
    let Ok(url) = base.join(value) else {
        return false;
    };
    if url.origin() == base.origin() {
        return true;
    }
    url.scheme() == "https"
        && url.host_str() == Some(format!("dev.{suffix}").as_str())
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && url
            .path()
            .strip_prefix("/preview/login/")
            .is_some_and(|id| Uuid::parse_str(id).is_ok())
}
fn response_headers(
    source: &HeaderMap,
    host: &str,
    suffix: &str,
    ws: bool,
) -> Result<HeaderMap, ErrCode> {
    let mut out = HeaderMap::new();
    for (k, v) in source {
        let name = k.as_str();
        if name == "set-cookie" {
            let val = v.to_str().map_err(internal)?;
            let mut parts = val.split(';');
            let Some((name, _)) = parts.next().and_then(|p| p.split_once('=')) else {
                continue;
            };
            let attrs: Vec<_> = parts.map(|p| p.trim().to_ascii_lowercase()).collect();
            if native_cookie(name)
                && ["secure", "httponly", "path=/", "samesite=lax"]
                    .iter()
                    .all(|a| attrs.iter().any(|b| b == a))
                && !attrs.iter().any(|a| a.starts_with("domain="))
            {
                out.append(k.clone(), v.clone());
            }
        } else if name == "location" {
            if !permitted_location(v.to_str().map_err(internal)?, host, suffix) {
                return Err(denied());
            }
            out.append(k.clone(), v.clone());
        } else if matches!(
            name,
            "content-type"
                | "content-length"
                | "content-encoding"
                | "content-disposition"
                | "content-range"
                | "accept-ranges"
                | "last-modified"
                | "etag"
                | "vary"
                | "content-language"
                | "content-security-policy"
        ) || ws
            && matches!(
                name,
                "sec-websocket-accept" | "sec-websocket-protocol" | "sec-websocket-extensions"
            )
        {
            out.append(k.clone(), v.clone());
        }
    }
    if ws {
        out.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        out.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    }
    Ok(out)
}

async fn proxy(
    s: Shared,
    lease: Uuid,
    host: String,
    mut req: Request,
) -> Result<Response, ErrCode> {
    let gate_hash = hash(cookie(req.headers(), GATE).ok_or_else(denied)?);
    check(&s, &gate_hash, lease).await?;
    if req.headers().contains_key("service-worker")
        || matches!(*req.method(), Method::CONNECT | Method::TRACE)
    {
        return Err(denied());
    }
    let ws = req
        .headers()
        .get(header::UPGRADE)
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"));
    let expected = format!("https://{host}");
    if (ws || !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS))
        && req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            != Some(&expected)
    {
        return Err(denied());
    }
    let downstream = ws.then(|| hyper::upgrade::on(&mut req));
    let headers = request_headers(req.headers(), &host, ws)?;
    *req.headers_mut() = headers;
    *req.version_mut() = Version::HTTP_11;
    let path = req.uri().path_and_query().ok_or_else(denied)?.clone();
    *req.uri_mut() = Uri::builder()
        .path_and_query(path)
        .build()
        .map_err(internal)?;
    let path = s
        .cfg
        .runtime_socket
        .with_file_name("previews")
        .join(format!("{}.sock", lease.simple()));
    let sock = timeout(Duration::from_secs(4), UnixStream::connect(path))
        .await
        .map_err(internal)?
        .map_err(internal)?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(sock))
        .await
        .map_err(internal)?;
    tokio::spawn(async move {
        let _ = connection.with_upgrades().await;
    });
    let mut upstream = timeout(Duration::from_secs(120), sender.send_request(req))
        .await
        .map_err(internal)?
        .map_err(internal)?;
    let upgrading = upstream.status() == StatusCode::SWITCHING_PROTOCOLS;
    let headers = response_headers(
        upstream.headers(),
        &host,
        suffix(&s.cfg.origin).ok_or_else(denied)?,
        upgrading && ws,
    )?;
    if upgrading {
        let downstream = downstream.ok_or_else(denied)?;
        let remote = hyper::upgrade::on(&mut upstream);
        tokio::spawn(async move {
            if let Ok((a, b)) = tokio::try_join!(downstream, remote) {
                let (mut a, mut b) = (TokioIo::new(a), TokioIo::new(b));
                let relay = tokio::io::copy_bidirectional(&mut a, &mut b);
                tokio::pin!(relay);
                loop {
                    tokio::select! {
                        _=&mut relay=>break,
                        _=tokio::time::sleep(Duration::from_secs(15))=>{
                            if check(&s,&gate_hash,lease).await.is_err() {break;}
                        }
                    }
                }
            }
        });
    }
    let (mut parts, body) = upstream.into_parts();
    parts.headers = headers;
    Ok(Response::from_parts(parts, Body::new(body)))
}
pub(super) async fn dispatch(State(s): State<Shared>, req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    if !host.starts_with("preview-") {
        return next.run(req).await;
    }
    let result = async {
        let suffix = suffix(&s.cfg.origin).ok_or_else(denied)?;
        let lease = lease_for_host(&host, suffix).ok_or_else(denied)?;
        if req.uri().path() == "/__miy/open" {
            if req.method() != Method::GET {
                return Err(denied());
            }
            open(&s, lease, req).await
        } else {
            proxy(s, lease, host, req).await
        }
    }
    .await;
    let mut r = result.into_response();
    for (name, value) in [
        ("cache-control", "private, no-store"),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
        ("cross-origin-resource-policy", "same-origin"),
    ] {
        r.headers_mut().insert(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use sqlx::sqlite::SqlitePoolOptions;

    #[test]
    fn only_canonical_origins_and_native_browser_credentials_cross_the_socket() {
        let id = Uuid::new_v4();
        let host = format!("preview-{}.example.test", id.simple());
        assert_eq!(lease_for_host(&host, "example.test"), Some(id));
        for bad in [
            format!("preview-{id}.example.test"),
            format!("{host}.evil"),
            format!("{host}:443"),
        ] {
            assert_eq!(lease_for_host(&bad, "example.test"), None);
        }
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            "__Host-miy-preview-gate=private; portal=private; __Host-miy_preview=preview"
                .parse()
                .unwrap(),
        );
        h.insert(header::AUTHORIZATION, "Bearer private".parse().unwrap());
        h.insert("x-miy-identity", "private".parse().unwrap());
        h.insert("x-miy-csrf", "preview-csrf".parse().unwrap());
        let out = request_headers(&h, &host, false).unwrap();
        assert_eq!(out[header::COOKIE], "__Host-miy_preview=preview");
        assert_eq!(out[header::HOST], host);
        assert_eq!(out["x-miy-csrf"], "preview-csrf");
        assert!(!out.contains_key(header::AUTHORIZATION) && !out.contains_key("x-miy-identity"));
        assert!(permitted_location(
            &format!("https://dev.example.test/preview/login/{id}"),
            &host,
            "example.test"
        ));
        for bad in [
            "//evil.test",
            "https://dev.example.test/admin",
            "https://dev.example.test/preview/login/x",
            "https://evil.test/preview/login/x",
        ] {
            assert!(!permitted_location(bad, &host, "example.test"));
        }
        h.append(
            header::SET_COOKIE,
            "owned=bad; Domain=.example.test".parse().unwrap(),
        );
        h.append(
            header::SET_COOKIE,
            "__Host-miy_preview=valid; Secure; Path=/; HttpOnly; SameSite=Lax"
                .parse()
                .unwrap(),
        );
        h.append(
            header::SET_COOKIE,
            "__Host-miy-preview-gate=bad; Secure; Path=/; HttpOnly; SameSite=Lax"
                .parse()
                .unwrap(),
        );
        assert_eq!(
            response_headers(&h, &host, "example.test", false)
                .unwrap()
                .get_all(header::SET_COOKIE)
                .iter()
                .count(),
            1
        );
    }
    fn first_cookie(r: &Response, name: &str) -> String {
        r.headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok()?.split(';').next())
            .find(|v| {
                v.split_once('=')
                    .is_some_and(|(k, v)| k == name && !v.is_empty())
            })
            .unwrap()
            .to_owned()
    }
    #[tokio::test]
    async fn both_sites_prove_browser_possession_before_owner_only_streaming() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        // Keep previews/<lease>.sock below macOS's 104-byte sockaddr_un limit.
        // The system TMPDIR alone can consume most of the available bytes.
        let fixture = tempfile::Builder::new()
            .prefix("miy-preview-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")?;
        let dir = fixture.path().to_path_buf();
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::raw_sql(
            "CREATE TABLE sessions(token TEXT PRIMARY KEY,subject TEXT,expires INTEGER);",
        )
        .execute(&db)
        .await?;
        sqlx::query(DEMO_SCHEMA).execute(&db).await?;
        sqlx::raw_sql(SCHEMA).execute(&db).await?;
        let allowlist = dir.join("allow.json");
        std::fs::write(&allowlist, br#"["alice","bob"]"#)?;
        let s = Arc::new(App {
            cfg: Config {
                origin: "https://codex.example.test".into(),
                issuer: crate::tests::mock_control().await?,
                client_id: "test".into(),
                allowlist,
                local_owner: "alice".into(),
                state: dir.clone(),
                runtime_socket: dir.join("runtime.sock"),
                listen: "127.0.0.1:0".parse()?,
            },
            db,
            client: reqwest::Client::new(),
            enrollment: Default::default(),
        });
        let alice = random();
        let bob = random();
        let id = Uuid::new_v4();
        let url = origin(&s, id).unwrap();
        for (token, name) in [(&alice, "alice"), (&bob, "bob")] {
            sqlx::query("INSERT INTO sessions VALUES(?,?,?)")
                .bind(hash(token))
                .bind(name)
                .bind(now() + 900)
                .execute(&s.db)
                .await?;
        }
        let r = issue(
            &s,
            &hash(&alice),
            &json!({"lease":id.to_string(),"origin":url}),
        )
        .await
        .unwrap();
        let bytes = r.into_body().collect().await?.to_bytes();
        let issued: Value = serde_json::from_slice(&bytes)?;
        let open_url = issued["url"].as_str().unwrap();
        let r = open(
            &s,
            id,
            Request::builder().uri(open_url).body(Body::empty())?,
        )
        .await
        .unwrap();
        let flow = first_cookie(&r, FLOW);
        let confirm_uri = r.headers()[header::LOCATION].to_str()?.parse()?;
        let headers = |token: &str| {
            let mut h = HeaderMap::new();
            h.insert(
                header::COOKIE,
                format!("__Host-miycodex={token}").parse().unwrap(),
            );
            h
        };
        assert!(
            confirm(
                State(s.clone()),
                headers(&bob),
                Query::try_from_uri(&confirm_uri)?
            )
            .await
            .is_err()
        );
        let r = confirm(
            State(s.clone()),
            headers(&alice),
            Query::try_from_uri(&confirm_uri)?,
        )
        .await
        .unwrap();
        let redeem = r.headers()[header::LOCATION].to_str()?;
        let req = |value: &str| {
            Request::builder()
                .uri(redeem)
                .header(header::COOKIE, value)
                .body(Body::empty())
                .unwrap()
        };
        assert!(open(&s, Uuid::new_v4(), req(&flow)).await.is_err());
        assert!(
            open(&s, id, req(&format!("{FLOW}={}", random())))
                .await
                .is_err()
        );
        let r = open(&s, id, req(&flow)).await.unwrap();
        let gate = first_cookie(&r, GATE);
        assert!(open(&s, id, req(&flow)).await.is_err());
        let browser_hash = hash(gate.split_once('=').unwrap().1);
        assert!(check(&s, &browser_hash, Uuid::new_v4()).await.is_err());
        let endpoint = dir.join("previews");
        std::fs::create_dir(&endpoint)?;
        let listener =
            tokio::net::UnixListener::bind(endpoint.join(format!("{}.sock", id.simple())))?;
        let upstream = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            hyper::server::conn::http1::Builder::new()
                .serve_connection(
                    TokioIo::new(stream),
                    hyper::service::service_fn(
                        |r: hyper::Request<hyper::body::Incoming>| async move {
                            assert_eq!(
                                r.uri().path_and_query().unwrap().as_str(),
                                "/a/test/file?x=1"
                            );
                            assert_eq!(r.headers()[header::COOKIE], "__Host-miy_preview=native");
                            assert!(!r.headers().contains_key(header::AUTHORIZATION));
                            Ok::<_, std::convert::Infallible>(
                                Response::builder()
                                    .header("content-disposition", "attachment; filename=test")
                                    .body(Body::from("download"))
                                    .unwrap(),
                            )
                        },
                    ),
                )
                .await
                .unwrap();
        });
        let request = Request::builder()
            .uri("/a/test/file?x=1")
            .header(header::COOKIE, format!("{gate}; __Host-miy_preview=native"))
            .header(header::AUTHORIZATION, "Bearer secret")
            .body(Body::empty())?;
        let r = proxy(s.clone(), id, url[8..].to_string(), request)
            .await
            .unwrap();
        assert_eq!(
            r.headers()["content-disposition"],
            "attachment; filename=test"
        );
        assert_eq!(&r.into_body().collect().await?.to_bytes()[..], b"download");
        upstream.await?;
        // Exercise the real HTTP upgrade on both sides of the gateway.
        let unix_path = endpoint.join(format!("{}.sock", id.simple()));
        std::fs::remove_file(&unix_path)?;
        let sockets = tokio::net::UnixListener::bind(unix_path)?;
        let echo = tokio::spawn(async move {
            let (socket, _) = sockets.accept().await.unwrap();
            hyper::server::conn::http1::Builder::new()
                .serve_connection(
                    TokioIo::new(socket),
                    hyper::service::service_fn(
                        |mut req: hyper::Request<hyper::body::Incoming>| async move {
                            assert_eq!(req.uri().path(), "/__miy/live");
                            assert_eq!(req.headers()["sec-websocket-protocol"], "miy.live");
                            let remote = hyper::upgrade::on(&mut req);
                            tokio::spawn(async move {
                                let mut stream = TokioIo::new(remote.await.unwrap());
                                let mut data = [0u8; 8];
                                stream.read_exact(&mut data).await.unwrap();
                                assert_eq!(data, [0x81, 0x82, 0, 0, 0, 0, b'h', b'i']);
                                stream.write_all(&[0x81, 2, b'o', b'k']).await.unwrap();
                            });
                            Ok::<_, std::convert::Infallible>(
                                Response::builder()
                                    .status(101)
                                    .header("connection", "upgrade")
                                    .header("upgrade", "websocket")
                                    .header("sec-websocket-accept", "test-accept")
                                    .header("sec-websocket-protocol", "miy.live")
                                    .body(Body::empty())
                                    .unwrap(),
                            )
                        },
                    ),
                )
                .with_upgrades()
                .await
                .unwrap();
        });
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = tcp.local_addr()?;
        let gateway = Router::new()
            .fallback(|| async { StatusCode::NOT_FOUND })
            .layer(middleware::from_fn_with_state(s.clone(), dispatch));
        let gateway = tokio::spawn(async move {
            axum::serve(tcp, gateway).await.unwrap();
        });
        let mut ws = tokio::net::TcpStream::connect(addr).await?;
        ws.write_all(format!("GET /__miy/live HTTP/1.1\r\nHost: {}\r\nOrigin: {url}\r\nCookie: {gate}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: miy.live\r\n\r\n",&url[8..]).as_bytes()).await?;
        let mut handshake = Vec::new();
        while !handshake.ends_with(b"\r\n\r\n") {
            assert!(handshake.len() < 8192);
            handshake.push(timeout(Duration::from_secs(5), ws.read_u8()).await??);
        }
        assert!(handshake.starts_with(b"HTTP/1.1 101"));
        ws.write_all(&[0x81, 0x82, 0, 0, 0, 0, b'h', b'i']).await?;
        let mut frame = [0u8; 4];
        timeout(Duration::from_secs(5), ws.read_exact(&mut frame)).await??;
        assert_eq!(frame, [0x81, 2, b'o', b'k']);
        drop(ws);
        echo.await?;
        gateway.abort();
        sqlx::query("DELETE FROM sessions WHERE token=?")
            .bind(hash(&alice))
            .execute(&s.db)
            .await?;
        assert!(check(&s, &browser_hash, id).await.is_err());
        fixture.close()?;
        Ok(())
    }
}
