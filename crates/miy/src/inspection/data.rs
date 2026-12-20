//! Read only the selected installation, using its own scoped roles.
//! No provisioning credentials, cross-database queries, app handlers or browser SQL.
use super::{
    PAGE, Target, View,
    fields::{self, Column},
};
use crate::{
    State,
    http::{ApiError, ApiResult},
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{ConnectOptions, Connection, Executor, PgConnection, Postgres, Row, Transaction};
use std::time::Duration;
use tokio::sync::Semaphore;
use uuid::Uuid;

static SLOTS: Semaphore = Semaphore::const_new(2);
const TIMEOUT: Duration = Duration::from_secs(6);

fn unavailable(_: impl std::fmt::Display) -> ApiError {
    // Database errors can include schema, user-provided labels and values.
    ApiError::unavailable("inspection_unavailable")
}

pub(super) async fn read(s: &State, target: &Target<'_>, view: &View) -> ApiResult<Value> {
    let _slot = SLOTS
        .try_acquire()
        .map_err(|_| ApiError::unavailable("inspection_busy"))?;
    tokio::time::timeout(TIMEOUT, snapshot(s, target, view))
        .await
        .map_err(unavailable)?
}

#[derive(Clone, Copy, PartialEq)]
enum Reader {
    Runtime,
    // Only for an existing, app-owned, non-forced row-policy table. The
    // database role is derived from the installation, never from a request.
    PolicyTable,
}

async fn connect(
    s: &State,
    target: &Target<'_>,
    resource: Uuid,
    reader: Reader,
) -> ApiResult<PgConnection> {
    crate::database_lifecycle::require_available(&s.pool, &target.app, target.environment)
        .await
        .map_err(unavailable)?;
    let suffix = resource.simple();
    let db = format!("miy_app_{suffix}");
    let runtime = format!("miy_r_{suffix}");
    let migration = format!("miy_m_{suffix}");
    let owner = format!("miy_o_{suffix}");
    let secret: String = sqlx::query_scalar(
        "SELECT CASE WHEN $9 THEN migration_secret ELSE runtime_secret END
        FROM db_resources WHERE id=$1
        AND installation_id=$2 AND app_id=$3 AND environment=$4 AND database_name=$5
        AND runtime_role=$6 AND owner_role=$7 AND migration_role=$8 AND status='ready'",
    )
    .bind(resource)
    .bind(target.installation)
    .bind(&target.app)
    .bind(target.environment)
    .bind(&db)
    .bind(&runtime)
    .bind(owner)
    .bind(&migration)
    .bind(reader == Reader::PolicyTable)
    .fetch_one(&s.pool)
    .await
    .map_err(unavailable)?;
    let password = crate::auth::decrypt(&secret).map_err(unavailable)?;
    let login = match reader {
        Reader::Runtime => runtime,
        Reader::PolicyTable => migration,
    };
    let opts = s
        .pool
        .connect_options()
        .as_ref()
        .clone()
        .database(&db)
        .username(&login)
        .password(&password)
        .application_name("miy-inspection")
        .options([
            ("default_transaction_read_only", "on"),
            ("search_path", "pg_catalog"),
            ("statement_timeout", "3500"),
            ("lock_timeout", "750"),
            ("idle_in_transaction_session_timeout", "5000"),
            // Fail instead of silently filtering rows or evaluating app policies.
            ("row_security", "off"),
            ("jit", "off"),
        ])
        .disable_statement_logging();
    PgConnection::connect_with(&opts).await.map_err(unavailable)
}

async fn begin(
    conn: &mut PgConnection,
    resource: Uuid,
    reader: Reader,
) -> ApiResult<Transaction<'_, Postgres>> {
    let mut tx = conn.begin().await.map_err(unavailable)?;
    tx.execute("SET TRANSACTION READ ONLY")
        .await
        .map_err(unavailable)?;
    tx.execute("SET LOCAL search_path = pg_catalog")
        .await
        .map_err(unavailable)?;
    let suffix = resource.simple();
    let owner = format!("miy_o_{suffix}");
    let login = match reader {
        Reader::Runtime => format!("miy_r_{suffix}"),
        Reader::PolicyTable => {
            tx.execute(format!("SET LOCAL ROLE {owner}").as_str())
                .await
                .map_err(unavailable)?;
            format!("miy_m_{suffix}")
        }
    };
    let role = if reader == Reader::PolicyTable {
        &owner
    } else {
        &login
    };
    let ok: bool = sqlx::query_scalar(
        "SELECT current_database()=$1 AND session_user=$2 AND current_user=$3
          AND current_setting('transaction_read_only')='on' AND current_setting('row_security')='off'
          AND NOT EXISTS (SELECT FROM pg_roles WHERE rolname IN (session_user,current_user)
                          AND (rolsuper OR rolbypassrls OR rolcreaterole OR rolcreatedb))",
    )
    .bind(format!("miy_app_{suffix}"))
    .bind(&login)
    .bind(role)
    .fetch_one(&mut *tx)
    .await
    .map_err(unavailable)?;
    if !ok {
        return Err(ApiError::forbidden());
    }
    Ok(tx)
}

async fn snapshot(s: &State, target: &Target<'_>, view: &View) -> ApiResult<Value> {
    let resource = target
        .resource
        .ok_or_else(|| ApiError::unavailable("inspection_unavailable"))?;
    let mut conn = connect(s, target, resource, Reader::Runtime).await?;
    let mut tx = begin(&mut conn, resource, Reader::Runtime).await?;
    let id = match view {
        View::Overview {} => {
            let list = tables(&mut tx, resource, None).await?;
            tx.rollback().await.map_err(unavailable)?;
            return Ok(serde_json::to_value(list)?);
        }
        View::Files { .. } => return Err(ApiError::bad("invalid_inspection_view")),
        View::Rows { table, .. } | View::Field { table, .. } | View::Record { table, .. } => *table,
    };
    let table = tables(&mut tx, resource, Some(id))
        .await?
        .pop()
        .ok_or_else(ApiError::not_found)?;
    if table.policy {
        // Only the native catalog can request this separate connection. The
        // original login must also have SELECT. Recheck the same table, policy
        // and application role under a lock before projecting any data.
        tx.rollback().await.map_err(unavailable)?;
        drop(conn);
        conn = connect(s, target, resource, Reader::PolicyTable).await?;
        tx = begin(&mut conn, resource, Reader::PolicyTable).await?;
    }
    let locked = locked_table(&mut tx, resource, id, table).await?;
    let value = match view {
        View::Rows { page, query, .. } => {
            records(&mut tx, locked, *page, super::filter(query)?, None).await?
        }
        View::Field {
            row, column, part, ..
        } => field(&mut tx, locked, row, *column, *part).await?,
        View::Record { row, .. } => {
            if !valid_row(row) {
                return Err(ApiError::bad("invalid_inspection_row"));
            }
            records(&mut tx, locked, 0, "", Some(row)).await?
        }
        _ => return Err(ApiError::bad("invalid_inspection_view")),
    };
    tx.rollback().await.map_err(unavailable)?;
    Ok(value)
}

#[derive(Serialize)]
struct Table {
    id: i64,
    name: String,
    label: Option<String>,
    estimate: Option<i64>,
    #[serde(skip)]
    policy: bool,
}

async fn tables(conn: &mut PgConnection, resource: Uuid, id: Option<u32>) -> ApiResult<Vec<Table>> {
    // Only physical app tables belonging to this resource. Skip views, foreign
    // tables, rules, forced RLS, extension objects, non-persistent and migration metadata.
    let rows = sqlx::query(
        "SELECT c.oid::bigint AS oid,c.relname::text AS name, c.reltuples::bigint AS estimate, c.relrowsecurity,
          left(coalesce(obj_description(c.oid,'pg_class'),''),256) AS comment
         FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
         WHERE n.nspname='app' AND c.relkind='r' AND c.relpersistence='p' AND NOT c.relhasrules
           AND NOT c.relforcerowsecurity AND pg_get_userbyid(c.relowner)=$1
           AND has_table_privilege($3::name,c.oid,'SELECT') AND ($2::bigint IS NULL OR c.oid::bigint=$2)
           AND NOT EXISTS (SELECT FROM pg_depend d WHERE d.objid=c.oid
             AND d.classid='pg_class'::regclass AND d.deptype='e')
         ORDER BY c.relname",
    )
    .bind(format!("miy_o_{}",resource.simple()))
    .bind(id.map(i64::from))
    .bind(format!("miy_r_{}",resource.simple()))
    .fetch_all(conn)
    .await
    .map_err(unavailable)?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let name: String = r.get("name");
            let comment: &str = r.get("comment");
            let estimate: i64 = r.get("estimate");
            if name.starts_with("_sqlx_")
                || matches!(name.as_str(), "schema_migrations" | "app_metadata")
                || fields::hidden(&name, comment)
            {
                return None;
            }
            Some(Table {
                id: r.get("oid"),
                name,
                label: fields::label(comment),
                policy: r.get("relrowsecurity"),
                estimate: (estimate >= 0).then_some(estimate),
            })
        })
        .collect())
}

async fn columns(conn: &mut PgConnection, table: u32) -> ApiResult<(Vec<Column>, usize)> {
    let rows=sqlx::query(
        "SELECT a.attnum AS number,a.attname::text AS name, t.typname::text AS ty, a.attgenerated<>'v' AND n.nspname='pg_catalog' AS builtin,
           left(coalesce(col_description(a.attrelid,a.attnum),''),256) AS comment,
           EXISTS(SELECT FROM pg_index i WHERE i.indrelid=a.attrelid AND i.indisprimary AND a.attnum=ANY(i.indkey)) AS pk
         FROM pg_attribute a JOIN pg_type t ON t.oid=a.atttypid JOIN pg_namespace n ON n.oid=t.typnamespace
         WHERE a.attrelid::bigint=$1 AND a.attnum>0 AND NOT a.attisdropped ORDER BY a.attnum"
    ).bind(i64::from(table)).fetch_all(conn).await.map_err(unavailable)?;
    let mut columns = Vec::new();
    for r in &rows {
        let name: String = r.get("name");
        let comment: &str = r.get("comment");
        if !r.get::<bool, _>("builtin") || fields::hidden(&name, comment) {
            continue;
        }
        let Some(kind) = fields::kind(r.get("ty")) else {
            continue;
        };
        columns.push(Column {
            number: r.get("number"),
            name,
            kind,
            label: fields::label(comment),
            primary: r.get("pk"),
        });
    }
    let hidden = rows.len() - columns.len();
    Ok((columns, hidden))
}

fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

// Row locators include the row version. A stale selection after an update is
// never resolved by position on another page. These values are bound as text.
fn valid_row(row: &str) -> bool {
    row.len() <= 48
        && row.starts_with('(')
        && row.contains(")/")
        && row.contains(',')
        && row
            .bytes()
            .all(|b| b.is_ascii_digit() || b"(),/".contains(&b))
}

// Search only unstructured text. A match must not reveal a masked value
// through the presence/absence of a result, even if JSON is stored as text.
const PRIVATE_TEXT: &str = "-----begin (rsa |openssh )?private key|bearer |postgres(ql)?://|password=|api_key=|access_token=";
const DOCUMENT: &str = r#"^[[:space:]]*(\{|\[[[:space:]]*([\[\{"]|.*"[[:space:]]*:))"#;

// Build expressions only from catalog names after locking and rechecking the
// relation. Narrow the projection on wide tables and shorter list rows. Opaque
// binary data is represented by size. Do not use JSON or binary in search.
fn projection(columns: &[Column], limit: usize) -> (String, String, String) {
    let mut values = Vec::new();
    let mut search = Vec::new();
    let mut sort = "t.ctid DESC".to_owned();
    for col in columns {
        let key = format!("t.{}", ident(&col.name));
        values.push(match col.kind {
            "binary" => format!("octet_length({key})::text"),
            _ => format!("left({key}::text,{})", limit + 1),
        });
        if col.kind != "binary" && col.kind != "json" {
            let term = format!("strpos(lower({key}::text),lower($1))>0");
            if col.kind == "text" {
                search.push(format!(
                    "({term} AND {key}::text !~ '{DOCUMENT}' AND {key}::text !~* '{PRIVATE_TEXT}')"
                ));
            } else {
                search.push(term);
            }
        }
        if col.kind == "date"
            && matches!(
                col.name.as_str(),
                "created_at"
                    | "updated_at"
                    | "modified_at"
                    | "saved_at"
                    | "createdAt"
                    | "updatedAt"
            )
            && (sort == "t.ctid DESC" || col.name.starts_with("updated"))
        {
            sort = format!("{key} DESC NULLS LAST,t.ctid DESC");
        }
    }
    if search.is_empty() {
        search.push("false".into());
    }
    (values.join(","), search.join(" OR "), sort)
}

struct Locked {
    name: String,
    columns: Vec<Column>,
    hidden: usize,
}

async fn locked_table(
    conn: &mut PgConnection,
    resource: Uuid,
    id: u32,
    table: Table,
) -> ApiResult<Locked> {
    let name = ident(&table.name);
    conn.execute(format!("LOCK TABLE ONLY app.{name} IN ACCESS SHARE MODE").as_str())
        .await
        .map_err(unavailable)?;
    if !tables(conn, resource, Some(id))
        .await?
        .iter()
        .any(|t| t.name == table.name && t.policy == table.policy)
    {
        return Err(ApiError::not_found());
    }
    let (columns, hidden) = columns(conn, id).await?;
    Ok(Locked {
        name,
        columns,
        hidden,
    })
}

// A single long field is read in bounded pages. Only catalog-selected
// columns from this exact, still-current row version qualify. Never render or
// interpret arbitrary bytes. JSON must fit the scrub budget before paging.
async fn field(
    conn: &mut PgConnection,
    locked: Locked,
    row: &str,
    column: i16,
    part: u32,
) -> ApiResult<Value> {
    if !valid_row(row) || part > 1_048_575 {
        return Err(ApiError::bad("invalid_inspection_field"));
    }
    let Locked {
        name: table,
        columns,
        ..
    } = locked;
    let col = columns
        .iter()
        .find(|c| c.number == column)
        .ok_or_else(ApiError::not_found)?;
    let key = format!("t.{}", ident(&col.name));
    let binary = col.kind == "binary";
    let size: usize = if binary { 1024 } else { 16_384 };
    let offset = usize::try_from(part)
        .ok()
        .and_then(|p| p.checked_mul(size))
        .filter(|n| *n < 1_073_741_824)
        .ok_or_else(|| ApiError::bad("invalid_inspection_field"))?;
    // Documents are scrubbed as a whole before taking a page. Plain text and
    // bytea are sliced in Postgres so the server never loads an unbounded cell.
    let expression = if binary {
        format!("false AS document, encode(substr({key},$2,1025),'hex')")
    } else {
        let document = if col.kind == "json" {
            "true".to_owned()
        } else {
            format!("{key}::text ~ '{DOCUMENT}'")
        };
        format!(
            "{document} AS document, CASE
              WHEN {document} THEN CASE WHEN octet_length({key}::text)<=2097152 THEN {key}::text END
              WHEN {key}::text !~* '{PRIVATE_TEXT}' THEN substr({key}::text,$2,16385) END"
        )
    };
    let sql = format!(
        "SELECT {expression} AS content FROM ONLY app.{table} AS t WHERE (t.ctid::text||'/'||t.xmin::text)=$1"
    );
    let result = sqlx::query(&sql)
        .bind(row)
        .bind((offset + 1) as i32)
        .fetch_optional(conn)
        .await
        .map_err(unavailable)?
        .ok_or_else(ApiError::not_found)?;
    let Some(raw) = result.get::<Option<String>, _>("content") else {
        return Ok(json!({"content":null,"more":false}));
    };
    let (content, more) = if binary {
        (
            raw[..raw.len().min(size * 2)].to_owned(),
            raw.len() > size * 2,
        )
    } else if result.get::<bool, _>("document") {
        let (doc, restricted) = fields::present("json", &raw, usize::MAX);
        if restricted {
            return Ok(json!({"content":null,"more":false}));
        }
        let mut chars = doc.chars().skip(offset);
        let chunk = chars.by_ref().take(size).collect::<String>();
        (chunk, chars.next().is_some())
    } else {
        (
            raw.chars().take(size).collect::<String>(),
            raw.chars().nth(size).is_some(),
        )
    };
    Ok(json!({"content":content,"more":more}))
}

async fn records(
    conn: &mut PgConnection,
    locked: Locked,
    page: u32,
    query: &str,
    row: Option<&str>,
) -> ApiResult<Value> {
    let Locked {
        name,
        columns,
        hidden,
    } = locked;
    if columns.is_empty() {
        return Ok(json!({"columns":[],"hidden":hidden,"items":[],"more":false}));
    }
    let chunk = if row.is_some() { 1 } else { PAGE };
    let limit = (1_048_576 / (columns.len() * (chunk + 1) as usize)).min(if row.is_some() {
        524_288
    } else {
        320
    });
    let (values, search, sort) = projection(&columns, limit);
    // ctid and xmin identify one version within this relation. ONLY avoids
    // reading any inherited children or foreign partitions.
    let sql = format!(
        "SELECT t.ctid::text||'/'||t.xmin::text AS locator,ARRAY[{values}]::text[] AS cells
        FROM ONLY app.{name} AS t WHERE ($1::text='' OR ({search}))
        AND ($2::text IS NULL OR (t.ctid::text||'/'||t.xmin::text)=$2)
        ORDER BY {sort} LIMIT $3 OFFSET $4"
    );
    let rows = sqlx::query(&sql)
        .bind(query)
        .bind(row)
        .bind(chunk + 1)
        .bind(i64::from(page) * chunk)
        .fetch_all(conn)
        .await
        .map_err(unavailable)?;
    if row.is_some() && rows.len() != 1 {
        return Err(ApiError::not_found());
    }
    let mut items = Vec::new();
    for r in rows.iter().take(chunk as usize) {
        let raw: Vec<Option<String>> = r.try_get("cells").map_err(unavailable)?;
        let mut clipped = Vec::new();
        let mut values = Vec::new();
        for (index, (item, col)) in raw.iter().zip(&columns).enumerate() {
            let value = item.as_deref().map(|raw| {
                let (text, limited) = fields::present(col.kind, raw, limit);
                if limited {
                    clipped.push(index);
                }
                text
            });
            values.push(value);
        }
        items.push(json!({"row":r.get::<String,_>("locator"),"values":values,"clipped":clipped}));
    }
    Ok(json!({"columns":columns,"hidden":hidden,"items":items,"more":rows.len()>chunk as usize}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_catalog_identifiers_can_become_sql() {
        assert_eq!(ident("a\" b"), "\"a\"\" b\"");
        assert!(valid_row("(1,2)/42"));
        assert!(!valid_row("x' or 1=1"));
        assert!(!valid_row("(1,2)/42 log"));
        let col = Column {
            number: 1,
            name: "x\";--".to_owned(),
            label: Some("not in SQL".into()),
            kind: "text",
            primary: false,
        };
        let (values, search, sort) = projection(&[col], 20);
        assert_eq!(values, "left(t.\"x\"\";--\"::text,21)");
        assert!(search.contains("lower($1)"));
        assert_eq!(sort, "t.ctid DESC");
    }
}
