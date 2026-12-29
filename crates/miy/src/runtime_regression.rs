//! Integration harness with real runtimes and test-only lost-acknowledgement hooks.
use crate::{State, auth, domain, runtime, runtime_health};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sqlx::{Connection, Executor, Row};
use std::{path::PathBuf, sync::Arc, time::Duration};
use uuid::Uuid;

// The test-only hook returns a transport error after a real PostgreSQL write has
// committed. It models a lost acknowledgement without changing the persisted
// state or exposing failure injection in a production binary.
static DEPLOY_ACK_LOSS: std::sync::Mutex<Option<(Uuid, &'static str)>> =
    std::sync::Mutex::new(None);

pub(crate) fn deployment_write_ack(job: Uuid, stage: &'static str) -> Result<()> {
    let mut loss = DEPLOY_ACK_LOSS.lock().unwrap();
    if *loss == Some((job, stage)) {
        *loss = None;
        return Err(sqlx::Error::Io(std::io::ErrorKind::ConnectionReset.into()).into());
    }
    Ok(())
}

fn root() -> PathBuf {
    std::env::var("MIY_AUDIT_ROOT").unwrap().into()
}
fn report(name: &str, passed: bool, evidence: Value) {
    assert!(
        evidence.is_object(),
        "regression evidence must be an object: {name}"
    );
    let line = json!({"test":name,"status":if passed{"PASS"}else{"FAIL"},"evidence":evidence});
    println!("{line}");
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root().join("evidence/results.jsonl"))
        .unwrap();
    writeln!(f, "{line}").unwrap();
}
/// A suite stops at its first failed check. Record the stop as a FAIL row and go on,
/// so later suites still run and one run shows every failing suite. The error goes
/// to the log only, like an aborted run's error did.
fn suite(name: &str, result: Result<Vec<String>>, evidence: Value) {
    match result {
        Ok(passed) => {
            for test in passed {
                report(&test, true, evidence.clone());
            }
        }
        Err(error) => {
            eprintln!("{name} suite stopped: {error:#}");
            let mut evidence = evidence;
            evidence["stopped"] = json!(true);
            // Only publish source literals and error categories. Dynamic errors can
            // contain request URLs or database details and stay in the private log.
            if let Some(reason) = error.downcast_ref::<&'static str>() {
                evidence["reason"] = json!(reason);
            } else if error.is::<tokio::time::error::Elapsed>() {
                evidence["reason"] = json!("timed out");
            } else if error.is::<reqwest::Error>() {
                evidence["reason"] = json!("HTTP request failed");
            } else if error.is::<sqlx::Error>() {
                evidence["reason"] = json!("database operation failed");
            }
            report(
                &format!("{name} suite stopped at a failed check"),
                false,
                evidence,
            );
        }
    }
}
fn actor(id: &str) -> auth::Principal {
    auth::Principal {
        browser_source: None,
        browser_purpose: None,
        preview_login: None,
        cli_session_id: None,
        delegation_id: None,
        id: id.into(),
        scopes: vec!["miy.dev".into()],
        csrf: None,
        development: false,
    }
}
fn req(
    action: &str,
    env: &str,
    image: Option<&str>,
    release: Option<Uuid>,
    key: &str,
) -> runtime::RuntimeRequest {
    serde_json::from_value(json!({"action":action,"environment":env,"imageId":image,"releaseId":release,"idempotencyKey":key,"confirmed":true,"expectedState":{"target":{"appId":"audit-runtime","environment":env},"installation":null}})).unwrap()
}
async fn submit(
    s: &State,
    p: &auth::Principal,
    action: &str,
    env: &str,
    image: Option<&str>,
    release: Option<Uuid>,
    key: &str,
) -> Result<Uuid> {
    let mut request = req(action, env, image, release, key);
    let mut current = crate::runtime_preflight::snapshot(&s.pool, "audit-runtime", env)
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    crate::promotion::review(&s.pool, "audit-runtime", &mut current, release, image, None)
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    request.expected_state = Some(current);
    let v = runtime::request(s, p, "audit-runtime", request)
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    Ok(serde_json::from_value(v["id"].clone())?)
}
/// This suite's images are built by its runner, not by the server. Record one as the
/// app's succeeded server build: the only image source a deployment accepts.
pub(crate) async fn server_built(
    pool: &sqlx::PgPool,
    app: &str,
    actor: &str,
    image: &str,
    version: &str,
) -> Result<()> {
    sqlx::query("INSERT INTO app_builds(id,app_id,actor,request_id,source_commit,archive_hash,size_bytes,platform,status,step,image_id,version,bundle_version,finished_at) VALUES($1,$2,$3,$1,repeat('0',40),$4,1,$5,'succeeded','succeeded',$6,$8,$7,now())")
        .bind(Uuid::new_v4())
        .bind(app)
        .bind(actor)
        .bind(crate::contract::hash(image))
        .bind(crate::runtime_platform::server().context("unsupported_server_platform")?)
        .bind(image)
        .bind(crate::bundle::VERSION)
        .bind(version)
        .execute(pool)
        .await?;
    Ok(())
}
async fn job(pool: &sqlx::PgPool, id: Uuid) -> Result<Value> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_object('id',id,'status',status,'step',step,'errorCode',error_code,'migrationFailure',migration_failure,'releaseId',release_id,'failureClass',failure_class,'retryable',retryable) FROM runtime_jobs WHERE id=$1").bind(id).fetch_one(pool).await?)
}
async fn finish(pool: &sqlx::PgPool, id: Uuid) -> Result<Value> {
    runtime::tick(pool).await?;
    job(pool, id).await
}
async fn inst(pool: &sqlx::PgPool, env: &str) -> Result<Value> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_object('id',id,'releaseId',release_id,'runtimeImage',runtime_image,'runtimeContainer',runtime_container,'runtimePort',runtime_port,'runtimeStatus',runtime_status,'desiredState',desired_state,'dbStatus',db_status,'healthStatus',health_status,'healthFailures',health_failures,'healthCheckedAt',health_checked_at,'healthError',health_error) FROM installations WHERE app_id='audit-runtime' AND environment=$1").bind(env).fetch_one(pool).await?)
}
async fn db(pool: &sqlx::PgPool, id: Uuid, runtime_role: bool) -> Result<sqlx::PgConnection> {
    let r = sqlx::query("SELECT * FROM db_resources WHERE installation_id=$1")
        .bind(id)
        .fetch_one(pool)
        .await?;
    let mut u = url::Url::parse(&std::env::var("PROVISION_DATABASE_URL")?)?;
    u.set_path(r.get("database_name"));
    if runtime_role {
        u.set_username(r.get("runtime_role")).unwrap();
        u.set_password(Some(&auth::decrypt(r.get("runtime_secret"))?))
            .unwrap();
    }
    Ok(sqlx::PgConnection::connect(u.as_str()).await?)
}
/// Follow the installation's current DB mapping on every observation. An old
/// connection could keep returning the marker from a database the app no longer uses.
async fn retained_database(pool: &sqlx::PgPool, installation: Uuid) -> Result<Value> {
    let id: Uuid = sqlx::query_scalar("SELECT id FROM db_resources WHERE installation_id=$1")
        .bind(installation)
        .fetch_one(pool)
        .await?;
    let mut connection = db(pool, installation, true).await?;
    let (oid, marker): (i64, String) = sqlx::query_as(
        "SELECT d.oid::bigint, r.value FROM pg_database d CROSS JOIN app.records r
         WHERE d.datname=current_database() AND r.id=1",
    )
    .fetch_one(&mut connection)
    .await?;
    Ok(json!({"resourceId":id,"postgresOid":oid,"marker":marker}))
}
fn uuid(v: &Value) -> Uuid {
    v.as_str().unwrap().parse().unwrap()
}
/// A developer whose grant is revoked while its test acceptance waits on the app's
/// runtime lock (held here like a running deployment would): the acceptance must be
/// decided again after the wait and record nothing.
async fn acceptance_lock_revocation(s: &State, release: Uuid) -> Result<(bool, Value)> {
    sqlx::query("INSERT INTO users(id,name,admin) VALUES('audit-acceptor','Synthetic acceptor',false) ON CONFLICT (id) DO NOTHING")
        .execute(&s.pool)
        .await?;
    sqlx::query("INSERT INTO grants VALUES('audit-acceptor','audit-runtime','dev','develop') ON CONFLICT DO NOTHING")
        .execute(&s.pool)
        .await?;
    let recorded = "SELECT actor||':'||checked_at::text FROM release_checks WHERE release_id=$1";
    let before: String = sqlx::query_scalar(recorded)
        .bind(release)
        .fetch_one(&s.pool)
        .await?;
    let mut blocker = s.pool.acquire().await?;
    blocker.close_on_drop();
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    sqlx::query("SELECT pg_advisory_lock(hashtextextended('runtime:audit-runtime:dev',0))")
        .execute(&mut *blocker)
        .await?;
    let state = s.clone();
    let pending = tokio::spawn(async move {
        runtime::check_release(
            &state,
            &actor("audit-acceptor"),
            "audit-runtime",
            runtime::ReleaseCheck {
                release_id: release,
                note: "Synthetic lock-wait probe; not business acceptance".into(),
                checks: vec![],
            },
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE wait_event_type='Lock' AND wait_event='advisory' AND $1=ANY(pg_blocking_pids(pid)))")
                .bind(pid)
                .fetch_one(&s.pool)
                .await?;
            if waiting {
                return Ok::<_, anyhow::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .context("test acceptance did not wait on the runtime lock")??;
    sqlx::query("DELETE FROM grants WHERE user_id='audit-acceptor'")
        .execute(&s.pool)
        .await?;
    sqlx::query("SELECT pg_advisory_unlock(hashtextextended('runtime:audit-runtime:dev',0))")
        .execute(&mut *blocker)
        .await?;
    let result = tokio::time::timeout(Duration::from_secs(30), pending).await??;
    let after: String = sqlx::query_scalar(recorded)
        .bind(release)
        .fetch_one(&s.pool)
        .await?;
    let error = result.as_ref().err().map(|e| e.code.clone());
    Ok((
        error.as_deref() == Some("forbidden") && before == after,
        json!({"error":error,"recordUnchanged":before == after}),
    ))
}

/// A write decided through `policy::Write` keeps its actor's user row share-locked:
/// disabling the user waits until the write commits instead of landing between the
/// decision and the commit.
async fn decided_write_holds_its_actor(s: &State) -> Result<(bool, Value)> {
    sqlx::query("INSERT INTO users(id,name,admin) VALUES('audit-holder','Synthetic holder',false) ON CONFLICT (id) DO NOTHING")
        .execute(&s.pool)
        .await?;
    sqlx::query("INSERT INTO grants VALUES('audit-holder','audit-runtime','dev','use') ON CONFLICT DO NOTHING")
        .execute(&s.pool)
        .await?;
    let write = crate::policy::Write::begin(&s.pool)
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    let mut decided = write
        .decide(
            &actor("audit-holder"),
            "audit-runtime",
            "dev",
            crate::policy::AppAction::Use,
        )
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    let holder: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *decided)
        .await?;
    let pool = s.pool.clone();
    let disable = tokio::spawn(async move {
        sqlx::query("UPDATE users SET enabled=false WHERE id='audit-holder'")
            .execute(&pool)
            .await
    });
    let waited = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(holder)
            .fetch_one(&s.pool)
            .await?;
            if blocked {
                return Ok::<_, anyhow::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .is_ok_and(|waited| waited.is_ok());
    let finished_early = disable.is_finished();
    decided
        .commit()
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    let disabled = tokio::time::timeout(Duration::from_secs(10), disable).await???;
    Ok((
        waited && !finished_early && disabled.rows_affected() == 1,
        json!({"disableWaitedForTheWrite":waited,"disableFinishedBeforeCommit":finished_early,"disabledAfterCommit":disabled.rows_affected()}),
    ))
}

/// A deployment replays its database step under the parent's reviewed state and
/// authority. Standalone fixture requests queued before an initial Docker
/// activation must also leave the newly active runtime and its database alone.
async fn recovered_database_jobs(s: &State) -> Result<(bool, Value)> {
    let pool = &s.pool;
    let mut observed = Vec::new();
    let mut passed = true;
    for (action, status, env, expected_code) in [
        ("promote", "running", "prod", "runtime_job_recovered"),
        ("deploy", "queued", "dev", "runtime_job_recovered"),
        ("prepare_database", "queued", "dev", "state_changed"),
    ] {
        let installation = inst(pool, env).await?;
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO jobs(id,installation_id,release_id,actor,idempotency_key,input_hash,status,delegation_action) VALUES($1,$2,$3,'audit-admin',$4,'fixture',$5,$6)")
            .bind(id).bind(uuid(&installation["id"])).bind(uuid(&installation["releaseId"]))
            .bind(format!("runtime-recovery-{id}")).bind(status).bind(action).execute(pool).await?;
        if action != "prepare_database" {
            ensure!(
                !crate::worker::database_tick(pool).await?,
                "standalone worker claimed a deployment child"
            );
        }
        crate::worker::recover_database_jobs(pool).await?;
        crate::worker::database_tick(pool).await?;
        let result: Value = sqlx::query_scalar("SELECT jsonb_build_object('status',status,'errorCode',error_code) FROM jobs WHERE id=$1")
            .bind(id).fetch_one(pool).await?;
        let unchanged = inst(pool, env).await? == installation;
        passed &= result["status"] == "failed" && result["errorCode"] == expected_code && unchanged;
        observed.push(json!({"action":action,"job":result,"unchanged":unchanged}));
    }
    Ok((passed, json!({"jobs": observed})))
}
// Real worker/control job with twelve slow HTTP services and isolated metadata.
// These rows exercise observation scheduling, not image admission or OAuth.
async fn monitoring_boundaries(s: &State, admin: &auth::Principal) -> Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    // Container shutdown grace is deliberately allowed by the platform. Stop
    // before this scheduling test so it measures queue dispatch/start, not grace.
    let stop = submit(s, admin, "stop", "prod", None, None, "prepare-monitor-test").await?;
    ensure!(finish(&s.pool, stop).await?["status"] == "succeeded");
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let started = Arc::new(AtomicUsize::new(0));
    let (sender, mut entered) = tokio::sync::mpsc::unbounded_channel();
    let mut servers = tokio::task::JoinSet::new();
    let mut ids = Vec::new();
    let mut releases = Vec::new();
    let mut apps = Vec::new();
    for index in 0..12 {
        let id = Uuid::new_v4();
        let release = Uuid::new_v4();
        let app_id = format!("health-scheduling-{index}");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let port = i32::from(listener.local_addr()?.port());
        let gate = gate.clone();
        let started = started.clone();
        let sender = sender.clone();
        let app = axum::Router::new().route(
            "/health",
            axum::routing::get(move || {
                let gate = gate.clone();
                let started = started.clone();
                let sender = sender.clone();
                async move {
                    started.fetch_add(1, Ordering::SeqCst);
                    let _ = sender.send(id);
                    gate.acquire().await.unwrap().forget();
                    axum::http::StatusCode::SERVICE_UNAVAILABLE
                }
            }),
        );
        servers.spawn(async move { axum::serve(listener, app).await });
        sqlx::query("INSERT INTO apps(id,name) VALUES($1,'Slow health fixture')")
            .bind(&app_id)
            .execute(&s.pool)
            .await?;
        sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest) SELECT $1,$2,'1.0.0',r.artifact_hash,jsonb_set(r.manifest,'{id}',to_jsonb($2::text)) FROM installations i JOIN releases r ON r.id=i.release_id WHERE i.app_id='audit-runtime' AND i.environment='dev'").bind(release).bind(&app_id).execute(&s.pool).await?;
        sqlx::query("INSERT INTO installations(id,app_id,environment,release_id,db_status,runtime_status,desired_state,runtime_port) VALUES($1,$2,'dev',$3,'ready','running','running',$4)").bind(id).bind(&app_id).bind(release).bind(port).execute(&s.pool).await?;
        ids.push(id);
        releases.push(release);
        apps.push(app_id);
    }
    let mut runner = worker(None, None)?;
    let first = tokio::time::timeout(Duration::from_secs(10), entered.recv())
        .await?
        .unwrap();
    for _ in 0..3 {
        tokio::time::timeout(Duration::from_secs(2), entered.recv())
            .await?
            .unwrap();
    }
    // Simulate a completed same-release restart while its earlier probe is pending.
    runtime_health::record(&s.pool, first, runtime_health::Observation::Inactive).await?;
    runtime_health::record(&s.pool, first, runtime_health::Observation::Healthy).await?;
    let before: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT health_checked_at FROM installations WHERE id=$1")
            .bind(first)
            .fetch_one(&s.pool)
            .await?;
    let stop = submit(
        s,
        admin,
        "start",
        "prod",
        None,
        None,
        "start-during-slow-monitor",
    )
    .await?;
    let result = terminal(&s.pool, stop).await?;
    report(
        "slow health services do not occupy the control queue",
        result["status"] == "succeeded" && started.load(Ordering::SeqCst) == 4,
        json!({"job":result,"startedBeforeResponsesReleased":started.load(Ordering::SeqCst),"maximumConcurrentProbes":4}),
    );
    gate.add_permits(100);
    for _ in 0..100 {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM installations WHERE id=ANY($1) AND health_checked_at IS NOT NULL",
        )
        .bind(&ids)
        .fetch_one(&s.pool)
        .await?;
        if count == 12 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    runner.kill().await?;
    let _ = runner.wait().await;
    let row = sqlx::query(
        "SELECT health_status,health_failures,health_checked_at FROM installations WHERE id=$1",
    )
    .bind(first)
    .fetch_one(&s.pool)
    .await?;
    let degraded: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM installations WHERE id=ANY($1) AND health_status='degraded'",
    )
    .bind(&ids)
    .fetch_one(&s.pool)
    .await?;
    report(
        "late health result cannot overwrite a newer lifecycle generation",
        row.get::<String, _>("health_status") == "healthy"
            && row.get::<i32, _>("health_failures") == 0
            && row.get::<chrono::DateTime<chrono::Utc>, _>("health_checked_at") == before
            && degraded == 11,
        json!({"preservedStatus":row.get::<String,_>("health_status"),"otherFailuresRecorded":degraded,"checksStarted":started.load(Ordering::SeqCst)}),
    );
    sqlx::query("DELETE FROM installations WHERE id=ANY($1)")
        .bind(&ids)
        .execute(&s.pool)
        .await?;
    sqlx::query("DELETE FROM releases WHERE id=ANY($1)")
        .bind(&releases)
        .execute(&s.pool)
        .await?;
    sqlx::query("DELETE FROM apps WHERE id=ANY($1)")
        .bind(&apps)
        .execute(&s.pool)
        .await?;
    servers.abort_all();
    Ok(())
}

/// The company switch blocks use, not runtime control (CORE-PERMISSIONS): an administrator
/// still finds the disabled app in the runtime list, stops and starts the real prod container
/// and follows each job. A user with only use cannot read operating records before
/// or after the company switch changes.
async fn disabled_app_runtime_control(
    s: &State,
    admin: &auth::Principal,
    user: &auth::Principal,
) -> Result<()> {
    let pool = &s.pool;
    sqlx::query("INSERT INTO grants VALUES('audit-user','audit-runtime','prod','use') ON CONFLICT DO NOTHING")
        .execute(pool)
        .await?;
    let before = runtime::job(s, user, prod_job(pool).await?).await.is_ok();
    sqlx::query("INSERT INTO app_controls(app_id,disabled,changed_by) VALUES('audit-runtime',true,'audit-admin') ON CONFLICT(app_id) DO UPDATE SET disabled=true")
        .execute(pool)
        .await?;
    let observed = async {
        let code = |e: crate::http::ApiError| anyhow::anyhow!(e.code);
        let prod = |rows: &Value| {
            rows.as_array().and_then(|rows| {
                rows.iter()
                    .find(|r| r["appId"] == "audit-runtime" && r["environment"] == "prod")
                    .cloned()
            })
        };
        let managed = prod(&crate::domain::managed_installations(s, admin).await.map_err(code)?)
            .context("disabled prod left the runtime list")?;
        let usable = prod(&crate::domain::installations(s, admin).await.map_err(code)?).is_some();
        let user_managed = crate::domain::managed_installations(s, user).await.map_err(code)?;
        let stop = submit(s, admin, "stop", "prod", None, None, "disabled-app-stop").await?;
        let stopped = finish(pool, stop).await?;
        let container = inst(pool, "prod").await?;
        let docker = runtime::inspect(container["runtimeContainer"].as_str().unwrap()).await?;
        let admin_reads = runtime::job(s, admin, stop).await.is_ok();
        let user_read = runtime::job(s, user, stop).await.err().map(|e| e.code);
        let start = submit(s, admin, "start", "prod", None, None, "disabled-app-start").await?;
        let started = finish(pool, start).await?;
        let running = inst(pool, "prod").await?;
        Ok::<_, anyhow::Error>(json!({
            "managed":{"appDisabled":managed["appDisabled"],"canOpen":managed["canOpen"],"canManage":managed["canManage"]},
            "usageListed":usable,"nonAdminList":user_managed,"stop":stopped,"stoppedContainerRunning":docker["State"]["Running"],
            "adminReadsJob":admin_reads,"useOnlyJobRead":user_read,"start":started,"runtimeAfterStart":running["runtimeStatus"],
        }))
    }
    .await;
    // Later cases expect an enabled app without the extra grant, whatever happened above.
    sqlx::query("DELETE FROM app_controls WHERE app_id='audit-runtime'")
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM grants WHERE user_id='audit-user' AND app_id='audit-runtime'")
        .execute(pool)
        .await?;
    let e = observed?;
    report(
        "company-disabled app stays in administrator runtime control",
        !before
            && e["managed"] == json!({"appDisabled":true,"canOpen":false,"canManage":true})
            && e["usageListed"] == false
            && e["nonAdminList"] == json!([])
            && e["stop"]["status"] == "succeeded"
            && e["stoppedContainerRunning"] == false
            && e["adminReadsJob"] == true
            && e["useOnlyJobRead"] == "forbidden"
            && e["start"]["status"] == "succeeded"
            && e["runtimeAfterStart"] == "running",
        json!({"useOnlyJobReadBeforeDisable":before,"observed":e}),
    );
    Ok(())
}
async fn prod_job(pool: &sqlx::PgPool) -> Result<Uuid> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM runtime_jobs WHERE app_id='audit-runtime' AND environment='prod' ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(pool)
    .await?)
}
fn worker_application_name(process: u32) -> String {
    format!("miy-audit-worker-{process}")
}

async fn worker_guard_pid(pool: &sqlx::PgPool, process: u32) -> Result<i32> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let pid = sqlx::query_scalar("SELECT a.pid FROM pg_locks l JOIN pg_stat_activity a ON a.pid=l.pid WHERE l.locktype='advisory' AND l.classid=0 AND l.objid=73490123 AND l.objsubid=1 AND l.granted AND l.database=(SELECT oid FROM pg_database WHERE datname=current_database()) AND a.application_name=$1")
                .bind(worker_application_name(process)).fetch_optional(pool).await?;
            if let Some(pid) = pid {
                return Ok(pid);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .context("worker did not acquire the isolated ownership lock")?
}

async fn blocked_build_recovery(pool: &sqlx::PgPool, process: u32) -> Result<i32> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let pid = sqlx::query_scalar("SELECT pid FROM pg_stat_activity WHERE datname=current_database() AND application_name=$1 AND state='active' AND wait_event_type='Lock' AND query LIKE 'SELECT * FROM app_builds WHERE status=''running''%' LIMIT 1")
                .bind(worker_application_name(process)).fetch_optional(pool).await?;
            if let Some(pid) = pid {
                return Ok(pid);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .context("worker recovery did not reach the held app_builds table lock")?
}

async fn start_during_recovery(s: &State, admin: &auth::Principal, key: &str) -> Result<Value> {
    tokio::time::timeout(Duration::from_secs(12), async {
        let id = submit(s, admin, "start", "prod", None, None, key).await?;
        let result = terminal(&s.pool, id).await?;
        ensure!(result["status"] == "succeeded", "{key}: {result}");
        Ok(result)
    })
    .await
    .context("runtime control was blocked by build recovery")?
}

// Real worker subprocesses, PostgreSQL locks and the existing owned production
// fixture. No substitute build implementation or worker scheduling hook is used.
async fn worker_recovery_boundaries(s: &State, admin: &auth::Principal) -> Result<()> {
    // Stop before measuring startup so Docker's normal stop grace is excluded.
    let stop = submit(
        s,
        admin,
        "stop",
        "prod",
        None,
        None,
        "recovery-prepare-prod",
    )
    .await?;
    ensure!(finish(&s.pool, stop).await?["status"] == "succeeded");
    let mut build_lock = s.pool.acquire().await?;
    build_lock.close_on_drop();
    ensure!(
        sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_lock(73490125)")
            .fetch_one(&mut *build_lock)
            .await?,
        "unexpected live build owner in the isolated fixture"
    );
    let build = Uuid::new_v4();
    ensure!(!crate::server_build::archive_path(build)?.exists());
    sqlx::query("INSERT INTO app_builds(id,app_id,actor,request_id,source_commit,archive_hash,size_bytes,platform,status,step,started_at) VALUES($1,'audit-runtime',$2,$3,$4,$5,1,$6,'running','validating_source',now())")
        .bind(build).bind(&admin.id).bind(Uuid::new_v4()).bind("a".repeat(40))
        .bind(crate::contract::hash(build.as_bytes()))
        .bind(crate::runtime_platform::server().context("unsupported fixture platform")?)
        .execute(&s.pool).await?;
    let mut first = worker(None, None)?;
    let first_process = first.id().context("worker process was not started")?;
    worker_guard_pid(&s.pool, first_process).await?;
    let control = start_during_recovery(s, admin, "start-with-held-build-lock").await?;
    let pending: String = sqlx::query_scalar("SELECT status FROM app_builds WHERE id=$1")
        .bind(build)
        .fetch_one(&s.pool)
        .await?;
    ensure!(
        pending == "running",
        "build recovery bypassed its ownership lock"
    );
    ensure!(
        sqlx::query_scalar::<_, bool>("SELECT pg_advisory_unlock(73490125)")
            .fetch_one(&mut *build_lock)
            .await?
    );
    drop(build_lock);
    let recovered: String = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let row = sqlx::query("SELECT status,error_code FROM app_builds WHERE id=$1")
                .bind(build)
                .fetch_one(&s.pool)
                .await?;
            if row.get::<String, _>("status") == "failed" {
                return Ok::<String, anyhow::Error>(row.get("error_code"));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .context("build recovery was skipped after its lock became available")??;
    ensure!(
        recovered == "source_validation_failed",
        "unexpected recovery failure code: {recovered}"
    );
    ensure!(
        tokio::process::Command::new("/bin/kill")
            .args(["-TERM", "--", &first_process.to_string()])
            .status()
            .await?
            .success()
    );
    ensure!(
        tokio::time::timeout(Duration::from_secs(8), first.wait())
            .await??
            .success()
    );
    report(
        "held build ownership does not block control; recovery resumes when released",
        true,
        json!({"controlJob":control,"buildStatusWhileLocked":pending,"recoveredErrorCode":recovered,"workerPoolConnections":10}),
    );

    let stop = submit(
        s,
        admin,
        "stop",
        "prod",
        None,
        None,
        "table-lock-prepare-prod",
    )
    .await?;
    ensure!(finish(&s.pool, stop).await?["status"] == "succeeded");
    let mut table_lock = s.pool.begin().await?;
    sqlx::query("LOCK TABLE app_builds IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *table_lock)
        .await?;
    let mut blocked = worker(None, None)?;
    let blocked_process = blocked.id().context("worker process was not started")?;
    let guard_pid = worker_guard_pid(&s.pool, blocked_process).await?;
    let recovery_pid = blocked_build_recovery(&s.pool, blocked_process).await?;
    ensure!(
        guard_pid != recovery_pid,
        "recovery reused the ownership connection"
    );
    let control = start_during_recovery(s, admin, "start-with-blocked-build-recovery").await?;
    // Recheck every ownership condition in the terminating statement. Only this
    // subprocess's global guard in this disposable database may be terminated.
    let terminated: bool = sqlx::query_scalar("SELECT pg_terminate_backend(a.pid) FROM pg_locks l JOIN pg_stat_activity a ON a.pid=l.pid WHERE a.pid=$1 AND a.application_name=$2 AND a.datname=current_database() AND l.locktype='advisory' AND l.classid=0 AND l.objid=73490123 AND l.objsubid=1 AND l.granted AND l.database=(SELECT oid FROM pg_database WHERE datname=current_database())")
        .bind(guard_pid).bind(worker_application_name(blocked_process)).fetch_one(&s.pool).await?;
    ensure!(
        terminated,
        "isolated worker ownership connection was not terminated"
    );
    let exit = tokio::time::timeout(Duration::from_secs(8), blocked.wait())
        .await
        .context("worker did not exit after losing ownership during recovery")??;
    ensure!(
        !exit.success(),
        "worker ownership loss was reported as success"
    );
    let mut successor = worker(None, None)?;
    let successor_process = successor.id().context("successor worker was not started")?;
    worker_guard_pid(&s.pool, successor_process).await?;
    blocked_build_recovery(&s.pool, successor_process).await?;
    let successor_control =
        start_during_recovery(s, admin, "successor-start-with-blocked-recovery").await?;
    report(
        "blocked recovery does not delay ownership loss or successor control",
        true,
        json!({"controlJob":control,"successorControlJob":successor_control,"recoverySqlObservedWaiting":true,"ownershipLossExit":exit.code(),"tableLockStillHeld":true}),
    );

    // Exercise shutdown while the successor still holds BUILD_LOCK and its
    // recovery query is blocked. Dropping those futures must release both locks.
    let signal = tokio::process::Command::new("/bin/kill")
        .args(["-TERM", "--", &successor_process.to_string()])
        .status()
        .await?;
    ensure!(
        signal.success(),
        "could not signal the owned worker subprocess"
    );
    let exit = tokio::time::timeout(Duration::from_secs(8), successor.wait())
        .await
        .context("SIGTERM did not stop the worker during blocked recovery")??;
    ensure!(exit.success(), "worker SIGTERM was not a clean exit");
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_locks WHERE locktype='advisory' AND classid=0 AND objid IN (73490123,73490125) AND objsubid=1 AND granted AND database=(SELECT oid FROM pg_database WHERE datname=current_database())")
        .fetch_one(&s.pool).await?;
    ensure!(
        remaining == 0,
        "worker retained ownership or build lock after shutdown"
    );
    table_lock.rollback().await?;
    report(
        "SIGTERM cancels blocked recovery and releases worker and build ownership",
        true,
        json!({"workerExit":exit.code(),"remainingAdvisoryLocks":remaining,"tableLockReleased":true}),
    );
    Ok(())
}

async fn deployed(s: &State, p: &auth::Principal, image: &str, key: &str) -> Result<Value> {
    let id = submit(s, p, "deploy", "dev", Some(image), None, key).await?;
    let result = finish(&s.pool, id).await?;
    ensure!(result["status"] == "succeeded", "{key}: {result}");
    inst(&s.pool, "dev").await
}

async fn accept_and_promote(
    s: &State,
    dev: &auth::Principal,
    admin: &auth::Principal,
    candidate: &Value,
    key: &str,
) -> Result<Value> {
    let release = uuid(&candidate["releaseId"]);
    runtime::check_release(
        s,
        dev,
        "audit-runtime",
        runtime::ReleaseCheck {
            release_id: release,
            note: "한글".repeat(1000),
            checks: vec![],
        },
    )
    .await
    .map_err(|e| anyhow::anyhow!(e.code))?;
    let id = submit(s, admin, "promote", "prod", None, Some(release), key).await?;
    finish(&s.pool, id).await
}

async fn official_switch_on_restart(s: &State, image: &str) -> Result<()> {
    let app = "audit-official-switch";
    let pool = &s.pool;
    sqlx::query("INSERT INTO apps(id,name) VALUES($1,'Isolated company switch')")
        .bind(app)
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO official_apps(app_id,default_install) VALUES($1,true)")
        .bind(app)
        .execute(pool)
        .await?;
    let expected = crate::runtime_preflight::snapshot(pool, app, "dev")
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    ensure!(expected.official_app_disabled == Some(false));
    let queue = "INSERT INTO runtime_jobs(id,app_id,environment,actor,action,image_id,idempotency_key,input_hash,status,expected_state,expected_checked_at)
                 VALUES($1,$2,'dev','audit-admin','deploy',$3,$1::text,'fixture','running',$4,now())";
    let interrupted = Uuid::new_v4();
    sqlx::query(queue)
        .bind(interrupted)
        .bind(app)
        .bind(image)
        .bind(serde_json::to_value(expected)?)
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO app_controls(app_id,disabled) VALUES($1,true)")
        .bind(app)
        .execute(pool)
        .await?;
    runtime::recover(pool).await?;
    let blocked = finish(pool, interrupted).await?;

    // A developer who explicitly reviewed the *already disabled* application
    // can still manage dev. This synthetic image has no official build receipt,
    // so its job reaches the ordinary image gate without touching Docker.
    let disabled = crate::runtime_preflight::snapshot(pool, app, "dev")
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    ensure!(disabled.official_app_disabled == Some(true));
    let manual = Uuid::new_v4();
    sqlx::query(queue)
        .bind(manual)
        .bind(app)
        .bind(image)
        .bind(serde_json::to_value(disabled)?)
        .execute(pool)
        .await?;
    runtime::recover(pool).await?;
    let reviewed = finish(pool, manual).await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM installations WHERE app_id=$1")
        .bind(app)
        .fetch_one(pool)
        .await?;
    let passed = blocked["errorCode"] == "state_changed"
        && reviewed["errorCode"] == "server_build_required"
        && count == 0;
    report(
        "a recovered official deployment rechecks the company switch after its initial preflight",
        passed,
        json!({"changedAfterPreflight":blocked,"reviewedWhileDisabled":reviewed,"installations":count}),
    );
    ensure!(
        passed,
        "recovered official deployment failed to enforce reviewed company state"
    );
    Ok(())
}

async fn lost_deployment_acknowledgements(
    s: &State,
    p: &auth::Principal,
    image: &str,
) -> Result<()> {
    for stage in ["before_stop", "before_start", "after_start"] {
        let before = inst(&s.pool, "dev").await?;
        let name = before["runtimeContainer"].as_str().unwrap();
        let original = runtime::inspect(name).await?;
        ensure!(original["State"]["Running"] == true);
        let id = submit(
            s,
            p,
            "deploy",
            "dev",
            Some(image),
            None,
            &format!("lost-ack-{stage}"),
        )
        .await?;
        *DEPLOY_ACK_LOSS.lock().unwrap() = Some((id, stage));
        let failed = finish(&s.pool, id).await?;
        ensure!(
            DEPLOY_ACK_LOSS.lock().unwrap().take().is_none(),
            "ack loss was not reached"
        );
        ensure!(
            failed["status"] == "failed",
            "ack-loss job should not claim success"
        );
        let at_failure = runtime::inspect(name).await?;
        // Exercise both subsequent reconciliation and worker recovery. Neither
        // may remove/stop a container merely because the write result was unknown.
        runtime::reconcile(&s.pool).await?;
        runtime::recover(&s.pool).await?;
        runtime::reconcile(&s.pool).await?;
        let after = runtime::inspect(name).await?;
        let current = inst(&s.pool, "dev").await?;
        let expected_running = stage != "before_start";
        let preserved = after["Id"] == at_failure["Id"]
            && after["State"]["Running"] == expected_running
            && after["State"]["StartedAt"] == at_failure["State"]["StartedAt"]
            && after["State"]["FinishedAt"] == at_failure["State"]["FinishedAt"]
            && current["desiredState"] == "running"
            && current["runtimeStatus"]
                == if expected_running {
                    "running"
                } else {
                    "stopped"
                }
            && (stage != "before_stop"
                || (after["Id"] == original["Id"] && current["releaseId"] == before["releaseId"]));
        report(
            &format!("lost deployment acknowledgement {stage} preserves the observed container"),
            preserved,
            json!({"job":failed,"installation":current,"sameContainerAfterReconcile":after["Id"]==at_failure["Id"],"running":after["State"]["Running"]}),
        );
        ensure!(
            preserved,
            "reconciliation changed an uncertain deployment's container"
        );
        if !expected_running {
            let start = submit(s, p, "start", "dev", None, None, "start-after-lost-ack").await?;
            ensure!(finish(&s.pool, start).await?["status"] == "succeeded");
        }
        runtime_health::scan(&s.pool, &runtime_health::client()?).await?;
        ensure!(inst(&s.pool, "dev").await?["healthStatus"] == "healthy");
    }
    Ok(())
}
fn worker(failpoint: Option<&str>, crash_remove: Option<&str>) -> Result<tokio::process::Child> {
    let mut c = tokio::process::Command::new(std::env::current_exe()?);
    c.args([
        "--exact",
        "runtime_regression::worker_child",
        "--ignored",
        "--nocapture",
    ])
    .kill_on_drop(true)
    .env_remove("MIY_FAILPOINT")
    .env_remove("AUDIT_CRASH_REMOVE");
    if let Some(f) = failpoint {
        c.env("MIY_FAILPOINT", f);
    }
    if let Some(n) = crash_remove {
        c.env("AUDIT_CRASH_REMOVE", n);
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root().join("evidence/worker.log"))?;
    c.stdout(log.try_clone()?).stderr(log);
    Ok(c.spawn()?)
}
async fn terminal(pool: &sqlx::PgPool, id: Uuid) -> Result<Value> {
    for _ in 0..300 {
        let j = job(pool, id).await?;
        if j["status"] == "succeeded" || j["status"] == "failed" {
            return Ok(j);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    anyhow::bail!("job timed out")
}
#[tokio::test]
#[ignore = "owned audit worker subprocess only"]
async fn worker_child() -> Result<()> {
    ensure!(
        root().join("private-env.json").exists(),
        "audit env required"
    );
    unsafe {
        std::env::set_var("AUDIT_WORKER_PID", std::process::id().to_string());
    }
    let options = std::env::var("DATABASE_URL")?
        .parse::<sqlx::postgres::PgConnectOptions>()?
        .application_name(&worker_application_name(std::process::id()));
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await?;
    crate::worker::run(pool).await
}

#[tokio::test]
#[ignore = "isolated real PostgreSQL and Docker; run only through audit runner"]
async fn isolated_runtime_regression() -> Result<()> {
    let cfg: Value = serde_json::from_slice(&std::fs::read(root().join("config.json"))?)?;
    ensure!(std::env::var("MIY_DATABASE_CONTAINER")? == cfg["databaseContainer"].as_str().unwrap());
    ensure!(std::env::var("DATABASE_URL")?.ends_with("/miy_audit_core"));
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(24)
        .connect(&std::env::var("DATABASE_URL")?)
        .await?;
    let migration = crate::browser_boundary_migration_regression::run(&pool).await?;
    suite(
        "migration",
        Ok(migration),
        json!({"suite":"migration","storage":"fresh isolated PostgreSQL and independent app database","fromSchema":19,"toSchema":22}),
    );
    sqlx::migrate!("../../migrations/core").run(&pool).await?;
    sqlx::query("INSERT INTO users(id,name,admin) VALUES('audit-admin','Synthetic admin',true),('audit-dev','developer',false),('audit-user','Synthetic user',false) ON CONFLICT (id) DO NOTHING").execute(&pool).await?;
    // Only OIDC discovery metadata is a fixture. This run does not claim OAuth verification.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    let issuer = origin.clone();
    let meta = json!({"issuer":issuer,"authorization_endpoint":format!("{issuer}/authorize"),"token_endpoint":format!("{issuer}/token"),"introspection_endpoint":format!("{issuer}/introspect"),"jwks_uri":format!("{issuer}/jwks"),"end_session_endpoint":format!("{issuer}/logout")});
    let app = axum::Router::new()
        .route(
            "/.well-known/openid-configuration",
            axum::routing::get(move || {
                let m = meta.clone();
                async move { axum::Json(m) }
            }),
        )
        .route(
            "/jwks",
            axum::routing::get(|| async { axum::Json(json!({"keys":[]})) }),
        );
    // The same loopback fixture records the identity administration requests of
    // account links; it is a stand-in, not an identity provider.
    let (accounts_fixture, accounts_identity) = crate::accounts_regression::fixture();
    let app = app.merge(accounts_fixture);
    let oidc = tokio::spawn(async move { axum::serve(listener, app).await });
    unsafe {
        std::env::set_var("MIY_ISSUER", &origin);
        std::env::set_var("MIY_WEB_SECRET", "synthetic");
        std::env::set_var("MIY_RESOURCE_SECRET", "synthetic");
        std::env::set_var("MIY_IDENTITY_ADMIN_URL", &origin);
        std::env::set_var("MIY_ACCOUNTS_SECRET", crate::accounts_regression::SECRET);
    }
    let api_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let api_origin = format!("http://{}", api_listener.local_addr()?);
    let console_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let console_origin = format!("http://{}", console_listener.local_addr()?);
    let dev_portal_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let dev_portal_origin = format!("http://{}", dev_portal_listener.local_addr()?);
    // App frame origins are port-pool names sent as Host to one frame listener.
    let frame_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let frame_address = format!("http://{}", frame_listener.local_addr()?);
    unsafe {
        std::env::set_var("MIY_APP_FRAME_ORIGIN", "http://127.0.0.1:{port}");
        std::env::set_var("MIY_APP_FRAME_PORTS", "47100-47399");
        std::env::set_var("MIY_ORIGIN", &api_origin);
        std::env::set_var("MIY_CONSOLE_ORIGIN", &console_origin);
        std::env::set_var("MIY_DEV_PORTAL_ORIGIN", &dev_portal_origin);
        std::env::set_var("MIY_DEV_LOGIN", "1");
        std::env::set_var("MIY_DEV_ORIGIN", &api_origin);
    }
    let runtime_dir = tempfile::tempdir()?;
    std::fs::write(
        runtime_dir.path().join("index.html"),
        "<html><head></head><body>Isolated frame runtime</body></html>",
    )?;
    let mut auth = auth::Auth::new().await?;
    auth.frames.runtime_dir = Some(runtime_dir.path().to_owned());
    let s = State {
        pool: pool.clone(),
        auth: Arc::new(auth),
        artifacts: root().join("artifacts"),
    };
    let api_router = crate::http::portal_router(s.clone(), api_listener.local_addr()?);
    let api_server = tokio::spawn(async move { axum::serve(api_listener, api_router).await });
    let console_router = crate::http::router_for(s.clone(), auth::BrowserPurpose::Console);
    let console_server =
        tokio::spawn(async move { axum::serve(console_listener, console_router).await });
    let dev_portal_router = crate::http::router_for(s.clone(), auth::BrowserPurpose::DevPortal);
    let dev_portal_server =
        tokio::spawn(async move { axum::serve(dev_portal_listener, dev_portal_router).await });
    let frame_router = crate::app_frames::router(s.clone());
    let frame_server = tokio::spawn(async move { axum::serve(frame_listener, frame_router).await });
    let admin = actor("audit-admin");
    let dev = actor("audit-dev");
    let ordinary = actor("audit-user");
    domain::create_app(
        &s,
        &admin,
        domain::NewApp {
            id: "audit-runtime".into(),
            name: "Isolated runtime probe".into(),
        },
    )
    .await
    .map_err(|e| anyhow::anyhow!(e.code))?;
    sqlx::query("INSERT INTO grants VALUES('audit-dev','audit-runtime','dev','develop')")
        .execute(&pool)
        .await?;
    let image = |name: &str| cfg["images"][name]["id"].as_str().unwrap().to_owned();
    let first = image("v1");
    // An image the server did not build is refused before any job exists, in the plan
    // and at submission, and by the worker for a job an earlier server had queued.
    let plan = crate::runtime_preflight::inspect(
        &s,
        &dev,
        "audit-runtime",
        serde_json::from_value(json!({"target":{"appId":"audit-runtime","environment":"dev"},"action":"deploy","imageId":first}))?,
    )
    .await
    .map_err(|e| anyhow::anyhow!(e.code))?;
    let plan = serde_json::to_value(plan)?;
    let unbuilt = runtime::request(
        &s,
        &dev,
        "audit-runtime",
        req("deploy", "dev", Some(&first), None, "unbuilt"),
    )
    .await;
    let queued = Uuid::new_v4();
    sqlx::query("INSERT INTO runtime_jobs(id,app_id,environment,actor,action,image_id,idempotency_key,input_hash) VALUES($1,'audit-runtime','dev','audit-dev','deploy',$2,'queued-before-server-builds','fixture')")
        .bind(queued)
        .bind(&first)
        .execute(&pool)
        .await?;
    let refused = finish(&pool, queued).await?;
    let untouched: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM installations)+(SELECT count(*) FROM releases)",
    )
    .fetch_one(&pool)
    .await?;
    sqlx::query("DELETE FROM runtime_jobs WHERE id=$1")
        .bind(queued)
        .execute(&pool)
        .await?;
    report(
        "an image without a succeeded server build of the app is refused in the plan, at submission and by the worker",
        plan["canSubmit"] == false
            && plan["checks"].as_array().is_some_and(|checks| {
                checks.iter().any(|check| {
                    check["name"] == "image"
                        && check["status"] == "failed"
                        && check["code"] == "server_build_required"
                })
            })
            && unbuilt
                .as_ref()
                .err()
                .is_some_and(|e| e.code == "server_build_required")
            && refused["status"] == "failed"
            && refused["errorCode"] == "server_build_required"
            && untouched == 0,
        json!({"plan":plan["checks"],"submission":unbuilt.err().map(|e|e.code),"queuedJob":refused,"installationsAndReleases":untouched}),
    );
    // Another app's build of the same image does not make it this app's build.
    for name in cfg["images"].as_object().context("images")?.keys() {
        server_built(
            &pool,
            "audit-runtime",
            "audit-admin",
            &image(name),
            cfg["images"][name]["version"]
                .as_str()
                .context("fixture image version")?,
        )
        .await?;
    }
    let denied = runtime::request(
        &s,
        &ordinary,
        "audit-runtime",
        req("deploy", "dev", Some(&first), None, "denied"),
    )
    .await;
    report(
        "unauthorized runtime request creates no job",
        denied.is_err()
            && sqlx::query_scalar::<_, i64>("SELECT count(*) FROM runtime_jobs")
                .fetch_one(&pool)
                .await?
                == 0,
        json!({"error":denied.err().map(|e|e.code)}),
    );
    let futures = (0..16).map(|_| {
        runtime::request(
            &s,
            &dev,
            "audit-runtime",
            req("deploy", "dev", Some(&first), None, "same-request"),
        )
    });
    let results = futures_util::future::join_all(futures).await;
    let ids: std::collections::BTreeSet<_> = results
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .map(|v| v["id"].to_string())
        .collect();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM runtime_jobs")
        .fetch_one(&pool)
        .await?;
    report(
        "16 concurrent duplicate submissions coalesce",
        results.iter().all(|r| r.is_ok()) && ids.len() == 1 && count == 1,
        json!({"uniqueIds":ids.len(),"rows":count}),
    );
    let conflict = runtime::request(
        &s,
        &dev,
        "audit-runtime",
        req("stop", "dev", None, None, "same-request"),
    )
    .await;
    report(
        "same key different input conflicts",
        conflict
            .as_ref()
            .err()
            .is_some_and(|e| e.code == "idempotency_conflict"),
        json!({"error":conflict.err().map(|e|e.code)}),
    );
    let id = uuid(&results[0].as_ref().unwrap()["id"]);
    let j = finish(&pool, id).await?;
    ensure!(j["status"] == "succeeded", "initial deploy {j}");
    let initial = inst(&pool, "dev").await?;
    let dev_id = uuid(&initial["id"]);
    let release = uuid(&initial["releaseId"]);
    let docker = runtime::inspect(initial["runtimeContainer"].as_str().unwrap()).await?;
    let mut devdb = db(&pool, dev_id, true).await?;
    let migration_context = "SELECT environment, installation_id FROM app.migration_context";
    ensure!(
        sqlx::query_as::<_, (String, Uuid)>(migration_context)
            .fetch_one(&mut devdb)
            .await?
            == ("dev".to_owned(), dev_id),
        "wrong dev migration context"
    );
    devdb
        .execute("INSERT INTO app.records VALUES(1,'dev-retained')")
        .await?;
    let original_database = retained_database(&pool, dev_id).await?;
    ensure!(original_database["marker"] == "dev-retained");
    report(
        "real Docker deployment and resource configuration",
        docker["Image"] == first
            && initial["runtimeImage"] == first
            && docker["HostConfig"]["Memory"] == 268435456_i64
            && docker["HostConfig"]["NanoCpus"] == 1000000000_i64
            && docker["HostConfig"]["ReadonlyRootfs"] == true
            && docker["Config"]["User"] == "10001:10001"
            && docker["HostConfig"]["PidsLimit"] == 128,
        json!({"installation":initial,"containerImage":docker["Image"],"memory":docker["HostConfig"]["Memory"],"nanoCpus":docker["HostConfig"]["NanoCpus"],"pidsLimit":docker["HostConfig"]["PidsLimit"],"user":docker["Config"]["User"]}),
    );
    // Installations prepared before per-role caps receive them when a runner starts.
    let (runtime_role, migration_role): (String, String) = sqlx::query_as(
        "SELECT runtime_role, migration_role FROM db_resources WHERE installation_id=$1",
    )
    .bind(dev_id)
    .fetch_one(&pool)
    .await?;
    let mut provision =
        sqlx::PgConnection::connect(&std::env::var("PROVISION_DATABASE_URL")?).await?;
    for role in [&runtime_role, &migration_role] {
        provision
            .execute(format!("ALTER ROLE {role} CONNECTION LIMIT -1").as_str())
            .await?;
    }
    let changed = crate::worker::apply_connection_limits(&pool).await?;
    let limits: Vec<i32> = sqlx::query_scalar(
        "SELECT rolconnlimit FROM pg_roles WHERE rolname = ANY($1) ORDER BY rolname = $2 DESC",
    )
    .bind(vec![runtime_role.clone(), migration_role.clone()])
    .bind(&runtime_role)
    .fetch_all(&pool)
    .await?;
    let repeated = crate::worker::apply_connection_limits(&pool).await?;
    provision.close().await?;
    report(
        "existing installations receive role connection limits when a runner starts",
        changed == 2 && limits == [6, 2] && repeated == 0,
        json!({"changed":changed,"limits":limits,"repeated":repeated}),
    );
    let restart = submit(
        &s,
        &dev,
        "restart",
        "dev",
        None,
        None,
        "restart-imported-image",
    )
    .await?;
    let restarted = finish(&pool, restart).await?;
    runtime::reconcile(&pool).await?;
    runtime_health::scan(&pool, &runtime_health::client()?).await?;
    let after_restart = inst(&pool, "dev").await?;
    report(
        "imported original identity survives restart, reconciliation and health checks",
        restarted["status"] == "succeeded"
            && after_restart["runtimeImage"] == first
            && after_restart["runtimeStatus"] == "running"
            && after_restart["healthStatus"] == "healthy",
        json!({"job":restarted,"installation":after_restart,"imageId":first}),
    );
    // Planning is a read: no runtime/job/installation mutation, and observations do not change a control revision.
    let before_plan = crate::runtime_preflight::snapshot(&pool, "audit-runtime", "dev")
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    let before_jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM runtime_jobs")
        .fetch_one(&pool)
        .await?;
    let input = serde_json::from_value(
        json!({"target":{"appId":"audit-runtime","environment":"dev"},"action":"stop"}),
    )?;
    let plan = crate::runtime_preflight::inspect(&s, &dev, "audit-runtime", input)
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    let after_jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM runtime_jobs")
        .fetch_one(&pool)
        .await?;
    let after_plan = crate::runtime_preflight::snapshot(&pool, "audit-runtime", "dev")
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    report(
        "preflight creates no job and changes no installation",
        before_jobs == after_jobs
            && serde_json::to_value(&before_plan)? == serde_json::to_value(&after_plan)?,
        json!({"plan":plan,"jobCount":after_jobs}),
    );
    runtime_health::record(&pool, dev_id, runtime_health::Observation::Healthy).await?;
    let observed = crate::runtime_preflight::snapshot(&pool, "audit-runtime", "dev")
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    report(
        "health observations do not invalidate a control revision",
        crate::runtime_contract::compare_expected(&before_plan, &observed).is_ok(),
        json!({"expected":before_plan,"current":observed}),
    );
    sqlx::query("UPDATE installations SET db_status='provisioning' WHERE id=$1")
        .bind(dev_id)
        .execute(&pool)
        .await?;
    sqlx::query("UPDATE installations SET db_status='ready' WHERE id=$1")
        .bind(dev_id)
        .execute(&pool)
        .await?;
    let mut stale = req("stop", "dev", None, None, "stale-preflight");
    stale.expected_state = Some(before_plan);
    let refused = runtime::request(&s, &dev, "audit-runtime", stale).await;
    report(
        "stale preflight is rejected before job creation",
        refused
            .as_ref()
            .err()
            .is_some_and(|e| e.code == "state_changed")
            && sqlx::query_scalar::<_, i64>("SELECT count(*) FROM runtime_jobs")
                .fetch_one(&pool)
                .await?
                == after_jobs,
        json!({"error":refused.err().map(|e|e.code)}),
    );
    let mut checked = req("stop", "dev", None, None, "worker-rechecks-state");
    checked.expected_state = Some(
        crate::runtime_preflight::snapshot(&pool, "audit-runtime", "dev")
            .await
            .map_err(|e| anyhow::anyhow!(e.code))?,
    );
    let accepted = runtime::request(&s, &dev, "audit-runtime", checked)
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    sqlx::query("UPDATE installations SET db_status='provisioning' WHERE id=$1")
        .bind(dev_id)
        .execute(&pool)
        .await?;
    sqlx::query("UPDATE installations SET db_status='ready' WHERE id=$1")
        .bind(dev_id)
        .execute(&pool)
        .await?;
    let rejected_job = finish(&pool, uuid(&accepted["id"])).await?;
    let still_running = runtime::inspect(initial["runtimeContainer"].as_str().unwrap()).await?;
    report(
        "worker rechecks expected state before container changes",
        rejected_job["status"] == "failed"
            && rejected_job["errorCode"] == "state_changed"
            && still_running["State"]["Running"] == true,
        json!({"job":rejected_job,"originalContainerRunning":true}),
    );
    let unaccepted = runtime::request(
        &s,
        &admin,
        "audit-runtime",
        req("promote", "prod", None, Some(release), "unaccepted"),
    )
    .await;
    report(
        "unaccepted production promotion rejected",
        unaccepted
            .as_ref()
            .err()
            .is_some_and(|e| e.code == "release_not_tested_in_dev"),
        json!({"error":unaccepted.err().map(|e|e.code)}),
    );
    sqlx::query("UPDATE apps SET dev_icon_key='calendar' WHERE id='audit-runtime'")
        .execute(&pool)
        .await?;
    runtime::check_release(
        &s,
        &dev,
        "audit-runtime",
        runtime::ReleaseCheck {
            release_id: release,
            note: "Synthetic lifecycle probe; not business acceptance".into(),
            checks: vec![],
        },
    )
    .await
    .map_err(|e| anyhow::anyhow!(e.code))?;
    let (revoked_wait, evidence) = acceptance_lock_revocation(&s, release).await?;
    report(
        "test acceptance rechecks its developer after waiting for the runtime lock",
        revoked_wait,
        evidence,
    );
    sqlx::query("INSERT INTO grants VALUES('audit-dev','audit-runtime','prod','develop')")
        .execute(&pool)
        .await?;
    let wrong_perm = runtime::request(
        &s,
        &dev,
        "audit-runtime",
        req("promote", "prod", None, Some(release), "dev-only"),
    )
    .await;
    report(
        "prod develop permission cannot promote",
        wrong_perm.is_err(),
        json!({"error":wrong_perm.err().map(|e|e.code)}),
    );
    // Acceptance does not stand in for the build: a release whose image the server did
    // not build (one uploaded before server-only builds) stays out of prod.
    sqlx::query(
        "UPDATE app_builds SET status='failed' WHERE app_id='audit-runtime' AND image_id=$1",
    )
    .bind(&first)
    .execute(&pool)
    .await?;
    let plan = crate::runtime_preflight::inspect(
        &s,
        &admin,
        "audit-runtime",
        serde_json::from_value(json!({"target":{"appId":"audit-runtime","environment":"prod"},"action":"promote","releaseId":release}))?,
    )
    .await
    .map_err(|e| anyhow::anyhow!(e.code))?;
    let plan = serde_json::to_value(plan)?;
    let unbuilt_release = runtime::request(
        &s,
        &admin,
        "audit-runtime",
        req("promote", "prod", None, Some(release), "unbuilt-release"),
    )
    .await;
    sqlx::query(
        "UPDATE app_builds SET status='succeeded' WHERE app_id='audit-runtime' AND image_id=$1",
    )
    .bind(&first)
    .execute(&pool)
    .await?;
    let check = |name: &str| {
        plan["checks"]
            .as_array()
            .and_then(|checks| checks.iter().find(|check| check["name"] == name))
            .cloned()
            .unwrap_or_default()
    };
    report(
        "an accepted release whose image the server did not build cannot be promoted",
        plan["canSubmit"] == false
            && check("releaseAcceptance")["status"] == "passed"
            && check("image")["code"] == "server_build_required"
            && unbuilt_release
                .as_ref()
                .err()
                .is_some_and(|e| e.code == "server_build_required")
            && sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM installations WHERE environment='prod'",
            )
            .fetch_one(&pool)
            .await?
                == 0,
        json!({"plan":plan["checks"],"submission":unbuilt_release.err().map(|e|e.code)}),
    );
    sqlx::query("UPDATE apps SET dev_icon_key='puzzle' WHERE id='audit-runtime'")
        .execute(&pool)
        .await?;
    let pid = submit(
        &s,
        &admin,
        "promote",
        "prod",
        None,
        Some(release),
        "prod-first",
    )
    .await?;
    let pj = finish(&pool, pid).await?;
    ensure!(pj["status"] == "succeeded", "prod {pj}");
    let prod = inst(&pool, "prod").await?;
    ensure!(sqlx::query_scalar::<_,Option<String>>("SELECT promoted_icon_key FROM installations WHERE app_id='audit-runtime' AND environment='prod'").fetch_one(&pool).await?.as_deref()==Some("calendar"), "promotion lost the icon captured at acceptance");

    let prod_container = runtime::inspect(prod["runtimeContainer"].as_str().unwrap()).await?;
    let mut proddb = db(&pool, uuid(&prod["id"]), true).await?;
    ensure!(
        sqlx::query_as::<_, (String, Uuid)>(migration_context)
            .fetch_one(&mut proddb)
            .await?
            == ("prod".to_owned(), uuid(&prod["id"])),
        "wrong prod migration context"
    );
    let prodcount: i64 = sqlx::query_scalar("SELECT count(*) FROM app.records")
        .fetch_one(&mut proddb)
        .await?;
    proddb
        .execute("INSERT INTO app.records VALUES(1,'prod-retained')")
        .await?;
    report(
        "exact image promotion and independent prod data",
        prod["runtimeImage"] == initial["runtimeImage"]
            && prod_container["Image"] == first
            && prod["releaseId"] == initial["releaseId"]
            && prod["id"] != initial["id"]
            && prodcount == 0,
        json!({"dev":initial,"prod":prod,"containerImage":prod_container["Image"],"initialProdRows":prodcount}),
    );
    disabled_app_runtime_control(&s, &admin, &ordinary).await?;
    let (requeued, evidence) = recovered_database_jobs(&s).await?;
    report(
        "interrupted deployment children and superseded fixture jobs cannot independently change an active installation",
        requeued,
        evidence,
    );
    let (held, evidence) = decided_write_holds_its_actor(&s).await?;
    report(
        "a decided write holds its actor's account until it commits",
        held,
        evidence,
    );
    let ddl = devdb.execute("CREATE TABLE app.forbidden(id int)").await;
    let history = devdb.execute("DELETE FROM app._sqlx_migrations").await;
    report(
        "runtime DB role cannot DDL or edit migration history",
        ddl.is_err() && history.is_err(),
        json!({"ddlDenied":ddl.is_err(),"historyDenied":history.is_err()}),
    );
    // Accepted queued job must honor later revocation before it touches the container.
    let revoke = submit(
        &s,
        &dev,
        "stop",
        "dev",
        None,
        None,
        "revoke-before-execution",
    )
    .await?;
    sqlx::query("DELETE FROM grants WHERE user_id='audit-dev' AND environment='dev'")
        .execute(&pool)
        .await?;
    let rj = finish(&pool, revoke).await?;
    let after = runtime::inspect(initial["runtimeContainer"].as_str().unwrap()).await?;
    report(
        "queued authority revoked before execution",
        rj["errorCode"] == "permission_revoked" && after["State"]["Running"] == true,
        rj,
    );
    sqlx::query("INSERT INTO grants VALUES('audit-dev','audit-runtime','dev','develop')")
        .execute(&pool)
        .await?;
    for (variant, key) in [
        ("wrong-app", "wrong-app"),
        ("v1-conflict", "immutable-version"),
    ] {
        let id = if variant == "v1-conflict" {
            let candidate = image(variant);
            let plan = crate::runtime_preflight::inspect(
                &s, &dev, "audit-runtime",
                serde_json::from_value(json!({"target":{"appId":"audit-runtime","environment":"dev"},"action":"deploy","imageId":candidate}))?,
            ).await.map_err(|e| anyhow::anyhow!(e.code))?;
            let mut request = req("deploy", "dev", Some(&candidate), None, key);
            request.expected_state = Some(plan.expected_state.clone());
            let rejected = runtime::request(&s, &dev, "audit-runtime", request).await;
            report(
                "same-version image substitution rejected before queuing",
                !plan.can_submit
                    && plan.checks.iter().any(|c| {
                        c.code
                            == Some(crate::runtime_contract::FailureCode::ImmutableReleaseConflict)
                    })
                    && rejected
                        .as_ref()
                        .err()
                        .is_some_and(|e| e.code == "immutable_release_conflict"),
                json!({"checks":plan.checks,"submission":rejected.err().map(|e| e.code)}),
            );
            // Also exercise the worker with a job already in the queue at upgrade.
            let id = Uuid::new_v4();
            sqlx::query("INSERT INTO runtime_jobs(id,app_id,environment,actor,action,image_id,idempotency_key,input_hash,expected_state) VALUES($1,'audit-runtime','dev','audit-dev','deploy',$2,'queued-before-version-check','fixture',$3)")
                .bind(id).bind(candidate).bind(serde_json::to_value(plan.expected_state)?).execute(&pool).await?;
            id
        } else {
            submit(&s, &dev, "deploy", "dev", Some(&image(variant)), None, key).await?
        };
        let j = finish(&pool, id).await?;
        let after = runtime::inspect(initial["runtimeContainer"].as_str().unwrap()).await?;
        report(
            key,
            j["status"] == "failed"
                && (variant != "v1-conflict" || j["errorCode"] == "immutable_release_conflict")
                && after["Id"] == docker["Id"]
                && after["State"]["Running"] == true,
            json!({"job":j,"oldContainerPreserved":after["Id"]==docker["Id"]}),
        );
    }
    let hash: String = sqlx::query_scalar("SELECT artifact_hash FROM releases WHERE id=$1")
        .bind(release)
        .fetch_one(&pool)
        .await?;
    let asset = s.artifacts.join(hash).join("ui/entry.js");
    let original = std::fs::read(&asset)?;
    std::fs::write(&asset, b"tampered")?;
    let id = submit(
        &s,
        &dev,
        "deploy",
        "dev",
        Some(&first),
        None,
        "tampered-artifact",
    )
    .await?;
    let j = finish(&pool, id).await?;
    std::fs::write(&asset, original)?;
    let after = runtime::inspect(initial["runtimeContainer"].as_str().unwrap()).await?;
    report(
        "stored artifact tampering rejected before old app stop",
        j["status"] == "failed" && after["Id"] == docker["Id"] && after["State"]["Running"] == true,
        j,
    );
    lost_deployment_acknowledgements(&s, &dev, &first).await?;
    official_switch_on_restart(&s, &first).await?;
    let same_schema = deployed(&s, &dev, &image("health-same"), "same-schema-candidate").await?;
    let rejected =
        accept_and_promote(&s, &dev, &admin, &same_schema, "prod-health-same-schema").await?;
    let restored = inst(&pool, "prod").await?;
    let name = prod["runtimeContainer"]
        .as_str()
        .context("missing prod container")?;
    let restored_container = runtime::inspect(name).await?;
    let still_healthy = runtime::healthy(
        restored["runtimePort"]
            .as_i64()
            .context("missing restored port")? as i32,
        release,
    )
    .await
    .is_ok();
    let value: String = sqlx::query_scalar("SELECT value FROM app.records WHERE id=1")
        .fetch_one(&mut proddb)
        .await?;
    let passed = rejected["errorCode"] == "app_health_failed"
        && rejected["releaseId"] == same_schema["releaseId"]
        && restored["releaseId"] == prod["releaseId"]
        && restored["runtimeImage"] == prod["runtimeImage"]
        && restored["runtimeStatus"] == "running"
        && restored["healthStatus"] == "healthy"
        && restored_container["Id"] == prod_container["Id"]
        && still_healthy
        && value == "prod-retained";
    report(
        "failed candidate health restores the exact healthy production container when the schema is unchanged",
        passed,
        json!({"attempt":rejected,"active":restored,"sameContainer":restored_container["Id"]==prod_container["Id"],"healthy":still_healthy,"dataPreserved":value=="prod-retained"}),
    );
    ensure!(passed, "compatible production restore failed");
    let updated = deployed(&s, &dev, &image("v2"), "update-v2").await?;
    let devvalue: String = sqlx::query_scalar("SELECT value FROM app.records WHERE id=1")
        .fetch_one(&mut devdb)
        .await?;
    let prodafter = inst(&pool, "prod").await?;
    report(
        "schema update preserves data and prod release",
        devvalue == "dev-retained"
            && prodafter["releaseId"] == prod["releaseId"]
            && updated["id"] == initial["id"],
        json!({"dev":updated,"prod":prodafter,"devValue":devvalue}),
    );
    let rejected =
        accept_and_promote(&s, &dev, &admin, &updated, "prod-health-advanced-schema").await?;
    runtime::reconcile(&pool).await?;
    let halted = inst(&pool, "prod").await?;
    let candidate = runtime::inspect(name).await?;
    let advanced: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM information_schema.columns WHERE table_schema='app' AND table_name='records' AND column_name='tag')").fetch_one(&mut proddb).await?;
    let start = crate::runtime_preflight::inspect(
        &s,
        &admin,
        "audit-runtime",
        serde_json::from_value(json!({
            "target":{"appId":"audit-runtime","environment":"prod"},"action":"start"
        }))?,
    )
    .await
    .map_err(|e| anyhow::anyhow!(e.code))?;
    let passed = rejected["errorCode"] == "app_health_failed"
        && rejected["releaseId"] == updated["releaseId"]
        && halted["releaseId"] == prod["releaseId"]
        && halted["runtimeImage"] == prod["runtimeImage"]
        && halted["runtimeStatus"] == "recovery_required"
        && halted["desiredState"] == "stopped"
        && halted["runtimePort"].is_null()
        && !start.can_submit
        && candidate["State"]["Running"] == false
        && advanced;
    report(
        "a rejected production activation preserves last-good identity and blocks restart on an advanced schema",
        passed,
        json!({"attempt":rejected,"installation":halted,"schemaAdvanced":advanced,"canStart":start.can_submit,"candidateRunning":candidate["State"]["Running"]}),
    );
    ensure!(passed, "advanced schema must require forward recovery");
    let id = submit(
        &s,
        &dev,
        "deploy",
        "dev",
        Some(&image("bad")),
        None,
        "bad-migration",
    )
    .await?;
    // Reject the first two recovery receipts after SQL has rolled back.
    // A sequence records attempts even when the transaction is aborted.
    pool.execute(
        format!(
            "CREATE SEQUENCE receipt_probe;
        CREATE FUNCTION reject_receipt() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF nextval('receipt_probe') <= 2 THEN RAISE EXCEPTION 'fixture receipt error'; END IF;
            RETURN NEW;
        END $$;
        CREATE TRIGGER reject_receipt BEFORE UPDATE ON db_resources FOR EACH ROW
        WHEN (OLD.installation_id='{dev_id}' AND OLD.status='failed' AND NEW.status='ready')
        EXECUTE FUNCTION reject_receipt()"
        )
        .as_str(),
    )
    .await?;
    let failed = finish(&pool, id).await;
    let attempts: i64 = sqlx::query_scalar("SELECT last_value FROM receipt_probe")
        .fetch_one(&pool)
        .await?;
    pool.execute("DROP TRIGGER reject_receipt ON db_resources; DROP FUNCTION reject_receipt(); DROP SEQUENCE receipt_probe").await?;
    let j = failed?;
    let child_jobs: i64 =
        sqlx::query_scalar("SELECT count(*) FROM jobs WHERE installation_id=$1 AND release_id=$2")
            .bind(dev_id)
            .bind(uuid(&j["releaseId"]))
            .fetch_one(&pool)
            .await?;
    let mut admin_db = db(&pool, dev_id, false).await?;
    let bad_columns:i64=sqlx::query_scalar("SELECT count(*) FROM information_schema.columns WHERE table_schema='app' AND table_name='records' AND column_name='failed_column'").fetch_one(&mut admin_db).await?;
    let value: String = sqlx::query_scalar("SELECT value FROM app.records WHERE id=1")
        .fetch_one(&mut devdb)
        .await?;
    let after_bad = inst(&pool, "dev").await?;
    report(
        "a failed second migration rolls back the batch and restores the healthy predecessor",
        j["status"] == "failed"
            && attempts == 3
            && child_jobs == 1
            && j["errorCode"] == "migration_failed"
            && j["migrationFailure"]
                == json!({"version":4,"fileName":"0004_audit.sql","sqlState":"42883","rolledBack":true})
            && after_bad["releaseId"] == updated["releaseId"]
            && after_bad["runtimeStatus"] == "running"
            && after_bad["dbStatus"] == "ready"
            && after_bad["healthStatus"] == "healthy"
            && j["failureClass"] == "never"
            && j["retryable"] == false
            && bad_columns == 0
            && value == "dev-retained",
        json!({"job":j,"receiptAttempts":attempts,"databaseJobs":child_jobs,"partialColumnCount":bad_columns,"state":after_bad,"retainedValue":value}),
    );
    // A real new migration commits before the worker exits. The same job
    // must survive a second interruption without reapplying the DDL or being
    // rejected as a fresh deployment against a changed predecessor.
    let retry = submit(
        &s,
        &dev,
        "deploy",
        "dev",
        Some(&image("recovery")),
        None,
        "forward-recovery",
    )
    .await?;
    for _ in 0..2 {
        let mut child = worker(Some("after_migration"), None)?;
        let exit = tokio::time::timeout(Duration::from_secs(45), child.wait()).await??;
        let interrupted = job(&pool, retry).await?;
        ensure!(
            exit.code() == Some(86)
                && interrupted["status"] == "running"
                && interrupted["step"] == "preparing_database",
            "migration replay marker lost"
        );
        runtime::recover(&pool).await?;
        let paused: bool=sqlx::query_scalar(&format!("SELECT coalesce(({row}->>'updateInProgress')::boolean,false)
           FROM installations t JOIN releases r ON r.id=t.release_id JOIN apps a ON a.id=t.app_id WHERE t.id=$1",
           row=domain::INSTALLATION_ROW)).bind(dev_id).fetch_one(&pool).await?;
        ensure!(
            paused,
            "a requeued replacement must preserve existing editors"
        );
    }
    let mut resume = worker(None, None)?;
    let final_job = terminal(&pool, retry).await?;
    resume.kill().await?;
    let _ = resume.wait().await;
    let recovered = inst(&pool, "dev").await?;
    let history: i64 =
        sqlx::query_scalar("SELECT count(*) FROM app._sqlx_migrations WHERE success")
            .fetch_one(&mut admin_db)
            .await?;
    let terminal_events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit WHERE target=$1 AND action='runtime.deploy.succeeded'",
    )
    .bind(format!("app:audit-runtime:environment:dev:job:{retry}"))
    .fetch_one(&pool)
    .await?;
    report(
        "new release recovers after two worker exits following the migration commit",
        recovered["runtimeStatus"] == "running"
            && recovered["dbStatus"] == "ready"
            && final_job["status"] == "succeeded"
            && history == 3
            && terminal_events == 1,
        json!({"recovered":recovered,"successfulMigrations":history,"terminalEvents":terminal_events}),
    );
    // Reject only this isolated installation's new healthy audit transition.
    // Its candidate passes real HTTP health, but activation cannot commit.
    let reject_health_audit = format!(
        "ALTER TABLE audit ADD CONSTRAINT audit_fixture_reject_health CHECK (action <> 'runtime_health.healthy' OR target <> '{}') NOT VALID",
        uuid(&prod["id"])
    );
    pool.execute(reject_health_audit.as_str()).await?;
    let attempted =
        accept_and_promote(&s, &dev, &admin, &recovered, "prod-reject-health-audit").await;
    pool.execute("ALTER TABLE audit DROP CONSTRAINT audit_fixture_reject_health")
        .await?;
    let rejected = attempted?;
    let held = inst(&pool, "prod").await?;
    let passed = rejected["status"] == "failed"
        && rejected["releaseId"] == recovered["releaseId"]
        && held["releaseId"] == prod["releaseId"]
        && held["runtimeImage"] == prod["runtimeImage"]
        && held["runtimeStatus"] == "recovery_required"
        && held["runtimePort"].is_null();
    report(
        "a failed healthy audit write rolls back the candidate release, image and routing port together",
        passed,
        json!({"attempt":rejected,"installation":held}),
    );
    ensure!(passed, "health persistence failure published a candidate");
    let forward = accept_and_promote(&s, &dev, &admin, &recovered, "prod-forward-recovery").await?;
    let running = inst(&pool, "prod").await?;
    let value: String = sqlx::query_scalar("SELECT value FROM app.records WHERE id=1")
        .fetch_one(&mut proddb)
        .await?;
    let passed = forward["status"] == "succeeded"
        && running["id"] == prod["id"]
        && running["releaseId"] == recovered["releaseId"]
        && running["runtimeImage"] == recovered["runtimeImage"]
        && running["runtimeStatus"] == "running"
        && running["healthStatus"] == "healthy"
        && value == "prod-retained";
    report(
        "a checked forward release reactivates the same production installation and preserves its data",
        passed,
        json!({"job":forward,"installation":running,"dataPreserved":value=="prod-retained"}),
    );
    ensure!(passed, "production forward recovery failed");
    // The next release works, but its users want the previous one back. Dev
    // keeps the newer one, so nothing there can prove the older one again.
    let newer = deployed(&s, &dev, &image("follow-up"), "follow-up").await?;
    let promoted = accept_and_promote(&s, &dev, &admin, &newer, "prod-follow-up").await?;
    let replaced = inst(&pool, "prod").await?;
    let id = submit(
        &s,
        &admin,
        "promote",
        "prod",
        None,
        Some(uuid(&recovered["releaseId"])),
        "prod-return",
    )
    .await?;
    let returned = finish(&pool, id).await?;
    let running = inst(&pool, "prod").await?;
    let container = runtime::inspect(name).await?;
    let value: String = sqlx::query_scalar("SELECT value FROM app.records WHERE id=1")
        .fetch_one(&mut proddb)
        .await?;
    let passed = promoted["status"] == "succeeded"
        && replaced["releaseId"] == newer["releaseId"]
        && replaced["runtimeImage"] == image("follow-up")
        && returned["status"] == "succeeded"
        && running["id"] == prod["id"]
        && running["releaseId"] == recovered["releaseId"]
        && running["runtimeImage"] == image("recovery")
        && container["Image"] == image("recovery")
        && running["healthStatus"] == "healthy"
        && inst(&pool, "dev").await?["releaseId"] == newer["releaseId"]
        && value == "prod-retained";
    report(
        "production returns to a release that it already ran while dev keeps the next one, and its data stays",
        passed,
        json!({"promoted":promoted,"returned":returned,"installation":running,"dataPreserved":value=="prod-retained"}),
    );
    ensure!(passed, "production could not return to its earlier release");
    let id = submit(
        &s,
        &dev,
        "deploy",
        "dev",
        Some(&first),
        None,
        "old-version-rollback",
    )
    .await?;
    let rollback = finish(&pool, id).await?;
    let value: String = sqlx::query_scalar("SELECT value FROM app.records WHERE id=1")
        .fetch_one(&mut devdb)
        .await?;
    let after_refusal = inst(&pool, "dev").await?;
    report(
        "old image cannot roll back an advanced schema or stop the current release",
        rollback["status"] == "failed"
            && rollback["errorCode"] == "migration_history_mismatch"
            && rollback["step"] == "checking_migrations"
            && after_refusal == newer
            && rollback["failureClass"] == "never"
            && rollback["retryable"] == false
            && value == "dev-retained",
        json!({"job":rollback,"state":after_refusal,"retainedValue":value,"automaticRollbackSupported":false}),
    );
    deployed(&s, &dev, &image("recovery"), "restore-current").await?;
    // Crash occurs in the unchanged worker after actual DB creation.
    let id = submit(
        &s,
        &dev,
        "deploy",
        "dev",
        Some(&image("recovery")),
        None,
        "crash-deployment",
    )
    .await?;
    let mut child = worker(Some("after_database"), None)?;
    let exit = tokio::time::timeout(Duration::from_secs(45), child.wait()).await??;
    let interrupted = job(&pool, id).await?;
    let mut resume = worker(None, None)?;
    let finalj = terminal(&pool, id).await?;
    resume.kill().await?;
    let _ = resume.wait().await;
    let retained: String = sqlx::query_scalar("SELECT value FROM app.records WHERE id=1")
        .fetch_one(&mut devdb)
        .await?;
    report(
        "worker crash after DB provisioning resumes deployment",
        exit.code() == Some(86)
            && interrupted["status"] == "running"
            && finalj["status"] == "succeeded"
            && retained == "dev-retained",
        json!({"exitCode":exit.code(),"interrupted":interrupted,"recovered":finalj,"retainedValue":retained}),
    );
    let stop = submit(&s, &dev, "stop", "dev", None, None, "manual-stop").await?;
    ensure!(finish(&pool, stop).await?["status"] == "succeeded");
    let mut idle = worker(None, None)?;
    tokio::time::sleep(Duration::from_secs(6)).await;
    idle.kill().await?;
    let _ = idle.wait().await;
    let stopped = inst(&pool, "dev").await?;
    let stopped_meta = runtime::inspect(stopped["runtimeContainer"].as_str().unwrap()).await?;
    report(
        "manual stop persists across worker restart",
        stopped["desiredState"] == "stopped"
            && stopped_meta["State"]["Running"] == false
            && stopped["healthStatus"] == "not_applicable"
            && stopped["healthCheckedAt"].is_null(),
        stopped,
    );
    let a = submit(&s, &dev, "start", "dev", None, None, "start-a").await?;
    let blocked = submit(&s, &dev, "stop", "dev", None, None, "stop-b").await;
    ensure!(blocked.is_err());
    runtime::tick(&pool).await?;
    let b = submit(&s, &dev, "stop", "dev", None, None, "stop-b").await?;
    runtime::tick(&pool).await?;
    let aj = job(&pool, a).await?;
    let bj = job(&pool, b).await?;
    report(
        "competing changes require fresh preflight after the pending operation",
        aj["status"] == "succeeded"
            && bj["status"] == "succeeded"
            && blocked.unwrap_err().to_string() == "operation_in_progress"
            && inst(&pool, "dev").await?["desiredState"] == "stopped",
        json!({"start":aj,"stop":bj,"firstStopAdmission":"operation_in_progress"}),
    );
    let a = submit(&s, &dev, "start", "dev", None, None, "start-for-health").await?;
    ensure!(finish(&pool, a).await?["status"] == "succeeded");
    let live = inst(&pool, "dev").await?;
    let name = live["runtimeContainer"].as_str().unwrap();
    // A recreated database container is no longer on the installation network of a
    // running app. The worker must reattach it while an unrelated operation
    // holds up the control loop.
    let mut blocker = pool.acquire().await?;
    blocker.close_on_drop();
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    let delayed = submit(
        &s,
        &admin,
        "restart",
        "prod",
        None,
        None,
        "blocked-prod-restart",
    )
    .await?;
    sqlx::query("SELECT pg_advisory_lock(hashtextextended('runtime:audit-runtime:prod',0))")
        .execute(&mut *blocker)
        .await?;
    let mut runner = worker(None, None)?;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE wait_event_type='Lock' AND wait_event='advisory' AND $1=ANY(pg_blocking_pids(pid)))")
                .bind(blocker_pid).fetch_one(&pool).await?;
            if waiting {
                return Ok::<_, anyhow::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .context("worker did not reach the blocked production restart")??;
    let database = std::env::var("MIY_DATABASE_CONTAINER")?;
    let network = format!("miy-runtime-{}", uuid(&live["id"]).simple());
    let attached = |meta: &Value| {
        meta["NetworkSettings"]["Networks"][network.as_str()]["Aliases"]
            .as_array()
            .is_some_and(|aliases| aliases.iter().any(|alias| alias == "postgres"))
    };
    ensure!(
        attached(&runtime::inspect(&database).await?),
        "fixture database was not attached"
    );
    runtime::docker(&["network", "disconnect", &network, &database]).await?;
    let detached = !attached(&runtime::inspect(&database).await?);
    let container_before = runtime::inspect(name).await?["Id"].clone();
    let reached_during_wait = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if attached(&runtime::inspect(&database).await?)
                && runtime::docker(&["exec", name, "python", "-c",
                    "import socket; socket.create_connection(('postgres', 5432), timeout=1).close()"])
                    .await.is_ok()
            {
                return Ok::<_, anyhow::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .is_ok_and(|result| result.is_ok());
    let same_container = runtime::inspect(name).await?["Id"] == container_before;
    let still_queued = job(&pool, delayed).await?["status"] == "queued";
    blocker.close().await?;
    let finished = terminal(&pool, delayed).await?;
    runner.kill().await?;
    let _ = runner.wait().await;
    report(
        "worker reconnects a running app to PostgreSQL while an unrelated runtime job is blocked",
        detached
            && reached_during_wait
            && same_container
            && still_queued
            && finished["status"] == "succeeded",
        json!({"detached":detached,"postgresReachableDuringWait":reached_during_wait,"sameContainer":same_container,"otherJobStillQueued":still_queued}),
    );
    runtime::docker(&["exec", name, "touch", "/tmp/unhealthy"]).await?;
    let response = reqwest::get(format!("http://127.0.0.1:{}/health", live["runtimePort"])).await?;
    runtime_health::scan(&pool, &runtime_health::client()?).await?;
    let health_state = inst(&pool, "dev").await?;
    report(
        "first service failure is degraded while process remains running",
        response.status().as_u16() == 503
            && health_state["runtimeStatus"] == "running"
            && health_state["healthStatus"] == "degraded"
            && health_state["healthFailures"] == 1,
        health_state,
    );
    runtime_health::scan(&pool, &runtime_health::client()?).await?;
    runtime_health::scan(&pool, &runtime_health::client()?).await?;
    let unhealthy = inst(&pool, "dev").await?;
    report(
        "repeated HTTP failure is unhealthy without stopping container",
        unhealthy["runtimeStatus"] == "running"
            && unhealthy["healthStatus"] == "unhealthy"
            && unhealthy["healthFailures"] == 3,
        unhealthy,
    );
    runtime::docker(&["exec", name, "rm", "/tmp/unhealthy"]).await?;
    runtime_health::scan(&pool, &runtime_health::client()?).await?;
    let healthy = inst(&pool, "dev").await?;
    let transitions: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM audit WHERE target=$1 AND action LIKE 'runtime_health.%' ORDER BY id",
    )
    .bind(dev_id.to_string())
    .fetch_all(&pool)
    .await?;
    report(
        "HTTP recovery clears failures and records health transitions",
        healthy["healthStatus"] == "healthy"
            && healthy["healthFailures"] == 0
            && transitions.ends_with(&[
                "runtime_health.degraded".into(),
                "runtime_health.unhealthy".into(),
                "runtime_health.healthy".into(),
            ]),
        json!({"state":healthy,"transitions":transitions}),
    );
    let metadata = runtime::inspect(name).await?;
    // A daemon/list failure must never be mistaken for confirmed absence.
    unsafe {
        std::env::set_var("AUDIT_FAIL_LIST", "1");
    }
    let uncertain = submit(&s, &dev, "remove", "dev", None, None, "uncertain-docker").await?;
    let uncertain_job = finish(&pool, uncertain).await?;
    unsafe {
        std::env::remove_var("AUDIT_FAIL_LIST");
    }
    let preserved = runtime::inspect(name).await?;
    report(
        "Docker lookup failure preserves container and does not complete remove",
        uncertain_job["status"] == "failed"
            && preserved["Id"] == metadata["Id"]
            && preserved["State"]["Running"] == true,
        json!({"job":uncertain_job,"state":inst(&pool,"dev").await?}),
    );
    // A same-name replacement owned by somebody else must not be stopped/deleted.
    let backup = format!("{name}-audit-backup");
    runtime::docker(&["rename", name, &backup]).await?;
    let foreign = runtime::docker(&[
        "run",
        "-d",
        "--name",
        name,
        "--network",
        "none",
        "--memory",
        "64m",
        // The fixture exits immediately unless it runs as the app account.
        // The ownership label, not an unrelated startup failure, must differ.
        "--user",
        "10001:10001",
        "--label",
        &format!("org.miy.installation={}", Uuid::new_v4()),
        &image("v1"),
    ])
    .await?;
    let foreign_before = runtime::inspect(&foreign).await?;
    anyhow::ensure!(
        foreign_before["State"]["Running"] == true,
        "foreign fixture failed to start"
    );
    let forbidden = submit(&s, &dev, "remove", "dev", None, None, "foreign-container").await?;
    let foreign_job = finish(&pool, forbidden).await?;
    let kept = runtime::inspect(&foreign).await?;
    report(
        "foreign same-name container is preserved",
        foreign_job["status"] == "failed"
            && kept["State"]["Running"] == true
            && kept["Id"] == foreign_before["Id"]
            && kept["State"]["StartedAt"] == foreign_before["State"]["StartedAt"],
        foreign_job,
    );
    runtime::docker(&["rm", "-f", &foreign]).await?;
    runtime::docker(&["rename", &backup, name]).await?;
    // Kill only the audit worker immediately after it successfully removes its own probe.
    let instance = sqlx::query_scalar("SELECT app_instance_id FROM apps WHERE id='audit-runtime'")
        .fetch_one(&pool)
        .await?;
    let removal = crate::cli_regression::remove_dev_runtime(&api_origin, instance).await?;
    let submitted_by: String = sqlx::query_scalar("SELECT actor FROM runtime_jobs WHERE id=$1")
        .bind(removal)
        .fetch_one(&pool)
        .await?;
    ensure!(submitted_by == dev.id, "unexpected CLI removal actor");
    let mut child = worker(None, Some(metadata["Id"].as_str().unwrap()))?;
    let exit = tokio::time::timeout(Duration::from_secs(45), child.wait()).await??;
    let before = job(&pool, removal).await?;
    let mut resume = worker(None, None)?;
    let after = terminal(&pool, removal).await?;
    tokio::time::sleep(Duration::from_secs(6)).await;
    resume.kill().await?;
    let _ = resume.wait().await;
    let removal_state = inst(&pool, "dev").await?;
    let removed_database = retained_database(&pool, uuid(&removal_state["id"])).await?;
    let containers = runtime::docker(&[
        "container",
        "ls",
        "--all",
        "--quiet",
        "--filter",
        &format!("label=org.miy.installation={dev_id}"),
    ])
    .await?;
    let bridge_name = format!("miy-runtime-{}", dev_id.simple());
    let released =
        crate::docker::owned_bridge(&bridge_name, "org.miy.installation", &dev_id.to_string())
            .await?
            .is_none();
    let crash_triggered = root()
        .join("evidence/remove-crash-triggered.json")
        .is_file();
    report(
        "remove resumes after container deletion before DB status commit",
        crash_triggered
            && after["status"] == "succeeded"
            && removal_state["runtimeStatus"] == "removed"
            && containers.is_empty()
            && released
            && removed_database == original_database,
        json!({"cliActor":submitted_by,"workerExit":exit.to_string(),"before":before,"after":after,"state":removal_state,"remainingContainers":containers,"bridgeRemoved":released,"originalDatabase":original_database,"removedDatabase":removed_database,"crashMarker":crash_triggered}),
    );
    let again = submit(&s, &dev, "remove", "dev", None, None, "remove-again").await?;
    let again_job = finish(&pool, again).await?;
    report(
        "confirmed absent container removal is idempotent",
        again_job["status"] == "succeeded"
            && inst(&pool, "dev").await?["runtimeStatus"] == "removed",
        again_job,
    );
    // Redeploy after removal must retain the same database.
    let restored = deployed(&s, &dev, &image("recovery"), "redeploy-after-remove").await?;
    let restored_database = retained_database(&pool, uuid(&restored["id"])).await?;
    let container = runtime::inspect(restored["runtimeContainer"].as_str().unwrap()).await?;
    let bridge =
        crate::docker::owned_bridge(&bridge_name, "org.miy.installation", &dev_id.to_string())
            .await?
            .context("missing_redeployed_network")?;
    report(
        "redeploy after interrupted removal restores same data",
        restored["runtimeStatus"] == "running"
            && container["State"]["Running"] == true
            && container["Id"] != metadata["Id"]
            && container["Config"]["Labels"]["org.miy.installation"] == dev_id.to_string()
            && bridge.peers.len() == 2
            && container["NetworkSettings"]["Networks"][&bridge_name]["NetworkID"] == bridge.id
            && restored_database == original_database,
        json!({"state":restored,"container":container["Id"],"originalDatabase":original_database,"restoredDatabase":restored_database}),
    );
    monitoring_boundaries(&s, &admin).await?;
    let installations: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'container',runtime_container) FROM installations",
    )
    .fetch_all(&pool)
    .await?;
    std::fs::write(
        root().join("evidence/owned-installations.json"),
        serde_json::to_vec_pretty(&installations)?,
    )?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()?;
    suite(
        "operations",
        crate::operations_regression::run(&s, &client, &api_origin).await,
        json!({"suite":"operations","transport":"HTTP","storage":"isolated PostgreSQL","runtime":"owned Docker fixtures"}),
    );
    suite(
        "cli",
        crate::cli_regression::run(&s, &api_origin).await,
        json!({"suite":"cli","transport":"actual CLI binary and HTTP","storage":"isolated config and PostgreSQL"}),
    );
    let mut passed = Vec::new();
    let boundary = crate::browser_boundary_regression::run(
        &s,
        &client,
        &api_origin,
        &console_origin,
        &dev_portal_origin,
        &frame_address,
        &mut passed,
    )
    .await;
    let next_check = passed.len() + 1;
    let evidence = json!({"suite":"boundary","transport":"three fixed HTTP listeners and the app frame listener","storage":"isolated PostgreSQL","identity":"synthetic development sessions","application":"signed loopback API and actual JS artifact"});
    for test in passed {
        report(&test, true, evidence.clone());
    }
    if let Err(error) = boundary {
        suite(
            "boundary",
            Err(error),
            json!({"suite":"boundary","checkNumber":next_check}),
        );
    }
    suite(
        "auth",
        crate::auth_sessions_regression::run(&s, &client, &console_origin).await,
        json!({"suite":"auth","transport":"HTTP","storage":"isolated PostgreSQL","identity":"synthetic development account"}),
    );
    suite(
        "accounts",
        crate::accounts_regression::run(
            &s,
            &client,
            &console_origin,
            &api_origin,
            &accounts_identity,
        )
        .await,
        json!({"suite":"accounts","transport":"HTTP","storage":"isolated PostgreSQL","identity":"synthetic development sessions and a recording identity administration stand-in"}),
    );
    suite(
        "permissions",
        crate::permissions_regression::run(
            &s,
            &client,
            &api_origin,
            &dev_portal_origin,
            &frame_address,
        )
        .await,
        json!({"suite":"permissions","transport":"HTTP and MCP","storage":"isolated PostgreSQL","runtime":"signed loopback app fixtures"}),
    );
    suite(
        "frames",
        crate::app_frames_regression::run(
            &s,
            &client,
            &api_origin,
            &dev_portal_origin,
            &frame_address,
        )
        .await,
        json!({"suite":"frames","transport":"portal, dev portal and app frame HTTP listeners; frame origins as Host names","storage":"isolated PostgreSQL","identity":"synthetic development sessions","runtime":"signed loopback app fixtures"}),
    );
    suite(
        "delegation",
        crate::delegation_regression::run(&s, &client, &api_origin).await,
        json!({"suite":"delegation","transport":"HTTP","storage":"isolated PostgreSQL","identity":"synthetic CLI sessions and delegated credentials"}),
    );
    worker_recovery_boundaries(&s, &admin).await?;
    api_server.abort();
    console_server.abort();
    dev_portal_server.abort();
    frame_server.abort();
    oidc.abort();
    let failures = std::fs::read_to_string(root().join("evidence/results.jsonl"))?
        .lines()
        .filter(|line| serde_json::from_str::<Value>(line).is_ok_and(|v| v["status"] == "FAIL"))
        .count();
    ensure!(
        failures == 0,
        "{failures} regression observations failed; see results.jsonl"
    );
    Ok(())
}
