//! Opt-in integration tests against a disposable, dedicated PostgreSQL cluster.
use super::*;
use futures_util::{SinkExt, StreamExt};
use std::{path::Path, sync::Arc};

fn passed(name: &str) {
    println!("PASS shared-development: {name}");
}
fn api<T>(result: ApiResult<T>) -> Result<T> {
    result.map_err(|e| anyhow::anyhow!(e.code))
}
fn principal(parent: Uuid) -> Principal {
    Principal {
        browser_source: None,
        browser_purpose: None,
        id: "developer".into(),
        preview_login: None,
        cli_session_id: Some(parent),
        delegation_id: None,
        scopes: vec!["miy.dev".into()],
        csrf: None,
        development: false,
    }
}
fn request(key: &str, sqls: &[&str]) -> NewSession {
    NewSession{idempotency_key:key.into(),manifest:serde_json::from_value(json!({"contractVersion":"miy.app/v1alpha1","id":"shared-dev-test","name":"Shared DB test","version":"1.0.0","runtime":{"profile":"rust-web-v1"},"ui":{"delivery":"module","moduleEntry":"mf-manifest.json","moduleExport":"./AppRoot","contractVersion":"miy.ui/v1alpha1"},"resources":{"database":"postgresql"},"migrations":{"directory":"migrations"},"requestedPermissions":["database"]})).unwrap(),migrations:sqls.iter().enumerate().map(|(i,sql)|MigrationFile{name:format!("{:04}_fixture.sql",i+1),sql:(*sql).into()}).collect()}
}
async fn new(state: &State, parent: Uuid, key: &str, sqls: &[&str]) -> Result<Value> {
    new_for(state, parent, "shared-dev-test", key, sqls).await
}
async fn new_for(
    state: &State,
    parent: Uuid,
    app: &str,
    key: &str,
    sqls: &[&str],
) -> Result<Value> {
    let mut input = request(key, sqls);
    input.manifest.id = app.into();
    Ok(api(create(
        S(state.clone()),
        Extension(principal(parent)),
        axum::extract::Path(app.into()),
        Json(input),
    )
    .await)?
    .0)
}

// Exercise the production projection with a newer withdrawal, a mismatched
// job and a peer who may observe dev but did not submit the request.
async fn promotion_visibility(pool: &sqlx::PgPool) -> Result<()> {
    let release = Uuid::new_v4();
    let sql = format!(
        "WITH promotion_requests(id,app_id,actor,release_id,submitted_at,decision,job_id) AS (
            VALUES (1,'app','author',$2::uuid,1,'approved',7)
            UNION ALL SELECT 2,'app','peer',$2,2,'withdrawn',NULL::integer WHERE $3
         ), runtime_jobs(id,app_id,environment,action,release_id,status,error_code,migration_failure) AS (
            SELECT 7,'app','prod','promote',$4::uuid,'failed','migration_failed',$5::jsonb
         )
         SELECT {} FROM (SELECT 'app' AS app_id,$6::text AS environment,$7::uuid AS release_id) t",
        crate::promotion::latest_outcome()
    );
    let diagnostic =
        json!({"version":5,"fileName":"0005_limit.sql","sqlState":"23514","rolledBack":true});
    let mut failure = diagnostic.clone();
    failure["unrelated"] = json!("omitted");
    let summary = json!({"releaseId":release,"status":"failed"});
    let mut detailed = summary.clone();
    detailed["migrationFailure"] = diagnostic;
    let other = Uuid::new_v4();
    for (viewer, withdrawn, job, env, current, expected) in [
        (Some("peer"), false, release, "dev", release, Some(summary)),
        (
            Some("author"),
            false,
            release,
            "dev",
            release,
            Some(detailed),
        ),
        (None, false, release, "dev", release, None),
        (Some("author"), true, release, "dev", release, None),
        (Some("peer"), false, other, "dev", release, None),
        (Some("author"), false, release, "dev", other, None),
        (Some("peer"), false, release, "prod", release, None),
    ] {
        let result: Option<Value> = sqlx::query_scalar(&sql)
            .bind(viewer)
            .bind(release)
            .bind(withdrawn)
            .bind(job)
            .bind(&failure)
            .bind(env)
            .bind(current)
            .fetch_one(pool)
            .await?;
        assert_eq!(result, expected);
    }
    passed("approved promotion status for dev readers, diagnostics only for the submitter");
    Ok(())
}

async fn account_paths(s: &State, reviewer: &Principal) -> Result<()> {
    use crate::policy::account_access::{Scope, read};
    let pool = &s.pool;
    sqlx::query("INSERT INTO users(id,name,admin,enabled) VALUES ('inspector','Inspector',true,true),('former','Former',true,false)").execute(pool).await?;
    let inspector = Principal {
        id: "inspector".into(),
        ..reviewer.clone()
    };
    let scope = |app: &str, env: &str| -> Scope {
        serde_json::from_value(json!({"appId":app,"environment":env})).unwrap()
    };
    let app = "review-selected";
    for principal in [
        reviewer.clone(),
        Principal {
            delegation_id: Some(Uuid::new_v4()),
            ..inspector.clone()
        },
        Principal {
            browser_purpose: Some(auth::BrowserPurpose::Portal),
            ..inspector.clone()
        },
    ] {
        anyhow::ensure!(
            read(s, &principal, "former", Scope::default())
                .await
                .is_err()
        );
    }
    let incomplete: Scope = serde_json::from_value(json!({"appId":app}))?;
    anyhow::ensure!(read(s, &inspector, "reviewer", incomplete).await.is_err());
    for (subject, target, env, use_allowed, manage, installed) in [
        ("reviewer", app, "prod", true, true, false),
        ("reviewer", "review-other", "dev", true, false, true),
        ("developer", app, "prod", false, false, false),
        ("former", app, "dev", false, false, true),
        ("inspector", app, "dev", true, true, true),
    ] {
        let view = api(read(s, &inspector, subject, scope(target, env)).await)?;
        let entries = view["entries"].as_array().context("missing access")?;
        anyhow::ensure!(
            entries.len() == 1
                && entries[0]["appId"] == target
                && entries[0]["environment"] == env
                && entries[0]["canUse"] == use_allowed
                && entries[0]["canManage"] == manage
                && entries[0]["installed"] == installed,
            "access snapshot diverged for {subject}/{target}/{env}"
        );
    }
    sqlx::query("INSERT INTO app_controls(app_id,disabled) VALUES($1,true)")
        .bind(app)
        .execute(pool)
        .await?;
    for subject in ["inspector", "reviewer"] {
        let view = api(read(s, &inspector, subject, scope(app, "prod")).await)?;
        let item = &view["entries"][0];
        anyhow::ensure!(
            item["appDisabled"] == true && item["canUse"] == false && item["canManage"] == true
        );
    }
    sqlx::query("DELETE FROM app_controls WHERE app_id=$1")
        .bind(app)
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO app_admission(app_id,environment,mode) VALUES($1,'dev','all')")
        .bind(app)
        .execute(pool)
        .await?;
    sqlx::query(
        "UPDATE installations SET runtime_status='removed' WHERE app_id=$1 AND environment='dev'",
    )
    .bind(app)
    .execute(pool)
    .await?;
    for subject in ["developer", "former"] {
        let view = api(read(s, &inspector, subject, scope(app, "dev")).await)?;
        let item = &view["entries"][0];
        anyhow::ensure!(
            item["everyone"] == true
                && item["canUse"] == (subject == "developer")
                && item["installed"] == false
                && item["canManage"] == false
        );
    }
    sqlx::query(
        "UPDATE installations SET runtime_status=DEFAULT WHERE app_id=$1 AND environment='dev'",
    )
    .bind(app)
    .execute(pool)
    .await?;
    sqlx::query("DELETE FROM app_admission WHERE app_id=$1")
        .bind(app)
        .execute(pool)
        .await?;
    passed("administrator access paths separate portal use, management and installation");
    Ok(())
}

async fn production_reviewer(s: &State) -> Result<()> {
    use crate::promotion::{inbox, list, resolve};
    use auth::{BrowserPurpose, BrowserSource};
    let pool = &s.pool;
    let app = "review-selected";
    let requested = json!([
        "database",
        "platform:directory:read",
        "platform:files:read",
        "platform:files:write",
        "platform:notifications:write"
    ]);
    let release = Uuid::new_v4();
    let id = Uuid::new_v4();
    let mut cli = principal(Uuid::new_v4());
    cli.id = "reviewer".into();
    sqlx::query("INSERT INTO users(id,name) VALUES('reviewer','Reviewer')")
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO cli_sessions(id,user_id,client_id,client_name) VALUES($1,'reviewer',$2,'review fixture')")
        .bind(cli.cli_session_id).bind(Uuid::new_v4()).execute(pool).await?;
    for (name, candidate, request) in [
        (app, release, id),
        ("review-other", Uuid::new_v4(), Uuid::new_v4()),
    ] {
        let install = Uuid::new_v4();
        sqlx::query("INSERT INTO apps(id,name) VALUES($1,$1)")
            .bind(name)
            .execute(pool)
            .await?;
        sqlx::query(
            "INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id,source_commit)
            VALUES($1,$2,'1.0.0',repeat('a',64),$3,'sha256:'||repeat('b',64),repeat('c',40))",
        )
        .bind(candidate)
        .bind(name)
        .bind(json!({"requestedPermissions": requested}))
        .execute(pool)
        .await?;
        sqlx::query(
            "INSERT INTO installations(id,app_id,environment,release_id) VALUES($1,$2,'dev',$3)",
        )
        .bind(install)
        .bind(name)
        .bind(candidate)
        .execute(pool)
        .await?;
        sqlx::query(
            "INSERT INTO release_checks(release_id,installation_id,actor,note,checks)
            VALUES($1,$2,'developer','private notes',$3)",
        )
        .bind(candidate)
        .bind(install)
        .bind(json!([{"result":"passed","evidence":"private"},{"result":"not_run"}]))
        .execute(pool)
        .await?;
        sqlx::query("INSERT INTO promotion_requests(id,app_id,release_id,actor,request_id,summary,evidence_hash)
            VALUES($1,$2,$3,'developer',$4,'For reviewer',repeat('a',64))")
            .bind(request).bind(name).bind(candidate).bind(Uuid::new_v4()).execute(pool).await?;
    }
    let grant = || {
        sqlx::query("INSERT INTO grants VALUES('reviewer','review-selected','prod','deploy')")
            .execute(pool)
    };
    grant().await?;
    let console = Principal {
        browser_source: Some(BrowserSource::Direct),
        browser_purpose: Some(BrowserPurpose::Console),
        cli_session_id: None,
        csrf: Some(String::new()),
        ..cli.clone()
    };
    account_paths(s, &console).await?;
    let read = |p| inbox(S(s.clone()), Extension(p));
    // An approval in development must never count as production consent.
    let approval = sqlx::query(
        "INSERT INTO installation_permissions(installation_id,release_id,revision,permissions,approved_by)
         SELECT id,release_id,1,$3,'inspector' FROM installations
         WHERE app_id=$1 AND environment='dev' AND release_id=$2",
    )
    .bind(app)
    .bind(release)
    .bind(json!(["platform:directory:read", "platform:notifications:write"]))
    .execute(pool)
    .await?;
    anyhow::ensure!(
        approval.rows_affected() == 1,
        "missing dev approval fixture"
    );
    let pending = api(list(s, &cli, app).await)?;
    anyhow::ensure!(api(read(console.clone()).await)?.0 == pending);
    let rows = pending["requests"].as_array().context("missing review")?;
    anyhow::ensure!(
        rows.len() == 1
            && rows[0]["id"] == json!(id)
            && rows[0]["releaseId"] == json!(release)
            && rows[0]["summary"] == "For reviewer"
            && rows[0]["passed"] == 1
            && rows[0]["notRun"] == 1
            && rows[0]["requestedPermissions"] == requested
            && rows[0]["productionReleaseId"].is_null()
            && rows[0]["productionPlatformPermissions"]
                == json!({
                    "platform:directory:read": "new",
                    "platform:files:read": "new",
                    "platform:files:write": "new",
                    "platform:notifications:write": "new"
                })
    );
    let fields = [
        "id",
        "appId",
        "appInstanceId",
        "name",
        "releaseId",
        "version",
        "sourceCommit",
        "imageId",
        "submittedAt",
        "summary",
        "status",
        "requestedPermissions",
        "productionReleaseId",
        "productionPlatformPermissions",
        "passed",
        "notRun",
    ];
    let obj = rows[0].as_object().unwrap();
    anyhow::ensure!(fields.len() == obj.len() && fields.iter().all(|k| obj.contains_key(*k)));
    // The same pending request must describe the current production release.
    // Exclude production-only permissions and retain the exact public fields.
    let current = Uuid::new_v4();
    let prod = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id,source_commit)
         VALUES($1,$2,'0.9.0',repeat('1',64),$3,'sha256:'||repeat('2',64),repeat('3',40))",
    )
    .bind(current)
    .bind(app)
    .bind(json!({"requestedPermissions": [
        "database", "platform:directory:read", "platform:files:read",
        "platform:files:write", "platform:stewards:claim"
    ]}))
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO installations(id,app_id,environment,release_id) VALUES($1,$2,'prod',$3)",
    )
    .bind(prod)
    .bind(app)
    .bind(current)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO installation_permissions(
             installation_id,release_id,revision,permissions,reviewed_permissions,approved_by)
         VALUES($1,$2,1,$3,$4,'inspector')",
    )
    .bind(prod)
    .bind(current)
    .bind(json!(["platform:files:read"]))
    .bind(json!(["platform:directory:read", "platform:files:read"]))
    .execute(pool)
    .await?;
    let mut expected = pending;
    expected["requests"][0]["productionReleaseId"] = json!(current);
    expected["requests"][0]["productionPlatformPermissions"] = json!({
        "platform:directory:read": "excluded",
        "platform:files:read": "approved",
        "platform:files:write": "pending",
        "platform:notifications:write": "new"
    });
    anyhow::ensure!(api(list(s, &cli, app).await)? == expected);
    anyhow::ensure!(api(read(console.clone()).await)?.0 == expected);
    passed(
        "CLI and console project only requested platform permissions for the current production release",
    );
    anyhow::ensure!(list(s, &cli, "review-other").await.is_err());
    for principal in [
        Principal {
            delegation_id: Some(Uuid::new_v4()),
            ..cli.clone()
        },
        Principal {
            browser_purpose: Some(BrowserPurpose::DevPortal),
            ..console.clone()
        },
        Principal {
            browser_purpose: Some(BrowserPurpose::Portal),
            ..console.clone()
        },
        Principal {
            browser_source: Some(BrowserSource::Frame(Uuid::new_v4())),
            ..console.clone()
        },
    ] {
        anyhow::ensure!(list(s, &principal, app).await.is_err());
        anyhow::ensure!(read(principal).await.is_err());
    }
    sqlx::query("DELETE FROM grants WHERE user_id='reviewer' AND app_id='review-selected'")
        .execute(pool)
        .await?;
    anyhow::ensure!(api(read(console.clone()).await)?.0 == json!({"requests":[]}));
    anyhow::ensure!(list(s, &cli, app).await.is_err());
    let reject = || {
        resolve(
            S(s.clone()),
            Extension(cli.clone()),
            axum::extract::Path((app.into(), id)),
            Default::default(),
            Json(
                serde_json::from_value(json!({"decision":"rejected","reason":"Review again"}))
                    .unwrap(),
            ),
        )
    };
    anyhow::ensure!(reject().await.is_err());
    grant().await?;
    for _ in 0..2 {
        anyhow::ensure!(api(reject().await)?.0 == json!({"id":id,"status":"rejected"}));
    }
    let events: i64 = sqlx::query_scalar("SELECT count(*) FROM audit WHERE actor='reviewer' AND action='promotion.rejected' AND target=$1")
        .bind(format!("app:{app}:promotion:{id}")).fetch_one(pool).await?;
    anyhow::ensure!(
        events == 1,
        "a refused or repeated rejection must not duplicate the audit event"
    );
    let inspector = Principal {
        id: "inspector".into(),
        ..console.clone()
    };
    audit_versions(s, &inspector, release).await?;
    anyhow::ensure!(api(read(console).await)?.0 == json!({"requests":[]}));
    anyhow::ensure!(api(list(s, &cli, app).await)? == json!({"requests":[]}));
    passed("direct production review is scoped, revocable, pending only and omits private details");
    Ok(())
}

// Use real audit pagination and release records. A malformed or cross-app
// historical target must not hide adjacent rows or acquire another app's version.
async fn audit_versions(s: &State, inspector: &Principal, release: Uuid) -> Result<()> {
    let previous = Uuid::new_v4();
    let job = Uuid::new_v4();
    let mut tx = s.pool.begin().await?;
    sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id,source_commit)
        VALUES ($1,'review-selected','1.10.0',repeat('d',64),'{}','sha256:'||repeat('e',64),repeat('f',40))")
        .bind(previous).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO runtime_jobs(id,app_id,environment,actor,action,release_id,idempotency_key,input_hash,status,expected_state)
        VALUES ($1,'review-selected','prod','reviewer','promote',$2,'audit-reviewed','reviewed','succeeded',$3)")
        .bind(job).bind(release).bind(json!({"installation":{"releaseId":previous}}))
        .execute(&mut *tx).await?;
    let dev = Uuid::new_v4();
    sqlx::query("INSERT INTO runtime_jobs(id,app_id,environment,actor,action,release_id,idempotency_key,input_hash,status,expected_state)
        VALUES ($1,'review-selected','dev','reviewer','deploy',$2,'audit-dev','reviewed','succeeded',$3)")
        .bind(dev).bind(previous).bind(json!({"installation":{"releaseId":release}}))
        .execute(&mut *tx).await?;
    let install: Uuid = sqlx::query_scalar(
        "SELECT id FROM installations WHERE app_id='review-selected' AND environment='dev'",
    )
    .fetch_one(&mut *tx)
    .await?;
    for key in [
        install.to_string(),
        "invalid".to_string(),
        Uuid::new_v4().to_string(),
    ] {
        api(crate::audit::record(&mut tx, "reviewer", "runtime_health.healthy", &key).await)?;
    }
    for (env, key) in [("dev", dev), ("prod", dev), ("dev", job), ("prod", job)] {
        api(crate::audit::record(
            &mut tx,
            "reviewer",
            "runtime.deploy.requested",
            &format!("app:review-selected:environment:{env}:job:{key}"),
        )
        .await)?;
    }
    let action = "runtime.promote.succeeded";
    for (app, key) in [
        ("review-selected", job.to_string()),
        ("review-selected", "invalid".to_string()),
        ("review-selected", Uuid::new_v4().to_string()),
        ("review-other", job.to_string()),
    ] {
        api(crate::audit::record(
            &mut tx,
            "reviewer",
            action,
            &format!("app:{app}:environment:prod:job:{key}"),
        )
        .await)?;
    }
    tx.commit().await?;
    let query = |action: &str| -> crate::audit::AuditQuery {
        serde_json::from_value(json!({"actor":"reviewer","action":action,"includeRequests":false}))
            .unwrap()
    };
    let history = api(crate::audit::list(s, inspector, query(action)).await)?;
    let rows = history["entries"].as_array().unwrap();
    anyhow::ensure!(
        rows.len() == 4
            && rows[3]["previousVersion"] == "1.10.0"
            && rows[3]["targetVersion"] == "1.0.0"
            && rows[3]["versionDowngrade"] == true
    );
    for entry in &rows[..3] {
        anyhow::ensure!(
            entry.get("previousVersion").is_none()
                && entry.get("targetVersion").is_none()
                && entry.get("versionDowngrade").is_none()
        );
    }
    let health = api(crate::audit::list(s, inspector, query("runtime_health.")).await)?;
    let checks = health["entries"].as_array().unwrap();
    anyhow::ensure!(
        checks.len() == 3
            && checks[2]["targetAppName"] == "review-selected"
            && checks[2]["targetAppId"] == "review-selected"
            && checks[2]["targetEnvironment"] == "dev"
            && checks[2]["target"] == install.to_string()
            && checks
                .iter()
                .all(|item| item.get("targetVersion").is_none())
            && checks[..2]
                .iter()
                .all(|item| item.get("targetAppId").is_none()
                    && item.get("targetEnvironment").is_none())
    );
    let deploy = api(crate::audit::list(s, inspector, query("runtime.deploy.")).await)?;
    let jobs = deploy["entries"].as_array().unwrap();
    anyhow::ensure!(
        jobs.len() == 4
            && jobs[3]["targetVersion"] == "1.10.0"
            && jobs[3]["previousVersion"] == "1.0.0"
            && jobs[3]["versionDowngrade"] == false
            && jobs[3]["targetEnvironment"] == "dev"
            && jobs[..3]
                .iter()
                .all(|item| item.get("targetVersion").is_none()
                    && item.get("targetEnvironment").is_none())
    );
    let request = api(crate::audit::list(s, inspector, query("promotion.rejected")).await)?;
    let event = &request["entries"][0];
    anyhow::ensure!(
        event["targetVersion"] == "1.0.0"
            && event.get("previousVersion").is_none()
            && event.get("versionDowngrade").is_none()
            && !event.to_string().contains("Review again")
            && !event.to_string().contains("private notes")
    );
    passed(
        "audit binds versions to the original approval and job without disclosing private review text",
    );
    Ok(())
}

async fn official_schema(s: &State, parent: Uuid) -> Result<()> {
    const APP: &str = "catalog-schema-test";
    const FIRST: &str = "CREATE TABLE app.records(id integer PRIMARY KEY);";
    const SECOND: &str = "CREATE TABLE app.additional(id integer PRIMARY KEY);";
    let pool = &s.pool;
    sqlx::raw_sql(
        "INSERT INTO apps VALUES('catalog-schema-test','Schema app');
         INSERT INTO official_apps VALUES('catalog-schema-test',true);
         INSERT INTO official_app_versions VALUES('catalog-schema-test','1.0.0',repeat('a',40),repeat('b',64));
         INSERT INTO grants VALUES('developer','catalog-schema-test','dev','develop');",
    ).execute(pool).await?;
    let session = new_for(s, parent, APP, "before-deploy", &[FIRST]).await?;
    let id: Uuid = serde_json::from_value(session["id"].clone())?;
    tick(pool).await?;
    anyhow::ensure!(state(s, parent, id).await?["errorCode"] == OFFICIAL_SCHEMA_REQUIRES_RELEASE);
    stop(s, parent, id).await?;

    // Prepare the physical dev database with the same schema used by the
    // fixture release. Docker builds/deployments are covered separately.
    sqlx::raw_sql(
        "INSERT INTO app_builds(id,app_id,actor,request_id,source_commit,archive_hash,size_bytes,platform,status,image_id,version)
             VALUES(gen_random_uuid(),'catalog-schema-test','developer',gen_random_uuid(),repeat('a',40),repeat('b',64),1,'linux/amd64','succeeded','sha256:'||repeat('c',64),'1.0.0');
         INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id,source_commit,official_version)
             VALUES(gen_random_uuid(),'catalog-schema-test','1.0.0','fixture','{}','sha256:'||repeat('c',64),repeat('a',40),'1.0.0');",
    ).execute(pool).await?;
    let install: Uuid = sqlx::query_scalar(
        "INSERT INTO installations(id,app_id,environment,release_id,db_status,runtime_status,desired_state)
         SELECT gen_random_uuid(),app_id,'dev',id,'ready','running','running' FROM releases WHERE app_id=$1 RETURNING id",
    ).bind(APP).fetch_one(pool).await?;
    let db = worker::ensure_resource(pool, APP, "dev", Some(install)).await?;
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("0001_fixture.sql"), FIRST)?;
    worker::prepare_resource(pool, &db, dir.path(), None).await?;
    let before = api(crate::runtime_preflight::snapshot(pool, APP, "dev").await)?;
    for (name, migrations, expected_status) in [
        ("same", &[FIRST][..], "ready"),
        ("different", &[FIRST, SECOND][..], "failed"),
    ] {
        let session = new_for(s, parent, APP, name, migrations).await?;
        let session_id: Uuid = serde_json::from_value(session["id"].clone())?;
        tick(pool).await?;
        let result = state(s, parent, session_id).await?;
        anyhow::ensure!(result["status"] == expected_status);
        if expected_status == "ready" {
            let mut conn = runtime_connection(&session["connection"]).await?;
            conn.execute("INSERT INTO app.records VALUES(1)").await?;
        } else {
            anyhow::ensure!(result["errorCode"] == OFFICIAL_SCHEMA_REQUIRES_RELEASE);
        }
        stop(s, parent, session_id).await?;
    }
    let after = api(crate::runtime_preflight::snapshot(pool, APP, "dev").await)?;
    let mut conn = app_admin(&db.database).await?;
    let actual: (bool, i64) =
        sqlx::query_as("SELECT to_regclass('app.additional') IS NULL, count(*) FROM app.records")
            .fetch_one(&mut conn)
            .await?;
    anyhow::ensure!(before == after && actual == (true, 1));
    passed(
        "official dev schema accepts matching local development, rejects schema changes before stopping the installation or migrating",
    );
    Ok(())
}
async fn state(state: &State, parent: Uuid, id: Uuid) -> Result<Value> {
    Ok(api(get(
        S(state.clone()),
        Extension(principal(parent)),
        axum::extract::Path(id),
    )
    .await)?
    .0)
}
async fn stop(state: &State, parent: Uuid, id: Uuid) -> Result<()> {
    let _ = api(close(
        S(state.clone()),
        Extension(principal(parent)),
        axum::extract::Path(id),
    )
    .await)?;
    reconcile(&state.pool).await?;
    Ok(())
}
// Use a disposable copy. Only failed, unapplied files may be replaced between attempts.
async fn check_batch_constraints(
    pool: &sqlx::PgPool,
    prod: &worker::DatabaseResource,
    migrations: &Path,
    db: &mut sqlx::PgConnection,
) -> Result<()> {
    let files = tempfile::tempdir()?;
    let dir = files.path();
    for file in std::fs::read_dir(migrations)? {
        let file = file?;
        if file.file_type()?.is_file() {
            std::fs::copy(file.path(), dir.join(file.file_name()))?;
        }
    }
    // Preparation must reject transaction control before touching the resource
    // or running any valid SQL that precedes it.
    let controlled = dir.join("0101_control.sql");
    std::fs::write(
        &controlled,
        "CREATE TABLE app.not_applied(id int); COMMIT; SELECT 2;",
    )?;
    let error = worker::prepare_resource(pool, prod, dir, None)
        .await
        .unwrap_err();
    anyhow::ensure!(
        error
            .chain()
            .any(|e| e.to_string().contains("explicit_migration_transaction"))
    );
    let clean: bool = sqlx::query_scalar("SELECT to_regclass('app.not_applied') IS NULL")
        .fetch_one(&mut *db)
        .await?;
    let ready: bool = sqlx::query_scalar("SELECT status='ready' FROM db_resources WHERE id=$1")
        .bind(prod.id)
        .fetch_one(pool)
        .await?;
    anyhow::ensure!(clean && ready);
    std::fs::remove_file(controlled)?;
    passed("transaction control rejected before live resource preparation");

    std::fs::write(
        dir.join("0101_state.sql"),
        r"SELECT '창고\' AS suffix;
          SELECT E'part' -- newline joins the second fragment
                 'it\'s valid; COMMIT;' AS label;
          SELECT 1 AS 금액$원$;
          DO $본문$ BEGIN PERFORM 1; END $본문$;
          CREATE TYPE app.qa_state AS ENUM ('old')",
    )?;
    worker::prepare_resource(pool, prod, dir, None).await?;
    std::fs::write(
        dir.join("0102_extend.sql"),
        "ALTER TYPE app.qa_state ADD VALUE 'new'",
    )?;
    let use_value = dir.join("0103_use.sql");
    std::fs::write(&use_value, "SELECT 'new'::app.qa_state")?;
    let error = worker::prepare_resource(pool, prod, dir, None)
        .await
        .unwrap_err();
    let failure = crate::runtime::classify_database_prepare_failure(error)
        .migration_failure
        .context("missing enum failure diagnostic")?;
    anyhow::ensure!(
        failure.sql_state == "55P04"
            && failure.rolled_back
            && failure.version == Some(103)
            && failure.file_name.as_deref() == Some("0103_use.sql")
    );
    let intact: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT FROM pg_enum WHERE enumtypid='app.qa_state'::regtype AND enumlabel='new')
         AND NOT EXISTS (SELECT FROM app._sqlx_migrations WHERE version >= 102)",
    ).fetch_one(&mut *db).await?;
    anyhow::ensure!(intact);
    std::fs::remove_file(&use_value)?;
    worker::prepare_resource(pool, prod, dir, None).await?;
    std::fs::write(&use_value, "SELECT 'new'::app.qa_state")?;
    worker::prepare_resource(pool, prod, dir, None).await?;
    passed("an enum addition rolls back on early use and works in two releases");

    std::fs::write(
        dir.join("0104_defer.sql"),
        "CREATE TABLE app.defer_probe (id int PRIMARY KEY, parent int REFERENCES app.defer_probe(id) DEFERRABLE INITIALLY DEFERRED)",
    )?;
    let insert = dir.join("0105_insert.sql");
    std::fs::write(&insert, "INSERT INTO app.defer_probe VALUES (1,999)")?;
    let error = worker::prepare_resource(pool, prod, dir, None)
        .await
        .unwrap_err();
    let failure = crate::runtime::classify_database_prepare_failure(error)
        .migration_failure
        .context("missing deferred constraint diagnostic")?;
    anyhow::ensure!(
        failure.sql_state == "23503"
            && failure.rolled_back
            && failure.version.is_none()
            && failure.file_name.is_none()
    );
    let intact: bool = sqlx::query_scalar(
        "SELECT to_regclass('app.defer_probe') IS NULL
         AND NOT EXISTS (SELECT FROM app._sqlx_migrations WHERE version >= 104)",
    )
    .fetch_one(&mut *db)
    .await?;
    anyhow::ensure!(intact);
    std::fs::write(&insert, "INSERT INTO app.defer_probe VALUES (1,1)")?;
    worker::prepare_resource(pool, prod, dir, None).await?;
    let complete: bool = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM app._sqlx_migrations WHERE version BETWEEN 101 AND 105 AND success) = 5
            AND EXISTS (SELECT FROM app.defer_probe WHERE id=parent)",
    ).fetch_one(&mut *db).await?;
    anyhow::ensure!(complete);
    passed("deferred constraints roll back all pending files without blaming a single file");
    Ok(())
}

async fn app_admin(database: &str) -> Result<sqlx::PgConnection> {
    let mut url = url::Url::parse(&std::env::var("PROVISION_DATABASE_URL")?)?;
    url.set_path(database);
    Ok(sqlx::PgConnection::connect(url.as_str()).await?)
}
async fn runtime_connection(secret: &Value) -> Result<sqlx::PgConnection> {
    let mut url = url::Url::parse(&std::env::var("PROVISION_DATABASE_URL")?)?;
    url.set_path(secret["database"].as_str().unwrap());
    url.set_username(secret["user"].as_str().unwrap()).unwrap();
    url.set_password(secret["password"].as_str()).unwrap();
    Ok(sqlx::PgConnection::connect(url.as_str()).await?)
}

async fn preview_client(s: &State, parent: Uuid) -> Result<crate::app_cli::Session> {
    let token = format!("miy_access_{}", Uuid::new_v4().simple());
    sqlx::query("INSERT INTO cli_access_tokens(token_hash, session_id, expires_at) VALUES ($1,$2,now()+interval '15 minutes')")
        .bind(contract::hash(&token)).bind(parent).execute(&s.pool).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    let router = crate::http::router(s.clone());
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok(serde_json::from_value(
        json!({"origin":origin,"token":token}),
    )?)
}

/// Exercise the dev portal and CLI listeners over HTTP, with a separate browser
/// cookie per actor. None of the session material is written to test output.
struct BrowserGrant {
    client: reqwest::Client,
    grant: String,
    instance: Uuid,
    portal_cookie_hash: String,
}
impl BrowserGrant {
    fn get(&self, url: String) -> reqwest::RequestBuilder {
        self.client
            .get(url)
            .bearer_auth(&self.grant)
            .header("x-miy-preview-instance", self.instance.to_string())
    }
}

async fn login_browser(
    s: &State,
    cli: &crate::app_cli::Session,
    app: &str,
    actor: &str,
    allowed: bool,
) -> Result<Option<BrowserGrant>> {
    let base = format!("/api/v1/preview/apps/{app}/browser");
    let instance = Uuid::new_v4();
    let verifier = auth::random();
    let state = auth::random();
    let login=crate::app_cli::api(cli,&format!("{base}/start"),Some(json!({
        "instance":instance, "state":state, "port":23456,"challenge":crate::preview::challenge(&verifier)
    }))).await?;
    let id = login["authorizationUrl"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap();
    let client = reqwest::Client::new();
    let session = auth::random();
    let csrf = auth::random();
    let digest = contract::hash(&session);
    sqlx::query("INSERT INTO development_sessions(id_hash,user_id,csrf,expires_at,browser_purpose) VALUES($1,$2,$3,now()+interval '1 hour','dev_portal')")
        .bind(&digest).bind(actor).bind(&csrf).execute(&s.pool).await?;
    let dev = &s.auth.dev_portal_origin;
    let approve = || {
        client
            .post(format!("{dev}/api/v1/preview/browser/{id}/authorize"))
            .header("origin", dev)
            .header("cookie", format!("miy_dev_portal_development={session}"))
    };
    anyhow::ensure!(approve().send().await?.status() == 403);
    let approval = approve().header("x-miy-csrf", &csrf).send().await?;
    if !allowed {
        anyhow::ensure!(approval.status() == 403);
        return Ok(None);
    }
    anyhow::ensure!(
        approval.status() == 200,
        "preview authorize {}",
        approval.status()
    );
    let reply: Value = approval.json().await?;
    anyhow::ensure!(reply["state"] == state && reply["port"] == 23456);
    let request = json!({"instance":instance,"code":reply["code"],"verifier":verifier});
    let exchange = |body: Value| {
        client
            .post(format!("{}{base}/exchange", cli.origin))
            .bearer_auth(cli.token.as_ref().unwrap())
            .json(&body)
            .send()
    };
    let mut wrong = request.clone();
    wrong["verifier"] = json!(auth::random());
    anyhow::ensure!(exchange(wrong).await?.status() == 401);
    let response = exchange(request.clone()).await?;
    anyhow::ensure!(response.status() == 200);
    let payload: Value = response.json().await?;
    anyhow::ensure!(exchange(request).await?.status() == 401);
    let grant = BrowserGrant {
        client,
        instance,
        grant: payload["grant"].as_str().unwrap().into(),
        portal_cookie_hash: digest,
    };
    anyhow::ensure!(
        grant
            .get(format!(
                "{}/api/v1/preview/apps/unrelated/browser/viewer",
                cli.origin
            ))
            .send()
            .await?
            .status()
            == 401
    );
    let response = grant
        .get(format!("{}{base}/viewer", cli.origin))
        .send()
        .await?;
    anyhow::ensure!(
        response.status() == 200,
        "preview viewer {}",
        response.status()
    );
    let viewer: Value = response.json().await?;
    anyhow::ensure!(
        viewer["id"] == actor && viewer["admin"] == false && viewer.get("appOwner").is_none()
    );
    anyhow::ensure!(
        grant
            .get(format!("{}/api/v1/me", cli.origin))
            .send()
            .await?
            .status()
            == 403
    );
    anyhow::ensure!(
        grant
            .client
            .get(format!("{}{base}/viewer", cli.origin))
            .bearer_auth(&grant.grant)
            .header("x-miy-preview-instance", Uuid::new_v4().to_string())
            .send()
            .await?
            .status()
            == 401
    );
    Ok(Some(grant))
}

async fn fixture_auth() -> Result<(
    Arc<auth::Auth>,
    tokio::task::JoinHandle<std::io::Result<()>>,
)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    let issuer = format!("{origin}/identity/realms/miy");
    unsafe {
        std::env::set_var("MIY_ORIGIN", "http://127.0.0.1:1");
        std::env::set_var("MIY_CONSOLE_ORIGIN", &origin);
        std::env::set_var("MIY_ISSUER", &issuer);
        // Core requires the dev portal and a frame origin pool to start. This
        // regression never opens them; the names are loopback and never bound.
        std::env::set_var("MIY_DEV_PORTAL_ORIGIN", "http://127.0.0.1:2");
        std::env::set_var("MIY_APP_FRAME_ORIGIN", "http://127.0.0.1:{port}");
        std::env::set_var("MIY_APP_FRAME_PORTS", "3-9");
    }
    let metadata = json!({"issuer":issuer,"authorization_endpoint":format!("{origin}/authorize"),"token_endpoint":format!("{origin}/token"),"jwks_uri":format!("{origin}/jwks"),"introspection_endpoint":format!("{origin}/introspect"),"end_session_endpoint":format!("{origin}/logout")});
    let router = axum::Router::new()
        .route(
            "/identity/realms/miy/.well-known/openid-configuration",
            axum::routing::get(move || {
                let value = metadata.clone();
                async move { Json(value) }
            }),
        )
        .route(
            "/jwks",
            axum::routing::get(|| async { Json(json!({"keys":[]})) }),
        );
    let task = tokio::spawn(async move { axum::serve(listener, router).await });
    Ok((Arc::new(auth::Auth::new().await?), task))
}

async fn hosted_browser_owner(
    s: &State,
    parent: Uuid,
    other_parent: Uuid,
    lease: Uuid,
) -> Result<()> {
    // The fixture uses loopback HTTP for its OIDC/browser. A dedicated hosted
    // verifier selects an HTTPS namespace without contacting an external host.
    let mut auth = auth::Auth::new().await?;
    auth.dev_portal_origin = "https://dev.example.test".into();
    auth.development_login = true;
    let state = State {
        auth: Arc::new(auth),
        ..s.clone()
    };
    let app = "shared-dev-test";
    let start = |session| {
        let payload = serde_json::from_value(json!({"instance":Uuid::new_v4(),"state":auth::random(),
            "challenge":crate::preview::challenge(&auth::random()),"port":443,"hostedSessionId":lease})).unwrap();
        crate::preview_auth::start(
            S(state.clone()),
            Extension(principal(session)),
            axum::extract::Path(app.into()),
            Json(payload),
        )
    };
    anyhow::ensure!(start(other_parent).await.is_err());
    let started = api(start(parent).await)?.0;
    let id: Uuid = started["authorizationUrl"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .parse()?;
    let approve = |name: &str| {
        let mut viewer = principal(parent);
        viewer.id = name.to_owned();
        viewer.browser_purpose = Some(auth::BrowserPurpose::DevPortal);
        viewer.cli_session_id = None;
        viewer.csrf = Some(auth::random());
        let mut headers = axum::http::HeaderMap::new();
        let cookie = state
            .auth
            .cookie_name(auth::BrowserPurpose::DevPortal, "development");
        headers.insert(
            "cookie",
            format!("{cookie}={}", auth::random()).parse().unwrap(),
        );
        crate::preview_auth::authorize(
            S(state.clone()),
            Extension(viewer),
            axum::extract::Path(id),
            headers,
        )
    };
    anyhow::ensure!(approve("other").await.is_err());
    let approved = api(approve("developer").await)?.0;
    anyhow::ensure!(
        approved["callbackUrl"]
            == format!(
                "https://preview-{}.example.test/__miy/login/callback",
                lease.simple()
            )
    );
    anyhow::ensure!(approve("developer").await.is_err());
    passed("hosted callback bound to ready lease, owning CLI session and same MIY browser user");
    Ok(())
}

async fn backfill(pool: &sqlx::PgPool) -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/core");
    let previous = tempfile::tempdir()?;
    for file in std::fs::read_dir(&root)? {
        let file = file?;
        if file.file_name().to_str().unwrap() < "0013" {
            std::fs::copy(file.path(), previous.path().join(file.file_name()))?;
        }
    }
    sqlx::migrate::Migrator::new(previous.path())
        .await?
        .run(pool)
        .await?;
    let release = Uuid::new_v4();
    let installation = Uuid::new_v4();
    sqlx::query("INSERT INTO apps VALUES('legacy-db','Legacy')")
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest) VALUES($1,'legacy-db','1.0.0','legacy','{}')").bind(release).execute(pool).await?;
    sqlx::query("INSERT INTO installations(id,app_id,environment,release_id) VALUES($1,'legacy-db','dev',$2)").bind(installation).bind(release).execute(pool).await?;
    let migration = auth::encrypt("retained-migration-secret")?;
    let runtime = auth::encrypt("retained-runtime-secret")?;
    sqlx::query("INSERT INTO db_resources VALUES($1,'miy_test_legacy','miy_test_legacy_owner','miy_test_legacy_migration','miy_test_legacy_runtime',$2,$3)").bind(installation).bind(&migration).bind(&runtime).execute(pool).await?;
    let mut admin = sqlx::PgConnection::connect(&std::env::var("PROVISION_DATABASE_URL")?).await?;
    admin.execute("CREATE DATABASE miy_test_legacy").await?;
    let mut legacy = app_admin("miy_test_legacy").await?;
    legacy.execute("CREATE TABLE retained(value text); INSERT INTO retained VALUES('existing business data')").await?;
    sqlx::migrate::Migrator::new(root.as_path())
        .await?
        .run(pool)
        .await?;
    let row = sqlx::query("SELECT * FROM db_resources WHERE id=$1")
        .bind(installation)
        .fetch_one(pool)
        .await?;
    anyhow::ensure!(
        row.get::<String, _>("app_id") == "legacy-db"
            && row.get::<String, _>("database_name") == "miy_test_legacy"
            && row.get::<String, _>("migration_secret") == migration
            && row.get::<String, _>("runtime_secret") == runtime
    );
    let retained: String = sqlx::query_scalar("SELECT value FROM retained")
        .fetch_one(&mut legacy)
        .await?;
    anyhow::ensure!(retained == "existing business data");
    passed("migration backfills existing DB identities and retains physical data/secrets");
    Ok(())
}

async fn tcp_bridge(
    ws_origin: String,
    id: Uuid,
    token: String,
) -> Result<(u16, tokio::task::JoinHandle<()>)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut client, _)) = listener.accept().await else {
                break;
            };
            let address = format!("{ws_origin}/dev/{id}/database");
            let token = token.clone();
            tokio::spawn(async move {
                let result:Result<()>=async{
                    use tokio_tungstenite::tungstenite::{client::IntoClientRequest,Message};
                    let mut request=address.into_client_request()?;request.headers_mut().insert("authorization",format!("Bearer {token}").parse()?);
                    let (mut socket,_)=tokio_tungstenite::connect_async(request).await?;let mut buffer=[0u8;32768];
                    loop {tokio::select!{
                        input=client.read(&mut buffer)=>{let size=input?;if size==0{break;}socket.send(Message::Binary(buffer[..size].to_vec().into())).await?;},
                        output=socket.next()=>match output{Some(Ok(Message::Binary(bytes)))=>client.write_all(&bytes).await?,Some(Ok(Message::Ping(value)))=>socket.send(Message::Pong(value)).await?,Some(Ok(Message::Pong(_)))=>{},_=>break},
                    }}
                    let _=client.shutdown().await;Ok(())
                }.await;
                let _ = result;
            });
        }
    });
    Ok((port, task))
}
async fn tunnel_connection(port: u16, secret: &Value) -> Result<sqlx::PgConnection> {
    let mut url = url::Url::parse(&format!("postgres://127.0.0.1:{port}/?sslmode=disable"))?;
    url.set_path(secret["database"].as_str().unwrap());
    url.set_username(secret["user"].as_str().unwrap()).unwrap();
    url.set_password(secret["password"].as_str()).unwrap();
    Ok(sqlx::PgConnection::connect(url.as_str()).await?)
}

#[tokio::test]
#[ignore = "run scripts/check-development-database.py --console-workflows with owned PostgreSQL"]
async fn console_workflows() -> Result<()> {
    use crate::promotion::{HistoryPage, history, list};
    use auth::{BrowserPurpose, BrowserSource};
    anyhow::ensure!(
        std::env::var_os("MIY_DEVELOPMENT_AUDIT").is_some(),
        "isolated_fixture_required"
    );
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(3)
        .connect(&std::env::var("DATABASE_URL")?)
        .await?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/core");
    sqlx::migrate::Migrator::new(root.as_path())
        .await?
        .run(&pool)
        .await?;
    let (auth, identity_task) = fixture_auth().await?;
    let s = State {
        pool: pool.clone(),
        auth,
        artifacts: std::env::var("MIY_ARTIFACTS")?.into(),
    };
    let person = |name: &str| Principal {
        id: name.into(),
        browser_source: Some(BrowserSource::Direct),
        browser_purpose: Some(BrowserPurpose::Console),
        cli_session_id: None,
        csrf: Some(String::new()),
        ..principal(Uuid::new_v4())
    };
    let admin = person("supervisor");
    let dev = person("author");
    let reviewer = person("approver");
    let app = "desk-test";
    // All 25 resolved requests have the same submission time. Only their
    // secondary key determines the page boundary, even after a new submission.
    sqlx::raw_sql(
        "INSERT INTO users(id,name,admin) VALUES ('supervisor','Review',true),
            ('author','Developer',false),('approver','Reviewer',false);
         INSERT INTO apps(id,name) VALUES('desk-test','Desk');
         INSERT INTO grants VALUES ('author','desk-test','dev','develop'),
            ('approver','desk-test','prod','deploy');
         INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id,source_commit)
            VALUES(gen_random_uuid(),'desk-test','1.2.0',repeat('a',64),
            '{\"name\":\"Desk\",\"ui\":{\"moduleEntry\":\"index.js\",\"moduleExport\":\"./AppRoot\",
              \"contractVersion\":\"miy.ui/v1alpha1\"},\"requestedPermissions\":[]}'::jsonb,'sha256:'||repeat('b',64),repeat('c',40));
         INSERT INTO installations(id,app_id,environment,release_id)
            SELECT gen_random_uuid(),app_id,'dev',id FROM releases WHERE app_id='desk-test';
         INSERT INTO promotion_requests(app_id,release_id,actor,request_id,summary,evidence_hash,
            submitted_at,decision,resolved_by,resolved_at,reason)
            SELECT r.app_id,r.id,'author',gen_random_uuid(),'Review '||n,repeat('d',64),
                now()-interval '1 day','rejected','supervisor',now(),'Add evidence'
            FROM releases r CROSS JOIN generate_series(1,25) n WHERE r.app_id='desk-test';",
    )
    .execute(&pool)
    .await?;
    let installations = || crate::domain::managed_installations(&s, &admin);
    let old = api(list(&s, &dev, app).await)?;
    let previous = old["requests"].as_array().unwrap();
    anyhow::ensure!(previous.len() == 25 && old.get("nextBefore").is_none());
    let rejected = api(installations().await)?;
    anyhow::ensure!(
        rejected[0]["closedPromotionRequest"]["id"] == previous[0]["id"]
            && rejected[0]["closedPromotionRequest"]["releaseId"] == rejected[0]["releaseId"]
            && rejected[0]["closedPromotionRequest"]["decision"] == "rejected"
            && rejected[0]["promotionRejection"] == "Add evidence"
    );
    let create = || {
        sqlx::query(
            "INSERT INTO promotion_requests(app_id,release_id,actor,request_id,summary,evidence_hash)
             SELECT app_id,id,'author',gen_random_uuid(),'New review',repeat('d',64)
             FROM releases WHERE app_id='desk-test'",
        )
        .execute(&pool)
    };
    create().await?;
    let pending_installations = api(installations().await)?;
    anyhow::ensure!(
        pending_installations[0]
            .get("closedPromotionRequest")
            .is_none()
            && pending_installations[0].get("promotionRejection").is_none()
            && pending_installations[0]["promotionRequest"]["id"].is_string()
    );
    let now = api(list(&s, &dev, app).await)?;
    let rows = now["requests"].as_array().unwrap();
    anyhow::ensure!(
        rows.len() == 25
            && rows[0]["releaseVersion"] == "1.2.0"
            && rows[0]["followsRejection"] == true
            && rows[0].get("actorEnabled").is_none()
            && rows[1..] == previous[..24]
            && now["nextBefore"] == rows[24]["id"]
    );
    let cursor = serde_json::from_value(now["nextBefore"].clone())?;
    let older = |user| {
        history(
            S(s.clone()),
            Extension(user),
            axum::extract::Path(app.to_owned()),
            axum::extract::Query(HistoryPage {
                before: Some(cursor),
            }),
        )
    };
    let notices = |who| crate::promotion::notices(S(s.clone()), Extension(who));
    let incoming = api(notices(reviewer.clone()).await)?.0;
    anyhow::ensure!(incoming == json!({"pending":1,"submissions":[]}));
    let sent = api(notices(dev.clone()).await)?.0;
    let own = sent["submissions"].as_array().unwrap();
    anyhow::ensure!(
        sent["pending"] == 0
            && own.len() == 1
            && own[0]["status"] == "pending"
            && own[0]["releaseVersion"] == "1.2.0"
            && own[0].as_object().unwrap().len() == 5
    );
    let pending = api(older(reviewer.clone()).await)?.0;
    let items = pending["requests"].as_array().unwrap();
    anyhow::ensure!(
        items.len() == 1
            && items[0]["status"] == "pending"
            && items[0].get("actor").is_none()
            && items[0].get("actorEnabled").is_none()
            && items[0].get("followsRejection").is_none()
            && pending.get("nextBefore").is_none()
    );
    let current = api(list(&s, &admin, app).await)?;
    anyhow::ensure!(current["requests"][0]["actorEnabled"] == true);
    sqlx::query("UPDATE users SET enabled=false WHERE id='author'")
        .execute(&pool)
        .await?;
    let updated = api(list(&s, &admin, app).await)?;
    anyhow::ensure!(updated["requests"][0]["actorEnabled"] == false);
    sqlx::raw_sql(
        "UPDATE users SET enabled=true WHERE id='author';
         UPDATE promotion_requests SET decision='withdrawn',resolved_by='author',resolved_at=now()
            WHERE app_id='desk-test' AND decision IS NULL;",
    )
    .execute(&pool)
    .await?;
    let after_withdrawal = api(installations().await)?;
    anyhow::ensure!(
        after_withdrawal[0]["closedPromotionRequest"]["id"] == rows[0]["id"]
            && after_withdrawal[0]["closedPromotionRequest"]["decision"] == "withdrawn"
            && after_withdrawal[0].get("promotionRejection").is_none()
            && after_withdrawal[0].get("promotionRequest").is_none()
    );
    let withdrawn = api(notices(dev.clone()).await)?.0;
    anyhow::ensure!(withdrawn["submissions"][0]["status"] == "withdrawn");
    anyhow::ensure!(api(notices(reviewer).await)?.0 == json!({"pending":0,"submissions":[]}));
    create().await?;
    let last = api(older(dev.clone()).await)?.0;
    anyhow::ensure!(last == json!({"requests":[previous[24]]}));
    let newest = api(list(&s, &admin, app).await)?;
    anyhow::ensure!(
        newest["requests"][0]["followsRejection"] == false
            && newest["requests"][1]["status"] == "withdrawn"
            && newest["requests"][1].get("actorEnabled").is_none()
    );
    passed(
        "console pages retain their boundary across equal timestamps, withdrawal and resubmission",
    );

    sqlx::raw_sql(
        "UPDATE promotion_requests SET decision='rejected',resolved_by='supervisor',
             resolved_at=now(),reason='Earlier release'
             WHERE app_id='desk-test' AND decision IS NULL;
         INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id,source_commit)
             SELECT gen_random_uuid(),app_id,'1.3.0',repeat('e',64),manifest,
                'sha256:'||repeat('f',64),repeat('a',40)
             FROM releases WHERE app_id='desk-test' AND version='1.2.0';
         UPDATE installations SET release_id=(
             SELECT id FROM releases WHERE app_id='desk-test' AND version='1.3.0'
         ) WHERE app_id='desk-test' AND environment='dev';",
    )
    .execute(&pool)
    .await?;
    let replacement = api(installations().await)?;
    anyhow::ensure!(
        replacement[0]["version"] == "1.3.0"
            && replacement[0].get("closedPromotionRequest").is_none()
            && replacement[0].get("promotionRejection").is_none()
    );
    passed("a new development release does not inherit the previous review decision");

    let groups = || crate::groups::mine(&s, &dev);
    anyhow::ensure!(api(groups().await)? == json!({"primary":null,"manual":[]}));
    sqlx::raw_sql(
        "INSERT INTO groups(id,name,source,active) VALUES
            (gen_random_uuid(),'Design','hr',true),(gen_random_uuid(),'Beta','local',true),
            (gen_random_uuid(),'Archived','local',false),(gen_random_uuid(),'Alpha','local',true),
            (gen_random_uuid(),'Other','local',true);
         UPDATE users SET primary_group_id=(SELECT id FROM groups WHERE name='Design') WHERE id='author';
         INSERT INTO group_members(group_id,user_id)
            SELECT id,'author' FROM groups WHERE name IN ('Beta','Archived','Alpha');
         UPDATE groups SET active=false WHERE name='Archived';",
    )
    .execute(&pool)
    .await?;
    anyhow::ensure!(api(groups().await)? == json!({"primary":"Design","manual":["Alpha","Beta"]}));
    sqlx::query("UPDATE groups SET active=false WHERE name IN ('Design','Alpha')")
        .execute(&pool)
        .await?;
    anyhow::ensure!(api(groups().await)? == json!({"primary":null,"manual":["Beta"]}));
    passed("profile shows current direct active assignments and distinguishes an empty result");
    identity_task.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "run scripts/check-development-database.py; requires an owned disposable PostgreSQL"]
async fn shared_development_database() -> Result<()> {
    anyhow::ensure!(
        std::env::var_os("MIY_DEVELOPMENT_AUDIT").is_some(),
        "isolated_fixture_required"
    );
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(12)
        .connect(&std::env::var("DATABASE_URL")?)
        .await?;
    backfill(&pool).await?;
    let (mut auth, identity_task) = fixture_auth().await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let fixture = Arc::get_mut(&mut auth).unwrap();
    fixture.dev_portal_origin = format!("http://{}", listener.local_addr()?);
    fixture.development_login = true;
    let s = State {
        pool: pool.clone(),
        auth,
        artifacts: std::env::var("MIY_ARTIFACTS")?.into(),
    };
    let dev_router = crate::http::router_for(s.clone(), auth::BrowserPurpose::DevPortal);
    let dev_router = if let Ok(path) = std::env::var("MIY_PREVIEW_TEST_WEB") {
        dev_router.fallback_service(tower_http::services::ServeDir::new(&path).fallback(
            tower_http::services::ServeFile::new(std::path::Path::new(&path).join("index.html")),
        ))
    } else {
        dev_router
    };
    tokio::spawn(async move { axum::serve(listener, dev_router).await });
    sqlx::query("INSERT INTO users(id,name) VALUES('developer','developer'),('other','alice')")
        .execute(&pool)
        .await?;
    sqlx::query("INSERT INTO apps VALUES('shared-dev-test','Shared development')")
        .execute(&pool)
        .await?;
    sqlx::query("INSERT INTO grants VALUES('developer','shared-dev-test','dev','develop')")
        .execute(&pool)
        .await?;
    let parent = Uuid::new_v4();
    let new_parent = Uuid::new_v4();
    sqlx::query("INSERT INTO cli_sessions(id,user_id,client_id,client_name) VALUES($1,'developer',$2,'integration fixture')").bind(parent).bind(Uuid::new_v4()).execute(&pool).await?;
    sqlx::query("INSERT INTO cli_sessions(id,user_id,client_id,client_name) VALUES($1,'developer',$2,'fresh login fixture')").bind(new_parent).bind(Uuid::new_v4()).execute(&pool).await?;
    let preview = preview_client(&s, parent).await?;
    let app = "shared-dev-test";
    let scope = crate::preview::startup_installation(&preview, app, "developer").await?;
    let developer = login_browser(&s, &preview, app, "developer", true)
        .await?
        .unwrap();
    login_browser(&s, &preview, app, "other", false).await?;
    let directory = format!("/api/v1/preview/apps/{app}/platform/directory");
    let denied = crate::app_cli::api(&preview, &directory, None)
        .await
        .unwrap_err();
    anyhow::ensure!(
        crate::cli_error::classify(&denied).category == crate::cli_error::Category::Forbidden
    );
    let denied = crate::preview::startup_installation(&preview, "legacy-db", "developer")
        .await
        .unwrap_err();
    anyhow::ensure!(
        crate::cli_error::classify(&denied).category == crate::cli_error::Category::Forbidden
    );
    sqlx::query("INSERT INTO grants VALUES('developer','legacy-db','dev','develop')")
        .execute(&pool)
        .await?;
    let legacy_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM installations WHERE app_id='legacy-db' AND environment='dev'",
    )
    .fetch_one(&pool)
    .await?;
    anyhow::ensure!(
        crate::preview::startup_installation(&preview, "legacy-db", "developer").await?
            == legacy_id
    );
    passed(
        "preview startup before install checks develop, preserves existing installations and keeps directory access denied",
    );
    const FIRST: &str = "CREATE TABLE app.records(id integer PRIMARY KEY,value text NOT NULL);";
    const SECOND: &str = "ALTER TABLE app.records ADD COLUMN category text;";
    const THIRD: &str = "ALTER TABLE app.records ADD COLUMN retained text;";
    const BAD: &str = "ALTER TABLE app.records ADD COLUMN rolled_back text; SELECT intentionally_missing_function();";
    const FIXED: &str = "ALTER TABLE app.records ADD COLUMN recovered text;";
    let mut unauthorized = principal(parent);
    unauthorized.id = "other".into();
    let denied = create(
        S(s.clone()),
        Extension(unauthorized),
        axum::extract::Path("shared-dev-test".into()),
        Json(request("denied", &[FIRST])),
    )
    .await
    .unwrap_err();
    anyhow::ensure!(denied.status == axum::http::StatusCode::FORBIDDEN);
    let mut invalid = request("invalid", &[FIRST]);
    invalid.migrations[0].name = "../escape.sql".into();
    anyhow::ensure!(validate_request("shared-dev-test", &invalid).is_err());
    let unsafe_batch = request(
        "explicit-transaction",
        &[FIRST, "SELECT 1; COMMIT; SELECT 2;"],
    );
    let rejected = create(
        S(s.clone()),
        Extension(principal(parent)),
        axum::extract::Path("shared-dev-test".into()),
        Json(unsafe_batch),
    )
    .await
    .unwrap_err();
    anyhow::ensure!(
        rejected.status == axum::http::StatusCode::BAD_REQUEST
            && rejected.code == "invalid_migration_sql"
    );
    passed("development permission, migration paths and transaction boundaries are enforced");
    promotion_visibility(&s.pool).await?;
    production_reviewer(&s).await?;
    official_schema(&s, parent).await?;
    let first = new(&s, parent, "initial", &[FIRST]).await?;
    let id = Uuid::parse_str(first["id"].as_str().unwrap())?;
    anyhow::ensure!(first["status"] == "queued" && first["connection"].is_object());
    let repeat = new(&s, parent, "initial", &[FIRST]).await?;
    anyhow::ensure!(repeat["id"] == first["id"] && repeat["connection"] == first["connection"]);
    let recovered_request = api(by_request(
        S(s.clone()),
        Extension(principal(parent)),
        axum::extract::Path(("shared-dev-test".into(), "initial".into())),
    )
    .await)?
    .0;
    anyhow::ensure!(
        recovered_request["id"] == first["id"] && recovered_request.get("connection").is_none()
    );
    anyhow::ensure!(
        by_request(
            S(s.clone()),
            Extension(principal(parent)),
            axum::extract::Path(("shared-dev-test".into(), "missing".into()))
        )
        .await
        .unwrap_err()
        .status
            == axum::http::StatusCode::NOT_FOUND
    );
    anyhow::ensure!(
        get(
            S(s.clone()),
            Extension(principal(new_parent)),
            axum::extract::Path(id)
        )
        .await
        .unwrap_err()
        .status
            == axum::http::StatusCode::FORBIDDEN
    );
    passed("lost acknowledgement lookup is read-only and parent-scoped without secrets");
    let collision = create(
        S(s.clone()),
        Extension(principal(parent)),
        axum::extract::Path("shared-dev-test".into()),
        Json(request("other", &[FIRST])),
    )
    .await
    .unwrap_err();
    anyhow::ensure!(collision.code == "active_dev_session");
    let changed = create(
        S(s.clone()),
        Extension(principal(parent)),
        axum::extract::Path("shared-dev-test".into()),
        Json(request("initial", &[FIRST, SECOND])),
    )
    .await
    .unwrap_err();
    anyhow::ensure!(changed.code == "idempotency_conflict");
    anyhow::ensure!(tick(&pool).await?);
    let ready = state(&s, parent, id).await?;
    anyhow::ensure!(ready["status"] == "ready" && ready.get("connection").is_none());
    hosted_browser_owner(&s, parent, new_parent, id).await?;
    let db = first["connection"]["database"].as_str().unwrap();
    let uninstalled: bool =
        sqlx::query_scalar("SELECT installation_id IS NULL FROM db_resources WHERE id=$1")
            .bind(Uuid::parse_str(first["databaseId"].as_str().unwrap())?)
            .fetch_one(&pool)
            .await?;
    anyhow::ensure!(uninstalled);
    passed(
        "first local session provisions a dev DB before any release; retries preserve its identity",
    );
    sqlx::query("UPDATE app_dev_sessions SET status='preparing' WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await?;
    recover(&pool).await?;
    tick(&pool).await?;
    anyhow::ensure!(
        state(&s, parent, id).await?["schemaFingerprint"] == ready["schemaFingerprint"]
    );
    passed("worker recovery replays preparation with the same database and migration history");
    let mut local = runtime_connection(&first["connection"]).await?;
    local
        .execute("INSERT INTO app.records VALUES(42,'created locally')")
        .await?;
    anyhow::ensure!(
        local
            .execute("CREATE TABLE app.forbidden(id int)")
            .await
            .is_err()
    );
    anyhow::ensure!(
        local
            .execute("SELECT * FROM app._sqlx_migrations")
            .await
            .is_err()
    );
    let permanent_role: String =
        sqlx::query_scalar("SELECT runtime_role FROM db_resources WHERE id=$1")
            .bind(Uuid::parse_str(first["databaseId"].as_str().unwrap())?)
            .fetch_one(&pool)
            .await?;
    anyhow::ensure!(
        local
            .execute(format!("SET ROLE {permanent_role}").as_str())
            .await
            .is_err()
    );
    anyhow::ensure!(
        local
            .execute(format!("ALTER ROLE {permanent_role} PASSWORD 'test-must-be-denied'").as_str())
            .await
            .is_err()
    );
    passed(
        "temporary role permits CRUD and denies DDL, migration history, SET ROLE and permanent password changes",
    );
    let mut admin = sqlx::PgConnection::connect(&std::env::var("PROVISION_DATABASE_URL")?).await?;
    admin
        .execute(
            format!(
                "ALTER ROLE {} VALID UNTIL '2000-01-01'",
                first["connection"]["user"].as_str().unwrap()
            )
            .as_str(),
        )
        .await?;
    let mut unrelated = pool.acquire().await?;
    unrelated.close_on_drop();
    sqlx::query("SELECT pg_advisory_lock(hashtextextended('runtime:unrelated-app:dev',0))")
        .execute(&mut *unrelated)
        .await?;
    let monitor = start(pool.clone());
    tokio::time::sleep(Duration::from_secs(6)).await;
    let role_live: bool =
        sqlx::query_scalar("SELECT rolvaliduntil>now() FROM pg_roles WHERE rolname=$1")
            .bind(first["connection"]["user"].as_str().unwrap())
            .fetch_one(&mut admin)
            .await?;
    anyhow::ensure!(role_live);
    drop(monitor);
    drop(unrelated);
    passed(
        "independent lease monitor renews credentials while another app operation holds its lock",
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("ws://{}", listener.local_addr()?);
    let router = axum::Router::new()
        .route("/dev/{id}/database", axum::routing::get(database))
        .with_state(s.clone());
    let tunnel_task = tokio::spawn(async move { axum::serve(listener, router).await });
    let (port, bridge) = tcp_bridge(
        origin.clone(),
        id,
        first["connection"]["tunnelToken"].as_str().unwrap().into(),
    )
    .await?;
    let mut tunneled = tunnel_connection(port, &first["connection"]).await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM app.records")
        .fetch_one(&mut tunneled)
        .await?;
    anyhow::ensure!(count == 1);
    let mut wrong = first["connection"].clone();
    wrong["database"] = json!("miy_test_core");
    anyhow::ensure!(tunnel_connection(port, &wrong).await.is_err());
    let _ = api(heartbeat(
        S(s.clone()),
        Extension(principal(parent)),
        axum::extract::Path(id),
    )
    .await)?;
    passed("authenticated WS carries PostgreSQL and rejects cross-database startup");
    let snapshot = crate::runtime_preflight::snapshot(&pool, "shared-dev-test", "dev")
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    let preflight=crate::runtime_preflight::inspect(&s,&principal(parent),"shared-dev-test",serde_json::from_value(json!({"target":{"appId":"shared-dev-test","environment":"dev"},"action":"deploy","imageId":format!("sha256:{}","a".repeat(64))}))?).await.map_err(|e|anyhow::anyhow!(e.code))?;
    anyhow::ensure!(
        !preflight.can_submit
            && preflight
                .checks
                .iter()
                .any(|c| c.code
                    == Some(crate::runtime_contract::FailureCode::ActiveDevelopmentSession))
    );
    stop(&s, new_parent, id).await?;
    passed("fresh login can release an older owned lease without receiving its secrets");
    anyhow::ensure!(local.execute("SELECT 1").await.is_err());
    bridge.abort();
    drop(tunneled);
    let release = Uuid::new_v4();
    let mut manifest = request("release", &[FIRST, SECOND]).manifest;
    manifest
        .requested_permissions
        .push("platform:directory:read".into());
    sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id) VALUES($1,'shared-dev-test','1.0.0','fixture',$2,$3)")
        .bind(release).bind(serde_json::to_value(manifest)?).bind(format!("sha256:{}","a".repeat(64))).execute(&pool).await?;
    let installed = api(crate::domain::create_installation(
        &s,
        &principal(parent),
        crate::domain::NewInstallation {
            app_id: app.into(),
            environment: "dev".into(),
            release_id: release,
        },
    )
    .await)?;
    let installation: Uuid = serde_json::from_value(installed["id"].clone())?;
    anyhow::ensure!(
        installation == scope
            && crate::preview::startup_installation(&preview, app, "developer").await? == scope
    );
    let directory_url = format!("{}{directory}", preview.origin);
    let denied = developer.get(directory_url.clone()).send().await?;
    anyhow::ensure!(denied.status() == 403);
    anyhow::ensure!(
        denied.json::<Value>().await?["error"]["code"] == "installation_permission_denied"
    );
    sqlx::query("INSERT INTO installation_permissions(installation_id,release_id,revision,permissions,approved_by) VALUES($1,$2,1,$3,'developer')")
        .bind(installation).bind(release).bind(json!(["platform:directory:read"])).execute(&pool).await?;
    sqlx::query("INSERT INTO grants VALUES('other',$1,'dev','use')")
        .bind(app)
        .execute(&pool)
        .await?;
    let other = login_browser(&s, &preview, app, "other", true)
        .await?
        .unwrap();
    for (viewer, subject) in [(&developer, "developer"), (&other, "other")] {
        let response = viewer.get(directory_url.clone()).send().await?;
        anyhow::ensure!(response.status() == 200, "directory {}", response.status());
        let page: Value = response.json().await?;
        anyhow::ensure!(
            page["installationId"] == installation.to_string() && page["subjectId"] == subject
        );
    }
    if std::env::var_os("MIY_PREVIEW_TEST_WEB").is_some() {
        crate::preview::tests::browser_acceptance(
            &s,
            &preview,
            &request("test", &[FIRST]).manifest,
            installation,
        )
        .await?;
    }
    let expired = login_browser(&s, &preview, app, "other", true)
        .await?
        .unwrap();
    sqlx::query("UPDATE preview_browser_logins SET expires_at=now()-interval '1 second' WHERE grant_hash=$1").bind(contract::hash(&expired.grant)).execute(&pool).await?;
    anyhow::ensure!(expired.get(directory_url.clone()).send().await?.status() == 401);
    sqlx::query("DELETE FROM grants WHERE user_id='other' AND app_id=$1")
        .bind(app)
        .execute(&pool)
        .await?;
    anyhow::ensure!(other.get(directory_url.clone()).send().await?.status() == 403);
    sqlx::query("DELETE FROM development_sessions WHERE id_hash=$1")
        .bind(&developer.portal_cookie_hash)
        .execute(&pool)
        .await?;
    anyhow::ensure!(developer.get(directory_url).send().await?.status() == 401);
    passed(
        "first dev install uses the preview data scope and its directory still requires release approval",
    );
    let deployed =
        worker::ensure_resource(&pool, "shared-dev-test", "dev", Some(installation)).await?;
    anyhow::ensure!(
        deployed.database == db
            && deployed.id == Uuid::parse_str(first["databaseId"].as_str().unwrap())?
    );
    let mut deployed_db = app_admin(&deployed.database).await?;
    let record: String = sqlx::query_scalar("SELECT value FROM app.records WHERE id=42")
        .fetch_one(&mut deployed_db)
        .await?;
    anyhow::ensure!(record == "created locally");
    let prod = worker::ensure_resource(&pool, "shared-dev-test", "prod", None).await?;
    // A dbname query parameter must not send schema provisioning back to the
    // maintenance DB. Its namespace and existing public permissions stay put.
    let provision = std::env::var("PROVISION_DATABASE_URL")?;
    let mut maintenance = sqlx::PgConnection::connect(&provision).await?;
    let (maintenance_database, app_exists, public_acl): (String, bool, Option<String>) =
        sqlx::query_as("SELECT current_database(), to_regnamespace('app') IS NOT NULL, nspacl::text FROM pg_namespace WHERE nspname='public'")
            .fetch_one(&mut maintenance)
            .await?;
    anyhow::ensure!(
        !app_exists,
        "fixture maintenance DB already has an app schema"
    );
    let mut address = url::Url::parse(&provision)?;
    address
        .query_pairs_mut()
        .append_pair("dbname", &maintenance_database);
    let prod_migrations = migration_directory(id)?;
    unsafe { std::env::set_var("PROVISION_DATABASE_URL", address.as_str()) };
    let prepared = worker::prepare_resource(&pool, &prod, &prod_migrations, None).await;
    unsafe { std::env::set_var("PROVISION_DATABASE_URL", &provision) };
    let (app_exists, after_acl): (bool, Option<String>) =
        sqlx::query_as("SELECT to_regnamespace('app') IS NOT NULL, nspacl::text FROM pg_namespace WHERE nspname='public'")
            .fetch_one(&mut maintenance)
            .await?;
    anyhow::ensure!(
        !app_exists && public_acl == after_acl,
        "provisioning modified the maintenance database"
    );
    drop(maintenance);
    prepared?;
    let mut prod_db = app_admin(&prod.database).await?;
    let (database, owner): (String, String) = sqlx::query_as(
        "SELECT current_database(), pg_get_userbyid(nspowner) FROM pg_namespace WHERE nspname='app'",
    )
    .fetch_one(&mut prod_db)
    .await?;
    anyhow::ensure!(database == prod.database && owner == prod.owner);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM app.records")
        .fetch_one(&mut prod_db)
        .await?;
    anyhow::ensure!(
        count == 0 && prod.database != deployed.database && prod.runtime != deployed.runtime
    );
    passed(
        "dev deployment reuses local records; query DSN provisioning stays in the separate production DB",
    );
    check_batch_constraints(&pool, &prod, &prod_migrations, &mut prod_db).await?;
    let health_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let health_port = i32::from(health_listener.local_addr()?.port());
    let health = axum::Router::new().route(
        "/health",
        axum::routing::get(move || async move { Json(json!({"releaseId":release})) }),
    );
    let health_task = tokio::spawn(async move { axum::serve(health_listener, health).await });
    sqlx::query("UPDATE installations SET db_status='ready',runtime_status='running',desired_state='running',runtime_port=$2 WHERE id=$1").bind(installation).bind(health_port).execute(&pool).await?;
    sqlx::query("INSERT INTO runtime_jobs(id,app_id,environment,actor,action,installation_id,release_id,idempotency_key,input_hash,status) VALUES($1,'shared-dev-test','dev','developer','deploy',$2,$3,'accepted-fixture','fixture','succeeded')").bind(Uuid::new_v4()).bind(installation).bind(release).execute(&pool).await?;
    api(crate::runtime::check_release(&s,&principal(parent),"shared-dev-test",serde_json::from_value(json!({"releaseId":release,"note":"real DB test with fixture runtime health","checks":[]}))?).await)?;
    anyhow::ensure!(
        crate::runtime::checked_image(&pool, "shared-dev-test", release)
            .await
            .is_ok()
    );
    let second = new(&s, parent, "second", &[FIRST, SECOND]).await?;
    let second_id = Uuid::parse_str(second["id"].as_str().unwrap())?;
    tick(&pool).await?;
    anyhow::ensure!(state(&s, parent, second_id).await?["status"] == "ready");
    let after = crate::runtime_preflight::snapshot(&pool, "shared-dev-test", "dev")
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    anyhow::ensure!(crate::runtime_contract::compare_expected(&snapshot, &after).is_err());
    let inst = sqlx::query("SELECT desired_state,db_status FROM installations WHERE id=$1")
        .bind(installation)
        .fetch_one(&pool)
        .await?;
    anyhow::ensure!(
        inst.get::<String, _>("desired_state") == "stopped"
            && inst.get::<String, _>("db_status") == "not_prepared"
    );
    stop(&s, parent, second_id).await?;
    anyhow::ensure!(
        crate::runtime::checked_image(&pool, "shared-dev-test", release)
            .await
            .is_err()
    );
    health_task.abort();
    passed("acceptance is bound to the exact tested schema and expires after a local migration");
    let history = "SELECT version,checksum,success FROM app._sqlx_migrations ORDER BY version";
    let before: Vec<(i64, Vec<u8>, bool)> =
        sqlx::query_as(history).fetch_all(&mut deployed_db).await?;
    anyhow::ensure!(before.len() == 2);
    let failure = new(&s, parent, "partial", &[FIRST, SECOND, THIRD, BAD]).await?;
    let failed_id = Uuid::parse_str(failure["id"].as_str().unwrap())?;
    tick(&pool).await?;
    anyhow::ensure!(state(&s, parent, failed_id).await?["status"] == "failed");
    let retained:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM information_schema.columns WHERE table_schema='app' AND table_name='records' AND column_name='retained')").fetch_one(&mut deployed_db).await?;
    let rolled_back:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM information_schema.columns WHERE table_schema='app' AND table_name='records' AND column_name='rolled_back')").fetch_one(&mut deployed_db).await?;
    // One deployment owns the entire pending batch. Neither the successful
    // third migration nor the failing fourth may leave DDL or history rows.
    let unchanged: Vec<(i64, Vec<u8>, bool)> =
        sqlx::query_as(history).fetch_all(&mut deployed_db).await?;
    anyhow::ensure!(!retained && !rolled_back && unchanged == before);
    let existing: String = sqlx::query_scalar("SELECT value FROM app.records WHERE id=42")
        .fetch_one(&mut deployed_db)
        .await?;
    anyhow::ensure!(existing == record);
    let recovered = new(&s, parent, "recover", &[FIRST, SECOND, THIRD, FIXED]).await?;
    let recovered_id = Uuid::parse_str(recovered["id"].as_str().unwrap())?;
    tick(&pool).await?;
    anyhow::ensure!(state(&s, parent, recovered_id).await?["status"] == "ready");
    let applied: Vec<(i64, Vec<u8>, bool)> =
        sqlx::query_as(history).fetch_all(&mut deployed_db).await?;
    anyhow::ensure!(
        applied.len() == 4 && applied.starts_with(&before) && applied.iter().all(|row| row.2)
    );
    let columns:i64 = sqlx::query_scalar("SELECT count(*) FROM information_schema.columns WHERE table_schema='app' AND table_name='records' AND column_name IN ('retained','recovered')")
        .fetch_one(&mut deployed_db).await?;
    anyhow::ensure!(columns == 2);
    stop(&s, parent, recovered_id).await?;
    let changed_history = new(
        &s,
        parent,
        "changed-history",
        &[
            "CREATE TABLE app.records(id integer PRIMARY KEY,value varchar NOT NULL);",
            SECOND,
            THIRD,
            FIXED,
        ],
    )
    .await?;
    let changed_id = Uuid::parse_str(changed_history["id"].as_str().unwrap())?;
    tick(&pool).await?;
    anyhow::ensure!(
        state(&s, parent, changed_id).await?["errorCode"] == "migration_history_mismatch"
    );
    passed(
        "schema changes invalidate snapshots, keep old deployment stopped, and roll back the entire pending migration batch before a corrected retry without resetting data",
    );
    // The history relation belongs to the app: a migration can replace it with a
    // view over its own function. Check the authenticated identity as well as
    // the effective role: SET ROLE alone cannot contain a superuser session.
    let history = migration_directory(recovered_id)?;
    let history_resource = worker::resource_by_id(
        &pool,
        sqlx::query_scalar(
            "SELECT id FROM db_resources WHERE app_id='shared-dev-test' AND environment='dev'",
        )
        .fetch_one(&pool)
        .await?,
    )
    .await?;
    worker::verify_development_migrations(&pool, "shared-dev-test", &history).await?;
    let mut owner = worker::app_owner_connection(&history_resource).await?;
    for sql in [
        "ALTER TABLE app._sqlx_migrations RENAME TO history_fixture",
        "CREATE FUNCTION app.reader_is_plain() RETURNS boolean LANGUAGE plpgsql AS $$ BEGIN EXECUTE 'RESET ROLE'; RETURN current_setting('is_superuser')='off' AND current_user=session_user AND NOT EXISTS(SELECT 1 FROM pg_roles WHERE rolname IN (current_user,session_user) AND rolsuper); END $$",
        "CREATE VIEW app._sqlx_migrations AS SELECT version,description,installed_on,success AND app.reader_is_plain() AS success,checksum,execution_time FROM app.history_fixture",
    ] {
        owner.execute(sql).await?;
    }
    drop(owner);
    // Negative control: the old superuser login plus SET ROLE must fail this
    // fixture even in a read-only transaction, after the function resets role.
    let mut privileged = app_admin(&history_resource.database).await?;
    let mut tx = privileged.begin().await?;
    tx.execute("SET TRANSACTION READ ONLY").await?;
    tx.execute(format!("SET ROLE {}", history_resource.owner).as_str())
        .await?;
    let plain: bool = sqlx::query_scalar("SELECT app.reader_is_plain()")
        .fetch_one(&mut *tx)
        .await?;
    anyhow::ensure!(
        !plain,
        "history fixture failed to detect the superuser login"
    );
    tx.rollback().await?;
    drop(privileged);

    // The disposable harness supplies a generated hexadecimal password. Keep
    // credentials in memory and exercise both SQLx query identity overrides and
    // its separate database override through the real connection helper.
    let provision = std::env::var("PROVISION_DATABASE_URL")?;
    let mut addresses = vec![provision.clone()];
    for include_database in [false, true] {
        let mut address = url::Url::parse(&provision)?;
        let user = address.username().to_owned();
        let password = address
            .password()
            .context("fixture_password_required")?
            .to_owned();
        let database = address.path().trim_start_matches('/').to_owned();
        address
            .query_pairs_mut()
            .append_pair("user", &user)
            .append_pair("password", &password);
        if include_database {
            address.query_pairs_mut().append_pair("dbname", &database);
        }
        addresses.push(address.to_string());
    }
    for address in addresses {
        // This opt-in regression runs alone against its owned cluster.
        unsafe { std::env::set_var("PROVISION_DATABASE_URL", address) };
        let checked: Result<()> = async {
            let mut reader = worker::app_owner_connection(&history_resource).await?;
            let (database, session, role): (String, String, String) =
                sqlx::query_as("SELECT current_database(), session_user, current_user")
                    .fetch_one(&mut reader)
                    .await?;
            anyhow::ensure!(
                database == history_resource.database
                    && session == history_resource.migration
                    && role == history_resource.owner,
                "history reader escaped app database or login"
            );
            let plain: bool = sqlx::query_scalar("SELECT app.reader_is_plain()")
                .fetch_one(&mut reader)
                .await?;
            let role: String = sqlx::query_scalar("SELECT current_user")
                .fetch_one(&mut reader)
                .await?;
            anyhow::ensure!(
                plain && role == history_resource.migration,
                "RESET ROLE escaped the migration login"
            );
            reader.close().await?;
            worker::verify_development_migrations(&pool, "shared-dev-test", &history).await?;
            Ok(())
        }
        .await;
        unsafe { std::env::set_var("PROVISION_DATABASE_URL", &provision) };
        checked?;
    }
    // A read the app stalls is abandoned and its session ended, not waited for.
    let mut owner = worker::app_owner_connection(&history_resource).await?;
    for sql in [
        "CREATE FUNCTION app.reader_stalls() RETURNS boolean LANGUAGE sql AS $$ SELECT pg_sleep(600) IS NOT NULL $$",
        "CREATE OR REPLACE VIEW app._sqlx_migrations AS SELECT version,description,installed_on,success AND app.reader_stalls() AS success,checksum,execution_time FROM app.history_fixture",
    ] {
        owner.execute(sql).await?;
    }
    let stalled = std::time::Instant::now();
    let refused = worker::verify_development_migrations(&pool, "shared-dev-test", &history)
        .await
        .unwrap_err();
    anyhow::ensure!(
        refused.to_string() == "build_database_history_unavailable"
            && stalled.elapsed() < std::time::Duration::from_secs(40)
    );
    let mut admin = sqlx::PgConnection::connect(&std::env::var("PROVISION_DATABASE_URL")?).await?;
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_stat_activity WHERE usename=$1 AND query LIKE '%_sqlx_migrations%' AND state='active'",
    )
    .bind(&history_resource.migration)
    .fetch_one(&mut admin)
    .await?;
    anyhow::ensure!(left == 0, "stalled history read kept its session");
    for sql in [
        "DROP VIEW app._sqlx_migrations",
        "DROP FUNCTION app.reader_stalls()",
        "DROP FUNCTION app.reader_is_plain()",
        "ALTER TABLE app.history_fixture RENAME TO _sqlx_migrations",
    ] {
        owner.execute(sql).await?;
    }
    drop(owner);
    passed(
        "build history uses the app's migration login even with query DSNs, cannot regain superuser through RESET ROLE, and is bounded in time",
    );
    let lease = new(&s, parent, "lease", &[FIRST, SECOND, THIRD, FIXED]).await?;
    let lease_id = Uuid::parse_str(lease["id"].as_str().unwrap())?;
    tick(&pool).await?;
    let (port, lease_bridge) = tcp_bridge(
        origin.clone(),
        lease_id,
        lease["connection"]["tunnelToken"].as_str().unwrap().into(),
    )
    .await?;
    let mut lease_connection = tunnel_connection(port, &lease["connection"]).await?;
    sqlx::query("UPDATE app_dev_sessions SET expires_at=now()-interval '1 second' WHERE id=$1")
        .bind(lease_id)
        .execute(&pool)
        .await?;
    tokio::time::sleep(Duration::from_secs(6)).await;
    anyhow::ensure!(lease_connection.execute("SELECT 1").await.is_err());
    reconcile(&pool).await?;
    lease_bridge.abort();
    anyhow::ensure!(!session_valid(&pool, lease_id).await?);
    passed("expired lease closes existing WS and DB connections and removes the role");
    let ungranted = new(&s, parent, "grant-revoke", &[FIRST, SECOND, THIRD, FIXED]).await?;
    let ungranted_id = Uuid::parse_str(ungranted["id"].as_str().unwrap())?;
    tick(&pool).await?;
    let (port, ungranted_bridge) = tcp_bridge(
        origin.clone(),
        ungranted_id,
        ungranted["connection"]["tunnelToken"]
            .as_str()
            .unwrap()
            .into(),
    )
    .await?;
    let mut ungranted_connection = tunnel_connection(port, &ungranted["connection"]).await?;
    sqlx::query("DELETE FROM grants WHERE user_id='developer' AND app_id='shared-dev-test'")
        .execute(&pool)
        .await?;
    tokio::time::sleep(Duration::from_secs(6)).await;
    anyhow::ensure!(ungranted_connection.execute("SELECT 1").await.is_err());
    stop(&s, new_parent, ungranted_id).await?;
    ungranted_bridge.abort();
    sqlx::query("INSERT INTO grants VALUES('developer','shared-dev-test','dev','develop')")
        .execute(&pool)
        .await?;
    passed("grant revocation closes existing DB connections and still permits own-lease cleanup");
    let revoked = new(&s, parent, "revoke", &[FIRST, SECOND, THIRD, FIXED]).await?;
    let revoked_id = Uuid::parse_str(revoked["id"].as_str().unwrap())?;
    tick(&pool).await?;
    let (port, revoke_bridge) = tcp_bridge(
        origin.clone(),
        revoked_id,
        revoked["connection"]["tunnelToken"]
            .as_str()
            .unwrap()
            .into(),
    )
    .await?;
    let mut revoked_connection = tunnel_connection(port, &revoked["connection"]).await?;
    sqlx::query("UPDATE cli_sessions SET revoked_at=now(),revocation_reason='test' WHERE id=$1")
        .bind(parent)
        .execute(&pool)
        .await?;
    tokio::time::sleep(Duration::from_secs(6)).await;
    anyhow::ensure!(revoked_connection.execute("SELECT 1").await.is_err());
    reconcile(&pool).await?;
    revoke_bridge.abort();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM app.records WHERE id=42")
        .fetch_one(&mut deployed_db)
        .await?;
    anyhow::ensure!(count == 1);
    passed("parent CLI revocation terminates existing connections while preserving data");
    let disabled = new(&s, new_parent, "disable", &[FIRST, SECOND, THIRD, FIXED]).await?;
    let disabled_id = Uuid::parse_str(disabled["id"].as_str().unwrap())?;
    tick(&pool).await?;
    let (port, disabled_bridge) = tcp_bridge(
        origin,
        disabled_id,
        disabled["connection"]["tunnelToken"]
            .as_str()
            .unwrap()
            .into(),
    )
    .await?;
    let mut disabled_connection = tunnel_connection(port, &disabled["connection"]).await?;
    sqlx::query("UPDATE users SET enabled=false WHERE id='developer'")
        .execute(&pool)
        .await?;
    tokio::time::sleep(Duration::from_secs(6)).await;
    anyhow::ensure!(disabled_connection.execute("SELECT 1").await.is_err());
    reconcile(&pool).await?;
    disabled_bridge.abort();
    passed("disabled user cannot retain an existing development DB connection");
    tunnel_task.abort();
    identity_task.abort();
    pool.close().await;
    Ok(())
}
