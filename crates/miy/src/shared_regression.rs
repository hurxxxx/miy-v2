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
    let offered = h.read(&admin, &provider, provider.release).await?;
    let apps = offered["sharing"]["consumers"]
        .as_array()
        .context("no provider grants")?;
    ensure!(
        apps.len() == 1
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
    Ok(())
}
