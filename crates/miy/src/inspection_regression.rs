//! Only scripts/test-inspection.py starts the throwaway PostgreSQL database.
//! Real session middleware, app credentials, read-only connections, file bytes,
//! policies and audit. Only the provider's introspection response is stubbed.
use super::{Auth, BrowserPurpose, Discovery, encrypt, random};
use crate::{State, contract::hash};
use anyhow::{Result, ensure};
use axum::{Form, Json, Router, http::StatusCode, routing::post};
use reqwest::{Client, Method, RequestBuilder, Response};
use serde_json::{Value, json};
use sqlx::{Connection, Executor, PgConnection, PgPool, postgres::PgConnectOptions};
use std::{collections::HashMap, sync::Arc};
use tokio::net::TcpListener;
use uuid::Uuid;

async fn listen(router: Router) -> Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Ok(origin)
}
async fn fixture(pool: PgPool, root: &std::path::Path) -> Result<State> {
    let web_secret = random();
    let secret = web_secret.clone();
    let stub = listen(
        Router::new()
            .route(
                "/introspect",
                post(|Form(data): Form<HashMap<String, String>>| async move {
                    Json(json!({"active":true,"sub":data["token"]}))
                }),
            )
            // The provider answers 204 to a client that ends its own sign-in.
            .route(
                "/logout",
                post(
                    move |Form(data): Form<HashMap<String, String>>| async move {
                        let sent = |key: &str| data.get(key).map_or("", String::as_str);
                        if sent("client_id") != "miy-web" || sent("client_secret") != secret {
                            return StatusCode::UNAUTHORIZED;
                        }
                        match sent("refresh_token") {
                            "" | "unusable" => StatusCode::BAD_REQUEST,
                            _ => StatusCode::NO_CONTENT,
                        }
                    },
                ),
            ),
    )
    .await?;
    let auth = Auth {
        origin: "https://portal.example.test".into(),
        console_origin: "https://console.example.test".into(),
        dev_portal_origin: "https://dev.example.test".into(),
        issuer: stub.clone(),
        development_origin: String::new(),
        development_login: false,
        web_secret,
        resource_secret: random(),
        accounts: None,
        codex_launcher: None,
        jwks: tokio::sync::Mutex::new((serde_json::from_value(json!({"keys":[]}))?, None)),
        client: Client::new(),
        frames: crate::app_frames::Config::parse(
            "https://app-{key}.example.test",
            None,
            false,
            "https",
            &[
                "https://portal.example.test",
                "https://console.example.test",
                "https://dev.example.test",
            ],
        )?,
        discovery: Discovery {
            issuer: stub.clone(),
            introspection_endpoint: format!("{stub}/introspect"),
            authorization_endpoint: stub.clone(),
            token_endpoint: stub.clone(),
            jwks_uri: stub.clone(),
            end_session_endpoint: format!("{stub}/logout"),
        },
    };
    Ok(State {
        pool,
        auth: Arc::new(auth),
        artifacts: root.into(),
    })
}

struct Browser {
    origin: String,
    url: String,
    cookie: String,
    csrf: String,
}
impl Browser {
    async fn new(
        s: &State,
        user: &str,
        purpose: BrowserPurpose,
        issuer: Option<&str>,
    ) -> Result<Self> {
        let key = random();
        let csrf = random();
        sqlx::query("INSERT INTO sessions(id_hash,user_id,access_token,refresh_token,csrf,expires_at,browser_purpose,impersonator_user_id,verified_at)
            VALUES($1,$2,$3,$4,$5,now()+interval '1 hour',$6,$7,now())")
            .bind(hash(&key)).bind(user).bind(encrypt(user)?).bind(encrypt(&random())?).bind(&csrf)
            .bind(purpose.as_str()).bind(issuer).execute(&s.pool).await?;
        Ok(Self {
            origin: s.auth.browser_origin(purpose).into(),
            url: listen(crate::http::router_for(s.clone(), purpose)).await?,
            cookie: format!("{}={}", s.auth.cookie_name(purpose, "session"), key),
            csrf,
        })
    }
    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        Client::new()
            .request(method, format!("{}/api/v1{path}", self.url))
            .header("cookie", &self.cookie)
            .header("Origin", &self.origin)
            .header("sec-fetch-site", "same-origin")
            .header("x-miy-csrf", &self.csrf)
    }
    async fn post(&self, path: &str, input: Value, expected: u16) -> Result<Value> {
        let response = self.request(Method::POST, path).json(&input).send().await?;
        status(&response, expected)?;
        if expected == 200 {
            return Ok(response.json().await?);
        }
        Ok(Value::Null)
    }
    async fn list(&self) -> Result<Value> {
        let response = self.request(Method::GET, "/installations").send().await?;
        status(&response, 200)?;
        Ok(response.json().await?)
    }
}
#[track_caller]
fn status(r: &Response, expected: u16) -> Result<()> {
    ensure!(
        r.status().as_u16() == expected,
        "unexpected HTTP {}, wanted {expected}",
        r.status().as_u16()
    );
    Ok(())
}

async fn install(pool: &PgPool, release: Uuid, env: &str) -> Result<(Uuid, PgConnection)> {
    let id = Uuid::new_v4();
    let resource = Uuid::new_v4(); // local dev may predate installation
    let db = format!("miy_app_{}", resource.simple());
    let owner = format!("miy_o_{}", resource.simple());
    let runtime = format!("miy_r_{}", resource.simple());
    let password = random();
    let migration = format!("miy_m_{}", resource.simple());
    let migration_password = random();
    pool.execute(format!("CREATE DATABASE {db}").as_str())
        .await?;
    pool.execute(format!("CREATE ROLE {owner} NOLOGIN").as_str())
        .await?;
    pool.execute(format!("CREATE ROLE {migration} LOGIN PASSWORD '{migration_password}'; GRANT {owner} TO {migration}").as_str()).await?;
    pool.execute(format!("CREATE ROLE {runtime} LOGIN PASSWORD '{password}'").as_str())
        .await?;
    let mut conn =
        PgConnection::connect_with(&pool.connect_options().as_ref().clone().database(&db)).await?;
    conn.execute(format!("CREATE SCHEMA app AUTHORIZATION {owner};
        GRANT USAGE ON SCHEMA app TO {runtime};
        SET ROLE {owner};
        CREATE TABLE app.items(id integer PRIMARY KEY,title text,document jsonb,password_hash text,private_value text,updated_at timestamptz,amount numeric,raw bytea,notes text,extra text);
        COMMENT ON TABLE app.items IS 'miy:label 시험 자료';
        COMMENT ON COLUMN app.items.title IS 'miy:label 제목';
        COMMENT ON COLUMN app.items.private_value IS 'miy:hidden';
        INSERT INTO app.items SELECT x,'{env} row '||x,jsonb_build_object('title','visible','nested',jsonb_build_object('apiKey','blocked')), 'blocked','blocked',now(),13.51,'abc'::bytea,repeat('가',65536)||'끝',jsonb_build_object('apiKey','unsearchable')::text FROM generate_series(1,26) x;
        CREATE TABLE app.tokens(token text);
        CREATE TABLE app.hidden(value text);
        COMMENT ON TABLE app.hidden IS 'miy:hidden';
        CREATE VIEW app.hidden_view AS SELECT * FROM app.items;
        CREATE TABLE app.\"odd\"\";name\"(\"col\"\";name\" text);
        INSERT INTO app.\"odd\"\";name\" VALUES ('quoted');
        CREATE TABLE app.restricted(id integer, name text, token text);
        INSERT INTO app.restricted VALUES (1, '{env} first', 'blocked'), (2, '{env} second','blocked');
        ALTER TABLE app.restricted ENABLE ROW LEVEL SECURITY;
        CREATE POLICY one ON app.restricted USING (id=1);
        CREATE TABLE app.forced(id integer);
        ALTER TABLE app.forced ENABLE ROW LEVEL SECURITY;
        ALTER TABLE app.forced FORCE ROW LEVEL SECURITY;
        GRANT SELECT,INSERT,UPDATE,DELETE ON ALL TABLES IN SCHEMA app TO {runtime};
        CREATE TABLE app.no_grant(id integer);
        ALTER TABLE app.no_grant ENABLE ROW LEVEL SECURITY;
        RESET ROLE").as_str()).await?;
    sqlx::query("INSERT INTO installations(id,app_id,environment,release_id,db_status,runtime_status,desired_state,runtime_port,runtime_secret)
        VALUES($1,'viewer',$2,$3,'ready','running','running',$4,$5)")
        .bind(id).bind(env).bind(release).bind(if env=="dev"{19101}else{19102}).bind(encrypt(&random())?).execute(pool).await?;
    sqlx::query("INSERT INTO db_resources(id,installation_id,app_id,environment,database_name,owner_role,migration_role,runtime_role,migration_secret,runtime_secret,status)
        VALUES($1,$2,'viewer',$3,$4,$5,$6,$7,$8,$9,'ready')")
        .bind(resource).bind(id).bind(env).bind(db).bind(owner)
        .bind(migration).bind(&runtime)
        .bind(encrypt(&migration_password)?).bind(encrypt(&password)?).execute(pool).await?;
    conn.execute(format!("SET ROLE {runtime}").as_str()).await?;
    let visible: i64 = sqlx::query_scalar("SELECT count(*) FROM app.restricted")
        .fetch_one(&mut conn)
        .await?;
    ensure!(visible == 1);
    conn.execute("RESET ROLE").await?;
    Ok((id, conn))
}

// Test the preview subject recheck through its real bearer-only route.
// A portal launch entitlement alone must never unlock a local preview.
async fn preview_roles(s: &State) -> Result<()> {
    let server = listen(crate::http::router(s.clone())).await?;
    let client = Client::new();
    s.pool
        .execute(
            "INSERT INTO grants(user_id,app_id,environment,permission)
        VALUES('owner','viewer','dev','develop')",
        )
        .await?;
    for (host, subject, issuer, expected, owner) in [
        ("owner", "owner", None, 200, true),
        ("chief", "owner", None, 200, false),
        ("owner", "owner", Some("chief"), 200, false),
        ("owner", "deploy", None, 403, false),
    ] {
        let session = Browser::new(s, subject, BrowserPurpose::DevPortal, issuer).await?;
        let parent = hash(session.cookie.split_once('=').unwrap().1);
        let cli = Uuid::new_v4();
        let instance = Uuid::new_v4();
        let proof = format!("{}{}", crate::preview_auth::PREFIX, random());
        sqlx::query("INSERT INTO cli_sessions(id,user_id,client_id,client_name) VALUES($1,$2,$3,'Preview role test')")
            .bind(cli).bind(host).bind(Uuid::new_v4()).execute(&s.pool).await?;
        sqlx::query("INSERT INTO preview_browser_logins(app_id,instance_id,host_user,cli_session,port,state,challenge,grant_hash,session_hash,development)
            VALUES('viewer',$1,$2,$3,23456,'test','test',$4,$5,false)")
            .bind(instance).bind(host).bind(cli).bind(hash(&proof)).bind(parent).execute(&s.pool).await?;
        let response = client
            .get(format!(
                "{server}/api/v1/preview/apps/viewer/browser/viewer"
            ))
            .bearer_auth(&proof)
            .header("x-miy-preview-instance", instance.to_string())
            .send()
            .await?;
        status(&response, expected)?;
        if expected == 200 {
            let user: Value = response.json().await?;
            ensure!(
                user["id"] == subject
                    && user["admin"] == false
                    && (user["appOwner"] == true) == owner
            );
        }
    }
    s.pool
        .execute("DELETE FROM grants WHERE user_id='owner' AND permission='develop'")
        .await?;
    Ok(())
}

// Real OIDC-shaped sessions, frames, a signed app backend and a disposable
// database. A deployer whose only deployment grant is on another registered
// app must be able to test normal writes here, without a promotion grant here.
async fn interactive_roles(
    s: &State,
    prod: Uuid,
    dev: Uuid,
    admin: &Browser,
    manager: &Browser,
) -> Result<()> {
    use crate::app_frames_regression::{open_from_launch, probe_router};
    use BrowserPurpose::*;
    let pool = &s.pool;
    let owner = Browser::new(s, "owner", Portal, None).await?;
    let owner_dev = Browser::new(s, "owner", DevPortal, None).await?;
    let manager_dev = Browser::new(s, "deploy", DevPortal, None).await?;
    let stranger = Browser::new(s, "stranger", Portal, None).await?;
    let client = Client::new();
    let frames = listen(crate::app_frames::router(s.clone())).await?;
    let capture = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let secret = random();
    let server = listen(probe_router(secret.clone(), capture.clone())).await?;
    let port: i32 = server.rsplit_once(':').unwrap().1.parse()?;
    sqlx::query("UPDATE installations SET runtime_port=$1,runtime_secret=$2 WHERE app_id='viewer'")
        .bind(port)
        .bind(encrypt(&secret)?)
        .execute(pool)
        .await?;
    let console = Browser::new(s, "chief", Console, None).await?;
    // The same release initially delegates both devices in both portals, even
    // with no review. A saved choice is specific to its installation.
    for (browser, id, keep) in [
        (admin, prod, "frame:camera"),
        (&owner_dev, dev, "frame:microphone"),
    ] {
        let url = format!("/installations/{id}/permissions");
        let answer = console.request(Method::GET, &url).send().await?;
        status(&answer, 200)?;
        let review = answer.json::<Value>().await?;
        ensure!(
            review["automaticPermissions"] == json!(["frame:microphone", "frame:camera"])
                && review["approvedPermissions"] == json!([])
                && review["unreviewedPermissions"] == json!(["platform:directory:read"])
                && review["history"] == json!([])
                && review["revision"] == 0
        );
        let ticket = browser
            .post("/app-frames", json!({"installationId":id}), 200)
            .await?;
        ensure!(ticket["allow"] == json!(["camera", "microphone"]));
        let live = open_from_launch(&client, &frames, &browser.origin, &ticket).await?;
        let response = live
            .request(Method::POST, "/_miy/api/probe")
            .json(&json!({"test":true}))
            .send()
            .await?;
        status(&response, 200)?;
        let claims = capture.lock().unwrap().pop().unwrap();
        ensure!(claims["delegation_token"].is_null());
        let choice = json!({"releaseId":review["releaseId"],"expectedRevision":0,
            "permissions":["platform:directory:read",keep]});
        sqlx::query("UPDATE sessions SET verified_at=now()-interval '12 minutes' WHERE csrf=$1")
            .bind(&console.csrf)
            .execute(pool)
            .await?;
        let rejected = console
            .request(Method::PUT, &url)
            .json(&choice)
            .send()
            .await?;
        status(&rejected, 403)?;
        ensure!(rejected.json::<Value>().await?["error"]["code"] == "reauthentication_required");
        sqlx::query("UPDATE sessions SET verified_at=now() WHERE csrf=$1")
            .bind(&console.csrf)
            .execute(pool)
            .await?;
        let saved = console
            .request(Method::PUT, &url)
            .json(&choice)
            .send()
            .await?;
        status(&saved, 200)?;
        let saved = saved.json::<Value>().await?;
        ensure!(
            saved["automaticPermissions"] == json!([])
                && saved["unreviewedPermissions"] == json!([])
        );
        let recheck = browser
            .request(Method::GET, &format!("/app-frames/{}", live.id))
            .send()
            .await?;
        status(&recheck, 200)?;
        ensure!(
            recheck.json::<Value>().await?["allow"]
                == json!([keep.strip_prefix("frame:").unwrap()])
        );
    }
    let mut remaining = None;
    for (person, subject, installation, other) in [
        (admin, "chief", prod, dev),
        (&owner, "owner", prod, dev),
        (&owner_dev, "owner", dev, prod),
        (&manager_dev, "deploy", dev, prod),
        (manager, "deploy", prod, dev),
    ] {
        let env = if installation == prod { "prod" } else { "dev" };
        let list = person.list().await?;
        ensure!(list.as_array().is_some_and(|x| x.len() == 1));
        let item = &list[0];
        ensure!(
            item["canOpen"] == true
                && item.get("inspectionOnly").is_none()
                && item["environment"] == env
        );
        ensure!((item["canInspect"] == true) == (subject == "chief"));
        ensure!(item["canManage"] == false && item["canPromote"] == false);
        let page: Value = person
            .request(
                Method::GET,
                &format!("/installations?environment={env}&appId=viewer&limit=2"),
            )
            .send()
            .await?
            .json()
            .await?;
        ensure!(
            page["installations"][0]["id"] == installation.to_string(),
            "filtered list hid app"
        );
        person
            .post("/app-frames", json!({"installationId":other}), 403)
            .await?;
        let ticket = person
            .post("/app-frames", json!({"installationId":installation}), 200)
            .await?;
        let allowed = if installation == prod {
            "camera"
        } else {
            "microphone"
        };
        ensure!(ticket["allow"] == json!([allowed]));
        let opened = open_from_launch(&client, &frames, &person.origin, &ticket).await?;
        let response = opened
            .request(Method::POST, "/_miy/api/probe")
            .json(&json!({"test":true}))
            .send()
            .await?;
        status(&response, 200)?;
        ensure!(response.json::<Value>().await?["verified"] == true);
        let claims = capture.lock().unwrap().pop().unwrap();
        ensure!(claims["admin"] == false && claims["sub"] == subject);
        ensure!((claims["app_owner"] == true) == (subject == "owner"));
        ensure!(claims["environment"] == env);
        let proof = claims["delegation_token"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("missing continuation"))?;
        let (actor, ctx) = crate::app_calls::authenticate(s, proof)
            .await
            .map_err(|_| anyhow::anyhow!("continuation denied"))?;
        ensure!(actor.frame_id() == Some(opened.id));
        ensure!(ctx.installation_id == installation && ctx.release_id == opened.release);
        ensure!(
            crate::policy::require(s, &actor, "assigned", "prod", crate::policy::AppAction::Use)
                .await
                .is_err()
        );
        if subject == "deploy" && installation == prod {
            remaining = Some((opened, proof.to_owned()));
        }
    }
    ensure!(stranger.list().await? == json!([]));
    stranger
        .post("/app-frames", json!({"installationId":prod}), 403)
        .await?;
    for subject in ["owner", "deploy"] {
        let acting = Browser::new(s, subject, Portal, Some("chief")).await?;
        ensure!(acting.list().await? == json!([]));
        acting
            .post("/app-frames", json!({"installationId":prod}), 403)
            .await?;
    }
    let (opened, proof) = remaining.unwrap();
    // One of two grants is enough. A pre-grant for an unregistered app and
    // a dev grant alone do not preserve the cross-app role.
    pool.execute(
        "INSERT INTO apps(id,name) VALUES('second','Second');
        INSERT INTO grants(user_id,app_id,environment,permission)
        VALUES('deploy','second','prod','deploy'),('deploy','pending','prod','deploy'),
              ('deploy','assigned','dev','deploy')",
    )
    .await?;
    pool.execute("DELETE FROM grants WHERE user_id='deploy' AND app_id='second'")
        .await?;
    ensure!(manager.list().await?[0]["canOpen"] == true);
    ensure!(crate::app_calls::authenticate(s, &proof).await.is_ok());
    pool.execute(
        "DELETE FROM grants WHERE user_id='deploy' AND app_id='assigned' AND environment='prod' AND permission='deploy'",
    )
    .await?;
    ensure!(manager.list().await? == json!([]) && manager_dev.list().await? == json!([]));
    status(
        &opened
            .request(Method::POST, "/_miy/api/probe")
            .send()
            .await?,
        403,
    )?;
    ensure!(crate::app_calls::authenticate(s, &proof).await.is_err());
    ensure!(capture.lock().unwrap().is_empty());
    pool.execute("INSERT INTO grants(user_id,app_id,environment,permission) VALUES('deploy','assigned','prod','deploy')").await?;
    Ok(())
}

// A console that was left open may show these, but changes none of them. Each
// one hands out access, storage or a credential that works without the browser.
async fn recent_sign_in(s: &State, installation: Uuid) -> Result<()> {
    let console = Browser::new(s, "chief", BrowserPurpose::Console, None).await?;
    let on = |name: &str| format!("/installations/{installation}/{name}");
    let agent = json!({"name":"Agent","appId":"viewer","environment":"prod",
        "actions":["remove"],"expiresIn":86400});
    let requests = [
        (
            Method::POST,
            "/groups".to_owned(),
            json!({"name":"Field team","source":"local"}),
            Some(200),
        ),
        (
            Method::PUT,
            on("file-quota"),
            json!({"maxBytes":4096,"maxFiles":2}),
            Some(200),
        ),
        (Method::POST, "/delegations".to_owned(), agent, Some(200)),
        // Refused for other reasons, but only after the sign-in was checked.
        (
            Method::PUT,
            on("steward-assignment"),
            json!({"subjectId":"owner"}),
            None,
        ),
        (Method::POST, "/components".to_owned(), json!({}), None),
        (Method::DELETE, on("file-quota"), Value::Null, Some(200)),
    ];
    let written = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT (SELECT count(*) FROM groups)+(SELECT count(*) FROM delegations)
             +(SELECT count(*) FROM audit WHERE action='file.quota_set')",
        )
        .fetch_one(&s.pool)
    };
    let before = written().await?;
    for (minutes, added) in [(12, 0), (0, 4)] {
        sqlx::query("UPDATE sessions SET verified_at=now()-make_interval(mins=>$2) WHERE csrf=$1")
            .bind(&console.csrf)
            .bind(minutes)
            .execute(&s.pool)
            .await?;
        let shown = console.request(Method::GET, &on("file-quota"));
        status(&shown.send().await?, 200)?;
        for (method, path, input, expected) in &requests {
            let mut request = console.request(method.clone(), path);
            if !input.is_null() {
                request = request.json(input);
            }
            let answer = request.send().await?;
            let http = answer.status().as_u16();
            let body = answer.json::<Value>().await.unwrap_or_default();
            let code = &body["error"]["code"];
            let stale = http == 403 && code == "reauthentication_required";
            ensure!(
                stale == (minutes == 12) && (stale || expected.is_none_or(|v| v == http)),
                "{method} {path} after {minutes} minutes: {http} {code}"
            );
        }
        ensure!(
            written().await? == before + added,
            "after {minutes} minutes"
        );
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a fresh PostgreSQL container started by scripts/test-inspection.py"]
async fn administrator_viewer() -> Result<()> {
    use BrowserPurpose::*;
    let opts = PgConnectOptions::new()
        .host("127.0.0.1")
        .port(std::env::var("MIY_INSPECTION_TEST_PORT")?.parse()?)
        .username("postgres")
        .database("miy_inspection_test")
        .password(&std::env::var("POSTGRES_PASSWORD")?);
    let pool = PgPool::connect_with(opts).await?;
    let empty: bool = sqlx::query_scalar(
        "SELECT current_database()='miy_inspection_test' AND to_regclass('public.users') IS NULL",
    )
    .fetch_one(&pool)
    .await?;
    ensure!(empty, "requires a disposable empty database");
    sqlx::migrate!("../../migrations/core").run(&pool).await?;
    let temp = tempfile::tempdir()?;
    let s = fixture(pool.clone(), temp.path()).await?;
    let release = Uuid::new_v4();
    pool.execute("INSERT INTO users(id,name,admin) VALUES('chief','Admin',true),('peer','Peer',true),('deploy','Deployer',false),('member','Member',false),('owner','Owner',false),('stranger','Stranger',false);
        INSERT INTO apps(id,name,owner_subject) VALUES('viewer','Viewer','owner'),('assigned','Assigned',NULL);
        INSERT INTO grants(user_id,app_id,environment,permission) VALUES('deploy','assigned','prod','deploy'),('member','viewer','prod','use')").await?;
    session_coverage(&s).await?;
    let manifest = json!({"contractVersion":"miy.app/v1alpha1","id":"viewer","name":"Viewer","version":"1.0.0",
        "runtime":{"profile":"rust-web-v1"},"ui":{"delivery":"module","moduleEntry":"viewer.js","moduleExport":"./AppRoot","contractVersion":"miy.ui/v1alpha1"},
        "resources":{"database":"postgresql"},"migrations":{"directory":"migrations"},"requestedPermissions":["platform:directory:read","frame:microphone","frame:camera"]});
    sqlx::query("INSERT INTO releases(id,app_id,version,artifact_hash,manifest) VALUES($1,'viewer','1.0.0',$2,$3)").bind(release).bind(hash("viewer")).bind(manifest).execute(&pool).await?;
    let (prod, mut app) = install(&pool, release, "prod").await?;
    let (dev, _dev) = install(&pool, release, "dev").await?;
    let path = format!("/me/inspections/{prod}/{release}");
    let dev_path = format!("/me/inspections/{dev}/{release}");
    let portal = Browser::new(&s, "chief", Portal, None).await?;
    let developer = Browser::new(&s, "chief", DevPortal, None).await?;
    let console = Browser::new(&s, "chief", Console, None).await?;
    let deploy = Browser::new(&s, "deploy", Portal, None).await?;
    let member = Browser::new(&s, "member", Portal, None).await?;
    let switched = Browser::new(&s, "chief", Portal, Some("peer")).await?;
    let visible = portal.list().await?;
    ensure!(
        visible.as_array().unwrap().len() == 1
            && visible[0]["canOpen"] == true
            && visible[0]["canInspect"] == true
            && visible[0].get("inspectionOnly").is_none()
            && visible[0]["canManage"] == false
    );
    ensure!(switched.list().await? == json!([]));
    interactive_roles(&s, prod, dev, &portal, &deploy).await?;
    recent_sign_in(&s, prod).await?;
    preview_roles(&s).await?;
    ensure!(member.list().await?[0].get("canInspect").is_none());
    ensure!(developer.list().await?[0]["canInspect"] == true);
    let overview = json!({"view":"overview"});
    let pin = portal
        .request(Method::PATCH, "/me/preferences")
        .json(&json!({"appPin":{"id":"viewer","pinned":true}}))
        .send()
        .await?;
    status(&pin, 200)?;
    ensure!(pin.json::<Value>().await?["preferences"]["pinnedApps"] == json!(["viewer"]));
    let switched_me: Value = switched
        .request(Method::GET, "/me")
        .send()
        .await?
        .json()
        .await?;
    ensure!(switched_me["preferences"]["pinnedApps"] == json!([]));
    for browser in [&console, &developer, &deploy, &member, &switched] {
        browser.post(&path, overview.clone(), 403).await?;
    }
    portal.post(&dev_path, overview.clone(), 403).await?;
    portal
        .post(
            &format!("/me/inspections/{prod}/{}", Uuid::new_v4()),
            overview.clone(),
            403,
        )
        .await?;
    status(
        &Client::new()
            .post(format!("{}/api/v1{path}", portal.url))
            .bearer_auth(random())
            .json(&overview)
            .send()
            .await?,
        403,
    )?;
    status(
        &Client::new()
            .post(format!("{}/api/v1{path}", portal.url))
            .header("cookie", &portal.cookie)
            .header("origin", &portal.origin)
            .json(&overview)
            .send()
            .await?,
        403,
    )?;
    switched
        .post("/app-frames", json!({"installationId":prod}), 403)
        .await?;
    member
        .post("/app-frames", json!({"installationId":prod}), 200)
        .await?;
    let tables = portal.post(&path, overview.clone(), 200).await?["tables"].clone();
    ensure!(
        tables.as_array().is_some_and(|v| v.len() == 3),
        "expected two ordinary tables and one policy table"
    );
    ensure!(tables[0]["name"] == "items" && tables[0]["label"] == "시험 자료");
    let table = tables[0]["id"].clone();
    let rows = json!({"view":"rows","table":table});
    let page = portal.post(&path, rows.clone(), 200).await?;
    ensure!(page["items"].as_array().unwrap().len() == 25 && page["more"] == true);
    ensure!(page["hidden"] == 2 && page["columns"][1]["label"] == "제목");
    ensure!(page.to_string().contains("prod row") && !page.to_string().contains("blocked"));
    let record = json!({"view":"record","table":table,"row":page["items"][0]["row"]});
    ensure!(
        portal.post(&path, record.clone(), 200).await?["items"]
            .as_array()
            .unwrap()
            .len()
            == 1
    );
    let locator = page["items"][0]["row"].clone();
    for (column, expected) in [(4, 404), (5, 404), (8, 200), (99, 404)] {
        let result = portal
            .post(
                &path,
                json!({"view":"field","table":table,"row":locator,"column":column,"part":0}),
                expected,
            )
            .await?;
        if column == 8 {
            ensure!(result["content"] == "616263");
        }
    }
    let doc = portal
        .post(
            &path,
            json!({"view":"field","table":table,"row":locator,"column":3,"part":0}),
            200,
        )
        .await?;
    ensure!(doc.to_string().contains("visible") && !doc.to_string().contains("blocked"));
    let part = portal
        .post(
            &path,
            json!({"view":"field","table":table,"row":locator,"column":9,"part":4}),
            200,
        )
        .await?;
    ensure!(part["content"] == "끝" && part["more"] == false);
    let masked = portal
        .post(
            &path,
            json!({"view":"field","table":table,"row":locator,"column":10,"part":0}),
            200,
        )
        .await?;
    ensure!(!masked.to_string().contains("unsearchable"));
    let hidden_query = portal
        .post(
            &path,
            json!({"view":"rows","table":table,"query":"unsearchable"}),
            200,
        )
        .await?;
    ensure!(hidden_query["items"] == json!([]));
    let last = portal
        .post(&path, json!({"view":"rows","table":table,"page":1}), 200)
        .await?;
    ensure!(last["items"].as_array().unwrap().len() == 1 && last["more"] == false);
    let filtered = portal
        .post(
            &path,
            json!({"view":"rows","table":table,"query":"row 21"}),
            200,
        )
        .await?;
    ensure!(filtered["items"].as_array().unwrap().len() == 1);
    let odd = portal
        .post(&path, json!({"view":"rows","table":tables[1]["id"]}), 200)
        .await?;
    ensure!(odd["items"][0]["values"][0] == "quoted");
    // Only a catalog-approved non-forced policy table uses its own database
    // owner's read-only session. An app's normal user still sees just one row.
    ensure!(tables[2]["name"] == "restricted");
    let restricted = json!({"view":"rows","table":tables[2]["id"]});
    let both = portal.post(&path, restricted.clone(), 200).await?;
    ensure!(
        both["items"]
            .as_array()
            .is_some_and(|items| items.len() == 2)
    );
    ensure!(both["hidden"] == 1 && !both.to_string().contains("blocked"));
    ensure!(both.to_string().contains("prod first") && both.to_string().contains("prod second"));
    for name in ["forced", "no_grant", "hidden", "hidden_view"] {
        let oid: i64 = sqlx::query_scalar("SELECT to_regclass('app.' || $1)::oid::bigint")
            .bind(name)
            .fetch_one(&mut app)
            .await?;
        portal
            .post(&path, json!({"view":"rows","table":oid}), 404)
            .await?;
    }
    app.execute("ALTER TABLE app.restricted FORCE ROW LEVEL SECURITY")
        .await?;
    portal.post(&path, restricted.clone(), 404).await?;
    app.execute("ALTER TABLE app.restricted NO FORCE ROW LEVEL SECURITY")
        .await?;
    let runtime: String =
        sqlx::query_scalar("SELECT runtime_role FROM db_resources WHERE installation_id=$1")
            .bind(prod)
            .fetch_one(&pool)
            .await?;
    app.execute(format!("SET ROLE {runtime}").as_str()).await?;
    let still_visible: i64 = sqlx::query_scalar("SELECT count(*) FROM app.restricted")
        .fetch_one(&mut app)
        .await?;
    ensure!(still_visible == 1);
    app.execute("RESET ROLE").await?;
    portal
        .post(&path, json!({"view":"rows","table":999999}), 404)
        .await?;
    let dev_table =
        developer.post(&dev_path, overview.clone(), 200).await?["tables"][0]["id"].clone();
    let dev_rows = developer
        .post(&dev_path, json!({"view":"rows","table":dev_table}), 200)
        .await?;
    ensure!(dev_rows.to_string().contains("dev row") && !dev_rows.to_string().contains("prod row"));

    // Legacy files are read without invoking the app's access callback. A
    // same-site frame and a file id belonging to another installation fail.
    let file = Uuid::new_v4();
    let bytes = b"fixture-content";
    let directory = temp.path().join(".files").join(prod.to_string());
    tokio::fs::create_dir_all(&directory).await?;
    tokio::fs::write(directory.join(format!("{file}.blob")), bytes).await?;
    sqlx::query("INSERT INTO app_files(id,installation_id,request_id,created_by,input_hash,name,mime,size,sha256,status,received)
        VALUES($1,$2,$3,'chief','fixture','attachment.html','text/html',$4,$5,'ready',$4)")
        .bind(file).bind(prod).bind(Uuid::new_v4()).bind(bytes.len() as i64).bind(hash(bytes)).execute(&pool).await?;
    let files = portal
        .post(&path, json!({"view":"files","query":"attachment"}), 200)
        .await?;
    ensure!(files["items"].as_array().unwrap().len() == 1);
    let download = format!("{path}/files/{file}");
    status(&member.request(Method::GET, &download).send().await?, 403)?;
    status(
        &developer
            .request(Method::GET, &format!("{dev_path}/files/{file}"))
            .send()
            .await?,
        404,
    )?;
    status(
        &Client::new()
            .get(format!("{}/api/v1{download}", portal.url))
            .header("cookie", &portal.cookie)
            .header("sec-fetch-site", "same-site")
            .send()
            .await?,
        403,
    )?;
    let r = portal
        .request(Method::GET, &download)
        .header("range", "bytes=0-6")
        .send()
        .await?;
    status(&r, 206)?;
    ensure!(
        r.headers()["content-type"] == "application/octet-stream"
            && r.headers()["x-content-type-options"] == "nosniff"
            && r.headers()["cache-control"] == "no-store"
            && r.headers()["content-disposition"]
                .to_str()?
                .starts_with("attachment")
    );
    ensure!(r.bytes().await?.as_ref() == b"fixture");
    let audited:i64=sqlx::query_scalar("SELECT count(DISTINCT action) FROM audit WHERE actor='chief' AND starts_with(action,'inspection.')")
        .fetch_one(&pool).await?;
    ensure!(audited == 6);
    let safe:bool=sqlx::query_scalar("SELECT NOT EXISTS(SELECT FROM audit WHERE target LIKE '%row 21%' OR target LIKE '%attachment.html%')").fetch_one(&pool).await?;
    ensure!(safe);
    pool.execute(
        "ALTER TABLE audit ADD CONSTRAINT no_disclosure CHECK(action<>'inspection.rows') NOT VALID",
    )
    .await?;
    portal.post(&path, rows.clone(), 500).await?;
    pool.execute("ALTER TABLE audit DROP CONSTRAINT no_disclosure")
        .await?;
    pool.execute(
        "INSERT INTO app_controls(app_id,disabled,changed_by) VALUES('viewer',true,'chief')",
    )
    .await?;
    portal.post(&path, rows.clone(), 403).await?;
    ensure!(portal.list().await? == json!([]));
    pool.execute("UPDATE app_controls SET disabled=false")
        .await?;
    pool.execute("UPDATE installations SET runtime_status='removed' WHERE environment='prod'")
        .await?;
    portal.post(&path, overview.clone(), 403).await?;
    ensure!(portal.list().await? == json!([]));
    pool.execute("UPDATE installations SET runtime_status='running' WHERE environment='prod'")
        .await?;
    // The direct administrator who also has a personal grant can switch modes.
    pool.execute("INSERT INTO grants(user_id,app_id,environment,permission) VALUES('chief','viewer','prod','use')").await?;
    let both = portal.list().await?;
    ensure!(both[0]["canInspect"] == true && both[0].get("inspectionOnly").is_none());
    portal
        .post("/app-frames", json!({"installationId":prod}), 200)
        .await?;
    // Move the original row. The old locator must not open a different row.
    app.execute("UPDATE app.items SET title='updated'").await?;
    portal.post(&path, record, 404).await?;
    // Hold a relation lock long enough for the reader to pass its first
    // check. Revoke the role before the viewer is about to disclose data.
    app.execute("BEGIN; LOCK TABLE app.items IN ACCESS EXCLUSIVE MODE")
        .await?;
    let request = portal.request(Method::POST, &path).json(&rows);
    let pending = tokio::spawn(async move { request.send().await });
    let mut waiting = false;
    for _ in 0..60 {
        waiting=sqlx::query_scalar("SELECT EXISTS(SELECT FROM pg_stat_activity WHERE application_name='miy-inspection' AND wait_event_type='Lock')")
            .fetch_one(&pool).await?;
        if waiting {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    ensure!(waiting, "expected app reader to wait on fixture");
    pool.execute("UPDATE users SET admin=false WHERE id='chief'")
        .await?;
    app.execute("ROLLBACK").await?;
    status(&pending.await??, 403)?;
    portal.post(&path, rows, 403).await?;
    status(&portal.request(Method::GET, &download).send().await?, 403)?;
    ensure!(portal.list().await?[0].get("canInspect").is_none());
    Ok(())
}

async fn session_coverage(s: &State) -> Result<()> {
    let user = "sso_test";
    let pool = &s.pool;
    pool.execute("INSERT INTO users(id,name) VALUES ('sso_test','Sessions')")
        .await?;
    let browser = Browser::new(s, user, BrowserPurpose::Portal, None).await?;
    let console = Browser::new(s, user, BrowserPurpose::Console, None).await?;
    let remote = Browser::new(s, user, BrowserPurpose::DevPortal, None).await?;
    sqlx::query("UPDATE sessions SET sso_key='first' WHERE csrf=$1 OR csrf=$2")
        .bind(&browser.csrf)
        .bind(&console.csrf)
        .execute(pool)
        .await?;
    pool.execute("UPDATE sessions SET sso_key='other' WHERE user_id='sso_test' AND sso_key IS NULL;
        INSERT INTO cli_sessions(id,user_id,client_id,client_name) VALUES(gen_random_uuid(),'sso_test',gen_random_uuid(),'Local');
        INSERT INTO codex_browser_sessions(proof_hash,token_hash,user_id,sso_key) VALUES ('p1','t1','sso_test','first'),('p2','t2','sso_test','other')").await?;
    let signout = |b: &Browser, scope: &str| {
        Client::new()
            .post(format!("{}/auth/logout?scope={scope}", b.url))
            .header("cookie", &b.cookie)
            .header("origin", &b.origin)
            .header("x-miy-csrf", &b.csrf)
    };
    let answer = async |response: Response| {
        status(&response, 200)?;
        anyhow::Ok(response.json::<Value>().await?["redirect"].clone())
    };
    let signed_out = |b: &Browser| json!(format!("{}/?login=signed-out", b.origin));
    let ok = |b: &Browser| b.request(Method::GET, "/me");
    let live = "SELECT count(*) FROM codex_browser_sessions WHERE user_id='sso_test' AND revoked_at IS NULL";
    let local = Browser::new(s, user, BrowserPurpose::Portal, None).await?;
    sqlx::query("UPDATE sessions SET sso_key='first' WHERE csrf=$1")
        .bind(&local.csrf)
        .execute(pool)
        .await?;
    let done = answer(signout(&local, "local").send().await?).await?;
    ensure!(done == signed_out(&local));
    status(&ok(&local).send().await?, 401)?;
    status(&ok(&browser).send().await?, 200)?;
    status(&ok(&console).send().await?, 200)?;
    ensure!(sqlx::query_scalar::<_, i64>(live).fetch_one(pool).await? == 2);
    let done = answer(signout(&browser, "browser").send().await?).await?;
    ensure!(
        done == signed_out(&browser),
        "sign-out still needs a provider page"
    );
    status(&ok(&console).send().await?, 401)?;
    status(&ok(&remote).send().await?, 200)?;
    ensure!(sqlx::query_scalar::<_, i64>(live).fetch_one(pool).await? == 1);
    signing_in_again(s, user).await?;
    delayed_logout(s).await?;
    let old = Browser::new(s, user, BrowserPurpose::Console, None).await?;
    sqlx::query("UPDATE sessions SET last_input_at=now()-interval '16 minutes' WHERE csrf=$1")
        .bind(&old.csrf)
        .execute(pool)
        .await?;
    status(&ok(&old).send().await?, 401)?;
    crate::session_control::emergency(pool, user)
        .await
        .map_err(|e| anyhow::anyhow!(e.code))?;
    status(&ok(&remote).send().await?, 401)?;
    ensure!(sqlx::query_scalar::<_, i64>(live).fetch_one(pool).await? == 0);
    ensure!(
        sqlx::query_scalar::<_, bool>(
            "SELECT revoked_at IS NOT NULL FROM cli_sessions WHERE user_id='sso_test'"
        )
        .fetch_one(pool)
        .await?
    );
    ensure!(
        crate::auth_sessions::active_mcp_identity(
            pool,
            user,
            Some(chrono::Utc::now().timestamp() + 10)
        )
        .await
        .is_err()
    );
    Ok(())
}

/// The provider can keep one session ID across a sign-out here and a new
/// password entry. Signing out ends what came before it, not what follows.
async fn signing_in_again(s: &State, user: &str) -> Result<()> {
    use crate::session_control::{SSO_ENDED, accept_login};
    let now = chrono::Utc::now().timestamp();
    let sign_in = async |at: Option<i64>| {
        let mut conn = s.pool.acquire().await?;
        let issuer = &s.auth.issuer;
        let login = accept_login(&mut conn, issuer, user, Some("one-sid"), Some(now + 60), at);
        anyhow::Ok(login.await.map_err(|e| (e.status, e.code)))
    };
    let refused = Err((StatusCode::UNAUTHORIZED, SSO_ENDED.to_owned()));
    let sso = sign_in(Some(now - 100)).await?.unwrap();
    // Twice in a row: portal and console share the sign-in, one signs out.
    for round in 0..2 {
        let entered = now - 100 + round * 80;
        ensure!(
            sign_in(Some(entered)).await? == Ok(sso.clone()),
            "round {round}"
        );
        let portal = Browser::new(s, user, BrowserPurpose::Portal, None).await?;
        let console = Browser::new(s, user, BrowserPurpose::Console, None).await?;
        sqlx::query("UPDATE sessions SET sso_key=$3,refresh_token=$4 WHERE csrf=$1 OR csrf=$2")
            .bind(&portal.csrf)
            .bind(&console.csrf)
            .bind(&sso)
            .bind(encrypt("unusable")?)
            .execute(&s.pool)
            .await?;
        let response = Client::new()
            .post(format!("{}/auth/logout?scope=browser", portal.url))
            .header("cookie", &portal.cookie)
            .header("origin", &portal.origin)
            .header("x-miy-csrf", &portal.csrf)
            .send()
            .await?;
        status(&response, 200)?;
        // The provider did not confirm. Its own page has to finish the job.
        let next = response.json::<Value>().await?["redirect"].clone();
        let next = url::Url::parse(next.as_str().unwrap_or_default())?;
        let query = next.query_pairs().into_owned().collect::<HashMap<_, _>>();
        ensure!(
            next.as_str()
                .starts_with(&s.auth.discovery.end_session_endpoint)
        );
        ensure!(query["client_id"] == "miy-web");
        ensure!(query["post_logout_redirect_uri"] == format!("{}/", portal.origin));
        for browser in [&portal, &console] {
            let me = browser.request(Method::GET, "/me").send().await?;
            status(&me, 401)?;
        }
        // The old sign-in, or one of unknown age, opens nothing any more.
        ensure!(sign_in(Some(entered)).await? == refused);
        ensure!(sign_in(None).await? == refused);
        // Move this sign-out to before the next round's password entry.
        sqlx::query("UPDATE sso_logout_events SET issued_at=to_timestamp($2) WHERE sso_key=$1")
            .bind(&sso)
            .bind((now - 50) as f64)
            .execute(&s.pool)
            .await?;
    }
    ensure!(sign_in(Some(now)).await? == Ok(sso.clone()));
    crate::business::check_agent_sign_in(&s.pool, user, sso.as_deref().unwrap(), now - 50).await?;
    Ok(())
}

/// A retry or a late logout can arrive after a new sign-in using the same
/// provider sid. A refreshed token from the old sign-in can arrive then too.
async fn delayed_logout(s: &State) -> Result<()> {
    use crate::session_control::{SSO_ENDED, accept_login, key, tests::notify};
    let cutoff = chrono::Utc::now().timestamp() - 30;
    for only_user in [false, true] {
        let user = if only_user { "by-user" } else { "by-sid" };
        let issuer = &s.auth.issuer;
        let sso = key(issuer, user);
        let matching = (!only_user).then_some(sso.as_str());
        sqlx::query("INSERT INTO users(id,name) VALUES($1,$1)")
            .bind(user)
            .execute(&s.pool)
            .await?;
        let sign_in = async |at| {
            let mut tx = s.pool.begin().await?;
            let login =
                accept_login(&mut tx, issuer, user, Some(user), Some(cutoff + 20), at).await;
            anyhow::Ok(login.map_err(|e| e.code))
        };
        let mut sessions = vec![];
        for (i, at) in [None, Some(cutoff - 1), Some(cutoff), Some(cutoff + 1)]
            .into_iter()
            .enumerate()
        {
            let b = Browser::new(s, user, BrowserPurpose::Portal, None).await?;
            let proof = format!("{user}-{i}");
            sqlx::query(
                "UPDATE sessions SET sso_key=$2,verified_at=to_timestamp($3) WHERE csrf=$1",
            )
            .bind(&b.csrf)
            .bind(&sso)
            .bind(at.map(|v| v as f64))
            .execute(&s.pool)
            .await?;
            sqlx::query("INSERT INTO codex_browser_sessions(proof_hash,token_hash,user_id,sso_key,verified_at)
                VALUES($1,$1,$2,$3,to_timestamp($4))")
                .bind(&proof).bind(user).bind(&sso).bind(at.map(|v| v as f64)).execute(&s.pool).await?;
            sessions.push((b, proof, at));
        }
        for issued_at in [cutoff, cutoff + 5] {
            // Only the first copy of this event is applied.
            notify(&s.pool, user, matching, user, issued_at)
                .await
                .map_err(|e| anyhow::anyhow!(e.code))?;
        }
        for (b, proof, at) in sessions {
            let live = at.is_some_and(|t| t > cutoff);
            status(
                &b.request(Method::GET, "/me").send().await?,
                if live { 200 } else { 401 },
            )?;
            let valid: bool = sqlx::query_scalar(
                "SELECT revoked_at IS NULL FROM codex_browser_sessions WHERE proof_hash=$1",
            )
            .bind(proof)
            .fetch_one(&s.pool)
            .await?;
            ensure!(valid == live);
            let expected = if live {
                Ok(Some(sso.clone()))
            } else {
                Err(SSO_ENDED.to_owned())
            };
            ensure!(
                sign_in(at).await? == expected,
                "incorrect logout cutoff for {user}"
            );
        }
        crate::business::check_agent_sign_in(&s.pool, user, &sso, cutoff).await?;
    }
    Ok(())
}

#[path = "business_regression.rs"]
mod business_regression;
