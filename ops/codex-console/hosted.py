"""Supervise one native MIY preview per workspace. Browsers never select a network destination."""

import asyncio
import contextlib
import json
import os
import shutil
import socket
import time
import uuid
from pathlib import Path
from urllib.parse import urlsplit

from native import Failure
from sandbox import capture, private

PORT = 19102
ACTIVE = ("starting", "ready", "stopping")
PREFIX = "miy-codex-preview-"


class HostedPreviews:
    def __init__(self, console):
        self.c = console
        self.controls = {}
        self.servers = {}
        self.jobs = {}
        self.last = {}
        self.streams = asyncio.Semaphore(64)
        self.c.db.execute("""CREATE TABLE IF NOT EXISTS workspace_preview(
            room TEXT PRIMARY KEY REFERENCES room(id), run TEXT NOT NULL UNIQUE, state TEXT NOT NULL,
            lease TEXT UNIQUE, browser TEXT, error TEXT)""")

    def row(self, room):
        return self.c.db.execute(
            "SELECT * FROM workspace_preview WHERE room=?", (room,)
        ).fetchone()

    def status(self, room):
        row = self.row(room)
        if not row:
            return {"status": "stopped"}
        return {"status": row["state"], "error": row["error"]}

    def url(self, lease):
        host = urlsplit(self.c.cfg["origin"]).hostname or ""
        if not host.startswith("codex."):
            raise Failure("웹 프리뷰 도메인을 확인해 주세요.", 503)
        return "https://preview-" + uuid.UUID(lease).hex + "." + host[6:]

    async def control(self, owner, room):
        async with self.c.locks[("preview-control", room)]:
            await self._create_control(owner, room)

    async def _create_control(self, owner, room):
        if room in self.controls:
            return
        path = (
            private(self.c.linux.root / "rooms" / room / "preview-control")
            / "control.sock"
        )
        path.unlink(missing_ok=True)

        async def serve(reader, writer):
            try:
                action = (await asyncio.wait_for(reader.read(16), 3)).decode()
                self.c.require_allowed(owner)
                row = self.c.room(owner, room)
                runner = self.c.live.get(room)
                if not runner or runner[0].planning or not row["app_instance"]:
                    raise Failure("프리뷰는 실행 모드에서 사용할 수 있습니다.", 403)
                browser = getattr(runner[0], "browser", None)
                if not await self.c.subscription(owner, browser):
                    raise Failure("현재 브라우저의 콘솔 세션을 확인해 주세요.", 403)
                if action == "start":
                    await self.start(owner, room, browser)
                elif action == "stop":
                    await self.stop(room)
                else:
                    raise Failure("invalid_request", 400)
                result = {**self.status(room), "console": self.c.cfg["origin"]}
            except (OSError, ValueError, TimeoutError, Failure) as exc:
                result = {
                    "error": (
                        str(exc)
                        if isinstance(exc, Failure)
                        else "preview_service_unavailable"
                    )
                }
            try:
                writer.write(json.dumps(result).encode())
                await writer.drain()
            finally:
                writer.close()

        self.controls[room] = await asyncio.start_unix_server(serve, path)

    async def start(self, owner, room, browser):
        row = self.c.room(owner, room)
        if not row["app_instance"] or not row["grant_id"]:
            raise Failure("프로젝트 CLI·MCP 연결을 먼저 확인해 주세요.", 409)
        async with self.c.locks[("preview", room)]:
            old = self.row(room)
            if old and old["state"] in ACTIVE:
                self.last[room] = time.monotonic()
                return
            context = await self.c.delivery.project_context(room, row["app_instance"])
            target, access, preview = (
                context.get(k) or {} for k in ("target", "actions", "preview")
            )
            if (
                target.get("appInstanceId") != row["app_instance"]
                or access.get("dev_session") is not True
            ):
                raise Failure("이 앱의 개발 세션 위임을 다시 확인해 주세요.", 403)
            if preview.get("status") in ("busy", "owned"):
                raise Failure(
                    "이 앱의 개발 데이터베이스를 사용하는 세션이 있습니다. 해당 세션을 중지한 뒤 다시 시작해 주세요.",
                    409,
                )
            if preview.get("status") != "available":
                raise Failure("앱의 개발 데이터베이스 상태를 확인해 주세요.", 409)
            with self.c.files(room).open("/work/app/miy.bundle.json") as (stream, _):
                manifest = json.loads(stream.read(2 << 20))
            cli = await asyncio.to_thread(
                self.c.delivery.published_cli, manifest["bundleVersion"]
            )
            run = str(uuid.uuid4())
            self.c.db.execute(
                "INSERT INTO workspace_preview(room,run,state,browser) VALUES(?,?,'starting',?) ON CONFLICT(room) DO UPDATE SET run=excluded.run,state='starting',lease=NULL,error=NULL,browser=excluded.browser",
                (room, run, browser),
            )
            self.last[room] = time.monotonic()
            self.jobs[room] = asyncio.create_task(
                self.run(room, row["app_instance"], run, cli)
            )
            self.c.bump(room)

    async def container(self, run):
        code, raw = await capture(
            [
                "docker",
                "inspect",
                "--format",
                '{{.Id}} {{index .Config.Labels "org.miy.codex.preview"}}',
                PREFIX + run,
            ],
            timeout=10,
        )
        if code:
            return None
        identity, label = raw.decode().strip().split()
        if (
            label != run
            or len(identity) != 64
            or any(c not in "0123456789abcdef" for c in identity)
        ):
            raise Failure("프리뷰 실행기를 확인할 수 없습니다.", 409)
        return identity

    async def halt(self, run):
        identity = await self.container(run)
        if identity:
            # Cooperative stop releases the exact DB lease and preview project lock.
            with contextlib.suppress(Failure, TimeoutError, OSError):
                await capture(
                    [
                        "docker",
                        "exec",
                        identity,
                        "/usr/local/bin/miy-platform",
                        "app",
                        "dev-stop",
                    ],
                    timeout=50,
                )
            if await self.container(run) == identity:
                await capture(["docker", "stop", "--time", "5", identity], timeout=20)

    async def stop(self, room):
        async with self.c.locks[("preview", room)]:
            row = self.row(room)
            if not row or row["state"] not in ACTIVE:
                return
            self.c.db.execute(
                "UPDATE workspace_preview SET state='stopping' WHERE room=?", (room,)
            )
            self.c.bump(room)
            await self.halt(row["run"])
            if job := self.jobs.get(room):
                # Handles a stop requested while Docker is still creating the runner.
                try:
                    await asyncio.wait_for(asyncio.shield(job), 5)
                except TimeoutError:
                    await self.halt(row["run"])
                    job.cancel()
                    await asyncio.gather(job, return_exceptions=True)
            self.c.db.execute(
                "UPDATE workspace_preview SET state='stopped',lease=NULL,error=NULL WHERE room=? AND run=?",
                (room, row["run"]),
            )
            self.c.bump(room)

    async def bridge(self, reader, writer, room, run):
        p = None
        try:
            async with self.streams:
                row = self.row(room)
                if not row or row["run"] != run or row["state"] != "ready":
                    return
                self.last[room] = time.monotonic()
                identity = await self.container(run)
                if not identity:
                    return
                # The only TCP destination is the browser listener in this owned container.
                p = await asyncio.create_subprocess_exec(
                    "docker",
                    "exec",
                    "-i",
                    identity,
                    "python3",
                    "/tools/preview_bridge.py",
                    str(PORT),
                    stdin=-1,
                    stdout=-1,
                    stderr=asyncio.subprocess.DEVNULL,
                )

                async def copy(source, target):
                    while data := await source.read(65536):
                        self.last[room] = time.monotonic()
                        target.write(data)
                        await target.drain()
                    if target.can_write_eof():
                        target.write_eof()

                upstream = asyncio.create_task(copy(reader, p.stdin))
                try:
                    await copy(p.stdout, writer)
                finally:
                    upstream.cancel()
                    await asyncio.gather(upstream, return_exceptions=True)
        except (OSError, Failure, ConnectionError):
            pass
        finally:
            writer.close()
            if p and p.returncode is None:
                with contextlib.suppress(ProcessLookupError):
                    p.kill()
                await p.wait()

    async def run(self, room, instance, run, cli):
        path = server = None
        p = None
        error = "프리뷰 실행기가 준비되지 않았습니다. CLI·MCP 연결과 개발 세션 점유 상태를 확인해 주세요."
        try:
            cmd = self.c.linux.worker(room, hosted_run=run, preview_cli=cli) + [
                "/usr/local/bin/miy-platform",
                "--output",
                "json",
                "--no-input",
                "--app-instance",
                instance,
                "app",
                "dev",
                "--runtime",
                "native",
                "--database",
                "server",
                "--port",
                str(PORT),
                "--no-open",
            ]
            p = await asyncio.create_subprocess_exec(
                *cmd, stdout=-1, stderr=asyncio.subprocess.STDOUT, limit=256 * 1024
            )
            while raw := await p.stdout.readline():
                if server or len(raw) > 8000:
                    continue
                try:
                    item = json.loads(raw)
                    if not isinstance(item, dict):
                        continue
                    if isinstance(item.get("error"), dict):
                        code = item["error"].get("code")
                        if code in (
                            "active_dev_session",
                            "operation_in_progress",
                            "delegation_scope_denied",
                            "development_preparation_failed",
                            "official_schema_requires_release",
                        ):
                            error = code
                    lease = str(uuid.UUID(item["hostedSessionId"]))
                    if (
                        item.get("url") != self.url(lease) + "/"
                        or item.get("database") != "server-dev"
                    ):
                        continue
                except (ValueError, KeyError, TypeError):
                    continue
                row = self.row(room)
                if not row or row["run"] != run or row["state"] != "starting":
                    break
                # Output from the build shares stdout with the native CLI. Only the
                # core may confirm ownership of a lease by this user's parent session.
                context = await self.c.delivery.project_context(room, instance)
                occupancy = context.get("preview") or {}
                if (
                    context.get("target", {}).get("appInstanceId") != instance
                    or occupancy.get("status") != "owned"
                    or occupancy.get("state") != "ready"
                    or occupancy.get("sessionId") != lease
                ):
                    raise Failure("프리뷰 개발 세션을 확인할 수 없습니다.", 403)
                parent = Path(self.c.cfg["runtime_socket"]).parent / "previews"
                parent.mkdir(mode=0o750, exist_ok=True)
                os.chmod(parent, 0o750)
                target = parent / (uuid.UUID(lease).hex + ".sock")
                # A candidate cannot replace another active workspace socket.
                if target.exists():
                    raise Failure("프리뷰 주소가 이미 사용 중입니다.", 409)
                sock = socket.socket(socket.AF_UNIX)
                try:
                    sock.bind(str(target))
                    path = target
                    server = await asyncio.start_unix_server(
                        lambda r, w: self.bridge(r, w, room, run), sock=sock
                    )
                except BaseException:
                    sock.close()
                    raise
                os.chmod(path, 0o660)
                self.servers[room] = server
                self.c.db.execute(
                    "UPDATE workspace_preview SET state='ready',lease=? WHERE room=? AND run=?",
                    (lease, room, run),
                )
                self.c.bump(room)
            await p.wait()
        except (OSError, Failure, TimeoutError, ValueError):
            pass
        finally:
            if server:
                server.close()
                await server.wait_closed()
                self.servers.pop(room, None)
            if path:
                path.unlink(missing_ok=True)
            if p and p.returncode is None:
                await self.halt(run)
                with contextlib.suppress(ProcessLookupError):
                    p.kill()
                await p.wait()
            shutil.rmtree(
                self.c.linux.root / "preview-builds" / run, ignore_errors=True
            )
            self.c.db.execute(
                "UPDATE workspace_preview SET state=CASE WHEN state='stopping' THEN 'stopped' ELSE 'failed' END,lease=NULL,error=CASE WHEN state='stopping' THEN NULL ELSE ? END WHERE room=? AND run=?",
                (error, room, run),
            )
            self.jobs.pop(room, None)
            self.last.pop(room, None)
            self.c.bump(room)

    async def recover(self):
        rows = self.c.db.execute(
            "SELECT * FROM workspace_preview WHERE state IN ('starting','ready','stopping')"
        ).fetchall()
        for row in rows:
            await self.halt(row["run"])
            if row["lease"]:
                (
                    Path(self.c.cfg["runtime_socket"]).parent
                    / "previews"
                    / (uuid.UUID(row["lease"]).hex + ".sock")
                ).unlink(missing_ok=True)
            shutil.rmtree(
                self.c.linux.root / "preview-builds" / row["run"], ignore_errors=True
            )
            self.c.db.execute(
                "UPDATE workspace_preview SET state='stopped',lease=NULL,error=NULL WHERE room=?",
                (row["room"],),
            )

    async def expire(self):
        for room in list(self.jobs):
            row = self.row(room)
            if not row or row["state"] not in ACTIVE:
                continue
            owner = self.c.db.execute(
                "SELECT owner FROM room WHERE id=?", (room,)
            ).fetchone()[0]
            try:
                active = (
                    row["state"] != "stopping"
                    and time.monotonic() - self.last.get(room, 0) < 900
                    and self.c.allowed(owner)
                    and await self.c.subscription(owner, row["browser"])
                )
            except (Failure, OSError, TimeoutError, ValueError):
                active = False
            if not active:
                with contextlib.suppress(Failure, OSError, TimeoutError):
                    await self.stop(room)
