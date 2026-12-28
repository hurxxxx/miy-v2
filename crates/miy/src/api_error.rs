//! HTTP error contract shared by the core and the local preview gateway.
use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;
use uuid::Uuid;

pub type ApiResult<T> = Result<T, ApiError>;
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: String,
}
impl ApiError {
    pub fn bad(code: &str) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: code.into(),
        }
    }
    #[cfg(feature = "server")]
    pub fn bad_owned(code: String) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code,
        }
    }
    pub fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthorized".into(),
        }
    }
    pub fn forbidden() -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: "forbidden".into(),
        }
    }
    /// A refusal the caller can act on (it names why).
    #[cfg(feature = "server")]
    pub fn forbidden_code(code: &str) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: code.into(),
        }
    }
    pub fn not_found() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found".into(),
        }
    }
    pub fn unavailable(code: &str) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: code.into(),
        }
    }
    /// A retired contract: the caller must upgrade rather than retry.
    #[cfg(feature = "server")]
    pub fn gone(code: &str) -> Self {
        Self {
            status: StatusCode::GONE,
            code: code.into(),
        }
    }
    /// An upstream app answered something the gateway refuses to pass on.
    pub fn bad_gateway(code: &str) -> Self {
        Self {
            status: StatusCode::BAD_GATEWAY,
            code: code.into(),
        }
    }
    pub fn conflict(code: &str) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            code: code.into(),
        }
    }
}
impl From<anyhow::Error> for ApiError {
    fn from(_: anyhow::Error) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal_error".into(),
        }
    }
}
impl From<std::io::Error> for ApiError {
    fn from(_: std::io::Error) -> Self {
        Self::bad("artifact_unavailable")
    }
}
impl From<serde_json::Error> for ApiError {
    fn from(_: serde_json::Error) -> Self {
        Self::bad("invalid_json")
    }
}
impl From<url::ParseError> for ApiError {
    fn from(_: url::ParseError) -> Self {
        Self::bad("invalid_url")
    }
}
impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        if let Some(db) = e.as_database_error() {
            if db.is_unique_violation() {
                return Self::conflict("already_exists");
            }
            if db.is_foreign_key_violation() {
                return Self::bad("unknown_reference");
            }
        }
        tracing::error!(event = "database_operation_failed");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "database_error".into(),
        }
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let id = Uuid::new_v4().to_string();
        let message = match self.code.as_str() {
            "deploy_requires_prod" => {
                "The deploy permission is for production. For development deployments, grant develop in dev."
            }
            "reauthentication_required" => {
                "Sign in again in the console, then review and submit the change."
            }
            "cli_reauthentication_required" => {
                "Start a new CLI login. Choose Sign in again on the approval page, then review and submit the change."
            }
            "cli_upgrade_required" => {
                "Update the CLI and sign in with a device code before submitting the change."
            }
            "grant_user_not_found" => {
                "No account matches this user ID. Check the user list before assigning access."
            }
            _ => "Check the requested contract, permissions and resource state.",
        };
        (
            self.status,
            [("x-request-id", id.clone())],
            Json(json!({"error":{"code":self.code,"requestId":id,"message":message}})),
        )
            .into_response()
    }
}
