//! A stopped app, a lost answer, a changing record or a cancelled request costs
//! nobody else their events, search results, storage or saved work. Started by
//! scripts/test-business.py with real app processes, databases and file bytes.
use super::*;
use axum::{
    extract::Request,
    http::StatusCode,
    response::{IntoResponse, Response as Answer},
};
use std::{collections::BTreeSet, sync::Mutex};

/// What goes wrong with the next request for one operation.
enum Fault {
    /// The app never sees it.
    Unreached,
    /// The app carries it out, but its answer gets lost.
    Lost,
    /// Something changes in Core before the app's answer arrives.
    Meanwhile(String),
    /// The app returns something else as the end of a page.
    PageEnd(&'static str),
}
type Next = Arc<Mutex<Option<(&'static str, Fault)>>>;

/// Puts a relay between Core and a running app.
async fn relay(pool: &PgPool, app: &App) -> Result<Next> {
    let port: i32 = sqlx::query_scalar("SELECT runtime_port FROM installations WHERE id=$1")
        .bind(app.installation)
        .fetch_one(pool)
        .await?;
    let next = Next::default();
    let (faults, pool_in) = (next.clone(), pool.clone());
    let origin = listen(Router::new().fallback(move |request: Request| {
        let (faults, pool) = (faults.clone(), pool_in.clone());
        async move {
            forward(&pool, port, &faults, request)
                .await
                .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
        }
    }))
    .await?;
    sqlx::query("UPDATE installations SET runtime_port=$2 WHERE id=$1")
        .bind(app.installation)
        .bind(origin.rsplit_once(':').unwrap().1.parse::<i32>()?)
        .execute(pool)
        .await?;
    Ok(next)
}
async fn forward(pool: &PgPool, port: i32, faults: &Next, request: Request) -> Result<Answer> {
    let (head, body) = request.into_parts();
    let body = axum::body::to_bytes(body, 1 << 20).await?;
    let command = serde_json::from_slice::<Value>(&body).unwrap_or_default();
    let fault = {
        let mut next = faults.lock().unwrap();
        let hit = next.as_ref().is_some_and(|(operation, _)| {
            command["operation"] == *operation && command["mode"] != "prepare"
        });
        if hit { next.take().map(|v| v.1) } else { None }
    };
    ensure!(!matches!(fault, Some(Fault::Unreached)));
    let answer = Client::new()
        .request(head.method, format!("http://127.0.0.1:{port}{}", head.uri))
        .headers(head.headers)
        .body(body)
        .send()
        .await?;
    let status = answer.status();
    let mut value = answer.json::<Value>().await?;
    match fault {
        Some(Fault::Lost) => anyhow::bail!("lost"),
        Some(Fault::Meanwhile(change)) => {
            pool.execute(change.as_str()).await?;
        }
        Some(Fault::PageEnd(end)) => value["nextCursor"] = json!(end),
        _ => {}
    }
    Ok((status, Json(value)).into_response())
}

#[tokio::test]
#[ignore = "requires scripts/test-business.py"]
async fn failures_stay_local() -> Result<()> {
    use BrowserPurpose::*;
    let pool = disposable().await?;
    crate::component_registry::seed(&pool).await?;
    let root = tempfile::tempdir()?;
    let s = fixture(pool.clone(), root.path()).await?;
    pool.execute("INSERT INTO users(id,name,admin) VALUES('chief','Administrator',true),('owner','Owner',false),
        ('member','Member',false),('peer','Peer',false)").await?;
    let contract = bc::compile(Path::new(&std::env::var("MIY_BUSINESS_FIXTURE")?))?;
    let parts: Resource = serde_json::from_value(contract["model"]["resources"]["parts"].clone())?;
    let core = listen(crate::http::router_for(s.clone(), Portal)).await?;
    let mut provider = app(&pool, &core, "inventory", "dev", &contract).await?;
    let console = Browser::new(&s, "chief", Console, None).await?;
    let portal = Browser::new(&s, "member", Portal, None).await?;
    let cli = Cli::new(&pool, "member", &portal.url).await?;
    let request = approval(
        &provider,
        &parts,
        "parts",
        json!(parts.operations()),
        json!(["name", "quantity", "price", "status", "due"]),
    );
    let conn = approve(&console, &request).await?;
    link(&portal, &cli, conn, &request).await?;
    let next = relay(&pool, &provider).await?;
    attachments(
        &pool,
        root.path(),
        &console,
        &cli,
        &mut provider,
        conn,
        &next,
    )
    .await?;
    println!("PASS refused, unreached, lost and disputed attachments keep files and quota right");
    pages(&cli, &mut provider, conn, &next).await?;
    println!("PASS search pages survive deleted, changed, equal, missing and long values");
    values(&cli, &mut provider, conn).await?;
    println!(
        "PASS records older than a status have its initial value, and time zones are one time"
    );
    prepared_again(&pool, &portal, &cli, &provider, conn, &request).await?;
    println!("PASS the same request can be prepared again after a new link or provider release");
    deliveries(&pool, &core, &console, &contract, &parts, &mut provider).await?;
    println!("PASS stopped and silent consumers hold back their own events only");
    cancelled(&pool).await?;
    println!("PASS a cancelled request takes nobody else's writes with it");
    Ok(())
}

async fn record(cli: &Cli, conn: Uuid, values: Value) -> Result<Uuid> {
    let input = json!({"requestId":Uuid::new_v4(),"values":values});
    uuid(&cli.change(conn, "create", input).await?["id"])
}
async fn update(cli: &Cli, conn: Uuid, id: Uuid, revision: i64, values: Value) -> Result<Value> {
    let input = json!({"id":id,"revision":revision,"requestId":Uuid::new_v4(),"values":values});
    cli.change(conn, "update", input).await
}

async fn attachments(
    pool: &PgPool,
    root: &Path,
    console: &Browser,
    cli: &Cli,
    provider: &mut App,
    conn: Uuid,
    next: &Next,
) -> Result<()> {
    let installation = provider.installation;
    let item = record(cli, conn, json!({"name":"With documents"})).await?;
    let bytes = |revision: i64| vec![revision as u8; 4096];
    let stage = |revision: i64| async move {
        let body = bytes(revision);
        let path = format!("/api/v1/business/uploads/{conn}?recordId={item}&name=a.bin");
        let sent = cli
            .request(Method::PUT, &path)
            .header("idempotency-key", Uuid::new_v4().to_string())
            .header("if-match", format!("\"{revision}\""))
            .header("x-content-sha256", hash(&body))
            .body(body)
            .send()
            .await?;
        status(&sent, 200)?;
        uuid(&sent.json::<Value>().await?["fileId"])
    };
    let input = |revision: i64, file: Uuid| {
        json!({"connectionId":conn,"operation":"attach","input":{
            "id":item,"revision":revision,"requestId":Uuid::new_v4(),"fileId":file}})
    };
    let prepare = |revision: i64, file: Uuid| async move {
        let mut args = input(revision, file);
        let plan = cli.tool("prepare_change", args.clone(), 200).await?;
        args["changeId"] = plan["changeId"].clone();
        anyhow::Ok(args)
    };
    let used = || async {
        let url = format!("/installations/{installation}/file-quota");
        let view = console.request(Method::GET, &url).send().await?;
        status(&view, 200)?;
        let view = view.json::<Value>().await?;
        ensure!(view["usedBytes"] == view["usedFiles"].as_i64().unwrap() * 4096);
        view["usedFiles"].as_i64().context("used files")
    };
    let state = |file: Uuid| async move {
        sqlx::query_as::<_, (String, bool)>(
            "SELECT status,business_change IS NOT NULL FROM app_files WHERE id=$1",
        )
        .bind(file)
        .fetch_one(pool)
        .await
    };
    let sweep = || async {
        let report = crate::storage::sweep(pool, root).await;
        anyhow::Ok(report.map_err(|e| anyhow::anyhow!(e.code))?.released)
    };
    let age = |file: Uuid, change: &'static str| async move {
        sqlx::query(&format!("UPDATE app_files SET {change} WHERE id=$1"))
            .bind(file)
            .execute(pool)
            .await
    };
    let waited = "updated_at=updated_at-interval '16 minutes'";
    let reserved = ("pending".to_owned(), true);

    // Somebody else changes the record between the upload and the commit.
    for revision in 1..=3 {
        let file = stage(revision).await?;
        ensure!(used().await? == 1);
        let args = prepare(revision, file).await?;
        update(cli, conn, item, revision, json!({"quantity":revision})).await?;
        let refusal = cli.tool("commit_change", args, 412).await?;
        ensure!(refusal["error"]["code"] == "record_changed");
        ensure!(used().await? == 0, "a refused upload still uses quota");
        cli.tool("prepare_change", input(revision + 1, file), 403)
            .await?;
    }
    ensure!(sweep().await? == 3 && blobs(root)? == 0);

    // The app never saw the commit. After a while the upload is usable again.
    let file = stage(4).await?;
    *next.lock().unwrap() = Some(("attach", Fault::Unreached));
    cli.tool("commit_change", prepare(4, file).await?, 503)
        .await?;
    crate::business::settle_uploads(pool).await?;
    ensure!(state(file).await? == reserved);
    cli.tool("prepare_change", input(4, file), 403).await?;
    age(file, waited).await?;
    crate::business::settle_uploads(pool).await?;
    ensure!(state(file).await? == ("pending".into(), false));
    let done = cli
        .tool("commit_change", prepare(4, file).await?, 200)
        .await?;
    ensure!(done["fileVersion"] == 1 && done["replayed"] == false);
    ensure!(state(file).await? == ("attached".into(), true));

    // The app attached the file, but its answer got lost for more than a day.
    let file = stage(5).await?;
    *next.lock().unwrap() = Some(("attach", Fault::Lost));
    cli.tool("commit_change", prepare(5, file).await?, 503)
        .await?;
    age(file, "expires_at=clock_timestamp()-interval '1 hour'").await?;
    ensure!(sweep().await? == 0 && blobs(root)? == 2 && used().await? == 2);
    age(file, waited).await?;
    let running = |status: &'static str| {
        sqlx::query("UPDATE installations SET runtime_status=$2 WHERE id=$1")
            .bind(installation)
            .bind(status)
            .execute(pool)
    };
    running("stopped").await?;
    crate::business::settle_uploads(pool).await?;
    ensure!(state(file).await? == reserved);
    running("running").await?;
    crate::business::settle_uploads(pool).await?;
    ensure!(state(file).await? == ("attached".into(), true));
    let input_of =
        |version: i64| json!({"connectionId":conn,"input":{"id":item,"version":version}});
    let link = cli.tool("get_file_link", input_of(2), 200).await?;
    let path = link["authenticatedPath"].as_str().unwrap();
    let copy = cli.request(Method::GET, path).send().await?;
    status(&copy, 200)?;
    ensure!(copy.bytes().await?[..] == bytes(5)[..]);

    // Core turns the answer down after the app has attached the file. That is
    // no refusal by the app: its bytes stay until the outcome is known.
    let file = stage(6).await?;
    let mut args = prepare(6, file).await?;
    let hash_is = |value: &str| {
        format!("UPDATE business_connections SET contract_hash={value} WHERE id='{conn}'")
    };
    *next.lock().unwrap() = Some((
        "attach",
        Fault::Meanwhile(hash_is("reverse(contract_hash)")),
    ));
    cli.tool("commit_change", args.clone(), 403).await?;
    ensure!(
        state(file).await? == reserved,
        "an attached file was released"
    );
    pool.execute(hash_is("reverse(contract_hash)").as_str())
        .await?;
    args.as_object_mut().unwrap().remove("changeId");
    let known = cli.tool("get_operation_status", args, 200).await?;
    ensure!(known["status"] == "succeeded" && known["fileVersion"] == 3);
    ensure!(state(file).await? == ("attached".into(), true));

    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM app.miy_record_files")
        .fetch_one(&mut provider.db)
        .await?;
    ensure!(kept == 3 && used().await? == 3 && sweep().await? == 0 && blobs(root)? == 3);
    Ok(())
}
fn blobs(root: &Path) -> Result<usize> {
    let mut found = 0;
    for entry in std::fs::read_dir(root)? {
        let path = entry?.path();
        if path.is_dir() {
            found += blobs(&path)?;
        } else if path.extension().is_some_and(|e| e == "blob") {
            found += 1;
        }
    }
    Ok(found)
}

async fn search(cli: &Cli, conn: Uuid, input: &Value) -> Result<(Vec<Value>, Value)> {
    let args = json!({"connectionId":conn,"input":input});
    let page = cli.tool("search_records", args, 200).await?;
    Ok((
        page["items"].as_array().unwrap().clone(),
        page["nextCursor"].clone(),
    ))
}
fn names(items: &[Value]) -> Vec<&str> {
    items
        .iter()
        .map(|i| i["data"]["name"].as_str().unwrap())
        .collect()
}
/// Everything behind one page end, still two records at a time.
async fn rest(cli: &Cli, conn: Uuid, input: &Value, mut end: Value) -> Result<Vec<Value>> {
    let mut all = vec![];
    while !end.is_null() {
        let mut input = input.clone();
        input["cursor"] = end;
        let page = search(cli, conn, &input).await?;
        ensure!(!page.0.is_empty() || page.1.is_null());
        all.extend(page.0);
        end = page.1;
        ensure!(all.len() < 50, "endless search {input} {end}");
    }
    Ok(all)
}

async fn pages(cli: &Cli, provider: &mut App, conn: Uuid, next: &Next) -> Result<()> {
    // The last record of a page changes in different ways before the next page.
    for change in ["delete", "leave", "move"] {
        for n in 0..6 {
            record(
                cli,
                conn,
                json!({"name":format!("{change} {n}"),"quantity":7}),
            )
            .await?;
        }
        let input = json!({"query":change,"filter":{"quantity":7},"sort":"name","limit":2});
        let (first, end) = search(cli, conn, &input).await?;
        ensure!(names(&first) == [format!("{change} 0"), format!("{change} 1")]);
        let last = uuid(&first[1]["id"])?;
        ensure!(end == format!("{last}:{change} 1"));
        let mut expected = (2..6).map(|n| format!("{change} {n}")).collect::<Vec<_>>();
        match change {
            "delete" => {
                let input = json!({"id":last,"revision":1,"requestId":Uuid::new_v4()});
                cli.change(conn, "delete", input).await?;
            }
            "leave" => {
                update(cli, conn, last, 1, json!({"quantity":8})).await?;
            }
            _ => {
                update(cli, conn, last, 1, json!({"name":"move to the end"})).await?;
                expected.push("move to the end".into());
            }
        }
        let others = rest(cli, conn, &input, end).await?;
        ensure!(names(&others) == expected, "{change}: {:?}", names(&others));
    }

    // Equal and missing values, and numbers with more digits than JSON keeps.
    for quantity in [
        json!(7),
        json!(9),
        json!(7),
        json!(null),
        json!(7),
        json!(null),
    ] {
        let mut values = json!({"name":"mixed"});
        if !quantity.is_null() {
            values["quantity"] = quantity;
        }
        record(cli, conn, values).await?;
    }
    // Different in the database, but five of these are one price to a caller.
    sqlx::query(
        "INSERT INTO app.miy_records(resource,id,creator,data)
        SELECT 'parts',gen_random_uuid(),'owner',jsonb_build_object('name','mixed','price',CASE
            WHEN n<6 THEN ('33.333333333333333'||n)::numeric WHEN n=6 THEN 0.30000000000000004 ELSE 1e23 END)
        FROM generate_series(1,7) n",
    )
    .execute(&mut provider.db)
    .await?;
    let mut db_order = vec![];
    for (sort, key) in [
        ("id", "NULL::jsonb"),
        ("quantity", "data->'quantity'"),
        ("price", "to_jsonb((data->>'price')::float8)"),
    ] {
        for (descending, order) in [(false, "ASC"), (true, "DESC")] {
            let expected: Vec<Uuid> = sqlx::query_scalar(&format!(
                "SELECT id FROM app.miy_records WHERE data->>'name'='mixed' ORDER BY {key} {order} NULLS LAST,id {order}"
            ))
            .fetch_all(&mut provider.db)
            .await?;
            let input = json!({"query":"mixed","sort":sort,"descending":descending,"limit":2});
            let (mut all, end) = search(cli, conn, &input).await?;
            all.extend(rest(cli, conn, &input, end).await?);
            let found = all
                .iter()
                .map(|i| uuid(&i["id"]))
                .collect::<Result<Vec<_>>>()?;
            ensure!(found.len() == 13 && found == expected, "{sort} {order}");
            db_order.push(found);
        }
    }
    ensure!(db_order.iter().collect::<BTreeSet<_>>().len() == 6);

    // An unusable position is refused. It never looks like the end.
    let any = db_order[0][0];
    for input in [
        json!({"cursor":"nonsense"}),
        json!({"cursor":format!("{any}:7")}),
        json!({"sort":"quantity","cursor":format!("{any}:seven")}),
    ] {
        let args = json!({"connectionId":conn,"input":input});
        cli.tool("search_records", args, 400).await?;
    }
    // Nor can an app hand its caller anything but the last row it returned.
    *next.lock().unwrap() = Some(("search", Fault::PageEnd("hidden")));
    let args = json!({"connectionId":conn,"input":{"query":"mixed","limit":2}});
    cli.tool("search_records", args, 503).await?;
    ensure!(next.lock().unwrap().is_none());
    Ok(())
}

async fn values(cli: &Cli, provider: &mut App, conn: Uuid) -> Result<()> {
    // Another person made two records before the app had a status at all.
    let old: Vec<Uuid> = sqlx::query_scalar(
        "INSERT INTO app.miy_records(resource,creator,data)
        SELECT 'parts','owner',jsonb_build_object('name','older '||n) FROM generate_series(1,2) n RETURNING id",
    )
    .fetch_all(&mut provider.db)
    .await?;
    record(cli, conn, json!({"name":"older 3"})).await?;
    let get = |id: Uuid| async move {
        let args = json!({"connectionId":conn,"input":{"id":id}});
        cli.tool("get_record", args, 200).await
    };
    ensure!(get(old[0]).await?["data"] == json!({"name":"older 1","status":"draft"}));
    for input in [
        json!({"query":"older","filter":{"status":"draft"},"sort":"name","limit":2}),
        json!({"query":"older","sort":"status","limit":2}),
        json!({"query":"older","sort":"status","descending":true,"limit":2}),
    ] {
        let (mut all, end) = search(cli, conn, &input).await?;
        all.extend(rest(cli, conn, &input, end).await?);
        let found = names(&all).into_iter().collect::<BTreeSet<_>>();
        ensure!(all.len() == 3 && found.len() == 3, "{input}: {found:?}");
    }
    let drafts = json!({"query":"DRAFT","filter":{"name":"older 2"}});
    ensure!(names(&search(cli, conn, &drafts).await?.0) == ["older 2"]);
    let input = json!({"id":old[0],"revision":1,"requestId":Uuid::new_v4()});
    ensure!(cli.change(conn, "publish", input).await?["revision"] == 2);
    ensure!(get(old[0]).await?["data"]["status"] == "published");
    let input = json!({"query":"older","filter":{"status":"draft"},"sort":"name"});
    ensure!(names(&search(cli, conn, &input).await?.0) == ["older 2", "older 3"]);
    let input = json!({"query":"older","filter":{"status":"published"}});
    ensure!(names(&search(cli, conn, &input).await?.0) == ["older 1"]);
    // Any change writes the value down, also for the app's own queries.
    update(cli, conn, old[1], 1, json!({"quantity":1})).await?;
    let stored: String =
        sqlx::query_scalar("SELECT data->>'status' FROM app.miy_records WHERE id=$1")
            .bind(old[1])
            .fetch_one(&mut provider.db)
            .await?;
    ensure!(stored == "draft");

    // As text, the last of these moments would come first.
    for (name, due) in [
        ("due 4", "2026-12-24T21:30:00.000001-05:00"),
        ("due 1", "2026-12-25T09:00:00+09:00"),
        ("due 3", "2026-12-25T01:00:00Z"),
        ("due 2", "2026-12-25T00:00:00.5Z"),
    ] {
        record(cli, conn, json!({"name":name,"due":due})).await?;
    }
    let input = json!({"query":"due","sort":"due","limit":2});
    let (mut all, end) = search(cli, conn, &input).await?;
    ensure!(all[0]["data"]["due"] == "2026-12-25T00:00:00.000000Z");
    all.extend(rest(cli, conn, &input, end).await?);
    ensure!(names(&all) == ["due 1", "due 2", "due 3", "due 4"]);
    let input = json!({"query":"due","filter":{"due":"2026-12-25T10:00:00.000+09:00"}});
    ensure!(names(&search(cli, conn, &input).await?.0) == ["due 3"]);
    let beyond = json!({"connectionId":conn,"operation":"create","input":{
        "requestId":Uuid::new_v4(),"values":{"name":"late","due":"9999-12-31T23:59:59-01:00"}}});
    cli.tool("prepare_change", beyond, 400).await?;
    Ok(())
}

async fn prepared_again(
    pool: &PgPool,
    portal: &Browser,
    cli: &Cli,
    provider: &App,
    conn: Uuid,
    request: &Value,
) -> Result<()> {
    let item = record(cli, conn, json!({"name":"Prepared","quantity":1})).await?;
    let args = json!({"connectionId":conn,"operation":"update","input":{
        "id":item,"revision":1,"requestId":Uuid::new_v4(),"values":{"quantity":2}}});
    let prepare = || async {
        let plan = cli.tool("prepare_change", args.clone(), 200).await?;
        ensure!(plan["status"] == "prepared");
        uuid(&plan["changeId"])
    };
    let commit = |change: Uuid, expected: u16| {
        let mut args = args.clone();
        args["changeId"] = json!(change);
        async move { cli.tool("commit_change", args, expected).await }
    };
    let first = prepare().await?;
    ensure!(
        prepare().await? == first,
        "a repeated preview is one preview"
    );
    // The person links the client once more. What they reviewed is gone.
    link(portal, cli, conn, request).await?;
    let refused = commit(first, 409).await?;
    ensure!(refused["error"]["code"] == "prepare_change_again");
    let second = prepare().await?;
    ensure!(second != first);
    commit(first, 409).await?;
    // The provider got another release between the preview and the commit.
    sqlx::query(
        "INSERT INTO releases(id,app_id,version,artifact_hash,manifest,business_contract)
        SELECT gen_random_uuid(),app_id,'0.0.1',artifact_hash||'0',manifest,business_contract FROM releases WHERE id=$1",
    )
    .bind(provider.release)
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE business_changes SET release_id=(SELECT id FROM releases WHERE version='0.0.1') WHERE id=$1",
    )
    .bind(second)
    .execute(pool)
    .await?;
    let refused = commit(second, 409).await?;
    ensure!(refused["error"]["code"] == "prepare_change_again");
    let third = prepare().await?;
    ensure!(third != second);
    // The same request ID never stands for a different change.
    let mut other = args.clone();
    other["input"]["values"]["quantity"] = json!(3);
    let refused = cli.tool("prepare_change", other, 409).await?;
    ensure!(refused["error"]["code"] == "request_id_reused");
    let done = commit(third, 200).await?;
    ensure!(done["revision"] == 2 && done["replayed"] == false);
    let status = cli.tool("get_operation_status", args, 200).await?;
    ensure!(status["status"] == "succeeded" && status["revision"] == 2);
    Ok(())
}

async fn cancelled(pool: &PgPool) -> Result<()> {
    let options = pool.connect_options().as_ref().clone();
    let one = crate::database_pool().max_connections(1);
    let one = one.connect_with(options).await?;
    pool.execute("CREATE TABLE public.saved_work(n bigint)")
        .await?;
    for n in 1..=3 {
        let mut conn = one.acquire().await?;
        let mut begin = conn.begin();
        // BEGIN is on its way when the request goes away.
        let _ = futures_util::poll!(&mut begin);
        drop(begin);
        drop(conn);
        one.execute("INSERT INTO public.saved_work VALUES(1)")
            .await?;
        let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM public.saved_work")
            .fetch_one(pool)
            .await?;
        ensure!(seen == n, "an acknowledged write was not committed");
    }
    // Every other connection stays in the pool.
    let backend = "SELECT pg_backend_pid()";
    let kept: i32 = sqlx::query_scalar(backend).fetch_one(&one).await?;
    for _ in 0..5 {
        let mut tx = one.begin().await?;
        let own: i32 = sqlx::query_scalar(backend).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        ensure!(own == kept, "a healthy connection was closed");
    }
    Ok(())
}

async fn deliveries(
    pool: &PgPool,
    core: &str,
    console: &Browser,
    contract: &Value,
    parts: &Resource,
    provider: &mut App,
) -> Result<()> {
    const EVENTS: i64 = 700;
    let mut imported = contract.clone();
    imported["model"]["imports"] = json!({"supply":{"provider":provider.instance,"resource":"parts",
        "contractHash":bc::fingerprint(parts),"operations":["get"]}});
    let mut healthy = app(pool, core, "planning", "dev", &imported).await?;
    let mut stopped = app(pool, core, "billing", "dev", &imported).await?;
    let mut silent = app(pool, core, "archive", "dev", &imported).await?;
    provider.db.execute("DELETE FROM app.miy_outbox").await?;
    let watched = Uuid::new_v4();
    let mut request = approval(provider, parts, "parts", json!(["get"]), json!(["name"]));
    request["channel"] = json!("app");
    request["events"] = json!(true);
    let subscribe = async |app: &App, records: Value| {
        let mut grant = request.clone();
        grant["client"] = json!(app.instance);
        grant["recordIds"] = records;
        approve(console, &grant).await
    };
    let [first, second, third] = [
        subscribe(&healthy, json!([])).await?,
        subscribe(&stopped, json!([])).await?,
        subscribe(&silent, json!([])).await?,
    ];
    let connected = |app: &App, status: &'static str| {
        sqlx::query("UPDATE installations SET runtime_status=$2 WHERE id=$1")
            .bind(app.installation)
            .bind(status)
            .execute(pool)
    };
    connected(&stopped, "stopped").await?;
    // This one accepts connections and never answers.
    let hanging = TcpListener::bind("127.0.0.1:0").await?;
    sqlx::query("UPDATE installations SET runtime_port=$2 WHERE id=$1")
        .bind(silent.installation)
        .bind(hanging.local_addr()?.port() as i32)
        .execute(pool)
        .await?;
    let order: Vec<Uuid> = sqlx::query_scalar(
        "WITH sent AS (INSERT INTO app.miy_outbox(resource,id,revision,action,occurred_at)
            SELECT 'parts',CASE WHEN n=5 THEN $2 ELSE gen_random_uuid() END,1,'create',
                clock_timestamp()+n*interval '1 microsecond' FROM generate_series(1,$1) n
            RETURNING event_id,occurred_at) SELECT event_id FROM sent ORDER BY occurred_at,event_id",
    )
    .bind(EVENTS)
    .bind(watched)
    .fetch_all(&mut provider.db)
    .await?;
    let received = async |app: &mut App| {
        sqlx::query_scalar::<_, Uuid>("SELECT event_id FROM app.miy_inbox ORDER BY received_at")
            .fetch_all(&mut app.db)
            .await
    };
    // Rounds of the worker, without any of the waiting between them.
    let mut rounds = 0;
    while received(&mut healthy).await?.len() < order.len() {
        rounds += 1;
        ensure!(rounds <= 20, "a stopped consumer holds back the others");
        crate::business::tick_events(pool).await?;
    }
    ensure!(received(&mut healthy).await? == order);
    ensure!(received(&mut stopped).await?.is_empty() && received(&mut silent).await?.is_empty());
    let queue = async |connection: Uuid| {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT count(*),count(retry_at) FROM business_delivery WHERE connection_id=$1",
        )
        .bind(connection)
        .fetch_one(pool)
        .await
    };
    ensure!(queue(first).await? == (0, 0));
    // The others keep their place and try again with their oldest event only.
    ensure!(queue(second).await? == (EVENTS, 1) && queue(third).await? == (EVENTS, 1));
    let left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM app.miy_outbox WHERE delivered_at IS NULL")
            .fetch_one(&mut provider.db)
            .await?;
    ensure!(left == 0, "the producer still keeps {left} events");
    let view = console
        .request(Method::GET, "/business-admin")
        .send()
        .await?;
    let view = view.error_for_status()?.json::<Value>().await?;
    for (connection, delayed) in [(first, 0), (second, EVENTS), (third, EVENTS)] {
        let shown = view["connections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == connection.to_string())
            .context("connection")?;
        ensure!(shown["delayedEvents"] == delayed);
        ensure!(shown["nextAttemptAt"].is_null() == (delayed == 0));
    }

    // Nothing is lost for the stopped app, and nothing arrives twice.
    connected(&stopped, "running").await?;
    let retry = |after: &'static str| {
        sqlx::query("UPDATE business_delivery SET retry_at=now()+$2::text::interval WHERE connection_id=$1 AND retry_at IS NOT NULL")
            .bind(second).bind(after).execute(pool)
    };
    retry("1 minute").await?;
    crate::business::tick_events(pool).await?;
    ensure!(
        received(&mut stopped).await?.is_empty(),
        "retried before its time"
    );
    retry("0").await?;
    // Disabling the producer also suspends its already collected events.
    // The recipient is running and its retry is due. Resume in the same order.
    sqlx::query(
        "INSERT INTO app_controls(app_id,disabled)
        SELECT app_id,true FROM installations WHERE id=$1",
    )
    .bind(provider.installation)
    .execute(pool)
    .await?;
    crate::business::tick_events(pool).await?;
    ensure!(
        received(&mut stopped).await?.is_empty() && queue(second).await? == (EVENTS, 1),
        "delivered queued events from a disabled producer"
    );
    sqlx::query(
        "DELETE FROM app_controls WHERE app_id=(SELECT app_id FROM installations WHERE id=$1)",
    )
    .bind(provider.installation)
    .execute(pool)
    .await?;
    // The producer missed one acknowledgement.
    sqlx::query("UPDATE app.miy_outbox SET delivered_at=NULL WHERE event_id=$1")
        .bind(order[0])
        .execute(&mut provider.db)
        .await?;
    for _ in 0..20 {
        crate::business::tick_events(pool).await?;
        if received(&mut stopped).await?.len() == order.len() {
            break;
        }
    }
    ensure!(received(&mut stopped).await? == order && received(&mut healthy).await? == order);
    ensure!(queue(first).await?.0 == 0 && queue(second).await?.0 == 0);

    // Ending a subscription ends its queue. A later one starts from there.
    let url = format!("/business-admin/connections/{third}");
    status(&console.request(Method::DELETE, &url).send().await?, 204)?;
    crate::business::prune_events(pool).await?;
    ensure!(queue(third).await?.0 == 0);
    sqlx::query("UPDATE installations SET runtime_port=(SELECT runtime_port FROM installations WHERE id=$2) WHERE id=$1")
        .bind(silent.installation).bind(healthy.installation).execute(pool).await?;
    let fourth = subscribe(&silent, json!([watched])).await?;
    let own: Uuid = sqlx::query_scalar(
        "WITH sent AS (INSERT INTO app.miy_outbox(resource,id,revision,action)
            VALUES('parts',$1,2,'update'),('parts',gen_random_uuid(),1,'create'),('requests',$1,2,'update')
            RETURNING event_id,resource,id) SELECT event_id FROM sent WHERE resource='parts' AND id=$1",
    )
    .bind(watched)
    .fetch_one(&mut provider.db)
    .await?;
    sqlx::query("UPDATE app.miy_outbox SET delivered_at=NULL WHERE event_id=ANY($1)")
        .bind(&order[..10])
        .execute(&mut provider.db)
        .await?;
    sqlx::query("UPDATE installations SET runtime_status='stopped' WHERE id=$1")
        .bind(silent.installation)
        .execute(pool)
        .await?;
    crate::business::tick_events(pool).await?;
    let waiting: Vec<Uuid> =
        sqlx::query_scalar("SELECT event_id FROM business_delivery WHERE connection_id=$1")
            .bind(fourth)
            .fetch_all(pool)
            .await?;
    ensure!(
        waiting == [own],
        "a restricted subscription got other events"
    );
    Ok(())
}
