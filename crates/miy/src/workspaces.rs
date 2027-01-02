//! Read-only service navigation for the authenticated production portal.
use crate::{
    State,
    auth::{BrowserPurpose, Principal},
    http::{ApiError, ApiResult},
    policy,
};
use axum::{Extension, Json, extract::State as S};
use serde_json::{Value, json};
use sqlx::Row;
use std::{env, time::Duration};
use uuid::Uuid;

pub struct CodexLauncher {
    origin: String,
    port: u16,
    client: reqwest::Client,
}

impl CodexLauncher {
    pub fn from_env() -> anyhow::Result<Option<Self>> {
        let Some(origin) = env::var_os("MIY_CODEX_ORIGIN") else {
            return Ok(None);
        };
        let origin = crate::server_origin::validate(
            origin
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("invalid Codex origin"))?,
            false,
        )?;
        anyhow::ensure!(origin.starts_with("https://"), "Codex requires HTTPS");
        Ok(Some(Self {
            origin,
            port: env::var("MIY_CODEX_LAUNCHER_PORT")?.parse()?,
            client: reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(1))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
        }))
    }

    async fn for_user(&self, subject: &str) -> Option<&str> {
        let id = Uuid::parse_str(subject).ok()?;
        // No browser cookie or token leaves the portal.
        let check = self
            .client
            .get(format!("http://127.0.0.1:{}/allowed/{id}", self.port))
            .send()
            .await;
        match check.map(|r| r.status()) {
            Ok(reqwest::StatusCode::NO_CONTENT) => Some(self.origin.as_str()),
            Ok(reqwest::StatusCode::FORBIDDEN) => None,
            _ => {
                tracing::warn!("Codex launcher permission check unavailable");
                None
            }
        }
    }
}

pub async fn list(
    S(state): S<State>,
    Extension(p): Extension<Principal>,
) -> ApiResult<Json<Value>> {
    if p.browser_purpose != Some(BrowserPurpose::Portal) || p.delegation_id.is_some() {
        return Err(ApiError::forbidden());
    }
    let dev_use = policy::may_use_sql("u.id", "a.id", "'dev'");
    let row = sqlx::query(&format!(
        "SELECT u.admin, u.admin OR EXISTS(SELECT FROM apps a WHERE {dev_use}) AS dev,
            (SELECT g.environment FROM effective_grants g WHERE g.user_id=u.id AND
               ((g.environment='dev' AND g.permission='develop') OR
                (g.environment='prod' AND g.permission='deploy'))
             ORDER BY g.environment LIMIT 1) AS managed_environment
         FROM users u WHERE u.id=$1 AND u.enabled"
    ))
    .bind(&p.id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(ApiError::forbidden)?;
    let console = if !p.scopes.iter().any(|s| s == "miy.dev") {
        None
    } else if row.get::<bool, _>("admin") {
        Some("admin")
    } else {
        row.get::<Option<&str>, _>("managed_environment")
    };
    let codex = match &state.auth.codex_launcher {
        Some(launcher) => launcher.for_user(&p.id).await,
        None => None,
    };
    Ok(Json(
        json!({"dev": row.get::<bool,_>("dev"), "console": console, "codexOrigin": codex}),
    ))
}

/// What the signed-in person is making: their own registered apps and whether a CLI
/// is connected. It reads only this person's record and grants nothing: the dev
/// portal and the console decide access again when a link is followed.
pub async fn making(
    S(state): S<State>,
    Extension(p): Extension<Principal>,
) -> ApiResult<Json<Value>> {
    if p.browser_purpose != Some(BrowserPurpose::Portal) || p.delegation_id.is_some() {
        return Err(ApiError::forbidden());
    }
    crate::auth_sessions::ensure_active(&state.pool, &p.id).await?;
    let connected: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM cli_sessions
           WHERE user_id=$1 AND revoked_at IS NULL AND expires_at>now())",
    )
    .bind(&p.id)
    .fetch_one(&state.pool)
    .await?;
    let apps: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object(
            'appId',a.id,'appInstanceId',a.app_instance_id,'appKey',a.app_key,'name',a.name,
            'iconKey',a.dev_icon_key,
            'testable',coalesce(dev.runtime_status='running',false) AND NOT coalesce(c.disabled,false),
            'inReview',EXISTS(SELECT FROM promotion_requests q WHERE q.app_id=a.id AND q.decision IS NULL),
            'inUse',coalesce(prod.runtime_status='running',false) AND NOT coalesce(c.disabled,false))
         FROM apps a
         LEFT JOIN installations dev ON dev.app_id=a.id AND dev.environment='dev'
         LEFT JOIN installations prod ON prod.app_id=a.id AND prod.environment='prod'
         LEFT JOIN app_controls c ON c.app_id=a.id
         WHERE a.owner_subject=$1 ORDER BY a.name,a.id",
    )
    .bind(&p.id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!({"connected": connected, "apps": apps})))
}
