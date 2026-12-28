//! Remote command groups, checked runtime submission, and resumable observation.
use crate::{
    app_cli::{self, Session},
    cli_config,
    cli_error::{Category, CliError},
    cli_journal::{self, Entry},
    cli_output::{Outcome, OutputMode},
    runtime_contract::{Environment, Operation, PreflightInput, PreflightResult, RuntimeTarget},
};
use anyhow::Result;
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{io::Write, time::Duration};
use uuid::Uuid;

#[derive(Args)]
pub struct OperationArgs {
    /// Defaults to dev; prod and app removal require an explicitly supplied target.
    #[arg(long,value_parser=["dev","prod"])]
    pub environment: Option<String>,
    #[arg(long)]
    pub no_wait: bool,
    /// Inspect admission and expected state without uploading or submitting work.
    #[arg(long)]
    pub dry_run: bool,
    /// Submit a matching dry-run JSON result or its data object from @file or stdin (-). UTF-8 BOM accepted.
    #[arg(long, conflicts_with = "dry_run")]
    pub if_current: Option<String>,
}

#[derive(Subcommand)]
pub enum RemoteAppCommand {
    /// List apps visible to the authenticated user.
    List,
    /// Show the selected app and visible installations. Finds the enclosing app inside this checkout.
    Show,
    /// Show deployment state for an explicit app or the enclosing project in this checkout.
    Status {
        #[arg(long,value_parser=["dev","prod"])]
        environment: Option<String>,
        /// Include the console nomination, status and timestamps (platform administrator).
        #[arg(long)]
        stewards: bool,
        /// Read the app-owned roster from its documented GET path as the signed-in CLI user.
        #[arg(long, requires = "environment")]
        roster_path: Option<String>,
    },
    /// Deploy this project's server build or an existing official release to dev.
    Deploy {
        /// Reuse the exact official release on this server, including after a change of developer.
        #[arg(long)]
        release: Option<Uuid>,
        #[arg(long,value_parser=["dev"])]
        environment: Option<String>,
        #[arg(long)]
        no_wait: bool,
        #[arg(long)]
        dry_run: bool,
        /// Submit a matching dry-run JSON result or its data object from @file or stdin (-). UTF-8 BOM accepted.
        /// Required together with confirmation when deploying an older version to dev.
        #[arg(long, conflicts_with = "dry_run")]
        if_current: Option<String>,
    },
    /// Promote an accepted release to prod or return to a previous production release. Downgrades require a reviewed --if-current plan and confirmation.
    Promote {
        #[arg(long)]
        release: Uuid,
        #[arg(long,value_parser=["prod"])]
        environment: Option<String>,
        #[arg(long)]
        no_wait: bool,
        #[arg(long)]
        dry_run: bool,
        /// Submit a matching dry-run JSON result or its data object from @file or stdin (-). UTF-8 BOM accepted.
        #[arg(long, conflicts_with = "dry_run")]
        if_current: Option<String>,
    },
    Start(OperationArgs),
    Stop(OperationArgs),
    Restart(OperationArgs),
    /// Remove runtime containers after confirmation, preserving the application database.
    Remove(OperationArgs),
    /// Retrieve a bounded container log snapshot; rotation may omit older lines.
    Logs {
        /// Resume an existing bounded log request without creating another one.
        #[arg(long,conflicts_with_all=["tail","since"])]
        request: Option<Uuid>,
        #[arg(long,value_parser=["dev","prod"],default_value="dev")]
        environment: String,
        #[arg(long,default_value="100",value_parser=clap::value_parser!(u16).range(1..=1000))]
        tail: u16,
        #[arg(long)]
        since: Option<chrono::DateTime<chrono::Utc>>,
        #[arg(long,default_value="60",value_parser=clap::value_parser!(u64).range(1..=3600))]
        timeout: u64,
    },
}

#[derive(Subcommand)]
pub enum JobCommand {
    /// Cancel your queued dev build or deployment before the worker starts.
    Cancel {
        id: Uuid,
    },
    List {
        #[arg(long,value_parser=["dev","prod"])]
        environment: Option<String>,
        #[arg(long)]
        request_id: Option<Uuid>,
    },
    Get {
        id: Uuid,
    },
    /// Observe events after the saved/explicit cursor; stopping observation does not cancel work.
    Watch {
        id: Uuid,
        #[arg(long)]
        after: Option<String>,
        #[arg(long,default_value="600",value_parser=clap::value_parser!(u64).range(1..=86400))]
        timeout: u64,
    },
    /// Read bounded server-build log entries after a sequence.
    Logs {
        id: Uuid,
        #[arg(long, default_value = "0")]
        after: u64,
    },
    /// Recover the original request or reconnect to an acknowledged runtime or build job.
    Resume {
        id: Uuid,
        #[arg(long)]
        no_wait: bool,
        #[arg(long,value_parser=["dev","prod"])]
        environment: Option<String>,
    },
    /// Retry a typed transient failure after fresh preflight and target confirmation.
    Retry {
        id: Uuid,
        /// Pin the reviewed retry plan. Required for a dev or prod version downgrade.
        #[arg(long, conflicts_with = "dry_run")]
        if_current: Option<String>,
        #[arg(long,value_parser=["dev","prod"])]
        environment: Option<String>,
        #[arg(long)]
        no_wait: bool,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
pub enum RegistrationCommand {
    List,
    Approve { id: Uuid },
    Reject { id: Uuid },
}
#[derive(Subcommand)]
pub enum UserCommand {
    List,
}
#[derive(Subcommand)]
pub enum GrantCommand {
    List,
    /// Grant app access. Granting prod deploy on a registered app also opens every private app.
    ///
    /// Use develop for dev. Deploy is only available for prod.
    /// Requires a console sign-in within 10 minutes for prod deploy. Deployment
    /// applies to the selected app. Use extends to all development and production apps.
    Set(GrantArgs),
    /// Revoke app access. Removing the last prod deploy grant can remove access to other apps.
    ///
    /// Requires a console sign-in within 10 minutes for prod deploy. Other roles,
    /// app-specific permissions and the app's own business rules still apply.
    Revoke(GrantArgs),
}
#[derive(Args)]
pub struct GrantArgs {
    #[arg(long, conflicts_with = "input")]
    pub user: Option<String>,
    #[arg(long,value_parser=["use","develop","deploy"],conflicts_with="input")]
    pub permission: Option<String>,
    #[arg(long,value_parser=["dev","prod"],conflicts_with="input")]
    pub environment: Option<String>,
    /// Strict JSON {userId,appId?,environment,permission} from @file or stdin (-).
    #[arg(long)]
    pub input: Option<String>,
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GrantInput {
    pub user_id: String,
    pub app_id: Option<String>,
    pub environment: Environment,
    pub permission: GrantPermission,
}
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GrantPermission {
    Use,
    Develop,
    Deploy,
}

fn data(value: Value) -> Result<Outcome> {
    Ok(Outcome::Data(value))
}

pub(crate) async fn require_features(session: &Session, features: &[&str]) -> Result<Value> {
    let value = app_cli::api(session, "/api/v1/capabilities", None)
        .await
        .map_err(|error| {
            if crate::cli_error::classify(&error).category == Category::NotFound {
                CliError::new(
                    Category::Environment,
                    "unsupported_capability",
                    "Upgrade the server to provide the capabilities required by this CLI.",
                )
                .into()
            } else {
                error
            }
        })?;
    let available = value["features"].as_array();
    let missing: Vec<_> = features
        .iter()
        .filter(|feature| {
            !available
                .is_some_and(|values| values.iter().any(|value| value.as_str() == Some(**feature)))
        })
        .copied()
        .collect();
    if value["schemaVersion"] != 1 || value["cliContractVersion"] != 1 || !missing.is_empty() {
        return Err(CliError::new(
            Category::Environment,
            "unsupported_server_capability",
            "The server does not advertise the contract required for this command.",
        )
        .with_details(json!({"requiredFeatures":features,"missingFeatures":missing}))
        .into());
    }
    Ok(value)
}

fn query(path: &str, filters: &[(&str, Option<String>)]) -> String {
    let options = cli_config::options();
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair(
        "limit",
        &if options.limit == 0 {
            50
        } else {
            options.limit.min(200)
        }
        .to_string(),
    );
    if let Some(cursor) = &options.cursor {
        query.append_pair("cursor", cursor);
    }
    for (key, value) in filters {
        if let Some(value) = value {
            query.append_pair(key, value);
        }
    }
    format!("{path}?{}", query.finish())
}

pub async fn execute_user(_command: UserCommand) -> Result<Outcome> {
    let session = app_cli::session()?;
    require_features(&session, &["lists.pagination.v1"]).await?;
    data(app_cli::api(&session, &query("/api/v1/users", &[]), None).await?)
}
pub async fn execute_registration(command: RegistrationCommand) -> Result<Outcome> {
    let session = app_cli::session()?;
    require_features(&session, &["lists.pagination.v1"]).await?;
    let value = match command {
        RegistrationCommand::List => {
            app_cli::api(&session, &query("/api/v1/app-registrations", &[]), None).await?
        }
        RegistrationCommand::Approve { id } => {
            app_cli::api(
                &session,
                &format!("/api/v1/app-registrations/{id}/decision"),
                Some(json!({"approve":true})),
            )
            .await?
        }
        RegistrationCommand::Reject { id } => {
            app_cli::api(
                &session,
                &format!("/api/v1/app-registrations/{id}/decision"),
                Some(json!({"approve":false})),
            )
            .await?
        }
    };
    data(value)
}
pub async fn execute_grant(command: GrantCommand) -> Result<Outcome> {
    if matches!(command, GrantCommand::List) {
        let session = app_cli::session()?;
        require_features(&session, &["lists.pagination.v1"]).await?;
        return data(
            app_cli::api(
                &session,
                &query(
                    "/api/v1/grants",
                    &[(
                        "appId",
                        crate::cli_app_instance::requested(&session)
                            .await?
                            .map(|target| target.app_id),
                    )],
                ),
                None,
            )
            .await?,
        );
    }
    let (args, enabled) = match command {
        GrantCommand::Set(args) => (args, true),
        GrantCommand::Revoke(args) => (args, false),
        GrantCommand::List => unreachable!(),
    };
    let input = if let Some(source) = args.input {
        crate::cli_input::read::<GrantInput>(&source)?
    } else {
        GrantInput {
            user_id: args.user.ok_or_else(|| {
                CliError::new(
                    Category::Usage,
                    "grant_user_required",
                    "Provide --user or a complete --input document.",
                )
            })?,
            app_id: None,
            environment: environment(Operation::Start, args.environment.as_deref())?,
            permission: match args.permission.as_deref().unwrap_or("use") {
                "use" => GrantPermission::Use,
                "develop" => GrantPermission::Develop,
                "deploy" => GrantPermission::Deploy,
                _ => {
                    return Err(CliError::new(
                        Category::Usage,
                        "invalid_grant_permission",
                        "Choose use, develop or deploy.",
                    )
                    .into());
                }
            },
        }
    };
    if enabled
        && matches!(input.environment, Environment::Dev)
        && matches!(input.permission, GrantPermission::Deploy)
    {
        return Err(CliError::new(Category::Usage, "deploy_requires_prod",
            "Deploy is only available for prod. For development deployment, review the user's access and choose --environment dev --permission develop.").into());
    }
    if input.app_id.is_some()
        && (cli_config::options().app.is_some() || cli_config::options().app_instance.is_some())
    {
        return Err(CliError::new(
            Category::Usage,
            "duplicate_input_field",
            "appId cannot be supplied by both --app and --input.",
        )
        .into());
    }
    let app = match input.app_id {
        Some(app) => app,
        None => app_cli::selected_app().await?,
    };
    if !crate::contract::valid_id(&app)
        || input.user_id.is_empty()
        || input.user_id.len() > 256
        || input.user_id.chars().any(char::is_control)
    {
        return Err(CliError::new(
            Category::Usage,
            "invalid_grant_input",
            "Grant input must specify a valid app, user, environment and permission.",
        )
        .into());
    }
    data(app_cli::api_method(&app_cli::session()?,"/api/v1/grants",reqwest::Method::PUT,Some(json!({"userId":input.user_id,"appId":app,"environment":input.environment,"permission":input.permission,"enabled":enabled}))).await?)
}

// Use the browser listener for the exact installation, even when the CLI
// itself talks to a different origin. Display keys can be shared by owners.
fn installation_url(capabilities: &Value, item: &Value, instance: Option<Uuid>) -> Result<String> {
    let invalid = || {
        CliError::new(
            Category::Network,
            "invalid_app_response",
            "The server did not return a matching app instance and portal origin.",
        )
    };
    let id = instance
        .filter(|id| !id.is_nil() && item["appInstanceId"] == id.to_string())
        .ok_or_else(invalid)?;
    let environment = match item["environment"].as_str() {
        Some(env @ ("dev" | "prod")) => env,
        _ => return Err(invalid().into()),
    };
    let origin = capabilities["browserOrigins"][environment]
        .as_str()
        .ok_or_else(invalid)?;
    let origin = crate::cli_client::origin(origin).map_err(|_| invalid())?;
    Ok(format!("{origin}/a/{id}"))
}

// A successful empty read is not evidence that no deployment exists. Only
// explain the caller's own management scope, never infer hidden installations.
fn describe_empty_status(value: &mut Value, environment: Option<&str>) {
    if !value["installations"].as_array().is_some_and(Vec::is_empty) {
        return;
    }
    let access = environment
        .zip(value["manageableEnvironments"].as_array())
        .map(|(env, scopes)| scopes.iter().any(|scope| scope == env));
    value["visibility"] = match access {
        Some(false) => json!({
            "code": "management_access_required",
            "message": "No installation is visible. This credential lacks management read access for this environment. Deployment status is unknown."
        }),
        Some(true) => json!({
            "code": "no_managed_installation",
            "message": "This credential has management read access. No installation is listed in this environment."
        }),
        None => json!({
            "code": "no_visible_installation",
            "message": "No installation is visible to this credential. Check the environment and management permissions."
        }),
    };
}

pub async fn execute_app(command: RemoteAppCommand) -> Result<Outcome> {
    let (filter, stewards, roster_path) = match &command {
        RemoteAppCommand::Status {
            environment,
            stewards,
            roster_path,
        } => (environment.clone(), *stewards, roster_path.clone()),
        _ => (None, false, None),
    };
    if let Some(path) = &roster_path
        && !path.strip_prefix('/').is_some_and(|s| {
            s.len() <= 200
                && crate::contract::safe_relative(s)
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/_-".contains(&b))
        })
    {
        return Err(CliError::new(
            Category::Usage,
            "invalid_roster_path",
            "Pass the app-relative GET path, for example /roles.",
        )
        .into());
    }
    match command {
        RemoteAppCommand::List => {
            let session = app_cli::session()?;
            require_features(&session, &["lists.pagination.v1"]).await?;
            data(app_cli::api(&session, &query("/api/v1/apps", &[]), None).await?)
        }
        RemoteAppCommand::Show | RemoteAppCommand::Status { .. } => {
            let session = app_cli::session()?;
            let selected = crate::cli_app_instance::selected(&session).await?;
            let app = &selected.app_id;
            let capabilities =
                require_features(&session, &["lists.pagination.v1", "app.portal-links.v1"]).await?;
            let mut value = app_cli::api(&session, &format!("/api/v1/apps/{app}"), None).await?;
            // Read through the contract type; the output keeps fields this CLI does not know.
            let detail = serde_json::from_value::<crate::api_contract::AppDetail>(value.clone())
                .map_err(|_| {
                    CliError::new(
                        Category::Network,
                        "invalid_app_response",
                        "The server did not return a valid app.",
                    )
                })?;
            let local = selected.checkout_manifest(&detail)?;
            let build = if local.is_some() {
                std::fs::read("dist/image.json")
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                    .filter(|v| v["appId"].as_str() == Some(app.as_str()))
            } else {
                None
            };
            if let Some(items) = value["installations"].as_array_mut() {
                items.retain(|item| {
                    filter
                        .as_deref()
                        .is_none_or(|env| item["environment"] == env)
                });
                for item in items {
                    if let Some(path) = &roster_path {
                        let id = item["id"]
                            .as_str()
                            .ok_or_else(|| anyhow::anyhow!("missing installation ID"))?;
                        item["appRoster"] = app_cli::api(
                            &session,
                            &format!("/api/v1/installations/{id}/api{path}"),
                            None,
                        )
                        .await?;
                    }
                    if stewards {
                        let id = item["id"]
                            .as_str()
                            .ok_or_else(|| anyhow::anyhow!("missing installation ID"))?;
                        item["stewardAssignment"] = app_cli::api(
                            &session,
                            &format!("/api/v1/installations/{id}/steward-assignment"),
                            None,
                        )
                        .await?;
                    }
                    item["url"] = json!(installation_url(
                        &capabilities,
                        item,
                        detail.app.app_instance_id
                    )?);
                    if let Some(ref manifest) = local {
                        if let Some(commit) = item["sourceCommit"].as_str() {
                            item["sourceInLocalHistory"] =
                                json!(crate::cli_build::source_in_local_history(commit));
                        }
                        item["localManifestName"] = json!(manifest.name);
                        item["displayNameDiffers"] = json!(item["name"] != manifest.name);
                    }
                    if let Some(ref build) = build {
                        item["localBuild"] = json!({"version":build["version"],"sourceCommit":build["sourceCommit"],"imageId":build["imageId"],"matchesRunningImage":build["imageId"]==item["imageId"]&&item["runtimeStatus"]=="running"});
                    }
                }
            }
            describe_empty_status(&mut value, filter.as_deref());
            data(value)
        }
        RemoteAppCommand::Deploy {
            release,
            environment,
            no_wait,
            dry_run,
            if_current,
        } => {
            let (app, receipt) = if release.is_some() {
                (app_cli::selected_app().await?, None)
            } else {
                let (app, receipt) = server_build().await?;
                (app, Some(receipt))
            };
            mutate(
                Operation::Deploy,
                environment,
                receipt.as_ref().map(|receipt| receipt.image_id.clone()),
                release,
                no_wait,
                dry_run,
                Some(app),
                None,
                receipt,
                if_current,
            )
            .await
        }
        RemoteAppCommand::Promote {
            release,
            environment,
            no_wait,
            dry_run,
            if_current,
        } => {
            mutate(
                Operation::Promote,
                environment,
                None,
                Some(release),
                no_wait,
                dry_run,
                None,
                None,
                None,
                if_current,
            )
            .await
        }
        RemoteAppCommand::Start(args) => lifecycle(Operation::Start, args).await,
        RemoteAppCommand::Stop(args) => lifecycle(Operation::Stop, args).await,
        RemoteAppCommand::Restart(args) => lifecycle(Operation::Restart, args).await,
        RemoteAppCommand::Remove(args) => lifecycle(Operation::Remove, args).await,
        RemoteAppCommand::Logs {
            request,
            environment,
            tail,
            since,
            timeout,
        } => logs(environment, tail, since, timeout, request).await,
    }
}

async fn lifecycle(action: Operation, args: OperationArgs) -> Result<Outcome> {
    mutate(
        action,
        args.environment,
        None,
        None,
        args.no_wait,
        args.dry_run,
        None,
        None,
        None,
        args.if_current,
    )
    .await
}

/// The committed project's server build: the only image a deployment may name.
async fn server_build() -> Result<(String, crate::cli_build::ServerBuildReceipt)> {
    let manifest = app_cli::manifest()?;
    let image: Value = serde_json::from_slice(&std::fs::read("dist/image.json").map_err(|_| {
        CliError::new(
            Category::Environment,
            "build_required",
            "The local image receipt is missing. If a server build was already started, run `miy job resume BUILD_ID --environment dev` in the same project and context. Otherwise commit the source and run `miy app build`.",
        ).with_recovery("miy",&["app","dev-context"])
    })?)
    .map_err(|_| {
        CliError::new(
            Category::Environment,
            "invalid_build_metadata",
            "The saved build metadata is invalid; build the project again.",
        )
    })?;
    let build: Value = serde_json::from_slice(&std::fs::read("dist/build.json").map_err(|_| {
        CliError::new(
            Category::Environment,
            "build_required",
            "The local build record is missing. Run `miy job resume BUILD_ID --environment dev` in the same project and context to recover the server build receipt, or run `miy app build` for a new build.",
        ).with_recovery("miy",&["app","dev-context"])
    })?)
    .map_err(|_| {
        CliError::new(
            Category::Environment,
            "invalid_build_metadata",
            "The saved build record is invalid; build the project again.",
        )
    })?;
    let git = |args: &[&str]| -> Result<String> {
        let result = crate::owned_process::output(&mut crate::platform::command("git", args)?)?;
        if !result.status.success() {
            return Err(CliError::new(
                Category::Environment,
                "git_status_unavailable",
                "Git could not verify the built source revision.",
            )
            .into());
        }
        String::from_utf8(result.stdout).map_err(|_| {
            CliError::new(
                Category::Environment,
                "invalid_git_output",
                "Git returned invalid revision data.",
            )
            .into()
        })
    };
    let image_id = image["imageId"]
        .as_str()
        .filter(|id| crate::runtime_contract::valid_image_id(id))
        .ok_or_else(|| {
            CliError::new(
                Category::Environment,
                "invalid_image_id",
                "The build must identify an immutable Docker image.",
            )
        })?;
    let bundle_version = crate::bundle::verify_for_build(std::path::Path::new("."))?;
    let target = crate::cli_app_instance::project(&app_cli::session()?, &manifest.id).await?;
    if image["appId"] != target.app_id
        || image["version"] != manifest.version
        || image["sourceCommit"].as_str() != Some(git(&["rev-parse", "HEAD"])?.trim())
        || !git(&["status", "--porcelain"])?.is_empty()
        || build["sourceCommit"] != image["sourceCommit"]
        || build["appId"] != manifest.id
        || image["appInstanceId"]
            .as_str()
            .is_some_and(|id| id != target.app_instance_id.to_string())
        || build["appInstanceId"]
            .as_str()
            .is_some_and(|id| id != target.app_instance_id.to_string())
        || image["bundleVersion"] != bundle_version
        || build["bundleVersion"] != bundle_version
    {
        return Err(CliError::new(
            Category::Conflict,
            "stale_build",
            "Commit changes and build the current project before deployment.",
        )
        .into());
    }
    // A project built by an earlier CLI may hold a locally built image. The server
    // runs only its own builds, so name the one command that produces one.
    let receipt = image.get("serverBuild").ok_or_else(|| {
        CliError::new(
            Category::Conflict,
            "server_build_required",
            "Only a server build can be deployed. Run `miy app build`, then deploy again.",
        )
        .with_recovery("miy", &["app", "build"])
    })?;
    let receipt: crate::cli_build::ServerBuildReceipt = serde_json::from_value(receipt.clone())
        .map_err(|_| {
            CliError::new(
                Category::Environment,
                "invalid_server_build_receipt",
                "The saved server build receipt is invalid.",
            )
        })?;
    if !receipt.matches_target(&target)
        || receipt.app_instance_id.is_some_and(|uuid| {
            image["appInstanceId"] != json!(uuid) || build["appInstanceId"] != json!(uuid)
        })
        || receipt.version != manifest.version
        || receipt.source_commit != image["sourceCommit"]
        || receipt.bundle_version != bundle_version
        || receipt.image_id != image_id
        || receipt.platform != image["platform"]
    {
        return Err(CliError::new(
            Category::Conflict,
            "stale_server_build",
            "The server build receipt differs from the committed project's build metadata.",
        )
        .into());
    }
    Ok((target.app_id, receipt))
}

fn environment(action: Operation, value: Option<&str>) -> Result<Environment> {
    let value = value.unwrap_or(if action == Operation::Promote {
        "prod"
    } else {
        "dev"
    });
    value.parse().map_err(|_| {
        CliError::new(
            Category::Usage,
            "invalid_environment",
            "Choose dev or prod.",
        )
        .into()
    })
}

fn explicit_target(
    action: Operation,
    environment: Environment,
    environment_supplied: bool,
) -> Result<()> {
    if action.requires_confirmation(environment) {
        let options = cli_config::options();
        if options.context.is_none()
            || (options.app.is_none() && options.app_instance.is_none())
            || !environment_supplied
        {
            return Err(CliError::new(Category::Usage,"explicit_target_required","Supply --context, --environment and either --app-instance UUID or --app KEY for production and removal operations, including dry-run and retry.").into());
        }
    }
    Ok(())
}

/// Production can return to a stored release that predates canonical
/// manifest spelling. Newly built targets for dev must be canonical.
pub(crate) fn downgrade_versions(change: &Value, environment: Environment) -> Option<(&str, &str)> {
    let current = change["current"].as_str()?;
    let requested = change["requested"].as_str()?;
    let target = match environment {
        Environment::Dev => crate::contract::version_key(requested)?,
        Environment::Prod => crate::contract::stored_version_key(requested)?,
    };
    (crate::contract::stored_version_key(current)? > target).then_some((current, requested))
}

async fn preflight(session: &Session, input: &PreflightInput) -> Result<PreflightResult> {
    let value = app_cli::api(
        session,
        &format!("/api/v1/apps/{}/runtime/preflight", input.target.app_id),
        Some(serde_json::to_value(input)?),
    )
    .await?;
    let plan: PreflightResult = serde_json::from_value(value).map_err(|_| {
        CliError::new(
            Category::Network,
            "invalid_preflight_response",
            "The server returned an invalid preflight contract.",
        )
    })?;
    let downgrade = plan
        .release_impact
        .as_ref()
        .and_then(|d| d.get("versionDowngrade"));
    if plan.input != *input
        || plan.expected_state.target != input.target
        || crate::runtime_contract::validate_state(&plan.expected_state).is_err()
        || plan.requires_confirmation
            != (input.action.requires_confirmation(input.target.environment) || downgrade.is_some())
        || downgrade.is_some_and(|v| {
            !matches!(
                (input.action, input.target.environment),
                (Operation::Deploy, Environment::Dev) | (Operation::Promote, Environment::Prod)
            ) || plan.expected_state.review.is_none()
                || downgrade_versions(v, input.target.environment).is_none()
        })
        || !plan.preserves_database
    {
        return Err(CliError::new(
            Category::Network,
            "preflight_target_mismatch",
            "The preflight result does not match the requested target and operation.",
        )
        .into());
    }
    Ok(plan)
}

#[allow(clippy::too_many_arguments)]
async fn mutate(
    action: Operation,
    environment_flag: Option<String>,
    image: Option<String>,
    release: Option<Uuid>,
    no_wait: bool,
    dry_run: bool,
    app: Option<String>,
    retry: Option<Uuid>,
    server_build: Option<crate::cli_build::ServerBuildReceipt>,
    if_current: Option<String>,
) -> Result<Outcome> {
    let app = match app {
        Some(app) => app,
        None => app_cli::selected_app().await?,
    };
    let environment = environment(action, environment_flag.as_deref())?;
    explicit_target(action, environment, environment_flag.is_some())?;
    let input = PreflightInput {
        target: RuntimeTarget {
            app_id: app.clone(),
            environment,
        },
        action,
        image_id: image,
        release_id: release,
    };
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Reviewed {
        Direct(PreflightResult),
        Cli {
            ok: bool,
            command: String,
            data: PreflightResult,
        },
    }
    let reviewed: Option<Reviewed> = if_current
        .as_deref()
        .map(crate::cli_input::read)
        .transpose()?;
    let reviewed = match reviewed {
        Some(Reviewed::Direct(plan)) => Some(plan),
        Some(Reviewed::Cli {
            ok: true,
            command,
            data,
        }) if command
            == if retry.is_some() {
                "job retry".to_owned()
            } else {
                format!("app {}", action.as_str())
            } =>
        {
            Some(data)
        }
        Some(_) => {
            return Err(CliError::new(
                Category::Usage,
                "invalid_preflight_result",
                "Use the successful dry-run output from the same command.",
            )
            .into());
        }
        None => None,
    };
    if let Some(plan) = &reviewed
        && (!plan.can_submit
            || plan.retry_of != retry
            || plan.input != input
            || plan.expected_state.target != input.target)
    {
        return Err(CliError::new(
            Category::Conflict,
            "preflight_target_mismatch",
            "Select the same target and release or image as the successful dry-run.",
        )
        .into());
    }
    crate::runtime_contract::validate_input(&input).map_err(|_| {
        CliError::new(
            Category::Usage,
            "invalid_runtime_input",
            "The operation, environment and release/image arguments are incompatible.",
        )
    })?;
    let session = app_cli::session()?;
    if let Some(receipt) = &server_build {
        crate::cli_build::validate_receipt_identity(
            receipt,
            &session,
            &app,
            input.image_id.as_deref().unwrap_or(""),
        )?;
        crate::cli_build::verify_receipt(&session, receipt).await?;
    }
    let mut features = vec!["runtime.preflight.v2", "runtime.jobs.v1"];
    if !no_wait {
        features.push("runtime.events.v1");
    }
    if server_build.is_some() {
        features.push("app.builds.v1");
    }
    if input.action == Operation::Deploy && input.release_id.is_some() {
        features.push("runtime.official-release.v1");
    }
    if retry.is_some() {
        features.push("runtime.retry.v1");
    }
    let capabilities = require_features(&session, &features).await?;
    if let Some(receipt) = &server_build
        && capabilities["runtimePlatform"] != receipt.platform
    {
        return Err(CliError::new(Category::Environment,"image_platform_mismatch","The built image platform must match the selected server runtime platform.")
            .with_details(json!({"imagePlatform":receipt.platform,"serverPlatform":capabilities["runtimePlatform"].as_str().filter(|p|matches!(*p,"linux/amd64"|"linux/arm64"))})).into());
    }
    let hash = cli_journal::operation_hash(&session, &input, retry)?;
    let lock = if dry_run {
        None
    } else {
        Some(cli_journal::operation_lock(&hash).await?)
    };
    if !dry_run && let Some(entry) = cli_journal::latest(&session, &input, retry)? {
        if let Some(id) = entry.job_id {
            let job = get_job(&session, id).await?;
            match job["status"].as_str() {
                    Some("succeeded") if retry.is_some()=>return data(job),
                    Some("succeeded")=>{},
                    Some("failed") if retry.is_some()=>return Err(CliError::new(Category::Conflict,"previous_retry_failed","Inspect the failed retry and target that new job explicitly if its typed failure is retryable.").with_details(json!({"jobId":id})).with_recovery("miy",&["job","get",&id.to_string()]).into()),
                    Some("failed")=>{},
                    _=>{drop(lock);return if no_wait {data(job)}else{watch(&session,id,None,600,OutputMode::Json).await};}
                }
        } else if entry.submission_status != "rejected" {
            return Err(journal_error(
                &entry,
                Category::Conflict,
                "submission_status_unknown",
                "Recover the saved request before starting another operation.",
            ));
        }
    }
    let mut plan = preflight(&session, &input).await?;
    plan.retry_of = retry;
    let downgrade = plan
        .release_impact
        .as_ref()
        .and_then(|d| d.get("versionDowngrade"));
    if reviewed.as_ref().is_some_and(|reviewed| {
        reviewed.expected_state != plan.expected_state
            || reviewed.official_release != plan.official_release
            || reviewed
                .release_impact
                .as_ref()
                .and_then(|d| d.get("versionDowngrade"))
                != downgrade
    }) {
        return Err(CliError::new(
            Category::Conflict,
            "state_changed",
            "The installation or database changed since the reviewed dry-run.",
        )
        .into());
    }
    if dry_run {
        return data(serde_json::to_value(plan)?);
    }
    if plan
        .checks
        .iter()
        .any(|check| check.code == Some(crate::runtime_contract::FailureCode::ServerBuildRequired))
    {
        // Typically a release whose image an earlier CLI uploaded.
        return Err(CliError::new(
            Category::Conflict,
            "server_build_required",
            "The server runs only images it built itself. Run `miy app build`, deploy that build to dev and accept it before promoting.",
        )
        .with_details(serde_json::to_value(plan)?)
        .with_recovery("miy", &["app", "build"])
        .into());
    }
    if !plan.can_submit {
        let message = crate::runtime_contract::primary_guidance(
            plan.checks
                .iter()
                .filter(|c| c.status == crate::runtime_contract::CheckStatus::Failed)
                .filter_map(|check| Some((check.name, check.code?))),
        )
        .unwrap_or("The target does not satisfy runtime admission requirements.");
        return Err(
            CliError::new(Category::Environment, "preflight_failed", message)
                .with_details(serde_json::to_value(plan)?)
                .into(),
        );
    }
    if let Some(change) = downgrade
        && reviewed.is_none()
    {
        return Err(CliError::new(Category::Conflict,"version_downgrade_review_required",
            format!("{environment} is running {}. This would deploy the older version {}. Review the JSON --dry-run first. To proceed intentionally, pass --if-current @plan.json and confirm. The database is not rolled back.",
                change["current"],change["requested"]))
            .with_details(serde_json::to_value(&plan)?).into());
    }
    let repeat = if plan.expected_state.already_running(&plan.input) {
        let notice = crate::cli_output::running_notice(environment);
        if cli_config::options().yes || !plan.requires_confirmation {
            eprintln!("warning: {notice}");
        }
        format!("{notice} ")
    } else {
        String::new()
    };
    if plan.requires_confirmation {
        let warning = downgrade.map_or_else(String::new, |v| {
            format!(
                "Downgrade {environment} from {} to {}? ",
                v["current"], v["requested"]
            )
        });
        cli_config::confirm(&format!(
            "{repeat}{warning}{} app {} in {} on context {}? Planned changes: {}. The application database is preserved.",
            action,
            app,
            environment,
            cli_journal::actor(&session)?.0,
            serde_json::to_string(&plan.changes)?
        ))?;
    }
    let mut entry = cli_journal::create(&session, input, retry)?;
    entry.app_instance_id = server_build
        .as_ref()
        .and_then(|receipt| receipt.app_instance_id)
        .or(cli_config::options().app_instance);
    if entry.app_instance_id.is_none() {
        // A retry outside any project still needs a UUID in its recovery arguments.
        let target = crate::cli_app_instance::from_storage(&session, &entry.app_id).await?;
        entry.app_instance_id = Some(target.app_instance_id);
    }
    entry.retry_of = retry;
    entry.server_build = server_build;
    let payload = if let Some(id) = retry {
        entry.submit_path = Some(format!("/api/v1/runtime/jobs/{id}/retry"));
        json!({"appId":app,"environment":environment,"idempotencyKey":entry.request_id,"expectedState":plan.expected_state,"confirmed":plan.requires_confirmation})
    } else {
        entry.submit_path = Some(format!("/api/v1/apps/{app}/runtime"));
        json!({"action":action,"environment":environment,"imageId":entry.intent.image_id,"releaseId":entry.intent.release_id,
            "idempotencyKey":entry.request_id,"expectedState":plan.expected_state,"confirmed":plan.requires_confirmation})
    };
    entry.payload_hash = Some(crate::contract::hash(serde_json::to_vec(&payload)?));
    entry.payload = Some(payload);
    cli_journal::publish(&entry)?;
    let job = submit(&session, &mut entry).await?;
    let id = entry.job_id.unwrap();
    drop(lock);
    if no_wait {
        data(job)
    } else {
        watch(&session, id, None, 600, OutputMode::Json).await
    }
}

fn journal_error(entry: &Entry, category: Category, code: &str, message: &str) -> anyhow::Error {
    let mut error = CliError::new(category, code, message).with_details(
        json!({"requestId":entry.request_id,"jobId":entry.job_id,"remoteWorkCancelled":false}),
    );
    error.recovery = Some(cli_journal::recovery(entry));
    error.into()
}

fn job_id(value: &Value) -> Result<Uuid> {
    value["id"]
        .as_str()
        .and_then(|value| Uuid::parse_str(value).ok())
        .filter(|id| !id.is_nil())
        .ok_or_else(|| {
            CliError::new(
                Category::Network,
                "invalid_job_response",
                "The server did not return a valid job ID.",
            )
            .into()
        })
}

async fn submit(session: &Session, entry: &mut Entry) -> Result<Value> {
    cli_journal::validate(entry, session)?;
    let path = entry.submit_path.clone().ok_or_else(|| {
        CliError::new(
            Category::Environment,
            "submission_not_prepared",
            "The saved request has no checked submission.",
        )
    })?;
    let payload = entry.payload.clone().ok_or_else(|| {
        CliError::new(
            Category::Environment,
            "submission_not_prepared",
            "The saved request has no checked input.",
        )
    })?;
    entry.submission_status = "sending".into();
    cli_journal::save(entry)?;
    let outcome = tokio::select! {
        value=app_cli::api(session,&path,Some(payload))=>Some(value),
        _=tokio::signal::ctrl_c()=>None,
    };
    let Some(outcome) = outcome else {
        return Err(journal_error(
            entry,
            Category::Interrupted,
            "submission_interrupted",
            "The local request was interrupted; discover the saved request before resubmitting.",
        ));
    };
    let value = match outcome {
        Ok(value) => value,
        Err(error) => {
            let failure = crate::cli_error::classify(&error);
            if matches!(
                failure.category,
                Category::Usage | Category::Forbidden | Category::NotFound | Category::Conflict
            ) {
                entry.submission_status = "rejected".into();
                cli_journal::save(entry)?;
            }
            if failure.category == Category::Network {
                return Err(journal_error(
                    entry,
                    Category::Network,
                    "submission_result_unknown",
                    "The submission acknowledgement was lost; resume the saved request to discover its job.",
                ));
            }
            return Err(error);
        }
    };
    if bind_job(entry, &value).is_err() {
        return Err(journal_error(
            entry,
            Category::Network,
            "submission_response_invalid",
            "The submission response was invalid; discover the saved request before attempting further work.",
        ));
    }
    Ok(value)
}

fn bind_job(entry: &mut Entry, value: &Value) -> Result<()> {
    let id = job_id(value)?;
    if value["appId"] != entry.app_id
        || value["environment"] != entry.intent.target.environment.as_str()
        || value["action"] != entry.intent.action.as_str()
        || value["requestId"] != entry.request_id.to_string()
        || entry.job_id.is_some_and(|prior| prior != id)
    {
        return Err(journal_error(
            entry,
            Category::Network,
            "job_request_mismatch",
            "The returned job does not match the saved request identity and target.",
        ));
    }
    entry.job_id = Some(id);
    entry.submission_status = "accepted".into();
    cli_journal::save(entry)
}

async fn get_job(session: &Session, id: Uuid) -> Result<Value> {
    let value = app_cli::api(session, &format!("/api/v1/runtime/jobs/{id}"), None).await?;
    // Read through the contract type; the output keeps fields this CLI does not know.
    let job: crate::api_contract::RuntimeJob =
        serde_json::from_value(value.clone()).map_err(|_| {
            CliError::new(
                Category::Network,
                "invalid_job_response",
                "The server did not return a valid job.",
            )
        })?;
    if job.id != id {
        return Err(CliError::new(
            Category::Network,
            "job_id_mismatch",
            "The returned job does not match the requested ID.",
        )
        .into());
    }
    crate::cli_app_instance::require_history_target(session, &job.app_id).await?;
    Ok(value)
}

pub async fn execute_job(command: JobCommand, mode: OutputMode) -> Result<Outcome> {
    if mode == OutputMode::Jsonl && !matches!(command, JobCommand::Watch { .. }) {
        return Err(CliError::new(
            Category::Usage,
            "unsupported_output",
            "Only job watch supports JSONL event output.",
        )
        .into());
    }
    let session = app_cli::session()?;
    let known_runtime = match &command {
        JobCommand::Get { id } | JobCommand::Watch { id, .. } | JobCommand::Resume { id, .. } => {
            match cli_journal::load(&session, *id) {
                Ok(_) => true,
                Err(error) if crate::cli_error::classify(&error).category == Category::NotFound => {
                    false
                }
                Err(error) => return Err(error),
            }
        }
        _ => false,
    };
    if !known_runtime {
        match &command {
            JobCommand::Get { id } => {
                if let Some(job) = crate::cli_build::try_get(&session, *id).await? {
                    return data(job);
                }
            }
            JobCommand::Watch { id, after, timeout } => {
                if let Some(result) = crate::cli_build::try_watch(
                    &session,
                    *id,
                    after
                        .clone()
                        .or_else(|| cli_config::options().cursor.clone()),
                    *timeout,
                    mode,
                )
                .await?
                {
                    return Ok(result);
                }
            }
            JobCommand::Resume {
                id,
                no_wait,
                environment,
            } => {
                if let Some(result) =
                    crate::cli_build::try_resume(&session, *id, *no_wait, environment.as_deref())
                        .await?
                {
                    return Ok(result);
                }
            }
            JobCommand::Logs { id, after } => {
                return data(crate::cli_build::logs(&session, *id, *after).await?);
            }
            _ => {}
        }
    }
    require_features(&session, &["runtime.jobs.v1"]).await?;
    match command {
        JobCommand::Cancel { id } => {
            require_features(&session, &["dev.jobs.cancel.v1"]).await?;
            let selected = crate::cli_app_instance::requested(&session).await?;
            let mut path = format!("/api/v1/dev/jobs/{id}/cancel");
            if let Some(app) = selected {
                let scope = url::form_urlencoded::Serializer::new(String::new())
                    .append_pair("appId", &app.app_id)
                    .finish();
                path.push('?');
                path.push_str(&scope);
            }
            data(app_cli::api(&session, &path, Some(json!({}))).await?)
        }
        JobCommand::List {
            environment,
            request_id,
        } => data(
            app_cli::api(
                &session,
                &query(
                    "/api/v1/runtime/jobs",
                    &[
                        (
                            "appId",
                            crate::cli_app_instance::requested(&session)
                                .await?
                                .map(|target| target.app_id),
                        ),
                        ("environment", environment),
                        ("requestId", request_id.map(|id| id.to_string())),
                    ],
                ),
                None,
            )
            .await?,
        ),
        JobCommand::Get { id } => data(get_job(&session, id).await?),
        JobCommand::Logs { .. } => {
            unreachable!("build log requests return before runtime dispatch")
        }
        JobCommand::Watch { id, after, timeout } => {
            watch(
                &session,
                id,
                after.or_else(|| cli_config::options().cursor.clone()),
                timeout,
                mode,
            )
            .await
        }
        JobCommand::Resume {
            id,
            no_wait,
            environment,
        } => {
            if !no_wait {
                require_features(&session, &["runtime.events.v1"]).await?;
            }
            resume(&session, id, no_wait, environment).await
        }
        JobCommand::Retry {
            id,
            if_current,
            environment,
            no_wait,
            dry_run,
        } => {
            let job = get_job(&session, id).await?;
            let status = job["status"]
                .as_str()
                .and_then(|value| value.parse::<crate::runtime_contract::JobStatus>().ok());
            let failure = crate::runtime_contract::RuntimeFailure::new(
                crate::runtime_contract::FailureCode::from_code(
                    job["errorCode"].as_str().unwrap_or(""),
                ),
            );
            if !status.is_some_and(|status| crate::runtime_contract::can_retry(status, &failure))
                || job["retryable"] != true
                || job["failureClass"] != "after_preflight"
            {
                return Err(CliError::new(Category::Conflict,"retry_not_allowed","Only terminal failures explicitly classified as retryable can create a retry job.").with_details(json!({"jobId":id})).into());
            }
            let action: Operation = job["action"]
                .as_str()
                .and_then(|value| value.parse().ok())
                .ok_or_else(|| {
                    CliError::new(
                        Category::Network,
                        "invalid_job_action",
                        "The original job has an unsupported action.",
                    )
                })?;
            let app = job["appId"]
                .as_str()
                .filter(|id| crate::contract::valid_id(id))
                .ok_or_else(|| {
                    CliError::new(
                        Category::Network,
                        "invalid_job_target",
                        "The original job has an invalid target.",
                    )
                })?
                .to_owned();
            crate::cli_app_instance::require_history_target(&session, &app).await?;
            if environment
                .as_deref()
                .is_some_and(|selected| Some(selected) != job["environment"].as_str())
            {
                return Err(CliError::new(
                    Category::Conflict,
                    "retry_target_mismatch",
                    "The explicitly selected target does not match the original job.",
                )
                .into());
            }
            let inferred = job["environment"]
                .as_str()
                .ok_or_else(|| {
                    CliError::new(
                        Category::Network,
                        "invalid_job_target",
                        "The original job has an invalid environment.",
                    )
                })?
                .to_owned();
            let env: Environment = inferred.parse().map_err(|_| {
                CliError::new(
                    Category::Network,
                    "invalid_job_target",
                    "The original job has an invalid environment.",
                )
            })?;
            explicit_target(action, env, environment.is_some())?;
            let image = if action == Operation::Deploy {
                job["imageId"].as_str().map(str::to_owned)
            } else {
                None
            };
            let release = if action == Operation::Promote {
                job["releaseId"]
                    .as_str()
                    .and_then(|id| Uuid::parse_str(id).ok())
            } else {
                None
            };
            mutate(
                action,
                Some(inferred),
                image,
                release,
                no_wait,
                dry_run,
                Some(app),
                Some(id),
                None,
                if_current,
            )
            .await
        }
    }
}

async fn resume(
    session: &Session,
    id: Uuid,
    no_wait: bool,
    environment: Option<String>,
) -> Result<Outcome> {
    let mut entry = match cli_journal::load(session, id) {
        Ok(entry) => entry,
        Err(error) if crate::cli_error::classify(&error).category == Category::NotFound => {
            return if no_wait {
                data(get_job(session, id).await?)
            } else {
                watch(session, id, None, 600, OutputMode::Json).await
            };
        }
        Err(error) => return Err(error),
    };
    let lock = cli_journal::operation_lock(&entry.input_hash).await?;
    entry = cli_journal::load(session, entry.request_id)?;
    crate::cli_app_instance::require_history_target(session, &entry.app_id).await?;
    if environment
        .as_deref()
        .is_some_and(|value| value != entry.intent.target.environment.as_str())
    {
        return Err(CliError::new(
            Category::Conflict,
            "resume_target_mismatch",
            "Explicit app and environment must match the saved runtime request.",
        )
        .into());
    }
    if let Some(id) = entry.job_id {
        drop(lock);
        return if no_wait {
            data(get_job(session, id).await?)
        } else {
            watch(session, id, None, 600, OutputMode::Json).await
        };
    }
    let found = app_cli::api(
        session,
        &format!(
            "/api/v1/runtime/jobs?limit=2&requestId={}&appId={}",
            entry.request_id, entry.app_id
        ),
        None,
    )
    .await?;
    let invalid = || {
        CliError::new(
            Category::Network,
            "invalid_jobs_response",
            "The server returned an invalid request lookup.",
        )
    };
    // Read through the contract type; the job output keeps fields this CLI does not know.
    serde_json::from_value::<crate::api_contract::RuntimeJobPage>(found.clone())
        .map_err(|_| invalid())?;
    let jobs = found["jobs"].as_array().ok_or_else(invalid)?;
    if jobs.len() > 1 {
        return Err(journal_error(
            &entry,
            Category::Network,
            "ambiguous_request_result",
            "The request lookup returned multiple jobs.",
        ));
    }
    let job = if let Some(job) = jobs.first() {
        bind_job(&mut entry, job)?;
        job.clone()
    } else {
        let mut features = vec!["runtime.preflight.v2"];
        if entry.server_build.is_some() {
            features.push("app.builds.v1");
        }
        if entry.intent.action == Operation::Deploy && entry.intent.release_id.is_some() {
            features.push("runtime.official-release.v1");
        }
        if entry.retry_of.is_some() {
            features.push("runtime.retry.v1");
        }
        require_features(session, &features).await?;
        if entry.submission_status == "rejected" {
            return Err(journal_error(
                &entry,
                Category::Conflict,
                "submission_rejected",
                "The original request was rejected; inspect current state and start a new explicitly checked operation.",
            ));
        }
        if entry
            .intent
            .action
            .requires_confirmation(entry.intent.target.environment)
            || entry
                .payload
                .as_ref()
                .is_some_and(|p| p["confirmed"] == true)
        {
            explicit_target(
                entry.intent.action,
                entry.intent.target.environment,
                environment.is_some(),
            )?;
            if environment.as_deref() != Some(entry.intent.target.environment.as_str()) {
                return Err(CliError::new(
                    Category::Conflict,
                    "resume_target_mismatch",
                    "--environment must match the saved runtime request.",
                )
                .into());
            }
            cli_config::confirm(&format!(
                "Resubmit the original {} request for {} in {}? The saved expected state and original idempotency key will be retained; the database is preserved.",
                entry.intent.action, entry.app_id, entry.intent.target.environment
            ))?;
        }
        if let Some(receipt) = &entry.server_build {
            crate::cli_build::verify_receipt(session, receipt).await?;
        }
        submit(session, &mut entry).await?
    };
    let id = entry.job_id.unwrap();
    drop(lock);
    if no_wait {
        data(job)
    } else {
        watch(session, id, None, 600, OutputMode::Json).await
    }
}

fn observation_error(
    id: Uuid,
    cursor: Option<&str>,
    category: Category,
    code: &str,
    message: &str,
) -> anyhow::Error {
    CliError::new(category, code, message)
        .with_details(json!({"jobId":id,"cursor":cursor,"remoteWorkCancelled":false}))
        .with_recovery("miy", &["job", "watch", &id.to_string()])
        .into()
}

fn terminal_job_error(id: Uuid, cursor: Option<&str>, job: &Value) -> anyhow::Error {
    let code = job["errorCode"]
        .as_str()
        .and_then(crate::cli_error::safe_code);
    let mut details =
        json!({"jobId":id,"cursor":cursor,"remoteWorkCancelled":false,"errorCode":code});
    let failure = match code {
        Some("job_cancelled") => CliError::new(
            Category::Conflict,
            "job_cancelled",
            "The dev deployment was cancelled before the worker started.",
        ),
        Some("migration_history_mismatch") => CliError::new(
            Category::RemoteFailure,
            "remote_job_failed",
            "Migration history does not match the target database. Keep applied files unchanged and build a forward release that includes the full history.",
        ),
        Some("migration_failed") => {
            let mut message = "Migration failed. Check the installation status and the migration against existing data before submitting a corrected release.".to_owned();
            if let Ok(mut info) = serde_json::from_value::<crate::api_contract::MigrationFailure>(
                job["migrationFailure"].clone(),
            ) && info.version.is_none_or(|n| n > 0)
                && info.rolled_back
                && info.sql_state.len() == 5
                && info
                    .sql_state
                    .bytes()
                    .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
            {
                info.file_name = info.file_name.filter(|s| {
                    info.version.is_some() && crate::bundle::public_migration_name(s).is_some()
                });
                let at = match info.version {
                    Some(n) => format!(
                        "Migration {}",
                        info.file_name.clone().unwrap_or_else(|| n.to_string())
                    ),
                    None => "Deferred constraint check".to_owned(),
                };
                message = format!(
                    "{at} failed (SQLSTATE {}). The migration transaction rolled back. Check the active release and existing data. Do not edit applied migrations.",
                    info.sql_state
                );
                if info.sql_state == "55P04" {
                    message
                        .push_str(" Add the new enum value in a separate release before using it.");
                }
                details["migrationFailure"] = json!(info);
            }
            CliError::new(Category::RemoteFailure, "remote_job_failed", message)
        }
        _ => CliError::new(
            Category::RemoteFailure,
            "remote_job_failed",
            "The accepted remote job reached a terminal failure. Inspect job get before considering a typed retry.",
        ),
    };
    failure
        .with_details(details)
        .with_recovery("miy", &["job", "get", &id.to_string()])
        .into()
}

async fn watch(
    session: &Session,
    id: Uuid,
    after: Option<String>,
    timeout: u64,
    mode: OutputMode,
) -> Result<Outcome> {
    require_features(session, &["runtime.events.v1"]).await?;
    let mut entry = match cli_journal::load(session, id) {
        Ok(entry) => Some(entry),
        Err(error) if crate::cli_error::classify(&error).category == Category::NotFound => None,
        Err(error) => return Err(error),
    };
    let explicit_cursor = after.is_some();
    let mut cursor = after.or_else(|| entry.as_ref().and_then(|entry| entry.cursor.clone()));
    let mut sequence = if explicit_cursor {
        0
    } else {
        entry.as_ref().and_then(|entry| entry.sequence).unwrap_or(0)
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    loop {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("limit", "200");
        if let Some(cursor) = &cursor {
            query.append_pair("after", cursor);
        }
        let path = format!("/api/v1/runtime/jobs/{id}/events?{}", query.finish());
        let page = tokio::select! {
            _=tokio::time::sleep_until(deadline)=>return Err(observation_error(id,cursor.as_deref(),Category::Network,"job_watch_timeout","Observation timed out; the remote job continues and can be watched again.")),
            _=&mut interrupt=>return Err(observation_error(id,cursor.as_deref(),Category::Interrupted,"job_watch_interrupted","Stopped local observation; the remote job continues.")),
            value=app_cli::api(session,&path,None)=>value?,
        };
        if page["jobId"] != id.to_string() {
            return Err(observation_error(
                id,
                cursor.as_deref(),
                Category::Network,
                "job_events_mismatch",
                "The event stream does not match the requested job.",
            ));
        }
        let events = page["events"].as_array().ok_or_else(|| {
            observation_error(
                id,
                cursor.as_deref(),
                Category::Network,
                "invalid_job_events",
                "The server returned invalid job events.",
            )
        })?;
        for event in events {
            let next = event["cursor"]
                .as_str()
                .filter(|value| !value.is_empty() && value.len() <= 2048)
                .ok_or_else(|| {
                    observation_error(
                        id,
                        cursor.as_deref(),
                        Category::Network,
                        "invalid_event_cursor",
                        "The event cursor is invalid.",
                    )
                })?;
            let current = event["sequence"].as_u64().ok_or_else(|| {
                observation_error(
                    id,
                    cursor.as_deref(),
                    Category::Network,
                    "invalid_event_sequence",
                    "The event sequence is invalid.",
                )
            })?;
            if job_id(&event["job"])? != id || current <= sequence {
                return Err(observation_error(
                    id,
                    cursor.as_deref(),
                    Category::Network,
                    "invalid_event_order",
                    "Job events must advance in sequence for the requested job.",
                ));
            }
            if mode == OutputMode::Jsonl {
                let line = json!({"schemaVersion":1,"command":"job watch","ok":true,"data":event,"error":null,"meta":{"cursor":next}});
                let mut stdout = std::io::stdout().lock();
                serde_json::to_writer(&mut stdout, &line)?;
                stdout.write_all(b"\n")?;
                stdout.flush()?;
            }
            cursor = Some(next.into());
            sequence = current;
            if let Some(entry) = &mut entry {
                entry.cursor = cursor.clone();
                entry.sequence = Some(sequence);
                cli_journal::save(entry)?;
            }
        }
        if page["terminal"] == true {
            let job = get_job(session, id).await?;
            if job["errorCode"] == "job_cancelled" || job["status"] == "failed" {
                return Err(terminal_job_error(id, cursor.as_deref(), &job));
            }
            if job["status"] != "succeeded" {
                return Err(observation_error(
                    id,
                    cursor.as_deref(),
                    Category::Network,
                    "inconsistent_job_terminal_state",
                    "The job terminal state is inconsistent.",
                ));
            }
            return if mode == OutputMode::Jsonl {
                Ok(Outcome::Raw)
            } else {
                data(job)
            };
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(observation_error(
                id,
                cursor.as_deref(),
                Category::Network,
                "job_watch_timeout",
                "Observation timed out; the remote job continues and can be watched again.",
            ));
        }
        tokio::select! {_=&mut interrupt=>return Err(observation_error(id,cursor.as_deref(),Category::Interrupted,"job_watch_interrupted","Stopped local observation; the remote job continues.")),_=tokio::time::sleep(Duration::from_millis(500))=>{}}
    }
}

async fn logs(
    environment: String,
    tail: u16,
    since: Option<chrono::DateTime<chrono::Utc>>,
    timeout: u64,
    existing: Option<Uuid>,
) -> Result<Outcome> {
    let session = app_cli::session()?;
    require_features(&session, &["runtime.logs.v1"]).await?;
    let app = app_cli::selected_app().await?;
    let id = if let Some(id) = existing {
        id
    } else {
        let request = app_cli::api(
            &session,
            &format!("/api/v1/apps/{app}/logs"),
            Some(json!({"environment":environment,"tail":tail,"since":since})),
        )
        .await?;
        job_id(&request)?
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
    let interrupted = || {
        CliError::new(
            Category::Interrupted,
            "log_observation_interrupted",
            "Stopped local log observation; the accepted remote request remains available.",
        )
        .with_details(json!({"logRequestId":id,"remoteWorkCancelled":false}))
        .with_recovery(
            "miy",
            &[
                "--context",
                session.context.as_deref().unwrap_or_default(),
                "--app",
                &app,
                "app",
                "logs",
                "--environment",
                &environment,
                "--request",
                &id.to_string(),
            ],
        )
    };
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    loop {
        let log_path = format!("/api/v1/runtime/logs/{id}");
        let value = tokio::select! {_=&mut interrupt=>return Err(interrupted().into()),
        _=tokio::time::sleep_until(deadline)=>return Err(CliError::new(Category::Network,"log_observation_timeout","The accepted log request is still pending; resume it by its saved ID.")
            .with_details(json!({"logRequestId":id,"remoteWorkCancelled":false}))
            .with_recovery("miy",&["--context",session.context.as_deref().unwrap_or_default(),"--app",&app,"app","logs","--environment",&environment,"--request",&id.to_string()]).into()),
        value=app_cli::api(&session,&log_path,None)=>value?};
        if job_id(&value)? != id || value["appId"] != app || value["environment"] != environment {
            return Err(CliError::new(
                Category::Network,
                "log_target_mismatch",
                "The log response does not match the requested app and environment.",
            )
            .into());
        }
        match value["status"].as_str() {
            Some("ready") => return data(value),
            Some("failed") => {
                return Err(CliError::new(
                    Category::RemoteFailure,
                    "remote_logs_failed",
                    "The accepted log request failed.",
                )
                .with_details(json!({"logRequestId":id}))
                .into());
            }
            Some("queued" | "running") => {}
            _ => {
                return Err(CliError::new(
                    Category::Network,
                    "invalid_log_status",
                    "The log request returned an invalid status.",
                )
                .into());
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(CliError::new(
                Category::Network,
                "log_observation_timeout",
                "The log request remains pending; its request ID is preserved for inspection.",
            )
            .with_details(json!({"logRequestId":id,"remoteWorkCancelled":false}))
            .with_recovery(
                "miy",
                &[
                    "--context",
                    session.context.as_deref().unwrap_or_default(),
                    "--app",
                    &app,
                    "app",
                    "logs",
                    "--environment",
                    &environment,
                    "--request",
                    &id.to_string(),
                ],
            )
            .into());
        }
        tokio::select! {_=&mut interrupt=>return Err(interrupted().into()),_=tokio::time::sleep(Duration::from_millis(500))=>{}}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_receipts_only_render_confirmed_safe_diagnostics() {
        let diagnostic =
            json!({"version":7,"fileName":"0007_items.sql","sqlState":"23514","rolledBack":true});
        let failure = |value: Value| {
            let error = terminal_job_error(
                Uuid::nil(),
                None,
                &json!({
                    "errorCode":"migration_failed","migrationFailure":value,
                    "message":"private row values","log":"internal query"
                }),
            );
            crate::cli_error::classify(&error)
        };
        let confirmed = failure(diagnostic.clone());
        assert_eq!(confirmed.details["migrationFailure"], diagnostic);
        assert!(confirmed.message.contains("0007_items.sql"));
        assert!(confirmed.message.contains("23514"));
        assert_eq!(confirmed.recovery.unwrap().args[0], "job");
        let mut enum_failure = diagnostic.clone();
        enum_failure["sqlState"] = json!("55P04");
        assert!(failure(enum_failure).message.contains("separate release"));
        let mut changed = diagnostic.clone();
        changed["fileName"] = json!("../private.sql");
        let safe = failure(changed.clone());
        let rendered = serde_json::to_string(&safe).unwrap();
        assert!(!rendered.contains("private") && !rendered.contains("internal query"));
        assert!(safe.details["migrationFailure"]["fileName"].is_null());
        changed["version"] = Value::Null;
        assert!(failure(changed).message.contains("Deferred constraint"));
        for (field, value) in [
            ("rolledBack", json!(false)),
            ("version", json!(0)),
            ("sqlState", json!("2351\n")),
            ("sqlState", json!("bad")),
        ] {
            let mut unconfirmed = diagnostic.clone();
            unconfirmed[field] = value;
            let err = failure(unconfirmed);
            assert!(!err.message.contains("rolled back"));
            assert!(err.details.get("migrationFailure").is_none());
        }
    }

    #[test]
    fn empty_status_distinguishes_access_from_no_managed_deployment() {
        let mut restricted = json!({"installations":[],"manageableEnvironments":["dev"]});
        describe_empty_status(&mut restricted, Some("prod"));
        assert_eq!(
            restricted["visibility"]["code"],
            "management_access_required"
        );
        describe_empty_status(&mut restricted, Some("dev"));
        assert_eq!(restricted["visibility"]["code"], "no_managed_installation");
        let mut unknown = json!({"installations":[]});
        describe_empty_status(&mut unknown, Some("dev"));
        assert_eq!(unknown["visibility"]["code"], "no_visible_installation");
        let mut visible = json!({"installations":[{}]});
        describe_empty_status(&mut visible, Some("prod"));
        assert!(visible.get("visibility").is_none());
    }

    #[test]
    fn runtime_controls_accept_reviewed_input_only_for_submission() {
        use clap::Parser;
        for action in ["start", "stop", "restart", "remove"] {
            for source in ["-", "@approved.json"] {
                let parsed =
                    crate::Args::try_parse_from(["miy", "app", action, "--if-current", source])
                        .unwrap();
                let crate::Command::App {
                    command:
                        crate::app_cli::AppCommand::Remote(
                            RemoteAppCommand::Start(args)
                            | RemoteAppCommand::Stop(args)
                            | RemoteAppCommand::Restart(args)
                            | RemoteAppCommand::Remove(args),
                        ),
                } = parsed.command
                else {
                    panic!("unexpected operation")
                };
                assert_eq!(args.if_current.as_deref(), Some(source));
                assert!(!args.dry_run);
                assert!(
                    crate::Args::try_parse_from([
                        "miy",
                        "app",
                        action,
                        "--dry-run",
                        "--if-current",
                        source
                    ])
                    .is_err()
                );
            }
        }
    }

    #[test]
    fn status_links_bind_the_environment_to_the_same_immutable_app() {
        let id = Uuid::new_v4();
        let mut caps = json!({"browserOrigins":{"dev":"https://dev.example.test:8443","prod":"https://work.example.test"}});
        let row = |environment: &str| json!({"environment":environment, "appInstanceId":id});
        assert_eq!(
            installation_url(&caps, &row("dev"), Some(id)).unwrap(),
            format!("https://dev.example.test:8443/a/{id}")
        );
        assert_eq!(
            installation_url(&caps, &row("prod"), Some(id)).unwrap(),
            format!("https://work.example.test/a/{id}")
        );
        assert!(installation_url(&caps, &row("test"), Some(id)).is_err());
        assert!(installation_url(&caps, &row("dev"), Some(Uuid::new_v4())).is_err());
        assert!(installation_url(&caps, &row("dev"), None).is_err());
        caps["browserOrigins"]["dev"] = json!("https://dev.example.test/extra");
        assert!(installation_url(&caps, &row("dev"), Some(id)).is_err());
    }

    #[test]
    fn structured_grant_input_rejects_unknown_fields_and_missing_required_values() {
        assert!(
            serde_json::from_value::<GrantInput>(
                json!({"userId":"alice","environment":"dev","permission":"use"})
            )
            .is_ok()
        );
        assert!(
            serde_json::from_value::<GrantInput>(
                json!({"userId":"alice","environment":"dev","permission":"use","enabled":true})
            )
            .is_err()
        );
        assert!(serde_json::from_value::<GrantInput>(json!({"userId":"alice"})).is_err());
    }
    #[test]
    fn environment_defaults_preserve_dev_only_deploy_and_prod_promotion() {
        assert_eq!(
            environment(Operation::Deploy, None).unwrap(),
            Environment::Dev
        );
        assert_eq!(
            environment(Operation::Promote, None).unwrap(),
            Environment::Prod
        );
        assert!(environment(Operation::Start, Some("invalid")).is_err());
    }
}
