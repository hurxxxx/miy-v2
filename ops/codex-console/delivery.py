"""MIY web review stays in the broker. Workers use app-specific dev grants."""

import asyncio
import contextlib
import hashlib
import json
import os
import shutil
import tarfile
import tempfile
import time
import urllib.error
import urllib.request
import uuid
from pathlib import Path

from artifacts import Files
from native import Failure
from sandbox import capture, private

EXECUTION_ACTIONS = ("read", "build", "dev_session", "deploy")


def execution_context(grant_id):
    # The CLI keys its build and deployment recovery journals by context.
    return "codex-grant-" + grant_id


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


async def cli(args, **kw):
    code, raw = await capture(args, **kw)
    try:
        doc = json.loads(raw)
    except (ValueError, UnicodeError):
        raise Failure("MIY CLI 실행 실패") from None
    if code or not doc.get("ok"):
        err = doc.get("error") or {}
        raise Failure(str(err.get("code", "miy_cli_error"))[:100])
    return doc.get("data")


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

    def folder(self, owner):
        return private(self.linux.root / "operators" / owner)

    async def operator(self, owner, *args, timeout=110, profile=None):
        root = self.folder(owner)
        if profile is None:
            try:
                profile = str(uuid.UUID((root / "active").read_text()))
            except (FileNotFoundError, ValueError):
                raise Failure("먼저 MIY CLI를 연결해 주세요.")
        root = private(root / profile)
        env = {
            "PATH": "/usr/bin:/bin",
            "HOME": str(root),
            "MIY_CONFIG_DIR": str(root / "config"),
            "MIY_CREDENTIAL_BACKEND": "file",
            "MIY_STATE_DIR": "/srv/miy-prod",
            "MIY_DATABASE_CONTAINER": "miy-prod-postgres-1",
        }
        return await cli(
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
        me = await self.operator(owner, "auth", "status")
        if me.get("userId") != owner or me.get("authenticated") is not True:
            raise Failure("MIY 로그인 계정이 다릅니다.", 403)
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
            raise Failure("개인 MIY 연결을 다시 승인해 주세요.")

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
        with Files(self.linux.root / "rooms" / room).open("/work/app/miy.bundle.json") as (stream, _):
            lock = json.loads(stream.read(2 << 20))
        return self.published_cli(lock["bundleVersion"])

    async def project(self, room, *args):
        binary = await asyncio.to_thread(self.project_cli, room)
        return await cli(
            self.linux.worker(room, project_cli=binary)
            + ["/tools/miy", "--output", "json", "--no-input", *args]
        )

    async def project_identity(self, room):
        return await cli(self.linux.worker(room) + [
            "/usr/local/bin/miy-platform", "--output", "json", "--no-input", "auth", "status",
        ])

    async def project_context(self, room, instance):
        return await cli(self.linux.worker(room) + [
            "/usr/local/bin/miy-platform", "--no-input", "--output", "json",
            "--app-instance", instance, "app", "dev-context",
        ])

    def published_cli(self, bundle):
        archives = self.linux.tools.parent / "archives"
        catalog = json.loads((archives / "index.json").read_bytes())
        entry = catalog.get(bundle)
        if entry is None:
            raise Failure(f"이 설치에 SDK {str(bundle)[:30]}용 게시 CLI가 없습니다.")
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
                        raise Failure("게시 CLI 패키지를 확인해 주세요.")
                    with new.open("xb") as out:
                        shutil.copyfileobj(tar.extractfile(member), out)
                with new.open("rb") as f:
                    if hashlib.file_digest(f, "sha256").hexdigest() != entry["binary"]:
                        raise Failure("게시 CLI 무결성 검사 실패")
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

    async def grant(self, owner, room, app, *, planning=False, instance=None):
        await self.verify(owner)
        actions = ("read",) if planning else EXECUTION_ACTIONS
        with tempfile.TemporaryDirectory(dir=self.folder(owner)) as tmp:
            export = Path(tmp) / "delegation.json"
            result = await self.operator(
                owner,
                "auth",
                "delegations",
                "create",
                *(["--app-instance", instance] if instance else ["--app", app]),
                "--environment",
                "dev",
                *(arg for action in actions for arg in ("--action", action)),
                "--name",
                "codex-" + room[:8],
                "--expires-in",
                "86400",
                "--credential-file",
                str(export),
            )
            grant_id = str(uuid.UUID(result["delegation"]["id"]))
            worker = self.linux.worker(room, planning=planning, initialize_home=planning)
            try:
                scope = result["delegation"]
                if (scope.get("appId") != app or (instance and scope.get("appInstanceId") != instance)
                        or scope.get("environment") != "dev" or set(scope.get("actions") or ()) != set(actions)):
                    raise Failure("발급된 MIY 위임이 이 작업공간의 개발 권한과 다릅니다.", 403)
                import_command = ["python3", "/tools/import_grant.py"]
                if planning:
                    await cli(worker + ["/tools/miy", "--output", "json", "--no-input", "context", "init", "--url", self.portal])
                else:
                    platform = worker + ["/usr/local/bin/miy-platform", "--output", "json", "--no-input"]
                    previous = (await cli(platform + ["context", "show"]))["name"]
                    context = execution_context(grant_id)
                    await cli(platform + ["context", "add", context, "--url", self.portal])
                    await cli(platform + ["auth", "logout", "--local-only"])
                    import_command = ["env", "MIY_CONTEXT=" + context, *import_command]
                await cli(
                    worker + import_command,
                    stdin=export.read_bytes(),
                )
                if instance and not planning:
                    await cli(platform + ["--context", context, "--app-instance", instance, "app", "bind"])
                if not planning:
                    marker = self.linux.root / "rooms" / room / "execution-context"
                    pending = marker.with_suffix(".new")
                    pending.write_text(context)
                    pending.replace(marker)
                    if previous.startswith("codex-grant-"):
                        with contextlib.suppress(Failure):
                            await cli(platform + ["--yes", "context", "remove", previous])
            except BaseException:
                await self.operator(owner, "--yes", "auth", "delegations", "revoke", grant_id)
                raise
        return grant_id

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
