use anyhow::{Result, ensure};
use clap::{Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ValueEnum, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Archive,
    Verify,
    Restore,
    Purge,
    DeleteApp,
}
impl Operation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Archive => "archive",
            Self::Verify => "verify",
            Self::Restore => "restore",
            Self::Purge => "purge",
            Self::DeleteApp => "delete_app",
        }
    }
}

#[derive(Subcommand)]
pub enum DatabaseCommand {
    /// List storage resources and their catalog or archive owners.
    List,
    /// Review the exact resource, blockers and state fingerprint for one operation.
    Preflight { operation: Operation, target: Uuid },
    /// Submit the reviewed operation. Reuse the request UUID after a lost response.
    Submit {
        operation: Operation,
        target: Uuid,
        #[arg(long)]
        snapshot: String,
        #[arg(long)]
        request_id: Uuid,
        #[arg(long)]
        reason: String,
    },
    /// Read a previously submitted job.
    Job { id: Uuid },
}

pub async fn execute(command: DatabaseCommand) -> Result<Value> {
    use crate::{
        app_cli::{api, session},
        cli_config,
    };
    let ctx = session()?;
    match command {
        DatabaseCommand::List => api(&ctx, "/api/v1/admin/databases", None).await,
        DatabaseCommand::Preflight { operation, target } => {
            api(
                &ctx,
                "/api/v1/admin/databases/preflight",
                Some(json!({ "operation":operation,"target":target })),
            )
            .await
        }
        DatabaseCommand::Job { id } => {
            api(&ctx, &format!("/api/v1/admin/databases/jobs/{id}"), None).await
        }
        DatabaseCommand::Submit {
            operation,
            target,
            snapshot,
            request_id,
            reason,
        } => {
            ensure!(
                crate::cli_config::options().context.is_some(),
                "explicit_context_required"
            );
            cli_config::confirm(&format!(
                "Submit {} for {target} in the selected context?",
                operation.as_str()
            ))?;
            api(&ctx,"/api/v1/admin/databases/jobs",Some(json!({"operation":operation,"target":target,"snapshot":snapshot,"requestId":request_id,"reason":reason,"confirmed":true}))).await
        }
    }
}
