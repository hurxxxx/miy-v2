//! Browser login with a loopback result. The tests act as both the CLI that
//! starts a login and the browser that approves it, often on "other computers".
use super::*;

struct Login {
    id: Uuid,
    client: Uuid,
    redirect: String,
    state: String,
    verifier: String,
}

/// What the approving browser receives. Only it ever sees this address.
struct Returned {
    address: String,
    values: Vec<(String, String)>,
}

impl Returned {
    fn value(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
    fn code(&self) -> Result<String> {
        Ok(self.value("code").context("no code returned")?.to_owned())
    }
}

impl Login {
    fn status_path(&self) -> String {
        format!("/api/v1/cli/authorizations/{}", self.id)
    }
    fn decision_path(&self) -> String {
        format!("{}/decision", self.status_path())
    }
    fn exchange(&self, code: &str) -> Value {
        json!({"grantType":"authorization_code","id":self.id,"clientId":self.client,
            "redirectUri":self.redirect,"code":code,"codeVerifier":self.verifier})
    }
}

impl Harness<'_> {
    async fn login(&self) -> Result<Login> {
        let (state, verifier) = (auth::random(), auth::random());
        let (client, redirect) = (Uuid::new_v4(), "http://127.0.0.1:49152/callback".to_owned());
        let value = private_response(
            self.request(Method::POST, "/auth/cli/authorize")
                .json(
                    &json!({"clientId":client,"clientName":"Isolated auth regression",
                    "redirectUri":redirect,"state":state,
                    "codeChallenge":crate::identity::code_challenge(&verifier)}),
                )
                .send()
                .await?,
            200,
        )
        .await?;
        let id: Uuid = string(&value, "id")?.parse()?;
        // The starter learns the page address and nothing to poll with.
        ensure!(
            value
                == json!({"id":id,"authorizationPath":format!("/cli/authorize/{id}"),"expiresIn":300}),
            "unexpected browser login start response"
        );
        Ok(Login {
            id,
            client,
            redirect,
            state,
            verifier,
        })
    }

    async fn decide(&self, browser: &Browser, login: &Login, decision: &str) -> Result<Returned> {
        let value = private_response(
            self.browser(Method::POST, &login.decision_path(), browser, true)
                .json(&json!({"decision":decision}))
                .send()
                .await?,
            200,
        )
        .await?;
        let url = url::Url::parse(&string(&value, "redirectUrl")?)?;
        ensure!(
            url.as_str().split('?').next() == Some(login.redirect.as_str()),
            "the result left the address fixed at the start"
        );
        let returned = Returned {
            values: url.query_pairs().into_owned().collect(),
            address: url.into(),
        };
        ensure!(
            returned.values.len() == 2 && returned.value("state") == Some(&login.state),
            "the result is not bound to this login"
        );
        Ok(returned)
    }

    async fn grant(&self, body: &Value) -> Result<Response> {
        Ok(self
            .request(Method::POST, "/auth/cli/token")
            .json(body)
            .send()
            .await?)
    }

    async fn login_status(&self, login: &Login) -> Result<String> {
        Ok(
            sqlx::query_scalar("SELECT status FROM cli_browser_authorizations WHERE id=$1")
                .bind(login.id)
                .fetch_one(&self.state.pool)
                .await?,
        )
    }

    async fn sessions(&self, client: Uuid) -> Result<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM cli_sessions WHERE client_id=$1")
                .bind(client)
                .fetch_one(&self.state.pool)
                .await?,
        )
    }
}

/// The reason the 0.5 one-click login was removed: someone starts a login on
/// their own computer and gets another person to approve the link.
async fn approving_a_strangers_link(h: &Harness<'_>, passed: &mut Vec<String>) -> Result<()> {
    let victim = h.user().await?;
    let login = h.login().await?;
    let returned = h.decide(&victim, &login, "approve").await?;
    let code = returned.code()?;
    // The code went to a loopback address, which is the victim's own computer.
    ensure!(
        returned.address.starts_with("http://127.0.0.1:49152/"),
        "an approval result left the approving computer"
    );
    // The starter knows every value of its own request and tries all of them.
    let guesses = [
        login.exchange(&format!("miy_code_{}", auth::random())),
        login.exchange(&login.state),
        login.exchange(&login.verifier),
        login.exchange(&login.id.to_string()),
        json!({"grantType":"device_code","id":login.id,"deviceCode":format!("miy_device_{}",login.verifier)}),
        json!({"grantType":"device_code","id":login.id,"deviceCode":format!("miy_device_{}",login.state)}),
    ];
    for guess in &guesses {
        error(h.grant(guess).await?, 400, "invalid_grant").await?;
    }
    // Nothing the starter can ask reveals the decision, the account or the code.
    for request in [
        h.request(Method::GET, &login.status_path()),
        h.request(
            Method::GET,
            &format!("/api/v1/cli-authorizations/{}", login.id),
        ),
        h.request(Method::GET, &format!("/api/v1/cli/devices/{}", login.id)),
        h.request(Method::POST, &login.decision_path())
            .json(&json!({"decision":"approve"})),
    ] {
        let reply = request.send().await?;
        ensure!(
            matches!(reply.status().as_u16(), 401 | 403),
            "a starter without a console session read an approval"
        );
        let body = reply.text().await?;
        ensure!(
            !body.contains(&code) && !body.contains(&victim.user),
            "a refusal revealed the approval"
        );
    }
    // Signed in with their own account, the starter still cannot see it.
    let starter = h.user().await?;
    error(
        h.browser(Method::GET, &login.status_path(), &starter, false)
            .send()
            .await?,
        404,
        "not_found",
    )
    .await?;
    error(
        h.browser(Method::POST, &login.decision_path(), &starter, true)
            .json(&json!({"decision":"approve"}))
            .send()
            .await?,
        409,
        "login_request_expired_or_decided",
    )
    .await?;
    ensure!(
        h.sessions(login.client).await? == 0
            && sqlx::query_scalar::<_, i64>("SELECT count(*) FROM cli_sessions WHERE user_id=$1")
                .bind(&victim.user)
                .fetch_one(&h.state.pool)
                .await?
                == 0,
        "approving a stranger's link opened a session"
    );
    // A program on the victim's computer that receives the code lacks the
    // verifier. Trying it ends the approval instead of leaving it open.
    let mut stolen = login.exchange(&code);
    stolen["codeVerifier"] = json!(auth::random());
    error(h.grant(&stolen).await?, 400, "invalid_grant").await?;
    error(h.grant(&login.exchange(&code)).await?, 400, "invalid_grant").await?;
    ensure!(
        h.login_status(&login).await? == "denied" && h.sessions(login.client).await? == 0,
        "a code presented without its verifier stayed usable"
    );
    passed.push("approving another person's browser login link gives the starter no session, code or account".into());
    Ok(())
}

async fn start_and_decision_boundaries(h: &Harness<'_>, passed: &mut Vec<String>) -> Result<()> {
    let start = |change: &dyn Fn(&mut Value)| {
        let mut body = json!({"clientId":Uuid::new_v4(),"redirectUri":"http://127.0.0.1:49152/callback",
            "state":auth::random(),"codeChallenge":crate::identity::code_challenge(&auth::random())});
        change(&mut body);
        h.request(Method::POST, "/auth/cli/authorize").json(&body)
    };
    for redirect in [
        "http://localhost:49152/callback",
        "http://192.168.0.10:49152/callback",
        "https://attacker.example/callback",
        "http://127.0.0.1:49152/callback?next=https://attacker.example",
    ] {
        error(
            start(&|body| body["redirectUri"] = json!(redirect))
                .send()
                .await?,
            400,
            "invalid_redirect_uri",
        )
        .await?;
    }
    for field in ["state", "codeChallenge"] {
        error(
            start(&|body| body[field] = json!("short")).send().await?,
            400,
            "invalid_login_binding",
        )
        .await?;
    }
    for change in [
        (|body| {
            body.as_object_mut().unwrap().remove("codeChallenge");
        }) as fn(&mut Value),
        |body| body["codeChallengeMethod"] = json!("plain"),
    ] {
        ensure!(
            start(&change).send().await?.status().is_client_error(),
            "a login started without PKCE S256"
        );
    }
    error(
        start(&|_| {})
            .header("origin", &h.state.auth.origin)
            .send()
            .await?,
        403,
        "forbidden",
    )
    .await?;

    let browser = h.user().await?;
    let login = h.login().await?;
    let status = private_response(
        h.browser(Method::GET, &login.status_path(), &browser, false)
            .send()
            .await?,
        200,
    )
    .await?;
    let text = status.to_string();
    ensure!(
        status["status"] == "pending"
            && status["clientName"] == "Isolated auth regression"
            && ![&login.state, &login.verifier, &login.redirect]
                .iter()
                .any(|secret| text.contains(secret.as_str())),
        "the approval page metadata is wrong or exposes the login binding"
    );
    let approve = json!({"decision":"approve"});
    let post = |browser: &Browser, csrf| {
        h.browser(Method::POST, &login.decision_path(), browser, csrf)
            .json(&approve)
    };
    error(post(&browser, false).send().await?, 403, "forbidden").await?;
    error(
        post(&browser, false)
            .header("x-miy-csrf", "incorrect")
            .send()
            .await?,
        403,
        "forbidden",
    )
    .await?;
    let cookie = format!(
        "{}={}",
        h.state
            .auth
            .cookie_name(auth::BrowserPurpose::Console, "development"),
        browser.cookie
    );
    error(
        h.request(Method::POST, &login.decision_path())
            .header("cookie", cookie)
            .header("x-miy-csrf", &browser.csrf)
            .header("origin", "https://foreign.invalid")
            .json(&approve)
            .send()
            .await?,
        403,
        "forbidden",
    )
    .await?;
    let bearer = h.issue(&browser).await?;
    for method in [Method::GET, Method::POST] {
        let path = if method == Method::GET {
            login.status_path()
        } else {
            login.decision_path()
        };
        error(
            h.request(method, &path)
                .bearer_auth(&bearer.access)
                .json(&approve)
                .send()
                .await?,
            403,
            "forbidden",
        )
        .await?;
    }
    ensure!(
        h.login_status(&login).await? == "pending",
        "a refused decision changed the login"
    );

    // Only a direct console session passes the identity provider's time on, and
    // a portal session cannot decide at all.
    let (signed_in, headers, mut principal) = console_sign_in(h, &browser).await?;
    let submit = |p| -> Result<_> {
        Ok(crate::auth_sessions::decide_browser(
            axum::extract::State(h.state.clone()),
            axum::Extension(p),
            axum::extract::Path(login.id),
            headers.clone(),
            axum::Json(serde_json::from_value(approve.clone())?),
        ))
    };
    principal.browser_purpose = Some(auth::BrowserPurpose::Portal);
    ensure!(
        matches!(submit(principal.clone())?.await, Err(e) if e.status.as_u16() == 403),
        "portal session was accepted for browser login approval"
    );
    principal.browser_purpose = Some(auth::BrowserPurpose::Console);
    let approved = match submit(principal)?.await {
        Ok(response) => axum::body::to_bytes(response.into_body(), 16 * 1024).await?,
        Err(_) => anyhow::bail!("verified console approval failed"),
    };
    let redirect = string(&serde_json::from_slice(&approved)?, "redirectUrl")?;
    let code = url::Url::parse(&redirect)?
        .query_pairs()
        .find(|(name, _)| name == "code")
        .context("no code returned")?
        .1
        .into_owned();
    let stored: (Option<String>, i64) = sqlx::query_as(
        "SELECT code_hash,ceil(EXTRACT(epoch FROM expires_at-clock_timestamp()))::bigint
         FROM cli_browser_authorizations WHERE id=$1",
    )
    .bind(login.id)
    .fetch_one(&h.state.pool)
    .await?;
    ensure!(
        stored.0 == Some(hash(&code)) && (1..=60).contains(&stored.1),
        "the code is stored in clear or lives longer than a minute"
    );
    let session = tokens(private_response(h.grant(&login.exchange(&code)).await?, 200).await?)?;
    h.active(&session).await?;
    let verified: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT verified_at FROM cli_sessions WHERE id=$1")
            .bind(session.session)
            .fetch_one(&h.state.pool)
            .await?;
    ensure!(
        session.user == browser.user && verified == Some(signed_in),
        "the session lost its account or original console sign-in time"
    );
    // A development sign-in cannot attest an identity provider check.
    let local = h.login().await?;
    let code = h.decide(&browser, &local, "approve").await?.code()?;
    let session = tokens(private_response(h.grant(&local.exchange(&code)).await?, 200).await?)?;
    ensure!(
        sqlx::query_scalar::<_, bool>("SELECT verified_at IS NULL FROM cli_sessions WHERE id=$1")
            .bind(session.session)
            .fetch_one(&h.state.pool)
            .await?,
        "development approval attested a console sign-in"
    );
    passed.push("browser login starts only with S256 and a loopback callback; console CSRF/origin/purpose and sign-in time hold".into());
    Ok(())
}

async fn one_use_bound_codes(h: &Harness<'_>, passed: &mut Vec<String>) -> Result<()> {
    let browser = h.user().await?;
    // Every part of the binding is required, and a wrong one burns the code.
    for (field, wrong) in [
        ("redirectUri", json!("http://127.0.0.1:49153/callback")),
        ("redirectUri", json!("http://[::1]:49152/callback")),
        ("clientId", json!(Uuid::new_v4())),
        ("codeVerifier", json!(auth::random())),
    ] {
        let login = h.login().await?;
        let code = h.decide(&browser, &login, "approve").await?.code()?;
        let mut body = login.exchange(&code);
        body[field] = wrong;
        error(h.grant(&body).await?, 400, "invalid_grant").await?;
        error(h.grant(&login.exchange(&code)).await?, 400, "invalid_grant").await?;
        ensure!(
            h.sessions(login.client).await? == 0,
            "a mismatched {field} opened a session"
        );
    }
    // A code belongs to one login request. Another request does not burn it.
    let (login, other) = (h.login().await?, h.login().await?);
    let code = h.decide(&browser, &login, "approve").await?.code()?;
    error(h.grant(&other.exchange(&code)).await?, 400, "invalid_grant").await?;
    let body = login.exchange(&code);
    let (left, right) = tokio::join!(h.grant(&body), h.grant(&body));
    let (left, right) = (left?, right?);
    let (winner, loser) = if left.status().is_success() {
        (left, right)
    } else {
        (right, left)
    };
    let issued = tokens(private_response(winner, 200).await?)?;
    error(loser, 400, "invalid_grant").await?;
    error(h.grant(&body).await?, 400, "invalid_grant").await?;
    h.active(&issued).await?;
    ensure!(
        h.sessions(login.client).await? == 1 && h.login_status(&login).await? == "consumed",
        "a code opened more than one session"
    );
    // The result is an ordinary CLI session with rotating refresh tokens.
    let rotated = tokens(private_response(h.refresh(&issued.refresh).await?, 200).await?)?;
    ensure!(
        rotated.session == issued.session && rotated.expires == issued.expires,
        "refresh changed the session or its absolute expiry"
    );
    error(
        h.refresh(&issued.refresh).await?,
        401,
        "refresh_reuse_detected",
    )
    .await?;
    error(h.me(&rotated.access).await?, 401, "unauthorized").await?;
    passed.push("a browser login code works once, with its own request, client, callback and verifier; concurrent use opens one session".into());
    Ok(())
}

async fn denial_expiry_and_sign_out(h: &Harness<'_>, passed: &mut Vec<String>) -> Result<()> {
    let browser = h.user().await?;
    let denied = h.login().await?;
    let returned = h.decide(&browser, &denied, "deny").await?;
    ensure!(
        returned.value("error") == Some("access_denied") && returned.value("code").is_none(),
        "a refusal returned a code"
    );
    let decide = |login: &Login| {
        h.browser(Method::POST, &login.decision_path(), &browser, true)
            .json(&json!({"decision":"approve"}))
    };
    error(
        decide(&denied).send().await?,
        409,
        "login_request_expired_or_decided",
    )
    .await?;
    let age = "UPDATE cli_browser_authorizations SET created_at=created_at-interval '6 minutes',expires_at=expires_at-interval '6 minutes' WHERE id=$1";
    let expired = h.login().await?;
    sqlx::query(age)
        .bind(expired.id)
        .execute(&h.state.pool)
        .await?;
    error(
        decide(&expired).send().await?,
        409,
        "login_request_expired_or_decided",
    )
    .await?;
    let late = h.login().await?;
    let code = h.decide(&browser, &late, "approve").await?.code()?;
    sqlx::query(age)
        .bind(late.id)
        .execute(&h.state.pool)
        .await?;
    error(h.grant(&late.exchange(&code)).await?, 400, "expired_token").await?;

    // Signing out everywhere or disabling the account ends an unused approval.
    let signed_out = h.login().await?;
    let code = h.decide(&browser, &signed_out, "approve").await?.code()?;
    sqlx::query("UPDATE users SET browser_login_after=clock_timestamp() WHERE id=$1")
        .bind(&browser.user)
        .execute(&h.state.pool)
        .await?;
    error(
        h.grant(&signed_out.exchange(&code)).await?,
        400,
        "invalid_grant",
    )
    .await?;
    let other = h.user().await?;
    let disabled = h.login().await?;
    let code = h.decide(&other, &disabled, "approve").await?.code()?;
    for enabled in [false, true] {
        sqlx::query("UPDATE users SET enabled=$2 WHERE id=$1")
            .bind(&other.user)
            .bind(enabled)
            .execute(&h.state.pool)
            .await?;
        let reply = h.grant(&disabled.exchange(&code)).await?;
        if enabled {
            error(reply, 400, "invalid_grant").await?;
        } else {
            error(reply, 403, "user_disabled").await?;
        }
    }
    for login in [&denied, &expired, &late, &signed_out, &disabled] {
        ensure!(
            h.sessions(login.client).await? == 0,
            "an ended browser login opened a session"
        );
    }
    passed.push(
        "refused, expired, signed-out and disabled browser logins never open a session".into(),
    );
    Ok(())
}

pub(super) async fn run(h: &Harness<'_>, passed: &mut Vec<String>) -> Result<()> {
    approving_a_strangers_link(h, passed)
        .await
        .context("stranger's link")?;
    start_and_decision_boundaries(h, passed)
        .await
        .context("start and decision")?;
    one_use_bound_codes(h, passed)
        .await
        .context("code binding")?;
    denial_expiry_and_sign_out(h, passed)
        .await
        .context("denial and expiry")
}
