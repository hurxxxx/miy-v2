//! The CLI side of a browser login: one loopback address that receives the
//! approval result (RFC 8252), and the reasons to use a device code instead.
use serde::Serialize;
use std::{
    io::ErrorKind,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};

const REQUEST_LIMIT: usize = 16 * 1024;
const REQUEST_TIME: Duration = Duration::from_secs(10);
const CONNECTIONS: usize = 32;

/// Why this login uses a device code. Reported so that an agent can explain it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DeviceCodeReason {
    Requested,
    RemoteSession,
    IsolatedEnvironment,
    NoDisplay,
    LoopbackUnavailable,
    BrowserUnavailable,
    ServerUnsupported,
}

/// A browser on this computer cannot reach this process, or none can open.
/// `set` reports a non-empty environment variable and `exists` a path.
fn separate_browser(
    linux: bool,
    set: impl Fn(&str) -> bool,
    exists: impl Fn(&str) -> bool,
) -> Option<DeviceCodeReason> {
    let any = |names: &[&str]| names.iter().any(|name| set(name));
    if any(&["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]) {
        return Some(DeviceCodeReason::RemoteSession);
    }
    // WSL has its own network. Its loopback is not always the Windows browser's.
    if any(&[
        "CODESPACES",
        "REMOTE_CONTAINERS",
        "GITPOD_WORKSPACE_ID",
        "KUBERNETES_SERVICE_HOST",
        "WSL_DISTRO_NAME",
        "container",
    ]) || (linux && (exists("/.dockerenv") || exists("/run/.containerenv")))
    {
        return Some(DeviceCodeReason::IsolatedEnvironment);
    }
    (linux && !any(&["DISPLAY", "WAYLAND_DISPLAY"])).then_some(DeviceCodeReason::NoDisplay)
}

pub(crate) fn environment() -> Option<DeviceCodeReason> {
    separate_browser(
        cfg!(target_os = "linux"),
        |name| std::env::var_os(name).is_some_and(|value| !value.is_empty()),
        |path| Path::new(path).exists(),
    )
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Decision {
    Approved(String),
    Denied,
}

/// The browser request that carried the decision. It stays open until the login
/// has really finished, so the page shows the result and not only the approval.
pub(crate) struct Browser(TcpStream);

pub(crate) struct Loopback {
    listener: TcpListener,
    address: SocketAddr,
}

impl Loopback {
    /// The OS picks a free port, so another program's port cannot be a conflict.
    pub(crate) async fn bind() -> Option<Self> {
        Self::first_usable(&[
            (IpAddr::V4(Ipv4Addr::LOCALHOST), 0).into(),
            (IpAddr::V6(Ipv6Addr::LOCALHOST), 0).into(),
        ])
        .await
    }

    async fn first_usable(addresses: &[SocketAddr]) -> Option<Self> {
        for address in addresses {
            if let Ok(listener) = TcpListener::bind(address).await
                && let Ok(address) = listener.local_addr()
                && reachable(&listener, address).await
            {
                return Some(Self { listener, address });
            }
        }
        None
    }

    pub(crate) fn redirect_uri(&self) -> String {
        format!("http://{}/callback", self.address)
    }

    /// Wait for the decision on the login identified by `state`. Anything else,
    /// including another login's result, is refused without ending the wait.
    pub(crate) async fn decision(&self, state: &str) -> (Decision, Browser) {
        // Browsers open spare connections without sending a request, so one
        // silent connection must not hold up the real one.
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept(), if connections.len() < CONNECTIONS => match accepted {
                    Ok((stream, _)) => {
                        connections.spawn(receive(stream, self.address.to_string(), state.to_owned()));
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                },
                Some(finished) = connections.join_next() => {
                    if let Ok(Some(found)) = finished {
                        return found;
                    }
                }
            }
        }
    }
}

/// A sandbox can allow listening and still drop every incoming connection.
async fn reachable(listener: &TcpListener, address: SocketAddr) -> bool {
    timeout(Duration::from_secs(2), async {
        let (client, server) = tokio::join!(TcpStream::connect(address), listener.accept());
        client.is_ok() && server.is_ok()
    })
    .await
    .unwrap_or(false)
}

async fn receive(
    mut stream: TcpStream,
    host: String,
    state: String,
) -> Option<(Decision, Browser)> {
    let request = timeout(REQUEST_TIME, head(&mut stream)).await.ok()??;
    match decision(&request, &host, &state) {
        Ok(decision) => Some((decision, Browser(stream))),
        Err(status) => {
            page(
                &mut stream,
                status,
                "이 컴퓨터에서 기다리는 로그인의 승인 결과가 아닙니다. 코딩 도구나 터미널에서 로그인을 다시 시작하세요.",
                "This is not the result of the sign-in waiting on this computer. Start the sign-in again from your coding tool or terminal.",
            )
            .await;
            None
        }
    }
}

async fn head(stream: &mut TcpStream) -> Option<String> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 2048];
    while !bytes.windows(4).any(|end| end == b"\r\n\r\n") {
        match stream.read(&mut chunk).await {
            Ok(0) => return None,
            Ok(read) => bytes.extend_from_slice(&chunk[..read]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
        if bytes.len() > REQUEST_LIMIT {
            return None;
        }
    }
    String::from_utf8(bytes).ok()
}

/// Accept only the exact callback of this login. The Host check keeps a web page
/// from reaching this address under its own name.
fn decision(request: &str, host: &str, state: &str) -> Result<Decision, &'static str> {
    const REFUSED: &str = "400 Bad Request";
    const MISSING: &str = "404 Not Found";
    let mut lines = request.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some("GET"), Some(target), Some(version), None) =
        (first.next(), first.next(), first.next(), first.next())
    else {
        return Err(REFUSED);
    };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/callback" {
        return Err(MISSING);
    }
    let hosts: Vec<_> = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("host"))
        .map(|(_, value)| value.trim())
        .collect();
    if !version.starts_with("HTTP/1.") || hosts != [host] {
        return Err(REFUSED);
    }
    let mut query: Vec<_> = url::form_urlencoded::parse(query.as_bytes()).collect();
    query.sort();
    match query
        .iter()
        .map(|(name, value)| (name.as_ref(), value.as_ref()))
        .collect::<Vec<_>>()[..]
    {
        [("code", code), ("state", given)] if given == state && valid_code(code) => {
            Ok(Decision::Approved(code.to_owned()))
        }
        [("error", "access_denied"), ("state", given)] if given == state => Ok(Decision::Denied),
        _ => Err(REFUSED),
    }
}

fn valid_code(value: &str) -> bool {
    value.strip_prefix("miy_code_").is_some_and(|code| {
        (32..=128).contains(&code.len())
            && code
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    })
}

impl Browser {
    /// Return to the approval page, which reads the final state from the server.
    /// This also removes the used code from the address bar.
    pub(crate) async fn return_to(mut self, url: &str) {
        send(
            &mut self.0,
            "303 See Other",
            &format!("Location: {url}\r\n"),
            "",
        )
        .await;
    }

    pub(crate) async fn failed(mut self) {
        page(
            &mut self.0,
            "200 OK",
            "승인했지만 연결을 마치지 못했습니다. 코딩 도구나 터미널에 표시된 안내를 확인하세요.",
            "The sign-in was approved but could not be completed. Check the message in your coding tool or terminal.",
        )
        .await;
    }
}

async fn page(stream: &mut TcpStream, status: &str, korean: &str, english: &str) {
    let body = format!(
        "<!doctype html><html lang=\"ko\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>MIY CLI</title><p>{korean}</p><p lang=\"en\">{english}</p></html>"
    );
    send(stream, status, "", &body).await;
}

async fn send(stream: &mut TcpStream, status: &str, headers: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; frame-ancestors 'none'\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    // The login result does not depend on the browser still being there.
    let _ = timeout(Duration::from_secs(5), async {
        stream.write_all(response.as_bytes()).await?;
        stream.shutdown().await
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "127.0.0.1:49152";
    const STATE: &str = "state-of-this-login";

    fn code() -> String {
        format!("miy_code_{}", "c".repeat(43))
    }

    fn request(target: &str, host: &str) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: {host}\r\nAccept: */*\r\n\r\n")
    }

    #[test]
    fn only_this_logins_exact_callback_is_a_decision() {
        let code = code();
        let accepted = format!("/callback?code={code}&state={STATE}");
        assert_eq!(
            decision(&request(&accepted, HOST), HOST, STATE),
            Ok(Decision::Approved(code.clone()))
        );
        assert_eq!(
            decision(
                &request(
                    &format!("/callback?error=access_denied&state={STATE}"),
                    HOST
                ),
                HOST,
                STATE
            ),
            Ok(Decision::Denied)
        );
        for refused in [
            format!("/callback?code={code}&state=another-login"),
            format!("/callback?code={code}"),
            format!("/callback?state={STATE}"),
            format!("/callback?code=miy_access_{}&state={STATE}", "c".repeat(43)),
            format!("/callback?code={code}&code={code}&state={STATE}"),
            format!("/callback?code={code}&state={STATE}&state=another-login"),
            format!("/callback?code={code}&error=access_denied&state={STATE}"),
            format!("/callback?error=server_error&state={STATE}"),
            "/callback?error=access_denied&state=another-login".into(),
            "/callback".into(),
            "/favicon.ico".into(),
            format!("/callback/?code={code}&state={STATE}"),
            format!("http://{HOST}{accepted}"),
        ] {
            assert!(
                decision(&request(&refused, HOST), HOST, STATE).is_err(),
                "{refused}"
            );
        }
        for host in ["localhost:49152", "127.0.0.1", "attacker.example:49152", ""] {
            assert!(
                decision(&request(&accepted, host), HOST, STATE).is_err(),
                "{host}"
            );
        }
        let post = request(&accepted, HOST).replacen("GET", "POST", 1);
        assert!(decision(&post, HOST, STATE).is_err());
        let two_hosts =
            request(&accepted, HOST).replacen("Accept: */*", "Host: attacker.example", 1);
        assert!(decision(&two_hosts, HOST, STATE).is_err());
    }

    async fn exchange(address: SocketAddr, text: &str) -> String {
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream.write_all(text.as_bytes()).await.unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).await.unwrap();
        reply
    }

    #[tokio::test]
    async fn another_logins_result_or_a_silent_connection_does_not_end_the_wait() {
        let loopback = Loopback::bind().await.unwrap();
        let (address, host) = (loopback.address, loopback.address.to_string());
        let waiting = tokio::spawn(async move {
            let (decision, browser) = loopback.decision(STATE).await;
            browser
                .return_to("https://portal.example/cli/authorize/id")
                .await;
            decision
        });
        let _silent = TcpStream::connect(address).await.unwrap();
        let code = code();
        let foreign = exchange(
            address,
            &request(&format!("/callback?code={code}&state=another-login"), &host),
        )
        .await;
        assert!(foreign.starts_with("HTTP/1.1 400 "));
        assert!(!foreign.contains(&code));
        assert!(
            exchange(address, &request("/favicon.ico", &host))
                .await
                .starts_with("HTTP/1.1 404 ")
        );
        assert!(!waiting.is_finished());
        let reply = exchange(
            address,
            &request(&format!("/callback?code={code}&state={STATE}"), &host),
        )
        .await;
        assert!(reply.starts_with("HTTP/1.1 303 "));
        assert!(reply.contains("\r\nLocation: https://portal.example/cli/authorize/id\r\n"));
        assert!(reply.contains("\r\nCache-Control: no-store\r\n") && !reply.contains(&code));
        assert_eq!(waiting.await.unwrap(), Decision::Approved(code));
    }

    #[tokio::test]
    async fn simultaneous_logins_get_their_own_address_and_a_taken_port_is_skipped() {
        let (first, second) = tokio::join!(Loopback::bind(), Loopback::bind());
        let (first, second) = (first.unwrap(), second.unwrap());
        assert_ne!(first.redirect_uri(), second.redirect_uri());
        assert!(first.address.ip().is_loopback());
        let free = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let used = first.address;
        let next = Loopback::first_usable(&[used, free]).await.unwrap();
        assert_ne!(next.address, used);
        // With no usable address the caller switches to a device code.
        assert!(Loopback::first_usable(&[used]).await.is_none());
    }

    #[test]
    fn remote_isolated_and_headless_sessions_use_a_device_code() {
        use DeviceCodeReason::*;
        let check = |linux: bool, set: &[&str], files: &[&str]| {
            separate_browser(
                linux,
                |name| set.contains(&name),
                |path| files.contains(&path),
            )
        };
        assert_eq!(check(false, &[], &[]), None);
        assert_eq!(check(true, &["DISPLAY"], &[]), None);
        assert_eq!(check(true, &["WAYLAND_DISPLAY"], &[]), None);
        assert_eq!(check(true, &[], &[]), Some(NoDisplay));
        for name in ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"] {
            assert_eq!(check(false, &[name], &[]), Some(RemoteSession));
            assert_eq!(check(true, &[name, "DISPLAY"], &[]), Some(RemoteSession));
        }
        for name in ["CODESPACES", "container", "WSL_DISTRO_NAME"] {
            assert_eq!(
                check(true, &[name, "DISPLAY"], &[]),
                Some(IsolatedEnvironment)
            );
        }
        for file in ["/.dockerenv", "/run/.containerenv"] {
            assert_eq!(
                check(true, &["DISPLAY"], &[file]),
                Some(IsolatedEnvironment)
            );
        }
    }
}
