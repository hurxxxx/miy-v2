//! Business app frames against actual PostgreSQL and the Core HTTP listeners, only
//! in the isolated regression stack (candidate design docs/APP-FRAMES.md, FV-03,
//! FV-04 server side, FV-05 server side and FV-10). Browser accounts are synthetic
//! development sessions and the frame origin is a port-pool name sent as Host; this
//! is not a real browser, TLS or DNS test. Credentials stay in memory.
use crate::{State, api_contract::AppFrameLaunch, auth, contract::hash};
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{Path, State as S},
    http::{HeaderMap, Request},
    routing::any,
};
use reqwest::{Client, Method, RequestBuilder, Response};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::task::JoinHandle;
use uuid::Uuid;

/// A browser portal session (development login) and where it lives.
pub(crate) struct PortalSession {
    pub cookie: String,
    pub csrf: String,
    pub origin: String,
}

/// An opened app frame, addressed the way a browser on its origin would be.
pub(crate) struct FrameClient<'a> {
    client: &'a Client,
    /// Where the frame listener really listens (the harness socket).
    address: String,
    pub origin: String,
    host: String,
    pub token: String,
    pub id: Uuid,
    pub release: Uuid,
    pub asset_base: String,
    pub bootstrap: Value,
}
impl FrameClient<'_> {
    /// A browser-shaped frame request: same-origin Fetch Metadata for reads, the
    /// frame Origin for writes, the frame token and the current release.
    pub fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let read = matches!(method, Method::GET | Method::HEAD);
        let builder = self
            .raw(method, path)
            .bearer_auth(&self.token)
            .header("x-miy-release", self.release.to_string());
        if read {
            builder.header("sec-fetch-site", "same-origin")
        } else {
            builder.header("origin", &self.origin)
        }
    }
    /// Only the Host of this frame origin; the caller adds everything else.
    pub fn raw(&self, method: Method, path: &str) -> RequestBuilder {
        self.client
            .request(method, format!("{}{path}", self.address))
            .header("host", &self.host)
    }
}

pub(crate) fn host_of(origin: &str) -> Result<String> {
    let url = url::Url::parse(origin)?;
    Ok(match url.port() {
        Some(port) => format!("{}:{port}", url.host_str().context("frame host")?),
        None => url.host_str().context("frame host")?.to_owned(),
    })
}

/// `POST /api/v1/app-frames` exactly as the portal page sends it.
pub(crate) async fn launch_code(
    client: &Client,
    state: &State,
    portal: &PortalSession,
    purpose: auth::BrowserPurpose,
    installation: Uuid,
) -> Result<Response> {
    Ok(client
        .post(format!("{}/api/v1/app-frames", portal.origin))
        .header(
            "cookie",
            format!(
                "{}={}",
                state.auth.cookie_name(purpose, "development"),
                portal.cookie
            ),
        )
        .header("origin", &portal.origin)
        .header("x-miy-csrf", &portal.csrf)
        .json(&json!({"installationId":installation}))
        .send()
        .await?)
}

/// The launch form POST into the frame (`code` plus the app location).
pub(crate) async fn submit_launch(
    client: &Client,
    address: &str,
    frame_origin: &str,
    origin: Option<&str>,
    code: &str,
) -> Result<Response> {
    let mut request = client
        .post(format!("{address}/_miy/launch"))
        .header("host", host_of(frame_origin)?)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!(
            "code={code}&pathname=%2Fitems&search=%3Fview%3Dfull&basePath=%2Fapps%2Ffixture"
        ));
    if let Some(origin) = origin {
        request = request.header("origin", origin);
    }
    Ok(request.send().await?)
}

pub(crate) fn bootstrap(html: &str) -> Result<Value> {
    let start = html
        .split_once("<script id=\"miy-frame-bootstrap\" type=\"application/json\">")
        .context("frame document without bootstrap")?
        .1;
    let json = start
        .split_once("</script>")
        .context("unterminated bootstrap")?
        .0;
    Ok(serde_json::from_str(json)?)
}

/// Launch and open one frame of `installation` for `portal`.
pub(crate) async fn open<'a>(
    client: &'a Client,
    state: &State,
    address: &str,
    portal: &PortalSession,
    purpose: auth::BrowserPurpose,
    installation: Uuid,
) -> Result<FrameClient<'a>> {
    let launch: Value = status(
        launch_code(client, state, portal, purpose, installation).await?,
        200,
    )
    .await?
    .json()
    .await?;
    open_from_launch(client, address, &portal.origin, &launch).await
}

pub(crate) async fn open_from_launch<'a>(
    client: &'a Client,
    address: &str,
    portal_origin: &str,
    launch: &Value,
) -> Result<FrameClient<'a>> {
    let origin = launch["frameOrigin"]
        .as_str()
        .context("launch without frame origin")?
        .to_owned();
    let code = launch["code"].as_str().context("launch without code")?;
    let page = status(
        submit_launch(client, address, &origin, Some(portal_origin), code).await?,
        200,
    )
    .await?;
    let value = bootstrap(&page.text().await?)?;
    ensure!(
        value["frameId"] == launch["frameId"],
        "the frame opened with another id than its launch"
    );
    Ok(FrameClient {
        client,
        address: address.to_owned(),
        host: host_of(&origin)?,
        token: value["token"]
            .as_str()
            .context("bootstrap token")?
            .to_owned(),
        id: value["frameId"].as_str().context("frame id")?.parse()?,
        release: value["releaseId"].as_str().context("release")?.parse()?,
        asset_base: value["assetBase"]
            .as_str()
            .context("asset base")?
            .to_owned(),
        origin,
        bootstrap: value,
    })
}

#[derive(Clone)]
struct Backend {
    secret: String,
    capture: Arc<Mutex<Vec<Value>>>,
}
pub(crate) fn probe_router(secret: String, capture: Arc<Mutex<Vec<Value>>>) -> Router {
    Router::new()
        .route("/api/live", axum::routing::get(live_echo))
        .route("/api/{*path}", any(probe))
        .with_state(Backend { secret, capture })
}

async fn probe(
    S(backend): S<Backend>,
    Path(path): Path<String>,
    headers: HeaderMap,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let limit = crate::app_response::LIMIT;
    match path.as_str() {
        // A business 401 that copies Core's refusal mark; the gateway drops it.
        "business-401" => {
            return (
                axum::http::StatusCode::UNAUTHORIZED,
                [(crate::app_frames::CREDENTIAL_REFUSED, "rejected")],
                Json(json!({"error":{"code":"business_login_required"}})),
            )
                .into_response();
        }
        "at-limit" => return vec![b'x'; limit].into_response(),
        "large-declared" => return vec![b'x'; limit + 1].into_response(),
        // No Content-Length: the gateway must count what it receives.
        "large-chunked" => {
            let chunks = (0..=limit / 65536)
                .map(|_| Ok::<_, std::io::Error>(Bytes::from(vec![b'x'; 65536])));
            return Body::from_stream(futures_util::stream::iter(chunks)).into_response();
        }
        _ => {}
    }
    let claims = headers
        .get("x-miy-identity")
        .and_then(|value| value.to_str().ok())
        .and_then(|token| {
            let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
            validation.set_audience(&["miy-app"]);
            validation.set_issuer(&["miy"]);
            jsonwebtoken::decode::<Value>(
                token,
                &jsonwebtoken::DecodingKey::from_secret(backend.secret.as_bytes()),
                &validation,
            )
            .ok()
            .map(|decoded| decoded.claims)
        });
    // The platform's file-access question (M10 download links): answered for a
    // platform call only, and not captured (it carries no continuation proof).
    if let Some(answer) = path.strip_prefix("file-access-") {
        let platform = claims
            .as_ref()
            .is_some_and(|claims| claims["platform"] == true);
        return Json(json!({"allowed": answer == "allow" && platform})).into_response();
    }
    match claims {
        Some(claims) => {
            backend.capture.lock().unwrap().push(claims);
            if path == "_miy/business" {
                return Json(json!({"items":[],"nextCursor":null})).into_response();
            }
            Json(json!({"verified":true})).into_response()
        }
        None => Json(json!({"verified":false})).into_response(),
    }
}

/// The fixture app's `/api/live`: answers each text message with the verified
/// caller, so the relay's identity and both directions are observable.
async fn live_echo(
    S(backend): S<Backend>,
    headers: HeaderMap,
    upgrade: axum::extract::ws::WebSocketUpgrade,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let claims = headers
        .get("x-miy-identity")
        .and_then(|value| value.to_str().ok())
        .and_then(|token| {
            let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::HS256);
            validation.set_audience(&["miy-app"]);
            validation.set_issuer(&["miy"]);
            jsonwebtoken::decode::<Value>(
                token,
                &jsonwebtoken::DecodingKey::from_secret(backend.secret.as_bytes()),
                &validation,
            )
            .ok()
            .map(|decoded| decoded.claims)
        });
    let Some(claims) = claims else {
        return axum::http::StatusCode::UNAUTHORIZED.into_response();
    };
    upgrade.on_upgrade(move |mut socket| async move {
        use axum::extract::ws::Message;
        while let Some(Ok(message)) = socket.recv().await {
            if let Message::Text(text) = message {
                let reply = json!({"echo": text.as_str(), "sub": claims["sub"]}).to_string();
                if socket.send(Message::Text(reply.into())).await.is_err() {
                    return;
                }
            }
        }
    })
}

struct App {
    app: String,
    installation: Uuid,
    release: Uuid,
    artifact: String,
    capture: Arc<Mutex<Vec<Value>>>,
}
impl App {
    fn last(&self) -> Result<Value> {
        self.capture
            .lock()
            .map_err(|_| anyhow::anyhow!("capture poisoned"))?
            .last()
            .cloned()
            .context("fixture app was not called")
    }
    fn calls(&self) -> usize {
        self.capture.lock().unwrap().len()
    }
    fn proof(&self) -> Result<String> {
        self.last()?["delegation_token"]
            .as_str()
            .map(str::to_owned)
            .context("identity without continuation proof")
    }
}

struct Harness<'a> {
    state: &'a State,
    client: &'a Client,
    portal: &'a str,
    dev_portal: &'a str,
    address: &'a str,
    backends: Vec<JoinHandle<()>>,
}
impl Drop for Harness<'_> {
    fn drop(&mut self) {
        for task in &self.backends {
            task.abort();
        }
    }
}
async fn status(response: Response, expected: u16) -> Result<Response> {
    // Never format successful bodies: frame documents and launches carry
    // credentials. An error body carries only a stable code.
    let received = response.status().as_u16();
    if received != expected {
        let code = if received >= 400 {
            response
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v["error"]["code"].as_str().map(str::to_owned))
                .unwrap_or_default()
        } else {
            String::new()
        };
        anyhow::bail!("frame regression expected HTTP {expected}, received HTTP {received} {code}");
    }
    Ok(response)
}
async fn json(response: Response, expected: u16) -> Result<Value> {
    Ok(status(response, expected).await?.json().await?)
}
async fn relaunched(response: Response) -> Result<()> {
    let response = status(response, 410).await?;
    ensure!(
        response
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("frame-ancestors")),
        "relaunch document lost its ancestor restriction"
    );
    let text = response.text().await?;
    ensure!(
        text.contains("miy-parent-origin") && !text.contains("miy-frame-bootstrap"),
        "relaunch document must ask the portal to relaunch and carry no credential"
    );
    Ok(())
}

impl Harness<'_> {
    async fn user(&self) -> Result<String> {
        let id = format!("frame-user-{}", Uuid::new_v4());
        sqlx::query("INSERT INTO users(id,name,admin) VALUES($1,$1,false)")
            .bind(&id)
            .execute(&self.state.pool)
            .await?;
        Ok(id)
    }
    async fn session(&self, user: &str, purpose: auth::BrowserPurpose) -> Result<PortalSession> {
        let cookie = auth::random();
        let csrf = auth::random();
        sqlx::query("INSERT INTO development_sessions(id_hash,user_id,csrf,expires_at,browser_purpose) VALUES($1,$2,$3,now()+interval '8 hours',$4)")
            .bind(hash(&cookie)).bind(user).bind(&csrf).bind(purpose.as_str())
            .execute(&self.state.pool).await?;
        Ok(PortalSession {
            cookie,
            csrf,
            origin: match purpose {
                auth::BrowserPurpose::DevPortal => self.dev_portal.to_owned(),
                _ => self.portal.to_owned(),
            },
        })
    }
    async fn grant(&self, user: &str, app: &App) -> Result<()> {
        sqlx::query("INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,'dev','use') ON CONFLICT DO NOTHING")
            .bind(user).bind(&app.app).execute(&self.state.pool).await?;
        Ok(())
    }
    async fn approve(&self, app: &App, permissions: &[String]) -> Result<()> {
        let admin = format!("frame-admin-{}", Uuid::new_v4());
        sqlx::query("INSERT INTO users(id,name,admin) VALUES($1,$1,true)")
            .bind(&admin)
            .execute(&self.state.pool)
            .await?;
        sqlx::query("INSERT INTO installation_permissions(installation_id,release_id,revision,permissions,approved_by,connection_targets)
            VALUES($1,$2,1,$3,$4,(SELECT coalesce(jsonb_object_agg(p,a.app_instance_id),'{}')
                FROM jsonb_array_elements_text($3) p JOIN apps a ON a.id=split_part(p,':',2) WHERE p LIKE 'app:%'))
            ON CONFLICT (installation_id,release_id) DO UPDATE SET revision=installation_permissions.revision+1,permissions=EXCLUDED.permissions,connection_targets=EXCLUDED.connection_targets")
            .bind(app.installation).bind(app.release).bind(json!(permissions)).bind(&admin)
            .execute(&self.state.pool).await?;
        Ok(())
    }
    async fn app(&mut self, name: &str, permissions: &[String]) -> Result<App> {
        let release = Uuid::new_v4();
        let installation = Uuid::new_v4();
        let secret = auth::random();
        let capture = Arc::new(Mutex::new(Vec::new()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let port = i32::from(listener.local_addr()?.port());
        let router = probe_router(secret.clone(), capture.clone());
        self.backends.push(tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        }));
        let artifact = hash(format!("frame-fixture:{installation}"));
        let directory = self.state.artifacts.join(&artifact).join("ui");
        tokio::fs::create_dir_all(&directory).await?;
        tokio::fs::write(
            directory.join("remoteEntry.js"),
            "export const frameProbe = true;\n",
        )
        .await?;
        sqlx::query("INSERT INTO apps(id,name) VALUES($1,'Frame fixture') ON CONFLICT DO NOTHING")
            .bind(name)
            .execute(&self.state.pool)
            .await?;
        let manifest = json!({
            "contractVersion":"miy.app/v1alpha1","id":name,"name":"Frame fixture","version":"1.0.0",
            "runtime":{"profile":"rust-web-v1"},
            "ui":{"delivery":"module","moduleEntry":"remoteEntry.js","moduleExport":"./AppRoot","contractVersion":"miy.ui/v1alpha1"},
            "resources":{"database":"postgresql"},"migrations":{"directory":"migrations"},"requestedPermissions":permissions,
        });
        sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest) VALUES($1,$2,'1.0.0',$3,$4)")
            .bind(release).bind(name).bind(&artifact).bind(manifest).execute(&self.state.pool).await?;
        sqlx::query("INSERT INTO installations(id,app_id,environment,release_id,db_status,runtime_status,desired_state,runtime_port,runtime_secret) VALUES($1,$2,'dev',$3,'ready','running','running',$4,$5)")
            .bind(installation).bind(name).bind(release).bind(port).bind(auth::encrypt(&secret)?)
            .execute(&self.state.pool).await?;
        Ok(App {
            app: name.to_owned(),
            installation,
            release,
            artifact,
            capture,
        })
    }
    async fn open(&self, portal: &PortalSession, app: &App) -> Result<FrameClient<'_>> {
        open(
            self.client,
            self.state,
            self.address,
            portal,
            auth::BrowserPurpose::DevPortal,
            app.installation,
        )
        .await
    }
    /// Create a single approved search on a signed probe. SDK transactions
    /// and the real management endpoints are covered by business_regression.
    async fn search_grant(&self, from: &App, to: &App, approver: &str) -> Result<()> {
        use crate::business_contract::{covered, fingerprint, model::Resource};
        let pool = &self.state.pool;
        let resource: Resource = serde_json::from_value(json!({
          "title":"Items","description":"A fixture","fields":{"name":{"kind":"text","title":"Name"}}
        }))?;
        let digest = fingerprint(&resource);
        let uuid = |app: &App| {
            sqlx::query_scalar::<_, Uuid>("SELECT app_instance_id FROM apps WHERE id=$1")
                .bind(app.app.clone())
                .fetch_one(pool)
        };
        let alias = json!({"provider":uuid(to).await?,"resource":"items","contractHash":digest,"operations":["search"]});
        for (release, model) in [
            (from.release, json!({"version":1,"imports":{"items":alias}})),
            (
                to.release,
                json!({"version":1,"resources":{"items":resource}}),
            ),
        ] {
            sqlx::query("UPDATE releases SET business_contract=$2 WHERE id=$1")
                .bind(release)
                .bind(json!({"model":model,"operations":[]}))
                .execute(pool)
                .await?;
        }
        sqlx::query("INSERT INTO business_connections(installation_id,environment,resource,contract_hash,channel,client,
          label,operations,fields,approved_by) VALUES($1,'dev','items',$2,'app',$3,'Fixture','{search}','{name}',$4)")
            .bind(to.installation).bind(covered(&resource, &["name".into()].into(), &["search".into()].into()))
            .bind(uuid(from).await?.to_string()).bind(approver)
            .execute(pool).await?;
        Ok(())
    }

    async fn call(&self, proof: &str, from: &App) -> Result<Response> {
        Ok(self
            .client
            .post(format!(
                "{}/api/v1/installations/{}/connections/items/api/business/search",
                self.portal, from.installation
            ))
            .bearer_auth(proof)
            .header("x-miy-release", from.release.to_string())
            .json(&json!({}))
            .send()
            .await?)
    }
}

/// Drive the real handler with a deferred empty body. The DB change runs when
/// the proxy collects that body, after the frame has authenticated. This models
/// request/deployment scheduling without sleeps or production test hooks; it is
/// a handler regression, not a claim that browser GETs can send request bodies.
async fn release_change_during_request(
    state: &State,
    frame: &FrameClient<'_>,
    app: &App,
    next: Uuid,
    method: Method,
    expected_release: Uuid,
) -> Result<()> {
    sqlx::query("UPDATE installations SET release_id=$2 WHERE id=$1")
        .bind(app.installation)
        .bind(app.release)
        .execute(&state.pool)
        .await?;
    let pool = state.pool.clone();
    let installation = app.installation;
    let body = Body::from_stream(futures_util::stream::once(async move {
        sqlx::query("UPDATE installations SET release_id=$2 WHERE id=$1")
            .bind(installation)
            .bind(next)
            .execute(&pool)
            .await?;
        Ok::<_, sqlx::Error>(Bytes::new())
    }));
    let read = matches!(method, Method::GET | Method::HEAD);
    let mut request = Request::builder()
        .method(method)
        .uri("/_miy/api/probe")
        .header("host", &frame.host)
        .header("authorization", format!("Bearer {}", frame.token))
        .header("x-miy-release", expected_release.to_string());
    request = if read {
        request.header("sec-fetch-site", "same-origin")
    } else {
        request.header("origin", &frame.origin)
    };
    let before = app.calls();
    let response =
        crate::app_frames::api(S(state.clone()), Path("probe".into()), request.body(body)?).await;
    ensure!(
        response.status().as_u16() == 409 && app.calls() == before,
        "a request crossed its authenticated frame release: HTTP {}",
        response.status().as_u16()
    );
    let response = axum::body::to_bytes(response.into_body(), 4096).await?;
    let value: Value = serde_json::from_slice(&response)?;
    ensure!(
        value["error"]["code"] == "release_changed_reload_required",
        "in-flight release change must require a new frame"
    );
    Ok(())
}

pub async fn run(
    state: &State,
    client: &Client,
    portal: &str,
    dev_portal: &str,
    address: &str,
) -> Result<Vec<String>> {
    let mut passed = Vec::new();
    let mut h = Harness {
        state,
        client,
        portal,
        dev_portal,
        address,
        backends: Vec::new(),
    };
    let suffix = Uuid::new_v4().simple().to_string();
    let (a_id, b_id, c_id) = (
        format!("frame-a-{suffix}"),
        format!("frame-b-{suffix}"),
        format!("frame-c-{suffix}"),
    );
    let directory = "platform:directory:read".to_owned();
    let a_permissions = [directory.clone()];
    let b_permissions = [directory.clone()];
    let a = h.app(&a_id, &a_permissions).await?;
    let b = h.app(&b_id, &b_permissions).await?;
    let c = h.app(&c_id, std::slice::from_ref(&directory)).await?;
    // Later installations for origin reuse and pool exhaustion (frames borrow h).
    let d = h.app(&format!("frame-d-{suffix}"), &[]).await?;
    let e = h.app(&format!("frame-e-{suffix}"), &[]).await?;
    // A UI-only fixture and a stopped Docker app (check 11).
    let f = h.app(&format!("frame-f-{suffix}"), &[]).await?;
    let user = h.user().await?;
    for app in [&a, &b, &c] {
        h.grant(&user, app).await?;
    }
    let dev = h.session(&user, auth::BrowserPurpose::DevPortal).await?;
    let prod = h.session(&user, auth::BrowserPurpose::Portal).await?;

    // 1. Launch codes: one-time, short-lived, bound to their portal and host.
    let frame = h.open(&dev, &a).await?;
    ensure!(
        frame.bootstrap["protocol"] == "miy.frame/v1"
            && frame.bootstrap["parentOrigin"] == dev.origin
            && frame.bootstrap["installationId"] == json!(a.installation)
            && frame.bootstrap["location"]["pathname"] == "/items"
            && frame.bootstrap["location"]["search"] == "?view=full"
            && frame.bootstrap["assetBase"]
                .as_str()
                .is_some_and(|v| v.starts_with("/_miy/a/") && v.ends_with("/ui/")),
        "frame bootstrap lost its binding"
    );
    let b_frame = h.open(&dev, &b).await?;
    ensure!(
        b_frame.origin != frame.origin,
        "two installations shared a frame origin"
    );
    let again = h.open(&dev, &a).await?;
    ensure!(
        again.origin == frame.origin && again.id != frame.id,
        "an installation's frame origin changed between launches"
    );
    let code = || async {
        let value = json(
            launch_code(
                client,
                state,
                &dev,
                auth::BrowserPurpose::DevPortal,
                a.installation,
            )
            .await?,
            200,
        )
        .await?;
        Ok::<String, anyhow::Error>(value["code"].as_str().context("code")?.to_owned())
    };
    let used = code().await?;
    let document = status(
        submit_launch(client, address, &frame.origin, Some(&dev.origin), &used).await?,
        200,
    )
    .await?
    .text()
    .await?;
    let version_path = "/_miy/runtime-version";
    let version = status(
        frame
            .raw(Method::GET, version_path)
            .header("sec-fetch-site", "same-origin")
            .send()
            .await?,
        200,
    )
    .await?;
    ensure!(
        version
            .headers()
            .get("cache-control")
            .is_some_and(|v| v == "no-store")
    );
    let digest = version.text().await?;
    ensure!(
        digest.len() == 64
            && digest.bytes().all(|b| b.is_ascii_hexdigit())
            && document.contains(&format!("name=\"miy-runtime-build\" content=\"{digest}\"")),
        "frame index and anonymous same-origin version probe disagree"
    );
    status(
        frame
            .raw(Method::GET, version_path)
            .header("sec-fetch-site", "cross-site")
            .send()
            .await?,
        404,
    )
    .await?;
    relaunched(submit_launch(client, address, &frame.origin, Some(&dev.origin), &used).await?)
        .await?;
    // The reload of a launched frame resends the consumed code with Origin null.
    relaunched(submit_launch(client, address, &frame.origin, Some("null"), &used).await?).await?;
    let wrong_origin = code().await?;
    relaunched(submit_launch(client, address, &frame.origin, Some(portal), &wrong_origin).await?)
        .await?;
    relaunched(
        submit_launch(
            client,
            address,
            &frame.origin,
            Some(&dev.origin),
            &wrong_origin,
        )
        .await?,
    )
    .await?;
    let wrong_host = code().await?;
    relaunched(
        submit_launch(
            client,
            address,
            &b_frame.origin,
            Some(&dev.origin),
            &wrong_host,
        )
        .await?,
    )
    .await?;
    let expired = code().await?;
    sqlx::query("UPDATE app_frame_codes SET expires_at=created_at WHERE code_hash=$1")
        .bind(hash(&expired))
        .execute(&state.pool)
        .await?;
    relaunched(submit_launch(client, address, &frame.origin, Some(&dev.origin), &expired).await?)
        .await?;
    relaunched(frame.raw(Method::GET, "/_miy/launch").send().await?).await?;
    // A dev installation launches only from the dev portal, and only for a browser.
    status(
        launch_code(
            client,
            state,
            &prod,
            auth::BrowserPurpose::Portal,
            a.installation,
        )
        .await?,
        403,
    )
    .await?;
    let cli = format!("miy_cli_{}", auth::random());
    sqlx::query("INSERT INTO cli_tokens(token_hash,user_id) VALUES($1,$2)")
        .bind(hash(&cli))
        .bind(&user)
        .execute(&state.pool)
        .await?;
    status(
        client
            .post(format!("{portal}/api/v1/app-frames"))
            .bearer_auth(&cli)
            .json(&json!({"installationId":a.installation}))
            .send()
            .await?,
        403,
    )
    .await?;
    passed.push("launch codes are one-time, expire, and open only their installation's own origin from the issuing portal; reloads, replays, other origins and other hosts get a credential-free relaunch document; prod portal sessions and CLI bearers cannot launch a dev frame".into());

    // 2. Browser request rules on the frame listener.
    let probe = json(
        frame.request(Method::GET, "/_miy/api/probe").send().await?,
        200,
    )
    .await?;
    ensure!(
        probe["verified"] == true,
        "frame API lacked signed identity"
    );
    let identity = a.last()?;
    ensure!(
        identity["sub"] == user.as_str()
            && identity["admin"] == false
            && identity["callers"] == json!([])
            && identity["environment"] == "dev",
        "frame API identity changed"
    );
    status(
        frame
            .raw(Method::GET, "/_miy/api/probe")
            .bearer_auth(&frame.token)
            .send()
            .await?,
        403,
    )
    .await?;
    for site in ["same-site", "cross-site", "none"] {
        status(
            frame
                .raw(Method::GET, "/_miy/api/probe")
                .bearer_auth(&frame.token)
                .header("sec-fetch-site", site)
                .send()
                .await?,
            403,
        )
        .await?;
    }
    for origin in ["null", dev.origin.as_str(), b_frame.origin.as_str()] {
        status(
            frame
                .request(Method::GET, "/_miy/api/probe")
                .header("origin", origin)
                .send()
                .await?,
            403,
        )
        .await?;
    }
    status(
        frame
            .raw(Method::POST, "/_miy/api/probe")
            .bearer_auth(&frame.token)
            .header("x-miy-release", a.release.to_string())
            .send()
            .await?,
        403,
    )
    .await?;
    json(
        frame
            .request(Method::POST, "/_miy/api/probe")
            .send()
            .await?,
        200,
    )
    .await?;
    status(
        frame
            .raw(Method::POST, "/_miy/api/probe")
            .bearer_auth(&frame.token)
            .header("origin", &frame.origin)
            .header("x-miy-release", Uuid::new_v4().to_string())
            .send()
            .await?,
        409,
    )
    .await?;
    // A's token at B's origin, and an unregistered origin of the pool.
    status(
        b_frame
            .raw(Method::GET, "/_miy/api/probe")
            .bearer_auth(&frame.token)
            .header("sec-fetch-site", "same-origin")
            .send()
            .await?,
        403,
    )
    .await?;
    let unregistered = format!("{}:1", frame.origin.rsplit_once(':').context("port")?.0);
    status(
        client
            .get(format!("{address}/_miy/api/probe"))
            .header("host", host_of(&unregistered)?)
            .bearer_auth(&frame.token)
            .header("sec-fetch-site", "same-origin")
            .send()
            .await?,
        404,
    )
    .await?;
    // A frame token is no CLI, portal or console credential.
    for (base, with_origin) in [(portal, false), (portal, true), (dev_portal, false)] {
        let mut request = client
            .get(format!("{base}/api/v1/me"))
            .bearer_auth(&frame.token);
        if with_origin {
            request = request.header("origin", &frame.origin);
        }
        let code = request.send().await?.status().as_u16();
        ensure!(
            matches!(code, 401 | 403),
            "frame token used outside its frame: HTTP {code}"
        );
    }
    // A 401 that Core produced is marked (the frame runtime resends only those);
    // an app's own 401 never is, even when the app sets the same header.
    let refused = status(
        frame
            .raw(Method::POST, "/_miy/api/probe")
            .bearer_auth(format!("miy_frame_{}", "x".repeat(43)))
            .header("origin", &frame.origin)
            .send()
            .await?,
        401,
    )
    .await?;
    ensure!(
        refused.headers().get(crate::app_frames::CREDENTIAL_REFUSED)
            == Some(&axum::http::HeaderValue::from_static("rejected")),
        "Core's frame credential refusal lost its mark"
    );
    let business = status(
        frame
            .request(Method::POST, "/_miy/api/business-401")
            .send()
            .await?,
        401,
    )
    .await?;
    ensure!(
        business
            .headers()
            .get(crate::app_frames::CREDENTIAL_REFUSED)
            .is_none(),
        "an app's 401 carried Core's refusal mark"
    );
    // App responses are bounded whatever Content-Length says.
    let at_limit = status(
        frame
            .request(Method::GET, "/_miy/api/at-limit")
            .send()
            .await?,
        200,
    )
    .await?;
    ensure!(
        at_limit.bytes().await?.len() == crate::app_response::LIMIT,
        "a response at the limit was cut"
    );
    for path in ["/_miy/api/large-declared", "/_miy/api/large-chunked"] {
        let refused = json(frame.request(Method::GET, path).send().await?, 502).await?;
        ensure!(
            refused["error"]["code"] == "app_response_too_large",
            "an oversized app response lost its stable code"
        );
    }
    passed.push("frame requests need their registered installation host, same-origin Fetch Metadata for reads and the exact frame Origin for writes; null, portal and sibling Origins, another installation's host, unregistered pool origins and other Core APIs refuse a frame token; only Core's own 401 carries the refusal mark, and app responses stop at 4 MiB with or without Content-Length".into());

    // 3. A continuation can invoke only a declared, approved operation.
    let before = b.calls();
    let retired = format!("/_miy/connections/{b_id}/api/probe");
    let connection = "/_miy/connections/items/api/business/search";
    status(frame.request(Method::GET, &retired).send().await?, 410).await?;
    status(
        frame
            .request(Method::POST, connection)
            .json(&json!({}))
            .send()
            .await?,
        403,
    )
    .await?;
    ensure!(
        b.calls() == before,
        "an unapproved frame reached another app"
    );
    status(
        frame
            .request(Method::GET, "/_miy/platform/directory")
            .send()
            .await?,
        403,
    )
    .await?;
    h.approve(&a, &a_permissions).await?;
    h.approve(&b, &b_permissions).await?;
    h.approve(&c, std::slice::from_ref(&directory)).await?;
    let approver:String = sqlx::query_scalar("SELECT approved_by FROM installation_permissions WHERE installation_id=$1 AND release_id=$2")
        .bind(a.installation).bind(a.release).fetch_one(&state.pool).await?;
    h.search_grant(&a, &b, &approver).await?;
    status(frame.request(Method::GET, &retired).send().await?, 410).await?;
    json(
        frame
            .request(Method::POST, connection)
            .json(&json!({}))
            .send()
            .await?,
        200,
    )
    .await?;
    let identity = b.last()?;
    ensure!(
        identity["sub"] == user.as_str()
            && identity["admin"] == false
            && identity["business"].is_string()
            && b.proof().is_err()
            && identity["callers"] == json!([])
            && identity["effective_permissions"] == json!([]),
        "provider did not receive an isolated, signed command for the original user"
    );
    json(
        frame.request(Method::GET, "/_miy/api/probe").send().await?,
        200,
    )
    .await?;
    let a_proof = a.proof()?;
    json(h.call(&a_proof, &a).await?, 200).await?;
    json(
        b_frame
            .request(Method::GET, "/_miy/api/probe")
            .send()
            .await?,
        200,
    )
    .await?;
    let b_proof = b.proof()?;
    status(h.call(&b_proof, &a).await?, 403).await?;
    json(
        client
            .get(format!(
                "{portal}/api/v1/installations/{}/platform/directory",
                b.installation
            ))
            .bearer_auth(&b_proof)
            .send()
            .await?,
        200,
    )
    .await?;
    let users = json(
        frame
            .request(Method::GET, "/_miy/platform/directory")
            .send()
            .await?,
        200,
    )
    .await?;
    ensure!(
        users["users"].is_array(),
        "approved frame directory changed shape"
    );
    passed.push("a frame and its backend can call an approved same-environment search, never raw paths; another frame cannot reuse it and providers cannot forward their identity".into());

    // 4. Revocation: parent logout, frame revocation, use revocation, release change.
    let logout = status(
        client
            .post(format!("{dev_portal}/auth/logout"))
            .header(
                "cookie",
                format!(
                    "{}={}",
                    state
                        .auth
                        .cookie_name(auth::BrowserPurpose::DevPortal, "development"),
                    dev.cookie
                ),
            )
            .header("x-miy-csrf", &dev.csrf)
            .header("origin", dev_portal)
            .send()
            .await?,
        200,
    )
    .await;
    logout?;
    status(
        frame.request(Method::GET, "/_miy/api/probe").send().await?,
        401,
    )
    .await?;
    for (proof, target) in [(&a_proof, &a), (&b_proof, &b)] {
        let code = client
            .get(format!(
                "{portal}/api/v1/installations/{}/platform/directory",
                target.installation
            ))
            .bearer_auth(proof)
            .send()
            .await?
            .status()
            .as_u16();
        ensure!(
            matches!(code, 401 | 403),
            "continuation survived its parent logout: HTTP {code}"
        );
    }
    let remains: i64 = sqlx::query_scalar("SELECT count(*) FROM app_frame_sessions WHERE id=$1")
        .bind(frame.id)
        .fetch_one(&state.pool)
        .await?;
    ensure!(remains == 0, "logout kept the frame session");
    let dev = h.session(&user, auth::BrowserPurpose::DevPortal).await?;
    let frame = h.open(&dev, &a).await?;
    sqlx::query("UPDATE app_frame_sessions SET revoked_at=now() WHERE id=$1")
        .bind(frame.id)
        .execute(&state.pool)
        .await?;
    status(
        frame.request(Method::GET, "/_miy/api/probe").send().await?,
        401,
    )
    .await?;
    let frame = h.open(&dev, &a).await?;
    sqlx::query("DELETE FROM grants WHERE user_id=$1 AND app_id=$2")
        .bind(&user)
        .bind(&a.app)
        .execute(&state.pool)
        .await?;
    status(
        frame.request(Method::GET, "/_miy/api/probe").send().await?,
        403,
    )
    .await?;
    h.grant(&user, &a).await?;
    let frame = h.open(&dev, &a).await?;
    let next = Uuid::new_v4();
    sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest,business_contract) SELECT $1,app_id,'1.0.1',artifact_hash,manifest,business_contract FROM releases WHERE id=$2")
        .bind(next).bind(a.release).execute(&state.pool).await?;
    // The same import is carried into the next release, but old proof remains stale.
    json(
        frame.request(Method::GET, "/_miy/api/probe").send().await?,
        200,
    )
    .await?;
    let proof = a.proof()?;
    // Keep a previously validated context as an in-flight backend request would.
    let (principal, mut continuation) = crate::app_calls::authenticate(state, &proof)
        .await
        .map_err(|error| anyhow::anyhow!("continuation authentication failed: {}", error.code))?;
    sqlx::query("UPDATE installations SET release_id=$2 WHERE id=$1")
        .bind(a.installation)
        .bind(next)
        .execute(&state.pool)
        .await?;
    let changed = json(
        frame.request(Method::GET, "/_miy/api/probe").send().await?,
        409,
    )
    .await?;
    ensure!(
        changed["error"]["code"] == "release_changed_reload_required",
        "release change lost its reload code"
    );
    let before = (a.calls(), b.calls());
    for (method, path) in [
        (Method::HEAD, "/_miy/api/probe"),
        (Method::POST, "/_miy/api/probe"),
        (Method::GET, connection),
        (Method::HEAD, connection),
        (Method::POST, connection),
        (Method::GET, "/_miy/platform/directory"),
    ] {
        status(frame.request(method, path).send().await?, 409).await?;
    }
    ensure!(
        (a.calls(), b.calls()) == before,
        "an old frame reached a backend after its source release changed"
    );
    let before = b.calls();
    status(h.call(&proof, &a).await?, 403).await?;
    ensure!(
        b.calls() == before,
        "a continuation survived a source release change"
    );
    // Re-resolving a release cannot rebind the original frame.
    continuation.release_id = next;
    let rebound =
        crate::app_calls::require(state, &principal, &continuation, a.installation, &directory)
            .await;
    ensure!(
        rebound.is_err(),
        "a continuation rebound its original frame to another release"
    );
    let origin = continuation
        .origin
        .as_ref()
        .context("continuation without origin")?;
    for installation in [a.installation, b.installation] {
        let row = crate::domain::installation(state, &principal, installation)
            .await
            .map_err(|error| anyhow::anyhow!("installation lookup failed: {}", error.code))?;
        ensure!(
            crate::app_calls::identity(state, &principal, &row, None, Some(origin), true)
                .await
                .is_err(),
            "a frame origin was accepted for a different installation or release"
        );
    }
    // An explicitly reopened frame can use the replacement release and its
    // approvals. Rejecting old frames must not disable legitimate new requests.
    let replacement = h.open(&dev, &a).await?;
    ensure!(
        replacement.release == next,
        "new frame kept the old release"
    );
    for method in [Method::GET, Method::HEAD, Method::POST] {
        status(
            replacement
                .request(method, "/_miy/api/probe")
                .send()
                .await?,
            200,
        )
        .await?;
    }
    ensure!(
        a.last()?["release_id"] == json!(next),
        "new frame identity did not use its authenticated release"
    );
    let before = b.calls();
    json(
        replacement
            .request(Method::POST, connection)
            .json(&json!({}))
            .send()
            .await?,
        200,
    )
    .await?;
    ensure!(
        b.calls() == before + 1 && b.last()?["business"].is_string(),
        "replacement frame did not use its approved operation"
    );
    json(
        replacement
            .request(Method::GET, "/_miy/platform/directory")
            .send()
            .await?,
        200,
    )
    .await?;
    passed.push("source release changes refuse old frame API reads/writes, connections, directory and issued backend continuations; re-resolved callers cannot rebind the original frame, while a newly opened frame uses the replacement release and its approvals".into());

    for (method, expected_release) in [
        (Method::GET, a.release),
        (Method::HEAD, a.release),
        (Method::POST, a.release),
        (Method::POST, next),
    ] {
        release_change_during_request(state, &frame, &a, next, method, expected_release).await?;
    }
    passed.push("in-flight frame GET, HEAD and POST requests retain the authenticated release through body collection, refuse a concurrent release change and cannot adopt a replacement release through the write header".into());
    sqlx::query("UPDATE installations SET release_id=$2 WHERE id=$1")
        .bind(a.installation)
        .bind(a.release)
        .execute(&state.pool)
        .await?;
    passed.push("parent portal logout removes its frames and refuses their issued continuations; frame revocation, use revocation and a release change refuse the next frame request".into());

    // 5. Renewal: one-time, same frame, never extends it, only for its parent.
    let frame = h.open(&dev, &a).await?;
    let renew_code = |portal: &PortalSession, id: Uuid| {
        let cookie = format!(
            "{}={}",
            state
                .auth
                .cookie_name(auth::BrowserPurpose::DevPortal, "development"),
            portal.cookie
        );
        client
            .post(format!("{}/api/v1/app-frames/{id}/renew", portal.origin))
            .header("cookie", cookie)
            .header("origin", &portal.origin)
            .header("x-miy-csrf", &portal.csrf)
            .send()
    };
    let other = h.session(&user, auth::BrowserPurpose::DevPortal).await?;
    status(renew_code(&other, frame.id).await?, 404).await?;
    let renewal = json(renew_code(&dev, frame.id).await?, 200).await?;
    let renewal = renewal["code"].as_str().context("renew code")?.to_owned();
    let exchange = |code: &str, origin: &str| {
        frame
            .raw(Method::POST, "/_miy/renew")
            .header("origin", origin)
            .json(&json!({"code":code}))
            .send()
    };
    status(exchange(&renewal, &dev.origin).await?, 403).await?;
    let token = json(exchange(&renewal, &frame.origin).await?, 200).await?;
    status(exchange(&renewal, &frame.origin).await?, 401).await?;
    let renewed = token["token"].as_str().context("renewed token")?;
    ensure!(renewed != frame.token, "renew kept the old token");
    status(
        frame.request(Method::GET, "/_miy/api/probe").send().await?,
        401,
    )
    .await?;
    json(
        frame
            .raw(Method::GET, "/_miy/api/probe")
            .bearer_auth(renewed)
            .header("sec-fetch-site", "same-origin")
            .send()
            .await?,
        200,
    )
    .await?;
    let (token_end, frame_end): (chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>) =
        sqlx::query_as("SELECT token_expires_at,expires_at FROM app_frame_sessions WHERE id=$1")
            .bind(frame.id)
            .fetch_one(&state.pool)
            .await?;
    ensure!(
        token_end <= frame_end
            && frame.bootstrap["frameExpiresAt"]
                .as_str()
                .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
                .is_some_and(|v| v.timestamp() == frame_end.timestamp()),
        "renewal extended the frame"
    );
    passed.push("renew codes come only from the frame's own parent session, are exchanged once on the frame origin, rotate the token and never extend the frame".into());

    // 6. Assets: the frame's capability, current use and release, authorized 304.
    let frame = h.open(&dev, &a).await?;
    let asset = format!("{}remoteEntry.js", frame.asset_base);
    let response = status(
        frame
            .raw(Method::GET, &asset)
            .header("sec-fetch-site", "same-origin")
            .send()
            .await?,
        200,
    )
    .await?;
    let etag = response
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .context("asset without etag")?
        .to_owned();
    ensure!(
        response
            .headers()
            .get("cache-control")
            .is_some_and(|v| v == "private, no-cache")
            && !response
                .headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .contains("sandbox"),
        "frame asset cache or execution policy changed"
    );
    ensure!(
        response.text().await? == "export const frameProbe = true;\n",
        "frame asset changed"
    );
    status(
        frame
            .raw(Method::GET, &asset)
            .header("sec-fetch-site", "same-origin")
            .header("if-none-match", &etag)
            .send()
            .await?,
        304,
    )
    .await?;
    for (target, path, site) in [
        (
            &frame,
            format!("/_miy/a/{}/ui/remoteEntry.js", auth::random()),
            "same-origin",
        ),
        (&b_frame, asset.clone(), "same-origin"),
        (&frame, asset.clone(), "cross-site"),
        (
            &frame,
            format!("{}../{}/ui/remoteEntry.js", frame.asset_base, a.artifact),
            "same-origin",
        ),
    ] {
        status(
            target
                .raw(Method::GET, &path)
                .header("sec-fetch-site", site)
                .send()
                .await?,
            404,
        )
        .await?;
    }
    sqlx::query("DELETE FROM grants WHERE user_id=$1 AND app_id=$2")
        .bind(&user)
        .bind(&a.app)
        .execute(&state.pool)
        .await?;
    let refused = frame
        .raw(Method::GET, &asset)
        .header("sec-fetch-site", "same-origin")
        .header("if-none-match", &etag)
        .send()
        .await?
        .status()
        .as_u16();
    ensure!(
        refused == 403,
        "revoked use still received the asset or 304: HTTP {refused}"
    );
    h.grant(&user, &a).await?;
    passed.push("frame assets need the frame's capability on its own origin with same-origin Fetch Metadata; conditional requests are authorized before 304 and use revocation refuses cached revalidation".into());

    // 7. Frame document and listener headers.
    let launch = json(
        launch_code(
            client,
            state,
            &dev,
            auth::BrowserPurpose::DevPortal,
            a.installation,
        )
        .await?,
        200,
    )
    .await?;
    let page = status(
        submit_launch(
            client,
            address,
            &frame.origin,
            Some(&dev.origin),
            launch["code"].as_str().context("code")?,
        )
        .await?,
        200,
    )
    .await?;
    let header = |name: &str| {
        page.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let csp = header("content-security-policy").unwrap_or_default();
    ensure!(
        csp.contains(&format!("frame-ancestors {}", dev.origin))
            && csp.contains("script-src 'self'")
            && !csp.contains("unsafe-eval")
            && header("x-frame-options").is_none()
            && header("cache-control").as_deref() == Some("no-store")
            && header("referrer-policy").as_deref() == Some("no-referrer"),
        "frame document headers changed"
    );
    status(
        frame
            .raw(Method::GET, "/_miy/relaunch.js")
            .header("sec-fetch-site", "same-origin")
            .header("service-worker", "script")
            .send()
            .await?,
        403,
    )
    .await?;
    for path in ["/", "/api/v1/me", "/auth/login", "/_miy/unknown"] {
        status(frame.request(Method::GET, path).send().await?, 404).await?;
    }
    passed.push("frame documents allow only their portal as ancestor without X-Frame-Options, are not stored and send no referrer; frames refuse service workers and serve no other Core route".into());

    // 8. Portal cookies no longer reach app code or data; CLI bearers still do.
    let cookie = format!(
        "{}={}",
        state
            .auth
            .cookie_name(auth::BrowserPurpose::DevPortal, "development"),
        dev.cookie
    );
    for path in [
        format!("/api/v1/installations/{}/api/probe", a.installation),
        format!(
            "/api/v1/installations/{}/connections/{b_id}/api/probe",
            a.installation
        ),
        format!(
            "/api/v1/installations/{}/platform/directory",
            a.installation
        ),
        format!("/artifacts/{}/ui/remoteEntry.js", a.artifact),
    ] {
        status(
            client
                .get(format!("{dev_portal}{path}"))
                .header("cookie", &cookie)
                .send()
                .await?,
            403,
        )
        .await?;
    }
    let session = Uuid::new_v4();
    let access = format!("miy_access_{}", auth::random());
    sqlx::query("INSERT INTO cli_sessions(id,user_id,client_id,client_name) VALUES($1,$2,$3,'Frame regression')")
        .bind(session).bind(&user).bind(Uuid::new_v4()).execute(&state.pool).await?;
    sqlx::query("INSERT INTO cli_access_tokens(token_hash,session_id,expires_at) VALUES($1,$2,now()+interval '10 minutes')")
        .bind(hash(&access)).bind(session).execute(&state.pool).await?;
    json(
        client
            .get(format!(
                "{portal}/api/v1/installations/{}/api/probe",
                a.installation
            ))
            .bearer_auth(&access)
            .send()
            .await?,
        200,
    )
    .await?;
    passed.push("portal cookie sessions no longer reach app APIs, connections, directory or UI artifacts; CLI bearers keep the published Core address".into());

    // 9. A removed installation's origin stops resolving and is never reassigned.
    let c_frame = h.open(&dev, &c).await?;
    sqlx::query("UPDATE app_frame_origins SET installation_id=NULL WHERE origin=$1")
        .bind(&c_frame.origin)
        .execute(&state.pool)
        .await?;
    status(
        c_frame
            .request(Method::GET, "/_miy/platform/directory")
            .send()
            .await?,
        404,
    )
    .await?;
    h.grant(&user, &d).await?;
    let d_frame = h.open(&dev, &d).await?;
    let taken: Vec<String> = sqlx::query_scalar("SELECT origin FROM app_frame_origins")
        .fetch_all(&state.pool)
        .await?;
    ensure!(
        d_frame.origin != c_frame.origin
            && taken.iter().filter(|o| **o == d_frame.origin).count() == 1,
        "a removed installation's frame origin was handed to another installation"
    );
    passed.push("a removed installation's frame origin stops resolving and is never handed to another installation".into());

    // 10. An exhausted port pool refuses launches explicitly, never sharing origins.
    let prefix = d_frame
        .origin
        .rsplit_once(':')
        .context("pool origin port")?
        .0
        .to_owned();
    let filled = sqlx::query("INSERT INTO app_frame_origins(origin,port) SELECT $1||':'||p,p FROM generate_series(1,65535) p WHERE p BETWEEN 47100 AND 47399 ON CONFLICT DO NOTHING")
        .bind(&prefix)
        .execute(&state.pool)
        .await?
        .rows_affected();
    h.grant(&user, &e).await?;
    let exhausted = json(
        launch_code(
            client,
            state,
            &dev,
            auth::BrowserPurpose::DevPortal,
            e.installation,
        )
        .await?,
        503,
    )
    .await?;
    ensure!(
        exhausted["error"]["code"] == "app_frame_origin_pool_exhausted",
        "pool exhaustion lost its stable code"
    );
    sqlx::query("DELETE FROM app_frame_origins WHERE installation_id IS NULL AND port BETWEEN 47100 AND 47399 AND origin<>$1")
        .bind(&c_frame.origin)
        .execute(&state.pool)
        .await?;
    let e_frame = h.open(&dev, &e).await?;
    ensure!(
        filled > 0 && e_frame.origin != c_frame.origin,
        "the pool did not recover or reused a removed origin"
    );
    passed.push("an exhausted frame port pool refuses launches with app_frame_origin_pool_exhausted instead of sharing an origin, and recovers when ports are free".into());

    // 11. A stopped Docker app refuses launches; a UI-only validation fixture (a
    //     release without an image) opens without a runtime, its API still needs one.
    h.grant(&user, &f).await?;
    sqlx::query("UPDATE releases SET image_id='sha256:'||repeat('0',64) WHERE id=$1")
        .bind(f.release)
        .execute(&state.pool)
        .await?;
    sqlx::query(
        "UPDATE installations SET runtime_status='stopped',desired_state='stopped' WHERE id=$1",
    )
    .bind(f.installation)
    .execute(&state.pool)
    .await?;
    let stopped = json(
        launch_code(
            client,
            state,
            &dev,
            auth::BrowserPurpose::DevPortal,
            f.installation,
        )
        .await?,
        503,
    )
    .await?;
    ensure!(
        stopped["error"]["code"] == "app_runtime_not_running",
        "a stopped Docker app was launched"
    );
    sqlx::query("UPDATE releases SET image_id=NULL WHERE id=$1")
        .bind(f.release)
        .execute(&state.pool)
        .await?;
    let f_frame = h.open(&dev, &f).await?;
    let refused = json(
        f_frame
            .request(Method::GET, "/_miy/api/probe")
            .send()
            .await?,
        503,
    )
    .await?;
    ensure!(
        refused["error"]["code"] == "app_runtime_not_running" && f.calls() == 0,
        "a fixture frame reached a runtime that is not running"
    );
    passed.push("a stopped Docker app refuses frame launches; a UI-only validation fixture opens in its frame without a runtime and its API calls still refuse".into());

    // 12. The worker prunes expired frame credentials and keeps live frames.
    sqlx::query("UPDATE app_frame_sessions SET created_at=created_at-interval '10 hours',expires_at=expires_at-interval '10 hours',token_expires_at=token_expires_at-interval '10 hours' WHERE id=$1")
        .bind(f_frame.id)
        .execute(&state.pool)
        .await?;
    crate::app_frames::prune(&state.pool).await?;
    let left: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM app_frame_sessions WHERE id=ANY($1)")
        .bind(vec![f_frame.id, e_frame.id])
        .fetch_all(&state.pool)
        .await?;
    let stale_codes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM app_frame_codes WHERE expires_at < now() - interval '1 hour'",
    )
    .fetch_one(&state.pool)
    .await?;
    ensure!(
        left == vec![e_frame.id] && stale_codes == 0,
        "expired frame credentials were kept or a live frame was pruned"
    );
    status(
        f_frame
            .request(Method::GET, "/_miy/platform/directory")
            .send()
            .await?,
        401,
    )
    .await?;
    passed.push("the worker prunes expired frame sessions and codes, keeps live frames, and a pruned frame's token is refused".into());

    download_links(&mut h, &suffix).await?;
    passed.push("download links: only a request its own frame started gets one, and only for an app that answers file access; the frame origin streams the file whole or by one range, refuses another site and unsatisfiable ranges, asks the app before sending and stops when the frame ends".into());

    steward_nominations(&mut h, &suffix).await?;
    passed.push("installation stewards: console nomination, direct nominee-only proof, active roster blocks recovery, acknowledgement retries and separate app admission".into());

    frame_permissions(&mut h, &suffix).await?;
    passed.push("frame launches delegate only declared browser features, respect explicit exclusions and do not grant backend access".into());

    frame_limit(&mut h, &suffix).await?;
    passed.push("ten account-wide slots include pending openings; concurrent launches preserve existing frames and only the issuing portal can release its slot".into());

    live_connections(&mut h, &suffix).await?;
    passed.push("live connections: only the frame's own Origin upgrades, the frame token arrives in the first message, the app receives the person's signed identity and both directions relay, a bad first message closes with 4400 and losing use closes with 4403".into());
    Ok(passed)
}

async fn steward_nominations(h: &mut Harness<'_>, suffix: &str) -> Result<()> {
    use auth::BrowserPurpose::{Console, DevPortal};
    let perms = vec!["platform:stewards:claim".to_owned()];
    let app = h.app(&format!("steward-{suffix}"), &perms).await?;
    let alice = h.user().await?;
    let bob = h.user().await?;
    let admin = h.user().await?;
    sqlx::query("UPDATE users SET admin=true WHERE id=$1")
        .bind(&admin)
        .execute(&h.state.pool)
        .await?;
    let console = h.session(&admin, Console).await?;
    let console_path = format!(
        "{}/api/v1/installations/{}/steward-assignment",
        h.state.auth.console_origin, app.installation
    );
    let nominate = |subject: &str, previous: &Value, reason: Option<&str>| {
        h.client
            .put(&console_path)
            .header(
                "cookie",
                format!(
                    "{}={}",
                    h.state.auth.cookie_name(Console, "development"),
                    console.cookie
                ),
            )
            .header("origin", &h.state.auth.console_origin)
            .header("x-miy-csrf", &console.csrf)
            .json(&json!({"subjectId":subject,"expectedAssignmentId":previous,"reason":reason}))
    };
    status(nominate(&alice, &Value::Null, None).send().await?, 403).await?;
    h.approve(&app, &perms).await?;
    status(
        nominate(
            &alice,
            &Value::Null,
            Some("Recovery before first nomination"),
        )
        .send()
        .await?,
        400,
    )
    .await?;
    let first = json(nominate(&alice, &Value::Null, None).send().await?, 200).await?["id"].clone();
    status(nominate(&bob, &Value::Null, None).send().await?, 409).await?;
    let session = h.session(&alice, DevPortal).await?;
    status(
        launch_code(h.client, h.state, &session, DevPortal, app.installation).await?,
        403,
    )
    .await?;
    h.grant(&alice, &app).await?;
    h.grant(&bob, &app).await?;
    let frame = h.open(&session, &app).await?;
    status(
        frame.request(Method::GET, "/_miy/api/probe").send().await?,
        200,
    )
    .await?;
    let proof = app.proof()?;
    let path = format!(
        "{}/api/v1/installations/{}/platform/steward-assignment",
        h.portal, app.installation
    );
    let get = |proof: &str| h.client.get(&path).bearer_auth(proof);
    let claim = |proof: &str, id: &Value, users: &[&str]| {
        h.client
            .post(&path)
            .bearer_auth(proof)
            .json(&json!({"assignmentId":id,"stewards":users}))
    };
    let confirm = |proof: &str, id: &Value| {
        h.client
            .post(format!("{path}/applied"))
            .bearer_auth(proof)
            .json(&json!({"assignmentId":id}))
    };
    ensure!(json(get(&proof).send().await?, 200).await? == json!({"assignmentId":first}));
    status(confirm(&proof, &first).send().await?, 409).await?;
    status(claim(&proof, &first, &[]).send().await?, 200).await?;
    for _ in 0..2 {
        status(confirm(&proof, &first).send().await?, 200).await?;
    }
    ensure!(json(get(&proof).send().await?, 200).await? == json!({"assignmentId":null}));
    let second = json(
        nominate(&bob, &first, Some("Recovery test")).send().await?,
        200,
    )
    .await?["id"]
        .clone();
    status(claim(&proof, &second, &[]).send().await?, 403).await?;
    let bob_session = h.session(&bob, DevPortal).await?;
    let bob_frame = h.open(&bob_session, &app).await?;
    status(
        bob_frame
            .request(Method::GET, "/_miy/api/probe")
            .send()
            .await?,
        200,
    )
    .await?;
    let other = app.proof()?;
    status(claim(&other, &second, &[&alice]).send().await?, 409).await?;
    sqlx::query("UPDATE users SET enabled=false WHERE id=$1")
        .bind(&alice)
        .execute(&h.state.pool)
        .await?;
    let recovery = json(
        nominate(&bob, &second, Some("Previous steward disabled"))
            .send()
            .await?,
        200,
    )
    .await?["id"]
        .clone();
    status(claim(&other, &recovery, &[&alice]).send().await?, 200).await?;
    status(confirm(&other, &recovery).send().await?, 200).await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit WHERE action='steward.applied' AND target LIKE $1",
    )
    .bind(format!("installation:{}:%", app.installation))
    .fetch_one(&h.state.pool)
    .await?;
    ensure!(
        count == 2,
        "acknowledgement must audit each applied assignment once"
    );
    Ok(())
}

/// Download links (M10): the owning app's backend, inside a request that its
/// frame started, gets a short-lived link; the frame origin serves the bytes
/// (one range at most) after rechecking the frame, use, approval, the file and
/// the app's own answer. Another origin, a denial or an ended frame refuse.
async fn download_links(h: &mut Harness<'_>, suffix: &str) -> Result<()> {
    let read = vec!["platform:files:read".to_owned()];
    let app = h.app(&format!("frame-files-{suffix}"), &read).await?;
    h.approve(&app, &read).await?;
    let set_access = |answer: &'static str| {
        let (pool, release) = (h.state.pool.clone(), app.release);
        async move {
            sqlx::query("UPDATE releases SET manifest=manifest||$2 WHERE id=$1")
                .bind(release)
                .bind(
                    json!({"platformEndpoints": {"fileAccess": format!("/file-access-{answer}")}}),
                )
                .execute(&pool)
                .await
        }
    };
    let user = h.user().await?;
    h.grant(&user, &app).await?;
    let portal = h.session(&user, auth::BrowserPurpose::DevPortal).await?;
    let bytes: &[u8] = b"0123456789";
    let file = Uuid::new_v4();
    sqlx::query("INSERT INTO app_files(id,installation_id,request_id,created_by,input_hash,name,mime,size,sha256,status,received) VALUES($1,$2,$3,$4,'download-fixture','보고서.bin','application/octet-stream',10,$5,'ready',10)")
        .bind(file).bind(app.installation).bind(Uuid::new_v4()).bind(&user).bind(hash(bytes))
        .execute(&h.state.pool).await?;
    let directory = h
        .state
        .artifacts
        .join(".files")
        .join(app.installation.to_string());
    tokio::fs::create_dir_all(&directory).await?;
    tokio::fs::write(directory.join(format!("{file}.blob")), bytes).await?;
    let frame = h.open(&portal, &app).await?;
    status(
        frame.request(Method::GET, "/_miy/api/probe").send().await?,
        200,
    )
    .await?;
    let proof = app.proof()?;
    let issue = |body: Value| {
        h.client
            .post(format!(
                "{}/api/v1/installations/{}/platform/files/{file}/download",
                h.portal, app.installation
            ))
            .bearer_auth(&proof)
            .header("x-miy-release", app.release.to_string())
            .json(&body)
    };
    // Without the app's file-access endpoint no link is issued.
    status(issue(json!({})).send().await?, 409).await?;
    set_access("allow").await?;
    status(issue(json!({"reference": "doc:1"})).send().await?, 409).await?;
    let link: Value = status(issue(json!({})).send().await?, 200)
        .await?
        .json()
        .await?;
    let url = link["url"].as_str().context("download url")?.to_owned();
    ensure!(
        url.starts_with("/_miy/downloads/") && url.len() == "/_miy/downloads/".len() + 43,
        "the download link is not a frame-relative token path"
    );
    let fetch = |range: Option<&str>, site: &str| {
        let mut request = frame.raw(Method::GET, &url).header("sec-fetch-site", site);
        if let Some(range) = range {
            request = request.header("range", range);
        }
        request
    };
    let whole = status(fetch(None, "same-origin").send().await?, 200).await?;
    let disposition = whole
        .headers()
        .get("content-disposition")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let ranges = whole
        .headers()
        .get("accept-ranges")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let body = whole.bytes().await?;
    let part = status(fetch(Some("bytes=2-4"), "same-origin").send().await?, 206).await?;
    let content_range = part
        .headers()
        .get("content-range")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let part_body = part.bytes().await?;
    status(
        fetch(Some("bytes=100-200"), "same-origin").send().await?,
        416,
    )
    .await?;
    status(fetch(None, "cross-site").send().await?, 404).await?;
    ensure!(
        body.as_ref() == bytes
            && disposition.starts_with("attachment")
            && ranges == "bytes"
            && part_body.as_ref() == b"234"
            && content_range == "bytes 2-4/10",
        "the frame download did not stream the file whole and by range"
    );
    let status_path = format!("{url}/status");
    let current_status = || frame.request(Method::GET, &status_path).send();
    status(
        frame
            .raw(Method::GET, &status_path)
            .header("sec-fetch-site", "same-origin")
            .send()
            .await?,
        401,
    )
    .await?;
    let pending: Value = status(current_status().await?, 200).await?.json().await?;
    ensure!(pending["status"] == "pending");
    let tracked_path = format!("{url}?track=1");
    let downloaded = status(
        frame
            .raw(Method::GET, &tracked_path)
            .header("sec-fetch-site", "same-origin")
            .send()
            .await?,
        200,
    )
    .await?
    .bytes()
    .await?;
    let sent: Value = status(current_status().await?, 200).await?.json().await?;
    ensure!(downloaded.as_ref() == bytes && sent["status"] == "sent");
    let other_frame = h.open(&portal, &app).await?;
    status(
        other_frame
            .request(Method::GET, &status_path)
            .send()
            .await?,
        404,
    )
    .await?;
    // The app's own answer decides at send time; an ended frame ends the link.
    set_access("deny").await?;
    status(fetch(None, "same-origin").send().await?, 403).await?;
    set_access("allow").await?;
    status(fetch(None, "same-origin").send().await?, 200).await?;
    sqlx::query("UPDATE app_frame_sessions SET revoked_at=clock_timestamp() WHERE id=$1")
        .bind(frame.id)
        .execute(&h.state.pool)
        .await?;
    status(fetch(None, "same-origin").send().await?, 404).await?;
    Ok(())
}

/// Declared browser features start enabled, stay scoped to the frame origin
/// and can still be blocked independently of backend permissions.
async fn frame_permissions(h: &mut Harness<'_>, suffix: &str) -> Result<()> {
    let requested = vec![
        "frame:clipboard-write".to_owned(),
        "frame:fullscreen".to_owned(),
        "frame:microphone".to_owned(),
        "frame:camera".to_owned(),
        "frame:display-capture".to_owned(),
        "frame:geolocation".to_owned(),
        "platform:directory:read".to_owned(),
        "platform:files:write".to_owned(),
    ];
    let app = h.app(&format!("frame-allow-{suffix}"), &requested).await?;
    let user = h.user().await?;
    h.grant(&user, &app).await?;
    let portal = h.session(&user, auth::BrowserPurpose::DevPortal).await?;
    let before: Value = status(
        launch_code(
            h.client,
            h.state,
            &portal,
            auth::BrowserPurpose::DevPortal,
            app.installation,
        )
        .await?,
        200,
    )
    .await?
    .json()
    .await?;
    ensure!(
        before["allow"]
            == json!([
                "camera",
                "clipboard-write",
                "display-capture",
                "fullscreen",
                "geolocation",
                "microphone"
            ])
    );
    ensure!(
        crate::permissions::effective(&h.state.pool, app.installation, app.release)
            .await
            .is_ok_and(|permissions| permissions.is_empty())
    );
    let document = status(
        submit_launch(
            h.client,
            h.address,
            before["frameOrigin"].as_str().unwrap(),
            Some(&portal.origin),
            before["code"].as_str().unwrap(),
        )
        .await?,
        200,
    )
    .await?;
    let policy = document.headers()["permissions-policy"].to_str()?;
    for feature in ["microphone", "camera", "display-capture", "geolocation"] {
        ensure!(
            policy
                .split(", ")
                .any(|rule| rule == format!("{feature}=(self)"))
        );
    }
    ensure!(policy.contains("clipboard-read=()") && !policy.contains('*'));
    h.approve(&app, &requested[..1]).await?;
    let after: Value = status(
        launch_code(
            h.client,
            h.state,
            &portal,
            auth::BrowserPurpose::DevPortal,
            app.installation,
        )
        .await?,
        200,
    )
    .await?
    .json()
    .await?;
    ensure!(
        after["allow"] == json!(["clipboard-write"]),
        "an explicit exclusion must override the browser feature default"
    );
    let frame = h.open(&portal, &app).await?;
    let features = |session: &PortalSession| {
        h.client
            .get(format!("{}/api/v1/app-frames/{}", session.origin, frame.id))
            .header(
                "cookie",
                format!(
                    "{}={}",
                    h.state
                        .auth
                        .cookie_name(auth::BrowserPurpose::DevPortal, "development"),
                    session.cookie
                ),
            )
            .header("sec-fetch-site", "same-origin")
            .send()
    };
    let recheck = status(features(&portal).await?, 200).await?;
    ensure!(recheck.headers()["cache-control"] == "no-store");
    ensure!(recheck.json::<Value>().await? == json!({"allow":["clipboard-write"]}));
    let other_session = h.session(&user, auth::BrowserPurpose::DevPortal).await?;
    status(features(&other_session).await?, 404).await?;
    h.approve(&app, &[]).await?;
    let revoked = status(features(&portal).await?, 200).await?;
    ensure!(revoked.json::<Value>().await? == json!({"allow":[]}));
    Ok(())
}

/// Main frames, side panels and other tabs share one per-person limit; the
/// existing frames survive when another launch is refused.
async fn frame_limit(h: &mut Harness<'_>, suffix: &str) -> Result<()> {
    let app = h.app(&format!("frame-limit-{suffix}"), &[]).await?;
    let user = h.user().await?;
    h.grant(&user, &app).await?;
    let portal = h.session(&user, auth::BrowserPurpose::DevPortal).await?;
    let mut frames = Vec::new();
    for _ in 0..10 {
        frames.push(h.open(&portal, &app).await?);
    }
    let live: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM app_frame_sessions WHERE user_id=$1 AND revoked_at IS NULL ORDER BY created_at",
    )
    .bind(&user)
    .fetch_all(&h.state.pool)
    .await?;
    let expected: Vec<Uuid> = frames.iter().map(|frame| frame.id).collect();
    ensure!(live == expected, "an existing frame lost its slot");
    let issue = || {
        launch_code(
            h.client,
            h.state,
            &portal,
            auth::BrowserPurpose::DevPortal,
            app.installation,
        )
    };
    status(issue().await?, 409).await?;
    let other = h.session(&user, auth::BrowserPurpose::DevPortal).await?;
    let close = |session: &PortalSession, id: Uuid| {
        h.client
            .delete(format!("{}/api/v1/app-frames/{id}", session.origin))
            .header(
                "cookie",
                format!(
                    "{}={}",
                    h.state
                        .auth
                        .cookie_name(auth::BrowserPurpose::DevPortal, "development"),
                    session.cookie
                ),
            )
            .header("origin", &session.origin)
            .header("x-miy-csrf", &session.csrf)
    };
    status(close(&other, frames[9].id).send().await?, 204).await?;
    let revoked = |id| {
        sqlx::query_scalar::<_, bool>(
            "SELECT revoked_at IS NOT NULL FROM app_frame_sessions WHERE id=$1",
        )
        .bind(id)
        .fetch_one(&h.state.pool)
    };
    ensure!(
        !revoked(frames[9].id).await?,
        "another portal closed a frame it did not own"
    );
    status(close(&portal, frames[9].id).send().await?, 204).await?;
    status(close(&portal, frames[9].id).send().await?, 204).await?;
    ensure!(
        revoked(frames[9].id).await?,
        "closing the frame did not release its slot"
    );
    let (first, second) = tokio::try_join!(issue(), issue())?;
    let (accepted, denied) = if first.status().is_success() {
        (first, second)
    } else {
        (second, first)
    };
    status(denied, 409).await?;
    let pending: AppFrameLaunch = accepted.error_for_status()?.json().await?;
    ensure!(!revoked(frames[0].id).await?, "oldest frame was evicted");
    status(close(&portal, pending.frame_id).send().await?, 204).await?;
    let canceled = submit_launch(
        h.client,
        h.address,
        &pending.frame_origin,
        Some(&portal.origin),
        &pending.code,
    )
    .await?;
    ensure!(
        !canceled.text().await?.contains("miy-frame-bootstrap"),
        "a canceled launch still opened a frame"
    );
    Ok(())
}

async fn live_connections(h: &mut Harness<'_>, suffix: &str) -> Result<()> {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
    let app = h.app(&format!("frame-live-{suffix}"), &[]).await?;
    let user = h.user().await?;
    h.grant(&user, &app).await?;
    let portal = h.session(&user, auth::BrowserPurpose::DevPortal).await?;
    let frame = h.open(&portal, &app).await?;
    let connect = |origin: &str| -> Result<_> {
        let mut request = format!("{}/_miy/live", frame.address.replacen("http", "ws", 1))
            .into_client_request()?;
        request.headers_mut().insert("host", frame.host.parse()?);
        request.headers_mut().insert("origin", origin.parse()?);
        Ok(request)
    };
    // Another origin never upgrades.
    let refused = tokio_tungstenite::connect_async(connect("https://elsewhere.example")?).await;
    ensure!(
        refused.is_err(),
        "a live connection upgraded for another origin"
    );
    // A first message that is not the frame token closes the connection.
    let (mut socket, _) = tokio_tungstenite::connect_async(connect(&frame.origin)?).await?;
    socket
        .send(Message::Text(
            r#"{"type":"auth","token":"miy_frame_not-a-token"}"#.into(),
        ))
        .await?;
    let code = loop {
        match tokio::time::timeout(std::time::Duration::from_secs(10), socket.next()).await? {
            Some(Ok(Message::Close(frame))) => break frame.map(|f| u16::from(f.code)),
            Some(Ok(_)) => continue,
            _ => break None,
        }
    };
    ensure!(
        code == Some(crate::live::close::BAD_AUTH),
        "a bad first message did not close with 4400"
    );
    // The real token: ready, then the app answers as the person.
    let (mut socket, _) = tokio_tungstenite::connect_async(connect(&frame.origin)?).await?;
    socket
        .send(Message::Text(
            json!({"type":"auth","token":frame.token})
                .to_string()
                .into(),
        ))
        .await?;
    let first = tokio::time::timeout(std::time::Duration::from_secs(10), socket.next()).await?;
    ensure!(
        matches!(&first, Some(Ok(Message::Text(text))) if text.as_str() == r#"{"type":"miy.ready"}"#),
        "the live connection did not report ready"
    );
    socket.send(Message::Text("hello".into())).await?;
    let echo = tokio::time::timeout(std::time::Duration::from_secs(10), socket.next()).await?;
    let echo: Value = match echo {
        Some(Ok(Message::Text(text))) => serde_json::from_str(text.as_str())?,
        _ => anyhow::bail!("the app's answer did not come back"),
    };
    ensure!(
        echo == json!({"echo":"hello","sub":user}),
        "the relay changed the message or the identity"
    );
    // Losing use closes the connection at the next recheck.
    sqlx::query("DELETE FROM grants WHERE user_id=$1 AND app_id=$2")
        .bind(&user)
        .bind(&app.app)
        .execute(&h.state.pool)
        .await?;
    let code = loop {
        match tokio::time::timeout(
            crate::live::RECHECK + std::time::Duration::from_secs(15),
            socket.next(),
        )
        .await?
        {
            Some(Ok(Message::Close(frame))) => break frame.map(|f| u16::from(f.code)),
            Some(Ok(_)) => continue,
            _ => break None,
        }
    };
    ensure!(
        code == Some(crate::live::close::ACCESS_REVOKED),
        "losing use did not close the live connection with 4403"
    );
    Ok(())
}
