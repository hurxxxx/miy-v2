//! Read-only planning and revision checks shared by submission and execution.
use crate::policy::{self, AppAction};
use crate::{
    State,
    api_error::{ApiError, ApiResult},
    auth::Principal,
    runtime_contract::{self, ExpectedState, PreflightInput, PreflightResult},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::Row;

/// Match the same JSON history hashed by worker::record_schema in one pass.
/// A missing match is unknown, never a reason to assume a new database.
fn applied_count(desired: &sqlx::migrate::Migrator, fingerprint: &str) -> Option<usize> {
    let mut digest = Sha256::new();
    digest.update(b"[");
    let matches =
        |hash: &Sha256| hex::encode(hash.clone().chain_update(b"]").finalize()) == fingerprint;
    if matches(&digest) {
        return Some(0);
    }
    for (i, migration) in desired.iter().enumerate() {
        if i > 0 {
            digest.update(b",");
        }
        digest.update(
            serde_json::to_vec(&(migration.version, hex::encode(&migration.checksum))).ok()?,
        );
        if matches(&digest) {
            return Some(i + 1);
        }
    }
    None
}

/// Optional display metadata for a verified, immutable release. Never read
/// production rows or return SQL. The worker verifies the live history again.
async fn pending_migrations(
    state: &State,
    current: &ExpectedState,
    app: &str,
    release: uuid::Uuid,
) -> anyhow::Result<serde_json::Value> {
    let hash: String =
        sqlx::query_scalar("SELECT artifact_hash FROM releases WHERE app_id=$1 AND id=$2")
            .bind(app)
            .bind(release)
            .fetch_one(&state.pool)
            .await?;
    let root = state.artifacts.clone();
    let (directory, names) = tokio::task::spawn_blocking(move || {
        let directory = crate::contract::verified_artifact(&root, &hash)?.join("migrations");
        let mut names = std::collections::BTreeMap::new();
        for name in crate::bundle::migrations(&directory)?.into_keys() {
            if let Some((number, _)) = name.split_once('_') {
                names.insert(number.parse::<i64>()?, name);
            }
        }
        anyhow::Ok((directory, names))
    })
    .await??;
    let desired = sqlx::migrate::Migrator::new(directory).await?;
    let applied = match &current.database {
        None => 0,
        Some(db) => db
            .schema_fingerprint
            .as_deref()
            .and_then(|hash| applied_count(&desired, hash))
            .ok_or_else(|| anyhow::anyhow!("unverified_migration_prefix"))?,
    };
    let entries: Vec<_> = desired
        .iter()
        .skip(applied)
        .take(50)
        .map(|m| {
            let name = names
                .get(&m.version)
                .and_then(|s| crate::bundle::public_migration_name(s));
            json!({"version":m.version.to_string(),"fileName":name})
        })
        .collect();
    Ok(json!({"count":desired.iter().count()-applied,"files":entries}))
}

pub async fn snapshot(
    pool: &sqlx::PgPool,
    app: &str,
    environment: &str,
) -> ApiResult<ExpectedState> {
    let row = sqlx::query("SELECT * FROM installations WHERE app_id=$1 AND environment=$2")
        .bind(app)
        .bind(environment)
        .fetch_optional(pool)
        .await?;
    let installation = row.map(|row| {
        json!({
            "installationId":row.get::<uuid::Uuid,_>("id"),
            "releaseId":row.get::<uuid::Uuid,_>("release_id"),
            "generation":row.get::<i64,_>("control_generation"),
            "desiredState":row.get::<String,_>("desired_state"),
            "runtimeStatus":row.get::<String,_>("runtime_status"),
            "dbStatus":row.get::<String,_>("db_status"),
            "imageId":row.get::<Option<String>,_>("runtime_image")
        })
    });
    let resource = sqlx::query(
        "SELECT d.id,d.status,d.schema_generation,d.schema_fingerprint,
                CASE WHEN o.app_id IS NOT NULL THEN COALESCE(c.disabled,false) END AS official_app_disabled
         FROM (SELECT $1::text AS id) a
         LEFT JOIN db_resources d ON d.app_id=a.id AND d.environment=$2
         LEFT JOIN official_apps o ON o.app_id=a.id LEFT JOIN app_controls c ON c.app_id=o.app_id",
    )
    .bind(app)
    .bind(environment)
    .fetch_one(pool)
    .await?;
    let database = resource.get::<Option<uuid::Uuid>, _>("id").map(|id| {
        json!({
            "databaseId": id, "status": resource.get::<String, _>("status"),
            "schemaGeneration": resource.get::<i64, _>("schema_generation"),
            "schemaFingerprint": resource.get::<Option<String>, _>("schema_fingerprint")
        })
    });
    serde_json::from_value(
        json!({"target":{"appId":app,"environment":environment},"installation":installation,"database":database,
               "officialAppDisabled":resource.get::<Option<bool>, _>("official_app_disabled")}),
    )
    .map_err(|_| ApiError::unavailable("unsupported_installation_state"))
}

pub async fn inspect(
    state: &State,
    p: &Principal,
    app: &str,
    input: PreflightInput,
) -> ApiResult<PreflightResult> {
    if input.target.app_id != app {
        return Err(ApiError::bad("target_mismatch"));
    }
    runtime_contract::validate_input(&input)
        .map_err(|_| ApiError::bad("invalid_runtime_request"))?;
    let environment = input.target.environment.as_str();
    policy::require(
        state,
        p,
        app,
        environment,
        AppAction::Request(input.action.as_str().parse()?),
    )
    .await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM apps WHERE id=$1)")
        .bind(app)
        .fetch_one(&state.pool)
        .await?;
    if !exists {
        return Err(ApiError::not_found());
    }
    let mut current = snapshot(&state.pool, app, environment).await?;
    let busy:bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM runtime_jobs WHERE app_id=$1 AND environment=$2 AND status IN ('queued','running'))")
        .bind(app).bind(environment).fetch_one(&state.pool).await?;
    use runtime_contract::{CheckName, PreflightCheck};
    let mut checks = vec![
        PreflightCheck::passed(CheckName::Target),
        PreflightCheck::passed(CheckName::Authorization),
        if environment == "dev" && crate::development::active_for_app(&state.pool, app).await? {
            PreflightCheck::failed(
                CheckName::PendingOperation,
                runtime_contract::FailureCode::ActiveDevelopmentSession,
            )
        } else if !matches!(
            input.action,
            runtime_contract::Operation::Stop | runtime_contract::Operation::Remove
        ) && let Some(code) =
            crate::database_lifecycle::blocker(&state.pool, app, environment).await?
        {
            PreflightCheck::failed(CheckName::PendingOperation, code)
        } else if busy {
            PreflightCheck::failed(
                CheckName::PendingOperation,
                runtime_contract::FailureCode::OperationInProgress,
            )
        } else {
            PreflightCheck::passed(CheckName::PendingOperation)
        },
    ];
    let image = if input.action == runtime_contract::Operation::Promote {
        let accepted = crate::runtime::checked_image(&state.pool, app, input.release_id.unwrap())
            .await
            .ok();
        checks.push(if accepted.is_some() {
            PreflightCheck::passed(CheckName::ReleaseAcceptance)
        } else {
            PreflightCheck::failed(
                CheckName::ReleaseAcceptance,
                runtime_contract::FailureCode::ReleaseNotAccepted,
            )
        });
        accepted
    } else if let Some(release) = input.release_id {
        let published = crate::official_catalog::release_image(&state.pool, app, release).await?;
        checks.push(if published.is_some() {
            PreflightCheck::passed(CheckName::OfficialRelease)
        } else {
            PreflightCheck::failed(
                CheckName::OfficialRelease,
                runtime_contract::FailureCode::OfficialReleaseRequired,
            )
        });
        published
    } else {
        input.image_id.clone()
    };
    // Submission refuses the same image; the worker still verifies the image itself.
    let build = match &image {
        Some(image) => crate::runtime::deployable_build(&state.pool, app, image).await?,
        None => None,
    };
    if image.is_some() && build.is_none() {
        checks.push(PreflightCheck::failed(
            CheckName::Image,
            runtime_contract::FailureCode::ServerBuildRequired,
        ));
    } else if input.action == runtime_contract::Operation::Deploy
        && let Some(build) = &build
        && crate::runtime::dev_image_conflict(build)?
    {
        checks.push(PreflightCheck::failed(
            CheckName::Image,
            runtime_contract::FailureCode::ImmutableReleaseConflict,
        ));
    }
    let mut impact = crate::promotion::review(
        &state.pool,
        app,
        &mut current,
        input.release_id,
        input.image_id.as_deref(),
        None,
    )
    .await?;
    if let Some(details) = &mut impact {
        // For the reader only. Submission and the worker decide without it.
        if current.already_running(&input) {
            details["alreadyRunning"] = json!(true);
        }
        if input.action == runtime_contract::Operation::Promote
            && build.is_some()
            && let Some(release) = input.release_id
            && let Ok(summary) = pending_migrations(state, &current, app, release).await
        {
            details["pendingMigrations"] = summary;
        }
        if let Some(changes) = crate::shared_catalog::changes(
            &state.pool,
            app,
            environment,
            input.release_id,
            build.as_ref(),
        )
        .await?
        {
            details["sharedApi"] = changes;
        }
        // Omit only the empty dev review, after collecting all optional warnings.
        // New review fields must survive even when they do not pin a submission.
        if current.review.is_none()
            && *details == json!({"environment":"dev","copiesData":false,"blocked":false})
        {
            impact = None;
        }
    }
    if let Some(details) = &impact {
        checks.push(if details["blocked"] == true {
            PreflightCheck::failed(
                CheckName::ReleaseImpact,
                runtime_contract::FailureCode::ReleaseImpactBlocked,
            )
        } else {
            PreflightCheck::passed(CheckName::ReleaseImpact)
        });
    }
    let mut plan = runtime_contract::preflight(&input, &current, checks)
        .map_err(|_| ApiError::bad("invalid_runtime_request"))?;
    plan.requires_confirmation |= impact
        .as_ref()
        .is_some_and(|d| d.get("versionDowngrade").is_some());
    plan.release_impact = impact;
    if input.action == runtime_contract::Operation::Promote && plan.can_submit {
        let row = sqlx::query(
            r#"SELECT v.version,v.source_commit,v.archive_sha256,c.checks @> '[{"result":"passed"}]'::jsonb AS structured
             FROM releases r JOIN official_app_versions v ON (v.app_id,v.version)=(r.app_id,r.official_version)
             JOIN release_checks c ON c.release_id=r.id WHERE r.id=$1 AND r.app_id=$2"#,
        )
        .bind(input.release_id)
        .bind(app)
        .fetch_optional(&state.pool)
        .await?;
        plan.official_release = row.map(|r| runtime_contract::OfficialPromotion {
            version: r.get("version"),
            source_commit: r.get("source_commit"),
            archive_sha256: r.get("archive_sha256"),
            structured_acceptance: r.get("structured"),
        });
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::applied_count;

    #[tokio::test]
    async fn only_exact_applied_prefixes_are_displayed() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["0008_second.sql", "0002_first.sql", "0100_third.sql"] {
            std::fs::write(dir.path().join(file), format!("-- {file}\nSELECT 1;")).unwrap();
        }
        let desired = sqlx::migrate::Migrator::new(dir.path()).await.unwrap();
        let mut history = Vec::new();
        let count = |rows: &[(i64, String)]| {
            let digest = crate::contract::hash(serde_json::to_vec(rows).unwrap());
            applied_count(&desired, &digest)
        };
        assert_eq!(count(&history), Some(0));
        for migration in desired.iter() {
            history.push((migration.version, hex::encode(&migration.checksum)));
            assert_eq!(count(&history), Some(history.len()));
        }
        assert_eq!(
            history.iter().map(|r| r.0).collect::<Vec<_>>(),
            vec![2, 8, 100]
        );
        assert_eq!(count(&history[1..]), None);
        history.swap(1, 2);
        assert_eq!(count(&history), None);
        history.swap(1, 2);
        history[0].1.push('a');
        assert_eq!(count(&history), None);
        assert_eq!(applied_count(&desired, "invalid"), None);
    }
}
