#[cfg(all(windows, feature = "server"))]
compile_error!(
    "The server requires Linux/Unix; build the Windows client with --no-default-features."
);

mod acceptance_contract;
#[cfg(feature = "server")]
mod accounts;
#[cfg(all(test, feature = "server"))]
mod accounts_regression;
#[cfg(feature = "server")]
mod admin_overview;
#[cfg(feature = "server")]
mod advisory_lock;
mod agent_tools;
mod api_contract;
mod api_error;
#[cfg(feature = "server")]
mod app_calls;
mod app_cargo;
mod app_cli;
#[cfg(feature = "server")]
mod app_frames;
#[cfg(all(test, feature = "server"))]
mod app_frames_regression;
mod app_harness;
mod app_health;
#[cfg(feature = "server")]
mod app_identity;
mod app_response;
#[cfg(feature = "server")]
mod audit;
#[cfg(feature = "server")]
mod auth;
#[cfg(feature = "server")]
mod auth_sessions;
#[cfg(all(test, feature = "server"))]
mod auth_sessions_regression;
#[cfg(feature = "server")]
mod browser_boundary;
#[cfg(all(test, feature = "server"))]
mod browser_boundary_migration_regression;
#[cfg(all(test, feature = "server"))]
mod browser_boundary_regression;
#[cfg(feature = "server")]
mod browser_sessions;
mod bundle;
#[cfg(feature = "server")]
mod business;
mod business_tools;
#[cfg(feature = "server")]
#[path = "../../../templates/rust-react/sdk/rust/src/change_wire.rs"]
mod change_wire;
mod cli_app_instance;
mod cli_app_permissions;
#[cfg(feature = "server")]
mod cli_auth;
mod cli_build;
mod cli_client;
mod cli_config;
mod cli_databases;
mod cli_discovery;
mod cli_doctor;
mod cli_error;
mod cli_guidance;
mod cli_input;
#[cfg(feature = "server")]
mod cli_install;
mod cli_journal;
mod cli_login;
mod cli_output;
mod cli_permissions;
#[cfg(all(test, feature = "server"))]
mod cli_regression;
mod cli_release_source;
mod cli_remote;
mod cli_report;
mod cli_update;
mod component_cli;
mod component_contract;
#[cfg(feature = "server")]
mod component_registry;
#[cfg(feature = "server")]
mod connections;
mod contract;
mod credential_store;
#[cfg(feature = "server")]
mod database_lifecycle;
#[cfg(feature = "server")]
mod db_outcome;
mod db_tunnel;
#[cfg(all(test, feature = "server"))]
mod delegation_regression;
#[cfg(feature = "server")]
mod delegations;
#[cfg(feature = "server")]
mod dev_jobs;
#[cfg(feature = "server")]
mod development;
mod development_client;
#[cfg(feature = "server")]
mod directory;
mod docker;
#[cfg(feature = "server")]
mod docker_storage;
#[cfg(feature = "server")]
mod domain;
#[cfg(feature = "server")]
mod download_tracking;
#[cfg(feature = "server")]
mod file_gateway;
mod file_transaction;
mod file_transfer;
#[cfg(feature = "server")]
mod groups;
mod helper_image;
#[cfg(feature = "server")]
mod home;
#[cfg(feature = "server")]
mod http;
mod identity;
#[cfg(feature = "server")]
mod inspection;
#[cfg(feature = "server")]
mod installation_stewards;
#[cfg(all(test, feature = "server"))]
mod integration;
#[cfg(feature = "server")]
mod job_api;
#[cfg(feature = "server")]
mod launcher;
mod live;
#[cfg(feature = "server")]
mod materials;
#[cfg(feature = "server")]
mod mcp;
mod mcp_guidance;
mod native_preview;
#[cfg(feature = "server")]
mod notifications;
#[cfg(feature = "server")]
mod official_catalog;
#[cfg(all(test, feature = "server"))]
mod operations_regression;
mod owned_process;
#[cfg(feature = "server")]
mod permissions;
#[cfg(all(test, feature = "server"))]
mod permissions_regression;
mod platform;
#[cfg(feature = "server")]
mod platform_calls;
#[cfg(feature = "server")]
mod policy;
#[cfg(feature = "server")]
mod preferences;
mod preview;
#[cfg(feature = "server")]
mod preview_auth;
#[cfg(feature = "server")]
mod promotion;
#[cfg(feature = "server")]
mod read_api;
#[cfg(feature = "server")]
mod registration;
#[cfg(feature = "server")]
mod release_source;
#[cfg(feature = "server")]
mod runtime;
mod runtime_contract;
#[cfg(feature = "server")]
mod runtime_health;
#[cfg(feature = "server")]
mod runtime_logs;
mod runtime_platform;
#[cfg(feature = "server")]
mod runtime_preflight;
#[cfg(all(test, feature = "server"))]
mod runtime_regression;
#[cfg(feature = "server")]
mod search;
#[cfg(feature = "server")]
mod server_build;
#[cfg(all(test, feature = "server"))]
mod server_build_regression;
#[cfg(feature = "server")]
mod server_build_worker;
#[cfg(feature = "server")]
mod server_origin;
#[cfg(feature = "server")]
mod session_control;
mod shared_catalog;
mod shared_contract;
#[path = "../../../templates/rust-react/sdk/rust/src/shared_route.rs"]
mod shared_route;
mod source_archive;
#[cfg(feature = "server")]
mod storage;
mod storage_contract;
#[cfg(feature = "server")]
mod support;
mod support_contract;
mod upgrade;
#[cfg(feature = "server")]
mod user_admin;
#[cfg(feature = "server")]
mod user_switch;
#[cfg(feature = "server")]
mod worker;
#[cfg(feature = "server")]
mod workspaces;

use anyhow::Result;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use cli_error::{Category, CliError};
use cli_output::OutputMode;
#[cfg(feature = "server")]
use sqlx::postgres::PgPoolOptions;
use std::io::IsTerminal;
#[cfg(feature = "server")]
use std::{path::PathBuf, sync::Arc};

#[derive(Parser)]
#[command(
    version,
    after_help = "First connection: miy context init --url PORTAL_URL, then miy context show and miy auth login.\nExisting app: run the global miy app check --harness-only. Review the indicated miy app upgrade or miy app setup before restarting the agent.\nCLI updates: miy describe --topic updates"
)]
struct Args {
    #[command(flatten)]
    options: cli_config::Options,
    /// Output for application commands: auto uses text on a terminal and JSON otherwise.
    #[arg(long, global = true, value_enum, default_value = "auto")]
    output: OutputMode,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Manage named server contexts and the active server.
    Context {
        #[command(subcommand)]
        command: cli_config::ContextCommand,
    },
    /// Sign in and manage user sessions for the selected context.
    Auth {
        #[command(subcommand)]
        command: cli_login::AuthCommand,
    },
    /// Diagnose the requirements for remote operation or local development.
    Doctor(cli_doctor::DoctorArgs),
    /// Report a problem without authentication, or inspect the private local outbox.
    Report {
        /// Separate private outbox if the normal configuration directory is broken.
        #[arg(long, global = true)]
        outbox: Option<std::path::PathBuf>,
        #[command(subcommand)]
        command: cli_report::ReportCommand,
    },
    /// Discover command inputs, outputs, permissions and effects.
    Describe(cli_discovery::DescribeArgs),
    /// Generate completion for a supported shell.
    Completion {
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
    /// Discover and synchronize reusable components.
    Component {
        #[command(subcommand)]
        command: component_cli::ComponentCommand,
    },
    /// Inspect and recover remote jobs.
    Job {
        #[command(subcommand)]
        command: cli_remote::JobCommand,
    },
    /// Inventory, archive, restore and explicitly remove MIY database resources.
    Databases {
        #[command(subcommand)]
        command: cli_databases::DatabaseCommand,
    },
    Registration {
        #[command(subcommand)]
        command: cli_remote::RegistrationCommand,
    },
    User {
        #[command(subcommand)]
        command: cli_remote::UserCommand,
    },
    Grant {
        #[command(subcommand)]
        command: cli_remote::GrantCommand,
    },
    /// Find a development shared API or describe an operation. Metadata only.
    SharedApis(shared_catalog::Search),
    /// Query approved app APIs as the current person. Read-only and separate from the project MCP.
    Business {
        #[command(subcommand)]
        command: business_tools::Command,
    },
    /// Inspect and explicitly approve installation/release external access.
    Permissions {
        #[command(subcommand)]
        command: cli_permissions::PermissionCommand,
    },
    /// Serve the project read-only JSON-RPC MCP interface over stdio.
    Mcp,
    /// Internal Docker helper; configured only by app dev.
    #[command(hide = true)]
    InternalDbTunnel,
    App {
        #[command(subcommand)]
        command: app_cli::AppCommand,
    },
    #[cfg(feature = "server")]
    Serve,
    #[cfg(feature = "server")]
    Worker,
    #[cfg(feature = "server")]
    Migrate,
    /// Import a trusted official app catalog into the configured Core database.
    #[cfg(feature = "server")]
    CatalogSync {
        /// Catalog JSON from the platform publisher.
        #[arg(long, value_name = "PATH")]
        file: PathBuf,
    },
    #[cfg(feature = "server")]
    Seed,
}

#[cfg(feature = "server")]
#[derive(Clone)]
pub struct State {
    pub pool: sqlx::PgPool,
    pub auth: Arc<auth::Auth>,
    pub artifacts: PathBuf,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let argv: Vec<_> = std::env::args_os().collect();
    let terminal = std::io::stdout().is_terminal();
    let matches = match Args::command().try_get_matches_from(&argv) {
        Ok(matches) => matches,
        Err(error) => {
            if matches!(
                error.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) {
                error.print()?;
                if error.kind() == clap::error::ErrorKind::DisplayVersion
                    && argv.len() == 2
                    && let Some(notice) = cli_update::check(cli_update::selected()).await
                {
                    eprintln!("{notice}");
                }
                return Ok(());
            }
            let mode = output_hint(&argv).resolve(terminal);
            // Clap diagnostics may echo argument values. Return stable, non-secret diagnostics.
            let result = Err(CliError::new(
                Category::Usage,
                "invalid_arguments",
                if argv.windows(2).any(|args| args[0] == "app" && args[1] == "init") {
                    "Usage: miy app init PATH --id APP_KEY --name DISPLAY_NAME. Run miy app init --help for options."
                } else {
                    "Invalid command arguments. Run miy --help or miy app <command> --help."
                },
            )
            .into());
            // An unknown subcommand may have shipped in a newer CLI. Avoid guessing
            // the destination when the rejected argument list explicitly selects one.
            let unqualified = !argv.iter().any(|arg| {
                arg.to_str().is_some_and(|arg| {
                    matches!(
                        arg.split('=').next(),
                        Some("--context" | "--project" | "--server" | "--outbox")
                    )
                })
            });
            let notice = if unqualified && error.kind() == clap::error::ErrorKind::InvalidSubcommand
            {
                cli_update::check(cli_update::selected()).await
            } else {
                None
            };
            if mode == OutputMode::Text
                && let Some(notice) = &notice
            {
                eprintln!("{notice}");
            }
            std::process::exit(cli_output::emit(
                mode,
                "miy",
                &result,
                false,
                notice.as_ref(),
            )?);
        }
    };
    let command_name = command_name(&matches);
    let args = Args::from_arg_matches(&matches)?;
    let mode = args.output.resolve(terminal);
    if mode == OutputMode::Jsonl
        && !matches!(
            &args.command,
            Command::Completion { .. }
                | Command::Job {
                    command: cli_remote::JobCommand::Watch { .. }
                }
        )
    {
        let result = Err(CliError::new(
            Category::Usage,
            "unsupported_output",
            "This command does not provide a JSONL event stream.",
        )
        .into());
        std::process::exit(cli_output::emit(mode, &command_name, &result, false, None)?);
    }
    if let Err(error) = cli_config::initialize(args.options) {
        std::process::exit(cli_output::emit(
            mode,
            &command_name,
            &Err(error),
            false,
            None,
        )?);
    }
    if let Some(fields) = &cli_config::options().fields
        && let Err(error) = cli_input::validate_fields(&command_name, fields)
    {
        std::process::exit(cli_output::emit(
            mode,
            &command_name,
            &Err(error),
            false,
            None,
        )?);
    }
    let raw = matches!(
        &args.command,
        Command::Mcp
            | Command::Business {
                command: business_tools::Command::Mcp
            }
            | Command::InternalDbTunnel
            | Command::Completion { .. }
    );
    let notice = if raw || mode == OutputMode::Jsonl {
        None
    } else {
        cli_update::check(cli_update::target(&args.command)).await
    };
    if mode == OutputMode::Text
        && let Some(notice) = &notice
    {
        eprintln!("{notice}");
    }
    let result = match args.command {
        Command::Context { command } => cli_config::execute(command).map(cli_output::Outcome::Data),
        Command::Auth { command } => Box::pin(cli_login::execute(command))
            .await
            .map(cli_output::Outcome::Data),
        Command::Report { command, outbox } => Box::pin(cli_report::execute(command, outbox))
            .await
            .map(cli_output::Outcome::Data),
        Command::Component { command } => Box::pin(component_cli::execute(command))
            .await
            .map(cli_output::Outcome::Data),
        Command::Job { command } => Box::pin(cli_remote::execute_job(command, mode)).await,
        Command::Databases { command } => Box::pin(cli_databases::execute(command))
            .await
            .map(cli_output::Outcome::Data),
        Command::Registration { command } => {
            Box::pin(cli_remote::execute_registration(command)).await
        }
        Command::User { command } => Box::pin(cli_remote::execute_user(command)).await,
        Command::Grant { command } => Box::pin(cli_remote::execute_grant(command)).await,
        Command::Business { command } => Box::pin(business_tools::execute(command)).await,
        Command::SharedApis(query) => Box::pin(shared_catalog::client(query))
            .await
            .map(cli_output::Outcome::Data),
        Command::Permissions { command } => Box::pin(cli_permissions::execute(command))
            .await
            .map(cli_output::Outcome::Data),
        Command::App { command } => Box::pin(app_cli::execute(command)).await,
        Command::Doctor(options) => {
            Box::pin(cli_doctor::inspect(options))
                .await
                .and_then(|value| {
                    if value["ready"] == true {
                        Ok(cli_output::Outcome::Data(value))
                    } else {
                        Err(CliError::new(
                            Category::Environment,
                            "diagnostic_failed",
                            "Some required conditions are not ready.",
                        )
                        .with_details(value)
                        .into())
                    }
                })
        }
        Command::Describe(options) => {
            cli_discovery::inspect(options).map(cli_output::Outcome::Data)
        }
        Command::Completion { shell } => {
            cli_discovery::completion(shell).map(|()| cli_output::Outcome::Raw)
        }
        Command::Mcp => Box::pin(agent_tools::serve())
            .await
            .map(|()| cli_output::Outcome::Raw),
        Command::InternalDbTunnel => Box::pin(db_tunnel::run())
            .await
            .map(|()| cli_output::Outcome::Raw),
        #[cfg(feature = "server")]
        command => {
            if args.output != OutputMode::Auto {
                Err(CliError::new(
                    Category::Usage,
                    "unsupported_output",
                    "--output is supported by client commands only.",
                )
                .into())
            } else {
                return Box::pin(run_server(command)).await;
            }
        }
    };
    if !command_name.starts_with("report ")
        && let Err(error) = &result
    {
        cli_report::remember(error);
    }
    let code = cli_output::emit(mode, &command_name, &result, raw, notice.as_ref())?;
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}

fn command_name(matches: &clap::ArgMatches) -> String {
    let mut names = Vec::new();
    let mut current = matches;
    while let Some((name, child)) = current.subcommand() {
        names.push(name);
        current = child;
    }
    names.join(" ")
}

// Used only after failed parsing. Stop before child-command passthrough arguments.
fn output_hint(argv: &[std::ffi::OsString]) -> OutputMode {
    let mut args = argv.iter().skip(1);
    let mut mode = OutputMode::Auto;
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        }
        let value = if arg == "--output" {
            args.next().and_then(|arg| arg.to_str())
        } else {
            arg.to_str().and_then(|arg| arg.strip_prefix("--output="))
        };
        if let Some(value) = value {
            mode = match value {
                "text" => OutputMode::Text,
                "json" => OutputMode::Json,
                "jsonl" => OutputMode::Jsonl,
                _ => OutputMode::Auto,
            };
        }
    }
    mode
}

/// A closed browser tab cancels its request, possibly while BEGIN is on its
/// way. sqlx 0.8 then forgets that transaction and lends the connection again:
/// what the next request writes there looks saved, but is never committed.
#[cfg(feature = "server")]
pub(crate) fn database_pool() -> PgPoolOptions {
    PgPoolOptions::new()
        .max_connections(10)
        .after_release(|conn, _| {
            Box::pin(async move {
                // A simple query starts together with its own transaction. Bound
                // arguments would make it start later and close every connection.
                let sql = "SELECT now()<statement_timestamp()";
                let row = sqlx::Executor::fetch_one(conn, sql).await?;
                let abandoned: bool = sqlx::Row::try_get(&row, 0)?;
                if abandoned {
                    tracing::warn!(event = "database_transaction_abandoned");
                }
                Ok(!abandoned)
            })
        })
}

#[cfg(feature = "server")]
async fn run_server(command: Command) -> Result<()> {
    // application_name separates core, app and identity connections in pg_stat_activity (V1-O2).
    let application = if matches!(command, Command::Migrate) {
        "miy-core-migrate"
    } else if matches!(command, Command::CatalogSync { .. }) {
        "miy-core-catalog-sync"
    } else if matches!(command, Command::Seed) {
        "miy-core-seed"
    } else if matches!(command, Command::Worker) {
        "miy-core-worker"
    } else {
        "miy-core-serve"
    };
    let options = std::env::var("DATABASE_URL")?
        .parse::<sqlx::postgres::PgConnectOptions>()?
        .application_name(application);
    let pool = database_pool().connect_with(options).await?;
    if matches!(command, Command::Migrate) {
        sqlx::migrate!("../../migrations/core").run(&pool).await?;
        return Ok(());
    }
    if let Command::CatalogSync { file } = command {
        return official_catalog::sync_file(&pool, &file).await;
    }
    if matches!(command, Command::Seed) {
        domain::seed(&pool).await?;
        return component_registry::seed(&pool).await;
    }
    if matches!(command, Command::Worker) {
        return worker::run(pool).await;
    }
    let state = State {
        pool,
        auth: Arc::new(auth::Auth::new().await?),
        artifacts: std::env::var("MIY_ARTIFACTS")?.into(),
    };
    let bind = std::env::var("MIY_BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:18080".into());
    let console_bind = std::env::var("MIY_CONSOLE_BIND_ADDR").map_err(|_| {
        anyhow::anyhow!("MIY_CONSOLE_BIND_ADDR is required for the management listener")
    })?;
    let dev_portal_bind = std::env::var("MIY_DEV_PORTAL_BIND_ADDR").map_err(|_| {
        anyhow::anyhow!("MIY_DEV_PORTAL_BIND_ADDR is required for the dev app portal listener")
    })?;
    let frame_bind = std::env::var("MIY_APP_FRAME_BIND_ADDR").map_err(|_| {
        anyhow::anyhow!("MIY_APP_FRAME_BIND_ADDR is required for the business app frame listener")
    })?;
    let binds = [&bind, &console_bind, &dev_portal_bind, &frame_bind];
    anyhow::ensure!(
        binds
            .iter()
            .enumerate()
            .all(|(i, a)| binds[i + 1..].iter().all(|b| a != b)),
        "core_listener_binds_must_differ"
    );
    for address in binds {
        let socket: std::net::SocketAddr = address.parse()?;
        anyhow::ensure!(
            socket.ip().is_loopback(),
            "core_listener_must_bind_loopback"
        );
    }
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    let console_listener = tokio::net::TcpListener::bind(&console_bind).await?;
    let dev_portal_listener = tokio::net::TcpListener::bind(&dev_portal_bind).await?;
    let frame_listener = tokio::net::TcpListener::bind(&frame_bind).await?;
    let _reset_monitor = accounts::start_reset_monitor(state.clone());
    tracing::info!(event = "core_listening", address = %bind, console_address = %console_bind, dev_portal_address = %dev_portal_bind, frame_address = %frame_bind);
    tokio::try_join!(
        async {
            axum::serve(listener, http::router(state.clone()))
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await
        },
        async {
            axum::serve(
                console_listener,
                http::router_for(state.clone(), auth::BrowserPurpose::Console),
            )
            .with_graceful_shutdown(async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
        },
        async {
            axum::serve(
                dev_portal_listener,
                http::router_for(state.clone(), auth::BrowserPurpose::DevPortal),
            )
            .with_graceful_shutdown(async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
        },
        async {
            axum::serve(frame_listener, app_frames::router(state.clone()))
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn server_commands_follow_build_feature() {
        let command = Args::command();
        for name in ["serve", "worker", "migrate", "seed", "catalog-sync"] {
            assert_eq!(
                command.find_subcommand(name).is_some(),
                cfg!(feature = "server")
            );
        }
        assert!(command.find_subcommand("app").is_some());
    }

    #[test]
    fn output_hint_stops_at_child_passthrough_boundary() {
        let argv: Vec<_> = [
            "miy",
            "--output=json",
            "app",
            "codex",
            "--",
            "--output",
            "text",
        ]
        .into_iter()
        .map(std::ffi::OsString::from)
        .collect();
        assert_eq!(output_hint(&argv), OutputMode::Json);
    }
}
