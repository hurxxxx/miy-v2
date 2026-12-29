//! Opt-in HTTP/PostgreSQL build admission regression. No Docker builds run here.
//! The harness owns a fresh database/container; no platform credentials are used.
use crate::{State, auth, contract::hash, server_build};
use anyhow::{Context, Result, ensure};
use axum::Json;
use reqwest::{Client, Method, RequestBuilder, Response};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Duration};
use uuid::Uuid;

mod queued_cancel;

const APP: &str = "build-audit";
struct Actor {
    id: String,
    token: String,
}
struct Harness {
    state: State,
    client: Client,
    origin: String,
}
fn passed(name: &str) {
    println!("PASS server-build: {name}");
}
fn id(value: &Value) -> Result<Uuid> {
    Ok(value["id"].as_str().context("missing build ID")?.parse()?)
}
async fn response(value: Response, expected: u16) -> Result<Value> {
    ensure!(
        value.status().as_u16() == expected,
        "expected HTTP {expected}, received {}",
        value.status().as_u16()
    );
    Ok(value.json().await?)
}
async fn error(value: Response, expected: u16, code: &str) -> Result<()> {
    ensure!(
        response(value, expected).await?["error"]["code"] == code,
        "unexpected public error code"
    );
    Ok(())
}
impl Harness {
    fn request(&self, actor: &Actor, method: Method, path: &str) -> RequestBuilder {
        self.client
            .request(method, format!("{}{path}", self.origin))
            .bearer_auth(&actor.token)
    }
    fn upload(&self, actor: &Actor, key: Uuid, payload: &[u8]) -> RequestBuilder {
        self.upload_for(APP, actor, key, payload)
    }
    fn upload_for(&self, app: &str, actor: &Actor, key: Uuid, payload: &[u8]) -> RequestBuilder {
        self.request(actor, Method::POST, &format!("/api/v1/apps/{app}/builds"))
            .header("content-length", payload.len())
            .header("x-miy-request-id", key.to_string())
            .header("x-miy-source-commit", "a".repeat(40))
            .header("x-miy-platform", "linux/amd64")
            .header("x-miy-archive-sha256", hash(payload))
    }
    async fn post(&self, actor: &Actor, key: Uuid, payload: &[u8]) -> Result<Value> {
        response(
            self.upload(actor, key, payload)
                .body(payload.to_vec())
                .send()
                .await?,
            200,
        )
        .await
    }
    async fn by_request(&self, actor: &Actor, key: Uuid) -> Result<Value> {
        response(
            self.request(
                actor,
                Method::GET,
                &format!("/api/v1/apps/{APP}/build-requests/{key}"),
            )
            .send()
            .await?,
            200,
        )
        .await
    }
    async fn actor(&self, permission: &str) -> Result<Actor> {
        let id = format!("build-audit-{}", Uuid::new_v4());
        let token = format!("miy_cli_{}", auth::random());
        sqlx::query("INSERT INTO users(id,name,can_develop) VALUES($1,$1,true)")
            .bind(&id)
            .execute(&self.state.pool)
            .await?;
        sqlx::query("INSERT INTO cli_tokens(token_hash,user_id) VALUES($1,$2)")
            .bind(hash(&token))
            .bind(&id)
            .execute(&self.state.pool)
            .await?;
        sqlx::query(
            "INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,'dev',$3)",
        )
        .bind(&id)
        .bind(APP)
        .bind(permission)
        .execute(&self.state.pool)
        .await?;
        Ok(Actor { id, token })
    }
    async fn finish_fixtures(&self) -> Result<()> {
        sqlx::query("UPDATE app_builds SET status='failed',step='fixture_complete',error_code='fixture_complete',finished_at=now() WHERE status IN ('queued','running','receiving')").execute(&self.state.pool).await?;
        Ok(())
    }
    async fn wait_partial(&self, actor: &Actor, key: Uuid) -> Result<Uuid> {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let row = sqlx::query_scalar::<_, Uuid>(
                    "SELECT id FROM app_builds WHERE actor=$1 AND request_id=$2",
                )
                .bind(&actor.id)
                .bind(key)
                .fetch_optional(&self.state.pool)
                .await?;
                if let Some(id) = row
                    && std::fs::metadata(server_build::root()?.join(format!("{id}.part")))
                        .is_ok_and(|m| m.len() > 0)
                {
                    return Ok::<_, anyhow::Error>(id);
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await?
    }
}

async fn identities(h: &Harness, actor: &Actor) -> Result<()> {
    let payload = b"synthetic source archive admission bytes";
    let key = Uuid::new_v4();
    let (first, second) = tokio::join!(h.post(actor, key, payload), h.post(actor, key, payload));
    let first = first?;
    let second = second?;
    let build = id(&first)?;
    ensure!(id(&second)? == build, "parallel replay duplicated a build");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM app_builds WHERE actor=$1")
        .bind(&actor.id)
        .fetch_one(&h.state.pool)
        .await?;
    ensure!(count == 1, "parallel request created multiple receipts");
    ensure!(
        h.by_request(actor, key).await?["status"] == "queued",
        "complete source did not queue"
    );
    ensure!(
        crate::source_archive::digest(&server_build::archive_path(build)?)? == hash(payload),
        "published source hash differs"
    );
    let alias = Uuid::new_v4();
    let again = h.post(actor, alias, payload).await?;
    ensure!(
        id(&again)? == build && again["requestId"] == alias.to_string(),
        "content alias did not retain one canonical build"
    );
    ensure!(
        id(&h.by_request(actor, alias).await?)? == build,
        "alias recovery returned another job"
    );
    error(
        h.upload(actor, key, b"changed source")
            .body(b"changed source".to_vec())
            .send()
            .await?,
        409,
        "idempotency_conflict",
    )
    .await?;
    sqlx::query("UPDATE app_builds SET status='failed',error_code='fixture_failure' WHERE id=$1")
        .bind(build)
        .execute(&h.state.pool)
        .await?;
    ensure!(
        id(&h.post(actor, key, payload).await?)? == build,
        "same failed request started new work"
    );
    let new = h.post(actor, Uuid::new_v4(), payload).await?;
    ensure!(
        id(&new)? != build,
        "new explicit request could not retry a failed build"
    );
    passed(
        "concurrent same-request dedup, content aliases, input conflicts and failed-request identity",
    );
    Ok(())
}

async fn catalog_admission(h: &Harness, employee: &Actor) -> Result<()> {
    const PRODUCT: &str = "catalog-build-api";
    let pool = &h.state.pool;
    let admin = h.actor("develop").await?;
    sqlx::query("UPDATE users SET admin=true WHERE id=$1")
        .bind(&admin.id)
        .execute(pool)
        .await?;
    let reserved = json!({"id":"planner","name":"Calendar"});
    let personal = response(
        h.request(employee, Method::POST, "/api/v1/app-registrations")
            .json(&json!({"appKey":reserved["id"],"name":reserved["name"]}))
            .send()
            .await?,
        200,
    )
    .await?;
    ensure!(personal["appId"] != "planner" && personal["appKey"] == "planner");
    error(
        h.request(&admin, Method::POST, "/api/v1/apps")
            .json(&reserved)
            .send()
            .await?,
        409,
        "official_app_id_reserved",
    )
    .await?;

    let payload = b"catalog publication fixture";
    let commit = "a".repeat(40);
    let archive = hash(payload);
    let descriptor = json!({"schemaVersion":1,"apps":[{"appId":PRODUCT,"name":"Official app",
        "defaultInstall":true,"releases":[{"version":"1.0.0","sourceCommit":commit,"archiveSha256":archive}]}]});
    let catalog_file = tempfile::NamedTempFile::new()?;
    std::fs::write(catalog_file.path(), serde_json::to_vec(&descriptor)?)?;
    crate::official_catalog::sync_file(pool, catalog_file.path()).await?;
    let detail = response(
        h.request(&admin, Method::GET, &format!("/api/v1/apps/{PRODUCT}"))
            .send()
            .await?,
        200,
    )
    .await?;
    ensure!(
        detail["app"]["distribution"] == "default_official" && detail["installations"] == json!([])
    );
    error(
        h.request(employee, Method::GET, &format!("/api/v1/apps/{PRODUCT}"))
            .send()
            .await?,
        404,
        "not_found",
    )
    .await?;
    error(
        h.request(
            &admin,
            Method::POST,
            &format!("/api/v1/apps/{PRODUCT}/releases"),
        )
        .json(&json!({"artifactHash":archive}))
        .send()
        .await?,
        409,
        "official_app_requires_server_build",
    )
    .await?;
    error(
        h.request(&admin, Method::POST, "/api/v1/installations")
            .json(&json!({"appId":PRODUCT,"environment":"dev","releaseId":Uuid::new_v4()}))
            .send()
            .await?,
        409,
        "official_app_requires_server_build",
    )
    .await?;
    for (actor, bytes, code, status) in [
        (employee, payload.as_slice(), "forbidden", 403),
        (
            &admin,
            b"unlisted".as_slice(),
            "official_source_not_listed",
            409,
        ),
    ] {
        error(
            h.upload_for(PRODUCT, actor, Uuid::new_v4(), bytes)
                .body(bytes.to_vec())
                .send()
                .await?,
            status,
            code,
        )
        .await?;
    }
    let accepted = response(
        h.upload_for(PRODUCT, &admin, Uuid::new_v4(), payload)
            .body(payload.to_vec())
            .send()
            .await?,
        200,
    )
    .await?;
    ensure!(accepted["status"] == "queued");
    ensure!(
        !server_build::catalog_allows_source(pool, PRODUCT, &commit, &archive, Some("2.0.0"))
            .await?
    );
    ensure!(
        !server_build::catalog_allows_source(pool, PRODUCT, &"c".repeat(40), &archive, None)
            .await?
    );

    // Server-side runtime eligibility has a stronger contract than upload admission:
    // a receipt must have succeeded for this exact app, source hash, commit and version.
    // No Docker build is run in this fixture.
    let build = id(&accepted)?;
    let image = format!("sha256:{}", hash("catalog image"));
    sqlx::query("UPDATE app_builds SET image_id=$2,version='1.0.0' WHERE id=$1")
        .bind(build)
        .bind(&image)
        .execute(pool)
        .await?;
    ensure!(!crate::runtime::server_built(pool, PRODUCT, &image).await?);
    let catalog_path = format!("/api/v1/admin/apps/{PRODUCT}/official-release");
    let pending = response(
        h.request(&admin, Method::GET, &catalog_path).send().await?,
        200,
    )
    .await?;
    ensure!(pending["version"] == "1.0.0" && pending["imageId"].is_null());
    ensure!(
        h.request(employee, Method::GET, &catalog_path)
            .send()
            .await?
            .status()
            == 403
    );
    sqlx::query("UPDATE app_builds SET status='succeeded',version='2.0.0' WHERE id=$1")
        .bind(build)
        .execute(pool)
        .await?;
    ensure!(!crate::runtime::server_built(pool, PRODUCT, &image).await?);
    sqlx::query("UPDATE app_builds SET version='1.0.0' WHERE id=$1")
        .bind(build)
        .execute(pool)
        .await?;
    ensure!(crate::runtime::server_built(pool, PRODUCT, &image).await?);
    let ready = response(
        h.request(&admin, Method::GET, &catalog_path).send().await?,
        200,
    )
    .await?;
    ensure!(ready["canDeploy"] == true && ready["canPromote"] == true);
    let maintainer = h.actor("develop").await?;
    sqlx::query(
        "INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,'dev','develop')",
    )
    .bind(&maintainer.id)
    .bind(PRODUCT)
    .execute(pool)
    .await?;
    let scoped = response(
        h.request(&maintainer, Method::GET, &catalog_path)
            .send()
            .await?,
        200,
    )
    .await?;
    ensure!(scoped["canDeploy"] == true && scoped["canPromote"] == false);
    if crate::runtime_platform::server().as_deref() == Some("linux/amd64") {
        ensure!(ready["imageId"] == image);
    }
    ensure!(!crate::runtime::server_built(pool, APP, &image).await?);
    catalog_promotion(h, PRODUCT, &admin, employee, &image, &commit, &archive).await?;
    catalog_registration_race(h, employee).await?;
    connection_instances(h, employee, &admin).await?;
    passed("reserved IDs, explicit access, fixture restrictions and official build pins");
    Ok(())
}

async fn catalog_promotion(
    h: &Harness,
    app: &str,
    developer: &Actor,
    deployer: &Actor,
    image: &str,
    commit: &str,
    archive: &str,
) -> Result<()> {
    // Synthetic dev deployment and schema facts. The prod-only operator uses
    // real HTTP preflight and admission, without dev read access or a Docker job.
    let pool = &h.state.pool;
    let release = Uuid::new_v4();
    let installation = Uuid::parse_str(&std::env::var("MIY_CATALOG_TEST_DATABASE_ID")?)?;
    sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id,source_commit,official_version)
                 VALUES($1,$2,'1.0.0',$3,'{}',$4,$5,'1.0.0')")
        .bind(release).bind(app).bind(archive).bind(image).bind(commit).execute(pool).await?;
    sqlx::query(
        "INSERT INTO installations(id,app_id,environment,release_id) VALUES($1,$2,'dev',$3)",
    )
    .bind(installation)
    .bind(app)
    .bind(release)
    .execute(pool)
    .await?;
    sqlx::query("INSERT INTO db_resources(id,installation_id,app_id,environment,database_name,owner_role,
                 migration_role,runtime_role,migration_secret,runtime_secret,schema_fingerprint)
                 VALUES($1,$1,$2,'dev','miy_app_' || replace($1::uuid::text,'-',''),
                 'miy_o_' || replace($1::uuid::text,'-',''),'miy_m_' || replace($1::uuid::text,'-',''),
                 'miy_r_' || replace($1::uuid::text,'-',''),'','',$3)")
        .bind(installation).bind(app).bind(hash("fixture schema")).execute(pool).await?;
    sqlx::query("INSERT INTO runtime_jobs(id,app_id,environment,actor,action,release_id,idempotency_key,input_hash,status)
                 VALUES($1,$2,'dev',$3,'deploy',$4,'catalog-dev','fixture','succeeded')")
        .bind(Uuid::new_v4()).bind(app).bind(&developer.id).bind(release).execute(pool).await?;
    sqlx::query(
        "INSERT INTO release_checks(release_id,installation_id,actor,note,schema_fingerprint)
                 VALUES($1,$2,$3,'fixture acceptance',$4)",
    )
    .bind(release)
    .bind(installation)
    .bind(&developer.id)
    .bind(hash("fixture schema"))
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,'prod','deploy')",
    )
    .bind(&deployer.id)
    .bind(app)
    .execute(pool)
    .await?;
    let detail = response(
        h.request(deployer, Method::GET, &format!("/api/v1/apps/{app}"))
            .send()
            .await?,
        200,
    )
    .await?;
    ensure!(
        detail["installations"] == json!([]),
        "prod operator saw private dev installation"
    );
    let redeploy_plan = |actor: &Actor, release_id: Uuid| {
        h.request(actor, Method::POST, &format!("/api/v1/apps/{app}/runtime/preflight"))
            .json(&json!({"target":{"appId":app,"environment":"dev"},"action":"deploy","releaseId":release_id}))
    };
    ensure!(
        redeploy_plan(deployer, release)
            .send()
            .await?
            .status()
            .as_u16()
            == 403
    );
    let existing = response(redeploy_plan(developer, release).send().await?, 200).await?;
    ensure!(
        existing.get("releaseImpact").is_none()
            && existing["expectedState"].get("review").is_none()
            && existing["checks"]
                .as_array()
                .unwrap()
                .iter()
                .all(|check| check["name"] != "releaseImpact"),
        "empty development review must not add a check, details or a revision"
    );
    ensure!(
        existing["canSubmit"] == true && existing["input"]["releaseId"] == json!(release),
        "unexpected catalog preflight checks: {}",
        existing["checks"]
    );
    // Reproduce a stale checkout even though both versions use the same schema.
    // Both official release selection and a build by image need a fresh confirmation.
    ensure!(existing["requiresConfirmation"] == false);
    let newer = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO official_app_versions(app_id,version,source_commit,archive_sha256)
        VALUES($1,'1.1.0',repeat('1',40),repeat('2',64))",
    )
    .bind(app)
    .execute(pool)
    .await?;
    sqlx::query("INSERT INTO app_builds(id,app_id,actor,request_id,source_commit,archive_hash,
        size_bytes,platform,status,image_id,version) VALUES(gen_random_uuid(),$1,$2,gen_random_uuid(),
        repeat('1',40),repeat('2',64),100,'linux/arm64','succeeded','sha256:'||repeat('3',64),'1.1.0')")
        .bind(app).bind(&developer.id).execute(pool).await?;
    sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id,source_commit,official_version)
        VALUES($1,$2,'1.1.0',repeat('2',64),'{}','sha256:'||repeat('3',64),repeat('1',40),'1.1.0')")
        .bind(newer).bind(app).execute(pool).await?;
    let select = |id: Uuid| {
        sqlx::query("UPDATE installations SET release_id=$1 WHERE id=$2")
            .bind(id)
            .bind(installation)
            .execute(pool)
    };
    select(newer).await?;
    let submit = |plan: &Value, confirmed: bool| {
        h.request(developer, Method::POST, &format!("/api/v1/apps/{app}/runtime"))
            .json(&json!({"action":"deploy","environment":"dev",
                "releaseId":plan["input"]["releaseId"], "imageId":plan["input"]["imageId"],
                "idempotencyKey":"catalog-older","confirmed":confirmed,"expectedState":plan["expectedState"]}))
    };
    let older = response(redeploy_plan(developer, release).send().await?, 200).await?;
    let by_image = response(
        h.request(
            developer,
            Method::POST,
            &format!("/api/v1/apps/{app}/runtime/preflight"),
        )
        .json(
            &json!({"target":{"appId":app,"environment":"dev"},"action":"deploy","imageId":image}),
        )
        .send()
        .await?,
        200,
    )
    .await?;
    ensure!(older["expectedState"]["review"] == by_image["expectedState"]["review"]);
    for plan in [&older, &by_image] {
        ensure!(plan["canSubmit"] == true && plan["requiresConfirmation"] == true);
        ensure!(
            plan["releaseImpact"]["versionDowngrade"]
                == json!({"current":"1.1.0","requested":"1.0.0"})
        );
        ensure!(plan["expectedState"]["review"]["digest"].is_string());
        error(
            submit(plan, false).send().await?,
            409,
            "version_downgrade_confirmation_required",
        )
        .await?;
    }
    error(
        h.request(
            developer,
            Method::POST,
            &format!("/api/v1/apps/{app}/runtime"),
        )
        .json(
            &json!({"action":"deploy","environment":"dev","imageId":image,
            "idempotencyKey":"catalog-skip-expected","confirmed":true}),
        )
        .send()
        .await?,
        400,
        "expected_state_required",
    )
    .await?;
    let mut altered = older.clone();
    altered["expectedState"]["review"] = Value::Null;
    error(submit(&altered, true).send().await?, 409, "state_changed").await?;
    select(release).await?;
    error(submit(&older, true).send().await?, 409, "state_changed").await?;
    passed(
        "older development images and official releases require a current reviewed plan and explicit confirmation",
    );
    // Switching the installed release advanced its generation even after switching back.
    let existing = response(redeploy_plan(developer, release).send().await?, 200).await?;
    ensure!(existing["canSubmit"] == true && existing["requiresConfirmation"] == false);
    let missing = response(redeploy_plan(developer, Uuid::new_v4()).send().await?, 200).await?;
    ensure!(
        missing["canSubmit"] == false
            && missing["checks"]
                .as_array()
                .context("missing checks")?
                .iter()
                .any(|check| check["code"] == "official_release_required"
                    && check["reason"] == crate::runtime_contract::OFFICIAL_RELEASE_GUIDANCE)
    );
    let queued = response(
        h.request(
            developer,
            Method::POST,
            &format!("/api/v1/apps/{app}/runtime"),
        )
        .json(
            &json!({"action":"deploy","environment":"dev","releaseId":release,
                "idempotencyKey":"catalog-handoff","expectedState":existing["expectedState"]}),
        )
        .send()
        .await?,
        200,
    )
    .await?;
    ensure!(queued["status"] == "queued" && queued["releaseId"] == json!(release));
    let failed: Uuid = serde_json::from_value(queued["id"].clone())?;
    sqlx::query("UPDATE runtime_jobs SET status='failed',error_code='docker_unavailable',retryable=true WHERE id=$1")
        .bind(failed).execute(pool).await?;
    let retry_plan = response(redeploy_plan(developer, release).send().await?, 200).await?;
    let retried = response(
        h.request(
            developer,
            Method::POST,
            &format!("/api/v1/runtime/jobs/{failed}/retry"),
        )
        .json(
            &json!({"appId":app,"environment":"dev","idempotencyKey":"catalog-handoff-retry",
                "expectedState":retry_plan["expectedState"],"confirmed":false}),
        )
        .send()
        .await?,
        200,
    )
    .await?;
    ensure!(
        retried["retryOf"] == queued["id"]
            && retried["releaseId"] == json!(release)
            && retried["imageId"] == queued["imageId"]
            && retried["id"] != queued["id"]
    );
    // A failed retry may itself become a downgrade after another deployment.
    let failed_retry: Uuid = serde_json::from_value(retried["id"].clone())?;
    sqlx::query("UPDATE runtime_jobs SET status='failed',error_code='docker_unavailable',retryable=true WHERE id=$1")
        .bind(failed_retry).execute(pool).await?;
    select(newer).await?;
    let lower = response(redeploy_plan(developer, release).send().await?, 200).await?;
    let retry_lower = |plan: &Value, confirmed: bool| {
        h.request(
            developer,
            Method::POST,
            &format!("/api/v1/runtime/jobs/{failed_retry}/retry"),
        )
        .json(
            &json!({"appId":app,"environment":"dev","idempotencyKey":"catalog-lower-retry",
                "expectedState":plan["expectedState"],"confirmed":confirmed}),
        )
    };
    error(
        retry_lower(&retry_plan, true).send().await?,
        409,
        "state_changed",
    )
    .await?;
    error(
        retry_lower(&lower, false).send().await?,
        409,
        "version_downgrade_confirmation_required",
    )
    .await?;
    let retried = response(retry_lower(&lower, true).send().await?, 200).await?;
    select(release).await?;
    let duplicate = response(retry_lower(&lower, true).send().await?, 200).await?;
    ensure!(
        retried["retryOf"] == json!(failed_retry)
            && duplicate["id"] == retried["id"]
            && retried["releaseId"] == json!(release)
            && retried["imageId"] == queued["imageId"]
    );
    passed(
        "a dev retry checks the current version and repeating a confirmed request recovers one job",
    );
    let target = json!({"appId":app,"environment":"prod"});
    let preflight = || {
        h.request(
            deployer,
            Method::POST,
            &format!("/api/v1/apps/{app}/runtime/preflight"),
        )
        .json(&json!({"target":target,"action":"promote","releaseId":release}))
    };
    let promote = |state: &Value| {
        h.request(
            deployer,
            Method::POST,
            &format!("/api/v1/apps/{app}/runtime"),
        )
        .json(
            &json!({"action":"promote","environment":"prod","releaseId":release,
                         "idempotencyKey":"catalog-stale","confirmed":true,"expectedState":state}),
        )
    };
    let first = response(preflight().send().await?, 200).await?;
    ensure!(first["canSubmit"] == false && first["officialRelease"].is_null());
    ensure!(
        first["checks"]
            .as_array()
            .context("missing promotion checks")?
            .iter()
            .any(|check| check["code"] == "release_not_accepted")
    );
    error(
        promote(&first["expectedState"]).send().await?,
        409,
        "release_not_tested_in_dev",
    )
    .await?;
    let checks = json!([{"scope":"smoke","actor":"test","result":"passed","evidence":"fixture"}]);
    sqlx::query("UPDATE release_checks SET checks=$2 WHERE release_id=$1")
        .bind(release)
        .bind(checks)
        .execute(pool)
        .await?;
    // A successful older run and acceptance cannot approve a new dev job
    // that has not yet finished and passed health checks.
    let in_progress = response(preflight().send().await?, 200).await?;
    ensure!(
        in_progress["canSubmit"] == false
            && in_progress["releaseImpact"]["nextAction"] == "verify_development"
    );
    sqlx::query("UPDATE runtime_jobs SET status='succeeded' WHERE id=$1")
        .bind(serde_json::from_value::<Uuid>(retried["id"].clone())?)
        .execute(pool)
        .await?;
    sqlx::query(
        "UPDATE installations SET runtime_image=$2, db_status='ready', desired_state='running',
        runtime_status='running', health_status='healthy' WHERE id=$1",
    )
    .bind(installation)
    .bind(image)
    .execute(pool)
    .await?;
    let repeat = response(redeploy_plan(developer, release).send().await?, 200).await?;
    ensure!(
        repeat["releaseImpact"]["alreadyRunning"] == true
            && repeat["checks"]
                .as_array()
                .context("missing repeat deployment checks")?
                .iter()
                .any(|check| check["name"] == "releaseImpact"),
        "a repeat development deployment must retain the running release warning"
    );
    let reviewed = response(preflight().send().await?, 200).await?;
    ensure!(
        reviewed["officialRelease"]
            == json!({"version":"1.0.0","sourceCommit":commit,
             "archiveSha256":archive,"structuredAcceptance":true})
    );
    ensure!(reviewed["expectedState"]["officialAppDisabled"] == false);
    sqlx::query("INSERT INTO app_controls(app_id,disabled,changed_by) VALUES($1,true,$2)")
        .bind(app)
        .bind(&developer.id)
        .execute(pool)
        .await?;
    let after = response(preflight().send().await?, 200).await?;
    ensure!(after["expectedState"]["officialAppDisabled"] == true);
    error(
        promote(&reviewed["expectedState"]).send().await?,
        409,
        "state_changed",
    )
    .await?;
    let submitted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM runtime_jobs WHERE app_id=$1 AND environment='prod')",
    )
    .bind(app)
    .fetch_one(pool)
    .await?;
    ensure!(!submitted);
    Ok(())
}

async fn lease_for_registration(h: &Harness, actor: &Actor, registration: &Value) -> Result<Value> {
    let delegate = |actions: Vec<&str>| {
        h.request(actor,Method::POST,"/api/v1/delegations")
        .json(&json!({"appId":registration["appId"],"environment":"dev","name":"workspace","actions":actions,"expiresIn":180}))
    };
    let execute = response(
        delegate(vec!["read", "build", "dev_session", "deploy"])
            .send()
            .await?,
        200,
    )
    .await?;
    let plan = response(delegate(vec!["read"]).send().await?, 200).await?;
    let token = |issued: &Value| -> Result<String> {
        Ok(issued["credential"]["accessToken"]
            .as_str()
            .context("fixture lease credential")?
            .to_owned())
    };
    let instance = registration["appInstanceId"]
        .as_str()
        .context("fixture UUID")?;
    let route = format!("{}/api/v1/app-instances/{instance}", h.origin);
    let input = json!({"idempotencyKey":"workspace-trial","manifest":{"contractVersion":"miy.app/v1alpha1",
        "id":registration["appKey"],"name":"Member app","version":"0.1.0","runtime":{"profile":"rust-web-v1"},
        "ui":{"delivery":"module","moduleEntry":"mf-manifest.json","moduleExport":"./AppRoot","contractVersion":"miy.ui/v1alpha1"},
        "migrations":{"directory":"migrations"},"resources":{"database":"postgresql"},"requestedPermissions":["database","frame:microphone","frame:camera"]},
        "migrations":[{"name":"0001_inventory.sql","sql":"CREATE TABLE quantities (quantity integer NOT NULL);"}]});
    let create = |bearer: String| {
        h.client
            .post(format!("{route}/dev-sessions"))
            .bearer_auth(bearer)
            .json(&input)
    };
    let context = |bearer: String| {
        h.client
            .get(format!("{route}/development-context"))
            .bearer_auth(bearer)
    };
    let plan_context = response(context(token(&plan)?).send().await?, 200).await?;
    ensure!(
        plan_context["actions"]["dev_session"] == false
            && plan_context["actions"]["deploy"] == false
    );
    let deployment = |bearer: String| {
        h.client
            .post(format!("{route}/runtime/preflight"))
            .bearer_auth(bearer)
            .json(
                &json!({"target":{"appId":registration["appId"],"environment":"dev"},
                "action":"deploy","imageId":format!("sha256:{}", "a".repeat(64))}),
            )
    };
    // A missing build can block submission, but an authorized agent can review the deployment.
    response(deployment(token(&execute)?).send().await?, 200).await?;
    ensure!(deployment(token(&plan)?).send().await?.status() == 403);
    ensure!(create(token(&plan)?).send().await?.status() == 403);
    let opened = response(create(token(&execute)?).send().await?, 200).await?;
    ensure!(opened["status"] == "queued");
    let owner = response(context(token(&execute)?).send().await?, 200).await?;
    ensure!(
        owner["actions"]["deploy"] == true
            && owner["preview"]["status"] == "owned"
            && owner["preview"]["sessionId"] == opened["id"]
            && owner["database"]["databaseId"] == opened["databaseId"]
    );
    let other_context = response(context(token(&plan)?).send().await?, 200).await?;
    ensure!(
        other_context["preview"]["status"] == "busy"
            && other_context["preview"].get("sessionId").is_none()
    );
    ensure!(response(create(token(&execute)?).send().await?, 200).await?["id"] == opened["id"]);
    Ok(opened["databaseId"].clone())
}

async fn personal_registration(h: &Harness, other: &Actor) -> Result<()> {
    let member = h.actor("use").await?;
    let pool = &h.state.pool;
    sqlx::query("UPDATE users SET can_develop=false WHERE id=$1")
        .bind(&member.id)
        .execute(pool)
        .await?;
    let register = |actor: &Actor, app: &str| {
        h.request(actor, Method::POST, "/api/v1/app-registrations")
            .json(&json!({"appKey": app, "name": "Member app"}))
    };
    let app = "member-self-service";
    let (first, second) =
        tokio::join!(register(&member, app).send(), register(&member, app).send());
    let receipt = response(first?, 200).await?;
    ensure!(
        receipt["status"] == "approved"
            && receipt["requestedBy"] == member.id
            && receipt["decidedBy"].is_null()
    );
    ensure!(receipt["devVisibility"] == "private");
    ensure!(response(second?, 200).await? == receipt);
    let shared = |choice: &str| {
        h.request(&member, Method::POST, "/api/v1/app-registrations")
            .json(&json!({"appKey":"member-shared","name":"Shared", "devVisibility":choice}))
    };
    let audience = response(shared("shared").send().await?, 200).await?;
    ensure!(audience["devVisibility"] == "shared");
    ensure!(response(shared("shared").send().await?, 200).await? == audience);
    error(
        shared("private").send().await?,
        409,
        "app_dev_visibility_conflict",
    )
    .await?;
    let peer_rights: Vec<(String, String)> = sqlx::query_as(
        "SELECT environment,permission FROM effective_grants WHERE app_id=$1 AND user_id=$2",
    )
    .bind(audience["appId"].as_str().unwrap())
    .bind(&other.id)
    .fetch_all(pool)
    .await?;
    ensure!(peer_rights == vec![("dev".into(), "use".into())]);
    passed(
        "a non-admin creator chooses the dev audience, a peer gets dev use only, retries preserve policy",
    );
    let peer = response(register(other, app).send().await?, 200).await?;
    let internal = receipt["appId"].as_str().context("internal app ID")?;
    let instance = receipt["appInstanceId"]
        .as_str()
        .context("public app UUID")?;
    ensure!(
        peer["appKey"] == app && peer["appInstanceId"] != instance && peer["appId"] != internal
    );
    let context = format!("/api/v1/app-instances/{instance}/development-context");
    let own_context = format!("/api/v1/app-keys/{app}/development-context");
    for path in [&context, &own_context] {
        let result = response(h.request(&member, Method::GET, path).send().await?, 200).await?;
        ensure!(
            result["target"]["appInstanceId"] == instance
                && result.get("permissionReview") == Some(&Value::Null)
                && result["target"]["appKey"] == app
                && result["actions"]["build"] == true
                && result["actions"]["deploy"] == true
        );
    }
    ensure!(
        h.request(other, Method::GET, &context)
            .send()
            .await?
            .status()
            .is_client_error()
    );
    ensure!(
        response(
            h.request(other, Method::GET, &own_context).send().await?,
            200
        )
        .await?["target"]["appInstanceId"]
            == peer["appInstanceId"]
    );
    let (first_database, second_database) = tokio::try_join!(
        lease_for_registration(h, &member, &receipt),
        lease_for_registration(h, other, &peer)
    )?;
    ensure!(first_database != second_database);
    passed(
        "concurrent same-key workspaces have separate database IDs and leases, and planning grants are read-only",
    );
    let grants: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT user_id,environment,permission FROM effective_grants WHERE app_id=$1",
    )
    .bind(internal)
    .fetch_all(pool)
    .await?;
    ensure!(grants == vec![(member.id.clone(), "dev".into(), "develop".into())]);
    let delegate = |actor: &Actor, env: &str| {
        h.request(actor, Method::POST, "/api/v1/delegations")
        .json(&json!({"appId":internal,"environment":env,"actions":["read","build","deploy"],"expiresIn":120,"name":"test"}))
    };
    response(delegate(&member, "dev").send().await?, 200).await?;
    error(delegate(&member, "prod").send().await?, 403, "forbidden").await?;
    error(delegate(other, "dev").send().await?, 403, "forbidden").await?;
    sqlx::query("DELETE FROM grants WHERE app_id=$1")
        .bind(internal)
        .execute(pool)
        .await?;
    response(register(&member, app).send().await?, 200).await?;
    error(delegate(&member, "dev").send().await?, 403, "forbidden").await?;
    sqlx::query("INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,'reserved-for-peer','dev','develop')").bind(&other.id).execute(pool).await?;
    let separate = response(register(&member, "reserved-for-peer").send().await?, 200).await?;
    ensure!(separate["appId"] != "reserved-for-peer");
    for (id, previous, expected) in [
        ("legacy-member", "pending", "approved"),
        ("rejected-member", "rejected", "rejected"),
    ] {
        sqlx::query("INSERT INTO app_registrations(id,app_id,name,actor,status) VALUES($1,$2,'Member app',$3,$4)")
            .bind(Uuid::new_v4()).bind(id).bind(&member.id).bind(previous).execute(pool).await?;
        ensure!(response(register(&member, id).send().await?, 200).await?["status"] == expected);
    }
    // Emulate the worker's committed tombstone; the worker has its own DB tests.
    let retired = Uuid::new_v4();
    let job = Uuid::new_v4();
    sqlx::query("INSERT INTO database_lifecycle_jobs(id,actor,request_id,operation,target,snapshot,reason,state) VALUES($1,$2,$3,'delete_app',$4,'fixture','fixture','succeeded')")
        .bind(job).bind(&member.id).bind(Uuid::new_v4()).bind(retired).execute(pool).await?;
    sqlx::query("INSERT INTO retired_app_instances(id,app_key,owner_subject,job_id,storage_cleanup) VALUES($1,'retired-demo',$2,$3,'{}')")
        .bind(retired).bind(&member.id).bind(job).execute(pool).await?;
    let key = "retired-demo";
    let refused = response(register(&member, key).send().await?, 409).await?;
    ensure!(
        refused["error"]["code"] == "app_reregistration_required"
            && refused["error"]["details"]["previousAppInstanceId"] == retired.to_string()
    );
    let recreate = |previous: Uuid| {
        h.request(&member, Method::POST, "/api/v1/app-registrations")
            .json(&json!({"appKey":key,"name":"Member app","previousAppInstanceId":previous}))
    };
    error(
        recreate(Uuid::new_v4()).send().await?,
        409,
        "stale_app_generation",
    )
    .await?;
    let created = response(recreate(retired).send().await?, 200).await?;
    ensure!(
        created["appInstanceId"] != retired.to_string()
            && response(recreate(retired).send().await?, 200).await? == created
    );
    ensure!(
        response(register(other, key).send().await?, 200).await?["appInstanceId"]
            != created["appInstanceId"]
    );
    error(
        register(&member, key).send().await?,
        409,
        "app_reregistration_required",
    )
    .await?;
    passed(
        "member self-registration, dev-only delegation, concurrent retries, preassigned IDs and legacy decisions",
    );
    Ok(())
}

async fn legacy_registration(h: &Harness, peer: &Actor) -> Result<()> {
    let legacy = h.actor("use").await?;
    let key = "legacy-cli-project";
    let register = |actor: &Actor, field: &str, key: &str| {
        h.request(actor, Method::POST, "/api/v1/app-registrations")
            .json(&json!({(field):key,"name":"CLI project"}))
    };
    let first = response(register(&legacy, "id", key).send().await?, 200).await?;
    ensure!(first["appId"] == key && first["appKey"] == key);
    ensure!(response(register(&legacy, "id", key).send().await?, 200).await? == first);
    error(
        register(peer, "id", key).send().await?,
        409,
        "registration_conflict",
    )
    .await?;
    let second = response(register(peer, "appKey", key).send().await?, 200).await?;
    ensure!(second["appId"] != key && second["appInstanceId"] != first["appInstanceId"]);
    let assigned = "legacy-assigned-by-admin";
    sqlx::query(
        "INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,'dev','develop')",
    )
    .bind(&peer.id)
    .bind(assigned)
    .execute(&h.state.pool)
    .await?;
    error(
        register(&legacy, "id", assigned).send().await?,
        409,
        "app_id_preassigned",
    )
    .await?;
    ensure!(
        response(register(peer, "id", assigned).send().await?, 200).await?["appId"] == assigned
    );
    error(
        register(peer, "id", key).send().await?,
        409,
        "app_instance_cli_required",
    )
    .await?;
    let uuid = first["appInstanceId"].as_str().context("legacy app UUID")?;
    for path in [
        format!("/api/v1/apps/{key}"),
        format!("/api/v1/app-instances/{uuid}"),
    ] {
        let reply = response(h.request(&legacy, Method::GET, &path).send().await?, 200).await?;
        ensure!(reply["app"]["appInstanceId"] == uuid && reply["app"]["id"] == key);
    }
    let context = format!("/api/v1/app-keys/{key}/development-context");
    let own = response(h.request(peer, Method::GET, &context).send().await?, 200).await?;
    ensure!(own["target"]["appInstanceId"] == second["appInstanceId"]);
    let retired_key = "legacy-cli-retired";
    sqlx::query("INSERT INTO legacy_app_aliases VALUES($1,$2)")
        .bind(retired_key)
        .bind(Uuid::new_v4())
        .execute(&h.state.pool)
        .await?;
    error(
        register(&legacy, "id", retired_key).send().await?,
        409,
        "registration_conflict",
    )
    .await?;
    let fresh = response(register(peer, "appKey", retired_key).send().await?, 200).await?;
    ensure!(fresh["appId"] != retired_key);
    sqlx::query("INSERT INTO app_registrations(id,app_id,name,actor,status) VALUES($1,$2,'CLI project',$3,'pending')")
        .bind(Uuid::new_v4()).bind(retired_key).bind(&legacy.id).execute(&h.state.pool).await?;
    error(
        register(&legacy, "id", retired_key).send().await?,
        409,
        "registration_conflict",
    )
    .await?;
    passed(
        "legacy global URLs stay bound across same-key owner registrations, retired aliases and stale pending requests",
    );
    Ok(())
}

async fn fixture_session(h: &Harness, actor: &Actor) -> Result<(Uuid, Value)> {
    let client = Uuid::new_v4();
    let session = Uuid::new_v4();
    let mut tx = h.state.pool.begin().await?;
    let expires: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
        "INSERT INTO cli_sessions(id,user_id,client_id,client_name) VALUES($1,$2,$3,'fixture legacy CLI') RETURNING expires_at",
    ).bind(session).bind(&actor.id).bind(client).fetch_one(&mut *tx).await?;
    let grant = crate::auth_sessions::issue(&mut tx, session, &actor.id, expires)
        .await
        .map_err(|err| anyhow::anyhow!("fixture credential issuance: {}", err.code))?;
    tx.commit().await?;
    Ok((client, grant))
}

/// Run an explicitly supplied, already-published binary against this exact server.
/// Only disposable sessions and the isolated HOME below are visible to it.
async fn legacy_binary(h: &Harness) -> Result<()> {
    let Some(binary) = std::env::var_os("MIY_TEST_LEGACY_CLI") else {
        return Ok(());
    };
    let actor = h.actor("use").await?;
    let (client, grant) = fixture_session(h, &actor).await?;
    // A tester of the shared owner app also has a running deployment of their own on APP.
    let tester = h.actor("develop").await?;
    let (_, tester_grant) = fixture_session(h, &tester).await?;
    let running = Uuid::new_v4();
    sqlx::query("INSERT INTO runtime_jobs(id,app_id,environment,actor,action,idempotency_key,input_hash,status) VALUES($1,$2,'dev',$3,'deploy','claimed-fixture','fixture','running')")
        .bind(running).bind(APP).bind(&tester.id).execute(&h.state.pool).await?;
    let root = tempfile::tempdir()?;
    let path = root.path().join("fixture.json");
    crate::platform::write_private(
        &path,
        &serde_json::to_vec(&json!({
            "origin":h.origin, "clientId":client, "grant":grant,
            "testerAccess":tester_grant["accessToken"], "runningJob":running
        }))?,
    )?;
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/check-cli-build.py");
    // This fixture has no Docker worker. Finish only this developer's test build
    // and retire its CLI job so MCP can submit a second independent deployment.
    let pool = h.state.pool.clone();
    let fixture_actor = actor.id.clone();
    let worker = tokio::spawn(async move {
        loop {
            sqlx::query("UPDATE app_builds SET status='succeeded',step='completed',version='0.1.0',bundle_version='0.17.1',finished_at=now(),image_id='sha256:'||repeat('b',64) WHERE actor=$1 AND app_id='published-cli-app' AND status='queued'")
                .bind(&fixture_actor).execute(&pool).await?;
            let mut tx = pool.begin().await?;
            let first: Option<Uuid> = sqlx::query_scalar("SELECT id FROM runtime_jobs WHERE actor=$1 AND app_id='published-cli-app' AND action='deploy' AND status='queued' FOR UPDATE")
                .bind(&fixture_actor).fetch_optional(&mut *tx).await?;
            if let Some(job) = first {
                // Model the worker's completed dev installation so the actual removal API
                // can check the installation, confirmation, deployment state and permissions.
                let release = Uuid::new_v4();
                let installation = Uuid::new_v4();
                // The development-context check reads the installed manifest to
                // resolve release permissions, just as it does after a real build.
                let manifest = json!({
                    "contractVersion":"miy.app/v1alpha1", "id":"published-cli-app",
                    "name":"Published CLI", "version":"0.1.0", "runtime":{"profile":"rust-web-v1"},
                    "ui":{"delivery":"module","moduleEntry":"mf-manifest.json","moduleExport":"./AppRoot","contractVersion":"miy.ui/v1alpha1"},
                    "resources":{"database":"postgresql"}, "migrations":{"directory":"migrations"},
                    "requestedPermissions":[]
                });
                sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id) VALUES($1,'published-cli-app','0.1.0',repeat('b',64),$2,'sha256:'||repeat('b',64))")
                    .bind(release).bind(manifest).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO installations(id,app_id,environment,release_id,db_status,runtime_status,desired_state,runtime_image) VALUES($1,'published-cli-app','dev',$2,'ready','running','running','sha256:'||repeat('b',64))")
                    .bind(installation).bind(release).execute(&mut *tx).await?;
                sqlx::query("UPDATE runtime_jobs SET status='succeeded',step='complete',installation_id=$2,release_id=$3 WHERE id=$1")
                    .bind(job).bind(installation).bind(release).execute(&mut *tx).await?;
                tx.commit().await?;
                break;
            }
            tx.commit().await?;
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        Ok::<(), sqlx::Error>(())
    });
    let result = tokio::process::Command::new("python3")
        .arg("-B")
        .arg(script)
        .arg("--cli")
        .arg(binary)
        .arg("--legacy-core")
        .arg(path)
        .env("HOME", root.path())
        .output()
        .await?;
    worker.abort();
    sqlx::query("DELETE FROM runtime_jobs WHERE id=$1")
        .bind(running)
        .execute(&h.state.pool)
        .await?;
    ensure!(
        result.status.success(),
        "published CLI regression: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    passed(
        "installed 0.25 submits dev deployment; HTTP MCP cancels queued jobs, rejects claimed work, and admits only confirmed owner dev removals",
    );
    Ok(())
}

/// Legacy coarse permissions stay inert even with an explicit target UUID.
async fn connection_instances(h: &Harness, member: &Actor, admin: &Actor) -> Result<()> {
    let pool = &h.state.pool;
    let key = "peer-db";
    let permission = "app:peer-db:read";
    let mut targets = Vec::new();
    for actor in [member, admin] {
        let registration = response(
            h.request(actor, Method::POST, "/api/v1/app-registrations")
                .json(&json!({"appKey":key,"name":"Peer"}))
                .send()
                .await?,
            200,
        )
        .await?;
        let installation = Uuid::new_v4();
        let release = Uuid::new_v4();
        let internal = registration["appId"].as_str().context("storage ID")?;
        sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest) VALUES($1,$2,'1.0.0',$3,'{}')")
            .bind(release).bind(internal).bind(hash(internal)).execute(pool).await?;
        sqlx::query(
            "INSERT INTO installations(id,app_id,environment,release_id) VALUES($1,$2,'dev',$3)",
        )
        .bind(installation)
        .bind(internal)
        .bind(release)
        .execute(pool)
        .await?;
        targets.push((registration["appInstanceId"].clone(), installation));
    }
    let source = "connection-regression";
    let installation = Uuid::new_v4();
    sqlx::query("INSERT INTO apps(id,name) VALUES($1,'Consent source')")
        .bind(source)
        .execute(pool)
        .await?;
    let mut releases = Vec::new();
    for version in ["1.0.0", "2.0.0"] {
        let release = Uuid::new_v4();
        let manifest = json!({"contractVersion":"miy.app/v1alpha1","id":source,"name":"Consent source","version":version,
            "runtime":{"profile":"rust-web-v1"},"ui":{"delivery":"module","moduleEntry":"mf-manifest.json","moduleExport":"./AppRoot","contractVersion":"miy.ui/v1alpha1"},
            "resources":{"database":"postgresql"},"migrations":{"directory":"migrations"},"requestedPermissions":[permission]});
        sqlx::query(
            "INSERT INTO releases(id,app_id,version,artifact_hash,manifest) VALUES($1,$2,$3,$4,$5)",
        )
        .bind(release)
        .bind(source)
        .bind(version)
        .bind(hash(version))
        .bind(manifest)
        .execute(pool)
        .await?;
        releases.push(release);
    }
    let release = releases[0];
    sqlx::query(
        "INSERT INTO installations(id,app_id,environment,release_id) VALUES($1,$2,'dev',$3)",
    )
    .bind(installation)
    .bind(source)
    .bind(release)
    .execute(pool)
    .await?;
    let path = format!("/api/v1/installations/{installation}/permissions");
    let approve = |revision, release: Uuid, binding: Value| {
        h.request(admin,Method::PUT,&path)
        .json(&json!({"releaseId":release,"expectedRevision":revision,"permissions":[permission],"connectionTargets":binding}))
    };
    for binding in [
        json!({}),
        json!({(permission):targets[0].0}),
        json!({(permission):targets[1].0}),
    ] {
        error(
            approve(0, release, binding).send().await?,
            400,
            "use_provider_sharing",
        )
        .await?;
    }
    let current = response(h.request(admin, Method::GET, &path).send().await?, 200).await?;
    ensure!(
        current["requestedPermissions"] == json!([permission])
            && current["approvedPermissions"] == json!([])
    );
    passed("same-key legacy grants rejected even with explicit bindings");
    Ok(())
}

async fn catalog_registration_race(h: &Harness, employee: &Actor) -> Result<()> {
    let app = "contested-catalog-id";
    let input = json!({"schemaVersion":1,"apps":[{"appId":app,"name":"Product","defaultInstall":false,"releases":[]}]});
    let file = tempfile::NamedTempFile::new()?;
    std::fs::write(file.path(), serde_json::to_vec(&input)?)?;
    let request = h
        .request(employee, Method::POST, "/api/v1/app-registrations")
        .json(&json!({"appKey":app,"name":"Local application"}));
    let (register, import) = tokio::join!(
        request.send(),
        crate::official_catalog::sync_file(&h.state.pool, file.path()),
    );
    import?;
    let personal = response(register?, 200).await?;
    ensure!(personal["appKey"] == app && personal["appId"] != app);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM apps WHERE app_key=$1")
        .bind(app)
        .fetch_one(&h.state.pool)
        .await?;
    ensure!(count == 2);
    Ok(())
}
async fn interrupted(h: &Harness, actor: &Actor) -> Result<()> {
    h.finish_fixtures().await?;
    let payload = b"correct complete upload";
    let key = Uuid::new_v4();
    error(
        h.upload(actor, key, payload)
            .body(vec![b'x'; payload.len()])
            .send()
            .await?,
        400,
        "invalid_source_archive",
    )
    .await?;
    let incomplete = h.by_request(actor, key).await?;
    let build = id(&incomplete)?;
    ensure!(
        incomplete["status"] == "receiving" && incomplete["step"] == "upload_incomplete",
        "bad hash lost resumable identity"
    );
    let part = server_build::root()?.join(format!("{build}.part"));
    ensure!(
        !part.exists() && !server_build::archive_path(build)?.exists(),
        "failed transfer retained bytes"
    );
    let mut lock = h.state.pool.acquire().await?;
    lock.close_on_drop();
    sqlx::query("SELECT pg_advisory_lock(hashtextextended($1,0))")
        .bind(format!("build-upload:{build}"))
        .execute(&mut *lock)
        .await?;
    std::fs::write(&part, b"another active receiver")?;
    let blocked = h.post(actor, key, payload).await?;
    ensure!(
        id(&blocked)? == build
            && blocked["status"] == "receiving"
            && std::fs::read(&part)? == b"another active receiver",
        "reconnect disturbed active transfer"
    );
    sqlx::query("SELECT pg_advisory_unlock(hashtextextended($1,0))")
        .bind(format!("build-upload:{build}"))
        .execute(&mut *lock)
        .await?;
    drop(lock);
    let resumed = h.post(actor, key, payload).await?;
    ensure!(
        id(&resumed)? == build && resumed["status"] == "queued" && !part.exists(),
        "incomplete upload did not reuse original receipt"
    );
    // The source was atomically published but the queue update was lost.
    sqlx::query("UPDATE app_builds SET status='receiving',step='receiving' WHERE id=$1")
        .bind(build)
        .execute(&h.state.pool)
        .await?;
    let recovered = h.post(actor, key, payload).await?;
    ensure!(
        id(&recovered)? == build && recovered["status"] == "queued",
        "published source receipt did not recover"
    );
    passed(
        "hash failure cleanup, active transfer exclusion and reconnect after publication-before-queue",
    );
    Ok(())
}
async fn lost_upload_lock(h: &Harness, actor: &Actor) -> Result<()> {
    h.finish_fixtures().await?;
    let key = Uuid::new_v4();
    let payload = b"source survives an interrupted database upload lock";
    let (send, recv) =
        tokio::sync::mpsc::channel::<std::result::Result<Vec<u8>, std::io::Error>>(2);
    let body = futures_util::stream::unfold(recv, |mut recv| async {
        recv.recv().await.map(|chunk| (chunk, recv))
    });
    let request = h
        .upload(actor, key, payload)
        .body(reqwest::Body::wrap_stream(body));
    let pending = tokio::spawn(async move { request.send().await });
    send.send(Ok(payload[..8].to_vec())).await?;
    let build = h.wait_partial(actor, key).await?;
    // Terminate only this disposable database's connection holding our exact
    // build-upload lock. A normal replay can now own the source transfer.
    let pid: i32 = sqlx::query_scalar("SELECT pid FROM pg_locks WHERE locktype='advisory' AND granted AND objsubid=1 AND classid=((hashtextextended($1,0)>>32)&4294967295)::oid AND objid=(hashtextextended($1,0)&4294967295)::oid")
        .bind(format!("build-upload:{build}"))
        .fetch_one(&h.state.pool)
        .await?;
    let stopped: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1)")
        .bind(pid)
        .fetch_one(&h.state.pool)
        .await?;
    ensure!(stopped, "fixture upload connection was not stopped");
    let resumed = h.post(actor, key, payload).await?;
    ensure!(
        id(&resumed)? == build && resumed["status"] == "queued",
        "lock-loss replay did not recover original job"
    );
    send.send(Ok(payload[8..].to_vec())).await?;
    drop(send);
    let abandoned = pending.await??;
    ensure!(
        abandoned.status().is_server_error(),
        "abandoned upload retained its lost lock"
    );
    ensure!(
        crate::source_archive::digest(&server_build::archive_path(build)?)? == hash(payload),
        "abandoned upload removed or replaced resumed bytes"
    );
    ensure!(
        h.by_request(actor, key).await?["status"] == "queued",
        "abandoned upload changed resumed state"
    );
    passed("lost upload lock cannot remove a completed reconnect's source");
    Ok(())
}
async fn permissions(h: &Harness, actor: &Actor) -> Result<()> {
    h.finish_fixtures().await?;
    let payload = b"authorization fixture";
    let key = Uuid::new_v4();
    let unauth = h
        .client
        .post(format!("{}/api/v1/apps/{APP}/builds", h.origin))
        .body(payload.to_vec())
        .send()
        .await?;
    ensure!(
        unauth.status().as_u16() == 403,
        "portal upload without a non-browser credential bypassed its purpose boundary"
    );
    let viewer = h.actor("use").await?;
    error(
        h.upload(&viewer, Uuid::new_v4(), payload)
            .body(payload.to_vec())
            .send()
            .await?,
        403,
        "forbidden",
    )
    .await?;
    let job = h.post(actor, key, payload).await?;
    let build = id(&job)?;
    let other = h.actor("develop").await?;
    for suffix in [
        format!("/api/v1/builds/{build}"),
        format!("/api/v1/builds/{build}/logs"),
    ] {
        error(
            h.request(&other, Method::GET, &suffix).send().await?,
            403,
            "forbidden",
        )
        .await?;
    }
    sqlx::query("DELETE FROM grants WHERE user_id=$1 AND app_id=$2")
        .bind(&actor.id)
        .bind(APP)
        .execute(&h.state.pool)
        .await?;
    error(
        h.request(actor, Method::GET, &format!("/api/v1/builds/{build}"))
            .send()
            .await?,
        403,
        "forbidden",
    )
    .await?;
    error(
        h.upload(actor, key, payload)
            .body(payload.to_vec())
            .send()
            .await?,
        403,
        "forbidden",
    )
    .await?;
    sqlx::query("INSERT INTO grants VALUES($1,$2,'dev','develop')")
        .bind(&actor.id)
        .bind(APP)
        .execute(&h.state.pool)
        .await?;
    // Revoke while the actual HTTP body is suspended between two chunks.
    let key = Uuid::new_v4();
    let payload = b"permission changes midway through this upload";
    let (send, recv) =
        tokio::sync::mpsc::channel::<std::result::Result<Vec<u8>, std::io::Error>>(2);
    let body = futures_util::stream::unfold(recv, |mut recv| async {
        recv.recv().await.map(|chunk| (chunk, recv))
    });
    let request = h
        .upload(actor, key, payload)
        .body(reqwest::Body::wrap_stream(body));
    let pending = tokio::spawn(async move { request.send().await });
    send.send(Ok(payload[..8].to_vec())).await?;
    let interrupted_id = h.wait_partial(actor, key).await?;
    sqlx::query("DELETE FROM grants WHERE user_id=$1 AND app_id=$2")
        .bind(&actor.id)
        .bind(APP)
        .execute(&h.state.pool)
        .await?;
    send.send(Ok(payload[8..].to_vec())).await?;
    drop(send);
    error(pending.await??, 403, "forbidden").await?;
    let status: String = sqlx::query_scalar("SELECT status FROM app_builds WHERE id=$1")
        .bind(interrupted_id)
        .fetch_one(&h.state.pool)
        .await?;
    ensure!(
        status == "receiving",
        "revoked actor queued a completed upload"
    );
    sqlx::query("INSERT INTO grants VALUES($1,$2,'dev','develop')")
        .bind(&actor.id)
        .bind(APP)
        .execute(&h.state.pool)
        .await?;
    ensure!(
        id(&h.post(actor, key, payload).await?)? == interrupted_id,
        "grant restoration lost resumable identity"
    );
    sqlx::query("UPDATE users SET enabled=false WHERE id=$1")
        .bind(&actor.id)
        .execute(&h.state.pool)
        .await?;
    let denied = h
        .request(actor, Method::GET, &format!("/api/v1/builds/{build}"))
        .send()
        .await?;
    ensure!(
        matches!(denied.status().as_u16(), 401 | 403),
        "disabled user retained build access"
    );
    sqlx::query("UPDATE users SET enabled=true WHERE id=$1")
        .bind(&actor.id)
        .execute(&h.state.pool)
        .await?;
    // Disabling legitimately revokes the old CLI token; this fixture issues a new one.
    sqlx::query("INSERT INTO cli_tokens(token_hash,user_id) VALUES($1,$2) ON CONFLICT(token_hash) DO NOTHING").bind(hash(&actor.token)).bind(&actor.id).execute(&h.state.pool).await?;
    passed(
        "anonymous/use-only/other-actor denial, read revocation, mid-upload revocation and disabled user",
    );
    Ok(())
}
async fn quotas(h: &Harness, actor: &Actor) -> Result<()> {
    h.finish_fixtures().await?;
    h.post(actor, Uuid::new_v4(), b"actor quota one").await?;
    h.post(actor, Uuid::new_v4(), b"actor quota two").await?;
    error(
        h.upload(actor, Uuid::new_v4(), b"actor quota three")
            .body(b"actor quota three".to_vec())
            .send()
            .await?,
        409,
        "build_queue_full",
    )
    .await?;
    h.finish_fixtures().await?;
    let mut actors = Vec::new();
    for _ in 0..12 {
        actors.push(h.actor("develop").await?);
    }
    let requests = actors.iter().enumerate().map(|(n, a)| {
        h.upload(a, Uuid::new_v4(), format!("global quota {n}").as_bytes())
            .body(format!("global quota {n}"))
            .send()
    });
    let outcomes = futures_util::future::join_all(requests).await;
    let mut accepted = 0;
    let mut denied = 0;
    for result in outcomes {
        let result = result?;
        match result.status().as_u16() {
            200 => {
                accepted += 1;
            }
            409 => {
                error(result, 409, "build_queue_full").await?;
                denied += 1;
            }
            _ => anyhow::bail!("unexpected quota response"),
        }
    }
    ensure!(
        accepted == 8 && denied == 4,
        "parallel global admission exceeded bounded queue"
    );
    let total: i64 =
        sqlx::query_scalar("SELECT count(*) FROM app_builds WHERE status IN ('queued','running')")
            .fetch_one(&h.state.pool)
            .await?;
    ensure!(total == 8, "global cap differs from committed queue");
    passed("actor and concurrent global queue limits");
    Ok(())
}
async fn log_pages(h: &Harness, actor: &Actor) -> Result<()> {
    h.finish_fixtures().await?;
    let build = id(&h
        .post(actor, Uuid::new_v4(), b"bounded log fixture")
        .await?)?;
    let chunks: Vec<_> = (0..12).map(|n| format!("검사 {n}\0\x1b\t완료\n")).collect();
    let results = futures_util::future::join_all(
        chunks
            .iter()
            .map(|text| server_build::append_log(&h.state.pool, build, text)),
    )
    .await;
    for result in results {
        result?;
    }
    let first = response(
        h.request(
            actor,
            Method::GET,
            &format!("/api/v1/builds/{build}/logs?after=0&limit=2"),
        )
        .send()
        .await?,
        200,
    )
    .await?;
    ensure!(
        first["logs"].as_array().is_some_and(|v| v.len() == 2)
            && first["nextSequence"] == 2
            && first["terminal"] == false,
        "initial log page is invalid"
    );
    for row in first["logs"].as_array().unwrap() {
        ensure!(
            !row["text"].as_str().unwrap().contains(['\0', '\x1b']),
            "terminal control survived log persistence"
        );
    }
    server_build::append_log(
        &h.state.pool,
        build,
        &"x".repeat(server_build::MAX_LOG_BYTES + 100),
    )
    .await?;
    server_build::append_log(&h.state.pool, build, "discard after cap").await?;
    let bytes: i64 =
        sqlx::query_scalar("SELECT sum(octet_length(text)) FROM app_build_logs WHERE build_id=$1")
            .bind(build)
            .fetch_one(&h.state.pool)
            .await?;
    ensure!(
        bytes == server_build::MAX_LOG_BYTES as i64,
        "durable logs exceeded or miscounted byte cap"
    );
    sqlx::query("UPDATE app_builds SET status='failed',error_code='fixture_terminal' WHERE id=$1")
        .bind(build)
        .execute(&h.state.pool)
        .await?;
    let last = response(
        h.request(
            actor,
            Method::GET,
            &format!("/api/v1/builds/{build}/logs?after=2"),
        )
        .send()
        .await?,
        200,
    )
    .await?;
    ensure!(
        last["terminal"] == true && last["truncated"] == true,
        "terminal pagination lost truncation/terminal state"
    );
    let logs = last["logs"].as_array().context("logs array absent")?;
    for (n, line) in logs.iter().enumerate() {
        ensure!(
            line["sequence"] == (n + 3) as u64,
            "concurrent log sequence gap"
        );
    }
    let maximum = last["nextSequence"]
        .as_i64()
        .context("last sequence absent")?;
    let empty = response(
        h.request(
            actor,
            Method::GET,
            &format!("/api/v1/builds/{build}/logs?after={maximum}"),
        )
        .send()
        .await?,
        200,
    )
    .await?;
    ensure!(
        empty["logs"].as_array().unwrap().is_empty() && empty["terminal"] == true,
        "resume repeated final logs"
    );
    for after in [-1, maximum + 1] {
        error(
            h.request(
                actor,
                Method::GET,
                &format!("/api/v1/builds/{build}/logs?after={after}"),
            )
            .send()
            .await?,
            400,
            "invalid_build_log_cursor",
        )
        .await?;
    }
    passed(
        "concurrent ordered logs, UTF-8/control sanitation, exact2MiB cap and reconnect cursors",
    );
    Ok(())
}

async fn release_sources(h: &Harness, actor: &Actor) -> Result<()> {
    let pool = &h.state.pool;
    let viewer = h.actor("use").await?;
    let colleague = h.actor("develop").await?;
    for (version, keep) in [("1.4.0", false), ("1.5.0", true)] {
        let bytes = format!("immutable source for {version}").into_bytes();
        let release = Uuid::new_v4();
        let hash = hash(&bytes);
        let image = format!("sha256:{hash}");
        let build = id(&h.post(actor, Uuid::new_v4(), &bytes).await?)?;
        let archive = server_build::archive_path(build)?;
        let row = sqlx::query("UPDATE app_builds SET status='succeeded',finished_at=now(),version=$2,image_id=$3 WHERE id=$1 RETURNING *")
            .bind(build).bind(version).bind(&image).fetch_one(pool).await?;
        if keep {
            crate::release_source::retain_build(&archive, &row).await?;
        }
        std::fs::remove_file(archive)?;
        sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id,source_commit) VALUES($1,$2,$3,$4,'{}',$5,repeat('a',40))")
            .bind(release).bind(APP).bind(version).bind(&hash).bind(image).execute(pool).await?;
        let path = format!("/api/v1/apps/{APP}/releases/{release}/source");
        let get = |actor| h.request(actor, Method::GET, &path);
        let put = |actor, bytes: Vec<u8>| h.request(actor, Method::PUT, &path).body(bytes);
        error(get(&viewer).send().await?, 403, "forbidden").await?;
        error(put(&viewer, bytes.clone()).send().await?, 403, "forbidden").await?;
        if !keep {
            error(get(actor).send().await?, 404, "release_source_missing").await?;
            error(
                put(actor, vec![0; bytes.len()]).send().await?,
                409,
                "release_source_digest_mismatch",
            )
            .await?;
            error(get(actor).send().await?, 404, "release_source_missing").await?;
            let (first, replay) = tokio::join!(
                put(actor, bytes.clone()).send(),
                put(&colleague, bytes.clone()).send()
            );
            for restored in [first?, replay?] {
                let restored = response(restored, 200).await?;
                ensure!(
                    restored["releaseId"] == release.to_string()
                        && restored["archiveSha256"] == hash
                );
            }
        }
        error(
            h.request(
                actor,
                Method::GET,
                &format!("/api/v1/apps/{APP}/releases/{}/source", Uuid::new_v4()),
            )
            .send()
            .await?,
            404,
            "release_source_receipt_unavailable",
        )
        .await?;
        let download = get(&colleague).send().await?;
        ensure!(download.status().is_success());
        ensure!(download.headers()["x-miy-archive-sha256"] == hash);
        ensure!(download.headers()["cache-control"] == "private, no-store");
        ensure!(download.bytes().await?.as_ref() == bytes.as_slice());
        error(
            put(actor, vec![0; bytes.len()]).send().await?,
            409,
            "release_source_digest_mismatch",
        )
        .await?;
        ensure!(get(actor).send().await?.bytes().await?.as_ref() == bytes.as_slice());
        if keep {
            let retained = h
                .state
                .artifacts
                .join(".builds/sources")
                .join(APP)
                .join(format!("{hash}.tar"));
            let corrupt = vec![0; bytes.len()];
            std::fs::write(&retained, &corrupt)?;
            error(
                get(actor).send().await?,
                503,
                "release_source_bytes_invalid",
            )
            .await?;
            error(put(&viewer, bytes.clone()).send().await?, 403, "forbidden").await?;
            error(
                put(actor, corrupt.clone()).send().await?,
                409,
                "release_source_digest_mismatch",
            )
            .await?;
            ensure!(std::fs::read(&retained)? == corrupt);
            let restored = response(put(&colleague, bytes.clone()).send().await?, 200).await?;
            ensure!(restored["archiveSha256"] == hash);
            ensure!(get(actor).send().await?.bytes().await?.as_ref() == bytes);
        }
    }
    passed(
        "immutable release source retention, authorized download, concurrent verified historical restore and repair of corrupted bytes",
    );
    Ok(())
}

#[tokio::test]
#[ignore = "disposable PostgreSQL only; run scripts/check-server-builds.py"]
async fn durable_server_build_api() -> Result<()> {
    let root = PathBuf::from(std::env::var("MIY_SERVER_BUILD_AUDIT")?);
    let config: Value = serde_json::from_slice(&std::fs::read(root.join("fixture.json"))?)?;
    ensure!(
        config["kind"] == "server-build-api" && config["database"] == "miy_build_audit",
        "not an owned build fixture"
    );
    let url = url::Url::parse(&std::env::var("DATABASE_URL")?)?;
    ensure!(
        url.host_str() == Some("127.0.0.1")
            && url.path() == "/miy_build_audit"
            && url.port().is_some(),
        "refusing non-fixture database"
    );
    ensure!(
        std::env::var("MIY_ARTIFACTS")? == root.join("artifacts").to_string_lossy(),
        "fixture artifacts differ"
    );
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(24)
        .connect(url.as_str())
        .await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables WHERE table_schema='public'",
    )
    .fetch_one(&pool)
    .await?;
    ensure!(count == 0, "fixture database is not fresh");
    let migrations = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations/core");
    let old = tempfile::tempdir()?;
    for file in std::fs::read_dir(&migrations)? {
        let file = file?;
        if file.file_name().to_string_lossy().as_ref() < "0015" {
            std::fs::copy(file.path(), old.path().join(file.file_name()))?;
        }
    }
    sqlx::migrate::Migrator::new(old.path())
        .await?
        .run(&pool)
        .await?;
    sqlx::query("INSERT INTO apps(id,name) VALUES('build-preserved','Preserved app')")
        .execute(&pool)
        .await?;
    sqlx::raw_sql("INSERT INTO users(id,name) VALUES('original-owner','Original');
          INSERT INTO app_registrations(id,app_id,name,actor,status) VALUES(gen_random_uuid(),'build-preserved','Preserved app','original-owner','approved')")
        .execute(&pool).await?;
    sqlx::migrate::Migrator::new(migrations.as_path())
        .await?
        .run(&pool)
        .await?;
    let migrated:bool=sqlx::query_scalar("SELECT a.owner_subject='original-owner' AND r.app_instance_id=a.app_instance_id
           AND legacy.app_instance_id=a.app_instance_id AND a.app_key=a.id
           FROM apps a JOIN app_registrations r ON r.app_id=a.id JOIN legacy_app_aliases legacy ON legacy.app_key=a.id WHERE a.id='build-preserved'")
        .fetch_one(&pool).await?;
    ensure!(
        migrated,
        "existing registration and bookmark must preserve the original app"
    );
    crate::official_catalog::regression(&pool)
        .await
        .context("catalog import and release constraints")?;
    let retained: String = sqlx::query_scalar("SELECT name FROM apps WHERE id='build-preserved'")
        .fetch_one(&pool)
        .await?;
    ensure!(
        retained == "Preserved app",
        "additive build migration changed existing apps"
    );
    passed("0014-to-current migration preserves unrelated app");
    sqlx::query("INSERT INTO apps(id,name) VALUES($1,'Build API fixture')")
        .bind(APP)
        .execute(&pool)
        .await?;
    let identity = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let issuer = format!("http://{}", identity.local_addr()?);
    let api = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", api.local_addr()?);
    let metadata = json!({"issuer":issuer,"authorization_endpoint":format!("{issuer}/authorize"),"token_endpoint":format!("{issuer}/token"),"jwks_uri":format!("{issuer}/jwks"),"introspection_endpoint":format!("{issuer}/introspect"),"end_session_endpoint":format!("{issuer}/logout")});
    let router = axum::Router::new()
        .route(
            "/.well-known/openid-configuration",
            axum::routing::get(move || {
                let value = metadata.clone();
                async move { Json(value) }
            }),
        )
        .route(
            "/jwks",
            axum::routing::get(|| async { Json(json!({"keys":[]})) }),
        );
    let oidc = tokio::spawn(async move { axum::serve(identity, router).await });
    unsafe {
        std::env::set_var("MIY_ORIGIN", &origin);
        std::env::set_var("MIY_CONSOLE_ORIGIN", &issuer);
        std::env::set_var("MIY_ISSUER", &issuer);
        std::env::set_var("MIY_DEV_LOGIN", "0");
        // Core requires the dev portal and a frame origin pool to start. This
        // regression never opens them; the names are loopback and never bound.
        std::env::set_var("MIY_DEV_PORTAL_ORIGIN", "http://127.0.0.1:2");
        std::env::set_var("MIY_APP_FRAME_ORIGIN", "http://127.0.0.1:{port}");
        std::env::set_var("MIY_APP_FRAME_PORTS", "3-9");
    }
    let state = State {
        pool: pool.clone(),
        auth: Arc::new(auth::Auth::new().await?),
        artifacts: root.join("artifacts"),
    };
    // Portal hosts can mount an SPA fallback after obtaining the API router.
    // Both legacy and UUID routes must still reach their protected handlers.
    let router =
        crate::http::router(state.clone()).fallback(|| async { axum::http::StatusCode::NOT_FOUND });
    let server = tokio::spawn(async move { axum::serve(api, router).await });
    let h = Harness {
        state,
        client: Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()?,
        origin,
    };
    let actor = h.actor("develop").await?;
    identities(&h, &actor).await.context("request identities")?;
    interrupted(&h, &actor).await.context("upload recovery")?;
    lost_upload_lock(&h, &actor)
        .await
        .context("upload connection loss")?;
    h.finish_fixtures().await?;
    let storage_request = Uuid::new_v4();
    let payload = b"verified source retained across storage waits";
    let build = id(&h.post(&actor, storage_request, payload).await?)?;
    crate::server_build_worker::tests::storage_recovery(&pool, build).await?;
    ensure!(id(&h.by_request(&actor, storage_request).await?)? == build);
    ensure!(std::fs::read(server_build::archive_path(build)?)? == payload);
    h.finish_fixtures().await?;
    passed("automatic cache recovery, bounded same-ID storage wait and retained upload");
    permissions(&h, &actor)
        .await
        .context("permission boundaries")?;
    quotas(&h, &actor).await.context("queue bounds")?;
    log_pages(&h, &actor)
        .await
        .context("bounded log observations")?;
    release_sources(&h, &actor)
        .await
        .context("release source archive")?;
    let untouched: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM runtime_jobs),(SELECT count(*) FROM installations)",
    )
    .fetch_one(&pool)
    .await?;
    ensure!(
        untouched == (0, 0),
        "build admission mutated runtime lifecycle state"
    );
    queued_cancel::run(&h)
        .await
        .context("queued dev job cancellation")?;
    personal_registration(&h, &actor).await?;
    legacy_registration(&h, &actor).await?;
    legacy_binary(&h).await?;
    catalog_admission(&h, &actor)
        .await
        .context("official app build admission")?;
    let legacy_cli = std::env::var_os("MIY_TEST_LEGACY_CLI").is_some();
    let summary = json!({"passed":true,"suite":"server-build-api","storage":"owned disposable PostgreSQL","transport":"real loopback HTTP","groups":16 + u8::from(legacy_cli),"dockerBuildExecuted":false,"buildAdmissionPreservesRuntime":true,"queuedDevCancellation":true,"publishedCli":legacy_cli});
    std::fs::write(
        root.join("summary.json"),
        serde_json::to_vec_pretty(&summary)?,
    )?;
    server.abort();
    oidc.abort();
    pool.close().await;
    Ok(())
}
