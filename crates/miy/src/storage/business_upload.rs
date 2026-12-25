//! Business transfers use the same installation quotas, shards, locks,
//! transfer limits and expiry sweeper as native application files.
use super::*;
use crate::business::Upload;
use serde_json::{Value, json};
pub(crate) async fn upload_business(
    state: &State,
    permit: &Upload<'_>,
    body: Body,
) -> ApiResult<Value> {
    let _slot = TRANSFERS
        .try_acquire()
        .map_err(|_| ApiError::unavailable("file_transfer_busy"))?;
    let meta = &permit.value;
    let installation = permit.installation();
    let directory = root(&state.artifacts, installation).await?;
    let space = DiskSpace::measure(&directory).await;
    let input_hash = permit.digest()?;
    let mut tx = Write::begin(&state.pool).await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('miy-app-file-reservations'))")
        .execute(&mut *tx)
        .await?;
    let file = if let Some(row) = sqlx::query(
        "SELECT id,input_hash FROM app_files WHERE installation_id=$1 AND request_id=$2",
    )
    .bind(installation)
    .bind(meta.request_id)
    .fetch_optional(&mut *tx)
    .await?
    {
        if row.get::<&str, _>("input_hash") != input_hash {
            return Err(ApiError::conflict("file_request_conflict"));
        }
        row.get::<Uuid, _>("id")
    } else {
        check_space(&mut tx, installation, meta, space).await?;
        let file = Uuid::new_v4();
        sqlx::query("INSERT INTO app_files(id,installation_id,request_id,business_actor,input_hash,name,mime,size,status,expires_at,transfer,
            business_connection,business_release,business_resource,business_record,business_revision,business_caller)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8,'pending',clock_timestamp()+interval '24 hours',$9,$10,$11,$12,$13,$14,$15)")
            .bind(file).bind(installation).bind(meta.request_id).bind(permit.actor()).bind(input_hash).bind(&meta.name)
            .bind(&meta.mime).bind(meta.size as i64).bind(meta.transfer.as_str()).bind(permit.connection()).bind(permit.release())
            .bind(permit.resource()).bind(permit.record).bind(permit.revision).bind(permit.caller())
            .execute(&mut *tx).await?;
        file
    };
    tx.decide_upload(permit).await?.commit().await?;

    let mut tx = Write::begin(&state.pool).await?;
    let row = sqlx::query(
        "SELECT sha256,status FROM app_files WHERE id=$1 AND business_actor IS NOT NULL
        AND (expires_at>now() OR status IN ('ready','attached')) FOR UPDATE NOWAIT",
    )
    .bind(file)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| ApiError::conflict("file_upload_in_progress"))?
    .ok_or_else(|| ApiError::conflict("file_upload_expired"))?;
    if row.get::<Option<&str>, _>("sha256").is_none() {
        let dir = shard_dir(&state.artifacts, installation, file).await?;
        let part = dir.join(format!("{file}.part"));
        let blob = dir.join(format!("{file}.blob"));
        remove(&part).await?;
        let write = async {
            let mut handle = tokio::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&part)
                .await?;
            let mut hash = Sha256::new();
            let mut n = 0;
            let mut stream = body.into_data_stream();
            while let Some(chunk) = stream.next().await {
                let bytes = chunk.map_err(|_| ApiError::bad("invalid_upload"))?;
                n += bytes.len() as u64;
                if n > meta.size {
                    return Err(ApiError::bad("file_size_mismatch"));
                }
                hash.update(&bytes);
                handle.write_all(&bytes).await?;
            }
            if n != meta.size || hex::encode(hash.finalize()) != permit.sha256 {
                return Err(ApiError::bad("file_digest_mismatch"));
            }
            handle.sync_all().await?;
            tokio::fs::rename(&part, &blob).await?;
            tokio::fs::File::open(&dir).await?.sync_all().await?;
            Ok::<(), ApiError>(())
        };
        tokio::time::timeout(Duration::from_secs(600), write)
            .await
            .map_err(|_| ApiError::bad("upload_timeout"))??;
        sqlx::query("UPDATE app_files SET received=size,sha256=$2,updated_at=clock_timestamp() WHERE id=$1 AND status='pending'")
            .bind(file).bind(&permit.sha256).execute(&mut *tx).await?;
    }
    permit.recheck(&state.pool).await?;
    tx.decide_upload(permit).await?.commit().await?;
    Ok(
        json!({"fileId":file,"name":meta.name,"size":meta.size,"sha256":permit.sha256,"next":"prepare_change","operation":"attach"}),
    )
}
