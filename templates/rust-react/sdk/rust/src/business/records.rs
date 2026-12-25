use super::*;

struct Record {
    id: Uuid,
    revision: i64,
    creator: String,
    data: Value,
    deleted: bool,
}
impl Record {
    fn view(&self, c: &Command) -> Value {
        let mut data = json!({});
        for key in &c.fields {
            if let Some(v) = self.data.get(key) {
                data[key] = v.clone();
            }
        }
        json!({"id":self.id,"revision":self.revision,"data":data})
    }
    fn visible(&self, actor: &Identity, rule: Access) -> bool {
        actor.is_app_owner() || rule == Access::Workspace || self.creator == actor.user_id
    }
}
fn record(row: sqlx::postgres::PgRow) -> Record {
    Record {
        id: row.get("id"),
        revision: row.get("revision"),
        creator: row.get("creator"),
        data: row.get("data"),
        deleted: row.get("deleted"),
    }
}
async fn one(
    db: &mut PgConnection,
    actor: &Identity,
    resource: &str,
    id: Uuid,
    r: &Resource,
    write: bool,
    allow_deleted: bool,
) -> Result<Record> {
    let lock = if write { "FOR UPDATE" } else { "FOR SHARE" };
    let row = sqlx::query(&format!(
        "SELECT * FROM app.miy_records WHERE resource=$1 AND id=$2 {lock}"
    ))
    .bind(resource)
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(absent)?;
    let row = record(row);
    if (!allow_deleted && row.deleted) || !row.visible(actor, r.read) {
        return Err(absent());
    }
    if write && !row.visible(actor, r.write) {
        return Err(denied());
    }
    Ok(row)
}

pub(super) async fn read(
    db: &mut PgConnection,
    actor: &Identity,
    c: &Command,
    r: &Resource,
) -> Result<Value> {
    let body = &c.input;
    if c.operation == "search" {
        let searchable = c
            .fields
            .iter()
            .filter(|n| r.fields[*n].searchable)
            .cloned()
            .collect::<Vec<_>>();
        let sort = body["sort"].as_str().unwrap_or("id");
        let direction = if body["descending"] == true {
            "DESC"
        } else {
            "ASC"
        };
        let limit = body["limit"].as_i64().unwrap_or(30);
        let cursor = body["cursor"].as_str().and_then(|s| s.parse::<Uuid>().ok());
        let query = body["query"].as_str().unwrap_or("").trim();
        // Both cursor and results come from the same permission-filtered set.
        // A hidden field cannot be searched, sorted, filtered or counted.
        let rows=sqlx::query(&format!("WITH permitted AS (
            SELECT id,revision,creator,data,deleted,row_number() OVER (ORDER BY
            CASE WHEN $5='id' THEN NULL ELSE data->($5::text) END {direction} NULLS LAST,id {direction}) AS pos
            FROM app.miy_records WHERE resource=$1 AND NOT deleted AND ($2 OR creator=$3)
            AND (cardinality($10::uuid[])=0 OR id=ANY($10))
            AND data @> $4 AND ($6='' OR EXISTS (SELECT 1 FROM unnest($7::text[]) f
                WHERE strpos(lower(data->>f),lower($6))>0)))
            SELECT * FROM permitted WHERE ($8::uuid IS NULL OR pos>(SELECT pos FROM permitted WHERE id=$8))
            ORDER BY pos LIMIT $9"))
            .bind(&c.resource).bind(actor.is_app_owner()||r.read==Access::Workspace).bind(&actor.user_id)
            .bind(body.get("filter").cloned().unwrap_or_else(||json!({}))).bind(sort).bind(query).bind(&searchable)
            .bind(cursor).bind(limit+1).bind(&c.record_ids).fetch_all(db).await?;
        let more = rows.len() > limit as usize;
        let mut items = vec![];
        let mut size = 0;
        let mut truncated = false;
        for row in rows.into_iter().take(limit as usize) {
            let value = record(row).view(c);
            size += value.to_string().len();
            if !items.is_empty() && size > 384 * 1024 {
                truncated = true;
                break;
            }
            items.push(value);
        }
        let next = (more || truncated)
            .then(|| items.last().map(|i| i["id"].clone()))
            .flatten();
        return Ok(json!({"items":items,"nextCursor":next}));
    }
    let id = uuid(&body["id"])?;
    let row = one(db, actor, &c.resource, id, r, false, false).await?;
    match c.operation.as_str() {
        "get" => Ok(row.view(c)),
        "history" | "files" => {
            let limit = body["limit"].as_i64().unwrap_or(100);
            let (key, sql) = if c.operation == "files" {
                ("version","SELECT metadata || jsonb_build_object('version',version)
                 FROM app.miy_record_files WHERE resource=$1 AND id=$2 AND ($3::bigint IS NULL OR version<$3)
                 ORDER BY version DESC LIMIT $4")
            } else {
                ("revision","SELECT jsonb_build_object('revision',revision,'action',action,'at',created_at)
                 FROM app.miy_history WHERE resource=$1 AND id=$2 AND ($3::bigint IS NULL OR revision<$3)
                 ORDER BY revision DESC LIMIT $4")
            };
            let mut items: Vec<Value> = sqlx::query_scalar(sql)
                .bind(&c.resource)
                .bind(id)
                .bind(body["before"].as_i64())
                .bind(limit + 1)
                .fetch_all(db)
                .await?;
            let more = items.len() > limit as usize;
            items.truncate(limit as usize);
            let next = more.then(|| items[limit as usize - 1][key].clone());
            Ok(json!({"items":items,"nextBefore":next}))
        }
        "download" => {
            let file:Uuid=sqlx::query_scalar("SELECT file_id FROM app.miy_record_files WHERE resource=$1 AND id=$2 AND version=$3")
                .bind(&c.resource).bind(id).bind(body["version"].as_i64()).fetch_optional(db).await?.ok_or_else(absent)?;
            Ok(json!({"fileId":file,"version":body["version"],"revision":row.revision}))
        }
        _ => Err(invalid()),
    }
}

pub(super) async fn change(
    db: &mut PgConnection,
    actor: &Identity,
    c: &Command,
    r: &Resource,
    model: &model::Model,
) -> Result<Value> {
    let input = &c.input;
    let op = c.operation.as_str();
    let request = uuid(&input["requestId"])?;
    let fingerprint = digest(json!([c.resource, op, input]).to_string());
    // Claim before the row lock. The unique constraint serializes retries
    // even when a network response is lost after a successful COMMIT.
    if c.mode != "status" {
        sqlx::query("INSERT INTO app.miy_change_receipts(actor,connection,request_id,fingerprint,resource,action)
            VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING")
            .bind(&actor.user_id).bind(&c.connection).bind(request).bind(&fingerprint)
            .bind(&c.resource).bind(op).execute(&mut *db).await?;
    }
    let receipt=sqlx::query("SELECT fingerprint,target,revision,file_version FROM app.miy_change_receipts WHERE actor=$1 AND connection=$2 AND request_id=$3 FOR UPDATE")
        .bind(&actor.user_id).bind(&c.connection).bind(request).fetch_optional(&mut *db).await?;
    let Some(receipt) = receipt else {
        return Ok(json!({"status":"unknown","requestId":request}));
    };
    if receipt.get::<String, _>("fingerprint") != fingerprint {
        return Err(conflict("request_id_reused"));
    }
    if let Some(id) = receipt.get::<Option<Uuid>, _>("target") {
        let _ = one(db, actor, &c.resource, id, r, false, true).await?;
        return Ok(
            json!({"status":"succeeded","requestId":request,"id":id,"revision":receipt.get::<i64,_>("revision"),"fileVersion":receipt.get::<Option<i64>,_>("file_version"),"replayed":true}),
        );
    }
    if c.mode == "status" {
        return Ok(json!({"status":"unknown","requestId":request}));
    }
    let mut row = if op == "create" {
        let mut data = json!({});
        for (n, f) in &r.fields {
            if let Some(initial) = &f.initial {
                data[n] = json!(initial);
            }
        }
        Record {
            id: Uuid::new_v4(),
            revision: 0,
            creator: actor.user_id.clone(),
            data,
            deleted: false,
        }
    } else {
        let existing = one(db, actor, &c.resource, uuid(&input["id"])?, r, true, false).await?;
        if input["revision"].as_i64() != Some(existing.revision) {
            return Err(stale());
        }
        existing
    };
    if op == "delete" {
        // The target is locked for update. A concurrent reference creator
        // holds a share lock on that same row until it commits.
        let mut refs = Vec::new();
        for (resource, other) in &model.resources {
            for (key, field) in &other.fields {
                if field.reference.as_deref() == Some(&c.resource) {
                    refs.push(json!({"resource":resource,"data":{(key):row.id}}));
                }
            }
        }
        if !refs.is_empty() {
            let used: bool = sqlx::query_scalar(
                "SELECT EXISTS(
                SELECT FROM jsonb_to_recordset($1::jsonb) AS ref(resource text,data jsonb)
                JOIN app.miy_records r ON r.resource=ref.resource AND r.data @> ref.data
                WHERE NOT r.deleted AND (r.resource,r.id)<>($2,$3))",
            )
            .bind(json!(refs))
            .bind(&c.resource)
            .bind(row.id)
            .fetch_one(&mut *db)
            .await?;
            if used {
                return Err(conflict("record_in_use"));
            }
        }
    }
    if let Some(values) = input["values"].as_object() {
        for (name, v) in values {
            if let Some(reference) = &r.fields[name].reference {
                let target:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM app.miy_records WHERE resource=$1 AND id=$2 AND NOT deleted AND ($3 OR creator=$4) FOR SHARE)")
                    .bind(reference).bind(uuid(v)?).bind(actor.is_app_owner() || model.resources[reference].read==Access::Workspace)
                    .bind(&actor.user_id).fetch_one(&mut *db).await?;
                if !target {
                    return Err(absent());
                }
            }
            row.data[name] = v.clone();
        }
    }
    if let Some(t) = r.transitions.get(op) {
        if !row.data[&t.field]
            .as_str()
            .is_some_and(|v| t.from.contains(v))
        {
            return Err(conflict("transition_not_allowed"));
        }
        if (t.separate_creator && row.creator == actor.user_id)
            || t.actor_field
                .as_ref()
                .is_some_and(|field| row.data[field] != actor.user_id)
        {
            return Err(denied());
        }
        row.data[&t.field] = json!(t.to);
    }
    if row.data.to_string().len() > 128 * 1024 {
        return Err(invalid());
    }
    row.revision += 1;
    row.deleted = op == "delete";
    if c.mode == "prepare" {
        return Ok(json!({"status":"prepared","requestId":request,"nextRevision":row.revision}));
    }
    if op == "create" {
        sqlx::query("INSERT INTO app.miy_records(resource,id,creator,data) VALUES($1,$2,$3,$4)")
            .bind(&c.resource)
            .bind(row.id)
            .bind(&row.creator)
            .bind(&row.data)
            .execute(&mut *db)
            .await?;
    } else {
        sqlx::query("UPDATE app.miy_records SET data=$3,revision=$4,deleted=$5,updated_at=clock_timestamp() WHERE resource=$1 AND id=$2")
            .bind(&c.resource).bind(row.id).bind(&row.data).bind(row.revision).bind(row.deleted)
            .execute(&mut *db).await?;
    }
    let mut version = None;
    if op == "attach" {
        let asset = c.asset.as_ref().ok_or_else(denied)?;
        let file = uuid(&input["fileId"])?;
        let next:i64=sqlx::query_scalar("INSERT INTO app.miy_record_files(resource,id,version,file_id,metadata)
            SELECT $1,$2,COALESCE(MAX(version),0)+1,$3,$4 FROM app.miy_record_files WHERE resource=$1 AND id=$2 RETURNING version")
            .bind(&c.resource).bind(row.id).bind(file).bind(asset).fetch_one(&mut *db).await?;
        version = Some(next);
    }
    sqlx::query("INSERT INTO app.miy_history(resource,id,revision,action,actor,data) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(&c.resource).bind(row.id).bind(row.revision).bind(op).bind(&actor.user_id).bind(&row.data).execute(&mut *db).await?;
    sqlx::query("INSERT INTO app.miy_outbox(resource,id,revision,action) VALUES($1,$2,$3,$4)")
        .bind(&c.resource)
        .bind(row.id)
        .bind(row.revision)
        .bind(op)
        .execute(&mut *db)
        .await?;
    sqlx::query("UPDATE app.miy_change_receipts SET target=$4,revision=$5,file_version=$6 WHERE actor=$1 AND connection=$2 AND request_id=$3")
        .bind(&actor.user_id).bind(&c.connection).bind(request).bind(row.id).bind(row.revision).bind(version).execute(&mut *db).await?;
    Ok(
        json!({"status":"succeeded","requestId":request,"id":row.id,"revision":row.revision,"fileVersion":version,"replayed":false}),
    )
}
