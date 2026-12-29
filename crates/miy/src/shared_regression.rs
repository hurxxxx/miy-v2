//! Exercise real browser sessions and server credentials with independent app fixtures.
use super::*;
use crate::auth::{
    BrowserPurpose,
    inspection_regression::{self, Browser},
};

pub(super) async fn run() -> Result<()> {
    let pool = inspection_regression::disposable_database().await?;
    let tmp = tempfile::tempdir()?;
    let state = inspection_regression::fixture(pool.clone(), tmp.path()).await?;
    let base = inspection_regression::listen(crate::http::router(state.clone())).await?;
    let mut h = Harness {
        state: &state,
        client: &Client::new(),
        base: &base,
        backends: vec![],
    };
    let admin = h.actor(true).await?;
    let user = h.actor(false).await?;
    let console = Browser::new(&state, &admin.id, BrowserPurpose::Console, None).await?;
    let browser = Browser::new(&state, &user.id, BrowserPurpose::Portal, None).await?;
    let requested = [
        "app:supplier:read",
        "app:supplier:write",
        "platform:directory:read",
    ]
    .map(str::to_string);
    let provider = h.app("supplier".into(), "dev", &[]).await?;
    let other = h.app("supplier".into(), "prod", &[]).await?;
    let source = h.app("consumer".into(), "dev", &requested).await?;
    let live = h.app("consumer".into(), "prod", &requested).await?;
    let spec = crate::shared_contract::compile(&json!({"openapi":"3.1.0","paths":{
        "/shared/v2/probe":{"get":{"operationId":"readProbe","responses":{"200":{"description":"Probe"}}},
        "patch":{"operationId":"updateProbe","responses":{"200":{"description":"Updated"}}}},
        "/common/v1/probe":{"get":{"operationId":"readCommon","responses":{"200":{"description":"Public"}}}}
    }}))?;
    sqlx::query("UPDATE releases SET shared_api=$1 WHERE app_id='supplier'")
        .bind(&spec)
        .execute(&pool)
        .await?;
    h.grant(&user, &source, "dev").await?;
    h.grant(&user, &live, "prod").await?;
    let path = source.connection(&provider);
    let common = path.replace("/shared/v2/", "/common/v1/");
    let share = format!("/installations/{}/sharing", provider.installation);
    let decision = |consumer: &App, read: bool, write: bool, rev: i64| {
        json!({
       "providerReleaseId":provider.release, "consumerInstallationId":consumer.installation,
       "consumerReleaseId":consumer.release,"expectedRevision":rev,"read":read,"write":write})
    };
    let approve = |input: Value| console.request(Method::PUT, &share).json(&input);
    let read_only = decision(&source, true, false, 0);
    // List pending consumer requests under the provider in the console.
    let list = || console.request(Method::GET, "/admin/overview");
    let summary = response(list().send().await?, 200).await?;
    ensure!(summary["pendingApprovals"].is_number());
    let preview = Browser::new(&state, &user.id, BrowserPurpose::DevPortal, None).await?;
    let grant = format!("{}{}", crate::preview_auth::PREFIX, auth::random());
    let preview_id = Uuid::new_v4();
    sqlx::query("INSERT INTO preview_browser_logins(app_id,instance_id,host_user,cli_session,port,state,challenge,grant_hash,session_hash,development)
        SELECT $1,$2,$3,$4,5555,'state','challenge',$5,id_hash,false FROM sessions WHERE user_id=$6 AND browser_purpose='dev_portal'")
        .bind(&source.app).bind(preview_id).bind(&admin.id).bind(admin.session).bind(hash(&grant)).bind(&user.id).execute(&pool).await?;
    let preview_route = format!(
        "/api/v1/preview/apps/{}/connections/{}/api/common/v1/probe",
        source.app, provider.app
    );
    let local = || {
        h.request(&grant, Method::GET, &preview_route)
            .header("x-miy-preview-instance", preview_id.to_string())
    };
    denied(local().send().await?).await?;
    let registration = |app: &App| {
        sqlx::query_scalar::<_, Uuid>("SELECT app_instance_id FROM apps WHERE id=$1")
            .bind(app.app.clone())
            .fetch_one(&pool)
    };
    let (consumer_id, supplier_id) = (registration(&source).await?, registration(&provider).await?);
    let offered = h.read(&admin, &provider, provider.release).await?;
    let apps = offered["sharing"]["consumers"]
        .as_array()
        .context("no provider grants")?;
    ensure!(
        offered["sharing"]["appInstanceId"] == json!(supplier_id)
            && apps.len() == 1
            && apps[0]["appInstanceId"] == json!(consumer_id)
            && apps[0]["installationId"] == json!(source.installation)
            && apps[0]["requestWrite"] == true
            && apps[0]["read"] == false
    );
    h.raw_request_denied(&user, &source, &provider).await?;
    denied(
        browser
            .request(Method::GET, path.trim_start_matches("/api/v1"))
            .send()
            .await?,
    )
    .await?;
    denied(
        h.request(&admin.token, Method::PUT, &format!("/api/v1{share}"))
            .json(&read_only)
            .send()
            .await?,
    )
    .await?;
    response(approve(decision(&live, true, false, 0)).send().await?, 409).await?;
    response(
        h.update(&admin, &source, source.release, 0, &requested[..1])
            .await?,
        400,
    )
    .await?;
    let private = h
        .json(
            &user.token,
            Method::POST,
            "/api/v1/shared-apis/search",
            json!({}),
            200,
        )
        .await?;
    ensure!(private["items"] == json!([]));
    response(approve(read_only.clone()).send().await?, 200).await?;
    response(approve(read_only).send().await?, 409).await?;
    let active = h.read(&admin, &source, source.release).await?;
    ensure!(active["unreviewedPermissions"] == json!(["platform:directory:read"]));
    let token = h.app_proof(&user, &source).await?;
    let query = |url: &str| h.request(&token, Method::GET, url);
    denied(query(&path).send().await?).await?;
    for _ in 0..2 {
        let result = response(query(&common).send().await?, 200).await?;
        ensure!(result["verified"] == true);
    }
    response(local().send().await?, 200).await?;
    let signed = provider.last_identity()?;
    ensure!(
        signed["sub"] == user.id
            && signed["callers"][0]["installation_id"] == json!(source.installation)
            && signed["delegation_token"].is_null()
            && signed["admin"] != true
            && signed["app_owner"] != true
    );
    ensure!(provider.calls() == 3 && other.calls() == 0);
    h.grant(&user, &provider, "dev").await?;
    response(query(&path).send().await?, 200).await?;
    let list = h
        .json(
            &user.token,
            Method::POST,
            "/api/v1/shared-apis/search",
            json!({"query":"readProbe"}),
            200,
        )
        .await?;
    ensure!(list["metadataOnly"] == true && list["items"].as_array().unwrap().len() == 1);
    let detail = h
        .json(
            &user.token,
            Method::POST,
            "/api/v1/shared-apis/search",
            json!({"provider":list["items"][0]["provider"],"operation":"readProbe"}),
            200,
        )
        .await?;
    ensure!(detail["items"][0]["contract"]["responses"]["200"]["description"] == "Probe");
    let write = |token: &str, path: &str| {
        h.request(token, Method::PATCH, path)
            .header("x-miy-release", source.release.to_string())
            .json(&json!({"changed":true}))
    };
    denied(write(&token, &path).send().await?).await?;
    denied(write(&token, &common).send().await?).await?;
    for invalid in [
        "v1/probe",
        "shared/v2/%252e%252e/private",
        "shared/v2/a%2fb",
        "common/v1/%252Finternal",
    ] {
        let status = query(&path.replace("shared/v2/probe", invalid))
            .send()
            .await?
            .status()
            .as_u16();
        ensure!(
            matches!(status, 400 | 401 | 403),
            "non-canonical route returned {status}"
        );
    }
    ensure!(provider.calls() == 4);
    response(approve(decision(&source, true, true, 1)).send().await?, 200).await?;
    denied(write(&token, &path).send().await?).await?; // old proof cannot gain new rights
    let new_token = h.app_proof(&user, &source).await?;
    response(write(&new_token, &path).send().await?, 200).await?;
    let changed = h
        .replace(&admin, &source, source.release, &requested[2..])
        .await?;
    ensure!(changed["approvedPermissions"].as_array().unwrap().len() == 3);
    response(
        approve(decision(&source, false, false, 3)).send().await?,
        200,
    )
    .await?;
    denied(query(&path).send().await?).await?;
    denied(write(&new_token, &path).send().await?).await?;
    denied(local().send().await?).await?;
    denied(
        preview
            .request(Method::GET, preview_route.trim_start_matches("/api/v1"))
            .send()
            .await?,
    )
    .await?;
    let kept = h.read(&admin, &source, source.release).await?;
    ensure!(
        kept["approvedPermissions"] == json!(["platform:directory:read"]) && provider.calls() == 5
    );
    for (app, status) in [(&live, 403), (&source, 200)] {
        let endpoint = format!("/api/v1/installations/{}/api/probe", app.installation);
        for method in [Method::POST, Method::PATCH, Method::PUT, Method::DELETE] {
            response(
                h.request(&user.token, method, &endpoint)
                    .header("x-miy-release", app.release.to_string())
                    .json(&json!({}))
                    .send()
                    .await?,
                status,
            )
            .await?;
        }
        response(
            h.request(&user.token, Method::GET, &endpoint)
                .send()
                .await?,
            200,
        )
        .await?;
    }
    ensure!(live.last_identity()?["delegation_token"].is_null() && other.calls() == 0);

    // The console and `--dry-run` read what a release changes for approved callers.
    let review = |app: &str, environment: &str, mut input: Value| {
        input["target"] = json!({"appId":app,"environment":environment});
        let url = format!("/api/v1/apps/{app}/runtime/preflight");
        h.request(&admin.token, Method::POST, &url).json(&input)
    };
    let silent = json!({"action":"promote","releaseId":live.release});
    let silent = response(review("consumer", "prod", silent).send().await?, 200).await?;
    ensure!(
        silent["releaseImpact"].is_object() && silent["releaseImpact"].get("sharedApi").is_none()
    );

    // A user who can only open the project app can obtain public data through
    // that app. The same request against the provider directly needs Use.
    let mut consumer_spec = spec.clone();
    let change = consumer_spec["operations"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|op| op["operationId"] == "updateProbe")
        .unwrap();
    change["x-miy-change-preview"] = json!(true);
    sqlx::query("UPDATE releases SET shared_api=$1 WHERE app_id='consumer'")
        .bind(&consumer_spec)
        .execute(&pool)
        .await?;
    let reader = h.actor(false).await?;
    h.grant(&reader, &source, "dev").await?;
    let business = |name: &str, body: Value| {
        h.request(
            &reader.token,
            Method::POST,
            &format!("/api/v1/business/{name}"),
        )
        .json(&body)
    };
    let find =
        |environment: &str| business("search_capabilities", json!({"environment":environment}));
    let read_op = |id: Uuid, release: Uuid, op: &str| {
        business(
            "invoke_read",
            json!({"environment":"dev","provider":id,"releaseId":release,"operation":op}),
        )
    };
    let read_project = || read_op(consumer_id, source.release, "readProbe");
    let agent_url = |app: &App| format!("/installations/{}/agent-access", app.installation);
    let agent_request = |app: &App, read: bool, rev: i64| json!({"releaseId":app.release,"expectedRevision":rev,"read":read});
    let agent = |app: &App, read: bool, rev: i64| {
        console
            .request(Method::PUT, &agent_url(app))
            .json(&agent_request(app, read, rev))
    };
    ensure!(response(find("dev").send().await?, 200).await?["items"] == json!([]));
    denied(read_project().send().await?).await?;
    denied(
        h.request(
            &admin.token,
            Method::PUT,
            &format!("/api/v1{}", agent_url(&source)),
        )
        .json(&agent_request(&source, true, 0))
        .send()
        .await?,
    )
    .await?;
    response(agent(&source, true, 0).send().await?, 200).await?;
    response(agent(&source, true, 0).send().await?, 409).await?;
    response(agent(&provider, true, 0).send().await?, 200).await?;
    // Removing a change operation must not alert a reader. Confirm each
    // approval channel independently, including the remote preview requirement.
    let mut reads = spec.clone();
    reads["operations"]
        .as_array_mut()
        .unwrap()
        .retain(|op| op["method"] == "GET");
    let read_image = format!("sha256:{}", "5".repeat(64));
    sqlx::query("INSERT INTO app_builds(id,app_id,actor,request_id,source_commit,archive_hash,size_bytes,platform,status,image_id,version,shared_api)
        SELECT gen_random_uuid(),id,$1,gen_random_uuid(),repeat('5',40),repeat('5',64),1,'linux/amd64','succeeded',$2,'1.1.0',$3
        FROM apps WHERE id IN ('supplier','consumer')")
        .bind(&admin.id).bind(&read_image).bind(&reads).execute(&pool).await?;
    let remove_patch = async |app: &str| -> Result<Value> {
        let input = json!({"action":"deploy","imageId":read_image});
        let mut plan = response(review(app, "dev", input).send().await?, 200).await?;
        let api = plan["releaseImpact"]["sharedApi"].take();
        ensure!(api["removed"][0]["operation"] == "updateProbe");
        Ok(api)
    };
    response(
        approve(decision(&source, true, false, 4)).send().await?,
        200,
    )
    .await?;
    let read_only = remove_patch("supplier").await?;
    ensure!(
        read_only["removalMayAffectCallers"] == false
            && read_only["approvals"]["readApps"] == 1
            && read_only["approvals"]["writeApps"] == 0
    );
    response(approve(decision(&source, true, true, 5)).send().await?, 200).await?;
    ensure!(remove_patch("supplier").await?["removalMayAffectCallers"] == true);
    ensure!(remove_patch("consumer").await?["removalMayAffectCallers"] == false);

    let next = crate::shared_contract::compile(&json!({"openapi":"3.1.0","paths":{
        "/shared/v2/probe":{"get":{"operationId":"readProbe","responses":{"200":{"description":"Probe"}}},
        "patch":{"operationId":"updateProbe","responses":{"200":{"description":"Updated"},"409":{"description":"Changed"}}}},
        "/shared/v2/stock":{"get":{"operationId":"readStock","summary":"Stock","responses":{"200":{"description":"Stock"}}}}
    }}))?;
    let (candidate, image) = (Uuid::new_v4(), format!("sha256:{}", "7".repeat(64)));
    sqlx::query(
        "INSERT INTO releases(id,app_id,version,artifact_hash,manifest,image_id,shared_api)
        SELECT $1,app_id,'2.0.0',repeat('7',64),manifest,$3,$4 FROM releases WHERE id=$2",
    )
    .bind(candidate)
    .bind(provider.release)
    .bind(&image)
    .bind(&next)
    .execute(&pool)
    .await?;
    sqlx::query("INSERT INTO app_builds(id,app_id,actor,request_id,source_commit,archive_hash,size_bytes,platform,status,image_id,version,shared_api)
        VALUES($1,'supplier',$2,$1,repeat('7',40),repeat('7',64),1,'linux/amd64','succeeded',$3,'2.0.0',$4)")
        .bind(Uuid::new_v4()).bind(&admin.id).bind(&image).bind(&next).execute(&pool).await?;
    // Only an archive pinned by the publisher may supply the official update,
    // even when another successful build produced the same runtime image.
    sqlx::query("INSERT INTO official_apps(app_id,default_install) VALUES('supplier',false)")
        .execute(&pool)
        .await?;
    sqlx::query("INSERT INTO official_app_versions VALUES('supplier','2.0.0',repeat('7',40),repeat('7',64))")
        .execute(&pool).await?;
    sqlx::query("INSERT INTO app_builds(id,app_id,actor,request_id,source_commit,archive_hash,size_bytes,platform,status,image_id,version)
        VALUES($1,'supplier',$2,$1,repeat('6',40),repeat('6',64),1,'linux/amd64','succeeded',$3,'2.0.0')")
        .bind(Uuid::nil()).bind(&admin.id).bind(&image).execute(&pool).await?;
    for (environment, input, approvals) in [
        (
            "dev",
            json!({"action":"deploy","imageId":image}),
            json!({"apps":1,"readApps":1,"writeApps":1,"agent":true,"agentWrite":false}),
        ),
        (
            "prod",
            json!({"action":"promote","releaseId":candidate}),
            json!({"apps":0,"readApps":0,"writeApps":0,"agent":false,"agentWrite":false}),
        ),
    ] {
        let plan = response(review("supplier", environment, input).send().await?, 200).await?;
        ensure!(
            plan["releaseImpact"]["sharedApi"]
                == json!({"approvals":approvals,"removalMayAffectCallers": environment=="dev",
                "added":[{"method":"GET","path":"/shared/v2/stock","operation":"readStock","summary":"Stock"}],
                "changed":[{"method":"PATCH","path":"/shared/v2/probe","operation":"updateProbe","summary":null}],
                "removed":[{"method":"GET","path":"/common/v1/probe","operation":"readCommon","summary":null}]}),
            "unexpected {environment} changes: {}",
            plan["releaseImpact"]
        );
    }
    let unknown = json!({"action":"deploy","imageId":format!("sha256:{}", "8".repeat(64))});
    let unknown = response(review("supplier", "dev", unknown).send().await?, 200).await?;
    ensure!(unknown["canSubmit"] == false && unknown["releaseImpact"].get("sharedApi").is_none());
    let visible = response(find("dev").send().await?, 200).await?;
    let visible = visible["items"].as_array().context("missing operations")?;
    ensure!(
        visible.len() == 2
            && visible
                .iter()
                .all(|i| i["provider"] == json!(consumer_id) && i["method"] == "GET")
    );
    ensure!(response(find("prod").send().await?, 200).await?["items"] == json!([]));
    denied(
        read_op(supplier_id, provider.release, "readCommon")
            .send()
            .await?,
    )
    .await?;
    denied(
        read_op(consumer_id, source.release, "updateProbe")
            .send()
            .await?,
    )
    .await?;
    response(
        read_op(consumer_id, live.release, "readProbe")
            .send()
            .await?,
        409,
    )
    .await?;
    ensure!(response(read_project().send().await?, 200).await?["data"]["verified"] == true);
    let proof = source.proof()?;
    let via = |url: &str| h.request(&proof, Method::GET, url);
    for _ in 0..2 {
        response(via(&common).send().await?, 200).await?;
    }
    let forwarded = provider.last_identity()?;
    ensure!(forwarded["sub"] == reader.id && forwarded["delegation_token"].is_null());
    denied(via(&path).send().await?).await?;
    denied(
        via(&format!(
            "/api/v1/installations/{}/platform/directory",
            source.installation
        ))
        .send()
        .await?,
    )
    .await?;
    h.grant(&reader, &provider, "dev").await?;
    response(via(&path).send().await?, 200).await?;
    denied(write(&proof, &path).send().await?).await?;
    response(agent(&source, false, 1).send().await?, 200).await?;
    denied(via(&common).send().await?).await?;
    denied(read_project().send().await?).await?;
    response(agent(&source, true, 2).send().await?, 200).await?;
    denied(via(&common).send().await?).await?;
    response(read_project().send().await?, 200).await?;
    let current = source.proof()?;
    // The read client, local tools and REST cannot opt into confirmation.
    use crate::business::test_change;
    let arguments = json!({"requestId":Uuid::new_v4(),"target":{"environment":"dev","provider":consumer_id,
        "releaseId":source.release,"operation":"updateProbe"}});
    let request = json!({"name":"invoke_change","arguments":arguments});
    let attempt = |params: Value| test_change(&state, &reader.id, "session", params);
    let preview = || attempt(request.clone());
    let confirm = |state: &Value, accept: bool| {
        json!({"name":"invoke_change","arguments":arguments,
        "requestState":state["requestState"],"inputResponses":{"decision":{"action":"accept","content":{"confirm":true,"confirm_02":accept}}}})
    };
    let allow = |app: &App, read: bool, rev: i64| {
        console
            .request(Method::PUT, &agent_url(app))
            .json(&json!({"releaseId":app.release,"read":read,"write":true,"expectedRevision":rev}))
    };
    response(allow(&provider, true, 1).send().await?, 409).await?;
    response(allow(&source, false, 3).send().await?, 400).await?;
    ensure!(preview().await.unwrap_err().status == 403);
    response(allow(&source, true, 3).send().await?, 200).await?;
    let writable = remove_patch("consumer").await?;
    ensure!(
        writable["approvals"]["apps"] == 0
            && writable["approvals"]["agentWrite"] == true
            && writable["removalMayAffectCallers"] == true
    );
    response(
        business("invoke_change", arguments.clone()).send().await?,
        400,
    )
    .await?;
    let readonly = response(find("dev").send().await?, 200).await?;
    ensure!(
        readonly["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|op| op["method"] == "GET")
    );
    let status = attempt(json!({"name":"get_operation_status","arguments":arguments}))
        .await
        .unwrap();
    ensure!(status["structuredContent"]["status"] == "unconfirmed");
    let first = preview().await.unwrap();
    let prompt = &first["inputRequests"]["decision"]["params"];
    let header = prompt["message"].as_str().context("missing confirmation")?;
    ensure!(header.lines().count() <= 3 && header.contains("Part A"));
    let schema = &prompt["requestedSchema"];
    ensure!(schema["required"] == json!(["confirm", "confirm_02"]));
    for (key, pair) in [
        ("confirm", r#""A" → "B""#),
        ("confirm_02", r#""Draft" → "Ready""#),
    ] {
        let field = &schema["properties"][key];
        ensure!(
            field["default"] == false
                && field["description"]
                    .as_str()
                    .is_some_and(|s| s.contains(pair))
        );
    }
    let count = source.calls();
    let mut missing = confirm(&first, true);
    missing["inputResponses"]["decision"]["content"] = json!({"confirm":true});
    ensure!(attempt(missing.clone()).await.is_err());
    let state_tag = first["requestState"].as_str().context("missing state")?;
    missing["requestState"] = json!(state_tag.replacen("2.", "1.", 1));
    ensure!(attempt(missing).await.is_err() && source.calls() == count);
    let identity = source.last_identity()?;
    ensure!(identity["agent"]["change"]["phase"] == "preview" && identity["admin"] == false);
    let grant = confirm(&first, true);
    let mut swapped = grant.clone();
    swapped["arguments"]["requestId"] = json!(Uuid::new_v4());
    ensure!(attempt(swapped).await.is_err());
    ensure!(
        test_change(&state, &reader.id, "different", grant.clone())
            .await
            .is_err()
    );
    let skipped = attempt(confirm(&first, false)).await.unwrap();
    ensure!(skipped["structuredContent"]["status"] == "declined" && attempt(grant).await.is_err());
    ensure!(source.calls() == count);
    let stale = confirm(&preview().await.unwrap(), true);
    response(agent(&source, false, 4).send().await?, 200).await?;
    ensure!(attempt(stale.clone()).await.is_err());
    response(allow(&source, true, 5).send().await?, 200).await?;
    ensure!(attempt(stale).await.is_err());
    let expired = confirm(&preview().await.unwrap(), true);
    sqlx::query("UPDATE agent_confirmations SET expires_at=clock_timestamp()")
        .execute(&pool)
        .await?;
    ensure!(attempt(expired).await.is_err());
    let grant = confirm(&preview().await.unwrap(), true);
    let count = source.calls();
    let (one, two) = tokio::join!(attempt(grant.clone()), attempt(grant));
    ensure!(one.is_ok() != two.is_ok() && source.calls() == count + 1);
    ensure!(one.or(two).unwrap()["structuredContent"]["status"] == "applied");
    let changed = source.proof()?;
    response(h.request(&changed, Method::GET, &common).send().await?, 200).await?;
    denied(write(&changed, &path).send().await?).await?;
    // Reissue a fresh read token so that the last case tests CLI logout alone.
    response(read_project().send().await?, 200).await?;
    let current_after = source.proof()?;
    denied(h.request(&current, Method::GET, &common).send().await?).await?;
    sqlx::query("UPDATE cli_sessions SET revoked_at=now() WHERE id=$1")
        .bind(reader.session)
        .execute(&pool)
        .await?;
    denied(
        h.request(&current_after, Method::GET, &common)
            .send()
            .await?,
    )
    .await?;
    Ok(())
}
