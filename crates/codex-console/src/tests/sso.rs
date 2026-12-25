use super::*;

fn read_cookie(response: &Response, key: &str) -> String {
    let line = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .find(|v| v.starts_with(&format!("{key}=")))
        .expect("expected browser cookie");
    assert!(line.contains("; Path=/; Secure; HttpOnly; SameSite=Lax;"));
    line.split(';').next().unwrap().to_string()
}

fn browser(cookies: &[&str]) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(header::COOKIE, cookies.join("; ").parse().unwrap());
    h.insert(header::ORIGIN, "https://codex.example".parse().unwrap());
    h
}

async fn begin(app: &Shared, silent: bool, headers: HeaderMap) -> (String, String) {
    let r = login(
        State(app.clone()),
        headers,
        Query(LoginOptions {
            prompt: silent.then(|| "none".into()),
        }),
    )
    .await
    .unwrap();
    let url = url::Url::parse(r.headers()[header::LOCATION].to_str().unwrap()).unwrap();
    let params = url.query_pairs().collect::<BTreeMap<_, _>>();
    assert_eq!(
        params.get("prompt").map(|p| p.as_ref()),
        silent.then_some("none")
    );
    assert_eq!(
        params["redirect_uri"],
        "https://codex.example/auth/callback"
    );
    assert_eq!(params["code_challenge_method"], "S256");
    let state = params["state"].to_string();
    let key = flow_cookie(&state);
    (state, read_cookie(&r, &key))
}

fn response(state: &str, code: Option<&str>, error: Option<&str>) -> Query<Callback> {
    Query(Callback {
        state: state.into(),
        code: code.map(str::to_owned),
        error: error.map(str::to_owned),
    })
}

#[tokio::test]
async fn each_check_is_one_use_and_independent_of_interactive_login() -> Result<()> {
    let (app, dir, ..) = test_app("https://id.example").await?;
    let (manual, other) = begin(&app, false, HeaderMap::new()).await;
    let (a, first) = begin(&app, true, HeaderMap::new()).await;
    let (b, second) = begin(&app, true, browser(&[&other, &first])).await;
    assert_ne!(flow_cookie(&a), flow_cookie(&b));
    let wrong = callback(
        State(app.clone()),
        browser(&[&second]),
        response(&a, None, Some("login_required")),
    )
    .await;
    assert_eq!(wrong.unwrap_err(), denied());
    let all = browser(&[&other, &first, &second]);
    for (state, error) in [(&b, "interaction_required"), (&a, "login_required")] {
        let r = callback(
            State(app.clone()),
            all.clone(),
            response(state, None, Some(error)),
        )
        .await
        .unwrap();
        assert_eq!(r.headers()[header::LOCATION], "/?login=checked");
        assert_eq!(
            read_cookie(&r, &flow_cookie(state)),
            format!("{}=", flow_cookie(state))
        );
        assert_eq!(r.headers().get_all(header::SET_COOKIE).iter().count(), 1);
        let replay = callback(
            State(app.clone()),
            all.clone(),
            response(state, None, Some(error)),
        )
        .await;
        assert_eq!(replay.unwrap_err(), denied());
    }
    let left: String = sqlx::query_scalar("SELECT state FROM flows")
        .fetch_one(&app.db)
        .await?;
    assert_eq!(left, manual);
    let failure = callback(
        State(app.clone()),
        all,
        response(&manual, None, Some("login_required")),
    )
    .await;
    assert_eq!(failure.unwrap_err(), denied());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sessions")
            .fetch_one(&app.db)
            .await?,
        0
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[tokio::test]
async fn existing_identity_requires_console_permission_and_logout_pauses_automatic_access()
-> Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let (app, dir, alice, _) = test_app(&format!("http://{}", listener.local_addr()?)).await?;
    let identity = alice.clone();
    let oidc = Router::new()
        .route(
            "/protocol/openid-connect/token",
            post(|| async { Json(json!({"id_token":"fixture"})) }),
        )
        .route(
            "/auth/codex/bind",
            post(move |Json(data): Json<Value>| async move {
                assert_eq!(data["token"], "fixture");
                assert_eq!(data["nonce"].as_str().unwrap().len(), 64);
                Json(json!({"subject":identity}))
            }),
        )
        .route(
            "/auth/codex/check",
            post(|| async { StatusCode::NO_CONTENT }),
        );
    let provider = tokio::spawn(async move { axum::serve(listener, oidc).await.unwrap() });
    let (state, flow) = begin(&app, true, HeaderMap::new()).await;
    std::fs::write(&app.cfg.allowlist, b"[]")?;
    let rejected = callback(
        State(app.clone()),
        browser(&[&flow]),
        response(&state, Some("code"), None),
    )
    .await
    .unwrap();
    assert_eq!(rejected.headers()[header::LOCATION], "/?login=denied");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sessions")
            .fetch_one(&app.db)
            .await?,
        0
    );
    std::fs::write(&app.cfg.allowlist, serde_json::to_vec(&[&alice])?)?;
    let (state, flow) = begin(&app, true, HeaderMap::new()).await;
    let r = callback(
        State(app.clone()),
        browser(&[&flow]),
        response(&state, Some("code"), None),
    )
    .await
    .unwrap();
    assert_eq!(r.headers()[header::LOCATION], "/?login=checked");
    let token = read_cookie(&r, "__Host-miycodex");
    let h = browser(&[&token]);
    assert_eq!(subject(&app, &h).await.unwrap(), alice);
    let (pending, pending_cookie) = begin(&app, true, HeaderMap::new()).await;
    let out = logout(State(app.clone()), h.clone()).await.unwrap();
    assert!(subject(&app, &h).await.is_err());
    let marker = read_cookie(&out, SIGNED_OUT);
    let no_check = login(
        State(app.clone()),
        browser(&[&marker]),
        Query(LoginOptions {
            prompt: Some("none".into()),
        }),
    )
    .await
    .unwrap();
    assert_eq!(no_check.headers()[header::LOCATION], "/?login=signed-out");
    let late = callback(
        State(app.clone()),
        browser(&[&marker, &pending_cookie]),
        response(&pending, Some("code"), None),
    )
    .await
    .unwrap();
    assert_eq!(late.headers()[header::LOCATION], "/?login=signed-out");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sessions")
            .fetch_one(&app.db)
            .await?,
        0
    );
    let (manual, cookie) = begin(&app, false, browser(&[&marker])).await;
    let back = callback(
        State(app.clone()),
        browser(&[&marker, &cookie]),
        response(&manual, Some("code"), None),
    )
    .await
    .unwrap();
    assert_eq!(read_cookie(&back, SIGNED_OUT), format!("{SIGNED_OUT}="));
    assert_eq!(
        subject(&app, &browser(&[&read_cookie(&back, "__Host-miycodex")]))
            .await
            .unwrap(),
        alice
    );
    provider.abort();
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[tokio::test]
async fn an_ended_sign_in_returns_to_the_form_only_once_the_provider_agrees() -> Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let (app, dir, ..) = test_app(&format!("http://{}", listener.local_addr()?)).await?;
    // Core's answer to the binding, then the provider's to the sign-out.
    let answers = Arc::new(std::sync::Mutex::new((401u16, "", 204u16)));
    let (core, provider) = (answers.clone(), answers.clone());
    let router = Router::new()
        .route(
            "/protocol/openid-connect/token",
            post(|| async { Json(json!({"id_token":"fixture","refresh_token":"renew"})) }),
        )
        .route(
            "/auth/codex/bind",
            post(move || async move {
                let (status, code, _) = *core.lock().unwrap();
                let body = Json(json!({"error":{"code":code}}));
                (StatusCode::from_u16(status).unwrap(), body)
            }),
        )
        .route(
            "/protocol/openid-connect/logout",
            post(
                move |axum::Form(form): axum::Form<BTreeMap<String, String>>| async move {
                    assert_eq!(form["client_id"], "test-client");
                    assert_eq!(form["refresh_token"], "renew");
                    StatusCode::from_u16(provider.lock().unwrap().2).unwrap()
                },
            ),
        );
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let ended = "sso_session_ended";
    for (bind, code, end, silent, expected) in [
        (401, ended, 204, false, Some("/auth/login")),
        (401, ended, 204, true, Some("/?login=checked")),
        // Without a confirmation the same sign-in would come straight back.
        (401, ended, 400, false, None),
        (401, ended, 400, true, Some("/?login=denied")),
        // Another reason would only repeat behind a new sign-in form.
        (401, "unauthorized", 204, false, None),
        (401, "unauthorized", 204, true, Some("/?login=denied")),
        (403, "forbidden", 204, false, None),
        (403, "forbidden", 204, true, Some("/?login=denied")),
    ] {
        *answers.lock().unwrap() = (bind, code, end);
        let (state, flow) = begin(&app, silent, HeaderMap::new()).await;
        let result = callback(
            State(app.clone()),
            browser(&[&flow]),
            response(&state, Some("code"), None),
        )
        .await;
        match expected {
            Some(target) => {
                let r = result.unwrap();
                assert_eq!(r.headers()[header::LOCATION], target);
                let cookies = r.headers().get_all(header::SET_COOKIE).iter().count();
                assert_eq!(cookies, 1, "only the used flow is cleared");
            }
            None => assert_eq!(result.unwrap_err(), denied()),
        }
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sessions")
            .fetch_one(&app.db)
            .await?,
        0
    );
    server.abort();
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
