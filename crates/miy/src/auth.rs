pub use crate::identity::{cookie, development_profile, random};
use crate::{
    State,
    contract::hash,
    http::{ApiError, ApiResult},
};
use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, OsRng, rand_core::RngCore},
};
use axum::http::HeaderMap;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{Duration, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, jwk::JwkSet};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use url::Url;

/// Set only by the session verifier, the frame gateway or a stored continuation.
/// A frame must prove its live, unswitched parent and can use only its own app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserSource {
    Direct,
    Frame(uuid::Uuid),
}

#[derive(Clone, Debug)]
pub struct Principal {
    pub browser_source: Option<BrowserSource>,
    pub browser_purpose: Option<BrowserPurpose>,
    pub preview_login: Option<uuid::Uuid>,
    pub cli_session_id: Option<uuid::Uuid>,
    pub delegation_id: Option<uuid::Uuid>,
    pub id: String,
    pub scopes: Vec<String>,
    pub csrf: Option<String>,
    pub development: bool,
}

impl Principal {
    pub fn verified_browser(&self) -> bool {
        self.browser_source == Some(BrowserSource::Direct)
            && self.browser_purpose.is_some()
            && self.csrf.is_some()
            && !self.development
            && self.preview_login.is_none()
            && self.cli_session_id.is_none()
            && self.delegation_id.is_none()
    }

    pub fn frame_id(&self) -> Option<uuid::Uuid> {
        match self.browser_source {
            Some(BrowserSource::Frame(id))
                if !self.development
                    && self.csrf.is_none()
                    && self.preview_login.is_none()
                    && self.cli_session_id.is_none()
                    && self.delegation_id.is_none() =>
            {
                Some(id)
            }
            _ => None,
        }
    }

    pub fn direct_portal(&self, env: &str) -> bool {
        self.verified_browser()
            && self.browser_purpose.and_then(BrowserPurpose::environment) == Some(env)
            && self.scopes.iter().any(|s| s == "miy.dev")
    }
}

/// Set by a fixed core listener, never by Host, forwarded headers or app input.
/// Business apps run on two portals: `Portal` (prod only) and `DevPortal` (dev
/// only), so unapproved dev code never shares a JavaScript origin with prod apps.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserPurpose {
    Portal,
    DevPortal,
    Console,
}

#[derive(Clone, Copy, PartialEq)]
pub enum LoginAction {
    SignIn,
    Reauthenticate,
    CheckSession,
    ChangePassword,
}

// A background SSO check in another tab must not replace an interactive login
// or a simultaneous check. The random state is still bound to its browser,
// listener, PKCE verifier and exact callback in login_flows.
pub fn login_cookie_kind(state: &str) -> String {
    if state.starts_with("sso.") {
        format!("sso_{}", hash(state))
    } else {
        "login".into()
    }
}

impl BrowserPurpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Portal => "portal",
            Self::DevPortal => "dev_portal",
            Self::Console => "console",
        }
    }
    /// A business-app portal: it may only use apps, never manage them.
    pub fn portal(self) -> bool {
        match self {
            Self::Portal | Self::DevPortal => true,
            Self::Console => false,
        }
    }
    /// The only app environment a portal may use; the console runs no apps.
    pub fn environment(self) -> Option<&'static str> {
        match self {
            Self::Portal => Some("prod"),
            Self::DevPortal => Some("dev"),
            Self::Console => None,
        }
    }
}
#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    introspection_endpoint: String,
    jwks_uri: String,
    end_session_endpoint: String,
}
#[derive(Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    pub expires_in: i64,
}
#[derive(Deserialize)]
struct Claims {
    sub: String,
    iat: Option<i64>,
    sid: Option<String>,
    auth_time: Option<i64>,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    nonce: String,
}
#[derive(Deserialize)]
struct Introspection {
    active: bool,
    #[serde(default)]
    sub: String,
}
pub struct Auth {
    pub origin: String,
    pub console_origin: String,
    pub dev_portal_origin: String,
    pub issuer: String,
    pub development_origin: String,
    pub development_login: bool,
    /// Per-installation business app frame origins (`app_frames`).
    pub frames: crate::app_frames::Config,
    pub codex_launcher: Option<crate::workspaces::CodexLauncher>,
    /// Sign-in account administration for account links; absent unless configured.
    pub accounts: Option<crate::accounts::IdentityAdmin>,
    client: reqwest::Client,
    discovery: Discovery,
    web_secret: String,
    resource_secret: String,
    jwks: tokio::sync::Mutex<(JwkSet, Option<std::time::Instant>)>,
}

pub fn encrypt(value: &str) -> anyhow::Result<String> {
    let key = hex::decode(std::env::var("MIY_ENCRYPTION_KEY")?)?;
    let cipher =
        Aes256Gcm::new_from_slice(&key).map_err(|_| anyhow::anyhow!("invalid_encryption_key"))?;
    let mut nonce = [0; 12];
    OsRng.fill_bytes(&mut nonce);
    let bytes = cipher
        .encrypt((&nonce).into(), value.as_bytes())
        .map_err(|_| anyhow::anyhow!("encryption_failed"))?;
    Ok(URL_SAFE_NO_PAD.encode([nonce.as_slice(), bytes.as_slice()].concat()))
}
pub fn decrypt(value: &str) -> anyhow::Result<String> {
    let key = hex::decode(std::env::var("MIY_ENCRYPTION_KEY")?)?;
    let cipher =
        Aes256Gcm::new_from_slice(&key).map_err(|_| anyhow::anyhow!("invalid_encryption_key"))?;
    let bytes = URL_SAFE_NO_PAD.decode(value)?;
    anyhow::ensure!(bytes.len() >= 28, "invalid_ciphertext");
    let plain = cipher
        .decrypt(bytes[..12].into(), &bytes[12..])
        .map_err(|_| anyhow::anyhow!("decryption_failed"))?;
    Ok(String::from_utf8(plain)?)
}
impl Auth {
    pub async fn new() -> anyhow::Result<Self> {
        let allow_http = std::env::var("MIY_ALLOW_HTTP").as_deref() == Ok("1");
        let origin = crate::server_origin::validate(&std::env::var("MIY_ORIGIN")?, allow_http)?;
        let console_origin = crate::server_origin::validate(
            &std::env::var("MIY_CONSOLE_ORIGIN").map_err(|_| {
                anyhow::anyhow!("MIY_CONSOLE_ORIGIN is required for the management listener")
            })?,
            allow_http,
        )?;
        // Not MIY_DEV_ORIGIN: that is the local web development server for the
        // explicit development login, not the dev app environment's portal.
        let dev_portal_origin = crate::server_origin::validate(
            &std::env::var("MIY_DEV_PORTAL_ORIGIN").map_err(|_| {
                anyhow::anyhow!("MIY_DEV_PORTAL_ORIGIN is required for the dev app portal")
            })?,
            allow_http,
        )?;
        anyhow::ensure!(
            origin != console_origin
                && origin != dev_portal_origin
                && console_origin != dev_portal_origin,
            "portal_console_and_dev_portal_origins_must_differ"
        );
        let scheme = Url::parse(&origin)?.scheme().to_owned();
        anyhow::ensure!(
            Url::parse(&console_origin)?.scheme() == scheme
                && Url::parse(&dev_portal_origin)?.scheme() == scheme,
            "browser_origin_transports_must_match"
        );
        let frames = crate::app_frames::Config::from_env(
            allow_http,
            &scheme,
            &[&origin, &console_origin, &dev_portal_origin],
        )?;
        let issuer = crate::server_origin::issuer(&std::env::var("MIY_ISSUER")?, allow_http)?;
        let identity_origin = Url::parse(&issuer)?.origin();
        // The identity provider shares the trusted console origin, never a portal
        // origin that runs app code.
        anyhow::ensure!(
            identity_origin != Url::parse(&origin)?.origin()
                && identity_origin != Url::parse(&dev_portal_origin)?.origin(),
            "identity_must_not_share_an_application_portal_origin"
        );
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(10))
            .retry(reqwest::retry::never());
        if let Some(path) = std::env::var_os("MIY_CA_FILE").filter(|value| !value.is_empty()) {
            let cert = reqwest::Certificate::from_pem(&std::fs::read(path)?)?;
            builder = builder.add_root_certificate(cert);
        }
        let client = builder.build()?;
        let discovery: Discovery = client
            .get(format!("{issuer}/.well-known/openid-configuration"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        anyhow::ensure!(discovery.issuer == issuer, "issuer_mismatch");
        for endpoint in [
            &discovery.authorization_endpoint,
            &discovery.token_endpoint,
            &discovery.introspection_endpoint,
            &discovery.jwks_uri,
            &discovery.end_session_endpoint,
        ] {
            let endpoint = Url::parse(endpoint)?;
            anyhow::ensure!(
                endpoint.username().is_empty()
                    && endpoint.password().is_none()
                    && endpoint.fragment().is_none()
                    && endpoint.origin() == identity_origin
                    && (endpoint.scheme() == "https"
                        || (issuer.starts_with("http://") && endpoint.scheme() == "http")),
                "invalid_identity_endpoint_transport"
            );
        }
        let jwks = client
            .get(&discovery.jwks_uri)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let development_origin =
            std::env::var("MIY_DEV_ORIGIN").unwrap_or_else(|_| "http://localhost:18000".into());
        let development_login = development_profile(
            std::env::var("MIY_DEV_LOGIN").ok().as_deref(),
            &origin,
            &development_origin,
        ) && development_profile(
            std::env::var("MIY_DEV_LOGIN").ok().as_deref(),
            &console_origin,
            &console_origin,
        ) && development_profile(
            std::env::var("MIY_DEV_LOGIN").ok().as_deref(),
            &dev_portal_origin,
            &dev_portal_origin,
        );
        Ok(Self {
            origin,
            console_origin,
            dev_portal_origin,
            frames,
            accounts: crate::accounts::IdentityAdmin::from_env()?,
            codex_launcher: crate::workspaces::CodexLauncher::from_env()?,
            development_origin,
            development_login,
            issuer,
            client,
            discovery,
            jwks: tokio::sync::Mutex::new((jwks, None)),
            web_secret: std::env::var("MIY_WEB_SECRET")?,
            resource_secret: std::env::var("MIY_RESOURCE_SECRET")?,
        })
    }
    pub fn browser_origin(&self, purpose: BrowserPurpose) -> &str {
        match purpose {
            BrowserPurpose::Portal => &self.origin,
            BrowserPurpose::DevPortal => &self.dev_portal_origin,
            BrowserPurpose::Console => &self.console_origin,
        }
    }
    pub fn cookie_name(&self, purpose: BrowserPurpose, kind: &str) -> String {
        let prefix = if self.browser_origin(purpose).starts_with("https://") {
            "__Host-"
        } else {
            ""
        };
        format!("{prefix}miy_{}_{kind}", purpose.as_str())
    }
    pub fn cookie(&self, purpose: BrowserPurpose, kind: &str, value: &str, max_age: u32) -> String {
        crate::server_origin::cookie(
            self.browser_origin(purpose),
            &self.cookie_name(purpose, kind),
            value,
            "/",
            max_age,
        )
    }
    // The only key source is the validated discovery endpoint. Coalesce
    // refreshes and limit misses so unknown kids cannot force repeated I/O.
    pub(crate) async fn signed<T: serde::de::DeserializeOwned>(
        &self,
        token: &str,
        audiences: &[&str],
    ) -> ApiResult<T> {
        let header = jsonwebtoken::decode_header(token).map_err(|_| ApiError::unauthorized())?;
        if header.alg != Algorithm::RS256 {
            return Err(ApiError::unauthorized());
        }
        let kid = header
            .kid
            .filter(|v| !v.is_empty() && v.len() <= 256)
            .ok_or_else(ApiError::unauthorized)?;
        let mut cache = self.jwks.lock().await;
        if cache.0.find(&kid).is_none() && cache.1.is_none_or(|last| last.elapsed().as_secs() >= 15)
        {
            cache.1 = Some(std::time::Instant::now());
            let keys = self
                .client
                .get(&self.discovery.jwks_uri)
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(|_| ApiError::unavailable("identity_unavailable"))?
                .json::<JwkSet>()
                .await
                .map_err(|_| ApiError::unavailable("identity_unavailable"))?;
            if !keys.keys.is_empty() {
                cache.0 = keys;
            }
        }
        let jwk = cache.0.find(&kid).ok_or_else(ApiError::unauthorized)?;
        let key = DecodingKey::from_jwk(jwk).map_err(|_| ApiError::unauthorized())?;
        drop(cache);
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(audiences);
        validation.set_issuer(&[&self.issuer]);
        validation.set_required_spec_claims(&["aud", "iss", "exp"]);
        validation.validate_nbf = true;
        validation.leeway = 0;
        jsonwebtoken::decode::<T>(token, &key, &validation)
            .map(|d| d.claims)
            .map_err(|_| ApiError::unauthorized())
    }
    async fn claims(&self, token: &str, audience: &str) -> ApiResult<Claims> {
        self.signed(token, &[audience]).await
    }
    async fn active(&self, token: &str, web: bool) -> ApiResult<String> {
        let resource_id = format!("{}/mcp", self.origin);
        let (client_id, secret) = if web {
            ("miy-web", &self.web_secret)
        } else {
            (resource_id.as_str(), &self.resource_secret)
        };
        self.introspect_as(token, client_id, secret).await
    }
    pub(crate) async fn introspect_as(
        &self,
        token: &str,
        client_id: &str,
        secret: &str,
    ) -> ApiResult<String> {
        let r = self
            .client
            .post(&self.discovery.introspection_endpoint)
            .form(&[
                ("client_id", client_id),
                ("client_secret", secret),
                ("token", token),
            ])
            .send()
            .await
            .map_err(|_| ApiError::unavailable("identity_unavailable"))?;
        if !r.status().is_success() {
            return Err(ApiError::unavailable("identity_unavailable"));
        }
        let data: Introspection = r.json().await.map_err(|_| ApiError::unauthorized())?;
        if !data.active || data.sub.is_empty() {
            tracing::warn!(
                event = "introspection_rejected",
                active = data.active,
                subject_present = !data.sub.is_empty()
            );
        }
        if !data.active {
            return Err(ApiError::unauthorized());
        }
        Ok(data.sub)
    }
    pub async fn bearer(&self, pool: &sqlx::PgPool, token: &str) -> ApiResult<Principal> {
        let c = self.claims(token, &format!("{}/mcp", self.origin)).await?;
        if self.active(token, false).await? != c.sub {
            return Err(ApiError::unauthorized());
        }
        crate::auth_sessions::active_mcp_identity(pool, &c.sub, c.iat).await?;
        let scopes: Vec<_> = c.scope.split_whitespace().map(str::to_string).collect();
        if !scopes.iter().any(|s| s == "miy.read") {
            return Err(ApiError::forbidden());
        }
        Ok(Principal {
            browser_source: None,
            browser_purpose: None,
            preview_login: None,
            cli_session_id: None,
            delegation_id: None,
            id: c.sub,
            scopes,
            csrf: None,
            development: false,
        })
    }
    pub async fn login(
        &self,
        state: &State,
        purpose: BrowserPurpose,
        action: LoginAction,
    ) -> ApiResult<(String, String)> {
        let value = if action == LoginAction::CheckSession {
            format!("sso.{}", random())
        } else {
            random()
        };
        let verifier = random();
        let nonce = random();
        sqlx::query("DELETE FROM login_flows WHERE expires_at < now()")
            .execute(&state.pool)
            .await?;
        let callback = format!("{}/auth/callback", self.browser_origin(purpose));
        sqlx::query("INSERT INTO login_flows(state_hash,verifier,nonce,expires_at,browser_purpose,callback_uri) VALUES($1,$2,$3,$4,$5,$6)")
            .bind(hash(&value))
            .bind(&verifier)
            .bind(&nonce)
            .bind(Utc::now() + Duration::minutes(5))
            .bind(purpose.as_str())
            .bind(&callback)
            .execute(&state.pool)
            .await?;
        let mut url = Url::parse(&self.discovery.authorization_endpoint)?;
        let challenge = URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()));
        url.query_pairs_mut().extend_pairs([
            ("client_id", "miy-web"),
            ("response_type", "code"),
            ("scope", "openid miy.read miy.dev"),
            ("redirect_uri", &callback),
            ("state", &value),
            ("nonce", &nonce),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ]);
        match action {
            LoginAction::CheckSession => {
                url.query_pairs_mut().append_pair("prompt", "none");
            }
            LoginAction::ChangePassword => {
                url.query_pairs_mut()
                    .append_pair("kc_action", "UPDATE_PASSWORD");
            }
            LoginAction::Reauthenticate => {
                url.query_pairs_mut()
                    .extend_pairs([("prompt", "login"), ("max_age", "0")]);
            }
            LoginAction::SignIn => {}
        }
        Ok((url.into(), value))
    }
    pub async fn consume_login_flow(
        &self,
        state: &State,
        purpose: BrowserPurpose,
        value: &str,
        headers: &HeaderMap,
    ) -> ApiResult<sqlx::postgres::PgRow> {
        let cookie_name = self.cookie_name(purpose, &login_cookie_kind(value));
        if cookie(headers, &cookie_name).as_deref() != Some(value) {
            return Err(ApiError::unauthorized());
        }
        let callback = format!("{}/auth/callback", self.browser_origin(purpose));
        sqlx::query("DELETE FROM login_flows WHERE state_hash=$1 AND expires_at>now() AND browser_purpose=$2 AND callback_uri=$3 RETURNING callback_uri,verifier,nonce,created_at")
            .bind(hash(value)).bind(purpose.as_str()).bind(&callback)
            .fetch_optional(&state.pool).await?.ok_or_else(ApiError::unauthorized)
    }
    pub async fn callback(
        &self,
        state: &State,
        purpose: BrowserPurpose,
        code: &str,
        value: &str,
        headers: &HeaderMap,
    ) -> ApiResult<String> {
        let row = self
            .consume_login_flow(state, purpose, value, headers)
            .await?;
        let callback: String = row.get("callback_uri");
        let verifier: String = row.get("verifier");
        let tokens = self
            .exchange(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", &callback),
                ("code_verifier", &verifier),
            ])
            .await?;
        let id = self
            .claims(
                tokens
                    .id_token
                    .as_deref()
                    .ok_or_else(ApiError::unauthorized)?,
                "miy-web",
            )
            .await?;
        if id.nonce != row.get::<String, _>("nonce") {
            return Err(ApiError::unauthorized());
        }
        let mut tx = state.pool.begin().await?;
        let flow_created: chrono::DateTime<Utc> = row.get("created_at");
        let eligible: Option<bool> = sqlx::query_scalar(
            "SELECT enabled AND (browser_login_after IS NULL OR browser_login_after<=$2) FROM users WHERE id=$1 FOR SHARE",
        )
        .bind(&id.sub)
        .bind(flow_created)
        .fetch_optional(&mut *tx)
        .await?;
        if eligible != Some(true) {
            return Err(ApiError::forbidden());
        }
        if crate::accounts::reset_pending(&mut tx, &id.sub).await? {
            return Err(ApiError::unavailable("password_reset_in_progress"));
        }
        let accepted = crate::session_control::accept_login(
            &mut tx,
            &self.issuer,
            &id.sub,
            id.sid.as_deref(),
            id.iat,
            id.auth_time,
        )
        .await;
        let sso_key = match accepted {
            Err(error) if error.code == crate::session_control::SSO_ENDED => {
                // Signed out here while the provider could not be told. End it
                // there now, so that the next person starts from its sign-in form.
                // The provider notifies Core before it answers: hold no lock.
                tx.rollback().await?;
                self.end_provider_session(tokens.refresh_token.as_deref())
                    .await;
                return Err(error);
            }
            accepted => accepted?,
        };
        let session = random();
        sqlx::query("INSERT INTO sessions(id_hash,user_id,access_token,refresh_token,csrf,expires_at,browser_purpose,user_agent,last_seen_at,sso_key,verified_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,now(),$9,to_timestamp($10))")
            .bind(hash(&session)).bind(id.sub).bind(encrypt(&tokens.access_token)?).bind(encrypt(tokens.refresh_token.as_deref().unwrap_or(""))?)
            .bind(random()).bind(Utc::now()+Duration::seconds(tokens.expires_in)).bind(purpose.as_str()).bind(user_agent(headers))
            .bind(sso_key).bind(id.auth_time.map(|t| t as f64))
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(session)
    }
    async fn exchange(&self, values: &[(&str, &str)]) -> ApiResult<Tokens> {
        let mut form = values.to_vec();
        form.extend([
            ("client_id", "miy-web"),
            ("client_secret", self.web_secret.as_str()),
        ]);
        let r = self
            .client
            .post(&self.discovery.token_endpoint)
            .form(&form)
            .send()
            .await
            .map_err(|_| ApiError::unavailable("identity_unavailable"))?;
        if !r.status().is_success() {
            return Err(ApiError::unauthorized());
        }
        r.json().await.map_err(|_| ApiError::unauthorized())
    }
    /// Ends the sign-in at the identity provider and with it every client that
    /// uses it. A browser redirect alone waits for a confirmation on the
    /// provider's page. Only the provider's own answer counts as ended.
    async fn end_provider_session(&self, refresh_token: Option<&str>) -> bool {
        let Some(token) = refresh_token.filter(|token| !token.is_empty()) else {
            return false;
        };
        let reply = self
            .client
            .post(&self.discovery.end_session_endpoint)
            .form(&[
                ("client_id", "miy-web"),
                ("client_secret", self.web_secret.as_str()),
                ("refresh_token", token),
            ])
            .send()
            .await;
        let ended = reply.is_ok_and(|r| r.status() == reqwest::StatusCode::NO_CONTENT);
        if !ended {
            tracing::warn!(event = "identity_sign_out_unconfirmed");
        }
        ended
    }
    pub async fn session(
        &self,
        state: &State,
        headers: &HeaderMap,
        purpose: BrowserPurpose,
    ) -> ApiResult<Principal> {
        if !crate::identity::unambiguous_cookies(
            headers,
            &[
                &self.cookie_name(purpose, "development"),
                &self.cookie_name(purpose, "session"),
            ],
        ) {
            return Err(ApiError::unauthorized());
        }
        if self.development_login
            && let Some(session) = cookie(headers, &self.cookie_name(purpose, "development"))
        {
            return self
                .session_by_hash(state, purpose, &hash(session), true)
                .await;
        }
        let session = cookie(headers, &self.cookie_name(purpose, "session"))
            .ok_or_else(ApiError::unauthorized)?;
        self.session_by_hash(state, purpose, &hash(session), false)
            .await
    }

    pub(crate) async fn session_by_hash(
        &self,
        state: &State,
        purpose: BrowserPurpose,
        session_hash: &str,
        development: bool,
    ) -> ApiResult<Principal> {
        if development {
            if !self.development_login {
                return Err(ApiError::unauthorized());
            }
            let row = sqlx::query("SELECT user_id,csrf FROM development_sessions WHERE id_hash=$1 AND expires_at>now() AND browser_purpose=$2")
                .bind(session_hash).bind(purpose.as_str()).fetch_optional(&state.pool).await?.ok_or_else(ApiError::unauthorized)?;
            sqlx::query(&format!("UPDATE development_sessions SET last_seen_at=now() WHERE id_hash=$1 AND {SEEN_STALE}"))
                .bind(session_hash)
                .execute(&state.pool)
                .await?;
            return Ok(Principal {
                browser_source: None,
                browser_purpose: Some(purpose),
                preview_login: None,
                cli_session_id: None,
                delegation_id: None,
                id: row.get("user_id"),
                scopes: vec!["miy.read".into(), "miy.dev".into()],
                csrf: Some(row.get("csrf")),
                development: true,
            });
        }
        let (owner, issuer): (String, Option<String>) = sqlx::query_as(
            "SELECT user_id,impersonator_user_id FROM sessions WHERE id_hash=$1 AND browser_purpose=$2",
        )
        .bind(session_hash)
        .bind(purpose.as_str())
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
        let mut tx = state.pool.begin().await?;
        let (enabled, issuer_allowed) = if let Some(issuer) = &issuer {
            crate::user_switch::lock_users(&mut tx, &owner, issuer).await?
        } else {
            let enabled: Option<bool> =
                sqlx::query_scalar("SELECT enabled FROM users WHERE id=$1 FOR SHARE")
                    .bind(&owner)
                    .fetch_optional(&mut *tx)
                    .await?;
            (enabled, true)
        };
        if enabled != Some(true)
            || !issuer_allowed
            || crate::accounts::reset_pending(&mut tx, &owner).await?
        {
            return Err(ApiError::unauthorized());
        }
        let row=sqlx::query("SELECT * FROM sessions WHERE id_hash=$1 AND browser_purpose=$2 AND created_at>now()-interval '8 hours' AND (browser_purpose!='console' OR last_input_at>now()-interval '15 minutes') FOR UPDATE")
            .bind(session_hash).bind(purpose.as_str()).fetch_optional(&mut *tx).await?.ok_or_else(ApiError::unauthorized)?;
        let id: String = row.get("user_id");
        // A switched session holds no identity provider tokens. Both users
        // were checked and locked before the session row above.
        if issuer.is_none() {
            let mut access = decrypt(row.get("access_token"))?;
            if row.get::<chrono::DateTime<Utc>, _>("expires_at") < Utc::now() + Duration::seconds(5)
            {
                let refresh = decrypt(row.get("refresh_token"))?;
                let t = self
                    .exchange(&[("grant_type", "refresh_token"), ("refresh_token", &refresh)])
                    .await?;
                sqlx::query("UPDATE sessions SET access_token=$2,refresh_token=$3,expires_at=$4 WHERE id_hash=$1")
                    .bind(session_hash).bind(encrypt(&t.access_token)?).bind(encrypt(t.refresh_token.as_deref().unwrap_or(&refresh))?)
                    .bind(Utc::now()+Duration::seconds(t.expires_in)).execute(&mut *tx).await?;
                access = t.access_token;
            }
            if self.active(&access, true).await? != id {
                tracing::warn!(event = "session_subject_mismatch");
                return Err(ApiError::unauthorized());
            }
        }
        sqlx::query(&format!(
            "UPDATE sessions SET last_seen_at=now() WHERE id_hash=$1 AND {SEEN_STALE}"
        ))
        .bind(session_hash)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Principal {
            browser_source: issuer.is_none().then_some(BrowserSource::Direct),
            browser_purpose: Some(purpose),
            preview_login: None,
            cli_session_id: None,
            delegation_id: None,
            id,
            scopes: vec!["miy.read".into(), "miy.dev".into()],
            csrf: Some(row.get("csrf")),
            development: false,
        })
    }
    pub async fn logout(
        &self,
        state: &State,
        headers: &HeaderMap,
        purpose: BrowserPurpose,
        local_only: bool,
    ) -> ApiResult<String> {
        let development = self.development_login
            && cookie(headers, &self.cookie_name(purpose, "development")).is_some();
        if let Some(session) = cookie(headers, &self.cookie_name(purpose, "development")) {
            sqlx::query("DELETE FROM development_sessions WHERE id_hash=$1 AND browser_purpose=$2")
                .bind(hash(session))
                .bind(purpose.as_str())
                .execute(&state.pool)
                .await?;
        }
        let mut provider_token = None;
        if let Some(session) = cookie(headers, &self.cookie_name(purpose, "session")) {
            let mut tx = state.pool.begin().await?;
            crate::session_control::serialize(&mut tx).await?;
            let row: Option<(bool,Option<String>,String,String)> = sqlx::query_as(
                "DELETE FROM sessions WHERE id_hash=$1 AND browser_purpose=$2 RETURNING impersonator_user_id IS NULL,sso_key,user_id,refresh_token",
            ).bind(hash(session)).bind(purpose.as_str()).fetch_optional(&mut *tx).await?;
            if let Some((direct, key, user, token)) = row
                && direct
                && !local_only
            {
                provider_token = Some(token);
                if let Some(key) = key {
                    crate::session_control::revoke_browser(&mut tx, &key, &user).await?;
                }
            }
            tx.commit().await?;
        }
        // Only end a provider login when this request actually ended a session
        // that signed in there. A switched session has no provider login.
        if development {
            return Ok(format!("{}/", self.browser_origin(purpose)));
        }
        // Core has already ended its own sessions, whatever the provider answers.
        let signed_out = match provider_token {
            Some(token) => {
                self.end_provider_session(decrypt(&token).ok().as_deref())
                    .await
            }
            None => true,
        };
        if signed_out {
            return Ok(format!(
                "{}/?login=signed-out",
                self.browser_origin(purpose)
            ));
        }
        let mut url = Url::parse(&self.discovery.end_session_endpoint)?;
        url.query_pairs_mut().extend_pairs([
            ("client_id", "miy-web"),
            (
                "post_logout_redirect_uri",
                &format!("{}/", self.browser_origin(purpose)),
            ),
        ]);
        Ok(url.into())
    }
    /// The stored hash of the browser session this request carries, if any. It
    /// marks "this session" in the person's session list.
    pub fn session_hash(&self, headers: &HeaderMap, purpose: BrowserPurpose) -> Option<String> {
        let development = self
            .development_login
            .then(|| cookie(headers, &self.cookie_name(purpose, "development")))
            .flatten();
        development
            .or_else(|| cookie(headers, &self.cookie_name(purpose, "session")))
            .map(|session| hash(&session))
    }
    pub fn allowed_origin(
        &self,
        headers: &HeaderMap,
        development: bool,
        purpose: BrowserPurpose,
    ) -> bool {
        let origin = headers.get("origin").and_then(|v| v.to_str().ok());
        origin == Some(self.browser_origin(purpose))
            || (development
                && purpose == BrowserPurpose::Portal
                && self.development_login
                && origin == Some(self.development_origin.as_str()))
    }
    pub async fn development_session(
        &self,
        state: &State,
        account: &str,
        purpose: BrowserPurpose,
        headers: &HeaderMap,
    ) -> ApiResult<String> {
        if !self.development_login {
            return Err(ApiError::not_found());
        }
        if !["admin", "developer", "alice", "bob"].contains(&account) {
            return Err(ApiError::bad("unknown_development_account"));
        }
        sqlx::query("DELETE FROM development_sessions WHERE expires_at<now()")
            .execute(&state.pool)
            .await?;
        let mut tx = state.pool.begin().await?;
        let id: String =
            sqlx::query_scalar("SELECT id FROM users WHERE name=$1 AND enabled FOR SHARE")
                .bind(account)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(ApiError::unauthorized)?;
        let session = random();
        sqlx::query("INSERT INTO development_sessions(id_hash,user_id,csrf,expires_at,browser_purpose,user_agent,last_seen_at) VALUES($1,$2,$3,$4,$5,$6,now())")
            .bind(hash(&session))
            .bind(&id)
            .bind(random())
            .bind(Utc::now() + Duration::hours(8))
            .bind(purpose.as_str())
            .bind(user_agent(headers))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        tracing::info!(event = "development_login", account);
        Ok(session)
    }
}
use sha2::Digest;

/// Last use is a hint for the person's session list, so it is written at most
/// once a minute per session instead of on every request.
const SEEN_STALE: &str = "(last_seen_at IS NULL OR last_seen_at<now()-interval '1 minute')";

/// The browser line shown in the person's session list: the User-Agent header,
/// without control characters and bounded like the column.
pub(crate) fn user_agent(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(axum::http::header::USER_AGENT)?.to_str().ok()?;
    let value: String = value
        .chars()
        .filter(|c| !c.is_control())
        .take(512)
        .collect();
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod user_agent_tests {
    #[test]
    fn user_agent_is_bounded_and_printable() {
        let mut headers = axum::http::HeaderMap::new();
        assert_eq!(super::user_agent(&headers), None);
        headers.insert("user-agent", "  ".parse().unwrap());
        assert_eq!(super::user_agent(&headers), None);
        headers.insert("user-agent", "Mozilla/5.0 (X11)\tFirefox".parse().unwrap());
        assert_eq!(
            super::user_agent(&headers).as_deref(),
            Some("Mozilla/5.0 (X11)Firefox")
        );
        headers.insert("user-agent", "a".repeat(600).parse().unwrap());
        assert_eq!(super::user_agent(&headers).map(|v| v.len()), Some(512));
    }
}

#[cfg(test)]
#[path = "inspection_regression.rs"]
pub(crate) mod inspection_regression;
