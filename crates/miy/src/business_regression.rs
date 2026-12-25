//! Only scripts/test-business.py may start this test. It uses generated
//! app binaries, separate disposable databases and real HTTP middleware.
use super::*;
use crate::{
    app_frames_regression::open_from_launch,
    business_contract::{self as bc, model::Resource},
};
use anyhow::Context;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::process::Child;

#[path = "../../../templates/rust-react/sdk/rust/src/business/inbox.rs"]
mod inbox;

struct App {
    instance: Uuid,
    installation: Uuid,
    release: Uuid,
    db: PgConnection,
    _child: Child,
}
async fn app(pool: &PgPool, origin: &str, key: &str, env: &str, contract: &Value) -> Result<App> {
    let instance: Uuid = sqlx::query_scalar(
        "INSERT INTO apps(id,name,owner_subject) VALUES($1,$1,'owner')
        ON CONFLICT(id) DO UPDATE SET name=excluded.name RETURNING app_instance_id",
    )
    .bind(key)
    .fetch_one(pool)
    .await?;
    let release = Uuid::new_v4();
    let installation = Uuid::new_v4();
    let version = format!("1.0.{}", if env == "dev" { 1 } else { 2 });
    let manifest = json!({"contractVersion":"miy.app/v1alpha1","id":key,"name":key,"version":version,
       "runtime":{"profile":"rust-web-v1"},"ui":{"delivery":"module","moduleEntry":"viewer.js","moduleExport":"./AppRoot","contractVersion":"miy.ui/v1alpha1"},
       "resources":{"database":"postgresql"},"migrations":{"directory":"migrations"},"requestedPermissions":if key=="inventory"{json!(["platform:files:read","platform:files:write"])}else{json!([])}});
    sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest,business_contract) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(release).bind(key).bind(&version).bind(hash(release.to_string())).bind(manifest).bind(contract).execute(pool).await?;
    let db = format!("app_{}", installation.simple());
    let role = format!("runtime_{}", installation.simple());
    let password = random();
    pool.execute(format!("CREATE DATABASE {db}").as_str())
        .await?;
    pool.execute(format!("CREATE ROLE {role} LOGIN PASSWORD '{password}'").as_str())
        .await?;
    let mut appdb =
        PgConnection::connect_with(&pool.connect_options().as_ref().clone().database(&db)).await?;
    appdb.execute("CREATE SCHEMA app").await?;
    appdb.execute(bc::generate::MIGRATION).await?;
    appdb.execute(format!("GRANT USAGE ON SCHEMA app TO {role}; GRANT SELECT,INSERT,UPDATE,DELETE ON ALL TABLES IN SCHEMA app TO {role}").as_str()).await?;
    let gateway = random();
    let port = TcpListener::bind("127.0.0.1:0").await?.local_addr()?.port();
    let pgport = std::env::var("MIY_BUSINESS_TEST_PORT")?;
    let child = tokio::process::Command::new(
        std::env::var_os("MIY_BUSINESS_PROVIDER").context("fixture binary")?,
    )
    .env_clear()
    .env(
        "DATABASE_URL",
        format!("postgres://{role}:{password}@127.0.0.1:{pgport}/{db}"),
    )
    .env("MIY_CORE_ORIGIN", origin)
    .env("MIY_CORE_ALLOW_HTTP", "1")
    .env("MIY_GATEWAY_SECRET", &gateway)
    .env("MIY_INSTALLATION_ID", installation.to_string())
    .env("MIY_RELEASE_ID", release.to_string())
    .env("MIY_BIND_ADDR", format!("127.0.0.1:{port}"))
    .env("TOKIO_WORKER_THREADS", "2")
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .kill_on_drop(true)
    .spawn()?;
    let client = Client::new();
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if client
                .get(format!("http://127.0.0.1:{port}/health"))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .context("app failed to start")?;
    sqlx::query("INSERT INTO installations(id,app_id,environment,release_id,db_status,runtime_status,desired_state,runtime_port,runtime_secret)
        VALUES($1,$2,$3,$4,'ready','running','running',$5,$6)")
        .bind(installation).bind(key).bind(env).bind(release).bind(port as i32).bind(encrypt(&gateway)?).execute(pool).await?;
    for user in ["member", "peer"] {
        sqlx::query(
            "INSERT INTO grants(user_id,app_id,environment,permission) VALUES($1,$2,$3,'use')",
        )
        .bind(user)
        .bind(key)
        .bind(env)
        .execute(pool)
        .await?;
    }
    Ok(App {
        instance,
        installation,
        release,
        db: appdb,
        _child: child,
    })
}

struct Cli {
    key: String,
    session: Uuid,
    origin: String,
    grant: Value,
    client_id: Uuid,
}
impl Cli {
    async fn new(pool: &PgPool, user: &str, origin: &str) -> Result<Self> {
        let session = Uuid::new_v4();
        let mut conn = pool.acquire().await?;
        let (expiry, client_id) = sqlx::query_as(
            "INSERT INTO cli_sessions(id,user_id,client_id,client_name)
            VALUES($1,$2,gen_random_uuid(),'Private terminal') RETURNING expires_at,client_id",
        )
        .bind(session)
        .bind(user)
        .fetch_one(&mut *conn)
        .await?;
        let value = crate::auth_sessions::issue(&mut conn, session, user, expiry)
            .await
            .map_err(|e| anyhow::anyhow!(e.code))?;
        Ok(Self {
            key: value["accessToken"].as_str().unwrap().into(),
            session,
            origin: origin.into(),
            grant: value,
            client_id,
        })
    }
    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        Client::new()
            .request(method, format!("{}{path}", self.origin))
            .bearer_auth(&self.key)
    }
    async fn tool(&self, name: &str, input: Value, expected: u16) -> Result<Value> {
        let r = self
            .request(Method::POST, &format!("/api/v1/business/{name}"))
            .json(&input)
            .send()
            .await?;
        let http = r.status().as_u16();
        let v = r.json::<Value>().await.unwrap_or_default();
        ensure!(
            http == expected,
            "tool {name} wanted {expected} got {http}, code {}",
            v["error"]["code"]
        );
        Ok(v)
    }
    async fn change(&self, conn: Uuid, operation: &str, input: Value) -> Result<Value> {
        let mut args = json!({"connectionId":conn,"operation":operation,"input":input});
        let plan = self.tool("prepare_change", args.clone(), 200).await?;
        ensure!(plan["status"] == "prepared");
        args["changeId"] = plan["changeId"].clone();
        self.tool("commit_change", args, 200).await
    }
}
fn approval(app: &App, r: &Resource, key: &str, operations: Value, fields: Value) -> Value {
    json!({"installationId":app.installation,"releaseId":app.release,"resource":key,
        "contractHash":bc::fingerprint(r),"channel":"local","client":"miy-cli","label":"Example",
        "operations":operations,"fields":fields})
}
fn download_path(url: &url::Url) -> Result<String> {
    ensure!(url.path() == "/business/download" && url.query().is_none());
    let ticket: Uuid = url.fragment().context("browser ticket")?.parse()?;
    Ok(format!("/me/business/downloads/{ticket}"))
}
fn uuid(v: &Value) -> Result<Uuid> {
    Ok(v.as_str().context("expected identifier")?.parse()?)
}
async fn approve(admin: &Browser, approval: &Value) -> Result<Uuid> {
    uuid(
        &admin
            .post("/business-admin/connections", approval.clone(), 200)
            .await?["connectionId"],
    )
}
async fn link(portal: &Browser, cli: &Cli, connection: Uuid, req: &Value) -> Result<Uuid> {
    uuid(
        &portal
            .post(
                "/me/business",
                json!({"connectionId":connection,"sessionId":cli.session,
        "fields":req["fields"],"operations":req["operations"]}),
                200,
            )
            .await?["id"],
    )
}

#[tokio::test]
#[ignore = "requires scripts/test-business.py"]
async fn capabilities() -> Result<()> {
    let pool = disposable().await?;
    crate::component_registry::seed(&pool).await?;
    let root = tempfile::tempdir()?;
    let s = fixture(pool.clone(), root.path()).await?;
    capabilities_inner(s, pool).await
}
async fn disposable() -> Result<PgPool> {
    let opts = PgConnectOptions::new()
        .host("127.0.0.1")
        .port(std::env::var("MIY_BUSINESS_TEST_PORT")?.parse()?)
        .username("postgres")
        .database("miy_business_test")
        .password(&std::env::var("POSTGRES_PASSWORD")?);
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(24)
        .connect_with(opts)
        .await?;
    let empty: bool = sqlx::query_scalar(
        "SELECT current_database()='miy_business_test' AND to_regclass('public.users') IS NULL",
    )
    .fetch_one(&pool)
    .await?;
    ensure!(empty, "fresh disposable PG required");
    sqlx::migrate!("../../migrations/core").run(&pool).await?;
    Ok(pool)
}

#[tokio::test]
#[ignore = "requires scripts/test-business.py --permissions"]
async fn installation_permissions() -> Result<()> {
    let pool = disposable().await?;
    let root = tempfile::tempdir()?;
    let mut s = fixture(pool, root.path()).await?;
    let portal = TcpListener::bind("127.0.0.1:0").await?;
    let console = TcpListener::bind("127.0.0.1:0").await?;
    let dev = TcpListener::bind("127.0.0.1:0").await?;
    let (admin, _) = crate::accounts_regression::fixture();
    let identity = listen(admin).await?;
    // This is the sole selected test in a dedicated test process.
    unsafe {
        std::env::set_var("MIY_IDENTITY_ADMIN_URL", &identity);
        std::env::set_var("MIY_ACCOUNTS_SECRET", crate::accounts_regression::SECRET);
    }
    let auth = Arc::get_mut(&mut s.auth).unwrap();
    auth.origin = format!("http://{}", portal.local_addr()?);
    auth.development_login = true;
    auth.development_origin = auth.origin.clone();
    auth.console_origin = format!("http://{}", console.local_addr()?);
    auth.dev_portal_origin = format!("http://{}", dev.local_addr()?);
    auth.frames = crate::app_frames::Config::parse(
        "http://127.0.0.1:{port}",
        Some("47100-47399"),
        true,
        "http",
        &[&auth.origin, &auth.dev_portal_origin, &auth.console_origin],
    )?;
    auth.frames.runtime_dir = Some(root.path().to_owned());
    std::fs::write(
        root.path().join("index.html"),
        "<html><head></head><body>Temporary frame</body></html>",
    )?;
    let router = crate::http::router_for(s.clone(), BrowserPurpose::Portal);
    tokio::spawn(async move {
        let _ = axum::serve(portal, router).await;
    });
    let router = crate::http::router_for(s.clone(), BrowserPurpose::DevPortal);
    tokio::spawn(async move {
        let _ = axum::serve(dev, router).await;
    });
    let router = crate::http::router_for(s.clone(), BrowserPurpose::Console);
    tokio::spawn(async move {
        let _ = axum::serve(console, router).await;
    });
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(15))
        .build()?;
    let frames = listen(crate::app_frames::router(s.clone())).await?;
    let passed = crate::permissions_regression::run(
        &s,
        &client,
        &s.auth.origin,
        &s.auth.dev_portal_origin,
        &frames,
    )
    .await?;
    println!(
        "PASS {} installation, account, permissions, storage, group and runtime authorization checks",
        passed.len()
    );
    ensure!(passed.len() == 28);
    let frames = crate::app_frames_regression::run(
        &s,
        &client,
        &s.auth.origin,
        &s.auth.dev_portal_origin,
        &frames,
    )
    .await?;
    ensure!(frames.len() == 19);
    println!(
        "PASS {} frame origin, identity and release checks",
        frames.len()
    );
    Ok(())
}

async fn capabilities_inner(s: State, pool: PgPool) -> Result<()> {
    use BrowserPurpose::*;
    pool.execute("INSERT INTO users(id,name,admin) VALUES('chief','Administrator',true),('owner','Owner',false),
        ('member','Member',false),('peer','Peer',false),('outsider','Outsider',false)").await?;
    let dir = std::env::var("MIY_BUSINESS_FIXTURE")?;
    let path = Path::new(&dir);
    bc::verify(path, true)?;
    crate::bundle::migrations(&path.join("migrations"))?;
    let contract = bc::compile(path)?;
    let parts: Resource = serde_json::from_value(contract["model"]["resources"]["parts"].clone())?;
    let requests: Resource =
        serde_json::from_value(contract["model"]["resources"]["requests"].clone())?;
    ensure!(
        contract["operations"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|op| op["managed"] == true)
            .count()
            == 16
    );
    let core = listen(crate::http::router_for(s.clone(), Portal)).await?;
    let mut provider = app(&pool, &core, "inventory", "dev", &contract).await?;
    let mut production = app(&pool, &core, "inventory", "prod", &contract).await?;
    let mut imported = contract.clone();
    imported["model"]["imports"] = json!({"supply":{"provider":provider.instance,"resource":"parts",
        "contractHash":bc::fingerprint(&parts),"operations":["get","search","update","attach","download","files"]}});
    let mut consumer = app(&pool, &core, "planning", "dev", &imported).await?;
    let console = Browser::new(&s, "chief", Console, None).await?;
    let portal = Browser::new(&s, "member", Portal, None).await?;
    let peer = Browser::new(&s, "peer", Portal, None).await?;
    let dev = Browser::new(&s, "member", DevPortal, None).await?;
    let cli = Cli::new(&pool, "member", &portal.url).await?;
    let other = Cli::new(&pool, "peer", &portal.url).await?;
    // A generic CLI token can test a custom endpoint, but must never
    // turn the app's own managed routes into a bypass around a personal link.
    for route in ["resources/parts/search", "_miy/business"] {
        let r = cli
            .request(
                Method::POST,
                &format!(
                    "/api/v1/installations/{}/api/{route}",
                    provider.installation
                ),
            )
            .header("x-miy-release", provider.release.to_string())
            .json(&json!({}))
            .send()
            .await?;
        status(&r, 403)?;
    }
    let read = json!(["get", "search", "history", "files"]);
    let fields = json!(["name", "quantity", "status"]);
    let req = approval(
        &provider,
        &parts,
        "parts",
        json!(parts.operations()),
        fields.clone(),
    );
    let personal = approval(
        &provider,
        &requests,
        "requests",
        json!(requests.operations()),
        json!(["subject", "part"]),
    );
    let mut wrong = req.clone();
    wrong["fields"] = json!(["private_note"]);
    console
        .post("/business-admin/connections", wrong.clone(), 400)
        .await?;
    wrong["fields"] = json!(["internal_note"]);
    console
        .post("/business-admin/connections", wrong, 400)
        .await?;
    portal
        .post("/business-admin/connections", req.clone(), 403)
        .await?;
    let conn = approve(&console, &req).await?;
    let owner_only = approve(&console, &personal).await?;
    ensure!(cli.tool("search_capabilities", json!({}), 200).await?["total"] == 0);
    let capability = link(&portal, &cli, conn, &req).await?;
    let listed = rpc(&cli, "tools/list", json!({})).await?;
    ensure!(listed["tools"].as_array().is_some_and(|t| t.len() == 10));
    let available = rpc(
        &cli,
        "tools/call",
        json!({"name":"search_capabilities","arguments":{}}),
    )
    .await?;
    ensure!(available["structuredContent"]["total"] == 1);
    let unlinked = Cli::new(&pool, "member", &portal.url).await?;
    ensure!(unlinked.tool("search_capabilities", json!({}), 200).await?["total"] == 0);
    let inventory = console
        .request(Method::GET, "/business-admin")
        .send()
        .await?;
    status(&inventory, 200)?;
    let overview = inventory.json::<Value>().await?;
    ensure!(overview["connections"].as_array().unwrap().len() == 2);
    let inventory_path = |release: Uuid| {
        format!(
            "/business-admin/installations/{}/releases/{release}/operations",
            provider.installation
        )
    };
    status(
        &portal
            .request(Method::GET, &inventory_path(provider.release))
            .send()
            .await?,
        403,
    )?;
    status(
        &console
            .request(Method::GET, &inventory_path(production.release))
            .send()
            .await?,
        409,
    )?;
    let ops = console
        .request(Method::GET, &inventory_path(provider.release))
        .send()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await?;
    ensure!(
        ops["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["managed"] == true)
            .count()
            == 16
            && !ops.to_string().contains("private_note")
    );
    let personal_view = portal.request(Method::GET, "/me/business").send().await?;
    status(&personal_view, 200)?;
    ensure!(
        personal_view.json::<Value>().await?["links"]
            .as_array()
            .unwrap()
            .len()
            == 1
    );
    link(&peer, &other, conn, &req).await?;
    link(&portal, &cli, owner_only, &personal).await?;
    link(&peer, &other, owner_only, &personal).await?;
    ensure!(
        cli.tool("search_capabilities", json!({"query":"부품"}), 200)
            .await?["total"]
            == 1
    );
    let spec = cli
        .tool(
            "describe_operation",
            json!({"connectionId":conn,"operation":"create"}),
            200,
        )
        .await?;
    ensure!(
        spec["fields"].get("private_note").is_none()
            && spec["fields"].get("internal_note").is_none()
    );
    let values = json!({"name":"Sample","quantity":2});
    let input = json!({"requestId":Uuid::new_v4(),"values":values});
    let created = cli.change(conn, "create", input.clone()).await?;
    let record = uuid(&created["id"])?;
    let result = cli
        .tool(
            "get_operation_status",
            json!({"connectionId":conn,"operation":"create","input":input}),
            200,
        )
        .await?;
    ensure!(result["replayed"] == true && result["id"] == created["id"]);
    let r = cli
        .tool(
            "search_records",
            json!({"connectionId":conn,"input":{"query":"sample","sort":"quantity","limit":1}}),
            200,
        )
        .await?;
    ensure!(r["items"][0]["id"] == created["id"] && r["items"][0]["data"]["status"] == "draft");
    let found = cli
        .change(
            owner_only,
            "create",
            json!({"requestId":Uuid::new_v4(),"values":{"subject":"only member","part":record}}),
        )
        .await?;
    let blocked = cli
        .tool(
            "prepare_change",
            json!({"connectionId":conn,"operation":"delete","input":{
        "id":record,"revision":1,"requestId":Uuid::new_v4()}}),
            409,
        )
        .await?;
    ensure!(blocked["error"]["code"] == "record_in_use");
    let args = json!({"connectionId":owner_only,"input":{"id":found["id"]}});
    cli.tool("get_record", args.clone(), 200).await?;
    other.tool("get_record", args, 404).await?;
    ensure!(
        other
            .tool(
                "search_records",
                json!({"connectionId":owner_only,"input":{}}),
                200
            )
            .await?["items"]
            == json!([])
    );
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM app.miy_records")
        .fetch_one(&mut production.db)
        .await?;
    ensure!(total == 0);
    {
        use tokio::io::AsyncWriteExt;
        let mut child = tokio::process::Command::new("python3")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../scripts/test-business-cli.py"
            ))
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let input = json!({"origin":cli.origin,"clientId":cli.client_id,"grant":cli.grant,"provider":provider.instance,"other":consumer.instance,"connection":conn,"record":record});
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&serde_json::to_vec(&input)?)
            .await?;
        ensure!(child.wait().await?.success(), "CLI regression failed");
    }
    let approval_input = json!({"id":record,"revision":1,"requestId":Uuid::new_v4()});
    cli.tool(
        "prepare_change",
        json!({"connectionId":conn,"operation":"publish","input":approval_input}),
        403,
    )
    .await?;
    ensure!(other.change(conn, "publish", approval_input).await?["revision"] == 2);
    let frames = listen(crate::app_frames::router(s.clone())).await?;
    let client = Client::new();
    let launch = dev
        .post(
            "/app-frames",
            json!({"installationId":consumer.installation}),
            200,
        )
        .await?;
    let frame = open_from_launch(&client, &frames, &dev.origin, &launch).await?;
    let url = "/_miy/connections/supply/api/business/get";
    let get = || {
        frame
            .request(Method::POST, url)
            .json(&json!({"id":record}))
            .send()
    };
    status(&get().await?, 403)?;
    let mut workspace = approval(&provider, &parts, "parts", read, json!(["name"]));
    workspace["channel"] = json!("workspace");
    workspace["client"] = json!("*");
    approve(&console, &workspace).await?;
    let res = get().await?;
    status(&res, 200)?;
    ensure!(res.json::<Value>().await?["data"] == json!({"name":"Sample"}));
    status(
        &frame
            .request(Method::GET, "/_miy/connections/supply/api/private")
            .send()
            .await?,
        410,
    )?;
    let mut grant = approval(
        &provider,
        &parts,
        "parts",
        json!(["get", "update", "attach", "download", "files"]),
        fields,
    );
    grant["channel"] = json!("app");
    grant["client"] = json!(consumer.instance);
    grant["events"] = json!(true);
    let update =
        json!({"id":record,"requestId":Uuid::new_v4(),"revision":2,"values":{"quantity":3}});
    let change = || {
        frame
            .request(Method::POST, "/_miy/connections/supply/api/business/update")
            .json(&update)
            .send()
    };
    status(&change().await?, 403)?;
    // A prior backlog larger than a pull batch cannot delay fresh alerts.
    provider.db.execute("INSERT INTO app.miy_outbox(resource,id,revision,action,occurred_at)
          SELECT 'parts',gen_random_uuid(),1,'create',now()-interval '3 days' FROM generate_series(1,101)").await?;
    let consumer_id = approve(&console, &grant).await?;
    status(&change().await?, 200)?;
    ensure!(change().await?.json::<Value>().await?["replayed"] == true);
    // A stopped consumer must leave the event pending. Record backoff,
    // make the retry due and simulate the provider losing its final ack.
    sqlx::query("UPDATE installations SET runtime_status='stopped' WHERE id=$1")
        .bind(consumer.installation)
        .execute(&pool)
        .await?;
    crate::business::tick_events(&pool).await?;
    let (event, attempts, due): (Uuid, i32, bool) = sqlx::query_as(
        "SELECT event_id,attempts,retry_at>now() FROM business_delivery
        WHERE connection_id=$1 AND delivered_at IS NULL",
    )
    .bind(consumer_id)
    .fetch_one(&pool)
    .await?;
    ensure!(attempts == 1 && due);
    let admin = console
        .request(Method::GET, "/business-admin")
        .send()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await?;
    ensure!(
        admin["connections"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == consumer_id.to_string()
                && c["delayedEvents"] == 1
                && c["nextAttemptAt"].is_string())
    );
    crate::business::prune_events(&pool).await?;
    ensure!(
        sqlx::query_scalar::<_, bool>(
            "SELECT NOT EXISTS(SELECT FROM app.miy_outbox WHERE occurred_at<now()-interval '1 day')
            AND EXISTS(SELECT FROM app.miy_outbox WHERE event_id=$1 AND delivered_at IS NULL)"
        )
        .bind(event)
        .fetch_one(&mut provider.db)
        .await?
    );
    sqlx::query("UPDATE installations SET runtime_status='running' WHERE id=$1")
        .bind(consumer.installation)
        .execute(&pool)
        .await?;
    crate::business::tick_events(&pool).await?;
    ensure!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM app.miy_inbox")
            .fetch_one(&mut consumer.db)
            .await?
            == 0
    );
    sqlx::query("UPDATE business_delivery SET retry_at=now() WHERE event_id=$1")
        .bind(event)
        .execute(&pool)
        .await?;
    crate::business::tick_events(&pool).await?;
    sqlx::query("UPDATE app.miy_outbox SET delivered_at=NULL WHERE event_id=$1")
        .bind(event)
        .execute(&mut provider.db)
        .await?;
    crate::business::tick_events(&pool).await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM app.miy_inbox")
        .fetch_one(&mut consumer.db)
        .await?;
    ensure!(count == 1, "inbox count {count}");
    {
        use sqlx::Connection;
        let mut tx = consumer.db.begin().await?;
        let note = inbox::take(&mut tx)
            .await?
            .context("expected pending notification")?;
        ensure!(note.origin == provider.instance && note.subscription == consumer_id);
        ensure!(
            note.change.event_id == event
                && note.change.record_id == record
                && note.change.resource == "parts"
                && note.change.revision == 3
                && note.change.action == "update"
                && note.change.time <= chrono::Utc::now()
        );
        ensure!(inbox::take(&mut tx).await?.is_none());
        tx.rollback().await?;
        let mut tx = consumer.db.begin().await?;
        ensure!(inbox::take(&mut tx).await?.is_some());
        tx.commit().await?;
        let mut tx = consumer.db.begin().await?;
        ensure!(inbox::take(&mut tx).await?.is_none());
        tx.commit().await?;
    }
    println!(
        "PASS event backlog, bounded cleanup, retry status, replay and transactional SDK inbox"
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM app.miy_history WHERE id=$1")
        .bind(record)
        .fetch_one(&mut provider.db)
        .await?;
    ensure!(count == 3);
    let download = transfers(&cli, &other, &dev, conn, record).await?;
    let invalid =
        json!({"id":record,"revision":2,"requestId":Uuid::new_v4(),"values":{"quantity":0}});
    cli.tool(
        "prepare_change",
        json!({"connectionId":conn,"operation":"update","input":invalid}),
        412,
    )
    .await?;
    let request =
        json!({"id":record,"revision":5,"requestId":Uuid::new_v4(),"values":{"quantity":4}});
    let mut args = json!({"connectionId":conn,"operation":"update","input":request});
    let prepared = cli.tool("prepare_change", args.clone(), 200).await?;
    args["changeId"] = prepared["changeId"].clone();
    let mut changed = args.clone();
    changed["input"]["values"]["quantity"] = json!(5000);
    cli.tool("commit_change", changed, 409).await?;
    other.tool("commit_change", args.clone(), 409).await?;
    let provider_launch = dev
        .post(
            "/app-frames",
            json!({"installationId":provider.installation}),
            200,
        )
        .await?;
    let own = open_from_launch(&client, &frames, &dev.origin, &provider_launch).await?;
    let app_link = frame_files(&pool, &provider, &dev, &frame, &own).await?;
    let revoke = format!("/business-admin/connections/{consumer_id}");
    status(&console.request(Method::DELETE, &revoke).send().await?, 204)?;
    status(&change().await?, 403)?;
    status(&dev.request(Method::GET, &app_link).send().await?, 403)?;
    status(
        &portal
            .request(Method::DELETE, &format!("/me/business/{capability}"))
            .send()
            .await?,
        204,
    )?;
    cli.tool(
        "get_record",
        json!({"connectionId":conn,"input":{"id":record}}),
        403,
    )
    .await?;
    cli.tool("commit_change", args, 403).await?;
    status(&cli.request(Method::GET, &download).send().await?, 403)?;
    promotions(
        &pool,
        &console,
        &cli,
        &other,
        &consumer,
        &production,
        &parts,
    )
    .await?;
    catalog_scale(&pool, &cli, &other, &console, provider.release, &parts).await?;
    println!(
        "PASS business data, contracts, roles, files, app calls, event replay, isolation and revocation"
    );
    Ok(())
}

async fn rpc(cli: &Cli, method: &str, params: Value) -> Result<Value> {
    let r = cli
        .request(Method::POST, "/mcp/business")
        .header("Host", "portal.example.test")
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-11-25")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))
        .send()
        .await?;
    status(&r, 200)?;
    let reply = r.json::<Value>().await?;
    ensure!(reply.get("error").is_none(), "MCP {method} failed");
    Ok(reply["result"].clone())
}
async fn transfers(
    cli: &Cli,
    peer: &Cli,
    dev: &Browser,
    connection: Uuid,
    record: Uuid,
) -> Result<String> {
    let r = cli
        .request(Method::GET, "/api/v1/business/openapi.json")
        .send()
        .await?;
    status(&r, 200)?;
    let doc = r.json::<Value>().await?;
    ensure!(
        doc["paths"]
            .get(format!("/invoke/{connection}/get"))
            .is_some()
    );
    ensure!(
        doc["paths"]
            .get(format!("/invoke/{connection}/update"))
            .is_none()
    );
    let bytes = b"first revision of the attachment";
    for (n, body) in [bytes.as_slice(), b"second revision"]
        .into_iter()
        .enumerate()
    {
        let request_id = Uuid::new_v4();
        let path =
            format!("/api/v1/business/uploads/{connection}?recordId={record}&name=example.bin");
        let revision = 3 + n;
        let transfer = || {
            cli.request(Method::PUT, &path)
                .header("idempotency-key", request_id.to_string())
                .header("if-match", format!("\"{revision}\""))
                .header("x-content-sha256", hash(body))
        };
        let upload = transfer().body(body).send().await?;
        status(&upload, 200)?;
        let info = upload.json::<Value>().await?;
        ensure!(info["sha256"] == hash(body));
        ensure!(
            transfer().body(body).send().await?.json::<Value>().await?["fileId"] == info["fileId"]
        );
        let input = json!({"id":record,"requestId":Uuid::new_v4(),"revision":revision,"fileId":info["fileId"]});
        peer.tool(
            "prepare_change",
            json!({"connectionId":connection,"operation":"attach","input":input}),
            403,
        )
        .await?;
        let attachment = cli.change(connection, "attach", input).await?;
        ensure!(attachment["fileVersion"] == n + 1);
    }
    let versions = cli
        .tool(
            "list_file_versions",
            json!({"connectionId":connection,"input":{"id":record}}),
            200,
        )
        .await?;
    ensure!(
        versions["items"].as_array().unwrap().len() == 2 && versions["items"][0]["version"] == 2
    );
    let history = cli
        .tool(
            "get_history",
            json!({"connectionId":connection,"input":{"id":record}}),
            200,
        )
        .await?;
    ensure!(history["items"].as_array().unwrap().len() == 5);
    for (tool, key, n) in [
        ("get_history", "revision", 5),
        ("list_file_versions", "version", 2),
    ] {
        let page = cli
            .tool(
                tool,
                json!({"connectionId":connection,"input":{"id":record,"limit":1}}),
                200,
            )
            .await?;
        ensure!(page["items"][0][key] == n && page["nextBefore"] == n);
        let next=cli.tool(tool,json!({"connectionId":connection,"input":{"id":record,"before":page["nextBefore"]}}),200).await?;
        ensure!(next["items"][0][key] == n - 1 && next["nextBefore"].is_null());
    }
    let link = cli
        .tool(
            "get_file_link",
            json!({"connectionId":connection,"input":{"id":record,"version":1}}),
            200,
        )
        .await?;
    let path = link["authenticatedPath"].as_str().unwrap();
    status(&peer.request(Method::GET, path).send().await?, 403)?;
    let bytes_response = cli
        .request(Method::GET, path)
        .header("range", "bytes=0-4")
        .send()
        .await?;
    status(&bytes_response, 206)?;
    ensure!(&bytes_response.bytes().await?[..] == b"first");
    let uri = url::Url::parse(link["url"].as_str().unwrap())?;
    ensure!(uri.origin().ascii_serialization() == dev.origin && uri.query().is_none());
    let path_in_browser = download_path(&uri)?;
    let head = dev.request(Method::HEAD, &path_in_browser).send().await?;
    status(&head, 200)?;
    ensure!(head.headers().contains_key("x-miy-link-ttl"));
    let r = dev.request(Method::GET, &path_in_browser).send().await?;
    status(&r, 200)?;
    ensure!(&r.bytes().await?[..] == bytes);
    Ok(path.into())
}

/// Synthetic build evidence and an actual SDK health endpoint. Only the
/// disposable Core has a queue, and no worker is running against that queue.
async fn promotions(
    pool: &PgPool,
    admin: &Browser,
    dev: &Cli,
    outsider: &Cli,
    consumer: &App,
    provider: &App,
    r: &Resource,
) -> Result<()> {
    let iid = consumer.installation;
    let release = consumer.release;
    let image = format!("sha256:{}", hash(release.to_string()));
    let path = format!("/api/v1/app-instances/{}", consumer.instance);
    let requests = format!("{path}/promotion-requests");
    sqlx::query("INSERT INTO grants(user_id,app_id,environment,permission) VALUES('member','planning','dev','develop')")
        .execute(pool).await?;
    sqlx::query("UPDATE releases SET image_id=$2,source_commit=repeat('a',40) WHERE id=$1")
        .bind(release)
        .bind(&image)
        .execute(pool)
        .await?;
    sqlx::query("UPDATE installations SET runtime_image=$2,health_status='healthy' WHERE id=$1")
        .bind(iid)
        .bind(&image)
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO db_resources(id,installation_id,app_id,environment,database_name,owner_role,migration_role,runtime_role,
        migration_secret,runtime_secret,status,schema_fingerprint)
        VALUES(gen_random_uuid(),$1,'planning','dev','plan_db','plan_owner','plan_migration','plan_runtime',$2,$3,'ready',repeat('a',64))")
        .bind(iid).bind(encrypt(&random())?).bind(encrypt(&random())?).execute(pool).await?;
    sqlx::query("INSERT INTO app_builds(id,app_id,actor,request_id,source_commit,archive_hash,size_bytes,platform,status,step,image_id,version,business_contract)
        SELECT gen_random_uuid(),app_id,'member',gen_random_uuid(),source_commit,repeat('a',64),1,'linux/amd64','succeeded','succeeded',image_id,version,business_contract
        FROM releases WHERE id=$1").bind(release).execute(pool).await?;
    sqlx::query("INSERT INTO runtime_jobs(id,app_id,environment,actor,action,image_id,idempotency_key,input_hash,status,release_id)
        VALUES(gen_random_uuid(),'planning','dev','member','deploy',$1,'test-build','fixture','succeeded',$2)")
        .bind(&image).bind(release).execute(pool).await?;
    let mut body =
        json!({"releaseId":release,"requestId":Uuid::new_v4(),"summary":"Allow inventory edits"});
    let apply = |who: &Cli, b: &Value| who.request(Method::POST, &requests).json(b).send();
    status(&apply(dev, &body).await?, 409)?;
    status(&apply(outsider, &body).await?, 403)?;
    let accept = || {
        dev.request(Method::POST, &format!("{path}/test-acceptance"))
            .json(&json!({
        "releaseId":release,"note":"Tested read and update through a frame","checks":[
            {"scope":"get","result":"passed","actor":"member","evidence":"name projection only"}]}))
            .send()
    };
    status(&accept().await?, 200)?;
    let (a, b) = tokio::try_join!(apply(dev, &body), apply(dev, &body))?;
    status(&a, 200)?;
    status(&b, 200)?;
    let first = a.json::<Value>().await?;
    ensure!(first == b.json::<Value>().await? && first["status"] == "pending");
    let current = uuid(&first["id"])?;
    body["summary"] = json!("modified");
    status(&apply(dev, &body).await?, 409)?;
    body["requestId"] = json!(Uuid::new_v4());
    status(&apply(dev, &body).await?, 409)?;
    let resolve = |id| format!("/apps/planning/promotion-requests/{id}/resolve");
    let denied = dev
        .request(Method::POST, &format!("/api/v1{}", resolve(current)))
        .json(&json!({"decision":"rejected","reason":"No."}))
        .send()
        .await?;
    status(&denied, 403)?;
    let released = dev
        .request(Method::POST, &format!("{path}/runtime"))
        .json(&json!({"environment":"prod","action":"promote",
        "releaseId":release,"confirmed":true,"idempotencyKey":"dev-cannot-deploy"}))
        .send()
        .await?;
    status(&released, 403)?;
    let plan = || {
        admin.post(
            "/apps/planning/runtime/preflight",
            json!({"action":"promote",
        "target":{"appId":"planning","environment":"prod"},"releaseId":release}),
            200,
        )
    };
    let pending = plan().await?;
    ensure!(
        pending["canSubmit"] == false
            && pending["releaseImpact"]["dependencies"][0]["state"] == "approval_required"
    );
    let mut grant = approval(
        provider,
        r,
        "parts",
        json!(["get", "search", "update", "attach", "download", "files"]),
        json!(["name", "quantity"]),
    );
    grant["channel"] = json!("app");
    grant["client"] = json!(consumer.instance);
    let approved = approve(admin, &grant).await?;
    let ready = plan().await?;
    ensure!(
        ready["canSubmit"] == true
            && ready["expectedState"]["review"]["promotionRequestId"] == json!(current),
        "missing review pin or blocked promotion: {}",
        ready["checks"]
    );
    let runtime = |expected: &Value, request: Uuid| {
        admin.post(
            "/apps/planning/runtime",
            json!({"environment":"prod","action":"promote",
        "releaseId":release,"confirmed":true,"idempotencyKey":request,"expectedState":expected}),
            409,
        )
    };
    let key = Uuid::new_v4();
    status(
        &admin
            .request(
                Method::DELETE,
                &format!("/business-admin/connections/{approved}"),
            )
            .send()
            .await?,
        204,
    )?;
    runtime(&ready["expectedState"], key).await?;
    approve(admin, &grant).await?;
    runtime(&ready["expectedState"], key).await?;
    status(&accept().await?, 200)?;
    ensure!(plan().await?["releaseImpact"]["nextAction"] == "resubmit_evidence");
    let rejected = admin
        .post(
            &resolve(current),
            json!({"decision":"rejected","reason":"Retest current release"}),
            200,
        )
        .await?;
    ensure!(rejected["status"] == "rejected" && rejected["nextAction"] == "revise");
    let again = apply(dev, &body).await?.json::<Value>().await?;
    let id = uuid(&again["id"])?;
    let withdraw = dev
        .request(Method::POST, &format!("/api/v1{}", resolve(id)))
        .json(&json!({"decision":"withdrawn"}))
        .send()
        .await?;
    status(&withdraw, 200)?;
    body["requestId"] = json!(Uuid::new_v4());
    let latest = apply(dev, &body).await?.json::<Value>().await?;
    let id = uuid(&latest["id"])?;
    let ready = plan().await?;
    ensure!(ready["canSubmit"] == true && ready["releaseImpact"]["requestId"] == json!(id));
    sqlx::query(
        "INSERT INTO app_admission(app_id,environment,mode) VALUES('planning','prod','all')
        ON CONFLICT(app_id,environment) DO UPDATE SET mode=excluded.mode",
    )
    .execute(pool)
    .await?;
    runtime(&ready["expectedState"], key).await?;
    let submit = json!({"environment":"prod","action":"promote","releaseId":release,"confirmed":true,
        "idempotencyKey":key,"expectedState":plan().await?["expectedState"]});
    let count = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM runtime_jobs WHERE environment='prod'")
            .fetch_one(pool)
    };
    ensure!(count().await? == 0);
    sqlx::query("UPDATE sessions SET verified_at=now()-interval '11 minutes' WHERE csrf=$1")
        .bind(&admin.csrf)
        .execute(pool)
        .await?;
    let denied = admin
        .request(Method::POST, "/apps/planning/runtime")
        .json(&submit)
        .send()
        .await?;
    status(&denied, 403)?;
    ensure!(
        denied.json::<Value>().await?["error"]["code"] == "reauthentication_required"
            && count().await? == 0
    );
    sqlx::query("UPDATE sessions SET verified_at=now() WHERE csrf=$1")
        .bind(&admin.csrf)
        .execute(pool)
        .await?;
    let (x, y) = tokio::try_join!(
        admin.post("/apps/planning/runtime", submit.clone(), 200),
        admin.post("/apps/planning/runtime", submit.clone(), 200)
    )?;
    ensure!(x["id"] == y["id"] && count().await? == 1);
    let info = dev
        .request(Method::GET, &requests)
        .send()
        .await?
        .json::<Value>()
        .await?;
    ensure!(
        info["requests"][0]["status"] == "queued" && info["requests"][0]["decision"] == "approved"
    );
    let mut current = crate::runtime_preflight::snapshot(pool, "planning", "prod")
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    let checked = crate::promotion::review(
        pool,
        "planning",
        &mut current,
        Some(release),
        Some(&image),
        Some(uuid(&x["id"])?),
    )
    .await
    .map_err(|e| anyhow::anyhow!(e.code))?
    .unwrap();
    ensure!(
        checked["blocked"] == false && json!(current) == submit["expectedState"],
        "worker did not reproduce the reviewed snapshot"
    );
    println!(
        "PASS submission, permissions, prod dependency review, drift, rejection, withdrawal, one promotion receipt and worker recheck"
    );
    Ok(())
}

async fn frame_files(
    pool: &PgPool,
    provider: &App,
    dev: &Browser,
    consumer: &crate::app_frames_regression::FrameClient<'_>,
    owner: &crate::app_frames_regression::FrameClient<'_>,
) -> Result<String> {
    let r = owner
        .request(Method::POST, "/_miy/api/resources/parts/create")
        .json(&json!({"requestId":Uuid::new_v4(),"values":{"name":"Attachment test"}}))
        .send()
        .await?;
    status(&r, 200)?;
    let record = uuid(&r.json::<Value>().await?["id"])?;
    let upload = |frame: &crate::app_frames_regression::FrameClient<'_>,
                  target: &str,
                  revision: i64| {
        let body = "example cross application document";
        frame
            .request(
                Method::POST,
                &format!("/_miy/connections/{target}/_upload?recordId={record}&name=manual.txt"),
            )
            .header("if-match", format!("\"{revision}\""))
            .header("x-content-sha256", hash(body))
            .header("idempotency-key", Uuid::new_v4().to_string())
            .body(body)
            .send()
    };
    let own = "self/api/business/parts";
    let other = "supply/api/business";
    let rejected = upload(owner, own, 1).await?;
    ensure!(
        rejected.status() == 403,
        "missing approval must deny own file operation: {}",
        rejected.status()
    );
    let sent = upload(consumer, other, 1).await?;
    status(&sent, 200)?;
    let info = sent.json::<Value>().await?;
    let attach = |file: &Value, revision: i64| json!({"id":record,"revision":revision,"fileId":file["fileId"],"requestId":Uuid::new_v4()});
    let first = consumer
        .request(Method::POST, "/_miy/connections/supply/api/business/attach")
        .json(&attach(&info, 1))
        .send()
        .await?;
    status(&first, 200)?;
    ensure!(first.json::<Value>().await?["fileVersion"] == 1);
    sqlx::query("INSERT INTO installation_permissions(installation_id,release_id,permissions,approved_by,revision)
        VALUES($1,$2,'[\"platform:files:read\",\"platform:files:write\"]','chief',1)")
        .bind(provider.installation).bind(provider.release).execute(pool).await?;
    let sent = upload(owner, own, 2).await?;
    status(&sent, 200)?;
    let info = sent.json::<Value>().await?;
    let body = attach(&info, 2);
    status(
        &consumer
            .request(Method::POST, "/_miy/connections/supply/api/business/attach")
            .json(&body)
            .send()
            .await?,
        403,
    )?;
    let attached = owner
        .request(Method::POST, "/_miy/api/resources/parts/attach")
        .json(&body)
        .send()
        .await?;
    status(&attached, 200)?;
    ensure!(attached.json::<Value>().await?["fileVersion"] == 2);
    let mut links = vec![];
    for (client, path, version) in [
        (owner, "/_miy/api/resources/parts/download", 1),
        (
            consumer,
            "/_miy/connections/supply/api/business/download",
            2,
        ),
    ] {
        let r = client
            .request(Method::POST, path)
            .json(&json!({"id":record,"version":version}))
            .send()
            .await?;
        status(&r, 200)?;
        let link = r.json::<Value>().await?;
        let url = url::Url::parse(link["url"].as_str().context("browser URL")?)?;
        let path = download_path(&url)?;
        let fetch = dev.request(Method::GET, &path).send().await?;
        status(&fetch, 200)?;
        ensure!(fetch.text().await? == "example cross application document");
        links.push(path);
    }
    sqlx::query(
        "UPDATE installation_permissions SET permissions='[]',revision=2 WHERE installation_id=$1",
    )
    .bind(provider.installation)
    .execute(pool)
    .await?;
    status(&dev.request(Method::GET, &links[0]).send().await?, 403)?;
    status(&dev.request(Method::GET, &links[1]).send().await?, 200)?;
    println!(
        "PASS managed frame and owning app attachment, backend continuation, browser redemption and revocation"
    );
    Ok(links.pop().unwrap())
}

/// Same generated provider with a real, disposable Keycloak and Nginx.
/// No live-server test hook. The loopback PG instance must also contain
/// the random marker created through the temporary container's own stdin.
#[tokio::test]
#[ignore = "requires scripts/test-site-brand.py --business"]
async fn oauth_provider() -> Result<()> {
    let folder = std::path::PathBuf::from(std::env::var("MIY_STATE_DIR")?).canonicalize()?;
    ensure!(
        folder
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("miy-branding-"))
    );
    let pgport = std::env::var("MIY_BUSINESS_TEST_PORT")?.parse::<u16>()?;
    let proof = std::env::var("MIY_TEST_MARKER")?.parse::<Uuid>()?;
    let options = sqlx::postgres::PgConnectOptions::new()
        .host("127.0.0.1")
        .port(pgport)
        .username("postgres")
        .password(&std::env::var("MIY_PG_ADMIN_PASSWORD")?)
        .database("miy_core");
    let pool = PgPool::connect_with(options).await?;
    let fresh: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM public.disposable_business_test WHERE marker=$1)
        AND NOT EXISTS(SELECT FROM apps)",
    )
    .bind(proof)
    .fetch_one(&pool)
    .await?;
    ensure!(fresh);
    pool.execute("INSERT INTO users(id,name) VALUES('member','Test member'),('peer','Test peer'),('owner','Test owner')").await?;
    let dir = std::env::var("MIY_BUSINESS_FIXTURE")?;
    let contract = bc::compile(Path::new(&dir))?;
    let origin = std::env::var("MIY_BUSINESS_TEST_ORIGIN")?;
    ensure!(origin.starts_with("http://127.0.0.1:"));
    let live = app(&pool, &origin, "fixture", "dev", &contract).await?;
    pool.execute("INSERT INTO grants(user_id,app_id,environment,permission) SELECT id,'fixture','dev','use' FROM users WHERE admin").await?;
    std::fs::write(folder.join("provider.ready"), live.instance.to_string())?;
    tokio::time::timeout(Duration::from_secs(150), async {
        while !folder.join("provider.stop").exists() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await?;
    drop(live);
    Ok(())
}

async fn catalog_scale(
    pool: &PgPool,
    cli: &Cli,
    other: &Cli,
    admin: &Browser,
    source: Uuid,
    parts: &Resource,
) -> Result<()> {
    // Only metadata is created for these 125 installations. No containers
    // or fake runtime responses for business operations.
    pool.execute("INSERT INTO apps(id,name,owner_subject) SELECT 'scale-'||n,'Shelf '||n,'owner' FROM generate_series(1,125)n").await?;
    sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest,business_contract)
        SELECT gen_random_uuid(),a.id,'1.0.1',md5(a.id)||md5(a.id),jsonb_set(r.manifest,'{id}',to_jsonb(a.id)),r.business_contract
        FROM apps a, releases r WHERE r.id=$1 AND a.id LIKE 'scale-%'").bind(source).execute(pool).await?;
    pool.execute("INSERT INTO installations(id,app_id,environment,release_id,db_status,runtime_status,desired_state)
        SELECT gen_random_uuid(),app_id,'dev',id,'ready','running','running' FROM releases WHERE app_id LIKE 'scale-%'").await?;
    pool.execute("INSERT INTO grants(user_id,app_id,environment,permission) SELECT 'member','scale-'||n,'dev','use' FROM generate_series(1,122)n").await?;
    pool.execute("INSERT INTO app_controls(app_id,disabled) VALUES('scale-120',true)")
        .await?;
    sqlx::query("INSERT INTO business_connections(installation_id,environment,resource,contract_hash,channel,client,label,operations,fields,approved_by)
        SELECT id,'dev','parts',$1,'local','miy-cli','allow only name',ARRAY['get'],ARRAY['name'],'chief'
        FROM installations WHERE app_id LIKE 'scale-%'").bind(bc::fingerprint(parts)).execute(pool).await?;
    sqlx::query("INSERT INTO business_user_links(connection_id,user_id,cli_session,operations,fields)
        SELECT c.id,'member',$1,c.operations,c.fields FROM business_connections c JOIN installations i ON i.id=c.installation_id
        WHERE i.app_id LIKE 'scale-%'").bind(cli.session).execute(pool).await?;
    for dev in [false, true] {
        let mut seen = std::collections::BTreeSet::new();
        let mut offset = 0;
        loop {
            let mut query = json!({"query":"shelf","limit":25,"offset":offset});
            let result = if dev {
                query["resource"] = json!("parts");
                let response = cli
                    .request(Method::POST, "/api/v1/catalog/search")
                    .json(&query)
                    .send()
                    .await?;
                status(&response, 200)?;
                response.json::<Value>().await?
            } else {
                cli.tool("search_capabilities", query, 200).await?
            };
            ensure!(result["total"] == 121, "catalog scope mismatch");
            let items = result["items"].as_array().unwrap();
            ensure!(items.len() <= 25 && !items.is_empty());
            for item in items {
                ensure!(item["environment"] == "dev" && seen.insert(uuid(&item["provider"])?));
                ensure!(item.get("data").is_none() && item.get("projection").is_none());
            }
            let Some(next) = result["nextOffset"].as_u64() else {
                break;
            };
            ensure!(next == seen.len() as u64);
            offset = next;
        }
        ensure!(seen.len() == 121);
    }
    let invisible = other
        .request(Method::POST, "/api/v1/catalog/search")
        .json(&json!({"query":"shelf"}))
        .send()
        .await?;
    ensure!(invisible.json::<Value>().await?["total"] == 0);
    let info = admin.request(Method::GET, "/business-admin").send().await?;
    ensure!(
        info.json::<Value>().await?["apps"]
            .as_array()
            .unwrap()
            .len()
            >= 125
    );
    // A changed source contract must invalidate a grant before it can be used.
    pool.execute("UPDATE releases SET business_contract=jsonb_set(business_contract,'{model,resources,parts,title}','\"Changed\"') WHERE app_id='scale-121'").await?;
    ensure!(
        cli.tool("search_capabilities", json!({"query":"shelf"}), 200)
            .await?["total"]
            == 120
    );
    println!(
        "PASS metadata scale (125 installations, 121 visible to the original user), pagination, disabled app, release drift and event retry"
    );
    Ok(())
}
