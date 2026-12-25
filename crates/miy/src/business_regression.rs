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
#[path = "business_recovery_regression.rs"]
mod recovery;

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
        "contractHash":bc::fingerprint(&parts),"operations":["get","search","update","attach","download","files"],
        "projection":parts.projection()}});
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
    // People type particles and whole requests, not the words of the contract.
    for (query, matched) in [
        ("부품", "every_word"),
        ("부품을", "every_word"),
        ("부품들의 inventory", "every_word"),
        ("부품을 찾아줘", "some_words"),
        ("부품을 수정해줘", "every_word"),
        ("부품명세서", "some_words"),
    ] {
        let found = cli
            .tool("search_capabilities", json!({"query":query}), 200)
            .await?;
        ensure!(
            found["total"] == 1 && found["items"][0]["resource"] == "parts",
            "{query}: {found}"
        );
        ensure!(found["match"] == matched, "{query}: {found}");
        let found = cli
            .request(Method::POST, "/api/v1/catalog/search")
            .json(&json!({"query":query,"provider":provider.instance}))
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await?;
        ensure!(
            found["items"][0]["resource"] == "parts" && found["match"] == matched,
            "{query}: {found}"
        );
    }
    let none = cli
        .tool("search_capabilities", json!({"query":"급여"}), 200)
        .await?;
    ensure!(none["match"] == "none" && none["items"] == json!([]));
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
    // A stopped consumer keeps its event waiting in Core. Record backoff,
    // make the retry due and simulate the provider losing its final ack.
    sqlx::query("UPDATE installations SET runtime_status='stopped' WHERE id=$1")
        .bind(consumer.installation)
        .execute(&pool)
        .await?;
    crate::business::tick_events(&pool).await?;
    let (event, attempts, due): (Uuid, i32, bool) = sqlx::query_as(
        "SELECT event_id,attempts,retry_at>now() FROM business_delivery WHERE connection_id=$1",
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
    // Who used a connection stays on record for 90 days.
    sqlx::query(
        "INSERT INTO business_access(connection_id,installation_id,actor,channel,client,resource,operation,created_at)
        SELECT $1,$2,'member','app','x','parts','kept '||days,now()-make_interval(days=>days) FROM unnest(ARRAY[89,91]) days",
    )
    .bind(consumer_id)
    .bind(provider.installation)
    .execute(&pool)
    .await?;
    crate::business::prune_events(&pool).await?;
    let kept: Vec<String> = sqlx::query_scalar(
        "SELECT operation FROM business_access WHERE operation LIKE 'kept %' OR created_at<now()-interval '90 days'",
    )
    .fetch_all(&pool)
    .await?;
    ensure!(kept == ["kept 89"], "access records {kept:?}");
    ensure!(
        sqlx::query_scalar::<_, bool>(
            "SELECT NOT EXISTS(SELECT FROM app.miy_outbox WHERE occurred_at<now()-interval '1 day')
            AND EXISTS(SELECT FROM app.miy_outbox WHERE event_id=$1 AND delivered_at IS NOT NULL)"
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
    let again = link(&portal, &cli, conn, &req).await?;
    let ends = Ends {
        console: &console,
        cli: &cli,
        frame: &frame,
        preview: preview(&pool, &cli, &dev, "planning").await?,
    };
    growth(
        &pool,
        &ends,
        &mut provider,
        &mut consumer,
        &imported,
        (conn, record),
        &grant,
    )
    .await?;
    let path = format!("/me/business/{again}");
    status(&portal.request(Method::DELETE, &path).send().await?, 204)?;
    rewording(&pool, &console, &production, &contract, &parts).await?;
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

/// Everyone who uses the provider's data while its contract changes.
struct Ends<'a> {
    console: &'a Browser,
    cli: &'a Cli,
    frame: &'a crate::app_frames_regression::FrameClient<'a>,
    preview: Preview,
}
/// The local preview of an app as its own server calls Core for it.
struct Preview {
    url: String,
    proof: String,
    instance: Uuid,
}
impl Preview {
    async fn call(&self, import: &Value, operation: &str, input: &Value) -> Result<Response> {
        let mut import: bc::model::Import = serde_json::from_value(import.clone())?;
        import.operations.retain(|name| name == operation);
        Ok(Client::new()
            .post(format!("{}/{operation}", self.url))
            .bearer_auth(&self.proof)
            .header("x-miy-preview-instance", self.instance.to_string())
            .header(
                "x-miy-preview-import",
                serde_json::to_string(&bc::Pin::from(import))?,
            )
            .json(input)
            .send()
            .await?)
    }
}
async fn preview(pool: &PgPool, cli: &Cli, dev: &Browser, app: &str) -> Result<Preview> {
    let proof = format!("{}{}", crate::preview_auth::PREFIX, random());
    let instance = Uuid::new_v4();
    sqlx::query("INSERT INTO grants(user_id,app_id,environment,permission) VALUES('member',$1,'dev','develop')")
        .bind(app).execute(pool).await?;
    sqlx::query("INSERT INTO preview_browser_logins(app_id,instance_id,host_user,cli_session,port,state,challenge,grant_hash,session_hash,development)
        VALUES($1,$2,'member',$3,23456,'test','test',$4,$5,false)")
        .bind(app).bind(instance).bind(cli.session).bind(hash(&proof))
        .bind(hash(dev.cookie.split_once('=').context("cookie")?.1)).execute(pool).await?;
    Ok(Preview {
        url: format!(
            "{}/api/v1/preview/apps/{app}/connections/supply/api/business",
            cli.origin
        ),
        proof,
        instance,
    })
}

/// A provider that adds a field, a file area or an operation cuts nobody and
/// gives nobody more. A change to what was approved ends exactly the
/// connections that it touches, and code made from the old field needs a new
/// import even after another approval.
async fn growth(
    pool: &PgPool,
    ends: &Ends<'_>,
    provider: &mut App,
    consumer: &mut App,
    imported: &Value,
    (personal, record): (Uuid, Uuid),
    grant: &Value,
) -> Result<()> {
    let original = imported["model"]["resources"]["parts"].clone();
    let import = &imported["model"]["imports"]["supply"];
    let consuming = approve(ends.console, grant).await?;
    let release = async |change: fn(&mut Value)| -> Result<Resource> {
        let mut spec = original.clone();
        change(&mut spec);
        sqlx::query("UPDATE releases SET business_contract=jsonb_set(business_contract,'{model,resources,parts}',$2) WHERE id=$1")
            .bind(provider.release).bind(&spec).execute(pool).await?;
        Ok(serde_json::from_value(spec)?)
    };
    let read = json!({"id":record});
    let personal_read = json!({"connectionId":personal,"input":read});
    let revision: i64 = sqlx::query_scalar("SELECT revision FROM app.miy_records WHERE id=$1")
        .bind(record)
        .fetch_one(&mut provider.db)
        .await?;
    let next = std::cell::Cell::new(revision);
    let write = || json!({"id":record,"requestId":Uuid::new_v4(),"revision":next.get(),"values":{"quantity":7}});
    // The status that a person, a deployed app and its preview get.
    let calls = async |wanted: [u16; 6]| -> Result<()> {
        let app = async |operation: &str, input: &Value| {
            let path = format!("/_miy/connections/supply/api/business/{operation}");
            let r = ends.frame.request(Method::POST, &path).json(input);
            anyhow::Ok(r.send().await?.status().as_u16())
        };
        let local = async |operation: &str, input: &Value| {
            let r = ends.preview.call(import, operation, input).await?;
            anyhow::Ok(r.status().as_u16())
        };
        let mut found = vec![];
        for person in ["get_record", "get_history"] {
            let r = (ends.cli)
                .request(Method::POST, &format!("/api/v1/business/{person}"))
                .json(&personal_read);
            found.push(r.send().await?.status().as_u16());
        }
        found.push(app("get", &read).await?);
        found.push(app("update", &write()).await?);
        next.set(next.get() + i64::from(found[3] == 200));
        found.push(local("get", &read).await?);
        found.push(local("update", &write()).await?);
        next.set(next.get() + i64::from(found[5] == 200));
        ensure!(found == wanted, "wanted {wanted:?}, found {found:?}");
        Ok(())
    };
    // Which connections the console shows as ended: personal, app, workspace.
    let ended = async |wanted: [bool; 3]| -> Result<()> {
        let r = ends.console.request(Method::GET, "/business-admin");
        let view = r.send().await?.error_for_status()?.json::<Value>().await?;
        let all = view["connections"].as_array().context("connections")?;
        let found = [json!(personal), json!(consuming), json!("*")].map(|key| {
            (all.iter())
                .find(|c| c["id"] == key || c["client"] == key)
                .is_some_and(|c| c["changed"] == true)
        });
        ensure!(found == wanted, "wanted {wanted:?}, found {found:?}");
        Ok(())
    };
    let review = async || -> Result<Value> {
        crate::business::impact::inspect(pool, "planning", "dev", Some(imported))
            .await
            .map(|impact| impact.summary["dependencies"][0]["state"].clone())
            .map_err(|e| anyhow::anyhow!(e.code))
    };
    calls([200; 6]).await?;

    let grown = release(|r| {
        r["fields"]["color"] = json!({"kind":"text","title":"Color","searchable":true});
        r["fields"]["stage"] =
            json!({"kind":"text","title":"Stage","choices":["a","b"],"initial":"a"});
        r["transitions"]["archive"] =
            json!({"description":"Archive","field":"stage","from":["a"],"to":"b"});
    })
    .await?;
    calls([200; 6]).await?;
    ended([false; 3]).await?;
    ensure!(review().await? == "ready");
    let search = json!({"connectionId":personal,"operation":"search"});
    let spec = ends.cli.tool("describe_operation", search, 200).await?;
    ensure!(
        spec["contractHash"] == bc::fingerprint(&grown)
            && spec["fields"].get("name").is_some()
            && spec["fields"].get("color").is_none()
    );
    let input = json!({"connectionId":personal,"input":{"filter":{"color":"red"}}});
    ends.cli.tool("search_records", input, 400).await?;
    let archive = json!({"connectionId":personal,"operation":"archive",
        "input":{"id":record,"revision":next.get(),"requestId":Uuid::new_v4()}});
    ends.cli.tool("prepare_change", archive, 403).await?;
    // The consumer still hears of the changes above.
    crate::business::tick_events(pool).await?;
    let heard: i64 = sqlx::query_scalar("SELECT count(*) FROM app.miy_inbox WHERE subscription=$1")
        .bind(consuming)
        .fetch_one(&mut consumer.db)
        .await?;
    ensure!(heard == 4, "{heard} events after the provider grew");

    // The workspace connection covers names only.
    let changed = release(|r| r["fields"]["quantity"]["kind"] = json!("number")).await?;
    calls([403, 403, 200, 403, 200, 403]).await?;
    ended([true, true, false]).await?;
    let path = format!("/business-admin/connections/{consuming}");
    status(
        &ends.console.request(Method::DELETE, &path).send().await?,
        204,
    )?;
    let mut again = grant.clone();
    again["contractHash"] = json!(bc::fingerprint(&changed));
    let again = approve(ends.console, &again).await?;
    // Approved again, but the app was generated for whole numbers.
    calls([403, 403, 200, 403, 200, 409]).await?;
    ensure!(review().await? == "contract_changed");
    let path = format!("/business-admin/connections/{again}");
    status(
        &ends.console.request(Method::DELETE, &path).send().await?,
        204,
    )?;
    ensure!(review().await? == "approval_required");
    release(|_| {}).await?;
    pool.execute("DELETE FROM grants WHERE user_id='member' AND permission='develop'")
        .await?;
    println!(
        "PASS a growing provider keeps connections, imports, previews and events within their approval"
    );
    Ok(())
}

/// Correcting a title or a description is shown to the reviewer of a release
/// but cuts no approved connection. A change to what was approved still does.
async fn rewording(
    pool: &PgPool,
    admin: &Browser,
    production: &App,
    contract: &Value,
    parts: &Resource,
) -> Result<()> {
    let grant = approval(
        production,
        parts,
        "parts",
        json!(["get", "publish"]),
        json!(["name", "quantity", "status"]),
    );
    let connection = approve(admin, &grant).await?;
    let candidate = |edit: fn(&mut Value)| {
        let mut next = contract.clone();
        edit(&mut next["model"]["resources"]["parts"]);
        next
    };
    let impact = |next: Value| async move {
        crate::business::impact::inspect(pool, "inventory", "prod", Some(&next))
            .await
            .map(|impact| (impact.blocked, impact.summary, impact.revision))
            .map_err(|e| anyhow::anyhow!(e.code))
    };
    let same = impact(contract.clone()).await?;
    ensure!(!same.0 && same.1["resources"] == json!([]));
    let words = impact(candidate(|r| {
        r["title"] = json!("재고");
        r["description"] = json!("부품 재고와 문서를 찾습니다");
        r["aliases"] = json!(["재고"]);
        r["fields"]["name"]["title"] = json!("품명");
        r["transitions"]["publish"]["description"] = json!("다른 사람이 만든 항목 공개");
    }))
    .await?;
    ensure!(
        !words.0
            && words.1["connectionsAffected"] == 0
            && words.1["nextAction"] == "continue"
            && words.1["resources"][0]["change"] == "reworded"
            && words.1["resources"][0]["modified"] == json!(["name"])
            && words.1["resources"][0]["activeConnectionsAffected"] == false,
        "{}",
        words.1
    );
    // The reviewed plan is bound to the wording that the reviewer saw.
    ensure!(words.2 != same.2);
    // Shown to the reviewer, but outside of what was approved here.
    let additions: [fn(&mut Value); 4] = [
        |r| r["fields"]["color"] = json!({"kind":"text","title":"Color","required":true}),
        |r| r["fields"]["internal_note"]["exposure"] = json!("shared"),
        |r| r["fields"]["price"]["kind"] = json!("integer"),
        |r| r["files"] = json!(false),
    ];
    for change in additions {
        let next = impact(candidate(change)).await?;
        ensure!(
            !next.0
                && next.1["connectionsAffected"] == 0
                && next.1["nextAction"] == "continue"
                && next.1["resources"][0]["change"] == "changed"
                && next.1["resources"][0]["activeConnectionsAffected"] == false,
            "{}",
            next.1
        );
    }
    let changes: [fn(&mut Value); 5] = [
        |r| r["fields"]["quantity"]["kind"] = json!("number"),
        |r| r["fields"]["name"]["required"] = json!(false),
        |r| r["fields"]["status"]["choices"] = json!(["draft", "published", "closed"]),
        |r| r["transitions"]["publish"]["separateCreator"] = json!(false),
        |r| r["read"] = json!("owner"),
    ];
    for change in changes {
        let next = impact(candidate(change)).await?;
        ensure!(
            next.0
                && next.1["connectionsAffected"] == 1
                && next.1["nextAction"] == "review_connections"
                && next.1["resources"][0]["change"] == "changed",
            "{}",
            next.1
        );
    }
    let path = format!("/business-admin/connections/{connection}");
    status(&admin.request(Method::DELETE, &path).send().await?, 204)?;
    println!("PASS wording and additions keep connections, and changes to them stop a release");
    Ok(())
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
    going_back(pool, admin, dev, consumer, uuid(&x["id"])?).await
}

/// Production ran a release, then a second one with the same schema that turns
/// out to be broken, while dev already works on a third with a new schema. The
/// first one can return without new proof from dev and without the open request.
async fn going_back(
    pool: &PgPool,
    admin: &Browser,
    dev: &Cli,
    consumer: &App,
    first_job: Uuid,
) -> Result<()> {
    let earlier = consumer.release;
    let (broken, next) = (Uuid::new_v4(), Uuid::new_v4());
    let image = |release: Uuid| format!("sha256:{}", hash(release.to_string()));
    for (release, version) in [(broken, "1.0.7"), (next, "1.1.0")] {
        sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest,business_contract,image_id,source_commit)
            SELECT $1,app_id,$2,$3,jsonb_set(manifest,'{version}',to_jsonb($2::text)),business_contract,$4,source_commit FROM releases WHERE id=$5")
            .bind(release).bind(version).bind(hash(version)).bind(image(release)).bind(earlier).execute(pool).await?;
        sqlx::query("INSERT INTO app_builds(id,app_id,actor,request_id,source_commit,archive_hash,size_bytes,platform,status,step,image_id,version,business_contract)
            SELECT gen_random_uuid(),app_id,'member',gen_random_uuid(),source_commit,artifact_hash,1,'linux/amd64','succeeded','succeeded',image_id,version,business_contract
            FROM releases WHERE id=$1").bind(release).execute(pool).await?;
        sqlx::query("INSERT INTO runtime_jobs(id,app_id,environment,actor,action,image_id,idempotency_key,input_hash,status,release_id)
            VALUES(gen_random_uuid(),'planning','dev','member','deploy',$1,$1,'fixture','succeeded',$2)")
            .bind(image(release)).bind(release).execute(pool).await?;
    }
    // The queue has no worker here. Record what it would have done.
    sqlx::query("UPDATE runtime_jobs SET status='succeeded' WHERE id=$1")
        .bind(first_job)
        .execute(pool)
        .await?;
    let installation = Uuid::new_v4();
    sqlx::query("INSERT INTO installations(id,app_id,environment,release_id,db_status,runtime_status,desired_state,runtime_image,health_status)
        VALUES($1,'planning','prod',$2,'ready','running','running',$3,'healthy')")
        .bind(installation).bind(broken).bind(image(broken)).execute(pool).await?;
    // The database inventory looks for the real database by this name.
    let database = Uuid::new_v4();
    let name = |part: &str| format!("miy_{part}_{}", database.simple());
    pool.execute(format!("CREATE DATABASE {}", name("app")).as_str())
        .await?;
    sqlx::query("INSERT INTO db_resources(id,installation_id,app_id,environment,database_name,owner_role,migration_role,runtime_role,
        migration_secret,runtime_secret,status,schema_fingerprint)
        VALUES($1,$2,'planning','prod',$3,$4,$5,$6,$7,$8,'ready',repeat('a',64))")
        .bind(database).bind(installation).bind(name("app")).bind(name("o")).bind(name("m")).bind(name("r"))
        .bind(encrypt(&random())?).bind(encrypt(&random())?).execute(pool).await?;
    let path = format!("/api/v1/app-instances/{}", consumer.instance);
    let requests = format!("{path}/promotion-requests");
    let apply = |release: Uuid| {
        dev.request(Method::POST, &requests)
            .json(
                &json!({"releaseId":release,"requestId":Uuid::new_v4(),"summary":"For production"}),
            )
            .send()
    };
    let plan = |release: Uuid| async move {
        let input = json!({"action":"promote","target":{"appId":"planning","environment":"prod"},"releaseId":release});
        let plan = admin
            .post("/apps/planning/runtime/preflight", input, 200)
            .await?;
        let failed = plan["checks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|check| check["status"] == "failed")
            .map(|check| check["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>();
        ensure!(plan["canSubmit"] == failed.is_empty(), "{plan}");
        anyhow::Ok((plan, failed))
    };
    // Restoring the old image is allowed. Approving a new request about
    // that image still requires exactly the evidence its author submitted.
    let requested = apply(earlier).await?;
    status(&requested, 200)?;
    let request = uuid(&requested.json::<Value>().await?["id"])?;
    let (ready, failed) = plan(earlier).await?;
    ensure!(failed.is_empty() && ready["releaseImpact"]["requestId"] == json!(request));
    // A review can be current at submit time, yet go stale before the
    // request row becomes available. Wait for the real row lock rather
    // than assuming that one of the two callers won a scheduling race.
    let mut hold = pool.begin().await?;
    let holder: i32 = sqlx::query_scalar(
        "SELECT pg_backend_pid() FROM promotion_requests WHERE id=$1 FOR UPDATE",
    )
    .bind(request)
    .fetch_one(&mut *hold)
    .await?;
    let key = Uuid::new_v4();
    let submit = async {
        let response = admin
            .request(Method::POST, "/apps/planning/runtime")
            .json(
                &json!({"environment":"prod","action":"promote","releaseId":earlier,
                "confirmed":true,"idempotencyKey":key,"expectedState":ready["expectedState"]}),
            )
            .send()
            .await?;
        status(&response, 409)?;
        ensure!(response.json::<Value>().await?["error"]["code"] == "promotion_review_changed");
        anyhow::Ok(())
    };
    let retest = async {
        while !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT FROM pg_stat_activity WHERE datname=current_database()
                AND wait_event_type='Lock' AND $1=ANY(pg_blocking_pids(pid)))",
        )
        .bind(holder)
        .fetch_one(pool)
        .await?
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let changed = dev.request(Method::POST, &format!("{path}/test-acceptance"))
            .json(&json!({"releaseId":earlier,"note":"New evidence while approval was waiting",
                "checks":[{"scope":"get","result":"passed","actor":"member","evidence":"rechecked"}]}))
            .send().await?;
        status(&changed, 200)?;
        hold.commit().await?;
        anyhow::Ok(())
    };
    tokio::time::timeout(Duration::from_secs(15), async {
        tokio::try_join!(submit, retest)
    })
    .await
    .context("promotion did not reach the pending request lock")?
    .context("approval used evidence that changed while waiting")?;
    let queued: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM runtime_jobs WHERE app_id='planning' AND idempotency_key=$1)",
    )
    .bind(key.to_string())
    .fetch_one(pool)
    .await?;
    ensure!(!queued, "a stale review left a production job");
    println!("PASS acceptance changed while approval waited, leaving the request open and no job");
    let (stale, failed) = plan(earlier).await?;
    ensure!(
        failed == ["releaseImpact"] && stale["releaseImpact"]["nextAction"] == "resubmit_evidence",
        "previous production success bypassed a stale request"
    );
    admin
        .post(
            "/apps/planning/runtime",
            json!({"environment":"prod","action":"promote",
        "releaseId":earlier,"confirmed":true,"idempotencyKey":Uuid::new_v4(),
        "expectedState":stale["expectedState"]}),
            409,
        )
        .await?;
    let withdraw = dev
        .request(
            Method::POST,
            &format!("/api/v1/apps/planning/promotion-requests/{request}/resolve"),
        )
        .json(&json!({"decision":"withdrawn"}))
        .send()
        .await?;
    status(&withdraw, 200)?;

    // The app process of this test only answers as the release it started with.
    let running = listen(Router::new().route(
        "/health",
        axum::routing::get(move || async move { Json(json!({"releaseId":next})) }),
    ))
    .await?;
    sqlx::query("UPDATE installations SET release_id=$1,runtime_image=$2,runtime_port=$3 WHERE app_id='planning' AND environment='dev'")
        .bind(next).bind(image(next)).bind(running.rsplit_once(':').unwrap().1.parse::<i32>()?).execute(pool).await?;
    let schema = |environment: &'static str, letter: &'static str| async move {
        sqlx::query("UPDATE db_resources SET schema_fingerprint=repeat($2,64) WHERE app_id='planning' AND environment=$1")
            .bind(environment)
            .bind(letter)
            .execute(pool)
            .await
    };
    schema("dev", "b").await?;
    let check = json!({"releaseId":next,"note":"Tested the new schema","checks":[
        {"scope":"get","result":"passed","actor":"member","evidence":"name projection only"}]});
    let accepted = dev
        .request(Method::POST, &format!("{path}/test-acceptance"))
        .json(&check)
        .send()
        .await?;
    status(&accepted, 200)?;
    let open = apply(next).await?;
    status(&open, 200)?;
    let open = open.json::<Value>().await?["id"].clone();
    // Asking for a release still means that dev just tested it.
    let refused = apply(earlier).await?;
    status(&refused, 409)?;
    ensure!(refused.json::<Value>().await?["error"]["code"] == "release_not_tested_in_dev");

    let unproven = ["releaseImpact", "releaseAcceptance"];
    let (wanted, failed) = plan(next).await?;
    ensure!(
        failed.is_empty()
            && wanted["releaseImpact"]["requestId"] == open
            && wanted["releaseImpact"]["ranInProduction"] == false,
        "{wanted}"
    );
    // Its deployment was never recorded as successful in production.
    let (never, failed) = plan(broken).await?;
    ensure!(
        failed == unproven && never["releaseImpact"]["nextAction"] == "verify_development",
        "{never}"
    );
    let (back, failed) = plan(earlier).await?;
    ensure!(
        failed.is_empty()
            && back["releaseImpact"]["ranInProduction"] == true
            && back["releaseImpact"]["nextAction"] == "continue"
            && back["releaseImpact"].get("requestId").is_none()
            && back["expectedState"]["review"]["promotionRequestId"].is_null(),
        "{back}"
    );
    // Its code does not know a schema that production got meanwhile.
    schema("prod", "b").await?;
    let (advanced, failed) = plan(earlier).await?;
    ensure!(
        failed == unproven && advanced["releaseImpact"]["ranInProduction"] == false,
        "{advanced}"
    );
    let submit = |expected: &Value| {
        json!({"environment":"prod","action":"promote","releaseId":earlier,"confirmed":true,
            "idempotencyKey":Uuid::new_v4(),"expectedState":expected})
    };
    let runtime = "/apps/planning/runtime";
    admin
        .post(runtime, submit(&back["expectedState"]), 409)
        .await?;
    schema("prod", "a").await?;
    // Everything else that stops a release still stops this one.
    pool.execute("INSERT INTO app_controls(app_id,disabled) VALUES('planning',true)")
        .await?;
    let (disabled, failed) = plan(earlier).await?;
    ensure!(
        failed == ["releaseImpact"] && disabled["releaseImpact"]["nextAction"] == "app_disabled",
        "{disabled}"
    );
    pool.execute("DELETE FROM app_controls WHERE app_id='planning'")
        .await?;
    let job = admin
        .post(
            runtime,
            submit(&plan(earlier).await?.0["expectedState"]),
            200,
        )
        .await?;
    let (release, open_requests): (Uuid, i64) = sqlx::query_as(
        "SELECT release_id,(SELECT count(*) FROM promotion_requests WHERE id=$2 AND decision IS NULL AND job_id IS NULL)
         FROM runtime_jobs WHERE id=$1",
    )
    .bind(uuid(&job["id"])?)
    .bind(uuid(&open)?)
    .fetch_one(pool)
    .await?;
    ensure!(release == earlier && open_requests == 1);
    // The worker decides the same from its own snapshot.
    let mut current = crate::runtime_preflight::snapshot(pool, "planning", "prod")
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    let checked = crate::promotion::review(
        pool,
        "planning",
        &mut current,
        Some(earlier),
        Some(&image(earlier)),
        Some(uuid(&job["id"])?),
    )
    .await
    .map_err(|e| anyhow::anyhow!(e.code))?
    .unwrap();
    let recorded: Value = sqlx::query_scalar("SELECT expected_state FROM runtime_jobs WHERE id=$1")
        .bind(uuid(&job["id"])?)
        .fetch_one(pool)
        .await?;
    ensure!(checked["blocked"] == false && json!(current) == recorded);
    ensure!(crate::runtime::checked_image(pool, "planning", earlier).await? == image(earlier));
    println!("PASS production returns to a release it already ran, and to no other one");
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
        FROM installations WHERE app_id LIKE 'scale-%'")
        .bind(bc::covered(parts, &["name".into()].into(), &["get".into()].into())).execute(pool).await?;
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
    // New wording is visible at once. A changed source contract must
    // invalidate a grant before it can be used.
    for (path, value, total) in [
        ("title", "\"Renamed\"", 121),
        ("fields,name,required", "false", 120),
    ] {
        pool.execute(format!("UPDATE releases SET business_contract=jsonb_set(business_contract,'{{model,resources,parts,{path}}}','{value}') WHERE app_id='scale-121'").as_str()).await?;
        let found = cli
            .tool("search_capabilities", json!({"query":"shelf"}), 200)
            .await?;
        ensure!(found["total"] == total, "{path}: {}", found["total"]);
        let renamed = cli
            .tool("search_capabilities", json!({"query":"renamed"}), 200)
            .await?;
        ensure!(renamed["total"] == total - 120);
    }
    // An older app without a model is found by what its API says it does.
    let api = json!({"paths":{"/projects":{"get":{"operationId":"list_projects","summary":"프로젝트 현황 조회"}},
        "/tasks":{"post":{"operationId":"create_task"}}}});
    sqlx::query("UPDATE releases SET business_contract=$1 WHERE app_id='scale-122'")
        .bind(bc::inventory(&api, None)?)
        .execute(pool)
        .await?;
    for (query, total) in [("프로젝트를 등록해줘", 1), ("project", 1), ("급여", 0)] {
        let found = cli
            .request(Method::POST, "/api/v1/catalog/search")
            .json(&json!({"query":query}))
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await?;
        ensure!(found["total"] == total, "{query}: {found}");
        ensure!(
            total == 0
                || (found["match"] == "some_words"
                    && found["items"][0]["state"] == "inventory_only"
                    && found["items"][0]["name"] == "Shelf 122"
                    && found["items"][0]["operationCount"] == 2),
            "{query}: {found}"
        );
    }
    println!(
        "PASS metadata scale (125 installations, 121 visible to the original user), pagination, disabled app, release drift, older app and event retry"
    );
    Ok(())
}
