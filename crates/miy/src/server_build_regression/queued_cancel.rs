//! Dev cancellation uses job identity, current permissions and worker state.
use super::{Actor, Harness, error, id, passed, response};
use anyhow::{Context, Result, ensure};
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};
use std::time::Duration;
use uuid::Uuid;

fn cancel(h: &Harness, actor: &Actor, job: Uuid) -> RequestBuilder {
    h.request(
        actor,
        Method::POST,
        &format!("/api/v1/dev/jobs/{job}/cancel"),
    )
}

async fn cancelled(reply: reqwest::Response, job: Uuid, kind: &str) -> Result<()> {
    let receipt = response(reply, 200).await?;
    ensure!(
        id(&receipt)? == job
            && receipt["kind"] == kind
            && receipt["status"] == "cancelled"
            && receipt["step"] == "cancelled",
        "{kind} cancellation receipt differs from the submitted job"
    );
    Ok(())
}

async fn recent(h: &Harness, actor: &Actor) -> Result<Vec<Value>> {
    let list = response(
        h.request(actor, Method::GET, "/api/v1/dev/jobs")
            .send()
            .await?,
        200,
    )
    .await?;
    serde_json::from_value(list["jobs"].clone()).context("dev jobs list")
}

// Existing CLI job readers understand "failed" as a terminal state.
fn terminal_receipt(receipt: &Value, job: Uuid) -> Result<()> {
    ensure!(
        id(receipt)? == job
            && receipt["status"] == "failed"
            && receipt["step"] == "cancelled"
            && receipt["errorCode"] == "job_cancelled"
            && receipt["retryable"] == false,
        "job read or original submission replay lost the cancellation"
    );
    Ok(())
}

async fn wait_for_lock(pool: &sqlx::PgPool, holder: i32) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(holder)
            .fetch_one(pool)
            .await?;
            if waiting {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .context("worker or cancellation did not reach the held lock")??;
    Ok(())
}

pub(super) async fn run(h: &Harness) -> Result<()> {
    let pool = &h.state.pool;
    let owner = h.actor("use").await?;
    let developer = h.actor("use").await?;
    let tester = h.actor("use").await?;
    let app = response(
        h.request(&owner, Method::POST, "/api/v1/app-registrations")
            .json(&json!({"appKey":"queued-cancel","name":"Queue cancellation", "devVisibility":"shared"}))
            .send().await?, 200,
    ).await?;
    let app = app["appId"].as_str().context("registered app")?;
    sqlx::query(
        "INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,'dev','develop')",
    )
    .bind(&developer.id)
    .bind(app)
    .execute(pool)
    .await?;

    let upload =
        |key: Uuid, content: &'static [u8]| h.upload_for(app, &owner, key, content).body(content);
    let source = id(&response(upload(Uuid::new_v4(), b"release image").send().await?, 200).await?)?;
    let image = format!("sha256:{}", "b".repeat(64));
    sqlx::query("UPDATE app_builds SET status='succeeded',step='completed',image_id=$2,version='1.0.0',finished_at=now() WHERE id=$1")
        .bind(source).bind(&image).execute(pool).await?;
    let path = format!("/api/v1/apps/{app}/runtime");
    let plan = response(
        h.request(&owner, Method::POST, &format!("{path}/preflight"))
            .json(&json!({"action":"deploy","target":{"appId":app,"environment":"dev"},"imageId":image}))
            .send().await?, 200,
    ).await?;
    ensure!(plan["canSubmit"] == true);
    let submit = |key: Uuid| {
        h.request(&owner, Method::POST, &path).json(
            &json!({"action":"deploy","environment":"dev","imageId":image,
            "expectedState":plan["expectedState"],"idempotencyKey":key}),
        )
    };
    let build_key = Uuid::new_v4();
    let deploy_key = Uuid::new_v4();
    let build = id(&response(upload(build_key, b"cancel me").send().await?, 200).await?)?;
    let deploy = id(&response(submit(deploy_key).send().await?, 200).await?)?;
    let jobs = [(build, "build"), (deploy, "deployment")];
    let visible = recent(h, &owner).await?;
    for (job, kind) in jobs {
        ensure!(visible.iter().any(|item| item["id"] == json!(job)
            && item["kind"] == kind
            && item["canCancel"] == true
            && item["createdAt"].is_string()
            && item["finishedAt"].is_null()
            && item["errorCode"].is_null()));
    }
    ensure!(
        visible.iter().any(|item| item["id"] == json!(source)
            && item["version"] == "1.0.0"
            && item["finishedAt"].is_string()
            && item["canCancel"] == false),
        "finished build lost its version or finish time in the dev jobs list"
    );

    let wrong_target = cancel(h, &owner, build).query(&[("appId", "other-app")]);
    error(wrong_target.send().await?, 409, "job_target_mismatch").await?;

    for actor in [&developer, &tester] {
        ensure!(
            recent(h, actor).await?.is_empty(),
            "dev jobs list exposed another user's job"
        );
        for (job, _) in jobs {
            let status = cancel(h, actor, job).send().await?.status().as_u16();
            ensure!(
                matches!(status, 403 | 404),
                "other user could cancel the owner's job"
            );
        }
    }
    sqlx::query("DELETE FROM grants WHERE user_id=$1 AND app_id=$2 AND environment='dev' AND permission='develop'")
        .bind(&owner.id).bind(app).execute(pool).await?;
    ensure!(
        recent(h, &owner).await?.is_empty(),
        "revoked grants still expose dev jobs"
    );
    for (job, _) in jobs {
        let status = cancel(h, &owner, job).send().await?.status().as_u16();
        ensure!(
            status == 403,
            "cancel after develop grant revocation returned HTTP {status}"
        );
    }
    sqlx::query(
        "INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,'dev','develop')",
    )
    .bind(&owner.id)
    .bind(app)
    .execute(pool)
    .await?;

    let (left, right) = tokio::try_join!(
        cancel(h, &owner, build).query(&[("appId", app)]).send(),
        cancel(h, &owner, build).json(&json!({})).send(),
    )?;
    cancelled(left, build, "build").await?;
    cancelled(right, build, "build").await?;
    // Hold the same lock a real deployment acquires after selecting its queued
    // job. Cancel while the worker waits, then let its stale selection proceed.
    let mut gate = pool.begin().await?;
    let holder: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *gate)
        .await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(format!("runtime:{app}:dev"))
        .execute(&mut *gate)
        .await?;
    let before_claim = async {
        wait_for_lock(pool, holder).await?;
        cancelled(
            cancel(h, &owner, deploy).send().await?,
            deploy,
            "deployment",
        )
        .await?;
        gate.commit().await?;
        Ok::<(), anyhow::Error>(())
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::try_join!(crate::runtime::tick(pool), before_claim)
    })
    .await??;
    cancelled(
        cancel(h, &owner, deploy).send().await?,
        deploy,
        "deployment",
    )
    .await?;

    ensure!(
        !crate::server_build::archive_path(build)?.exists(),
        "cancelled build retained its queued source upload"
    );
    let visible = recent(h, &owner).await?;
    for (job, _) in jobs {
        ensure!(visible.iter().any(|item| item["id"] == json!(job)
            && item["step"] == "cancelled"
            && item["errorCode"] == "job_cancelled"
            && item["finishedAt"].is_string()
            && item["canCancel"] == false));
    }

    for (job, route) in [(build, "builds"), (deploy, "runtime/jobs")] {
        let read = response(
            h.request(&owner, Method::GET, &format!("/api/v1/{route}/{job}"))
                .send()
                .await?,
            200,
        )
        .await?;
        terminal_receipt(&read, job)?;
    }
    terminal_receipt(
        &response(upload(build_key, b"cancel me").send().await?, 200).await?,
        build,
    )?;
    terminal_receipt(
        &response(submit(deploy_key).send().await?, 200).await?,
        deploy,
    )?;
    let events: Vec<String> =
        sqlx::query_scalar("SELECT action FROM audit WHERE actor=$1 AND target=$2 ORDER BY id")
            .bind(&owner.id)
            .bind(format!("app:{app}:environment:dev:job:{deploy}"))
            .fetch_all(pool)
            .await?;
    ensure!(
        events == ["runtime.deploy.requested", "runtime.deploy.cancelled"],
        "replayed deployment or cancellation duplicated audit events"
    );
    error(
        h.request(
            &owner,
            Method::POST,
            &format!("/api/v1/runtime/jobs/{deploy}/retry"),
        )
        .json(
            &json!({"appId":app,"environment":"dev","idempotencyKey":Uuid::new_v4(),
                "expectedState":plan["expectedState"],"confirmed":false}),
        )
        .send()
        .await?,
        409,
        "job_not_retryable",
    )
    .await?;
    ensure!(
        !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM installations WHERE app_id=$1)")
            .bind(app)
            .fetch_one(pool)
            .await?,
        "worker created a dev installation after cancellation"
    );

    // If the worker's state transition wins, the blocked cancellation must
    // reread its committed state instead of trusting an earlier queued snapshot.
    let second_build = id(&response(upload(Uuid::new_v4(), b"claimed").send().await?, 200).await?)?;
    let second_deploy = id(&response(submit(Uuid::new_v4()).send().await?, 200).await?)?;
    for (job, table) in [
        (second_build, "app_builds"),
        (second_deploy, "runtime_jobs"),
    ] {
        let mut claim = pool.begin().await?;
        let holder: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *claim)
            .await?;
        let changed = sqlx::query(&format!(
            "UPDATE {table} SET status='running' WHERE id=$1 AND status='queued'"
        ))
        .bind(job)
        .execute(&mut *claim)
        .await?
        .rows_affected();
        ensure!(changed == 1);
        let request = cancel(h, &owner, job);
        let cancellation = tokio::spawn(async move { request.send().await });
        wait_for_lock(pool, holder).await?;
        claim.commit().await?;
        error(cancellation.await??, 409, "job_not_cancellable").await?;
        sqlx::query(&format!("UPDATE {table} SET status='failed',step='fixture_failure',error_code='fixture_failure' WHERE id=$1"))
            .bind(job).execute(pool).await?;
        error(
            cancel(h, &owner, job).send().await?,
            409,
            "job_not_cancellable",
        )
        .await?;
    }
    error(
        cancel(h, &owner, source).send().await?,
        409,
        "job_not_cancellable",
    )
    .await?;
    sqlx::query("UPDATE app_builds SET status='queued',step='waiting_for_storage',error_code=NULL,started_at=now() WHERE id=$1")
        .bind(second_build).execute(pool).await?;
    error(
        cancel(h, &owner, second_build).send().await?,
        409,
        "job_not_cancellable",
    )
    .await?;
    for (step, checked) in [("queued", true), ("prepare_image", false)] {
        sqlx::query("UPDATE runtime_jobs SET status='queued',step=$2,error_code=NULL,expected_checked_at=CASE WHEN $3 THEN now() END WHERE id=$1")
            .bind(second_deploy).bind(step).bind(checked).execute(pool).await?;
        error(
            cancel(h, &owner, second_deploy).send().await?,
            409,
            "job_not_cancellable",
        )
        .await?;
    }

    // A known job ID must never turn this endpoint into prod or lifecycle control,
    // even when this user has the corresponding prod permission.
    sqlx::query(
        "INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,'prod','deploy')",
    )
    .bind(&owner.id)
    .bind(app)
    .execute(pool)
    .await?;
    for (action, env) in [("promote", "prod"), ("stop", "dev")] {
        sqlx::query("UPDATE runtime_jobs SET action=$2,environment=$3,step='queued',expected_checked_at=NULL WHERE id=$1")
            .bind(second_deploy).bind(action).bind(env).execute(pool).await?;
        let status = cancel(h, &owner, second_deploy)
            .send()
            .await?
            .status()
            .as_u16();
        ensure!(
            matches!(status, 403 | 404),
            "dev cancellation accepted {action} in {env}"
        );
        ensure!(
            sqlx::query_scalar::<_, String>("SELECT status FROM runtime_jobs WHERE id=$1")
                .bind(second_deploy)
                .fetch_one(pool)
                .await?
                == "queued"
        );
    }
    sqlx::query("UPDATE runtime_jobs SET status='failed' WHERE id=$1")
        .bind(second_deploy)
        .execute(pool)
        .await?;
    sqlx::query("UPDATE app_builds SET status='failed' WHERE id=$1")
        .bind(second_build)
        .execute(pool)
        .await?;
    passed(
        "owner dev cancellation, legacy receipts, authority, retries, worker races and recovered-job boundaries",
    );
    Ok(())
}
