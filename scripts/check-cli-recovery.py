#!/usr/bin/env python3
"""CLI wire recovery against portal/console loopback fixtures with a synthetic server build.

Runs the real CLI's receipt check/journal/submit/resume paths. A deployment names the
server build that produced its image, so a temporary fake Docker executable only
records that it was called: it must never be. The separate POSIX preview check
simulates Docker stop errors and recovery. This does not validate server builds,
worker execution, or deployed services. Those require runtime regression.
Only Python's standard library and Git are needed. No global settings are changed.
"""

import argparse
from contextlib import contextmanager
from datetime import datetime, timedelta, timezone
import hashlib
from http.server import BaseHTTPRequestHandler
import importlib.util
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
from urllib.parse import parse_qs, urlsplit
import uuid


# Share the strict envelope/secret assertions with the existing output fixture.
spec = importlib.util.spec_from_file_location(
    "cli_output_contract", Path(__file__).with_name("check-cli-output.py")
)
output_contract = importlib.util.module_from_spec(spec)
spec.loader.exec_module(output_contract)
envelope = output_contract.envelope
require = output_contract.require
ACCESS = output_contract.SENTINEL
REFRESH = "miy_refresh_" + "r" * 48
DEVICE = "miy_device_" + "d" * 48
APP = "recovery-probe"
IMAGE = "sha256:" + "a" * 64
SHARED_API = {
    "added": [{"method": "GET", "path": "/shared/v1/items", "operation": "items", "summary": None}],
    "changed": [], "removed": [], "removalMayAffectCallers": False,
    "approvals": {"apps": 1, "readApps": 1, "writeApps": 0, "agent": False, "agentWrite": False},
}


def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()


def install_fake_docker(root, env):
    """Docker is on PATH only to prove that building and deploying never call it."""
    directory = root / "fake-tools"
    directory.mkdir()
    script = directory / ("docker.py" if os.name == "nt" else "docker")
    script.write_text(
        "#!/usr/bin/env python3\n"
        "import os, sys\n"
        "with open(os.environ['MIY_RECOVERY_DOCKER_LOG'], 'a', encoding='utf-8') as log:\n"
        "    log.write(' '.join(sys.argv[1:]) + '\\n')\n"
        "raise SystemExit(97)\n",
        encoding="utf-8",
    )
    script.chmod(0o700)
    if os.name == "nt":
        (directory / "docker.cmd").write_text(
            f'@"{sys.executable}" "{script}" %*\r\n', encoding="utf-8"
        )
    env["PATH"] = str(directory) + os.pathsep + env.get("PATH", "")
    env["MIY_RECOVERY_DOCKER_LOG"] = str(root / "docker-calls.txt")


def check_preview_stop(root, project, env, run):
    """A failed database shutdown must leave the preview recoverable by dev-stop."""
    env.pop("MIY_CODEX_PREVIEW_CONTROL", None)
    marker = project / ".miy" / "preview-run.json"
    marker.parent.mkdir(exist_ok=True)
    marker.write_text('{"runtime":"docker"}', encoding="utf-8")
    prefix = "miy-preview-" + hashlib.sha256(os.fsencode(project)).hexdigest()[:16]
    container_id = "b" * 64
    log = root / "preview-docker.jsonl"
    env.update(MIY_PREVIEW_TEST_PREFIX=prefix, MIY_PREVIEW_TEST_ID=container_id,
               MIY_PREVIEW_TEST_LOG=str(log))
    # Reuse the executable already first in PATH. No Docker daemon or volume is needed.
    (root / "fake-tools" / "docker").write_text("""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
prefix = os.environ["MIY_PREVIEW_TEST_PREFIX"]
db_id = os.environ["MIY_PREVIEW_TEST_ID"]
mode = os.environ["MIY_PREVIEW_TEST_MODE"]
if args[0] == "ps":
    if args[-1] == "name=^/" + prefix + "-db$":
        print(db_id)
elif args == ["inspect", db_id]:
    label = "other" if mode == "foreign" else prefix
    print(json.dumps([dict(Id=db_id, Name="/" + prefix + "-db",
                           Config=dict(Labels={"org.miy.preview": label}))]))
elif args[:2] != ["network", "ls"]:
    with open(os.environ["MIY_PREVIEW_TEST_LOG"], "a", encoding="utf-8") as out:
        print(json.dumps(args), file=out)
    if args[0] == "stop" and mode == "error":
        raise SystemExit(1)
""", encoding="utf-8")
    stop = ["stop", "--timeout", "-1", container_id]
    for mode, expected in (("foreign", []), ("error", [stop]), ("retry", [stop, ["rm", container_id]])):
        env["MIY_PREVIEW_TEST_MODE"] = mode
        log.write_text("", encoding="utf-8")
        result = run(["app", "dev-stop"], cwd=project, expected=0 if mode == "retry" else 7)
        require([json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()] == expected,
                "Unexpected Docker mutation during preview cleanup")
        require(marker.exists() == (mode != "retry"), "Incorrect preview cleanup marker")
        if mode == "retry":
            require(result["data"] == {"completed": True, "cleanupComplete": True, "databaseDataRetained": True},
                    "Missing cleanup confirmation")
        else:
            require(result["error"]["code"] == "preview_cleanup_failed" and
                    result["error"]["recovery"]["args"] == ["app", "dev-stop"], "Missing recovery")


class Fixture:
    def __init__(self, config):
        self.config = config
        self.login_id = str(uuid.uuid4())
        self.session_id = str(uuid.uuid4())
        self.build_id = str(uuid.uuid4())
        self.receipt = None
        self.build_override = {}
        self.build_checks = 0
        self.request_id = None
        self.job = None
        self.requests = []
        self.surface_requests = []
        self.failures = []
        self.runtime_posts = 0
        self.lifecycle_posts = 0
        self.lifecycle_preflights = 0
        self.promote_preflights = 0
        self.deploy_installation = None
        self.downgrade = False
        self.retry_job = None
        self.retry_posts = []
        self.lifecycle_jobs = []
        self.lifecycle_permission_restored = False
        self.lifecycle_generation = 1
        self.instance_id = str(uuid.uuid4())
        self.other_instance_id = str(uuid.uuid4())
        self.installation_id = str(uuid.uuid4())
        self.release_id = str(uuid.uuid4())
        self.first_submission = None

    def build(self):
        """The succeeded server build the project's receipt names."""
        return {"id": self.build_id, "action": "build", "environment": "dev", "actor": "fixture-user", "userId": "fixture-user",
                "appId": APP, "sourceCommit": self.receipt["sourceCommit"], "archiveHash": self.receipt["archiveHash"],
                "sizeBytes": 1024, "platform": "linux/amd64", "status": "succeeded", "imageId": IMAGE,
                "version": self.receipt["version"], "bundleVersion": self.receipt["bundleVersion"], **self.build_override}

    def journal(self, request_id):
        path = self.config / "journal" / f"{request_id}.json"
        require(path.is_file(), "Submission arrived before a durable request journal existed")
        entry = json.loads(path.read_bytes())
        require(entry["requestId"] == request_id, "Journal request identity differs")
        require(entry["context"] == "fixture" and entry["appId"] == APP, "Journal target differs")
        require(entry["userId"] == "fixture-user", "Journal actor differs")
        require(entry["payload"]["idempotencyKey"] == request_id, "Checked submission key missing")
        require("upload" not in entry, "Journal still records an image upload")
        if self.retry_job:
            original = self.retry_job["id"]
            require(entry["submitPath"] == f"/api/v1/runtime/jobs/{original}/retry" and entry["retryOf"] == original,
                    "Retry journal does not name the failed job")
            require(entry["intent"]["imageId"] == IMAGE and entry["payload"]["appId"] == APP
                    and "imageId" not in entry["payload"], "Retry must inherit the original job's image")
        else:
            require(entry["submitPath"] == f"/api/v1/apps/{APP}/runtime", "Checked submission path missing")
            expected_image = IMAGE if entry["intent"]["action"] == "deploy" else None
            require(entry["payload"]["imageId"] == expected_image, "Checked image differs")
            require(entry.get("serverBuild") == (self.receipt if expected_image else None), "Journal does not name the server build of its image")
        require(entry["payload"]["expectedState"]["target"] == {"appId": APP, "environment": "dev"}, "Expected target missing")
        require(entry["payloadHash"] == hashlib.sha256(canonical(entry["payload"])).hexdigest(), "Checked payload hash missing or different")
        head = self.config / "journal" / f"head-{entry['inputHash']}.json"
        require(json.loads(head.read_bytes())["requestId"] == request_id, "Complete journal was not published")
        return entry


@contextmanager
def fixture_server(config):
    state = Fixture(config)

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def send_json(self, status, body, cookie=False):
            encoded = json.dumps(body).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(encoded)))
            if cookie:
                self.send_header("Set-Cookie", "fixture=synthetic; Path=/; HttpOnly")
            self.end_headers()
            try:
                self.wfile.write(encoded)
            except (BrokenPipeError, ConnectionResetError):
                pass

        def authenticated(self):
            require(
                (self.headers.get("Cookie") == "fixture=synthetic" if self.server.surface == "console"
                 else self.headers.get("Authorization") == f"Bearer {ACCESS}"),
                "Fixture request omitted authentication",
            )

        def lose_ack(self):
            # Consume and commit the entire request, then drop its acknowledgement.
            self.close_connection = True
            try:
                self.connection.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            self.connection.close()

        def do_GET(self):
            try:
                self.get()
            except Exception as error:
                state.failures.append(str(error))
                self.send_json(500, {"error": {"code": "fixture_validation_failed"}})

        def get(self):
            state.requests.append(("GET", self.path))
            path = urlsplit(self.path).path
            state.surface_requests.append((self.server.surface, "GET", path))
            query = parse_qs(urlsplit(self.path).query)
            if path == "/api/v1/cli/install":
                if self.server.surface != "portal" or any(self.headers.get(key) for key in ("Authorization", "Cookie", "x-miy-csrf", "x-miy-report-key")):
                    state.failures.append("Private credentials or a non-portal installer request")
                self.send_json(200, {"schemaVersion": 1, "serverUrl": state.portal_origin, "downloads": []})
                return
            if path == "/auth/options":
                self.send_json(200, {"developmentLogin": True, "surface": self.server.surface,
                                     "portalOrigin": state.portal_origin, "consoleOrigin": state.console_origin})
                return
            if self.server.surface == "console":
                if path != "/api/v1/me":
                    self.send_json(403, {"error": {"code": "wrong_browser_purpose"}})
                else:
                    self.authenticated()
                    self.send_json(200, {"id": "fixture-user", "csrf": "fixture-csrf"})
                return
            known_job = next((job for job in [state.job, state.retry_job, *state.lifecycle_jobs]
                              if job and path == f"/api/v1/runtime/jobs/{job['id']}"), None)
            if path != "/api/v1/capabilities":
                self.authenticated()
            if path == "/api/v1/capabilities":
                self.send_json(200, {"schemaVersion": 1, "cliContractVersion": 1, "runtimePlatform": "linux/amd64", "features": ["auth.device.v1", "auth.sessions.v1", "runtime.preflight.v2", "runtime.jobs.v1", "runtime.events.v1", "runtime.retry.v1", "app.builds.v1", "app.instances.v1"]})
            elif path == "/api/v1/app-keys/different-app/development-context":
                self.send_json(200, {"target": {"appId": "different-app", "appKey": "different-app", "appInstanceId": state.other_instance_id}})
            elif path in (f"/api/v1/app-keys/{APP}/development-context",
                          f"/api/v1/app-instances/{state.instance_id}/development-context"):
                self.send_json(200, {"target": {"appId": APP, "appKey": APP, "appInstanceId": state.instance_id}})
            elif path in (f"/api/v1/app-instances/{state.instance_id}", f"/api/v1/apps/{APP}"):
                self.send_json(200, {"app": {"id": APP, "appKey": APP, "appInstanceId": state.instance_id}})
            elif path == "/api/v1/me":
                self.send_json(200, {"id": "fixture-user", "csrf": "fixture-csrf"})
            elif path == f"/api/v1/builds/{state.build_id}":
                require(state.receipt is not None, "Build receipt checked before the project had one")
                state.build_checks += 1
                self.send_json(200, state.build())
            elif path == "/api/v1/runtime/jobs":
                require(query.get("appId") == [APP], "Recovery lookup omitted app scope")
                require(state.request_id and query.get("requestId") == [state.request_id], "Recovery lookup changed request identity")
                self.send_json(200, {"jobs": [state.job] if state.job else [], "nextCursor": None})
            elif known_job:
                self.send_json(200, known_job)
            elif state.job and path == f"/api/v1/runtime/jobs/{state.job['id']}/events":
                terminal = state.job["status"] == "succeeded"
                sequence = 2 if terminal else 1
                after = query.get("after", [None])[0]
                cursor = f"fixture-cursor-{sequence}"
                events = [] if after == cursor else [{"cursor": cursor, "sequence": sequence, "createdAt": "2026-01-01T00:00:00Z", "job": state.job}]
                self.send_json(200, {"jobId": state.job["id"], "events": events, "nextCursor": cursor, "terminal": terminal, "status": state.job["status"]})
            else:
                self.send_json(404, {"error": {"code": "not_found"}})

        def do_POST(self):
            try:
                self.post()
            except Exception as error:
                state.failures.append(str(error))
                self.send_json(500, {"error": {"code": "fixture_validation_failed"}})

        def post(self):
            state.requests.append(("POST", self.path))
            state.surface_requests.append((self.server.surface, "POST", self.path))
            raw = self.rfile.read(int(self.headers.get("Content-Length", "0")))
            browser_path = self.path == "/auth/development" or self.path == f"/api/v1/cli/devices/{state.login_id}/decision"
            if browser_path:
                if self.server.surface != "console" or self.headers.get("Origin") != state.console_origin:
                    state.failures.append("Browser approval escaped the console origin")
                    self.send_json(403, {"error": {"code": "wrong_browser_purpose"}})
                elif self.path == "/auth/development":
                    self.send_json(200, {}, cookie=True)
                else:
                    self.authenticated()
                    require(self.headers.get("x-miy-csrf") == "fixture-csrf", "Console approval omitted CSRF")
                    require(json.loads(raw) == {"userCode": "ABCDE-FGHJK", "decision": "approve"}, "Console approval changed the device code")
                    self.send_json(200, {"approved": True})
                return
            if self.server.surface == "console":
                self.send_json(403, {"error": {"code": "wrong_browser_purpose"}})
                return
            body = json.loads(raw or b"{}")
            if self.path == "/auth/cli/device":
                self.send_json(200, {"id": state.login_id, "deviceCode": DEVICE, "userCode": "ABCDE-FGHJK", "verificationPath": f"/cli/device/{state.login_id}", "expiresIn": 300, "interval": 1})
            elif self.path == "/auth/cli/token":
                self.send_json(200, {"status": "approved", "sessionId": state.session_id, "userId": "fixture-user", "accessToken": ACCESS, "refreshToken": REFRESH, "tokenType": "Bearer", "expiresIn": 900, "refreshExpiresAt": (datetime.now(timezone.utc) + timedelta(days=30)).isoformat()})
            elif self.path == f"/api/v1/apps/{APP}/runtime/preflight":
                self.authenticated()
                installation = state.deploy_installation if body["action"] == "deploy" else None
                if body["action"] == "promote":
                    # A release whose image an earlier CLI uploaded: accepted in dev, not built by the server.
                    state.promote_preflights += 1
                    self.send_json(200, {"input": body, "expectedState": {"target": body["target"], "installation": None}, "checks": [{"name": "authorization", "status": "passed", "code": None, "reason": None}, {"name": "releaseAcceptance", "status": "passed", "code": None, "reason": None}, {"name": "image", "status": "failed", "code": "server_build_required", "reason": None}], "changes": [], "canSubmit": False, "fullyChecked": False, "desiredState": "running", "requiresConfirmation": True, "preservesDatabase": True})
                    return
                if body["action"] in ["start", "stop"]:
                    state.lifecycle_preflights += 1
                    installation = {"installationId": state.installation_id, "releaseId": state.release_id, "generation": state.lifecycle_generation, "desiredState": "running", "runtimeStatus": "running", "dbStatus": "ready", "imageId": IMAGE}
                expected = {"target": body["target"], "installation": installation}
                impact = {"sharedApi": SHARED_API} if body["action"] == "deploy" else None
                if state.downgrade and impact:
                    expected["review"] = {"digest": "c" * 64, "promotionRequestId": None}
                    impact["versionDowngrade"] = {"current": "0.10.0", "requested": "0.9.1"}
                self.send_json(200, {"input": body, "expectedState": expected, "checks": [{"name": "authorization", "status": "passed", "code": None, "reason": None}], "changes": [], "canSubmit": True, "fullyChecked": True, "desiredState": "stopped" if body["action"] == "stop" else "running", "requiresConfirmation": state.downgrade, "preservesDatabase": True,
                                     "releaseImpact": impact})
            elif state.retry_job and self.path == f"/api/v1/runtime/jobs/{state.retry_job['id']}/retry":
                self.authenticated()
                entry = state.journal(body["idempotencyKey"])
                require(entry["payload"] == body and entry["submissionStatus"] == "sending",
                        "Retry POST preceded durable sending state")
                require(body["confirmed"] and body["expectedState"]["review"]["digest"] == "c" * 64,
                        "Retry lost the reviewed downgrade")
                state.retry_posts.append(body)
                state.request_id = body["idempotencyKey"]
                if len(state.retry_posts) == 2:
                    require(state.retry_posts[0] == body, "Retry changed the saved request")
                    state.job = {**state.retry_job, "id": str(uuid.uuid4()), "requestId": state.request_id,
                                 "status": "running", "step": "migration", "retryOf": state.retry_job["id"],
                                 "errorCode": None, "failureClass": None, "retryable": False}
                # First attempt never accepted. Second accepted, but acknowledgement lost.
                self.lose_ack()
            elif self.path == f"/api/v1/apps/{APP}/runtime":
                self.authenticated()
                if body["action"] in ["start", "stop"]:
                    self.lifecycle(body)
                    return
                state.runtime_posts += 1
                entry = state.journal(body["idempotencyKey"])
                require(entry["payload"] == body and entry["submissionStatus"] == "sending", "Runtime POST preceded durable sending state")
                require(body["action"] == "deploy" and body["imageId"] == IMAGE, "Runtime changed checked input")
                if state.first_submission is None:
                    # The first request is lost before the server records anything.
                    state.first_submission = body
                    state.request_id = body["idempotencyKey"]
                    self.lose_ack()
                    return
                require(body == state.first_submission, "Resubmission changed the saved key or payload")
                # One complete RuntimeJob is shared by detail, page and events.
                state.job = {
                    "id": str(uuid.uuid4()),
                    "requestId": body["idempotencyKey"],
                    "appId": APP,
                    "environment": "dev",
                    "action": "deploy",
                    "status": "running",
                    "step": "migration",
                    "errorCode": None,
                    "failureClass": None,
                    "retryable": False,
                    "retryOf": None,
                    "imageId": IMAGE,
                    "installationId": state.installation_id,
                    "releaseId": state.release_id,
                    "createdAt": "2026-01-01T00:00:00Z",
                }
                self.lose_ack()
            else:
                state.failures.append("Unexpected mutating request")
                self.send_json(405, {"error": {"code": "fixture_unexpected_mutation"}})

        def lifecycle(self, body):
            state.lifecycle_posts += 1
            entry = state.journal(body["idempotencyKey"])
            require(entry["payload"] == body and entry["submissionStatus"] == "sending", "Lifecycle POST preceded complete durable request")
            require(body["expectedState"]["installation"]["generation"] == state.lifecycle_generation, "New lifecycle request reused a stale expected state")
            require(body["idempotencyKey"] not in [job["requestId"] for job in state.lifecycle_jobs], "New lifecycle command reused a failed request key")
            restored = state.lifecycle_permission_restored
            job = {
                "id": str(uuid.uuid4()),
                "requestId": body["idempotencyKey"],
                "appId": APP,
                "environment": "dev",
                "action": body["action"],
                "status": "succeeded" if restored else "failed",
                "step": "complete" if restored else "queued",
                "errorCode": None if restored else "permission_revoked",
                "failureClass": None if restored else "never",
                "retryable": False,
                "retryOf": None,
                "imageId": None,
                "installationId": state.installation_id if restored else None,
                "releaseId": state.release_id if restored else None,
                "createdAt": "2026-01-01T00:00:00Z",
            }
            state.lifecycle_jobs.append(job)
            self.send_json(200, job)

    with output_contract.surface_servers(Handler, state) as fixture:
        yield fixture


def check(cli):
    passed = []

    def ok(name):
        passed.append(name)
        print(f"PASS {name}", flush=True)

    with tempfile.TemporaryDirectory(prefix="miy-cli-recovery-") as temporary:
        root = Path(temporary).resolve()
        config = root / "private-config"
        project = root / "한글 recovery app"
        env = dict(os.environ)
        env.update(MIY_CONFIG_DIR=str(config), MIY_CREDENTIAL_BACKEND="file", NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost", RUST_LOG="off", GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
        env.pop("MIY_CONTEXT", None)
        install_fake_docker(root, env)

        def run(args, cwd=root, expected=0, command=None, input_data=None):
            result = subprocess.run([str(cli), "--output", "json", *args], cwd=cwd, env=env,
                                    stdin=subprocess.DEVNULL if input_data is None else None, input=input_data,
                                    stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=30, check=False)
            require(all(secret.encode() not in result.stdout + result.stderr for secret in [ACCESS, REFRESH, DEVICE]), "Private fixture credential appeared in output")
            return envelope(result, expected, command)

        with fixture_server(config) as (state, origin):
            run(["context", "add", "fixture", "--url", origin])
            run(["--context", "fixture", "auth", "login", "--account", "fixture"])
            output_contract.check_development_surfaces(state)
            require(not state.failures, "Development login crossed an authentication boundary")
            ok("development login discovers the console and keeps browser approval off the portal")
            run(["--context", "fixture", "app", "init", str(project), "--id", APP, "--name", "Recovery fixture"])

            def git(*args):
                result = subprocess.run(["git", "-c", "user.name=MIY fixture", "-c", "user.email=fixture@localhost", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false", *args], cwd=project, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True, timeout=30)
                return result.stdout.decode().strip()

            git("-c", "init.templateDir=", "init", "--quiet")
            git("add", ".")
            git("commit", "--quiet", "-m", "Synthetic recovery project")
            manifest = json.loads((project / "manifest.json").read_bytes())
            bundle = json.loads((project / "miy.bundle.json").read_bytes())["bundleVersion"]
            metadata = {"appId": APP, "version": manifest["version"], "sourceCommit": git("rev-parse", "HEAD"), "bundleVersion": bundle, "imageId": IMAGE, "platform": "linux/amd64"}
            (project / "dist").mkdir(exist_ok=True)

            def save_build(image):
                (project / "dist/image.json").write_text(json.dumps(image), encoding="utf-8")
                (project / "dist/build.json").write_text(json.dumps(metadata), encoding="utf-8")
                require(git("status", "--porcelain") == "", "Synthetic metadata unexpectedly dirtied source")

            deploy = ["--context", "fixture", "app", "deploy", "--no-wait"]
            # A completed asynchronous build can supply either missing local receipt.
            for missing in ("image.json", "build.json"):
                save_build(metadata)
                (project / "dist" / missing).unlink()
                failure = run(deploy, cwd=project, expected=7, command="app deploy")["error"]
                require(failure["code"] == "build_required"
                        and "miy job resume BUILD_ID --environment dev" in failure["message"],
                        f"Missing {missing} did not explain how to recover the existing build")
            # What an earlier CLI left behind: a locally built image with no server build.
            save_build(metadata)
            state.requests.clear()
            result = run(deploy, cwd=project, expected=6, command="app deploy")
            require(result["error"]["code"] == "server_build_required", "A locally built image was not refused")
            require(result["error"]["recovery"]["args"] == ["app", "build"], "The refusal must name the server build command")
            allowed_reads = {("GET", f"/api/v1/app-keys/{APP}/development-context"), ("GET", "/api/v1/capabilities")}
            require(set(state.requests) <= allowed_reads and not (config / "journal").exists(),
                    "A refused local image performed more than target discovery or left a journal")
            ok("a locally built image is refused before build lookup, preflight or submission; recovery names app build")

            state.receipt = {"context": "fixture", "origin": origin, "userId": "fixture-user", "jobId": state.build_id, "appId": APP,
                             "version": manifest["version"], "bundleVersion": bundle, "sourceCommit": metadata["sourceCommit"],
                             "archiveHash": "c" * 64, "platform": "linux/amd64", "imageId": IMAGE}
            save_build({**metadata, "serverBuild": state.receipt})
            for override in [{"status": "running", "imageId": None}, {"imageId": "sha256:" + "b" * 64}, {"sourceCommit": "d" * 40}]:
                state.build_override = override
                result = run(deploy, cwd=project, expected=6, command="app deploy")
                require(result["error"]["code"] == "server_build_not_ready", "An unconfirmed build receipt was accepted")
            require(state.build_checks == 3 and state.runtime_posts == 0 and not (config / "journal").exists(), "An unconfirmed receipt created a request")
            ok("unfinished, other-image and other-source builds are refused before preflight or submission")

            state.build_override = {}
            review_output = run(deploy + ["--dry-run"], cwd=project, command="app deploy")
            reviewed = review_output["data"]
            require(reviewed.get("releaseImpact", {}).get("sharedApi") == SHARED_API and state.runtime_posts == 0,
                    "A dry-run must preserve the shared API impact without submitting a job")
            plan_file = root / "reviewed-deploy.json"
            plan_file.write_text(json.dumps(review_output), encoding="utf-8-sig")
            guarded = deploy + ["--if-current", f"@{plan_file}"]
            # Someone installed and then stopped this app since the operator reviewed
            # the initial-install plan. A fresh preflight alone would permit a restart.
            state.deploy_installation = {"installationId": state.installation_id, "releaseId": state.release_id,
                                         "generation": 1, "desiredState": "stopped", "runtimeStatus": "stopped",
                                         "dbStatus": "ready", "imageId": IMAGE}
            changed = run(deploy + ["--if-current", "-"], cwd=project, expected=6,
                          command="app deploy", input_data=json.dumps(reviewed).encode())
            require(changed["error"]["code"] == "state_changed" and state.runtime_posts == 0
                    and not list((config / "journal").glob("*.json")), "A stale installation plan started work")
            ok("reviewed initial-install plan cannot reactivate a concurrently stopped app")
            reviewed_installation = state.deploy_installation
            state.downgrade = True
            older = run(deploy + ["--dry-run"], cwd=project, command="app deploy")
            require(older["data"]["requiresConfirmation"] and
                    older["data"]["releaseImpact"]["versionDowngrade"]["requested"] == "0.9.1",
                    "Dry-run omitted development version change")
            denied = run(deploy + ["--yes"], cwd=project, command="app deploy", expected=6)
            require(denied["error"]["code"] == "version_downgrade_review_required", "A blanket --yes accepted an older version")
            review_stdin = deploy + ["--if-current", "-", "--no-input"]
            ask = run(review_stdin, cwd=project, command="app deploy", expected=2, input_data=json.dumps(older).encode())
            require(ask["error"]["code"] == "confirmation_required", "Review alone skipped confirmation")
            older["data"]["releaseImpact"]["versionDowngrade"]["requested"] = "0.8.0"
            changed = run(review_stdin + ["--yes"], cwd=project, expected=6, command="app deploy",
                          input_data=json.dumps(older).encode())
            require(changed["error"]["code"] == "state_changed" and state.runtime_posts == 0
                    and not list((config / "journal").glob("*.json")), "An altered downgrade plan started work")
            ok("a lower dev version needs both a matching reviewed dry-run and explicit consent before submission")
            state.downgrade = False
            state.deploy_installation = None
            result = run(guarded, cwd=project, expected=8, command="app deploy")
            require(not state.failures, "Fixture contract checks failed: " + "; ".join(state.failures))
            require(result["error"]["code"] == "submission_result_unknown", "A lost submission was not recoverable")
            require(state.runtime_posts == 1 and state.job is None, "The lost submission was not sent exactly once")
            request_id = state.request_id
            require(result["error"]["details"]["requestId"] == request_id, "Submission error lost recovery identity")
            ok("complete checked journal naming the server build precedes submission; a lost request keeps its identity")

            resume = ["--context", "fixture", "--app", APP, "job", "resume", request_id, "--environment", "dev", "--no-wait"]
            for flag, value in [("--app", "different-app"), ("--environment", "prod")]:
                wrong = list(resume)
                wrong[wrong.index(flag) + 1] = value
                before = len(state.requests)
                result = run(wrong, cwd=project, expected=6, command="job resume")
                require(result["error"]["code"] == "resume_target_mismatch", "Explicit resume target mismatch was not rejected")
                require(not any(method == "POST" for method, _ in state.requests[before:]), "Mismatched target caused mutation")
            ok("explicit app and environment mismatch cannot resume a dev mutation")

            state.build_override = {"status": "failed", "imageId": None}
            result = run(resume, cwd=project, expected=6, command="job resume")
            require(result["error"]["code"] == "server_build_not_ready", "Resume resubmitted without confirming its server build")
            require(state.runtime_posts == 1, "An unconfirmed receipt was resubmitted")
            state.build_override = {}
            result = run(resume, cwd=project, expected=8, command="job resume")
            require(not state.failures, "Fixture contract checks failed: " + "; ".join(state.failures))
            require(result["error"]["code"] == "submission_result_unknown", "Lost runtime acknowledgement was not recoverable")
            require(state.runtime_posts == 2 and state.job, "Resume did not resubmit the original request exactly once")
            recovered = run(resume, cwd=project, command="job resume")["data"]
            require(recovered["id"] == state.job["id"], "Resume did not recover the accepted job")
            entry = state.journal(request_id)
            require(entry["jobId"] == state.job["id"] and entry["payload"] == state.first_submission, "Resume changed the saved request or lost the job")
            require(state.runtime_posts == 2, "Recovering the accepted job submitted again")
            ok("resume confirms the build again, resubmits the original key and payload once, then recovers the accepted job")

            before = len(state.requests)
            timed_out = run(["--context", "fixture", "job", "watch", state.job["id"], "--timeout", "1"], cwd=project, expected=8, command="job watch")
            require(timed_out["error"]["code"] == "job_watch_timeout", "Observation timeout contract changed")
            require(timed_out["error"]["details"]["remoteWorkCancelled"] is False, "Observation timeout claimed cancellation")
            require(all(method == "GET" for method, _ in state.requests[before:]), "Observation timeout issued a mutation")
            state.job["status"] = "succeeded"
            state.job["step"] = "complete"
            completed = run(resume[:-1], cwd=project, command="job resume")["data"]
            require(completed["id"] == recovered["id"] and completed["status"] == "succeeded", "Observation failed to resume the same remote job")
            require(state.journal(request_id)["sequence"] == 2, "Event cursor did not advance across timeout recovery")
            require(state.runtime_posts == 2, "Recovery repeated an accepted mutation")
            require(not state.failures, "Fixture contract checks failed: " + "; ".join(state.failures))
            ok("timeout only stops observation; cursor resume completes the same job without another submission")

            # A new explicit lifecycle command may perform fresh admission after
            # permission/state recovery. It is distinct from retrying a Never job.
            for action in ["start", "stop"]:
                state.lifecycle_permission_restored = False
                args = ["--context", "fixture", "--app", APP, "app", action, "--environment", "dev", "--no-wait"]
                failed = run(args, cwd=project, command=f"app {action}")["data"]
                require(failed["status"] == "failed" and failed["errorCode"] == "permission_revoked", "Fixture did not return a typed permission failure")
                denied = run(["--context", "fixture", "--app", APP, "job", "retry", failed["id"], "--environment", "dev", "--no-wait"], cwd=project, expected=6, command="job retry")
                require(denied["error"]["code"] == "retry_not_allowed", "Never-class failure became retryable")
                state.lifecycle_permission_restored = True
                state.lifecycle_generation += 1
                before = state.lifecycle_preflights
                fresh = run(args, cwd=project, command=f"app {action}")["data"]
                require(fresh["status"] == "succeeded", "Restored lifecycle remained blocked by its prior failure")
                require(fresh["id"] != failed["id"] and fresh["requestId"] != failed["requestId"], "Fresh lifecycle command reused the failed job/request")
                require(state.lifecycle_preflights == before + 1, "Fresh lifecycle skipped current admission")
                require(state.journal(fresh["requestId"])["payload"]["expectedState"]["installation"]["generation"] == state.lifecycle_generation, "Fresh lifecycle journal retained the failed expected state")
            require(state.lifecycle_preflights == state.lifecycle_posts == 4, "Lifecycle scenario created unexpected admission/mutation counts")
            require(state.runtime_posts == 2, "Lifecycle recovery replayed deployment requests")
            require(not (root / "docker-calls.txt").exists(), "Deployment or recovery invoked Docker")
            require(not state.failures, "Fixture contract checks failed: " + "; ".join(state.failures))
            ok("failed start/stop remains nonretryable; restored explicit commands use fresh preflight and new request/job IDs")
            posts = sum(1 for method, _ in state.requests if method == "POST")
            promote = ["--context", "fixture", "--app", APP, "--yes", "app", "promote", "--environment", "prod", "--release", state.release_id, "--no-wait"]
            refused = run(promote, cwd=project, expected=6, command="app promote")["error"]
            require(refused["code"] == "server_build_required" and refused["recovery"]["args"] == ["app", "build"], "A release the server did not build must name the server build command")
            require(state.promote_preflights == 1 and sum(1 for method, path in state.requests if method == "POST") == posts + 1, "A refused promotion did more than read its plan")
            require(not state.failures, "Fixture contract checks failed: " + "; ".join(state.failures))
            ok("promotion of a release whose image the server did not build is refused from the plan and names app build")
            state.retry_job = {**state.job, "id": str(uuid.uuid4()), "requestId": str(uuid.uuid4()),
                               "status": "failed", "step": "prepare", "retryable": True,
                               "failureClass": "after_preflight", "errorCode": "docker_unavailable"}
            state.job = None
            state.downgrade = True
            state.deploy_installation = reviewed_installation
            base = ["--context", "fixture", "--app", APP, "--no-input", "job"]
            retry = base + ["retry", state.retry_job["id"], "--environment", "dev", "--no-wait"]
            plan = run(retry + ["--dry-run"], cwd=project, command="job retry")
            require(plan["data"]["retryOf"] == state.retry_job["id"] and plan["data"]["requiresConfirmation"],
                    "Retry dry-run did not identify the failed job and downgrade")
            denied = run(retry + ["--yes"], cwd=project, expected=6, command="job retry")
            require(denied["error"]["code"] == "version_downgrade_review_required", "Retry lost review requirement")
            pinned = retry + ["--if-current", "-", "--yes"]
            swapped = {**plan["data"], "retryOf": str(uuid.uuid4())}
            wrong = run(pinned, cwd=project, expected=6, command="job retry", input_data=json.dumps(swapped).encode())
            require(wrong["error"]["code"] == "preflight_target_mismatch" and not state.retry_posts,
                    "A different job's review authorized a retry")
            lost = run(pinned, cwd=project, expected=8, command="job retry", input_data=json.dumps(plan).encode())
            require(lost["error"]["code"] == "submission_result_unknown" and len(state.retry_posts) == 1,
                    f"A lost retry submission was not recoverable ({lost['error']['code']}, {len(state.retry_posts)} sends, {len(state.failures)} fixture issues)")
            resume_retry = base + ["resume", state.request_id, "--environment", "dev", "--no-wait"]
            denied = run(resume_retry, cwd=project, expected=2, command="job resume")
            require(denied["error"]["code"] == "confirmation_required" and len(state.retry_posts) == 1,
                    "Unacknowledged downgrade was resubmitted without confirmation")
            lost = run(resume_retry + ["--yes"], cwd=project, expected=8, command="job resume")
            require(lost["error"]["code"] == "submission_result_unknown" and state.job, "Lost retry acknowledgement")
            recovered = run(resume_retry, cwd=project, command="job resume")["data"]
            require(recovered["id"] == state.job["id"] and recovered["retryOf"] == state.retry_job["id"]
                    and len(state.retry_posts) == 2 and not state.failures, "Accepted retry was not recovered exactly once")
            ok("a downgrade retry pins its failed job, reconfirms an unsent retry and recovers a lost acknowledgement")
            counts = {"deployment": {"dockerCalls": 0, "buildReceiptChecks": state.build_checks, "runtimePosts": state.runtime_posts}, "lifecycle": {"preflights": state.lifecycle_preflights, "runtimePosts": state.lifecycle_posts, "failedJobs": 2, "freshSuccessfulJobs": 2}}

        if os.name == "posix":
            check_preview_stop(root, project, env, run)
            ok("preview stops its own database before removal and retains the marker on failure")

    print(json.dumps({"passed": len(passed), "scope": "CLI wire/client recovery", "counts": counts, "liveServicesUsed": False, "realDockerUsed": False, "temporaryProjectsRemoved": True}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", required=True, type=Path, help="Native miy executable to inspect")
    options = parser.parse_args()
    executable = options.cli.resolve(strict=True)
    require(executable.is_file(), "--cli must be a file")
    check(executable)
