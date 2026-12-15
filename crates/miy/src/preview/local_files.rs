//! Docker local DB previews keep attachment bytes inside the same per-account
//! volume as SQL, with a private role and schema. Neither the application nor
//! its migration role can query the store. Core checks live preview authority
//! and dev permissions, but never receives a local filename, ID or body.
use super::{Browser, Preview};
use crate::{
    api_error::{ApiError, ApiResult},
    file_transfer,
    storage_contract::{
        self as files, AttachFile, DetachFile, FileStatus, FileTransfer, ReserveFile, StoredFile,
    },
};
use axum::{
    Json,
    body::{Body, Bytes, to_bytes},
    extract::Request,
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::Utc;
use futures_util::TryStreamExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, postgres::PgPoolOptions, types::Json as DbJson};
use std::time::Duration;
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

pub(super) async fn open(url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(5))
        .connect(url)
        .await?;
    sqlx::raw_sql("
        CREATE TABLE IF NOT EXISTS miy_files.files (
            id uuid PRIMARY KEY, request_id uuid UNIQUE NOT NULL, creator text NOT NULL,
            attach_request_id uuid, metadata jsonb NOT NULL
        );
        CREATE TABLE IF NOT EXISTS miy_files.chunks (
            file_id uuid REFERENCES miy_files.files(id) ON DELETE CASCADE,
            start_at bigint CHECK(start_at>=0), content bytea NOT NULL,
            PRIMARY KEY(file_id, start_at)
        );
        REVOKE ALL ON ALL TABLES IN SCHEMA miy_files FROM PUBLIC, miy_local_owner, miy_local_migration, miy_local_runtime;
    ").execute(&pool).await?;
    Ok(pool)
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Grant {
    user_id: String,
    installation_id: Uuid,
    release_id: Uuid,
    action: String,
}

async fn authorize(s: &Preview, browser: &Browser, action: &str) -> ApiResult<Grant> {
    let client = crate::cli_client::client(s.session.ca_file.as_deref(), 5)?;
    let url = format!(
        "{}/api/v1/preview/apps/{}/platform/file-access/{action}",
        s.session.origin, s.app_id
    );
    let response = browser
        .authenticate(s, client.get(url))
        .send()
        .await
        .map_err(|_| ApiError::unavailable("preview_portal_unavailable"))?;
    match response.status() {
        StatusCode::UNAUTHORIZED => return Err(ApiError::unauthorized()),
        StatusCode::FORBIDDEN => return Err(ApiError::forbidden()),
        StatusCode::OK => {}
        _ => {
            return Err(ApiError::unavailable(
                "local_storage_authorization_unavailable",
            ));
        }
    }
    let grant: Grant = response.json().await.map_err(|_| ApiError::forbidden())?;
    if grant.installation_id != s.installation
        || grant.release_id.is_nil()
        || grant.user_id.is_empty()
        || grant.action != action
    {
        return Err(ApiError::forbidden());
    }
    Ok(grant)
}

pub(super) async fn handle(
    s: &Preview,
    pool: &PgPool,
    path: &str,
    request: Request,
) -> ApiResult<Response> {
    let slot = file_transfer::acquire_backend()?;
    file_transfer::check_length(request.headers())?;
    let (parts, body) = request.into_parts();
    let browser = parts
        .extensions
        .get::<Browser>()
        .ok_or_else(ApiError::unauthorized)?;
    let write = parts.method != Method::GET;
    let action = if write { "write" } else { "read" };
    let grant = authorize(s, browser, action).await?;
    let deadline = Instant::now() + Duration::from_secs(files::TRANSFER_SECONDS);
    if !write {
        let file = lookup(pool, &grant, path).await?;
        if path.ends_with("/content") {
            if authorize(s, browser, action).await? != grant {
                return Err(ApiError::forbidden());
            }
            return download(pool, file, slot, deadline);
        }
        return Ok(Json(file).into_response());
    }
    let limit = if parts.method == Method::PUT {
        if path.ends_with("/parts") {
            files::MAX_PART_BYTES
        } else {
            files::MAX_FILE_BYTES
        }
    } else {
        16 * 1024
    };
    let data = timeout_at(deadline, to_bytes(body, limit as usize))
        .await
        .map_err(|_| ApiError::bad("file_transfer_timeout"))?
        .map_err(|_| ApiError::bad("file_too_large"))?;
    if parts.method == Method::PUT
        && parts
            .headers
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok()?.parse().ok())
            != Some(data.len())
    {
        return Err(ApiError::bad("file_content_length_required"));
    }
    // Keep external input out of the transaction. Reauthorize after body
    // transfer, row locks and hashing, immediately before the local commit.
    timeout_at(deadline, async {
        let mut tx = pool.begin().await?;
        let file = mutate(&mut tx, &grant, &parts.method, path, &parts.headers, &data).await?;
        if authorize(s, browser, action).await? != grant {
            return Err(ApiError::forbidden());
        }
        tx.commit().await?;
        Ok(Json(file).into_response())
    })
    .await
    .map_err(|_| ApiError::unavailable("file_transfer_timeout"))?
}

fn target(path: &str) -> ApiResult<(Uuid, &str)> {
    let (id, operation) = path.split_once('/').unwrap_or((path, ""));
    Ok((
        Uuid::parse_str(id).map_err(|_| ApiError::bad("invalid_file_id"))?,
        operation,
    ))
}

fn visible(mut file: StoredFile, grant: &Grant) -> ApiResult<StoredFile> {
    if file.installation_id != grant.installation_id {
        return Err(ApiError::not_found());
    }
    if file.status == FileStatus::Pending && file.expires_at.is_none_or(|at| at <= Utc::now()) {
        file.status = FileStatus::Expired;
    }
    Ok(file)
}

async fn lookup(pool: &PgPool, grant: &Grant, path: &str) -> ApiResult<StoredFile> {
    let result: Option<DbJson<StoredFile>> = if let Some(key) = path.strip_prefix("by-request/") {
        let id = Uuid::parse_str(key).map_err(|_| ApiError::bad("invalid_file_request"))?;
        sqlx::query_scalar(
            "SELECT metadata FROM miy_files.files WHERE request_id=$1 AND creator=$2",
        )
        .bind(id)
        .bind(&grant.user_id)
        .fetch_optional(pool)
        .await?
    } else {
        sqlx::query_scalar("SELECT metadata FROM miy_files.files WHERE id=$1")
            .bind(target(path)?.0)
            .fetch_optional(pool)
            .await?
    };
    visible(result.ok_or_else(ApiError::not_found)?.0, grant)
}

async fn reserve(
    conn: &mut PgConnection,
    grant: &Grant,
    mut input: ReserveFile,
) -> ApiResult<StoredFile> {
    files::validate_reservation(&mut input)?;
    // Reclaim expired, incomplete content before counting promises. Keep
    // metadata so a repeated request can still learn that the upload expired.
    sqlx::query("WITH expired AS (
        UPDATE miy_files.files SET metadata=jsonb_set(metadata,'{status}','\"expired\"')
        WHERE metadata->>'status'='pending' AND (metadata->>'expiresAt')::timestamptz<=clock_timestamp()
        RETURNING id)
        DELETE FROM miy_files.chunks WHERE file_id IN (SELECT id FROM expired)")
        .execute(&mut *conn).await?;
    let old: Option<(String, DbJson<StoredFile>)> =
        sqlx::query_as("SELECT creator,metadata FROM miy_files.files WHERE request_id=$1")
            .bind(input.request_id)
            .fetch_optional(&mut *conn)
            .await?;
    if let Some((creator, DbJson(file))) = old {
        if creator != grant.user_id
            || file.name != input.name
            || file.mime != input.mime
            || file.size != input.size
            || file.transfer != input.transfer
        {
            return Err(ApiError::conflict("file_request_conflict"));
        }
        return visible(file, grant);
    }
    let (count, used): (i64, i64) = sqlx::query_as(
        "SELECT count(*),coalesce(sum((metadata->>'size')::bigint),0)::bigint
        FROM miy_files.files WHERE metadata->>'status' IN ('pending','ready','attached')",
    )
    .fetch_one(&mut *conn)
    .await?;
    if count as u64 >= files::DEFAULT_INSTALLATION_FILES
        || used as u64 + input.size > files::DEFAULT_INSTALLATION_BYTES
    {
        return Err(ApiError::conflict("file_quota_exceeded"));
    }
    let file = StoredFile {
        id: Uuid::new_v4(),
        version: 1,
        installation_id: grant.installation_id,
        request_id: input.request_id,
        name: input.name,
        mime: input.mime,
        size: input.size,
        sha256: None,
        status: FileStatus::Pending,
        reference: None,
        transfer: input.transfer,
        received: 0,
        expires_at: Some(Utc::now() + chrono::Duration::hours(24)),
    };
    sqlx::query("INSERT INTO miy_files.files(id,request_id,creator,metadata) VALUES($1,$2,$3,$4)")
        .bind(file.id)
        .bind(file.request_id)
        .bind(&grant.user_id)
        .bind(DbJson(&file))
        .execute(&mut *conn)
        .await?;
    Ok(file)
}

async fn mutate(
    conn: &mut PgConnection,
    grant: &Grant,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> ApiResult<StoredFile> {
    // Only local writes share this lock. Readers and the application's own
    // SQL stay independent of quota accounting, reservations and deletion.
    sqlx::query("LOCK TABLE miy_files.files IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *conn)
        .await?;
    if path.is_empty() && method == Method::POST {
        return reserve(conn, grant, serde_json::from_slice(body)?).await;
    }
    let (id, action) = target(path)?;
    let (DbJson(raw), mut attached): (DbJson<StoredFile>, Option<Uuid>) = sqlx::query_as(
        "SELECT metadata, attach_request_id FROM miy_files.files WHERE id=$1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let mut file = visible(raw, grant)?;
    match (method, action) {
        (&Method::PUT, "parts" | "content") => {
            let start = upload_start(&file, action, headers, body.len() as u64)?;
            sqlx::query("INSERT INTO miy_files.chunks(file_id,start_at,content) VALUES($1,$2,$3)")
                .bind(id)
                .bind(start as i64)
                .bind(body)
                .execute(&mut *conn)
                .await?;
            file.received = start + body.len() as u64;
            if file.transfer == FileTransfer::Single {
                ready(&mut file, crate::contract::hash(body));
            }
        }
        (&Method::POST, "complete") => {
            if file.transfer != FileTransfer::Parts {
                return Err(ApiError::conflict("file_transfer_mismatch"));
            }
            if matches!(file.status, FileStatus::Ready | FileStatus::Attached) {
                return Ok(file);
            }
            pending(&file)?;
            if file.received != file.size {
                return Err(ApiError::conflict("file_upload_incomplete"));
            }
            let mut chunks = sqlx::query_as::<_, (i64, Vec<u8>)>(
                "SELECT start_at,content FROM miy_files.chunks WHERE file_id=$1 ORDER BY start_at",
            )
            .bind(id)
            .fetch(&mut *conn);
            let mut hasher = Sha256::new();
            let mut size = 0u64;
            while let Some((offset, data)) = chunks.try_next().await? {
                if offset as u64 != size {
                    return Err(ApiError::unavailable("file_bytes_invalid"));
                }
                size += data.len() as u64;
                hasher.update(&data);
            }
            if size != file.size {
                return Err(ApiError::unavailable("file_bytes_invalid"));
            }
            ready(&mut file, hex::encode(hasher.finalize()));
        }
        (&Method::POST, "attach") => {
            let value: AttachFile = serde_json::from_slice(body)?;
            if value.request_id.is_nil() || !files::valid_reference(&value.reference) {
                return Err(ApiError::bad("invalid_file_reference"));
            }
            match file.status {
                FileStatus::Ready => {}
                FileStatus::Attached
                    if file.reference.as_ref() == Some(&value.reference)
                        && attached == Some(value.request_id) =>
                {
                    return Ok(file);
                }
                FileStatus::Attached => return Err(ApiError::conflict("file_reference_conflict")),
                _ => return Err(ApiError::conflict("file_not_ready")),
            }
            file.status = FileStatus::Attached;
            file.reference = Some(value.reference);
            attached = Some(value.request_id);
        }
        (&Method::DELETE, "") | (&Method::POST, "detach") => {
            if action == "detach" {
                let value: DetachFile = serde_json::from_slice(body)?;
                if !files::valid_reference(&value.reference) {
                    return Err(ApiError::bad("invalid_file_reference"));
                }
                if file.status == FileStatus::Cancelled {
                    return Ok(file);
                }
                if file.status != FileStatus::Attached {
                    return Err(ApiError::conflict("file_not_attached"));
                }
                if file.reference.as_ref() != Some(&value.reference) {
                    return Err(ApiError::conflict("file_reference_conflict"));
                }
            } else if file.status == FileStatus::Attached {
                return Err(ApiError::conflict("file_attached"));
            }
            sqlx::query("DELETE FROM miy_files.chunks WHERE file_id=$1")
                .bind(id)
                .execute(&mut *conn)
                .await?;
            if file.status != FileStatus::Expired {
                file.status = FileStatus::Cancelled;
            }
            file.sha256 = None;
            file.reference = None;
            attached = None;
        }
        _ => return Err(ApiError::not_found()),
    }
    sqlx::query("UPDATE miy_files.files SET metadata=$2,attach_request_id=$3 WHERE id=$1")
        .bind(id)
        .bind(DbJson(&file))
        .bind(attached)
        .execute(&mut *conn)
        .await?;
    Ok(file)
}

fn pending(file: &StoredFile) -> ApiResult<()> {
    match file.status {
        FileStatus::Pending => Ok(()),
        FileStatus::Expired => Err(ApiError::conflict("file_upload_expired")),
        _ => Err(ApiError::conflict("file_upload_state_changed")),
    }
}

fn upload_start(file: &StoredFile, action: &str, headers: &HeaderMap, size: u64) -> ApiResult<u64> {
    pending(file)?;
    match (action, file.transfer) {
        ("content", FileTransfer::Single) => {
            if size != file.size {
                return Err(ApiError::bad("file_size_mismatch"));
            }
            Ok(0)
        }
        ("parts", FileTransfer::Parts) => {
            let (start, end, total) = files::content_range(headers)?;
            if total != file.size || end - start + 1 != size {
                return Err(ApiError::bad("file_size_mismatch"));
            }
            if start != file.received {
                return Err(ApiError::conflict("file_part_offset"));
            }
            Ok(start)
        }
        _ => Err(ApiError::conflict("file_transfer_mismatch")),
    }
}

fn ready(file: &mut StoredFile, hash: String) {
    file.sha256 = Some(hash);
    file.status = FileStatus::Ready;
    file.expires_at = None;
}

fn download(
    pool: &PgPool,
    file: StoredFile,
    slot: tokio::sync::SemaphorePermit<'static>,
    deadline: Instant,
) -> ApiResult<Response> {
    if !matches!(file.status, FileStatus::Ready | FileStatus::Attached) {
        return Err(ApiError::not_found());
    }
    let size = file.size;
    let id = file.id;
    let stream = futures_util::stream::try_unfold(
        (pool.clone(), 0u64, slot),
        move |(pool, offset, slot)| async move {
            if offset == size {
                return Ok::<_, std::io::Error>(None);
            }
            let query = sqlx::query_scalar::<_, Vec<u8>>(
                "SELECT content FROM miy_files.chunks WHERE file_id=$1 AND start_at=$2",
            )
            .bind(id)
            .bind(offset as i64)
            .fetch_one(&pool);
            let chunk = timeout_at(deadline, query)
                .await
                .map_err(|_| std::io::Error::other("file_transfer_timeout"))?
                .map_err(|_| std::io::Error::other("file_bytes_unavailable"))?;
            let next = offset + chunk.len() as u64;
            if next > size || next == offset {
                return Err(std::io::Error::other("file_bytes_invalid"));
            }
            Ok(Some((Bytes::from(chunk), (pool, next, slot))))
        },
    );
    files::download_response(&file, Body::from_stream(stream))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> StoredFile {
        StoredFile {
            id: Uuid::new_v4(),
            version: 1,
            installation_id: Uuid::new_v4(),
            request_id: Uuid::new_v4(),
            name: "sample".into(),
            mime: "application/octet-stream".into(),
            size: 6,
            sha256: None,
            status: FileStatus::Pending,
            reference: None,
            transfer: FileTransfer::Parts,
            received: 3,
            expires_at: Some(Utc::now() + chrono::Duration::hours(1)),
        }
    }

    fn range(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_RANGE, value.parse().unwrap());
        headers
    }

    #[test]
    fn local_parts_are_exact_and_contiguous() {
        let mut file = sample();
        let upload = |s: &str| upload_start(&file, "parts", &range(s), 3);
        assert_eq!(upload("bytes 3-5/6").unwrap(), 3);
        for bad in [
            "bytes 0-2/6",
            "bytes 4-5/6",
            "bytes 3-4/6",
            "bytes 3-5/7",
            "bytes 2-5/6",
        ] {
            assert!(upload(bad).is_err());
        }
        assert!(upload_start(&file, "content", &HeaderMap::new(), 6).is_err());
        file.status = FileStatus::Ready;
        assert!(upload_start(&file, "parts", &range("bytes 3-5/6"), 3).is_err());
    }

    #[test]
    fn metadata_cannot_move_between_installations_and_expired_parts_stay_closed() {
        let mut file = sample();
        let grant = Grant {
            user_id: "tester".to_owned(),
            installation_id: file.installation_id,
            release_id: Uuid::new_v4(),
            action: "read".into(),
        };
        file.expires_at = Some(Utc::now() - chrono::Duration::minutes(1));
        let expired = visible(file.clone(), &grant).unwrap();
        assert_eq!(expired.status, FileStatus::Expired);
        assert_eq!(pending(&expired).unwrap_err().code, "file_upload_expired");
        file.installation_id = Uuid::new_v4();
        assert_eq!(
            visible(file, &grant).unwrap_err().status,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    #[ignore = "requires a dedicated Docker local preview test database and the local file role"]
    async fn local_preview_storage_round_trip() -> ApiResult<()> {
        // Restrict even the rollback-only test to the CLI storage role.
        let url = std::env::var("MIY_LOCAL_FILE_TEST_DATABASE").expect("local fixture required");
        let address = url::Url::parse(&url)?;
        assert!(
            address.host_str() == Some("127.0.0.1")
                && address.username() == "miy_local_files"
                && address.path() == "/postgres"
        );
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await?;
        let mut tx = pool.begin().await?;
        let dedicated: bool = sqlx::query_scalar(
            "SELECT current_user='miy_local_files'
            AND NOT has_schema_privilege(current_user,'app','USAGE')
            AND NOT has_schema_privilege('miy_local_migration','miy_files','USAGE')
            AND NOT has_table_privilege('miy_local_runtime','miy_files.chunks','SELECT')",
        )
        .fetch_one(&mut *tx)
        .await?;
        assert!(dedicated);
        let file = sample();
        let grant = Grant {
            user_id: "local-test".to_owned(),
            installation_id: file.installation_id,
            release_id: Uuid::new_v4(),
            action: "write".into(),
        };
        let none = HeaderMap::new();
        let input = serde_json::to_vec(
            &json!({"requestId":file.request_id,"name":"증거.bin","mime":file.mime,"size":6,"transfer":"parts"}),
        )?;
        let original = mutate(&mut tx, &grant, &Method::POST, "", &none, &input).await?;
        let replay = mutate(&mut tx, &grant, &Method::POST, "", &none, &input).await?;
        assert_eq!(original.id, replay.id);
        let other = Grant {
            user_id: "user2".into(),
            action: "write".into(),
            ..grant
        };
        assert_eq!(
            mutate(&mut tx, &other, &Method::POST, "", &none, &input)
                .await
                .unwrap_err()
                .code,
            "file_request_conflict"
        );
        let parts = format!("{}/parts", original.id);
        let complete = format!("{}/complete", original.id);
        let first = mutate(
            &mut tx,
            &grant,
            &Method::PUT,
            &parts,
            &range("bytes 0-2/6"),
            b"abc",
        )
        .await?;
        assert_eq!(first.received, 3);
        assert_eq!(
            mutate(
                &mut tx,
                &grant,
                &Method::PUT,
                &parts,
                &range("bytes 0-2/6"),
                b"abc"
            )
            .await
            .unwrap_err()
            .code,
            "file_part_offset"
        );
        assert_eq!(
            mutate(&mut tx, &grant, &Method::POST, &complete, &none, b"")
                .await
                .unwrap_err()
                .code,
            "file_upload_incomplete"
        );
        mutate(
            &mut tx,
            &grant,
            &Method::PUT,
            &parts,
            &range("bytes 3-5/6"),
            b"def",
        )
        .await?;
        for _ in 0..2 {
            let done = mutate(&mut tx, &grant, &Method::POST, &complete, &none, b"").await?;
            assert_eq!(done.status, FileStatus::Ready);
            assert_eq!(done.sha256, Some(crate::contract::hash(b"abcdef")));
        }
        let attach = format!("{}/attach", original.id);
        let separately =
            serde_json::to_vec(&json!({"requestId":Uuid::new_v4(),"reference":"qa-doc"}))?;
        for _ in 0..2 {
            assert_eq!(
                mutate(&mut tx, &grant, &Method::POST, &attach, &none, &separately)
                    .await?
                    .status,
                FileStatus::Attached
            );
        }
        assert_eq!(
            mutate(
                &mut tx,
                &grant,
                &Method::DELETE,
                &original.id.to_string(),
                &none,
                b""
            )
            .await
            .unwrap_err()
            .code,
            "file_attached"
        );
        let detach = format!("{}/detach", original.id);
        assert_eq!(
            mutate(
                &mut tx,
                &grant,
                &Method::POST,
                &detach,
                &none,
                br#"{"reference":"another"}"#
            )
            .await
            .unwrap_err()
            .code,
            "file_reference_conflict"
        );
        assert_eq!(
            mutate(
                &mut tx,
                &grant,
                &Method::POST,
                &detach,
                &none,
                br#"{"reference":"qa-doc"}"#
            )
            .await?
            .status,
            FileStatus::Cancelled
        );
        let retained: i64 =
            sqlx::query_scalar("SELECT count(*) FROM miy_files.chunks WHERE file_id=$1")
                .bind(original.id)
                .fetch_one(&mut *tx)
                .await?;
        assert_eq!(retained, 0);
        tx.rollback().await?;
        Ok(())
    }
}
