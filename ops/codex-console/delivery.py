"""MIY web review stays in the broker. Workers use app-specific dev grants."""

import asyncio
import contextlib
import hashlib
import json
import os
import re
import shutil
import tarfile
import tempfile
import time
import urllib.error
import urllib.request
import uuid
from collections import defaultdict
from datetime import datetime
from pathlib import Path

from artifacts import Files
from native import Failure
from readiness import marked
from sandbox import capture, execute, private

EXECUTION_ACTIONS = ("read", "build", "dev_session", "deploy")


def execution_context(grant_id):
    # The CLI keys its build and deployment recovery journals by context.
    return "codex-grant-" + grant_id


def grant_expiry(identity, owner, app, instance, grant_id, planning):
    scope = identity.get("delegation") or {}
    actions = {"read"} if planning else set(EXECUTION_ACTIONS)
    context = "default" if planning else execution_context(grant_id)
    if (not grant_id or identity.get("authenticated") is not True or identity.get("userId") != owner
            or identity.get("context") != context or scope.get("id") != grant_id
            or scope.get("appId") != app or (instance and scope.get("appInstanceId") != instance)
            or scope.get("environment") != "dev" or set(scope.get("actions") or ()) != actions):
        raise marked(Failure("작업공간 위임의 사용자·앱·환경 또는 권한이 일치하지 않습니다.", 403),
                     kind="denied", code="grant_mismatch")
    try:
        return datetime.fromisoformat(scope["expiresAt"]).timestamp()
    except (KeyError, TypeError, ValueError):
        raise Failure("작업공간 위임 만료 시각을 확인할 수 없습니다.") from None


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


async def cli(args, **kw):
    """One CLI call. The browser sees only the error code; the typed error and the end of
    stderr stay on the failure as private evidence for diagnosis."""
    code, raw, errors = await execute(args, **kw)
    errors = errors.decode(errors="replace")
    try:
        doc = json.loads(raw)
        if not isinstance(doc, dict):
            raise ValueError
    except (ValueError, UnicodeError):
        raise marked(Failure("MIY CLI 실행 실패"), detail={"exit": code, "stderr": errors}) from None
    if code or not doc.get("ok"):
        err = doc.get("error") if isinstance(doc.get("error"), dict) else {}
        status = (err.get("details") or {}).get("httpStatus") if isinstance(err.get("details"), dict) else None
        raise marked(
            Failure(str(err.get("code", "miy_cli_error"))[:100], status if isinstance(status, int) and 500 <= status < 600 else 409),
            detail={"exit": code, "error": err, "stderr": errors})
    return doc.get("data")


async def cli_as(origin, args, **kw):
    """Record whose credential a CLI call used: the personal approval or the workspace delegation."""
    try:
        return await cli(args, **kw)
    except (Failure, TimeoutError) as error:
        raise marked(error, origin=origin)


class GrantLookupUnavailable(Failure):
    pass


async def grant_lookup(read, *args, **kwargs):
    for attempt in range(2):
        try:
            return await read(*args, **kwargs)
        except (Failure, TimeoutError) as error:
            code = str(error) if isinstance(error, Failure) else "network_timeout"
            if code not in {"network_timeout", "network_request_failed", "authentication_in_use",
                            "context_config_in_use", "auth_service_unavailable", "service_unavailable"} and getattr(error, "status", 0) < 500:
                raise
            if attempt:
                raise marked(GrantLookupUnavailable(f"권한 확인 일시 실패 ({code}). 잠시 후 다시 확인해 주세요.", 503),
                             kind="transient", code=code, detail=getattr(error, "detail", None)) from error


class RetiredApp(Failure):
    def __init__(self, previous):
        super().__init__(f"이전에 폐기한 앱 키입니다. 이전 앱 {previous}을 확인하고 이 키로 다시 등록할 수 있습니다.", 409)
        self.previous = previous


class Delivery:
    def __init__(self, linux, cfg):
        self.linux = linux
        self.cfg = cfg
        self.portal = cfg["portal"]
        self.checked = {}
        self.grant_locks = defaultdict(asyncio.Lock)

    def folder(self, owner):
        return private(self.linux.root / "operators" / owner)

    async def operator(self, owner, *args, timeout=110, profile=None):
        root = self.folder(owner)
        if profile is None:
            try:
                profile = str(uuid.UUID((root / "active").read_text()))
            except (FileNotFoundError, ValueError):
                raise marked(Failure("먼저 MIY CLI를 연결해 주세요."), kind="reapprove", code="miy_not_connected") from None
        root = private(root / profile)
        env = {
            "PATH": "/usr/bin:/bin",
            "HOME": str(root),
            "MIY_CONFIG_DIR": str(root / "config"),
            "MIY_CREDENTIAL_BACKEND": "file",
        }
        return await cli_as(
            "personal",
            [self.linux.tools / "miy", "--output", "json", "--no-input", *args],
            env=env,
            timeout=timeout,
        )

    async def connect(self, owner):
        profile = str(uuid.uuid4())
        await self.operator(
            owner, "context", "init", "--url", self.portal, profile=profile
        )
        flow = await self.operator(
            owner,
            "auth",
            "login",
            "--device-code",
            "--no-open",
            "--no-wait",
            profile=profile,
        )
        (self.folder(owner) / ("flow-" + str(uuid.UUID(flow["loginId"])))).write_text(
            profile
        )
        return {
            k: flow[k]
            for k in (
                "loginId",
                "verificationUrl",
                "userCode",
                "expiresIn",
                "expiresAt",
            )
        }

    async def wait(self, owner, login, require_allowed=None):
        root = self.folder(owner)
        link = root / ("flow-" + login)
        if not link.exists():
            raise Failure("승인 요청이 만료됐습니다.")
        profile = str(uuid.UUID(link.read_text()))
        try:
            await self.operator(
                owner, "auth", "wait", login, profile=profile, timeout=315
            )
        except Failure as original:
            # A service restart may follow native approval but precede activation.
            try:
                saved = await self.operator(owner, "auth", "status", profile=profile)
            except Failure:
                raise original from None
            if not saved.get("authenticated"):
                raise
        me = await self.operator(owner, "auth", "status", profile=profile)
        if me.get("userId") != owner or me.get("authenticated") is not True:
            await self.operator(owner, "auth", "logout", profile=profile)
            link.unlink(missing_ok=True)
            shutil.rmtree(root / profile, ignore_errors=True)
            raise Failure("웹에 로그인한 MIY 계정으로 승인해 주세요.", 403)
        if require_allowed:
            try:
                require_allowed(owner)
            except Failure:
                (root / ("retire-" + profile)).touch()
                await self.retire(owner)
                link.unlink(missing_ok=True)
                raise
        previous = root / "active"
        if previous.exists() and previous.read_text() != profile:
            old = str(uuid.UUID(previous.read_text()))
            (root / ("retire-" + old)).touch()
        (root / "active.new").write_text(profile)
        (root / "active.new").replace(root / "active")
        self.checked.pop(owner, None)
        await self.retire(owner)
        return {"connected": True}

    async def retire(self, owner):
        root = self.folder(owner)
        active = (root / "active").read_text() if (root / "active").exists() else None
        for marker in root.glob("retire-*"):
            profile = str(uuid.UUID(marker.name[7:]))
            if profile == active:
                continue
            try:
                await self.operator(owner, "auth", "logout", profile=profile)
            except (Failure, TimeoutError, OSError):
                continue
            marker.unlink(missing_ok=True)
            shutil.rmtree(root / profile, ignore_errors=True)

    async def disconnect(self, owner):
        root = self.folder(owner)
        pointer = root / "active"
        if pointer.exists():
            profile = str(uuid.UUID(pointer.read_text()))
            await self.operator(owner, "auth", "logout", profile=profile)
            pointer.unlink()
            self.checked.pop(owner, None)
            shutil.rmtree(root / profile, ignore_errors=True)
        await self.retire(owner)

    async def connection(self, owner):
        pointer = self.folder(owner) / "active"
        if not pointer.exists():
            return "unlinked"
        profile = pointer.read_text()
        cached = self.checked.get(owner)
        if cached and cached[0] == profile and cached[1] > time.monotonic():
            return cached[2]
        try:
            me = await self.operator(
                owner, "auth", "status", profile=str(uuid.UUID(profile)), timeout=10
            )
            state = (
                "connected"
                if me.get("authenticated") is True and me.get("userId") == owner
                else "reauth"
            )
        except Failure as e:
            state = (
                "reauth"
                if str(e)
                in {
                    "reauthentication_required",
                    "session_expired_or_revoked",
                    "unauthorized",
                    "credential_not_found",
                    "authentication_subject_mismatch",
                    "login_required",
                    "invalid_grant",
                    "refresh_reuse_detected",
                    "user_disabled",
                    "access_denied",
                    "forbidden",
                }
                else "unavailable"
            )
        except (TimeoutError, OSError, ValueError):
            state = "unavailable"
        self.checked[owner] = (profile, time.monotonic() + 15, state)
        return state

    async def verify(self, owner):
        try:
            me = await self.operator(owner, "auth", "status")
        except Failure as error:
            if str(error) in {"login_required", "unauthorized", "reauthentication_required",
                              "session_expired_or_revoked", "invalid_grant", "refresh_result_unavailable",
                              "refresh_reuse_detected", "credential_not_found"}:
                raise marked(Failure(f"MIY 개발 권한을 다시 승인해 주세요 ({error}).", 403), kind="reapprove",
                             code=str(error), detail=getattr(error, "detail", None)) from error
            raise
        if me.get("userId") != owner or me.get("authenticated") is not True:
            raise marked(Failure("현재 로그인한 계정으로 MIY 개발 권한을 다시 승인해 주세요.", 403),
                         kind="reapprove", code="authentication_subject_mismatch")
        return me

    async def api(self, owner, path, body=None):
        return await (await self.session(owner))(path, body)

    async def session(self, owner):
        """Verify the connected MIY account once; the caller reuses it for several reads."""
        me = await self.verify(owner)
        token = None
        profile = str(uuid.UUID((self.folder(owner) / "active").read_text()))
        for f in (self.folder(owner) / profile / "config" / "credentials").glob(
            "*.json"
        ):
            record = json.loads(f.read_bytes())
            try:
                c = json.loads(record["value"])
                if (
                    c["sessionId"] == me["sessionId"]
                    and c["userId"] == owner
                    and c["origin"] == self.portal
                ):
                    token = c["accessToken"]
                    break
            except (KeyError, TypeError, ValueError):
                continue
        if not token:
            raise marked(Failure("개인 MIY 연결을 다시 승인해 주세요."), kind="reapprove", code="credential_not_found")

        def request(path, body):
            data = None if body is None else json.dumps(body).encode()
            req = urllib.request.Request(
                self.portal + path,
                data=data,
                headers={
                    "Authorization": "Bearer " + token,
                    "Content-Type": "application/json",
                },
            )
            try:
                with urllib.request.build_opener(NoRedirect()).open(
                    req, timeout=15
                ) as r:
                    return json.loads(r.read(2 << 20))
            except urllib.error.HTTPError as e:
                try:
                    entry = json.load(e)["error"]
                    reason = entry["code"]
                    if reason == "app_dev_visibility_conflict":
                        raise Failure("이 키로 등록된 앱의 개발 테스트 범위가 다릅니다. 기존 앱을 선택해 현재 설정으로 계속하거나, 콘솔의 내 앱 → 앱 설정에서 dev 테스트 대상을 변경해 주세요.", 409)
                    if reason == "app_reregistration_required":
                        previous = str(uuid.UUID(entry["details"]["previousAppInstanceId"]))
                        raise RetiredApp(previous)
                except (KeyError, ValueError, TypeError):
                    reason = "miy_http_error"
                raise Failure(str(reason)[:100], e.code) from None

        async def call(path, body=None):
            return await asyncio.to_thread(request, path, body)

        return call

    def project_cli(self, room):
        try:
            with Files(self.linux.root / "rooms" / room).open("/work/app/miy.bundle.json") as (stream, _):
                lock = json.loads(stream.read(2 << 20))
            bundle = lock.get("bundleVersion") if isinstance(lock, dict) else None
            if not isinstance(bundle, str) or not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", bundle):
                raise ValueError
        except (Failure, ValueError) as error:
            raise marked(Failure("프로젝트의 miy.bundle.json을 확인해 주세요."),
                         kind="project", code="project_bundle_invalid") from error
        return self.published_cli(bundle)

    async def project(self, room, *args):
        binary = await asyncio.to_thread(self.project_cli, room)
        return await cli_as(
            "project",
            self.linux.worker(room, project_cli=binary)
            + ["/tools/miy", "--output", "json", "--no-input", *args]
        )

    async def project_identity(self, room, *, planning=False):
        return await cli_as("project", self.linux.worker(room, planning=planning) + [
            "/usr/local/bin/miy-platform", "--output", "json", "--no-input", "auth", "status",
        ])

    async def project_context(self, room, instance, *, planning=False):
        return await cli_as("project", self.linux.worker(room, planning=planning) + [
            "/usr/local/bin/miy-platform", "--no-input", "--output", "json",
            "--app-instance", instance, "app", "dev-context",
        ])

    async def report_cli(self, *args, stdin=None):
        root = private(self.linux.root / "reports")
        env = {"PATH": "/usr/bin:/bin", "HOME": str(root), "MIY_CONFIG_DIR": str(root / "config"),
               "MIY_CREDENTIAL_BACKEND": "file"}
        result = await cli([self.linux.tools / "miy", "--output", "json", "--no-input", "report", *args],
                           env=env, stdin=stdin, timeout=40)
        return str(uuid.UUID(result["id"]))

    def published_cli(self, bundle):
        archives = self.linux.tools.parent / "archives"
        catalog = json.loads((archives / "index.json").read_bytes())
        entry = catalog.get(bundle)
        if entry is None:
            raise marked(Failure(f"이 설치에 SDK {str(bundle)[:30]}용 게시 CLI가 없습니다."),
                         kind="operator", code="published_cli_missing")
        current = self.linux.tools / "miy"
        with current.open("rb") as f:
            if hashlib.file_digest(f, "sha256").hexdigest() == entry["binary"]:
                return current
        cache = private(self.linux.root / "cli-cache")
        binary = cache / entry["binary"]
        if not binary.exists():
            with tempfile.TemporaryDirectory(dir=cache) as tmp:
                new = Path(tmp) / "miy"
                with tarfile.open(
                    archives / (entry["sha256"] + ".tar.gz"), "r:gz"
                ) as tar:
                    member = tar.getmember("miy")
                    if not member.isfile() or member.size > 128 << 20:
                        raise marked(Failure("게시 CLI 패키지를 확인해 주세요."), kind="operator", code="published_cli_invalid")
                    with new.open("xb") as out:
                        shutil.copyfileobj(tar.extractfile(member), out)
                with new.open("rb") as f:
                    if hashlib.file_digest(f, "sha256").hexdigest() != entry["binary"]:
                        raise marked(Failure("게시 CLI 무결성 검사 실패"), kind="operator", code="published_cli_invalid")
                new.chmod(0o500)
                try:
                    os.link(new, binary)
                except FileExistsError:
                    pass
        return binary

    def select_cli(self, base, bundle):
        binary = self.published_cli(bundle)
        if binary == self.linux.tools / "miy":
            return
        target = base / "pinned-cli"
        if target.exists():
            if not target.samefile(binary):
                raise Failure("작업공간 CLI가 변경됐습니다.")
        else:
            os.link(binary, target)

    async def prepare(self, owner, room, app, name, release, app_key=None, instance=None):
        await self.verify(owner)
        base = private(self.linux.root / "rooms" / room)
        project = base / "project"
        # Assemble locally before publishing a workspace. Idempotent registration can be retried.
        if not (project / ".git").exists():
            with tempfile.TemporaryDirectory(dir=base) as temp:
                stage = Path(temp) / "app"
                worker = self.linux.worker(room, project=stage)
                global_cli = worker + ["/tools/miy", "--output", "json", "--no-input"]
                await cli(global_cli + ["context", "init", "--url", self.portal])
                if not release:
                    await cli(
                        global_cli + ["app", "init", ".", "--id", app_key or app, "--name", name]
                    )
                else:
                    tar = base / "verified-release.tar"
                    if not tar.exists():
                        download = Path(temp) / "release.tar"
                        await self.operator(
                            owner,
                            *(["--app-instance", instance] if instance else ["--app", app]),
                            "app",
                            "source",
                            "download",
                            "--release",
                            release,
                            "--out",
                            str(download),
                        )
                        download.rename(tar)
                    code, _ = await capture(
                        worker + ["python3", "/tools/restore.py"],
                        stdin=tar.read_bytes(),
                    )
                    if code:
                        raise Failure("릴리스 소스 복원 실패")
                    bundle = json.loads((stage / "miy.bundle.json").read_bytes())[
                        "bundleVersion"
                    ]
                    await asyncio.to_thread(self.select_cli, base, bundle)
                    worker = self.linux.worker(room, project=stage)
                    await cli(
                        worker
                        + [
                            "/tools/miy",
                            "--output",
                            "json",
                            "--no-input",
                            "app",
                            "setup",
                        ]
                    )
                for args in (
                    ["git", "init", "-q"],
                    ["git", "add", "."],
                    ["git", "commit", "-qm", "Initialize MIY workspace"],
                ):
                    if (await capture(worker + args))[0]:
                        raise Failure("Git 작업공간 준비 실패")
                stage.rename(project)
        if release:
            (base / "verified-release.tar").unlink(missing_ok=True)
        worker = self.linux.worker(room)
        code, commit = await capture(worker + ["git", "rev-parse", "HEAD"])
        if code:
            raise Failure("작업공간 기준 커밋 확인 실패")
        return commit.decode().strip()

    async def register(self, owner, app, name, previous=None, *, visibility=None):
        body = {"appKey": app, "name": name}
        if previous:
            body["previousAppInstanceId"] = previous
        if visibility is not None:
            body["devVisibility"] = visibility
        registration = await self.api(owner, "/api/v1/app-registrations", body)
        if (registration.get("appKey") != app or registration.get("requestedBy") != owner
                or registration.get("ownerSubject") != owner):
            raise Failure("앱 등록 계정을 확인해 주세요.")
        return registration

    async def find_submission(self, owner, app, key, image, instance=None):
        page = await self.operator(
            owner,
            *(["--app-instance", instance] if instance else ["--app", app]),
            "job",
            "list",
            "--environment",
            "dev",
            "--request-id",
            key,
        )
        entries = page["jobs"]
        if not entries:
            return None
        job = entries[0]
        if len(entries) != 1 or (
            job["requestId"],
            job["appId"],
            job["action"],
            job["environment"],
            job["imageId"],
        ) != (key, app, "deploy", "dev", image):
            raise Failure("게시 요청과 작업이 일치하지 않습니다.")
        return job

    async def installed(self, owner, app, job, image):
        if (
            job.get("status") != "succeeded"
            or job.get("imageId") != image
            or not job.get("releaseId")
        ):
            return False
        detail = await self.api(owner, f"/api/v1/apps/{app}")
        return any(
            i["environment"] == "dev"
            and i["appId"] == app
            and i["id"] == job["installationId"]
            and i["releaseId"] == job["releaseId"]
            and i["imageId"] == image
            and i["runtimeStatus"] == "running"
            for i in detail["installations"]
        )

    async def grant_records(self, owner, resource):
        args = ["--limit", "200"]
        while True:
            page = await self.operator(owner, *args, "auth", resource, "list")
            for record in page[resource]:
                yield record
            if not page.get("nextCursor"):
                return
            args = ["--limit", "200", "--cursor", page["nextCursor"]]

    async def confirm_revoked(self, owner, grant):
        async for remote in self.grant_records(owner, "delegations"):
            if remote["id"] != grant:
                continue
            if remote["revokedAt"] or datetime.fromisoformat(remote["expiresAt"]).timestamp() <= time.time():
                return True
            stored = self.linux.db.execute("SELECT session_id FROM room_grant WHERE grant_id=? AND state='active'", (grant,)).fetchone()
            async for session in self.grant_records(owner, "sessions"):
                matches = session["id"] == stored[0] if stored else (
                    session["clientName"] == remote["name"] and session["createdAt"] == remote["createdAt"])
                if matches:
                    return bool(session["revokedAt"]) or datetime.fromisoformat(session["expiresAt"]).timestamp() <= time.time()
            return False
        return False

    async def cleanup_grants(self, owner, room, planning):
        db = self.linux.db
        pending = db.execute("SELECT * FROM room_grant WHERE room=? AND planning=? AND state!='active'",
                             (room, planning)).fetchall()
        for item in pending:
            operation, grant = item["operation"], item["grant_id"]
            export = self.folder(owner) / ("grant-" + operation)
            export.unlink(missing_ok=True)
            try:
                if not grant:
                    # A create request may have committed before the CLI returned its ID.
                    async for remote in self.grant_records(owner, "delegations"):
                        if remote["name"] == "codex-" + operation:
                            grant = str(uuid.UUID(remote["id"]))
                            break
                    if not grant and time.time() < item["created"] + 86400:
                        continue
                if grant:
                    await self.operator(owner, "--yes", "auth", "delegations", "revoke", grant)
            except (Failure, TimeoutError, OSError):
                continue  # Durable work for the next recovery.
            if grant:
                profile = self.linux.profile(room, grant)
                if profile.exists():
                    shutil.rmtree(profile)
            db.execute("DELETE FROM room_grant WHERE operation=?", (operation,))

    async def recover_grants(self):
        pending = self.linux.db.execute(
            "SELECT DISTINCT r.owner,g.room,g.planning FROM room_grant g JOIN room r ON r.id=g.room WHERE g.state!='active'"
        ).fetchall()
        for owner, room, planning in pending:
            lock = self.grant_locks[room, planning]
            if not lock.locked():
                async with lock:
                    await self.cleanup_grants(owner, room, planning)

    async def grant(self, owner, room, app, *, planning=False, instance=None):
        async with self.grant_locks[room, planning]:
            return await self.replace_grant(owner, room, app, planning, instance)

    async def replace_grant(self, owner, room, app, planning, instance):
        await grant_lookup(self.verify, owner)
        db = self.linux.db
        await self.cleanup_grants(owner, room, planning)
        actions = ("read",) if planning else EXECUTION_ACTIONS
        operation = str(uuid.uuid4())
        export = self.folder(owner) / ("grant-" + operation)
        db.execute("INSERT INTO room_grant(operation,room,planning,state) VALUES(?,?,?,'issuing')",
                   (operation, room, planning))
        try:
            result = await self.operator(
                owner, "auth", "delegations", "create",
                *(["--app-instance", instance] if instance else ["--app", app]), "--environment", "dev",
                *(arg for action in actions for arg in ("--action", action)),
                "--name", "codex-" + operation, "--expires-in", "86400", "--credential-file", str(export),
            )
            scope = result["delegation"]
            grant = str(uuid.UUID(scope["id"]))
            db.execute("UPDATE room_grant SET grant_id=?,state='staging' WHERE operation=?", (grant, operation))
            if (scope.get("appId") != app or (instance and scope.get("appInstanceId") != instance)
                    or scope.get("environment") != "dev" or set(scope.get("actions") or ()) != set(actions)):
                raise marked(Failure("발급된 MIY 위임이 이 작업공간의 개발 권한과 다릅니다.", 403),
                             kind="denied", code="grant_scope_mismatch")
            worker = self.linux.worker(room, candidate=grant, planning=planning, initialize_home=True)
            platform = worker + ["/usr/local/bin/miy-platform", "--output", "json", "--no-input"]
            await cli(platform + (["context", "init"] if planning else ["context", "add", execution_context(grant)])
                      + ["--url", self.portal])
            await cli(worker + ["python3", "/tools/import_grant.py"], stdin=export.read_bytes())
            export.unlink()
            identity = await grant_lookup(cli, platform + ["auth", "status"])
            expires = grant_expiry(identity, owner, app, instance, grant, planning)
            if expires <= time.time():
                raise Failure("새 작업공간 위임이 이미 만료되었습니다.")
            if instance and not planning:
                await cli(platform + ["--app-instance", instance, "app", "bind"])

            # Worker selection, room metadata and retirement intent switch together.
            with db:
                db.execute("BEGIN IMMEDIATE")
                previous = db.execute("UPDATE room_grant SET state='retired' WHERE room=? AND planning=? AND state='active'",
                                      (room, planning))
                legacy = db.execute("SELECT grant_id,plan_grant_id FROM room WHERE id=?", (room,)).fetchone()
                old = legacy["plan_grant_id" if planning else "grant_id"]
                if old and not previous.rowcount:
                    db.execute("INSERT INTO room_grant(operation,room,planning,grant_id,state) VALUES(?,?,?,?,'retired')",
                               (str(uuid.uuid4()), room, planning, old))
                if planning:
                    db.execute("UPDATE room SET plan_grant_id=?, plan_grant_until=? WHERE id=?", (grant, int(expires), room))
                else:
                    db.execute("UPDATE room SET grant_id=? WHERE id=?", (grant, room))
                db.execute("UPDATE room_grant SET state='active',session_id=? WHERE operation=?",
                           (identity["sessionId"], operation))
        finally:
            export.unlink(missing_ok=True)
            await self.cleanup_grants(owner, room, planning)
        return grant

    async def review(self, owner, room, app):
        pinned = await self.project(room, "app", "source-pin")
        rc, out = await capture(self.linux.worker(room) + ["cat", "dist/image.json"])
        if rc:
            raise Failure("현재 커밋을 먼저 서버에서 빌드해 주세요.")
        receipt = json.loads(out)["serverBuild"]
        job = str(uuid.UUID(receipt["jobId"]))
        build = await self.api(owner, "/api/v1/builds/" + job)
        if (
            build.get("userId"),
            build.get("appId"),
            build.get("status"),
            build.get("sourceCommit"),
            build.get("archiveHash"),
        ) != (owner, app, "succeeded", pinned["sourceCommit"], pinned["archiveSha256"]):
            raise Failure("현재 소스와 서버 빌드가 일치하지 않습니다.")
        target = {
            "target": {"appId": app, "environment": "dev"},
            "action": "deploy",
            "imageId": build["imageId"],
            "releaseId": None,
        }
        plan = await self.api(owner, f"/api/v1/apps/{app}/runtime/preflight", target)
        if not plan["canSubmit"]:
            raise Failure("dev 배포 사전 점검 실패")
        return {
            "job": job,
            "app": app,
            "version": build["version"],
            "commit": build["sourceCommit"],
            "hash": build["archiveHash"],
            "image": build["imageId"],
            "state": plan["expectedState"],
        }
