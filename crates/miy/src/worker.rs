use crate::{
    auth, contract,
    runtime_contract::{FailureCode, RuntimeFailure},
};
use anyhow::{Context, Result};
use sqlx::{Connection, Executor, Row};
use std::{future::Future, time::Duration};
use uuid::Uuid;

pub async fn run(pool: sqlx::PgPool) -> Result<()> {
    // A dedicated connection owns this session lock. A second runner cannot
    // reclaim another live runner's jobs. On process death PostgreSQL releases it.
    let mut guard = pool.acquire().await?;
    guard.close_on_drop();
    let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
        .bind(crate::advisory_lock::Lock::Worker as i64)
        .fetch_one(&mut *guard)
        .await?;
    anyhow::ensure!(acquired, "another_db_runner_is_active");
    // A failure here leaves the limits for the next deployment; it does not stop the runner.
    match apply_connection_limits(&pool).await {
        Ok(0) => {}
        Ok(roles) => tracing::info!(event = "connection_limits_applied", roles),
        Err(_) => tracing::warn!(event = "connection_limits_not_applied"),
    }
    tracing::info!(event = "db_runner_ready");
    // HTTP observations never occupy the deployment/control queue. The task is
    // aborted before this runner releases its exclusive ownership on shutdown.
    let _log_monitor = crate::runtime_logs::start(pool.clone());
    let _health_monitor = crate::runtime_health::start(pool.clone())?;
    let _development_monitor = crate::development::start(pool.clone());
    let _file_sweeper = crate::storage::start(pool.clone())?;
    let _notification_sweeper = crate::notifications::start(pool.clone());
    // Direct futures share ownership of this scope: a failed lane or lost
    // session lock drops every other lane before the ownership connection.
    // Build recovery can itself take minutes and must not delay control startup.
    supervise(
        async {
            tokio::try_join!(
                control_loop(&pool),
                crate::runtime::monitor_database(&pool),
                crate::database_lifecycle::run(&pool)
            )?;
            Ok(())
        },
        build_loop(&pool),
        watch_ownership(&mut guard),
        shutdown(),
    )
    .await
}

async fn supervise(
    control: impl Future<Output = Result<()>>,
    builds: impl Future<Output = Result<()>>,
    ownership: impl Future<Output = Result<()>>,
    shutdown: impl Future<Output = Result<()>>,
) -> Result<()> {
    tokio::select! {
        // Ownership and shutdown take precedence when multiple branches wake.
        biased;
        result = ownership => { result?; anyhow::bail!("worker_ownership_monitor_stopped") },
        result = shutdown => result,
        result = control => { result?; anyhow::bail!("worker_control_loop_stopped") },
        result = builds => { result?; anyhow::bail!("worker_build_loop_stopped") },
    }
}

async fn watch_ownership(guard: &mut sqlx::pool::PoolConnection<sqlx::Postgres>) -> Result<()> {
    let mut interval = tokio::time::interval(Duration::from_secs(1));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        tokio::time::timeout(
            Duration::from_secs(3),
            sqlx::query("SELECT 1").execute(&mut **guard),
        )
        .await
        .context("worker_ownership_check_timeout")?
        .context("worker_ownership_connection_lost")?;
    }
}

async fn shutdown() -> Result<()> {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result?,
            _ = terminate.recv() => {},
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await?;
    tracing::info!(event = "worker_shutdown");
    Ok(())
}

async fn build_loop(pool: &sqlx::PgPool) -> Result<()> {
    // A previous worker may still be unwinding its build lock after losing
    // ownership. Retry recovery instead of silently abandoning running jobs.
    while !crate::server_build_worker::recover(pool).await? {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    loop {
        if !crate::server_build_worker::tick(pool).await? {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
}

pub(crate) async fn recover_database_jobs(pool: &sqlx::PgPool) -> Result<()> {
    // A deployment replays its own database preparation under the runtime lock.
    // Its abandoned child must not migrate independently of a fresh runtime
    // authorization/company-switch check when this worker restarts.
    sqlx::query("UPDATE jobs SET status='failed',step='interrupted',error_code='runtime_job_recovered',updated_at=now() WHERE status IN ('running','queued') AND delegation_action IN ('deploy','promote')")
        .execute(pool)
        .await?;
    sqlx::query("UPDATE jobs SET status='queued',updated_at=now() WHERE status='running'")
        .execute(pool)
        .await?;
    Ok(())
}

async fn control_loop(pool: &sqlx::PgPool) -> Result<()> {
    recover_database_jobs(pool).await?;
    crate::runtime::recover(pool).await?;
    crate::development::recover(pool).await?;
    let mut last_reconcile = std::time::Instant::now();
    crate::app_frames::prune(pool).await?;
    let mut last_prune = std::time::Instant::now();
    loop {
        if last_reconcile.elapsed().as_secs() >= 5 {
            crate::runtime::reconcile(pool).await?;
            last_reconcile = std::time::Instant::now();
        }
        if last_prune.elapsed().as_secs() >= 600 {
            crate::app_frames::prune(pool).await?;
            last_prune = std::time::Instant::now();
        }
        if !database_tick(pool).await?
            && !crate::development::tick(pool).await?
            && !crate::runtime::tick(pool).await?
        {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }
    }
}
/// Process the oldest queued standalone database job; `false` when none is queued.
pub(crate) async fn database_tick(pool: &sqlx::PgPool) -> Result<bool> {
    let Some(row) =
        sqlx::query("SELECT * FROM jobs WHERE status='queued' AND delegation_action NOT IN ('deploy','promote') ORDER BY created_at,id LIMIT 1")
            .fetch_optional(pool)
            .await?
    else {
        return Ok(false);
    };
    let id: Uuid = row.get("id");
    let installation: Uuid = row.get("installation_id");
    let release: Uuid = row.get("release_id");
    let target = sqlx::query("SELECT app_id,environment FROM installations WHERE id=$1")
        .bind(installation)
        .fetch_one(pool)
        .await?;
    let mut app_lock = pool.acquire().await?;
    app_lock.close_on_drop();
    sqlx::query("SELECT pg_advisory_lock(hashtextextended($1,0))")
        .bind(format!(
            "runtime:{}:{}",
            target.get::<String, _>("app_id"),
            target.get::<String, _>("environment")
        ))
        .execute(&mut *app_lock)
        .await?;
    let mut lock = pool.acquire().await?;
    lock.close_on_drop();
    sqlx::query("SELECT pg_advisory_lock(hashtextextended($1,0))")
        .bind(installation.to_string())
        .execute(&mut *lock)
        .await?;
    sqlx::query("UPDATE jobs SET status='running',updated_at=now() WHERE id=$1")
        .bind(id)
        .execute(pool)
        .await?;
    let app: String = target.get("app_id");
    let env: String = target.get("environment");
    let recheck = match row.get::<String, _>("delegation_action").parse() {
        Ok(action) => {
            crate::policy::recheck_queued(
                pool,
                row.get("actor"),
                row.get("delegation_id"),
                &app,
                &env,
                action,
            )
            .await
        }
        Err(_) => Err(RuntimeFailure::new(FailureCode::InvalidRequest)),
    };
    // `(failure, ran)`: a refused recheck ran nothing, so the installation keeps its
    // database state; a failed preparation marks it failed.
    let outcome = match recheck {
        Err(failure) => Err((failure, false)),
        Ok(())
            if sqlx::query_scalar::<_, bool>(
                "SELECT runtime_image IS NOT NULL FROM installations WHERE id=$1",
            )
            .bind(installation)
            .fetch_one(pool)
            .await? =>
        {
            // A first deployment can activate while an earlier fixture request waits.
            Err((RuntimeFailure::new(FailureCode::StateChanged), false))
        }
        Ok(()) => async {
            if env == "dev" && crate::development::active_for_app(pool, &app).await? {
                anyhow::bail!(RuntimeFailure::new(FailureCode::ActiveDevelopmentSession));
            }
            prepare(pool, id, installation, release).await
        }
        .await
        .map_err(|error| {
            (
                crate::runtime::classify_database_prepare_failure(error),
                true,
            )
        }),
    };
    match outcome {
        Ok(()) => {
            sqlx::query("UPDATE jobs SET status='succeeded',step='ready',error_code=NULL,updated_at=now() WHERE id=$1").bind(id).execute(pool).await?;
        }
        Err((failure, ran)) => {
            let code = failure.code();
            sqlx::query(
                "UPDATE jobs SET status='failed',error_code=$2,updated_at=now() WHERE id=$1",
            )
            .bind(id)
            .bind(code)
            .execute(pool)
            .await?;
            if ran {
                sqlx::query("UPDATE installations SET db_status='failed' WHERE id=$1")
                    .bind(installation)
                    .execute(pool)
                    .await?;
            }
            tracing::error!(event="database_job_failed",job_id=%id,code);
        }
    }
    sqlx::query("SELECT pg_advisory_unlock(hashtextextended($1,0))")
        .bind(installation.to_string())
        .execute(&mut *lock)
        .await?;
    Ok(true)
}
async fn step(pool: &sqlx::PgPool, id: Uuid, name: &str) -> Result<()> {
    sqlx::query("UPDATE jobs SET step=$2,updated_at=now() WHERE id=$1")
        .bind(id)
        .bind(name)
        .execute(pool)
        .await?;
    Ok(())
}
/// The SDK pool opens at most 5 runtime connections; one more covers a manual check.
pub(crate) const RUNTIME_CONNECTION_LIMIT: u32 = 6;
/// Migrations run on one connection; one more covers an overlapping retry.
pub(crate) const MIGRATION_CONNECTION_LIMIT: u32 = 2;

/// Installations prepared before per-role caps existed receive them when a runner starts
/// instead of waiting for their next deployment (V1-O2). Idempotent: only roles whose
/// limit differs are altered. Returns the number of roles changed.
pub(crate) async fn apply_connection_limits(pool: &sqlx::PgPool) -> Result<usize> {
    let roles: Vec<(String, i32)> = sqlx::query_as(
        "SELECT k.role, k.wanted FROM (SELECT migration_role AS role, $1::int AS wanted FROM db_resources \
         UNION ALL SELECT runtime_role, $2::int FROM db_resources) k \
         JOIN pg_roles r ON r.rolname = k.role WHERE r.rolconnlimit <> k.wanted ORDER BY k.role",
    )
    .bind(MIGRATION_CONNECTION_LIMIT as i32)
    .bind(RUNTIME_CONNECTION_LIMIT as i32)
    .fetch_all(pool)
    .await?;
    if roles.is_empty() {
        return Ok(0);
    }
    let mut admin = sqlx::PgConnection::connect(&std::env::var("PROVISION_DATABASE_URL")?).await?;
    let mut changed = 0;
    for (role, wanted) in roles {
        // Only names this core generated are interpolated into DDL.
        if !managed_login_role(&role) {
            tracing::warn!(event = "connection_limit_role_skipped");
            continue;
        }
        admin
            .execute(format!("ALTER ROLE {role} CONNECTION LIMIT {wanted}").as_str())
            .await?;
        changed += 1;
    }
    Ok(changed)
}

fn managed_login_role(name: &str) -> bool {
    name.strip_prefix("miy_m_")
        .or_else(|| name.strip_prefix("miy_r_"))
        .is_some_and(|suffix| {
            suffix.len() == 32
                && suffix
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

pub(crate) async fn prepare(
    pool: &sqlx::PgPool,
    job: Uuid,
    installation: Uuid,
    release: Uuid,
) -> Result<()> {
    let row = sqlx::query("SELECT artifact_hash,manifest FROM releases WHERE id=$1")
        .bind(release)
        .fetch_one(pool)
        .await?;
    let root = std::path::PathBuf::from(std::env::var("MIY_ARTIFACTS")?);
    let artifact = contract::verified_artifact(&root, row.get("artifact_hash"))
        .map_err(|_| RuntimeFailure::new(FailureCode::InvalidImageContract))?;
    let m: contract::Manifest = serde_json::from_value(row.get("manifest"))?;
    contract::validate(&m).map_err(anyhow::Error::msg)?;
    let migrations = artifact.join(&m.migrations.directory);
    crate::bundle::migrations(&migrations)?;
    let target = sqlx::query("SELECT app_id,environment FROM installations WHERE id=$1")
        .bind(installation)
        .fetch_one(pool)
        .await?;
    let resource = ensure_resource(
        pool,
        target.get("app_id"),
        target.get("environment"),
        Some(installation),
    )
    .await?;
    sqlx::query("UPDATE installations SET db_status='provisioning' WHERE id=$1")
        .bind(installation)
        .execute(pool)
        .await?;
    prepare_resource(pool, &resource, &migrations, Some(job)).await?;
    // Only a standalone fixture DB job activates its release here. A Docker
    // deployment publishes its candidate after the container's health check.
    sqlx::query("UPDATE installations i SET db_status='ready',release_id=CASE WHEN j.delegation_action='prepare_database' AND i.runtime_image IS NULL THEN $2 ELSE i.release_id END FROM jobs j WHERE i.id=$1 AND j.id=$3 AND j.installation_id=i.id")
        .bind(installation)
        .bind(release)
        .bind(job)
        .execute(pool)
        .await?;
    tracing::info!(event="database_ready",job_id=%job,installation_id=%installation);
    Ok(())
}

pub(crate) struct DatabaseResource {
    pub id: Uuid,
    pub database: String,
    installation_id: Option<Uuid>,
    environment: String,
    pub owner: String,
    pub migration: String,
    pub runtime: String,
    migration_secret: String,
    runtime_secret: String,
}

fn resource(row: sqlx::postgres::PgRow) -> DatabaseResource {
    DatabaseResource {
        id: row.get("id"),
        database: row.get("database_name"),
        installation_id: row.get("installation_id"),
        environment: row.get("environment"),
        owner: row.get("owner_role"),
        migration: row.get("migration_role"),
        runtime: row.get("runtime_role"),
        migration_secret: row.get("migration_secret"),
        runtime_secret: row.get("runtime_secret"),
    }
}

pub(crate) async fn resource_by_id(pool: &sqlx::PgPool, id: Uuid) -> Result<DatabaseResource> {
    Ok(resource(
        sqlx::query("SELECT * FROM db_resources WHERE id=$1")
            .bind(id)
            .fetch_one(pool)
            .await?,
    ))
}

pub(crate) async fn ensure_resource(
    pool: &sqlx::PgPool,
    app: &str,
    environment: &str,
    installation: Option<Uuid>,
) -> Result<DatabaseResource> {
    anyhow::ensure!(matches!(environment, "dev" | "prod"), "invalid_environment");
    crate::database_lifecycle::require_available(pool, app, environment).await?;
    let id = installation.unwrap_or_else(Uuid::new_v4);
    let suffix = id.simple().to_string();
    sqlx::query("INSERT INTO db_resources(id,installation_id,app_id,environment,database_name,owner_role,migration_role,runtime_role,migration_secret,runtime_secret,status) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'not_prepared') ON CONFLICT(app_id,environment) DO UPDATE SET installation_id=COALESCE(db_resources.installation_id,excluded.installation_id)")
        .bind(id).bind(installation).bind(app).bind(environment)
        .bind(format!("miy_app_{suffix}")).bind(format!("miy_o_{suffix}"))
        .bind(format!("miy_m_{suffix}")).bind(format!("miy_r_{suffix}"))
        .bind(auth::encrypt(&auth::random())?).bind(auth::encrypt(&auth::random())?)
        .execute(pool).await?;
    let row = sqlx::query("SELECT * FROM db_resources WHERE app_id=$1 AND environment=$2")
        .bind(app)
        .bind(environment)
        .fetch_one(pool)
        .await?;
    if let Some(installation) = installation {
        anyhow::ensure!(
            row.get::<Option<Uuid>, _>("installation_id") == Some(installation),
            "database_installation_mismatch"
        );
    }
    Ok(resource(row))
}

pub(crate) fn desired_fingerprint(migrator: &sqlx::migrate::Migrator) -> Result<String> {
    let history: Vec<_> = migrator
        .iter()
        .map(|m| (m.version, hex::encode(&m.checksum)))
        .collect();
    Ok(contract::hash(serde_json::to_vec(&history)?))
}

/// A build may add migrations, but must preserve every already applied SQL file.
/// The history relation belongs to the role that runs developer migrations, so
/// a migration can replace it with a view over its own function. It is read as
/// that app's migration login, never as the provisioning superuser: a session
/// that authenticated as a superuser can return to it from inside such a
/// function, whatever role was set first. Read only and bounded in time.
pub(crate) async fn verify_development_migrations(
    pool: &sqlx::PgPool,
    app: &str,
    migrations: &std::path::Path,
) -> Result<()> {
    verify_migrations(pool, app, "dev", migrations, None).await
}

/// Check the live history before interrupting a working installation. Require
/// the pinned fingerprint on replacements, including an explicit recovery.
pub(crate) async fn verify_migrations(
    pool: &sqlx::PgPool,
    app: &str,
    env: &str,
    migrations: &std::path::Path,
    pinned: Option<&str>,
) -> Result<()> {
    crate::bundle::migrations(migrations)?;
    let desired = sqlx::migrate::Migrator::new(migrations).await?;
    let unavailable = || anyhow::anyhow!("build_database_history_unavailable");
    let Some(row) = sqlx::query("SELECT * FROM db_resources WHERE app_id=$1 AND environment=$2")
        .bind(app)
        .bind(env)
        .fetch_optional(pool)
        .await?
    else {
        if pinned.is_some() {
            return Err(unavailable());
        }
        return Ok(());
    };
    let resource = resource(row);
    let mut conn = match app_owner_connection(&resource).await {
        Ok(conn) => conn,
        // Roles and database are created before the first migration is recorded.
        Err(_) if pinned.is_none() && !database_exists(&resource.database).await? => return Ok(()),
        Err(_) => return Err(unavailable()),
    };
    let read = async {
        let backend: i32 = sqlx::query_scalar("SELECT pg_catalog.pg_backend_pid()")
            .fetch_one(&mut conn)
            .await?;
        let rows = async {
            let mut tx = conn.begin().await?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
                .execute(&mut *tx)
                .await?;
            let exists: bool =
                sqlx::query_scalar("SELECT to_regclass('app._sqlx_migrations') IS NOT NULL")
                    .fetch_one(&mut *tx)
                    .await?;
            let applied = if exists {
                sqlx::query(
                    "SELECT version,checksum,success FROM app._sqlx_migrations ORDER BY version",
                )
                .fetch_all(&mut *tx)
                .await?
            } else {
                Vec::new()
            };
            tx.commit().await?;
            anyhow::Ok(applied)
        };
        // The app can make this read arbitrarily slow; the build lane must not
        // wait for it, and the abandoned statement must not keep a session.
        match tokio::time::timeout(HISTORY_READ_TIMEOUT, rows).await {
            Ok(applied) => applied,
            Err(_) => {
                let mut admin =
                    sqlx::PgConnection::connect(&std::env::var("PROVISION_DATABASE_URL")?).await?;
                sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE pid=$1 AND usename=$2 AND datname=$3")
                    .bind(backend)
                    .bind(&resource.migration)
                    .bind(&resource.database)
                    .execute(&mut admin)
                    .await?;
                anyhow::bail!("history_read_timeout")
            }
        }
    };
    let applied = read.await.map_err(|_| unavailable())?;
    let mut history = Vec::with_capacity(applied.len());
    let mut candidates = desired.iter();
    for row in applied {
        let (version, checksum, success) = (
            row.try_get::<i64, _>("version"),
            row.try_get::<Vec<u8>, _>("checksum"),
            row.try_get::<bool, _>("success"),
        );
        let (Ok(version), Ok(checksum), Ok(true)) = (version, checksum, success) else {
            anyhow::bail!(RuntimeFailure::new(FailureCode::MigrationHistoryMismatch));
        };
        anyhow::ensure!(
            candidates.next().is_some_and(|m| m.version == version && m.checksum.as_ref() == checksum.as_slice()),
            RuntimeFailure::new(FailureCode::MigrationHistoryMismatch)
        );
        history.push((version, hex::encode(checksum)));
    }
    if let Some(fingerprint) = pinned {
        anyhow::ensure!(
            contract::hash(serde_json::to_vec(&history)?) == fingerprint,
            RuntimeFailure::new(FailureCode::MigrationHistoryMismatch)
        );
    }
    Ok(())
}

const HISTORY_READ_TIMEOUT: Duration = Duration::from_secs(15);

/// `MIY_MIGRATION_TIMEOUT_SECONDS` (30..=86400), 600 by default.
fn migration_timeout() -> Duration {
    let seconds = std::env::var("MIY_MIGRATION_TIMEOUT_SECONDS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|seconds| (30..=86_400).contains(seconds))
        .unwrap_or(600);
    Duration::from_secs(seconds)
}

async fn database_exists(database: &str) -> Result<bool> {
    let mut admin = sqlx::PgConnection::connect(&std::env::var("PROVISION_DATABASE_URL")?).await?;
    Ok(
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_database WHERE datname=$1)")
            .bind(database)
            .fetch_one(&mut admin)
            .await?,
    )
}

/// The only connection on which the platform touches relations an app owns:
/// the app's own migration login acting as its schema owner.
pub(crate) async fn app_owner_connection(
    resource: &DatabaseResource,
) -> Result<sqlx::PgConnection> {
    let options = app_owner_connect_options(
        &std::env::var("PROVISION_DATABASE_URL")?,
        &resource.database,
        &resource.migration,
        &auth::decrypt(&resource.migration_secret)?,
    )?;
    let mut conn = sqlx::PgConnection::connect_with(&options).await?;
    conn.execute(format!("SET ROLE {}", resource.owner).as_str())
        .await?;
    Ok(conn)
}

fn app_owner_connect_options(
    provision: &str,
    database: &str,
    migration: &str,
    password: &str,
) -> Result<sqlx::postgres::PgConnectOptions> {
    // SQLx lets query parameters override URL userinfo and the database path.
    // Resolve all provisioning options before enforcing the app's identity.
    Ok(provision
        .parse::<sqlx::postgres::PgConnectOptions>()?
        .database(database)
        .username(migration)
        .password(password))
}

/// A self-consistent lock alone is insufficient: it must name published bytes.
pub(crate) async fn verify_build_components(
    pool: &sqlx::PgPool,
    root: &std::path::Path,
) -> Result<()> {
    let verified = crate::component_cli::verify(root)?;
    for component in verified["components"]
        .as_array()
        .context("missing_component_lock")?
    {
        let expected: Option<String> = sqlx::query_scalar(
            "SELECT digest FROM component_releases WHERE name=$1 AND version=$2",
        )
        .bind(
            component["name"]
                .as_str()
                .context("invalid_component_name")?,
        )
        .bind(
            component["version"]
                .as_str()
                .context("invalid_component_version")?,
        )
        .fetch_optional(pool)
        .await?;
        anyhow::ensure!(
            expected
                .as_deref()
                .is_some_and(|digest| Some(digest) == component["sha256"].as_str()),
            "unpublished_source_component"
        );
    }
    Ok(())
}

async fn record_schema(
    pool: &sqlx::PgPool,
    resource: &DatabaseResource,
    conn: &mut sqlx::PgConnection,
    succeeded: bool,
) -> Result<()> {
    let exists: bool = sqlx::query_scalar("SELECT to_regclass('app._sqlx_migrations') IS NOT NULL")
        .fetch_one(&mut *conn)
        .await?;
    let mut history = Vec::new();
    if exists {
        for row in sqlx::query(
            "SELECT version,checksum FROM app._sqlx_migrations WHERE success ORDER BY version",
        )
        .fetch_all(&mut *conn)
        .await?
        {
            history.push((
                row.get::<i64, _>("version"),
                hex::encode(row.get::<Vec<u8>, _>("checksum")),
            ));
        }
        conn.execute(
            format!(
                "REVOKE ALL ON TABLE app._sqlx_migrations FROM {}",
                resource.runtime
            )
            .as_str(),
        )
        .await?;
    }
    let fingerprint = contract::hash(serde_json::to_vec(&history)?);
    sqlx::query("UPDATE db_resources SET status=$2,schema_generation=schema_generation+CASE WHEN schema_fingerprint IS DISTINCT FROM $3 THEN 1 ELSE 0 END,schema_fingerprint=$3 WHERE id=$1")
        .bind(resource.id).bind(if succeeded {"ready"} else {"failed"}).bind(fingerprint).execute(pool).await?;
    Ok(())
}

pub(crate) async fn prepare_resource(
    pool: &sqlx::PgPool,
    resource: &DatabaseResource,
    migrations: &std::path::Path,
    job: Option<Uuid>,
) -> Result<()> {
    let files = crate::bundle::migrations(migrations)?;
    let db = &resource.database;
    let owner = &resource.owner;
    let migration = &resource.migration;
    let runtime = &resource.runtime;
    let mp = auth::decrypt(&resource.migration_secret)?;
    let rp = auth::decrypt(&resource.runtime_secret)?;
    let provision = std::env::var("PROVISION_DATABASE_URL")?;
    let address = url::Url::parse(&provision)?;
    let host = address
        .host_str()
        .context("database_host_required")?
        .trim_matches(['[', ']']);
    sqlx::query("UPDATE db_resources SET endpoint_host=$2,endpoint_port=$3 WHERE id=$1")
        .bind(resource.id)
        .bind(host)
        .bind(i32::from(address.port().unwrap_or(5432)))
        .execute(pool)
        .await?;
    let mut admin = sqlx::PgConnection::connect(&provision)
        .await
        .map_err(|_| RuntimeFailure::new(FailureCode::DatabaseUnavailable))?;
    sqlx::query("UPDATE db_resources SET status='provisioning' WHERE id=$1")
        .bind(resource.id)
        .execute(pool)
        .await?;
    if let Some(job) = job {
        step(pool, job, "provisioning").await?;
    }
    for (name, password) in [(owner, None), (migration, Some(&mp)), (runtime, Some(&rp))] {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_roles WHERE rolname=$1)")
                .bind(name)
                .fetch_one(&mut admin)
                .await?;
        if !exists {
            let cmd = match password {
                Some(p) => format!(
                    "CREATE ROLE {name} LOGIN PASSWORD '{p}' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION"
                ),
                None => format!(
                    "CREATE ROLE {name} NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION"
                ),
            };
            admin.execute(cmd.as_str()).await?;
        }
    }
    // Per-role caps keep one app from exhausting the shared cluster (V1-O2). Applied on
    // every preparation so existing installations receive them at their next deployment.
    admin
        .execute(
            format!("ALTER ROLE {migration} CONNECTION LIMIT {MIGRATION_CONNECTION_LIMIT}")
                .as_str(),
        )
        .await?;
    admin
        .execute(
            format!("ALTER ROLE {runtime} CONNECTION LIMIT {RUNTIME_CONNECTION_LIMIT}").as_str(),
        )
        .await?;
    admin
        .execute(format!("GRANT {owner} TO {migration}").as_str())
        .await?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_database WHERE datname=$1)")
            .bind(db)
            .fetch_one(&mut admin)
            .await?;
    if !exists {
        admin
            .execute(format!("CREATE DATABASE {db} ALLOW_CONNECTIONS false").as_str())
            .await?;
    }
    admin
        .execute(format!("REVOKE ALL ON DATABASE {db} FROM PUBLIC").as_str())
        .await?;
    admin
        .execute(format!("GRANT CONNECT ON DATABASE {db} TO {migration},{runtime}").as_str())
        .await?;
    admin
        .execute(format!("ALTER DATABASE {db} ALLOW_CONNECTIONS true").as_str())
        .await?;
    if let Some(job) = job {
        step(pool, job, "database_created").await?;
        if std::env::var("MIY_FAILPOINT").as_deref() == Ok("after_database") {
            std::process::exit(86);
        }
    }
    let options = provision
        .parse::<sqlx::postgres::PgConnectOptions>()?
        .database(db);
    let mut conn = sqlx::PgConnection::connect_with(&options).await?;
    conn.execute("REVOKE ALL ON SCHEMA public FROM PUBLIC")
        .await?;
    conn.execute(format!("CREATE SCHEMA IF NOT EXISTS app AUTHORIZATION {owner}").as_str())
        .await?;
    conn.execute(format!("GRANT USAGE ON SCHEMA app TO {runtime}").as_str())
        .await?;
    conn.execute(format!("ALTER DEFAULT PRIVILEGES FOR ROLE {owner} IN SCHEMA app GRANT SELECT,INSERT,UPDATE,DELETE ON TABLES TO {runtime}").as_str()).await?;
    conn.execute(format!("ALTER DEFAULT PRIVILEGES FOR ROLE {owner} IN SCHEMA app GRANT USAGE,SELECT ON SEQUENCES TO {runtime}").as_str()).await?;
    for role in [migration, runtime] {
        conn.execute(format!("ALTER ROLE {role} IN DATABASE {db} SET search_path=app").as_str())
            .await?;
    }
    if let Some(job) = job {
        step(pool, job, "migrating").await?;
    }
    drop(conn);
    // Developer SQL runs only as the app's own roles and inside one overall
    // limit: this lane is shared, so one app's migration must not hold every
    // other app's deployment, start and stop without bound.
    let limit = migration_timeout();
    let outcome = tokio::time::timeout(limit, async {
        let mut conn = app_owner_connection(resource).await?;
        // A migration waiting behind the running app's locks fails instead of
        // queueing for the whole limit. A migration may set its own value.
        // A pre-install dev preview already owns its eventual installation ID.
        sqlx::query("SELECT set_config('miy.environment',$1,false),set_config('miy.installation_id',$2,false)")
            .bind(&resource.environment).bind(resource.installation_id.unwrap_or(resource.id).to_string())
            .execute(&mut conn).await?;
        // Keep literal parsing consistent with bundle::validate_sql.
        conn.execute("SET standard_conforming_strings=on").await?;
        conn.execute("SET lock_timeout='30s'").await?;
        let migrator = sqlx::migrate::Migrator::new(migrations).await?;
        // A release may contain several pending files. SQLx's per-file
        // transactions become savepoints. Commit the batch only after the
        // last file, including its history row, has succeeded.
        let mut batch = conn.begin().await?;
        // A plain ROLLBACK can succeed with a warning even if the transaction
        // has already ended. Require the original savepoint on either path.
        batch.execute("SAVEPOINT miy_migration_batch").await?;
        let mut applied = migrator.run(&mut *batch).await;
        // Surface deferred constraints while rollback can still be explicitly
        // acknowledged. A dropped COMMIT reply never proves a rollback.
        let checking_constraints = applied.is_ok();
        if checking_constraints {
            applied = batch.execute("SET CONSTRAINTS ALL IMMEDIATE").await
                .map(|_| ()).map_err(sqlx::migrate::MigrateError::Execute);
        }
        if applied.is_ok() {
            batch.execute("RELEASE SAVEPOINT miy_migration_batch").await?;
            batch.commit().await?;
        } else {
            batch.execute("ROLLBACK TO SAVEPOINT miy_migration_batch").await?;
            batch.rollback().await?;
        }
        record_schema(pool, resource, &mut conn, applied.is_ok()).await?;
        // Only an acknowledged rollback followed by a successful history
        // read is evidence. Do not infer it from a timeout or transport error.
        let diagnostic = match &applied {
            Err(sqlx::migrate::MigrateError::ExecuteMigration(sqlx::Error::Database(db), version)) => Some((db, Some(*version))),
            Err(sqlx::migrate::MigrateError::Execute(sqlx::Error::Database(db))) if checking_constraints => Some((db, None)),
            _ => None,
        };
        if let Some((db, version)) = diagnostic
            && let Some(code) = db.code()
            && code.len() == 5
            && code.bytes().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        {
            let mut failure = RuntimeFailure::new(FailureCode::MigrationFailed);
            failure.migration_failure = Some(crate::api_contract::MigrationFailure {
                version,
                file_name: version.and_then(|number| files.keys().find(|s| s.split_once('_').and_then(|(n, _)| n.parse::<i64>().ok()) == Some(number)))
                    .and_then(|name| crate::bundle::public_migration_name(name))
                    .map(str::to_owned),
                sql_state: code.into_owned(),
                rolled_back: true,
            });
            anyhow::bail!(failure);
        }
        anyhow::Ok(applied)
    })
    .await;
    let applied = match outcome {
        Ok(applied) => applied?,
        Err(_) => {
            // Dropping the client does not stop a statement that is still
            // running; end the app's migration sessions so their locks go.
            sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE usename=$1 AND datname=$2 AND pid<>pg_backend_pid()")
                .bind(migration)
                .bind(db)
                .execute(&mut admin)
                .await?;
            sqlx::query("UPDATE db_resources SET status='failed' WHERE id=$1")
                .bind(resource.id)
                .execute(pool)
                .await?;
            tracing::error!(event = "migration_timeout", seconds = limit.as_secs());
            anyhow::bail!(RuntimeFailure::new(FailureCode::MigrationFailed));
        }
    };
    applied.context("migration_failed")?;
    if let Some(job) = job {
        step(pool, job, "migrations_applied").await?;
        if std::env::var("MIY_FAILPOINT").as_deref() == Ok("after_migration") {
            std::process::exit(86);
        }
    }
    Ok(())
}

#[cfg(test)]
mod connection_tests {
    use super::*;
    use sqlx::{ConnectOptions, postgres::PgSslMode};

    #[test]
    fn app_identity_overrides_provision_url_and_query_parameters() {
        for provision in [
            "postgres://postgres:adminsecret@db.example:15432/postgres?sslmode=require&application_name=miy-worker",
            "postgres://db.example:15432/?user=postgres&password=adminsecret&dbname=postgres&sslmode=require&application_name=miy-worker",
            "postgres://unused:unused@db.example:15432/unused?user=unused&%75ser=postgres&password=adminsecret&dbname=postgres&sslmode=require&application_name=miy-worker",
        ] {
            let options = app_owner_connect_options(
                provision,
                "miy_app_fixture",
                "miy_m_fixture",
                "appsecret",
            )
            .unwrap();
            assert_eq!(options.get_database(), Some("miy_app_fixture"));
            assert_eq!(options.get_username(), "miy_m_fixture");
            assert_eq!(options.to_url_lossy().password(), Some("appsecret"));
            assert_eq!(options.get_host(), "db.example");
            assert_eq!(options.get_port(), 15432);
            assert!(matches!(options.get_ssl_mode(), PgSslMode::Require));
            assert_eq!(options.get_application_name(), Some("miy-worker"));
        }
    }
}

#[cfg(test)]
mod scheduling_tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tokio::sync::oneshot;

    struct Dropped(Arc<AtomicUsize>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    async fn pending() -> Result<()> {
        std::future::pending().await
    }

    #[tokio::test]
    async fn blocked_build_does_not_delay_control() {
        let (build_entered, build_started) = oneshot::channel();
        let (control_completed, control_done) = oneshot::channel();
        let result = tokio::time::timeout(
            Duration::from_secs(1),
            supervise(
                async {
                    build_started.await?;
                    control_completed.send(()).unwrap();
                    pending().await
                },
                async {
                    build_entered.send(()).unwrap();
                    pending().await
                },
                pending(),
                async {
                    control_done.await?;
                    Ok(())
                },
            ),
        )
        .await;
        assert!(
            result.is_ok_and(|r| r.is_ok()),
            "control must complete while build remains blocked"
        );
    }

    #[test]
    fn only_generated_login_roles_receive_limits() {
        let id = Uuid::new_v4().simple().to_string();
        assert!(managed_login_role(&format!("miy_m_{id}")));
        assert!(managed_login_role(&format!("miy_r_{id}")));
        for name in [
            format!("miy_o_{id}"),
            format!("miy_d_{id}"),
            "postgres".into(),
            "miy_r_x; DROP ROLE postgres".into(),
            "miy_r_X".into(),
            "miy_r_".into(),
            "miy_r_customer_admin".into(),
            format!("miy_r_{}", "g".repeat(32)),
            format!("miy_r_{}", "a".repeat(60)),
        ] {
            assert!(!managed_login_role(&name), "{name}");
        }
    }

    #[tokio::test]
    async fn lost_ownership_cancels_both_active_lanes() {
        let dropped = Arc::new(AtomicUsize::new(0));
        let control_dropped = Dropped(dropped.clone());
        let build_dropped = Dropped(dropped.clone());
        let (control_entered, control_started) = oneshot::channel();
        let (build_entered, build_started) = oneshot::channel();
        let result = supervise(
            async {
                let _guard = control_dropped;
                control_entered.send(()).unwrap();
                pending().await
            },
            async {
                let _guard = build_dropped;
                build_entered.send(()).unwrap();
                pending().await
            },
            async {
                control_started.await?;
                build_started.await?;
                anyhow::bail!("synthetic_ownership_loss")
            },
            pending(),
        )
        .await;
        assert_eq!(result.unwrap_err().to_string(), "synthetic_ownership_loss");
        assert_eq!(dropped.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn shutdown_cancels_active_lanes_before_returning() {
        let dropped = Arc::new(AtomicUsize::new(0));
        let control_dropped = Dropped(dropped.clone());
        let build_dropped = Dropped(dropped.clone());
        let (control_entered, control_started) = oneshot::channel();
        let (build_entered, build_started) = oneshot::channel();
        supervise(
            async {
                let _guard = control_dropped;
                control_entered.send(()).unwrap();
                pending().await
            },
            async {
                let _guard = build_dropped;
                build_entered.send(()).unwrap();
                pending().await
            },
            pending(),
            async {
                control_started.await?;
                build_started.await?;
                Ok(())
            },
        )
        .await
        .unwrap();
        assert_eq!(dropped.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn failed_lane_stops_worker_and_successful_loop_exit_is_an_error() {
        let result = supervise(
            async { anyhow::bail!("control_failure") },
            pending(),
            pending(),
            pending(),
        )
        .await;
        assert_eq!(result.unwrap_err().to_string(), "control_failure");
        let result = supervise(pending(), async { Ok(()) }, pending(), pending()).await;
        assert_eq!(result.unwrap_err().to_string(), "worker_build_loop_stopped");
    }
}
