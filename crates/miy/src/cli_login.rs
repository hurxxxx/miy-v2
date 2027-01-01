//! Context-bound CLI authentication. Only public login metadata reaches stdout.
use crate::{
    app_cli::Session,
    cli_config,
    cli_error::{Category, CliError},
    cli_loopback::{self, DeviceCodeReason, Loopback},
    credential_store,
    identity::{code_challenge, random},
};
use anyhow::Result;
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::IsTerminal,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

const HTTP_SECONDS: u64 = 20;
const REFRESH_MARGIN: i64 = 30;
const BODY_LIMIT: usize = 128 * 1024;

/// What a coding agent must keep to while a person approves a login.
const APPROVAL_RULES: [&str; 3] = [
    "Only the user signs in and approves. Never do either on their behalf.",
    "The user approves in their usual browser, not in a browser built into the coding tool.",
    "Never ask for or repeat a password, a token or the address the browser returns to.",
];

/// Optional, self-declared device label. Never use it as proof of a client or a grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq, clap::ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum LoginAgent {
    Codex,
    ClaudeCode,
    Pi,
    Hermes,
    Opencode,
    Kilo,
    Cline,
}

impl LoginAgent {
    fn client_name(self) -> &'static str {
        match self {
            Self::Codex => "miy CLI (Codex)",
            Self::ClaudeCode => "miy CLI (Claude Code)",
            Self::Pi => "miy CLI (Pi)",
            Self::Hermes => "miy CLI (Hermes)",
            Self::Opencode => "miy CLI (OpenCode)",
            Self::Kilo => "miy CLI (Kilo)",
            Self::Cline => "miy CLI (Cline)",
        }
    }

    #[cfg(any(feature = "server", test))]
    pub(crate) fn from_client_name(name: &str) -> Option<Self> {
        <Self as clap::ValueEnum>::value_variants()
            .iter()
            .copied()
            .find(|agent| agent.client_name() == name)
    }
}

#[derive(Subcommand)]
pub enum AuthCommand {
    /// Open the default browser for approval and finish by itself. Uses a device code where that cannot work.
    Login {
        /// Optional label shown at approval and in the tutorial. Does not verify the tool or grant access.
        #[arg(long, value_enum)]
        agent: Option<LoginAgent>,
        /// Approve with a code in a browser on any computer. Chosen automatically for SSH, containers and sandboxes.
        #[arg(long)]
        device_code: bool,
        /// Use a device code and return the pending login immediately.
        #[arg(long)]
        no_wait: bool,
        /// Use a device code without opening a browser.
        #[arg(long)]
        no_open: bool,
        /// Explicit HTTP loopback development shortcut; approves a device code and waits even without a TTY.
        #[arg(long)]
        account: Option<String>,
    },
    /// Wait for a saved device login without printing its private device code.
    Wait { id: Uuid },
    /// Verify the saved identity and show public session metadata.
    Status,
    /// Revoke the server session, then remove local credentials.
    Logout {
        /// Delete local credentials without attempting server revocation.
        #[arg(long)]
        local_only: bool,
    },
    /// List or explicitly revoke this user's CLI sessions.
    Sessions {
        #[command(subcommand)]
        command: SessionCommand,
    },
    /// Issue, inspect, revoke or import an explicitly scoped user delegation.
    Delegations {
        #[command(subcommand)]
        command: DelegationCommand,
    },
}

#[derive(Subcommand)]
pub enum DelegationCommand {
    /// Create a fixed, revocable app/environment grant; secrets go only to a private file.
    Create {
        #[arg(long, value_parser=["dev","prod"])]
        environment: String,
        #[arg(long="action", required=true, value_parser=["read","app_read","app_write","directory_read","build","dev_session","prepare_database","accept","deploy","start","stop","restart","remove","logs"])]
        actions: Vec<String>,
        #[arg(long)]
        name: String,
        #[arg(long, value_parser=clap::value_parser!(i64).range(60..=86400))]
        expires_in: i64,
        #[arg(long)]
        credential_file: PathBuf,
    },
    List,
    Revoke {
        id: Uuid,
    },
    /// Import into an isolated CLI config with a matching server context and no existing credential.
    Import {
        #[arg(long)]
        credential_file: PathBuf,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DelegatedCredential {
    schema_version: u32,
    delegation_id: Uuid,
    credential: Credential,
}

#[derive(Subcommand)]
pub enum SessionCommand {
    List,
    Revoke { id: Uuid },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Credential {
    schema_version: u32,
    origin: String,
    user_id: String,
    session_id: Uuid,
    access_token: String,
    refresh_token: String,
    expires_at: i64,
    refresh_expires_at: i64,
    reauth_required: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Flow {
    schema_version: u32,
    id: Uuid,
    context: String,
    origin: String,
    user_code: String,
    expires_at: i64,
    interval: u64,
    next_poll_at: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FlowSecret {
    schema_version: u32,
    id: Uuid,
    origin: String,
    device_code: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Started {
    id: Uuid,
    device_code: String,
    user_code: String,
    verification_path: String,
    expires_in: i64,
    interval: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BrowserStarted {
    id: Uuid,
    authorization_path: String,
    expires_in: i64,
}

#[derive(Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum TokenReply {
    Pending {
        interval: u64,
    },
    SlowDown {
        interval: u64,
    },
    Approved {
        session_id: Uuid,
        user_id: String,
        access_token: String,
        refresh_token: String,
        token_type: String,
        expires_in: i64,
        refresh_expires_at: chrono::DateTime<chrono::Utc>,
    },
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn auth_error(code: &'static str, message: &'static str) -> CliError {
    CliError::new(Category::Auth, code, message).with_recovery("miy", &["auth", "login"])
}

fn invalid_response() -> CliError {
    CliError::new(
        Category::Network,
        "invalid_auth_response",
        "The server returned an invalid authentication response.",
    )
}

fn valid_secret(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|secret| {
        (32..=128).contains(&secret.len())
            && secret
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    })
}

fn valid_user(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
}

fn credential_key(context: &cli_config::Context, user: &str) -> String {
    cli_config::credential_key(context, user)
}

fn vault_get(root: &Path, key: &str) -> Result<Option<String>> {
    credential_store::get(root, key).map_err(|e| storage_failure(e, "read").into())
}
fn vault_set(root: &Path, key: &str, value: &str) -> Result<()> {
    credential_store::set(root, key, value).map_err(|e| storage_failure(e, "write").into())
}
fn vault_remove(root: &Path, key: &str) -> Result<()> {
    credential_store::remove(root, key).map_err(|e| storage_failure(e, "remove").into())
}
fn storage_failure(error: anyhow::Error, operation: &str) -> CliError {
    let details = credential_store::diagnostic(&error, operation);
    let mut failure = storage_error();
    if details["backend"] == "macos_keychain"
        && details["reason"] == "credential_keychain_write_failed"
        && operation == "write"
    {
        failure.message = "macOS Keychain could not save the credential. Retry from Terminal in your signed-in desktop session and unlock the login keychain if it is locked. If the write still fails, use `miy report send` with the OS status.".into();
    }
    failure.with_details(details)
}
fn storage_error() -> CliError {
    CliError::new(
        Category::Environment,
        "credential_storage_unavailable",
        "The credential store is unavailable. Repeating browser login does not repair local storage. Check the safe diagnostic details; report send works without authentication. Never read or print credential files.",
    )
}

fn context_for_session(session: &Session) -> Result<cli_config::Context> {
    let name = session.context.as_deref().ok_or_else(|| {
        auth_error(
            "context_required",
            "Select a context before inspecting authentication.",
        )
    })?;
    let context = cli_config::named(name)?;
    if context.origin != session.origin || context.user_id != session.user_id {
        return Err(auth_error(
            "context_identity_changed",
            "The context server or user changed; reload its session before continuing.",
        )
        .into());
    }
    Ok(context)
}

fn read_credential(root: &Path, context: &cli_config::Context, user: &str) -> Result<Credential> {
    let data = vault_get(root, &credential_key(context, user))?.ok_or_else(|| {
        auth_error(
            "login_required",
            "No credential is saved for the selected server and user.",
        )
    })?;
    let credential: Credential = serde_json::from_str(&data).map_err(|_| {
        auth_error(
            "invalid_saved_credential",
            "The saved credential is invalid; sign in again.",
        )
    })?;
    validate_credential(&credential, &context.origin, user)?;
    Ok(credential)
}

fn validate_credential(credential: &Credential, origin: &str, user: &str) -> Result<()> {
    if credential.schema_version != 1
        || credential.origin != origin
        || credential.user_id != user
        || !valid_user(user)
        || credential.session_id.is_nil()
        || !valid_secret(&credential.access_token, "miy_access_")
        || !valid_secret(&credential.refresh_token, "miy_refresh_")
        || credential.expires_at > credential.refresh_expires_at
    {
        return Err(auth_error(
            "credential_binding_invalid",
            "The saved credential does not match this server and user.",
        )
        .into());
    }
    Ok(())
}

fn usable(credential: &Credential) -> Result<()> {
    if credential.reauth_required {
        return Err(reauthentication_required());
    }
    unexpired(credential)
}

/// Without the interprocess lock a set `reauth_required` mark is ambiguous: it is
/// also what another process writes before sending its refresh. Only an expired
/// refresh session is final here; `refreshed` decides the mark under the lock.
fn unexpired(credential: &Credential) -> Result<()> {
    if credential.refresh_expires_at <= now() {
        return Err(reauthentication_required());
    }
    Ok(())
}

fn reauthentication_required() -> anyhow::Error {
    auth_error(
        "reauthentication_required",
        "The saved session cannot be safely renewed. Sign in again. If access remains unavailable, ask your administrator to check your account status.",
    )
    .into()
}

fn as_session(name: &str, context: &cli_config::Context, credential: &Credential) -> Session {
    Session {
        session_id: Some(credential.session_id),
        context: Some(name.into()),
        user_id: Some(credential.user_id.clone()),
        expires_at: Some(credential.expires_at),
        origin: context.origin.clone(),
        token: Some(credential.access_token.clone()),
        cookie: String::new(),
        csrf: String::new(),
        ca_file: context.ca_file.clone(),
    }
}

pub fn session() -> Result<Session> {
    let (name, context) = cli_config::selected()?;
    crate::cli_client::origin(&context.origin)?;
    let user = context
        .user_id
        .as_deref()
        .ok_or_else(|| auth_error("login_required", "Sign in to the selected server context."))?;
    let credential = read_credential(&cli_config::root()?, &context, user)?;
    // Every authenticated request passes through `refreshed`, which takes the lock,
    // waits for a refresh another process is sending and then checks the mark.
    unexpired(&credential)?;
    Ok(as_session(&name, &context, &credential))
}

async fn lock(root: &Path, key: &str) -> Result<std::fs::File> {
    lock_with_timeout(root, key, Duration::from_secs(5)).await
}

/// A refreshing process holds the credential lock for its token request and the
/// identity check that follows, each bounded by `HTTP_SECONDS`. Waiting longer than
/// that lets concurrent commands reuse its result instead of failing.
const REFRESH_LOCK_WAIT: Duration = Duration::from_secs(2 * HTTP_SECONDS + 5);

async fn lock_with_timeout(root: &Path, key: &str, timeout: Duration) -> Result<std::fs::File> {
    let directory = root.join("auth-locks");
    crate::platform::reject_reparse(root)?;
    crate::platform::reject_reparse(&directory)?;
    std::fs::create_dir_all(&directory)?;
    let path = directory.join(format!("{key}.lock"));
    crate::platform::reject_reparse(&path)?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if file.try_lock().is_ok() {
            return Ok(file);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(CliError::new(
                Category::Conflict,
                "authentication_in_use",
                "Another CLI is updating this authentication state; retry after it finishes.",
            )
            .into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn persist(root: &Path, context: &cli_config::Context, credential: &Credential) -> Result<()> {
    vault_set(
        root,
        &credential_key(context, &credential.user_id),
        &serde_json::to_string(credential)?,
    )
}

pub async fn refreshed(saved: &Session) -> Result<Session> {
    let Some(name) = saved.context.as_deref() else {
        return Ok(saved.clone());
    };
    let context = context_for_session(saved)?;
    let user = saved.user_id.as_deref().ok_or_else(|| {
        auth_error(
            "credential_binding_invalid",
            "The session has no bound user.",
        )
    })?;
    if context.origin != saved.origin || context.user_id.as_deref() != Some(user) {
        return Err(auth_error(
            "context_identity_changed",
            "The context server or user changed; reload its session before continuing.",
        )
        .into());
    }
    crate::cli_client::origin(&context.origin)?;
    let root = cli_config::root()?;
    let _lock =
        lock_with_timeout(&root, &credential_key(&context, user), REFRESH_LOCK_WAIT).await?;
    // Reload after taking the interprocess lock: another process may already have rotated.
    let mut credential = read_credential(&root, &context, user)?;
    if saved
        .session_id
        .is_some_and(|id| id != credential.session_id)
    {
        return Err(auth_error(
            "context_identity_changed",
            "This CLI login changed. Reconnect using the intended session.",
        )
        .into());
    }
    usable(&credential)?;
    if credential.expires_at > now() + REFRESH_MARGIN {
        return Ok(as_session(name, &context, &credential));
    }
    // Persist the uncertain state BEFORE sending. A killed process or a lost response
    // must not leave a used refresh token available for another process to replay.
    credential.reauth_required = true;
    persist(&root, &context, &credential)?;
    let reply = public_post(
        &context,
        "/auth/cli/token",
        json!({"grantType":"refresh_token","refreshToken":credential.refresh_token}),
    )
    .await;
    let renewal_failed = |code, message, error: Option<&anyhow::Error>| {
        let limited = error.is_some_and(is_rate_limited);
        let mut details =
            json!({"sessionId":credential.session_id,"reauthenticationRequired":true});
        let message = if limited {
            details["httpStatus"] = json!(429);
            "Too many authentication requests. Wait a minute, then sign in again. Do not retry the old refresh token."
        } else {
            message
        };
        auth_error(code, message)
            .with_details(details)
            .with_recovery("miy", &["--context", name, "auth", "login"])
    };
    let mut renewed = match reply.and_then(|reply| credential_from_reply(reply, &context.origin)) {
        Ok(renewed) if renewed.user_id == user && renewed.session_id == credential.session_id => renewed,
        other => return Err(renewal_failed(
            "refresh_result_unavailable",
            "The renewal result is unavailable or invalid. Sign in again without retrying the old refresh token. If access remains unavailable, ask your administrator to check your account status.",
            other.as_ref().err(),
        ).into()),
    };
    if let Err(error) = verify_identity(&context, &renewed).await {
        return Err(renewal_failed(
            "refreshed_identity_invalid",
            "The renewed credential could not be verified; sign in again.",
            Some(&error),
        )
        .into());
    }
    renewed.reauth_required = false;
    persist(&root, &context, &renewed).map_err(|_| {
        CliError::new(
            Category::Environment,
            "refreshed_credential_not_saved",
            "The renewed credential could not be stored. Repair credential storage and sign in again.",
        ).with_recovery("miy", &["--context", name, "auth", "login"])
    })?;
    Ok(as_session(name, &context, &renewed))
}

async fn response(mut response: reqwest::Response) -> Result<Value> {
    let status = response.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(crate::cli_error::transport)?
    {
        if bytes.len() + chunk.len() > BODY_LIMIT {
            return Err(if status.is_success() {
                invalid_response()
            } else {
                auth_http_error(status, None)
            }
            .into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: Option<Value> = serde_json::from_slice(&bytes).ok();
    if !status.is_success() {
        return Err(auth_http_error(status, value.as_ref()).into());
    }
    value.ok_or_else(|| invalid_response().into())
}

fn is_rate_limited(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<CliError>()
        .is_some_and(|error| error.code == "rate_limited")
}

fn auth_http_error(status: reqwest::StatusCode, body: Option<&Value>) -> CliError {
    let (category, default) = match status.as_u16() {
        400 | 422 => (Category::Usage, "invalid_auth_request"),
        401 => (Category::Auth, "unauthorized"),
        403 => (Category::Forbidden, "forbidden"),
        404 => (Category::NotFound, "auth_endpoint_unavailable"),
        409 => (Category::Conflict, "auth_state_conflict"),
        429 => (Category::Network, "rate_limited"),
        _ => (Category::Network, "auth_service_unavailable"),
    };
    // A server may reflect submitted credentials into error codes or request IDs.
    // Authentication accepts only known codes and never forwards arbitrary strings.
    let code = match body.and_then(|body| body["error"]["code"].as_str()) {
        _ if status == reqwest::StatusCode::TOO_MANY_REQUESTS => "rate_limited",
        Some("access_denied") => "access_denied",
        Some("expired_token") => "expired_token",
        Some("invalid_grant") => "invalid_grant",
        Some("refresh_reuse_detected") => "refresh_reuse_detected",
        Some("session_expired_or_revoked") => "session_expired_or_revoked",
        Some("user_disabled") => "user_disabled",
        _ => default,
    };
    let message = match (status.as_u16(), code) {
        (429, _) => "Too many authentication requests. Wait a minute before retrying.",
        (403, "user_disabled") => {
            "This account is disabled. Ask your administrator to check your account status before signing in again."
        }
        (401, _) => {
            "The session is unavailable. Sign in again. If access remains unavailable, ask your administrator to check your account status."
        }
        _ => {
            "The authentication service rejected the request. Check the login state, access and server availability."
        }
    };
    CliError::new(category, code, message).with_details(json!({"httpStatus":status.as_u16()}))
}

async fn public_post(context: &cli_config::Context, path: &str, value: Value) -> Result<Value> {
    let origin = crate::cli_client::origin(&context.origin)?;
    let client = crate::cli_client::client(context.ca_file.as_deref(), HTTP_SECONDS)?;
    response(
        client
            .post(format!("{origin}{path}"))
            .json(&value)
            .send()
            .await
            .map_err(crate::cli_error::transport)?,
    )
    .await
}

async fn authenticated(
    context: &cli_config::Context,
    token: &str,
    path: &str,
    method: reqwest::Method,
) -> Result<Value> {
    let origin = crate::cli_client::origin(&context.origin)?;
    let client = crate::cli_client::client(context.ca_file.as_deref(), HTTP_SECONDS)?;
    response(
        client
            .request(method, format!("{origin}{path}"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(crate::cli_error::transport)?,
    )
    .await
}

async fn verify_identity(context: &cli_config::Context, credential: &Credential) -> Result<Value> {
    let me = authenticated(
        context,
        &credential.access_token,
        "/api/v1/me",
        reqwest::Method::GET,
    )
    .await?;
    if me["id"].as_str() != Some(&credential.user_id) {
        return Err(auth_error(
            "authentication_subject_mismatch",
            "The server identity does not match the issued credential.",
        )
        .into());
    }
    Ok(me)
}

fn public_delegation(value: &Value) -> Value {
    let Some(scope) = value.as_object() else {
        return Value::Null;
    };
    let fields = [
        "id",
        "name",
        "userId",
        "appId",
        "appKey",
        "appInstanceId",
        "environment",
        "actions",
        "expiresAt",
    ];
    Value::Object(
        fields
            .into_iter()
            .filter_map(|key| scope.get(key).map(|v| (key.into(), v.clone())))
            .collect(),
    )
}

fn credential_from_reply(value: Value, origin: &str) -> Result<Credential> {
    let reply: TokenReply = serde_json::from_value(value).map_err(|_| invalid_response())?;
    credential_from_token(reply, origin)
}

fn credential_from_token(reply: TokenReply, origin: &str) -> Result<Credential> {
    let TokenReply::Approved {
        session_id,
        user_id,
        access_token,
        refresh_token,
        token_type,
        expires_in,
        refresh_expires_at,
    } = reply
    else {
        return Err(invalid_response().into());
    };
    let timestamp = now();
    if token_type != "Bearer"
        || !(1..=900).contains(&expires_in)
        || refresh_expires_at.timestamp() <= timestamp
    {
        return Err(invalid_response().into());
    }
    let credential = Credential {
        schema_version: 1,
        origin: origin.into(),
        user_id,
        session_id,
        access_token,
        refresh_token,
        expires_at: (timestamp + expires_in).min(refresh_expires_at.timestamp()),
        refresh_expires_at: refresh_expires_at.timestamp(),
        reauth_required: false,
    };
    validate_credential(&credential, origin, &credential.user_id)
        .map_err(|_| invalid_response())?;
    Ok(credential)
}

fn flow_path(root: &Path, id: Uuid) -> PathBuf {
    root.join("login-flows").join(format!("{id}.json"))
}
fn flow_key(flow: &Flow) -> String {
    crate::contract::hash(format!("device-flow\0{}\0{}", flow.origin, flow.id))
}

fn save_flow(root: &Path, flow: &Flow) -> Result<()> {
    let directory = root.join("login-flows");
    crate::platform::reject_reparse(&directory)?;
    std::fs::create_dir_all(&directory)?;
    crate::platform::write_private(&flow_path(root, flow.id), &serde_json::to_vec_pretty(flow)?)
}

fn load_flow(root: &Path, id: Uuid) -> Result<Flow> {
    let path = flow_path(root, id);
    crate::platform::reject_reparse(&root.join("login-flows"))?;
    crate::platform::reject_reparse(&path)?;
    let bytes = std::fs::read(path).map_err(|_| {
        auth_error(
            "login_flow_unavailable",
            "The saved login request is unavailable; start a new login.",
        )
    })?;
    if bytes.len() > 16384 {
        return Err(
            auth_error("invalid_login_flow", "The saved login metadata is invalid.").into(),
        );
    }
    let flow: Flow = serde_json::from_slice(&bytes)
        .map_err(|_| auth_error("invalid_login_flow", "The saved login metadata is invalid."))?;
    if flow.schema_version != 1
        || flow.id != id
        || !crate::contract::valid_id(&flow.context)
        || !valid_user_code(&flow.user_code)
        || !(1..=60).contains(&flow.interval)
        || crate::cli_client::origin(&flow.origin).ok().as_deref() != Some(&flow.origin)
    {
        return Err(
            auth_error("invalid_login_flow", "The saved login metadata is invalid.").into(),
        );
    }
    Ok(flow)
}

fn valid_user_code(value: &str) -> bool {
    value.len() == 11
        && value.as_bytes()[5] == b'-'
        && value
            .bytes()
            .enumerate()
            .all(|(index, byte)| index == 5 || b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789".contains(&byte))
}

fn pending(flow: &Flow, reason: DeviceCodeReason) -> Value {
    let url = format!("{}/cli/device/{}", flow.origin, flow.id);
    let seconds = (flow.expires_at - now()).max(0);
    json!({"status":"pending","loginId":flow.id,"context":flow.context,"deviceCodeReason":reason,
        "verificationUrl":url,"userCode":flow.user_code,
        "expiresAt":flow.expires_at,"expiresIn":seconds,"interval":flow.interval,
        "say":format!("Open {url} in your usual browser, sign in to your MIY account and enter the code {}. Approve only if you started this request. It expires in {seconds} seconds. Tell me when you have approved it.", flow.user_code),
        "rules":APPROVAL_RULES,
        "restart":{"executable":"miy","args":["--context",flow.context,"auth","login"]},
        "next":[{"program":"miy","args":["--context",flow.context,"auth","wait",flow.id.to_string()]}]})
}

fn clean_flow(root: &Path, flow: &Flow) -> bool {
    let secret = vault_remove(root, &flow_key(flow)).is_ok();
    let file = match std::fs::remove_file(flow_path(root, flow.id)) {
        Ok(()) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => false,
    };
    secret && file
}

async fn login(
    agent: Option<LoginAgent>,
    device_code: bool,
    no_wait: bool,
    no_open: bool,
    account: Option<String>,
) -> Result<Value> {
    let (name, context) = cli_config::login_context()?;
    crate::cli_client::origin(&context.origin)?;
    let capability = crate::cli_client::client(context.ca_file.as_deref(), HTTP_SECONDS)?
        .get(format!("{}/api/v1/capabilities", context.origin))
        .send()
        .await
        .map_err(crate::cli_error::transport)?;
    if capability.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(CliError::new(
            Category::Environment,
            "unsupported_capability",
            "Upgrade the server before signing in with this CLI.",
        )
        .into());
    }
    let capability = response(capability).await?;
    let features = capability["features"].as_array();
    if capability["schemaVersion"] != 1
        || capability["cliContractVersion"] != 1
        || !["auth.device.v1", "auth.sessions.v1"]
            .iter()
            .all(|required| features.is_some_and(|items| items.iter().any(|item| item == required)))
    {
        return Err(CliError::new(Category::Environment,"unsupported_capability","The server does not advertise the required device and refresh-session authentication contracts.").into());
    }
    // The dev portal also advertises capabilities, but it cannot start a
    // device login. Explain the address before creating a login request.
    if capability["browserOrigins"]["dev"] == context.origin
        && capability["browserOrigins"]["prod"] != context.origin
    {
        return Err(CliError::new(
            Category::Environment,
            "wrong_login_surface",
            "This is the development portal. For CLI login, use the business portal URL. Check miy context list. If needed, add it with miy context add NAME --url PORTAL_URL, then run miy --context NAME auth login. The current configuration was left unchanged.",
        ).with_details(json!({"surface":"dev_portal"}))
         .with_recovery("miy", &["context", "list"]).into());
    }
    if let Some(account) = account.as_deref() {
        validate_development(&context.origin, account)?;
    }
    let client_name = agent.map_or("miy CLI", LoginAgent::client_name);
    let reason = if device_code || no_wait || no_open || account.is_some() {
        DeviceCodeReason::Requested
    } else if !features.is_some_and(|items| items.iter().any(|item| item == "auth.browser.v1")) {
        DeviceCodeReason::ServerUnsupported
    } else if let Some(reason) = cli_loopback::environment() {
        reason
    } else if let Some(loopback) = Loopback::bind().await {
        match browser_login(&name, &context, client_name, loopback).await? {
            Some(result) => return Ok(result),
            None => DeviceCodeReason::BrowserUnavailable,
        }
    } else {
        DeviceCodeReason::LoopbackUnavailable
    };
    let started: Started = serde_json::from_value(
        public_post(
            &context,
            "/auth/cli/device",
            json!({"clientId":cli_config::client_id()?,"clientName":client_name}),
        )
        .await?,
    )
    .map_err(|_| invalid_response())?;
    if started.id.is_nil()
        || !valid_secret(&started.device_code, "miy_device_")
        || !valid_user_code(&started.user_code)
        || started.verification_path != format!("/cli/device/{}", started.id)
        || !(1..=300).contains(&started.expires_in)
        || !(1..=60).contains(&started.interval)
    {
        return Err(invalid_response().into());
    }
    let flow = Flow {
        schema_version: 1,
        id: started.id,
        context: name,
        origin: context.origin.clone(),
        user_code: started.user_code,
        expires_at: now() + started.expires_in,
        interval: started.interval,
        next_poll_at: 0,
    };
    let root = cli_config::ensure_root()?;
    let secret = FlowSecret {
        schema_version: 1,
        id: flow.id,
        origin: flow.origin.clone(),
        device_code: started.device_code,
    };
    vault_set(&root, &flow_key(&flow), &serde_json::to_string(&secret)?)?;
    if let Err(error) = save_flow(&root, &flow) {
        let _ = vault_remove(&root, &flow_key(&flow));
        return Err(error);
    }
    if let Some(account) = account {
        development_approve(&context, &flow, &account).await?;
        return wait(flow.id).await;
    }
    if no_wait || !at_terminal() {
        return Ok(pending(&flow, reason));
    }
    let url = format!("{}{}", context.origin, started.verification_path);
    eprintln!(
        "Open {url} and approve code {}. Login request: {}. Expires at {} ({} seconds remaining). If it expires, run: miy --context {} auth login",
        flow.user_code,
        flow.id,
        chrono::DateTime::from_timestamp(flow.expires_at, 0)
            .unwrap()
            .to_rfc3339(),
        (flow.expires_at - now()).max(0),
        flow.context
    );
    wait(flow.id).await
}

/// A person reads this terminal. Otherwise a coding agent or script runs the CLI.
fn at_terminal() -> bool {
    cli_config::interactive() && std::io::stdout().is_terminal()
}

/// Sign in through the default browser on this computer. The approval result
/// comes back to `loopback` only, so a link approved on another computer never
/// reaches this process. `None` means that no browser could be opened.
async fn browser_login(
    name: &str,
    context: &cli_config::Context,
    client_name: &str,
    loopback: Loopback,
) -> Result<Option<Value>> {
    let root = cli_config::ensure_root()?;
    let client_id = cli_config::client_id()?;
    let redirect_uri = loopback.redirect_uri();
    // Kept in memory only. Another process cannot finish or resume this login.
    let (state, verifier) = (random(), random());
    let started: BrowserStarted = serde_json::from_value(
        public_post(
            context,
            "/auth/cli/authorize",
            json!({"clientId":client_id,"clientName":client_name,"redirectUri":redirect_uri,
                "state":state,"codeChallenge":code_challenge(&verifier)}),
        )
        .await?,
    )
    .map_err(|_| invalid_response())?;
    if started.id.is_nil()
        || started.authorization_path != format!("/cli/authorize/{}", started.id)
        || !(1..=300).contains(&started.expires_in)
    {
        return Err(invalid_response().into());
    }
    let url = format!("{}{}", context.origin, started.authorization_path);
    let expiry = tokio::time::sleep(Duration::from_secs(started.expires_in as u64));
    tokio::pin!(expiry);
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    let open = url.clone();
    let opened = tokio::task::spawn_blocking(move || crate::platform::open_browser(&open));
    if !opened.await.is_ok_and(|result| result.is_ok()) {
        return Ok(None);
    }
    eprintln!("{}", browser_notice(name, &url, started.expires_in));
    let (decision, browser) = tokio::select! {
        biased;
        _ = &mut interrupt => return Err(CliError::new(
            Category::Interrupted,
            "login_interrupted",
            "Stopped waiting for approval. This login cannot be resumed; start a new one if it is still wanted.",
        ).with_recovery("miy", &["--context", name, "auth", "login"]).into()),
        received = loopback.decision(&state) => received,
        _ = &mut expiry => return Err(auth_error(
            "login_expired",
            "No approval reached this computer in time. Start a new login if it is still wanted. If the approving browser runs on another computer, add --device-code.",
        ).with_recovery("miy", &["--context", name, "auth", "login"]).into()),
    };
    let cli_loopback::Decision::Approved(code) = decision else {
        browser.return_to(&url).await;
        // No recovery command: a refusal must not start another login by itself.
        return Err(CliError::new(
            Category::Auth,
            "login_denied",
            "The request was declined in the browser. Start another login only if the user asks for it.",
        )
        .into());
    };
    // From here the code is being used, so finish even if Ctrl-C arrives.
    let issued = public_post(
        context,
        "/auth/cli/token",
        json!({"grantType":"authorization_code","id":started.id,"clientId":client_id,
            "redirectUri":redirect_uri,"code":code,"codeVerifier":verifier}),
    )
    .await
    .and_then(|reply| credential_from_reply(reply, &context.origin));
    let result = match issued {
        Ok(credential) => connect(&root, name, context, credential, interrupt.as_mut()).await,
        Err(error) => {
            let mut safe = crate::cli_error::classify(&error);
            if matches!(
                safe.code.as_str(),
                "access_denied" | "expired_token" | "invalid_grant"
            ) {
                safe = CliError::new(
                    Category::Auth,
                    "login_not_approved",
                    "The approval expired, was already used or was withdrawn. Start a new login.",
                );
            } else {
                safe.message = "The sign-in could not be confirmed after approval. Check the connection and start a new login. If this repeats, check your CLI connections in the console for an incomplete sign-in.".into();
            }
            Err(safe.into())
        }
    };
    match result {
        Ok(result) => {
            browser.return_to(&url).await;
            Ok(Some(result))
        }
        Err(failure) => {
            browser.failed().await;
            Err(after_approval(name, "after_browser_approval", *failure).into())
        }
    }
}

/// Shown while the command waits. An agent gets one JSON line on stderr, so that
/// stdout still carries exactly one result.
fn browser_notice(name: &str, url: &str, seconds: i64) -> String {
    if at_terminal() {
        return format!(
            "Your browser is opening {url}\nApprove the sign-in there within {} minutes. This command then finishes by itself.\nIs your browser on another computer? Press Ctrl-C and run: miy --context {name} auth login --device-code",
            seconds / 60
        );
    }
    json!({"event":"login_waiting","context":name,"approvalUrl":url,"expiresIn":seconds,
        "say":format!("Approve the MIY sign-in in the browser window that just opened. If you do not see it, open {url} in your usual browser on this computer. It expires in {seconds} seconds. I will continue as soon as you approve."),
        "rules":APPROVAL_RULES})
    .to_string()
}

/// All failures after an approval was exchanged require a fresh login.
/// Keep the intended server even when the CLI default context is different.
fn after_approval(context: &str, phase: &str, mut failure: CliError) -> CliError {
    failure.retryable = false;
    failure.details["phase"] = json!(phase);
    failure.with_recovery("miy", &["--context", context, "auth", "login"])
}

fn after_exchange(flow: &Flow, removed: bool, mut failure: CliError) -> CliError {
    failure.details["loginFlowRemoved"] = json!(removed);
    after_approval(&flow.context, "after_device_exchange", failure)
}

fn invalid_approval(flow: &Flow, removed: bool) -> CliError {
    let mut failure = invalid_response();
    failure.message = "The approval response was invalid. Start a new login and check your connections for an incomplete sign-in.".into();
    after_exchange(flow, removed, failure)
}

async fn wait(id: Uuid) -> Result<Value> {
    let root = cli_config::root()?;
    let initial = load_flow(&root, id)?;
    let _lock = lock(&root, &flow_key(&initial)).await?;
    let mut flow = load_flow(&root, id)?;
    let (name, context) = cli_config::selected()?;
    if name != flow.context || context.origin != flow.origin {
        return Err(CliError::new(
            Category::Conflict,
            "login_context_mismatch",
            "Select the context that started this login before waiting.",
        )
        .with_recovery(
            "miy",
            &["--context", &flow.context, "auth", "wait", &id.to_string()],
        )
        .into());
    }
    let secret: FlowSecret =
        serde_json::from_str(&vault_get(&root, &flow_key(&flow))?.ok_or_else(|| {
            auth_error(
                "login_secret_unavailable",
                "The saved login secret is unavailable; start a new login.",
            )
        })?)
        .map_err(|_| {
            auth_error(
                "invalid_login_secret",
                "The saved login secret is invalid; start a new login.",
            )
        })?;
    if secret.schema_version != 1
        || secret.id != id
        || secret.origin != flow.origin
        || !valid_secret(&secret.device_code, "miy_device_")
    {
        return Err(auth_error(
            "login_secret_binding_invalid",
            "The login secret does not match the saved login request.",
        )
        .into());
    }
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    loop {
        if now() >= flow.expires_at {
            clean_flow(&root, &flow);
            return Err(restart_login(
                &flow,
                "login_expired",
                "The login request expired; start a new login.",
            )
            .into());
        }
        let delay = (flow.next_poll_at - now())
            .max(0)
            .min(flow.expires_at - now());
        tokio::select! {
            _ = &mut interrupt => return Err(interrupted(&flow).into()),
            _ = tokio::time::sleep(Duration::from_secs(delay as u64)) => {}
        }
        if now() >= flow.expires_at {
            continue;
        }
        // Persist throttling before the request so another invocation respects it.
        flow.next_poll_at = now() + flow.interval as i64;
        save_flow(&root, &flow)?;
        let request = public_post(
            &context,
            "/auth/cli/token",
            json!({"grantType":"device_code","id":id,"deviceCode":secret.device_code}),
        );
        let reply = tokio::select! {
            _ = &mut interrupt => return Err(interrupted(&flow).into()),
            reply = request => reply,
        };
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => {
                let mut classified = crate::cli_error::classify(&error);
                if classified.code == "rate_limited" {
                    classified.message = "Too many authentication requests. Wait a minute, then use auth wait if the login has not expired. Otherwise start a new login.".into();
                    classified.details["loginId"] = json!(flow.id);
                    classified.details["expiresAt"] = json!(flow.expires_at);
                    return Err(classified
                        .with_recovery(
                            "miy",
                            &[
                                "--context",
                                &flow.context,
                                "auth",
                                "wait",
                                &flow.id.to_string(),
                            ],
                        )
                        .into());
                }
                if matches!(
                    classified.code.as_str(),
                    "access_denied" | "expired_token" | "invalid_grant"
                ) {
                    clean_flow(&root, &flow);
                    return Err(restart_login(
                        &flow,
                        "login_not_approved",
                        "The login request was denied, expired or consumed; start a new login.",
                    )
                    .into());
                }
                return Err(error);
            }
        };
        let approved = reply["status"] == "approved";
        let parsed: TokenReply = serde_json::from_value(reply).map_err(|_| {
            if approved {
                invalid_approval(&flow, clean_flow(&root, &flow))
            } else {
                invalid_response()
            }
        })?;
        match parsed {
            TokenReply::Pending { interval } | TokenReply::SlowDown { interval } => {
                if !(1..=60).contains(&interval) {
                    return Err(invalid_response().into());
                }
                flow.interval = flow.interval.max(interval);
                flow.next_poll_at = now() + flow.interval as i64;
                save_flow(&root, &flow)?;
            }
            TokenReply::Approved { .. } => {
                // The server consumed this approval. Even a later identity or
                // storage error cannot be retried with the same device code.
                let cleanup = clean_flow(&root, &flow);
                let credential = credential_from_token(parsed, &flow.origin)
                    .map_err(|_| invalid_approval(&flow, cleanup))?;
                return match connect(
                    &root,
                    &flow.context,
                    &context,
                    credential,
                    interrupt.as_mut(),
                )
                .await
                {
                    Ok(mut result) => {
                        result["loginFlowRemoved"] = json!(cleanup);
                        Ok(result)
                    }
                    Err(failure) => Err(after_exchange(&flow, cleanup, *failure).into()),
                };
            }
        }
    }
}

/// Verify an issued credential, store it and select its account. On failure the
/// previous login stays in place and the new session is closed.
async fn connect(
    root: &Path,
    name: &str,
    context: &cli_config::Context,
    credential: Credential,
    mut interrupt: std::pin::Pin<&mut impl Future<Output = std::io::Result<()>>>,
) -> Result<Value, Box<CliError>> {
    let key = credential_key(context, &credential.user_id);
    let prepare = async {
        let me = verify_identity(context, &credential).await?;
        let guard = lock(root, &key).await?;
        let current = cli_config::named(name)?;
        if current.origin != context.origin {
            return Err(auth_error(
                "login_context_changed",
                "The context server changed during login; start a new login.",
            )
            .into());
        }
        let previous = vault_get(root, &key)?;
        Ok::<_, anyhow::Error>((me, guard, previous))
    };
    // Ctrl-C while checking the account can still leave the old login untouched.
    // Once the local commit starts, finish it.
    let prepared = tokio::select! {
        _ = &mut interrupt => Err(CliError::new(
            Category::Interrupted,
            "login_verification_interrupted",
            "Stopped after approval. Start a new login to connect.",
        ).into()),
        result = prepare => result,
    };
    let (me, _credential_lock, previous) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            // The exchange issued a session even if we could not verify its
            // identity or prepare local storage.
            let revoked = revoke_issued(context, &credential).await;
            let mut safe = crate::cli_error::classify(&error);
            if safe.category == Category::Network {
                safe.message = if safe.code == "rate_limited" {
                    "Too many authentication requests. Wait a minute, then start a new login. This approval has already been used."
                } else {
                    "Could not verify the account after approval. Check the connection and start a new login."
                }
                .into();
            }
            safe.details["remoteSessionRevoked"] = json!(revoked);
            return Err(safe.into());
        }
    };
    if let Err(error) = persist(root, context, &credential) {
        let revoked = revoke_issued(context, &credential).await;
        let mut details = crate::cli_error::classify(&error).details;
        details["credentialStored"] = json!(false);
        details["remoteSessionRevoked"] = json!(revoked);
        return Err(CliError::new(
            Category::Environment,
            "login_credential_not_saved",
            "The issued session could not be saved. Repair credential storage and start a new login.",
        )
        .with_details(details)
        .into());
    }
    let Ok(switched) = cli_config::set_user(name, Some(credential.user_id.clone())) else {
        let restored = match previous {
            Some(previous) => vault_set(root, &key, &previous).is_ok(),
            None => vault_remove(root, &key).is_ok(),
        };
        let revoked = revoke_issued(context, &credential).await;
        return Err(CliError::new(
            Category::Environment,
            "login_context_update_failed",
            "The context could not be updated. Local rollback and remote revocation were attempted; repair the context and start a new login.",
        )
        .with_details(json!({
            "contextUpdated":false,
            "previousCredentialRestored":restored,
            "remoteSessionRevoked":revoked
        }))
        .into());
    };
    let mut result = json!({"status":"authenticated","context":name,"userId":credential.user_id,
        "sessionId":credential.session_id,"expiresAt":credential.expires_at,"refreshExpiresAt":credential.refresh_expires_at,
        "say":format!("Signed in to {} as {}. This connection appears under My CLI connections in the console, where you can end it.", context.origin, display_name(&me, &credential)),
        "next":[{"program":"miy","args":["--context",name,"doctor","--for","operate"]}]});
    if switched {
        result["accountChanged"] = json!(true);
        result["previousAccountNotice"] = json!(
            "You switched accounts. This does not sign out the previous account. The previous user can review and close CLI connections in their portal settings."
        );
    }
    // The replacement is now durable. Never revoke the previous session on a
    // failed save or while rollback may still need it.
    if let Some(previous) = previous {
        result["previousSession"] =
            retire_replaced_session(context, name, &credential, &previous).await;
    }
    Ok(result)
}

fn display_name<'a>(me: &'a Value, credential: &'a Credential) -> &'a str {
    me["name"]
        .as_str()
        .filter(|name| valid_user(name))
        .unwrap_or(&credential.user_id)
}

fn restart_login(flow: &Flow, code: &str, message: &str) -> CliError {
    CliError::new(Category::Auth, code, format!("{message} Run: miy --context {} auth login", flow.context))
        .with_details(json!({"loginId":flow.id,"expiresAt":flow.expires_at,"expiresIn":(flow.expires_at-now()).max(0)}))
        .with_recovery("miy", &["--context", &flow.context, "auth", "login"])
}

fn interrupted(flow: &Flow) -> CliError {
    CliError::new(
        Category::Interrupted,
        "login_wait_interrupted",
        "Stopped waiting locally; the login request remains available until it expires.",
    )
    .with_details(json!({"loginId":flow.id,"expiresAt":flow.expires_at}))
    .with_recovery(
        "miy",
        &[
            "--context",
            &flow.context,
            "auth",
            "wait",
            &flow.id.to_string(),
        ],
    )
}

fn validate_development(origin: &str, account: &str) -> Result<()> {
    let url = url::Url::parse(origin).map_err(|_| invalid_response())?;
    if url.scheme() != "http"
        || !matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
        || !crate::contract::valid_id(account)
    {
        return Err(CliError::new(
            Category::Usage,
            "development_login_requires_loopback_origin",
            "--account is allowed only for an explicit HTTP loopback development server.",
        )
        .into());
    }
    Ok(())
}

async fn development_approve(
    context: &cli_config::Context,
    flow: &Flow,
    account: &str,
) -> Result<()> {
    validate_development(&context.origin, account)?;
    let client = crate::cli_client::client(context.ca_file.as_deref(), HTTP_SECONDS)?;
    // Discover the fixed console before creating any browser credential. Only
    // the explicit loopback development helper follows this second origin.
    let options = self::response(
        client
            .get(format!("{}/auth/options", context.origin))
            .send()
            .await
            .map_err(crate::cli_error::transport)?,
    )
    .await?;
    let console = options["consoleOrigin"]
        .as_str()
        .ok_or_else(invalid_response)?;
    validate_development(console, account)?;
    if options["developmentLogin"] != true {
        return Err(invalid_response().into());
    }
    let response = client
        .post(format!("{console}/auth/development"))
        .header("origin", console)
        .json(&json!({"account":account}))
        .send()
        .await
        .map_err(crate::cli_error::transport)?;
    if !response.status().is_success() {
        self::response(response).await?;
        unreachable!();
    }
    let cookie = response
        .headers()
        .get(reqwest::header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .filter(|value| !value.is_empty() && value.len() <= 4096)
        .ok_or_else(invalid_response)?
        .to_owned();
    let me = self::response(
        client
            .get(format!("{console}/api/v1/me"))
            .header("cookie", &cookie)
            .send()
            .await
            .map_err(crate::cli_error::transport)?,
    )
    .await?;
    let csrf = me["csrf"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 4096)
        .ok_or_else(invalid_response)?;
    self::response(
        client
            .post(format!(
                "{}/api/v1/cli/devices/{}/decision",
                console, flow.id
            ))
            .header("cookie", &cookie)
            .header("origin", console)
            .header("x-miy-csrf", csrf)
            .json(&json!({"userCode":flow.user_code,"decision":"approve"}))
            .send()
            .await
            .map_err(crate::cli_error::transport)?,
    )
    .await?;
    Ok(())
}

async fn logout(local_only: bool) -> Result<Value> {
    let (name, context) = cli_config::selected()?;
    let Some(user) = context.user_id.as_deref() else {
        return Ok(json!({"signedOut":true,"alreadySignedOut":true,"remoteRevoked":false}));
    };
    let root = cli_config::root()?;
    let key = credential_key(&context, user);
    let _lock = lock(&root, &key).await?;
    if !local_only {
        let credential = read_credential(&root, &context, user)?;
        let revoked=public_post(&context,"/auth/cli/revoke",json!({"refreshToken":credential.refresh_token})).await
            .map_err(|_|CliError::new(Category::Network,"logout_remote_failed","Server revocation could not be confirmed. Local credentials were retained; retry or explicitly use --local-only.")
                .with_details(json!({"remoteRevoked":null,"localCredentialsRemoved":false}))
                .with_recovery("miy",&["--context",&name,"auth","logout"]))?;
        if revoked["revoked"] != true {
            return Err(CliError::new(
                Category::Network,
                "logout_remote_unconfirmed",
                "The server did not confirm revocation; local credentials were retained.",
            )
            .with_details(json!({"remoteRevoked":null,"localCredentialsRemoved":false}))
            .with_recovery("miy", &["--context", &name, "auth", "logout"])
            .into());
        }
    }
    vault_remove(&root, &key).map_err(|_| {
        CliError::new(
            Category::Environment,
            "logout_local_cleanup_failed",
            "Server revocation and local removal are separate; local credential removal failed.",
        )
        .with_details(json!({"remoteRevoked":!local_only,"localCredentialsRemoved":false}))
        .with_recovery(
            "miy",
            &["--context", &name, "auth", "logout", "--local-only"],
        )
    })?;
    cli_config::set_user(&name,None).map_err(|_|CliError::new(Category::Environment,"logout_context_cleanup_failed","The credential was removed but the context user binding could not be cleared.")
        .with_details(json!({"remoteRevoked":!local_only,"localCredentialsRemoved":true,"contextUpdated":false}))
        .with_recovery("miy",&["--context",&name,"auth","logout","--local-only"]))?;
    Ok(
        json!({"signedOut":true,"context":name,"remoteRevoked":!local_only,"localCredentialsRemoved":true}),
    )
}

async fn revoke_session(context: &cli_config::Context, token: &str, id: Uuid) -> Result<Value> {
    let value = authenticated(
        context,
        token,
        &format!("/api/v1/cli/sessions/{id}"),
        reqwest::Method::DELETE,
    )
    .await?;
    if value["id"].as_str() != Some(&id.to_string()) || value["revoked"] != true {
        return Err(invalid_response().into());
    }
    Ok(json!({"id":id,"revoked":true}))
}

/// Only the origin and user whose credential was overwritten share this
/// storage slot. Ask the server as that user to close exactly the old ID.
async fn retire_replaced_session(
    context: &cli_config::Context,
    name: &str,
    current: &Credential,
    previous: &str,
) -> Value {
    if let Ok(old) = serde_json::from_str::<Credential>(previous)
        && validate_credential(&old, &context.origin, &current.user_id).is_ok()
    {
        if old.session_id == current.session_id {
            return json!({"status":"unchanged"});
        }
        if revoke_session(context, &current.access_token, old.session_id)
            .await
            .is_ok()
        {
            return json!({"status":"revoked"});
        }
    }
    json!({
        "status":"unconfirmed",
        "message":"Signed in. The previous CLI session may still be active. Review your connections and revoke it if needed.",
        "recovery":{"executable":"miy","args":["--context",name,"auth","sessions","list"]}
    })
}

async fn revoke_issued(context: &cli_config::Context, credential: &Credential) -> bool {
    public_post(
        context,
        "/auth/cli/revoke",
        json!({"refreshToken":credential.refresh_token}),
    )
    .await
    .is_ok_and(|value| value["revoked"] == true)
}

pub async fn execute(command: AuthCommand) -> Result<Value> {
    match command {
        AuthCommand::Login {
            agent,
            device_code,
            no_wait,
            no_open,
            account,
        } => login(agent, device_code, no_wait, no_open, account).await,
        AuthCommand::Wait { id } => wait(id).await,
        AuthCommand::Logout { local_only } => logout(local_only).await,
        AuthCommand::Status => {
            let session = refreshed(&session()?).await?;
            let name = session.context.as_deref().ok_or_else(|| {
                auth_error(
                    "context_required",
                    "Select a context before inspecting authentication.",
                )
            })?;
            let context = context_for_session(&session)?;
            let credential = read_credential(
                &cli_config::root()?,
                &context,
                session.user_id.as_deref().unwrap_or_default(),
            )?;
            // `refreshed` above judged the mark under the lock; this second read is
            // unlocked and may see another process's refresh in flight.
            unexpired(&credential)?;
            let me = verify_identity(&context, &credential).await?;
            Ok(
                json!({"authenticated":true,"context":name,"userId":credential.user_id,"sessionId":credential.session_id,
                "expiresAt":credential.expires_at,"refreshExpiresAt":credential.refresh_expires_at,
                "delegation":public_delegation(&me["delegation"])}),
            )
        }
        AuthCommand::Delegations { command } => delegation_command(command).await,
        AuthCommand::Sessions { command } => {
            let session = refreshed(&session()?).await?;
            let context = context_for_session(&session)?;
            let token = session.token.as_deref().ok_or_else(|| {
                auth_error("login_required", "Sign in before inspecting sessions.")
            })?;
            match command {
                SessionCommand::List => {
                    let mut endpoint =
                        url::Url::parse(&format!("{}/api/v1/cli/sessions", context.origin))
                            .map_err(|_| invalid_response())?;
                    let options = cli_config::options();
                    endpoint.query_pairs_mut().append_pair(
                        "limit",
                        &if options.limit == 0 {
                            50
                        } else {
                            options.limit.min(200)
                        }
                        .to_string(),
                    );
                    if let Some(cursor) = options.cursor.as_deref() {
                        endpoint.query_pairs_mut().append_pair("cursor", cursor);
                    }
                    let path = format!(
                        "{}?{}",
                        endpoint.path(),
                        endpoint.query().unwrap_or_default()
                    );
                    let value = authenticated(&context, token, &path, reqwest::Method::GET).await?;
                    let list: SessionList =
                        serde_json::from_value(value).map_err(|_| invalid_response())?;
                    Ok(serde_json::to_value(list)?)
                }
                SessionCommand::Revoke { id } => {
                    cli_config::confirm(&format!("Revoke CLI session {id}?"))?;
                    revoke_session(&context, token, id).await
                }
            }
        }
    }
}

async fn delegation_command(command: DelegationCommand) -> Result<Value> {
    if let DelegationCommand::Import { credential_file } = command {
        crate::platform::reject_reparse(&credential_file).map_err(|_| storage_error())?;
        let metadata = std::fs::metadata(&credential_file).map_err(|_| storage_error())?;
        if !metadata.is_file() || metadata.len() > BODY_LIMIT as u64 {
            return Err(storage_error().into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if metadata.mode() & 0o077 != 0 || metadata.nlink() != 1 {
                return Err(storage_error().into());
            }
        }
        let bytes = std::fs::read(&credential_file).map_err(|_| storage_error())?;
        let exported: DelegatedCredential =
            serde_json::from_slice(&bytes).map_err(|_| invalid_response())?;
        let (name, context) = cli_config::selected()?;
        let root = cli_config::root()?;
        let credential = exported.credential;
        validate_credential(&credential, &context.origin, &credential.user_id)?;
        usable(&credential)?;
        if exported.schema_version != 1
            || exported.delegation_id.is_nil()
            || credential.expires_at <= now()
        {
            return Err(auth_error("delegation_import_invalid","The delegation file is invalid or its access credential expired. Issue a new delegation.").into());
        }
        let _lock = lock(&root, &credential_key(&context, &credential.user_id)).await?;
        if context.user_id.is_some()
            || vault_get(&root, &credential_key(&context, &credential.user_id))?.is_some()
        {
            return Err(CliError::new(Category::Conflict,"delegation_import_requires_isolated_config","Use a separate MIY_CONFIG_DIR and an unsigned-in context; delegation import never replaces an existing credential.").into());
        }
        let me = authenticated(
            &context,
            &credential.access_token,
            "/api/v1/me",
            reqwest::Method::GET,
        )
        .await?;
        if me["id"] != credential.user_id
            || me["delegation"]["id"] != exported.delegation_id.to_string()
        {
            return Err(auth_error(
                "delegation_binding_invalid",
                "The credential does not match the expected server delegation.",
            )
            .into());
        }
        persist(&root, &context, &credential)?;
        if cli_config::set_user(&name, Some(credential.user_id.clone())).is_err() {
            let _ = vault_remove(&root, &credential_key(&context, &credential.user_id));
            return Err(storage_error().into());
        }
        return Ok(
            json!({"imported":true,"context":name,"delegation":me["delegation"],"credentialFileRetained":true}),
        );
    }
    let session = refreshed(&session()?).await?;
    let context = context_for_session(&session)?;
    let token = session
        .token
        .as_deref()
        .ok_or_else(|| auth_error("login_required", "Sign in before managing delegations."))?;
    match command {
        DelegationCommand::Create {
            environment,
            actions,
            name,
            expires_in,
            credential_file,
        } => {
            anyhow::ensure!(
                cli_config::options().app.is_some() || cli_config::options().app_instance.is_some(),
                CliError::new(
                    Category::Usage,
                    "app_required",
                    "Select the app with --app-instance UUID or --app KEY."
                )
            );
            let app = crate::cli_app_instance::selected(&session).await?.app_id;
            if std::fs::symlink_metadata(&credential_file).is_ok() {
                return Err(CliError::new(
                    Category::Conflict,
                    "credential_file_exists",
                    "Choose a new private credential file path.",
                )
                .into());
            }
            // Create the private destination before issuing credentials; reject
            // an unwritable path before the remote side effect.
            crate::platform::write_private(&credential_file, b"{}\n")
                .map_err(|_| storage_error())?;
            let client = crate::cli_client::client(context.ca_file.as_deref(), HTTP_SECONDS)?;
            let result=async {
                response(client.post(format!("{}/api/v1/delegations",context.origin)).bearer_auth(token)
                    .json(&json!({"appId":app,"environment":environment,"actions":actions,"name":name,"expiresIn":expires_in}))
                    .send().await.map_err(crate::cli_error::transport)?).await
            }.await;
            let value = match result {
                Ok(value) => value,
                Err(error) => {
                    let _ = std::fs::remove_file(&credential_file);
                    return Err(error);
                }
            };
            let credential = credential_from_reply(value["credential"].clone(), &context.origin)?;
            let id: Uuid = serde_json::from_value(value["delegation"]["id"].clone())
                .map_err(|_| invalid_response())?;
            let exported = DelegatedCredential {
                schema_version: 1,
                delegation_id: id,
                credential,
            };
            if crate::platform::write_private(
                &credential_file,
                &serde_json::to_vec_pretty(&exported)?,
            )
            .is_err()
            {
                let revoked = revoke_issued(&context, &exported.credential).await;
                let _ = std::fs::remove_file(&credential_file);
                return Err(storage_error()
                    .with_details(json!({"credentialStored":false,"remoteSessionRevoked":revoked}))
                    .into());
            }
            Ok(
                json!({"delegation":value["delegation"],"credentialFile":credential_file,"credentialStored":true}),
            )
        }
        DelegationCommand::List => {
            let options = cli_config::options();
            let mut endpoint = url::Url::parse(&format!("{}/api/v1/delegations", context.origin))
                .map_err(|_| invalid_response())?;
            endpoint.query_pairs_mut().append_pair(
                "limit",
                &if options.limit == 0 {
                    50
                } else {
                    options.limit.min(200)
                }
                .to_string(),
            );
            if let Some(cursor) = &options.cursor {
                endpoint.query_pairs_mut().append_pair("cursor", cursor);
            }
            authenticated(
                &context,
                token,
                &format!(
                    "{}?{}",
                    endpoint.path(),
                    endpoint.query().unwrap_or_default()
                ),
                reqwest::Method::GET,
            )
            .await
        }
        DelegationCommand::Revoke { id } => {
            cli_config::confirm(&format!("Revoke delegation {id}?"))?;
            authenticated(
                &context,
                token,
                &format!("/api/v1/delegations/{id}"),
                reqwest::Method::DELETE,
            )
            .await
        }
        DelegationCommand::Import { .. } => unreachable!(),
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SessionList {
    sessions: Vec<SessionSummary>,
    next_cursor: Option<String>,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SessionSummary {
    id: Uuid,
    client_name: String,
    created_at: chrono::DateTime<chrono::Utc>,
    expires_at: chrono::DateTime<chrono::Utc>,
    last_used_at: chrono::DateTime<chrono::Utc>,
    revoked_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credential() -> Credential {
        Credential {
            schema_version: 1,
            origin: "https://platform.example".into(),
            user_id: "alice".into(),
            session_id: Uuid::new_v4(),
            access_token: format!("miy_access_{}", "a".repeat(40)),
            refresh_token: format!("miy_refresh_{}", "b".repeat(40)),
            expires_at: now() + 900,
            refresh_expires_at: now() + 86400,
            reauth_required: false,
        }
    }

    #[test]
    fn status_reports_server_granted_actions_without_credentials() {
        let delegated = public_delegation(
            &json!({"appKey":"inventory","appInstanceId":Uuid::nil(),"actions":["read"],"environment":"dev","expiresAt":"date","accessToken":"private"}),
        );
        assert_eq!(delegated["actions"], json!(["read"]));
        assert!(delegated.get("accessToken").is_none());
        assert!(public_delegation(&Value::Null).is_null());
    }
    #[test]
    fn credentials_are_bound_to_origin_and_subject_and_uncertain_rotation_fails_closed() {
        let mut credential = credential();
        assert!(validate_credential(&credential, "https://platform.example", "alice").is_ok());
        assert!(validate_credential(&credential, "https://other.example", "alice").is_err());
        assert!(validate_credential(&credential, "https://platform.example", "bob").is_err());
        assert!(usable(&credential).is_ok());
        credential.reauth_required = true;
        assert_eq!(
            usable(&credential)
                .unwrap_err()
                .downcast_ref::<CliError>()
                .unwrap()
                .category,
            Category::Auth
        );
        // Read without the lock, the mark may be another process's refresh in flight:
        // only an expired refresh session is final before `refreshed` takes the lock.
        assert!(unexpired(&credential).is_ok());
        credential.refresh_expires_at = now() - 1;
        assert_eq!(
            unexpired(&credential)
                .unwrap_err()
                .downcast_ref::<CliError>()
                .unwrap()
                .code,
            "reauthentication_required"
        );
        assert!(REFRESH_LOCK_WAIT > Duration::from_secs(2 * HTTP_SECONDS));
    }

    #[test]
    fn optional_agent_is_only_a_known_device_label() {
        use clap::ValueEnum;
        assert_eq!(LoginAgent::from_client_name("miy CLI"), None);
        assert_eq!(LoginAgent::from_client_name("Other Codex device"), None);
        assert_eq!(
            LoginAgent::from_client_name("miy CLI (Claude Code)"),
            Some(LoginAgent::ClaudeCode)
        );
        assert!(LoginAgent::from_str("arbitrary device", false).is_err());
        for agent in LoginAgent::value_variants() {
            assert_eq!(
                LoginAgent::from_client_name(agent.client_name()),
                Some(*agent)
            );
            assert_eq!(json!(agent), agent.to_possible_value().unwrap().get_name());
        }
    }

    #[test]
    fn public_flow_metadata_excludes_private_device_and_session_tokens() {
        let flow = Flow {
            schema_version: 1,
            id: Uuid::new_v4(),
            context: "dev".into(),
            origin: "http://localhost:18000".into(),
            user_code: "ABCDE-FGHJK".into(),
            expires_at: now() + 300,
            interval: 5,
            next_poll_at: 0,
        };
        let value = pending(&flow, DeviceCodeReason::NoDisplay);
        assert_eq!(value["next"][0]["args"][0], "--context");
        assert_eq!(value["deviceCodeReason"], "no_display");
        assert_eq!(value["userCode"], "ABCDE-FGHJK");
        for forbidden in [
            "deviceCode",
            "accessToken",
            "refreshToken",
            "cookie",
            "csrf",
        ] {
            assert!(value.get(forbidden).is_none());
            assert!(
                serde_json::to_value(&flow)
                    .unwrap()
                    .get(forbidden)
                    .is_none()
            );
        }
    }

    #[test]
    fn wire_validation_rejects_unknown_fields_and_unexpected_secret_formats() {
        let credential = credential();
        let mut value = json!({"status":"approved","sessionId":credential.session_id,"userId":"alice",
            "accessToken":credential.access_token,"refreshToken":credential.refresh_token,"tokenType":"Bearer","expiresIn":900,
            "refreshExpiresAt":chrono::Utc::now()+chrono::Duration::days(1)});
        assert!(credential_from_reply(value.clone(), "https://platform.example").is_ok());
        value["unexpected"] = json!("TOKEN-SENTINEL");
        let error = credential_from_reply(value, "https://platform.example")
            .err()
            .unwrap();
        assert!(!error.to_string().contains("TOKEN-SENTINEL"));
        assert!(!valid_secret("miy_refresh_short", "miy_refresh_"));
    }

    #[test]
    fn development_shortcut_is_explicit_http_loopback_only() {
        assert!(validate_development("http://127.0.0.1:18000", "admin").is_ok());
        assert!(validate_development("http://[::1]:18000", "admin").is_ok());
        assert!(validate_development("https://platform.example", "admin").is_err());
        assert!(validate_development("http://platform.example", "admin").is_err());
        assert!(!valid_user_code("TOKEN-SENTINEL"));
    }

    #[test]
    fn login_rate_limit_explains_when_and_how_to_resume() {
        let failure = auth_http_error(reqwest::StatusCode::TOO_MANY_REQUESTS, None);
        assert_eq!(failure.code, "rate_limited");
        assert!(failure.retryable && failure.message.contains("Wait a minute"));
        assert!(!failure.message.contains("auth wait"));
        let failure = auth_http_error(
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            Some(&json!({"error":{"code":"invalid_grant"}})),
        );
        assert!(is_rate_limited(&failure.into()));
    }

    #[test]
    fn authentication_errors_do_not_reflect_credentials_or_request_ids() {
        let secret = format!("miy_refresh_{}", "a".repeat(40));
        let failure = auth_http_error(
            reqwest::StatusCode::UNAUTHORIZED,
            Some(&json!({"error":{"code":secret,"requestId":secret}})),
        );
        assert_eq!(failure.category, Category::Auth);
        let rendered = serde_json::to_string(&failure).unwrap();
        assert!(!rendered.contains(&secret));
        let failure = auth_http_error(
            reqwest::StatusCode::FORBIDDEN,
            Some(&json!({"error":{"code":"user_disabled"}})),
        );
        assert_eq!(failure.code, "user_disabled");
        assert!(failure.message.contains("administrator"));
    }

    #[tokio::test]
    async fn authentication_lock_serializes_writers_and_has_a_bounded_wait() {
        let root = tempfile::tempdir().unwrap();
        let key = "a".repeat(64);
        let first = lock_with_timeout(root.path(), &key, Duration::from_millis(20))
            .await
            .unwrap();
        let error = lock_with_timeout(root.path(), &key, Duration::from_millis(20))
            .await
            .err()
            .unwrap();
        assert_eq!(
            error.downcast_ref::<CliError>().unwrap().category,
            Category::Conflict
        );
        drop(first);
        assert!(
            lock_with_timeout(root.path(), &key, Duration::from_millis(20))
                .await
                .is_ok()
        );
    }
}
