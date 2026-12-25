//! Installation-scoped business capabilities, separate from development tools.
//! Every transport uses the same immutable contract, policy and dispatcher.
//! The only database connection here belongs to the control plane.
use crate::{
    State,
    api_error::{ApiError, ApiResult},
    auth::Principal,
    business_contract::{
        Pin, covered, fingerprint,
        model::{self, Resource},
    },
    contract::hash,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State as S},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use std::{collections::BTreeSet, time::Duration};
use uuid::Uuid;

mod api;
mod application;
mod catalog;
mod dispatch;
mod events;
mod files;
mod grants;
#[cfg(test)]
pub(crate) use grants::check_agent_sign_in;
pub(crate) mod impact;
mod lookup;
mod management;
mod native;
pub(crate) mod oauth;
mod spec;
mod transport;
pub use api::{public_router, tool};
pub use application::app_call;
pub(crate) use catalog::developer;
pub(crate) use files::Upload;
use grants::{Channel, Grant, Subject};
pub use management::private_router;

fn id(value: &Value) -> ApiResult<Uuid> {
    value
        .as_str()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| ApiError::bad("invalid_business_id"))
}
fn denied() -> ApiError {
    ApiError::forbidden_code("business_access_denied")
}
fn stale() -> ApiError {
    ApiError::conflict("business_contract_changed")
}
fn unavailable() -> ApiError {
    ApiError::unavailable("business_provider_unavailable")
}

pub async fn monitor(pool: &PgPool) -> anyhow::Result<()> {
    let mut interval = tokio::time::interval(Duration::from_secs(5));
    let mut next_cleanup = tokio::time::Instant::now();
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        if catalog::backfill(pool).await.is_err() {
            tracing::warn!(event = "business_catalog_retry");
        }
        if tokio::time::Instant::now() >= next_cleanup {
            next_cleanup = tokio::time::Instant::now() + Duration::from_secs(600);
            if events::prune(pool).await.is_err() {
                tracing::warn!(event = "business_cleanup_retry");
            }
            if files::settle(pool).await.is_err() {
                tracing::warn!(event = "business_uploads_retry");
            }
        }
        if events::tick(pool).await.is_err() {
            tracing::warn!(event = "business_events_retry");
        }
    }
}

#[cfg(test)]
pub(crate) use events::{prune as prune_events, tick as tick_events};
#[cfg(test)]
pub(crate) use files::settle as settle_uploads;
