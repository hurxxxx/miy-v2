#!/usr/bin/env python3
"""Offline CLI output/exit contracts with portal/console loopback HTTP fixtures.

Uses only Python's standard library. No Docker, SDK builds, real authentication,
or deployed services are used. Temporary projects and fixture sessions are removed.
This is a native CLI contract check, not Windows PowerShell or Docker Desktop E2E.
"""

import argparse
import base64
from contextlib import contextmanager
import http.client
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import hashlib
from datetime import datetime, timedelta, timezone
from urllib.parse import urlsplit, parse_qs
import os
from pathlib import Path
import signal
import shutil
import subprocess
import sys
import tempfile
import threading
import uuid


SENTINEL = "miy_access_" + "PRIVATEFIXTURETOKEN97b4d2" * 2
EXITS = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 130}


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def decoded(result):
    stdout = result.stdout.decode("utf-8")
    stderr = result.stderr.decode("utf-8")
    require(SENTINEL not in stdout + stderr, "Fixture secret appeared in CLI output")
    return stdout, stderr


def envelope(result, expected_exit, command=None):
    require(expected_exit in EXITS, "Expected exit must name a contract category")
    require(
        result.returncode == expected_exit,
        f"CLI exit mismatch: expected {expected_exit}, received {result.returncode}",
    )
    stdout, stderr = decoded(result)
    require(len(stdout.splitlines()) == 1, "JSON stdout must have exactly one response line")
    try:
        value = json.loads(stdout)
    except ValueError:
        raise AssertionError("CLI stdout is not one JSON envelope") from None
    require(isinstance(value, dict), "CLI envelope must be an object")
    require(
        {"schemaVersion", "command", "ok", "data", "error", "meta"} <= value.keys(),
        "Missing CLI envelope fields",
    )
    require(type(value["schemaVersion"]) is int and value["schemaVersion"] == 1, "Unexpected schema version")
    require(isinstance(value["command"], str) and value["command"], "Missing command identity")
    if command is not None:
        require(value["command"] == command, f"Unexpected command identity for {command}")
    require(isinstance(value["meta"], dict), "CLI meta must be an object")
    require(value["ok"] is (expected_exit == 0), "CLI success state disagrees with exit code")
    if expected_exit == 0:
        require(value["error"] is None, "Successful CLI response contains an error")
    else:
        require(value["data"] is None, "Failed CLI response contains success data")
        error = value["error"]
        require(isinstance(error, dict), "Failed CLI response requires an error object")
        require({"code", "message", "retryable", "details"} <= error.keys(), "Incomplete typed error")
        require(isinstance(error["code"], str) and error["code"], "Missing stable error code")
        require(isinstance(error["message"], str), "Error message must be text")
        require(type(error["retryable"]) is bool, "Retryable must be boolean")
        require(isinstance(error["details"], dict), "Error details must be structured")
        if error.get("recovery") is not None:
            recovery = error["recovery"]
            require(isinstance(recovery, dict), "Recovery must be an executable/argv object")
            require(isinstance(recovery.get("executable"), str) and recovery["executable"], "Recovery executable missing")
            require(isinstance(recovery.get("args"), list), "Recovery args must be an array")
            require(all(isinstance(arg, str) for arg in recovery["args"]), "Recovery args must be strings")
    # These fixture commands do not run build tools; no diagnostics are expected.
    require(not stderr.strip(), "Unexpected diagnostics for an offline contract command")
    return value


class Fixture:
    def __init__(self):
        self.status = 200
        self.body = b"[]"
        self.request_id = "fixture-request-123"
        self.job_id = str(uuid.uuid4())
        self.job_request_id = str(uuid.uuid4())
        self.job_status = "failed"
        self.actor = "fixture-user"
        self.login_id = str(uuid.uuid4())
        self.sequence = 1
        self.access_seconds=900
        self.fail_refresh=False
        self.refresh_requests=0
        self.session_id=str(uuid.uuid4())
        self.runtime_preflight = "runtime.preflight.v2"
        self.requests = []
        self.surface_requests = []
        self.auth_failures = 0
        self.job_observed = threading.Event()
        self.login_seconds = 300
        self.device_reply = "approved"
        self.me_available = True
        self.dev_address = False
        self.me_limited = False
        self.pause_lookup = False
        self.lookup_started = threading.Event()
        self.exchange_limited = False
        self.revoke_status = 200
        self.replaced_sessions = []
        self.browser_supported = True
        self.authorization = None
        self.code = "miy_code_" + "c" * 43
        self.code_used = False
        self.code_refused = False

    def reply(self, status, body, request_id="fixture-request-123"):
        self.status = status
        self.body = json.dumps(body, ensure_ascii=False).encode("utf-8") if not isinstance(body, bytes) else body
        self.request_id = request_id


@contextmanager
def surface_servers(handler, state):
    """Two actual listeners: an origin/Host header never selects the surface."""
    servers = []
    threads = []
    try:
        for surface in ("portal", "console"):
            server = HTTPServer(("127.0.0.1", 0), handler)
            server.surface = surface
            server.origin = f"http://127.0.0.1:{server.server_port}"
            setattr(state, f"{surface}_origin", server.origin)
            servers.append(server)
        for server in servers:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            threads.append(thread)
        yield state, state.portal_origin
    finally:
        for server, thread in zip(servers, threads):
            server.shutdown()
            thread.join(timeout=5)
        for server in servers:
            server.server_close()


def check_development_surfaces(state):
    require(state.portal_origin != state.console_origin, "Fixture origins must use distinct listeners")
    require(("portal", "GET", "/auth/options") in state.surface_requests, "CLI skipped public console discovery")
    for method, path in [("POST", "/auth/development"), ("GET", "/api/v1/me"),
                         ("POST", f"/api/v1/cli/devices/{state.login_id}/decision")]:
        require(("console", method, path) in state.surface_requests, "Development approval omitted a console request")
    require(not any(surface == "portal" and (path == "/auth/development" or path.endswith("/decision"))
                    for surface, _method, path in state.surface_requests), "Browser approval was sent to the portal")


@contextmanager
def fixture_server():
    state = Fixture()

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass  # Never log request headers or fixture credentials.

        def send_json(self,status,body,cookie=False):
            body=body if isinstance(body,bytes) else json.dumps(body,ensure_ascii=False).encode()
            self.send_response(status)
            self.send_header("Content-Type","application/json; charset=utf-8")
            self.send_header("Content-Length",str(len(body)))
            self.send_header("x-request-id",state.request_id)
            if cookie:self.send_header("Set-Cookie","fixture=synthetic; Path=/; HttpOnly")
            self.end_headers()
            try:self.wfile.write(body)
            except (BrokenPipeError,ConnectionResetError):pass

        def job(self):
            # Match RuntimeJob for both the detail response and event snapshots.
            failed = state.job_status == "failed"
            return {
                "id": state.job_id,
                "requestId": state.job_request_id,
                "appId": "output-probe",
                "environment": "dev",
                "action": "start",
                "status": state.job_status,
                "step": "migration",
                "errorCode": "migration_failed" if failed else None,
                "failureClass": "never" if failed else None,
                "retryable": False,
                "retryOf": None,
                "imageId": None,
                "installationId": None,
                "releaseId": None,
                "createdAt": "2026-01-01T00:00:00Z",
            }

        def do_GET(self):
            state.requests.append(("GET",self.path))
            path=urlsplit(self.path).path
            state.surface_requests.append((self.server.surface,"GET",path))
            if path == "/api/v1/cli/install":
                if self.server.surface != "portal" or any(self.headers.get(key) for key in ("Authorization", "Cookie", "x-miy-csrf", "x-miy-report-key")):
                    state.auth_failures += 1
                self.send_json(200, {"schemaVersion": 1, "serverUrl": state.portal_origin, "downloads": []})
                return
            if path == "/auth/options":
                self.send_json(200,{"developmentLogin":True,"surface":self.server.surface,
                                    "portalOrigin":state.portal_origin,"consoleOrigin":state.console_origin})
                return
            if self.server.surface == "console":
                if path != "/api/v1/me":
                    self.send_json(403,{"error":{"code":"wrong_browser_purpose"}})
                elif self.headers.get("Cookie") != "fixture=synthetic":
                    state.auth_failures+=1
                    self.send_json(401,{"error":{"code":"unauthorized"}})
                else:
                    self.send_json(200,{"id":state.actor,"csrf":"fixture-csrf","name":"한글 사용자"})
                return
            if path!="/api/v1/capabilities" and self.headers.get("Authorization")!=f"Bearer {SENTINEL}":
                state.auth_failures+=1
                self.send_json(401,{"error":{"code":"unauthorized"}})
                return
            if path=="/api/v1/users":self.send_json(state.status,state.body)
            elif path == "/api/v1/me" and state.pause_lookup:
                # Observe the client's disconnect before accepting the revoke request.
                self.connection.settimeout(3)
                state.lookup_started.set()
                try:
                    self.connection.recv(1)
                except OSError:
                    pass
                self.close_connection = True
            elif path == "/api/v1/me" and state.me_limited:
                self.send_json(429, {})
            elif path == "/api/v1/me" and not state.me_available:
                self.send_json(503, {"error": {"code": "unavailable"}})
            elif path=="/api/v1/me":self.send_json(200,{"id":state.actor,"csrf":"fixture-csrf","name":"한글 사용자"})
            elif path=="/api/v1/app-keys/output-probe/development-context":
                self.send_json(200,{"target":{"appId":"output-probe","appKey":"output-probe","appInstanceId":"decafbad-4000-4000-8000-000000000001","ownerSubject":state.actor,"environment":"dev"}})
            elif path == "/api/v1/capabilities" and state.dev_address:
                self.send_json(200, {"schemaVersion": 1, "cliContractVersion": 1,
                                     "browserOrigins": {"dev": state.portal_origin, "prod": "https://portal.example"},
                                     "features": ["auth.device.v1", "auth.sessions.v1"]})
            elif path=="/api/v1/capabilities":self.send_json(200,{"schemaVersion":1,"cliContractVersion":1,"runtimePlatform":"linux/amd64","features":[*(["auth.browser.v1"] if state.browser_supported else []),state.runtime_preflight,"app.instances.v1","auth.sessions.v1","auth.device.v1","runtime.jobs.v1","runtime.events.v1","runtime.retry.v1","images.idempotency.v1","runtime.logs.v1","lists.pagination.v1"]})
            elif path==f"/api/v1/runtime/jobs/{state.job_id}":
                self.send_json(200,self.job())
            elif path==f"/api/v1/runtime/jobs/{state.job_id}/events":
                after=parse_qs(urlsplit(self.path).query).get('after')
                events=[] if after else [{"cursor":"fixture-cursor-1","sequence":1,"createdAt":"2026-01-01T00:00:00Z","job":self.job()}]
                status = state.job_status
                self.send_json(200, {"jobId": state.job_id, "events": events, "nextCursor": "fixture-cursor-1",
                                     "terminal": status in ("failed", "succeeded"), "status": status})
                # A terminal detail response can finish writing after its CLI exits.
                # Only the new watch's running event page can arm the interrupt.
                if status == "running":
                    state.job_observed.set()
            else:self.send_json(404,{})

        def do_DELETE(self):
            path = urlsplit(self.path).path
            state.requests.append(("DELETE", path))
            if self.server.surface != "portal" or not path.startswith("/api/v1/cli/sessions/"):
                self.send_json(404, {})
                return
            session = path.rsplit("/", 1)[1]
            state.replaced_sessions.append(session)
            if state.revoke_status == 200:
                self.send_json(200, {"id": session, "revoked": True})
            else:
                self.send_json(state.revoke_status, {"error": {"code": "unavailable"}})

        def do_POST(self):
            state.requests.append(("POST",self.path))
            state.surface_requests.append((self.server.surface,"POST",self.path))
            length=int(self.headers.get("Content-Length","0"));request_body=json.loads(self.rfile.read(length) or b"{}")
            browser_path = self.path == "/auth/development" or self.path == f"/api/v1/cli/devices/{state.login_id}/decision"
            if browser_path:
                if self.server.surface != "console" or self.headers.get("Origin") != state.console_origin:
                    state.auth_failures+=1
                    self.send_json(403,{"error":{"code":"wrong_browser_purpose"}})
                elif self.path == "/auth/development":
                    self.send_json(200,{},cookie=True)
                elif (self.headers.get("Cookie") != "fixture=synthetic" or
                      self.headers.get("x-miy-csrf") != "fixture-csrf" or
                      request_body != {"userCode":"ABCDE-FGHJK","decision":"approve"}):
                    state.auth_failures+=1
                    self.send_json(403,{"error":{"code":"forbidden"}})
                else:
                    self.send_json(200,{"approved":True})
                return
            if self.server.surface == "console":
                self.send_json(403,{"error":{"code":"wrong_browser_purpose"}})
                return
            if self.path == "/auth/cli/token" and state.exchange_limited:
                self.send_json(429, {})
                return
            if self.path=="/auth/cli/token" and request_body.get("grantType")=="refresh_token":
                state.refresh_requests+=1
                if state.fail_refresh:
                    self.close_connection=True
                    return
            if self.path == "/auth/cli/authorize":
                state.authorization = request_body
                state.code_used = False
                self.send_json(200, {"id": state.login_id, "authorizationPath": f"/cli/authorize/{state.login_id}",
                                     "expiresIn": state.login_seconds})
                return
            if self.path == "/auth/cli/token" and request_body.get("grantType") == "authorization_code":
                start = state.authorization
                challenge = base64.urlsafe_b64encode(hashlib.sha256(request_body["codeVerifier"].encode()).digest())
                bound = (request_body["id"] == state.login_id and request_body["code"] == state.code
                         and request_body["clientId"] == start["clientId"]
                         and request_body["redirectUri"] == start["redirectUri"]
                         and challenge.rstrip(b"=").decode() == start["codeChallenge"])
                if state.code_refused or state.code_used or not bound:
                    self.send_json(400, {"error": {"code": "invalid_grant"}})
                    return
                state.code_used = True
            if self.path=="/auth/cli/device":self.send_json(200,{"id":state.login_id,"deviceCode":"miy_device_"+"a"*48,"userCode":"ABCDE-FGHJK","verificationPath":f"/cli/device/{state.login_id}","expiresIn":state.login_seconds,"interval":1})
            elif self.path == "/auth/cli/token" and state.device_reply == "incomplete":
                self.send_json(200, {"status": "approved"})
            elif self.path=="/auth/cli/token" and request_body.get("grantType")=="device_code" and state.device_reply=="expired":self.send_json(400,{"error":{"code":"expired_token"}})
            elif self.path=="/auth/cli/token" and request_body.get("grantType")=="device_code" and state.device_reply=="pending":self.send_json(200,{"status":"pending","interval":1})
            elif self.path=="/auth/cli/token":self.send_json(200,{"status":"approved","sessionId":state.session_id,"userId":state.actor,"accessToken":SENTINEL,"refreshToken":"miy_refresh_"+"r"*48,"tokenType":"Bearer","expiresIn":state.access_seconds,"refreshExpiresAt":(datetime.now(timezone.utc)+timedelta(days=30)).isoformat()})
            elif self.path=="/auth/cli/revoke":self.send_json(200,{"revoked":True})
            else:self.send_json(405,{})

    with surface_servers(Handler, state) as fixture:
        yield fixture


class BrowserLogin:
    """A waiting `auth login`, the address it opened and a stand-in for the browser."""

    def __init__(self, cli, state, cwd, env, temporary):
        self.state = state
        self.opened = temporary / f"opened-{uuid.uuid4()}"
        self.child = subprocess.Popen(
            [str(cli), "--output", "json", "--no-input", "auth", "login"], cwd=cwd,
            env={**env, "MIY_FIXTURE_OPENED": str(self.opened)}, stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True,
        )
        # The notice is one line on stderr, written once the browser is open.
        self.notice = self.child.stderr.readline().decode("utf-8")

    def address(self):
        return urlsplit(self.state.authorization["redirectUri"])

    def visit(self, query, path="/callback", host=None):
        address = self.address()
        connection = http.client.HTTPConnection(address.hostname, address.port, timeout=10)
        try:
            connection.request("GET", f"{path}?{query}", headers={"Host": host or address.netloc})
            reply = connection.getresponse()
            return reply.status, reply.getheader("Location"), reply.read().decode("utf-8")
        finally:
            connection.close()

    def finish(self, expected):
        stdout, stderr = self.child.communicate(timeout=20)
        result = subprocess.CompletedProcess([], self.child.returncode, stdout, stderr)
        secrets = [self.state.code, self.state.authorization["state"], self.state.authorization["codeChallenge"]]
        require(not any(secret in text for secret in secrets for text in (self.notice, stdout.decode(), stderr.decode())),
                "Browser login printed a value that binds the approval")
        return envelope(result, expected, "auth login")

    def close(self):
        if self.child.poll() is None:
            self.child.kill()
        self.child.communicate(timeout=5)


def check_browser_login(cli, state, cwd, base, run, ok):
    """Default login: a stub replaces the OS browser launcher, and this script acts as the browser."""
    with tempfile.TemporaryDirectory(prefix="miy-cli-browser-") as directory:
        temporary = Path(directory).resolve()
        launcher = temporary / ("open" if sys.platform == "darwin" else "xdg-open")
        launcher.write_text('#!/bin/sh\nprintf "%s" "$1" > "$MIY_FIXTURE_OPENED"\nexit "${MIY_FIXTURE_OPEN_EXIT:-0}"\n')
        launcher.chmod(0o755)
        env = {key: value for key, value in base.items() if key not in {
            "SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY", "CODESPACES", "REMOTE_CONTAINERS", "GITPOD_WORKSPACE_ID",
            "KUBERNETES_SERVICE_HOST", "WSL_DISTRO_NAME", "container"}}
        env |= {"PATH": str(temporary) + os.pathsep + env["PATH"], "DISPLAY": ":fixture"}
        approval = f"{state.portal_origin}/cli/authorize/{state.login_id}"
        saved_id = run(["auth", "status"], cwd=cwd)["data"]["sessionId"]

        @contextmanager
        def login():
            attempt = BrowserLogin(cli, state, cwd, env, temporary)
            try:
                yield attempt
            finally:
                attempt.close()

        def exchanges():
            return state.requests.count(("POST", "/auth/cli/token"))

        def unchanged(message):
            require(run(["auth", "status"], cwd=cwd)["data"]["sessionId"] == saved_id, message)

        state.session_id = str(uuid.uuid4())
        state.replaced_sessions.clear()
        before = exchanges()
        with login() as attempt:
            notice = json.loads(attempt.notice)
            require(attempt.opened.read_text() == notice["approvalUrl"] == approval and notice["event"] == "login_waiting"
                    and approval in notice["say"] and notice["rules"] and notice["expiresIn"] == 300,
                    "Waiting notice did not tell the agent what to show the user")
            address, start = attempt.address(), state.authorization
            require(address.scheme == "http" and address.hostname in ("127.0.0.1", "::1") and address.path == "/callback",
                    "The result address is not this computer's loopback")
            require(start.keys() == {"clientId", "clientName", "redirectUri", "state", "codeChallenge"},
                    "Login start sent unexpected fields")
            granted = f"code={state.code}&state={start['state']}"
            for refused, options in [
                (f"code={state.code}&state={'x' * 43}", {}),
                (f"code={state.code}", {}),
                (f"error=access_denied&state={'x' * 43}", {}),
                (granted, {"host": f"attacker.example:{address.port}"}),
                (granted, {"path": "/other"}),
            ]:
                status, location, body = attempt.visit(refused, **options)
                require(status in (400, 404) and location is None and state.code not in body,
                        "A foreign result was accepted")
            require(attempt.child.poll() is None and exchanges() == before, "A foreign result ended or used the login")
            status, location, _ = attempt.visit(granted)
            require(status == 303 and location == approval, "The browser did not return to the approval page")
            data = attempt.finish(0)["data"]
        require(data["status"] == "authenticated" and data["sessionId"] == state.session_id
                and state.portal_origin in data["say"] and "한글 사용자" in data["say"]
                and data["next"] == [{"program": "miy", "args": ["--context", "fixture", "doctor", "--for", "operate"]}]
                and data["previousSession"]["status"] == "revoked" and exchanges() == before + 1,
                "Browser login result is incomplete")
        require(run(["auth", "status"], cwd=cwd)["data"]["sessionId"] == state.session_id, "Browser login was not saved")
        ok("browser login waits without a TTY, refuses foreign results and finishes by itself after approval")
        saved_id = state.session_id
        state.session_id = str(uuid.uuid4())
        state.replaced_sessions.clear()

        before = exchanges()
        with login() as attempt:
            status, location, _ = attempt.visit(f"error=access_denied&state={state.authorization['state']}")
            require(status == 303 and location == approval, "The browser did not return after a refusal")
            failure = attempt.finish(3)["error"]
        require(failure["code"] == "login_denied" and not failure["retryable"] and failure.get("recovery") is None,
                "A refusal must not suggest another login")
        with login() as attempt:
            address = attempt.address()
            attempt.child.send_signal(signal.SIGINT)
            failure = attempt.finish(130)["error"]
            try:
                attempt.visit(f"code={state.code}&state={state.authorization['state']}")
                raise AssertionError("An interrupted login still received results")
            except OSError:
                pass
        require(failure["code"] == "login_interrupted" and failure["recovery"]["args"] == ["--context", "fixture", "auth", "login"],
                "Interrupted login lost its restart command")
        state.login_seconds = 1
        with login() as attempt:
            failure = attempt.finish(3)["error"]
        state.login_seconds = 300
        require(failure["code"] == "login_expired" and "--device-code" in failure["message"], "Expired browser login is unexplained")
        require(exchanges() == before, "A login without an approval contacted the token endpoint")
        unchanged("A login without an approval displaced the saved one")
        ok("refused, interrupted and expired browser logins end without an exchange and keep the saved login")

        for setting, error_code, exit_code in [("code_refused", "login_not_approved", 3), ("me_available", "auth_service_unavailable", 8)]:
            setattr(state, setting, setting == "code_refused")
            revoked = state.requests.count(("POST", "/auth/cli/revoke"))
            with login() as attempt:
                status, location, body = attempt.visit(f"code={state.code}&state={state.authorization['state']}")
                failure = attempt.finish(exit_code)["error"]
            setattr(state, setting, setting != "code_refused")
            require(status == 200 and location is None and "연결을 마치지 못했습니다" in body, "The browser claimed success")
            require(failure["code"] == error_code and failure["details"]["phase"] == "after_browser_approval" and not failure["retryable"]
                    and failure["recovery"]["args"] == ["--context", "fixture", "auth", "login"],
                    "A failed browser login needs a fresh start in its context")
            require(state.requests.count(("POST", "/auth/cli/revoke")) - revoked == (setting == "me_available"),
                    "Only an issued session must be closed after a failure")
        unchanged("A failed browser login displaced the saved one")
        ok("failures after browser approval close the issued session and keep the saved login")

        def fallback(expected, *flags, browser=False, **changes):
            opened = temporary / f"fallback-{uuid.uuid4()}"
            result = subprocess.run(
                [str(cli), "--output", "json", "--no-input", "auth", "login", *flags], cwd=cwd,
                env={**env, **changes, "MIY_FIXTURE_OPENED": str(opened)}, stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=30, check=False)
            pending = envelope(result, 0, "auth login")["data"]
            require(pending["status"] == "pending" and pending["deviceCodeReason"] == expected
                    and pending["userCode"] in pending["say"] and pending["verificationUrl"] in pending["say"]
                    and pending["rules"] and pending["next"][0]["args"][-3:] == ["auth", "wait", state.login_id],
                    "Device code fallback is missing its instructions")
            require(opened.exists() == browser, "Device code fallback opened a browser")
            return pending

        fallback("requested", "--device-code")
        fallback("requested", "--no-open")
        fallback("remote_session", SSH_CONNECTION="192.0.2.1 50000 192.0.2.2 22")
        fallback("isolated_environment", container="fixture")
        if sys.platform.startswith("linux"):
            fallback("no_display", DISPLAY="")
        state.browser_supported = False
        fallback("server_unsupported")
        state.browser_supported = True
        pending = fallback("browser_unavailable", browser=True, MIY_FIXTURE_OPEN_EXIT="1")
        data = run(["auth", "wait", pending["loginId"]], cwd=cwd)["data"]
        require(data["sessionId"] == state.session_id and data["loginFlowRemoved"] and data["next"],
                "The fallback did not complete with auth wait")
        ok("SSH, containers, missing browsers, older servers and --device-code fall back to a device code")


def check(cli):
    passed = []
    env = dict(os.environ)
    # Keep fixture traffic local even on machines with configured HTTP proxies.
    env["NO_PROXY"] = env["no_proxy"] = "127.0.0.1,localhost"
    env["RUST_LOG"] = "off"

    def ok(name):
        passed.append(name)
        print(f"PASS {name}", flush=True)

    with tempfile.TemporaryDirectory(prefix="miy-cli-output-") as temporary:
        # macOS temporary paths can start at the OS /var -> /private/var alias.
        # Use its canonical path; user-owned config links remain forbidden.
        root = Path(temporary).resolve()
        env["MIY_CONFIG_DIR"]=str(root/"private-config")
        env["MIY_CREDENTIAL_BACKEND"]="file"
        env.pop("MIY_CONTEXT",None)

        def bounded_stack():
            # Reproduce the Windows main-thread stack budget on Linux, including debug builds.
            import resource
            _, hard = resource.getrlimit(resource.RLIMIT_STACK)
            resource.setrlimit(resource.RLIMIT_STACK, (1024 * 1024, hard))

        def run(args, cwd=root, expected=0, command=None, executable=cli):
            result = subprocess.run(
                [str(executable), *args], cwd=cwd, env=env,
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                timeout=30, check=False,
                preexec_fn=bounded_stack if sys.platform.startswith("linux") else None,
            )
            return envelope(result, expected, command)

        for args in [
            ["describe"],
            ["--output", "json", "describe"],
            ["describe", "--output", "json"],
        ]:
            response = run(args, command="describe")
            require(isinstance(response["data"].get("cliVersion"), str), "Describe must expose CLI version")
        ok("auto nonTTY and global JSON options return one versioned envelope")

        config = Path(env["MIY_CONFIG_DIR"])
        config.mkdir(mode=0o700)
        broken_config = config / "config.json"
        broken_config.write_text("invalid configuration", encoding="utf-8")
        updates = run(["describe", "--topic", "updates"], command="describe")["data"]
        require(updates["authenticationRequired"] is False and updates["localEffects"] == []
                and updates["remoteEffects"] == [], "Update guidance must be offline and read-only")
        require("/api/v1/cli/install.sh" in updates["guide"] and "miy app setup" in updates["guide"]
                and "Restart" in updates["guide"], "Update guidance must cover global, project and agent steps")
        harness = run(["describe", "--topic", "harness"], command="describe")["data"]
        require(harness["topic"] == "harness" and harness["authenticationRequired"] is False
                and "app check --harness-only" in harness["guide"] and "FileTransferPanel" in harness["guide"],
                "App harness guidance must be available offline and name the integration check")
        require(broken_config.read_text(encoding="utf-8") == "invalid configuration", "Discovery changed configuration")
        broken_config.unlink()
        config.rmdir()
        run(["describe", "--topic", "updates", "--all"], expected=2)
        ok("update and harness guidance remain available with broken configuration, without login or mutation")

        text_result = subprocess.run(
            [str(cli), "describe", "--output", "text"], cwd=root, env=env,
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=30,
        )
        text, stderr = decoded(text_result)
        require(text_result.returncode == 0 and not stderr.strip(), "Text describe failed")
        require("cliVersion:" in text and not text.lstrip().startswith("{"), "Text mode must render a labeled human result")
        ok("text mode renders a human-readable result")

        for args in [
            [], ["app"],
            ["--output", "json", "describe", f"--{SENTINEL}"],
            ["describe", "--format", SENTINEL, "--output", "json"],
            ["app", "deploy", "--environment", "prod"],
        ]:
            response = run(args, expected=2)
            require(response["error"]["code"] == "invalid_arguments", "Argument errors must have a stable code")
        destination = root / "must not exist"
        usage = run(["app", "init", str(destination), "--key", SENTINEL, "--name", "Rejected"], expected=2)
        require("--id APP_KEY" in usage["error"]["message"] and not destination.exists(), "Init must explain --id without creating files")
        run(["--output", "jsonl", "app", "init", str(destination), "--id", "rejected", "--name", "Rejected"], expected=2, command="app init")
        require(not destination.exists(), "Unsupported JSONL mutated the destination")
        ok("parse errors hide argument secrets; unsupported JSONL has no init side effects")

        run(["user","list"],expected=7,command="user list")
        if os.name != "nt":
            link = root / "linked-config-parent"
            link.symlink_to(root, target_is_directory=True)
            previous_config = env["MIY_CONFIG_DIR"]
            env["MIY_CONFIG_DIR"] = str(link / "must-not-create")
            try:
                rejected = run(["context","add","unsafe","--url","http://127.0.0.1:1"], expected=7)
                require(rejected["error"]["code"] == "config_path_unavailable", "Config link refusal must be structured")
                require(not (root / "must-not-create").exists(), "Rejected config link created storage")
            finally:
                env["MIY_CONFIG_DIR"] = previous_config
        for old in ["login","logout","describe","doctor","users","resume","control","components","mcp","codex","setup-codex"]:
            response=run(["app",old],expected=2)
            require(response["error"]["code"]=="removed_command","Removed commands must explain replacement")
            require(response["error"].get("recovery"),"Removed command needs executable/argv recovery")
        ok("remote commands require a context and removed names return replacement errors")

        project = root / "한글 앱 with spaces"
        run(["app", "init", str(project), "--id", "output-probe", "--name", "한글 앱"], command="app init")
        original_path = env.get("PATH", "")
        empty_tools = root / "no-local-build-tools"
        empty_tools.mkdir()
        # Builds run on the server and a deployment names its server build, so neither
        # command may look for Docker, Rust or Node on this computer. CreateProcess
        # also searches the application's directory, so run a copy from an empty one.
        probe_cli = empty_tools / cli.name
        shutil.copy2(cli, probe_cli)
        env["PATH"] = str(empty_tools)
        try:
            failure = run(["app", "build"], cwd=project, expected=7, executable=probe_cli)["error"]
            require(failure["code"] == "context_required" and failure["recovery"]["args"] == ["context", "init"], "A build must need only a server context (" + failure["code"] + ")")
            failure = run(["app", "deploy"], cwd=project, expected=7, executable=probe_cli)["error"]
            require(failure["code"] == "build_required" and "miy app build" in failure["message"], "A deployment without a build must name the build command (" + failure["code"] + ")")
            require(not (project / "dist/image.json").exists(), "A refused build or deployment created a receipt")
            rejected = run(["app", "build", "--remote"], cwd=project, expected=2, executable=probe_cli)["error"]
            require(rejected["code"] == "invalid_arguments", "The removed local/remote build switch must be a usage error")
        finally:
            env["PATH"] = original_path
        ok("build and deploy need no local Docker or language tools: a build needs a server context, a deployment its server build")
        manifest = json.loads((project / "manifest.json").read_bytes())
        require(manifest["name"] == "한글 앱", "UTF-8 app identity was not preserved")
        run(["app", "setup"], cwd=project, command="app setup")
        if os.name == "nt":
            project_cli = project / ".miy-tools/miy.exe"
            adapter = json.loads((project / ".mcp.json").read_bytes())["mcpServers"]["miy_app"]["command"]
            require(Path(adapter) != project_cli.resolve(), "Windows MCP must have a separate binary")
            with subprocess.Popen([adapter, "mcp"], cwd=project, env=env, stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as active:
                try:
                    project_cli.write_bytes(b"older-project-cli")
                    run(["app", "setup"], cwd=project, command="app setup")
                    require(active.poll() is None and project_cli.read_bytes() == cli.read_bytes(),
                            "A connected project MCP must permit a tooling refresh")
                finally:
                    active.terminate()
            # Simulate a previous project version still used directly for MCP.
            # A PE overlay changes its hash while preserving the runnable image.
            with project_cli.open("ab") as old:
                old.write(b"older CLI fixture")
            with subprocess.Popen([str(project_cli), "mcp"], cwd=project, env=env,
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL) as holder:
                try:
                    failure = run(["app", "setup"], cwd=project, expected=6)["error"]
                    require(failure["code"] == "managed_files_in_use", "Missing Windows lock diagnostic")
                    details = failure["details"]
                    require(Path(details["file"]).name == "miy.exe"
                            and any(item["pid"] == holder.pid for item in details["processes"]),
                            "The locked project CLI and its running process must be identified")
                finally:
                    holder.terminate()
            run(["app", "setup"], cwd=project, command="app setup")
        before = (project / "miy.cli.json").read_bytes()
        run(["app", "setup"], cwd=project, command="app setup")
        require((project / "miy.cli.json").read_bytes() == before, "Repeated setup changed its lock")
        require((project/"docs/CLI-REFERENCE.md").read_text().startswith("# MIY CLI manual"),"Generated manual missing")
        schema=run(["describe","--command","app deploy"])["data"]
        require(schema["scope"]=="command","Focused discovery must return a command contract")
        completion=subprocess.run([str(cli),"completion","powershell"],cwd=root,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=30)
        require(completion.returncode==0 and b"Register-ArgumentCompleter" in completion.stdout,"PowerShell completion missing")
        ok("UTF-8 scaffold, transactional repeatable setup, focused discovery and completion")

        remote = root / "remote fixture"
        (remote / ".miy").mkdir(parents=True)
        with fixture_server() as (state, origin):
            run(["context","add","fixture","--url",origin],cwd=remote)
            missing=run(["user","list"],cwd=remote,expected=3)
            require(missing["error"].get("recovery")=={"executable":"miy","args":["auth","login"]},"Login recovery must be argv")
            run(["auth","login","--account","fixture"],cwd=remote)
            check_development_surfaces(state)
            require(state.auth_failures == 0, "Development login crossed an authentication boundary")
            ok("development login discovers a separate console for browser login and approval")
            require(not(remote/".miy/session.json").exists(),"New login wrote a project token")
            state.requests.clear();state.auth_failures=0
            users = [{"id": state.actor, "name": "한글 사용자"}]
            state.reply(200, {"users":users,"nextCursor":None})
            require(run(["user", "list"], cwd=remote, command="user list")["data"]["users"] == users, "Successful API data changed")
            state.reply(200, f"invalid JSON {SENTINEL}".encode())
            run(["user", "list"], cwd=remote, expected=8, command="user list")
            ok("authenticated loopback success and malformed successful response")

            state.runtime_preflight = "runtime.preflight.v1"
            response = run(["--app", "output-probe", "app", "start", "--environment", "dev", "--dry-run"], cwd=remote, expected=7, command="app start")
            require(response["error"]["code"] == "unsupported_server_capability", "Old schema contract must fail before runtime submission")
            require("runtime.preflight.v2" in response["error"]["details"]["missingFeatures"], "Schema-aware capability requirement missing")
            state.runtime_preflight = "runtime.preflight.v2"
            ok("legacy runtime schema is rejected with an upgrade capability error before mutation")

            for status, expected in [(400, 2), (401, 3), (403, 4), (404, 5), (409, 6), (429, 8), (500, 8)]:
                for body in [
                    {"error": {"code": "fixture_rejected", "message": SENTINEL, "details": {"token": SENTINEL}}},
                    f"<html>{SENTINEL}</html>".encode(),
                ]:
                    state.reply(status, body)
                    response = run(["user", "list"], cwd=remote, expected=expected, command="user list")
                    require(response["error"]["details"].get("httpStatus") == status, "HTTP status context missing")
                    require(response["error"]["retryable"] is (expected == 8), "HTTP retryability disagrees with category")
                    if isinstance(body, dict):
                        require(response["error"]["code"] == "fixture_rejected", "Safe server error code was lost")
            state.reply(403, {"error": {"code": f"{SENTINEL}/unsafe", "requestId": f"{SENTINEL}/unsafe"}}, request_id=f"{SENTINEL}/unsafe")
            run(["user", "list"], cwd=remote, expected=4, command="user list")
            ok("HTTP status categories survive JSON/HTML bodies without leaking secrets")

            state.request_id = "fixture-job-request"
            response=run(["job","watch",state.job_id],cwd=remote,expected=9,command="job watch")
            require(response["error"]["details"].get("jobId")==state.job_id,"Failed observation lost its job ID")
            ok("terminal observation failure exits 9 and retains job/cursor recovery")

            if os.name == "posix":
                require(not state.job_observed.is_set(), "Terminal job armed the next watch interrupt")
                state.job_status = "running"
                child = subprocess.Popen(
                    [str(cli), "--output", "json", "job", "watch", state.job_id], cwd=remote, env=env,
                    stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                    start_new_session=True,
                )
                try:
                    require(state.job_observed.wait(timeout=10), "CLI never observed the fixture job")
                    child.send_signal(signal.SIGINT)
                    stdout, stderr = child.communicate(timeout=10)
                    response = envelope(subprocess.CompletedProcess([], child.returncode, stdout, stderr), 130, "job watch")
                    require(response["error"]["details"].get("jobId") == state.job_id, "Interrupted observation lost its job ID")
                finally:
                    if child.poll() is None:
                        child.kill()
                        child.communicate(timeout=5)
                ok("POSIX Ctrl+C ends local observation with exit 130 and keeps the remote job")
            else:
                print("SKIP POSIX signal delivery; Windows console Ctrl+C requires native E2E", flush=True)
            require(state.auth_failures == 0, "Fixture requests were not authenticated")
            require(all(method == "GET" for method, _path in state.requests), "Observation issued a mutating request")
            ok("all fixture operations were authenticated reads; no remote cancellation or mutation")
            state.access_seconds=1
            run(["auth","login","--account","fixture"],cwd=remote)
            state.fail_refresh=True
            response=run(["auth","status"],cwd=remote,expected=3)
            require(response["error"]["code"]=="refresh_result_unavailable","Lost renewal must require explicit reauthentication")
            attempts=state.refresh_requests
            run(["auth","status"],cwd=remote,expected=3)
            require(state.refresh_requests==attempts==1,"CLI replayed a possibly consumed refresh token")
            ok("lost refresh response persists uncertain state and prevents automatic token replay")

            for mode, expected_code in [("expired", "login_not_approved"), ("pending", "login_expired")]:
                state.device_reply = mode
                state.login_seconds = 1 if mode == "pending" else 300
                pending = run(["auth", "login", "--no-wait"], cwd=remote)["data"]
                require(0 <= pending["expiresIn"] <= state.login_seconds and pending["expiresAt"] > 0, "Pending login omitted bounded lifetime")
                require(pending["restart"]["args"][-2:] == ["auth", "login"], "Pending login omitted restart command")
                failure = run(["auth", "wait", pending["loginId"]], cwd=remote, expected=3)["error"]
                require(failure["code"] == expected_code and failure["recovery"] == pending["restart"], "Expired login did not restart in its original context")
                require(not (Path(env["MIY_CONFIG_DIR"]) / "login-flows" / (pending["loginId"] + ".json")).exists(), "Expired flow metadata was retained")
                require("miy_device_" not in json.dumps(failure), "Expired login leaked its private device secret")
            ok("server and local device expiry clean the flow and expose context-bound fresh-login recovery")

            # A device code can be exchanged while the existing session record is
            # unreadable. Preserve it and revoke only the newly issued session.
            state.device_reply = "approved"
            state.login_seconds = 300
            state.access_seconds = 900
            key = hashlib.sha256(f"session\0{origin}\0{state.actor}".encode()).hexdigest()
            record = Path(env["MIY_CONFIG_DIR"]) / "credentials" / f"{key}.json"
            backup = record.with_suffix(".fixture-backup")
            record.rename(backup)
            try:
                record.write_text("invalid synthetic record")
                record.chmod(0o600)
                pending = run(["auth", "login", "--no-wait"], cwd=remote)["data"]
                before = state.requests.count(("POST", "/auth/cli/revoke"))
                failure = run(["auth", "wait", pending["loginId"]], cwd=remote, expected=7)["error"]
                require(failure["code"] == "credential_storage_unavailable", "Storage failure lost its error code")
                require(failure["details"]["reason"] == "credential_record_invalid" and failure["details"]["operation"] == "read", "Storage read reason was discarded")
                require(failure["details"]["phase"] == "after_device_exchange" and failure["details"]["remoteSessionRevoked"] is True, "Newly issued session was left active after previous-credential failure")
                require(state.requests.count(("POST", "/auth/cli/revoke")) == before + 1, "Expected one revocation request")
                require(record.read_text() == "invalid synthetic record", "Failed login overwrote the previous credential")
            finally:
                record.unlink(missing_ok=True)
                backup.rename(record)
            ok("failed previous credential read preserves diagnostics and revokes newly issued session")
            require(not state.replaced_sessions, "Same session or a failed save triggered a deletion")
            previous = state.session_id
            for status, expected in [(200, "revoked"), (503, "unconfirmed")]:
                state.session_id = str(uuid.uuid4())
                state.revoke_status = status
                state.replaced_sessions.clear()
                pending = run(["auth", "login", "--no-wait"], cwd=remote)["data"]
                login = run(["auth", "wait", pending["loginId"]], cwd=remote)["data"]
                old = login["previousSession"]
                require(old["status"] == expected and state.replaced_sessions == [previous],
                        "Replacing the saved credential must target only its predecessor once")
                require(run(["auth", "status"], cwd=remote)["data"]["sessionId"] == state.session_id,
                        "New login not usable after replacement")
                if status != 200:
                    require(old["recovery"] == {"executable": "miy", "args": [
                        "--context", login["context"], "auth", "sessions", "list"]},
                        "Missing context-bound recovery for a previous connection")
                previous = state.session_id
            ok("repeated sign-in retires only the replaced session and reports uncertain cleanup")
            state.replaced_sessions.clear()
            state.revoke_status = 200
            same = run(["auth", "login", "--account", "fixture"], cwd=remote)["data"]
            require(same["previousSession"]["status"] == "unchanged" and not state.replaced_sessions,
                    "An identical login response closed the active session")
            state.session_id = str(uuid.uuid4())
            direct = run(["auth", "login", "--account", "fixture"], cwd=remote)["data"]
            require(direct["previousSession"]["status"] == "revoked" and state.replaced_sessions == [previous],
                    "Waiting in auth login and resuming with auth wait must retire the same connection")
            ok("single-command login and repeated session IDs")
            saved_id = state.session_id
            state.session_id = str(uuid.uuid4())
            state.replaced_sessions.clear()
            pending = run(["auth", "login", "--no-wait"], cwd=remote)["data"]
            before = state.requests.count(("POST", "/auth/cli/revoke"))
            state.me_available = False
            try:
                failure = run(["auth", "wait", pending["loginId"]], cwd=remote, expected=8)["error"]
            finally:
                state.me_available = True
            require(failure["details"]["remoteSessionRevoked"] is True, "Issued session was not closed")
            require(state.requests.count(("POST", "/auth/cli/revoke")) == before + 1 and not state.replaced_sessions,
                    "A failed account lookup should clean up only the issued connection")
            require(run(["auth", "status"], cwd=remote)["data"]["sessionId"] == saved_id,
                    "A failed account lookup removed the saved connection")
            require(not failure["retryable"] and failure["recovery"] == pending["restart"],
                    "An already consumed login cannot be resumed after a network error")
            ok("failed account lookup preserves the previous CLI login")

            # Inject individual replies from the fixture, independent of timing or request volume.
            pending = run(["auth", "login", "--no-wait"], cwd=remote)["data"]
            request = ["auth", "wait", pending["loginId"]]
            state.exchange_limited = True
            failure = run(request, cwd=remote, expected=8)["error"]
            state.exchange_limited = False
            require(failure["retryable"] and failure["recovery"]["args"] == pending["next"][0]["args"] and
                    "Wait a minute" in failure["message"] and "auth wait" in failure["message"],
                    "A pending approval must retain its original wait command")
            state.me_limited = True
            failure = run(request, cwd=remote, expected=8)["error"]
            state.me_limited = False
            require(not failure["retryable"] and failure["recovery"] == pending["restart"] and
                    "Wait a minute" in failure["message"] and "auth wait" not in failure["message"],
                    "An already used approval needs a fresh login after the delay")
            require(failure["details"]["loginFlowRemoved"] and failure["details"]["remoteSessionRevoked"]
                    and run(["auth", "status"], cwd=remote)["data"]["sessionId"] == saved_id,
                    "Consumed login cleanup did not preserve the working connection")
            ok("pending and consumed device approvals offer different recovery commands")

            added = run(["context", "add", "office", "--url", origin], cwd=remote)["data"]
            require(added["active"] == "fixture", "A second context silently became the default")
            office = ["--context", "office", "auth"]

            def office_login():
                pending = run([*office, "login", "--no-wait"], cwd=remote)["data"]
                require(pending["restart"]["args"] == [*office, "login"], "Wrong office login command")
                return pending, [*office, "wait", pending["loginId"]]

            def check_consumed(failure, pending):
                require(failure["details"]["loginFlowRemoved"] and not failure["retryable"] and
                        failure["recovery"] == pending["restart"], "Recovery lost the original non-default context")
                require(run(["auth", "status"], cwd=remote)["data"]["sessionId"] == saved_id,
                        "A failed login displaced the original connection")

            for mode, seconds in [("incomplete", 900), ("approved", 0)]:
                pending, wait = office_login()
                state.device_reply, state.access_seconds = mode, seconds
                failure = run(wait, cwd=remote, expected=8)["error"]
                state.device_reply, state.access_seconds = "approved", 900
                require(failure["code"] == "invalid_auth_response", "Unexpected approval validation error")
                check_consumed(failure, pending)
            ok("incomplete and unusable approvals restart in the requested context")

            pending, wait = office_login()
            config_lock = config / "config.lock"
            saved_lock = config / "fixture-saved.lock"
            config_lock.rename(saved_lock)
            try:
                # Make only the configuration commit fail after credential storage succeeded.
                config_lock.mkdir()
                failure = run(wait, cwd=remote, expected=7)["error"]
            finally:
                if config_lock.is_dir():
                    config_lock.rmdir()
                saved_lock.rename(config_lock)
            require(failure["code"] == "login_context_update_failed" and
                    failure["details"]["previousCredentialRestored"] and failure["details"]["remoteSessionRevoked"],
                    "Context failure must restore the previous credential and close the new connection")
            check_consumed(failure, pending)
            ok("failed context commit rolls back and keeps the named recovery command")

            if os.name == "posix":
                pending, wait = office_login()
                state.pause_lookup = True
                child = subprocess.Popen(
                    [str(cli), "--output", "json", *wait], cwd=remote, env=env, stdin=subprocess.DEVNULL,
                    stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True,
                )
                try:
                    require(state.lookup_started.wait(timeout=10), "Account lookup was never reached")
                    child.send_signal(signal.SIGINT)
                    stdout, stderr = child.communicate(timeout=12)
                    failure = envelope(subprocess.CompletedProcess([], child.returncode, stdout, stderr), 130,
                                       "auth wait")["error"]
                finally:
                    state.pause_lookup = False
                    if child.poll() is None:
                        child.kill()
                        child.communicate(timeout=5)
                require(failure["code"] == "login_verification_interrupted" and
                        failure["details"]["remoteSessionRevoked"], "Interrupt left the issued connection active")
                check_consumed(failure, pending)
                ok("Ctrl+C during account lookup leaves the original login and requires a fresh approval")

            if os.name == "posix" and not any(Path(path).exists() for path in ("/.dockerenv", "/run/.containerenv")):
                check_browser_login(cli, state, remote, env, run, ok)
            else:
                print("NOT_RUN browser login: no replaceable browser launcher on this system", flush=True)

            state.access_seconds = 1
            state.session_id = str(uuid.uuid4())
            run(["auth", "login", "--account", "fixture"], cwd=remote)
            state.exchange_limited = True
            failure = run(["auth", "status"], cwd=remote, expected=3)["error"]
            state.exchange_limited = False
            require(failure["code"] == "refresh_result_unavailable" and not failure["retryable"]
                    and failure["details"]["reauthenticationRequired"] and failure["details"]["httpStatus"] == 429
                    and failure["recovery"]["args"] == ["--context", "fixture", "auth", "login"]
                    and "Wait a minute" in failure["message"],
                    "Renewal error must retain both the delay and the fresh login command")
            ok("renewal delay retains the new login requirement")

            state.fail_refresh = False
            state.session_id = str(uuid.uuid4())
            run(["auth", "login", "--account", "fixture"], cwd=remote)
            state.access_seconds = 900
            state.me_limited = True
            failure = run(["auth", "status"], cwd=remote, expected=3)["error"]
            state.me_limited = False
            require(failure["code"] == "refreshed_identity_invalid" and not failure["retryable"]
                    and failure["details"]["reauthenticationRequired"] and failure["details"]["httpStatus"] == 429
                    and failure["recovery"]["args"] == ["--context", "fixture", "auth", "login"]
                    and "Wait a minute" in failure["message"], "Renewed account lookup lost the restart command")
            ok("renewed account lookup delay requests a fresh login in its context")

            state.dev_address = True
            before = state.requests.count(("POST", "/auth/cli/device"))
            refused = run(["auth", "login", "--no-wait"], cwd=remote, expected=7)["error"]
            state.dev_address = False
            require(refused["code"] == "wrong_login_surface" and "business portal" in refused["message"]
                    and refused["details"]["surface"] == "dev_portal"
                    and refused["recovery"]["args"] == ["context", "list"]
                    and before == state.requests.count(("POST", "/auth/cli/device")),
                    "The CLI must explain a dev portal URL before opening a login")
            ok("development portal URL offers business portal selection without starting a device flow")

            state.actor = "second-fixture-person"
            state.session_id = str(uuid.uuid4())
            state.replaced_sessions.clear()
            switched = run(["auth", "login", "--account", "fixture"], cwd=remote)["data"]
            require(switched["accountChanged"] and "does not sign out" in switched["previousAccountNotice"]
                    and "previousSession" not in switched and not state.replaced_sessions,
                    "Switching accounts needs an explicit notice and must preserve the other account")
            again = run(["auth", "login", "--account", "fixture"], cwd=remote)["data"]
            require(not again.get("accountChanged") and "previousAccountNotice" not in again,
                    "Signing in as the same user must not report an account switch")
            ok("account switches explain what happens to the previous user")

    print(json.dumps({"passed": len(passed), "liveServicesUsed": False, "temporaryProjectsRemoved": True}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", required=True, type=Path, help="Native miy executable to inspect")
    options = parser.parse_args()
    executable = options.cli.resolve(strict=True)
    require(executable.is_file(), "--cli must be a file")
    check(executable)
