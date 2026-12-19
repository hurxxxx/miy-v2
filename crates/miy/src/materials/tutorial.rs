//! Read-only first-app checkpoints for the current portal administrator.
//! Authentication is account-wide. Neither a client label nor the project key
//! is proof of identity, a grant, or evidence of an MCP connection.
use super::{ApiError, ApiResult, Extension, Json, Path, Principal, S, State, authorize};
use crate::cli_login::LoginAgent;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

fn valid_key(key: &str) -> bool {
    key.strip_prefix("supply-").is_some_and(|part| {
        part.len() == 12
            && part
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    })
}

// A single snapshot keeps the login, preview, latest build and actual running
// release consistent. Do not return device names, session IDs, app data, logs,
// credentials, or a previous healthy deployment after a failed replacement.
const PROGRESS: &str = r#"
WITH personal AS (
    SELECT id,created_at,client_name FROM cli_sessions
    WHERE user_id=$1 AND delegation_id IS NULL AND revoked_at IS NULL AND expires_at>now()
), own_app AS (
    SELECT a.id,a.app_key,a.app_instance_id FROM apps a
    WHERE a.owner_subject=$1 AND a.app_key=$2
      AND NOT EXISTS (SELECT FROM app_controls WHERE app_id=a.id AND disabled)
      AND NOT EXISTS (SELECT FROM app_admission WHERE app_id=a.id AND environment='dev' AND mode='all')
      AND NOT EXISTS (SELECT FROM official_apps WHERE app_id=a.id)
      AND EXISTS (SELECT FROM effective_grants WHERE app_id=a.id AND environment='dev'
                  AND user_id=$1 AND permission='develop')
)
SELECT s.created_at, s.client_name,
    CASE WHEN a.id IS NOT NULL THEN jsonb_build_object(
        'appKey',a.app_key,
        'appInstanceId',a.app_instance_id,
        'previewOpen',EXISTS (
            SELECT FROM app_dev_sessions d JOIN personal p ON d.parent_session_id=p.id
            WHERE d.app_id=a.id AND d.actor=$1 AND d.status='ready' AND d.expires_at>now()
        ),
        'buildStatus',b.status,
        'deployStatus',CASE WHEN j.actor=$1 AND j.delegation_id IS NULL THEN j.status END,
        'deployment',CASE WHEN i.runtime_status='running' AND i.desired_state='running'
            AND i.health_status='healthy' AND i.db_status='ready'
            AND j.status='succeeded' AND j.actor=$1 AND j.delegation_id IS NULL
            AND j.installation_id=i.id AND j.release_id=r.id AND r.image_id=i.runtime_image
            AND b.status='succeeded' AND b.image_id=r.image_id AND b.source_commit=r.source_commit
            THEN jsonb_build_object('releaseId',r.id,'version',r.version,'commit',r.source_commit)
        END
    ) END
FROM (SELECT created_at,client_name FROM personal ORDER BY created_at DESC,id DESC LIMIT 1) s
LEFT JOIN own_app a ON true
LEFT JOIN LATERAL (
    SELECT status,image_id,source_commit FROM app_builds
    WHERE app_id=a.id AND actor=$1 AND delegation_id IS NULL
    ORDER BY created_at DESC,id DESC LIMIT 1
) b ON true
LEFT JOIN LATERAL (
    SELECT status,actor,delegation_id,installation_id,release_id FROM runtime_jobs
    WHERE app_id=a.id AND environment='dev' AND action='deploy'
    ORDER BY created_at DESC,id DESC LIMIT 1
) j ON true
LEFT JOIN installations i ON i.app_id=a.id AND i.environment='dev'
LEFT JOIN releases r ON r.id=i.release_id AND r.app_id=a.id
"#;

pub(crate) async fn read(
    S(state): S<State>,
    Extension(p): Extension<Principal>,
    Path(key): Path<String>,
) -> ApiResult<Json<Value>> {
    authorize(&state, &p).await?;
    if !valid_key(&key) {
        return Err(ApiError::bad("invalid_tutorial_key"));
    }
    let result: Option<(DateTime<Utc>, String, Option<Value>)> = sqlx::query_as(PROGRESS)
        .bind(&p.id)
        .bind(&key)
        .fetch_optional(&state.pool)
        .await?;
    Ok(Json(match result {
        Some((time, name, project)) => json!({
            "authenticatedAt": time,
            "agent": LoginAgent::from_client_name(&name),
            "project": project,
        }),
        None => Value::Null,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tutorial_keys_can_be_checked() {
        assert!(valid_key("supply-012345abcdef"));
        for key in [
            "supply-lab",
            "supply-1234567890a",
            "supply-1234567890ab1",
            "supply-012345ABCDEf",
            "supply-01234567890z",
            "other-012345abcdef",
        ] {
            assert!(!valid_key(key));
        }
    }
}
