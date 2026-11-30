"""MIY Codex console worker. The gateway supplies the authenticated subject over a private socket."""

import asyncio
import contextlib
import json
import os
import re
import sqlite3
import sys
import tempfile
import time
import uuid
from collections import defaultdict
from pathlib import Path

from delivery import Delivery
from native import Failure, Rpc
from sandbox import Linux, capture, private


def uid(value):
    try:
        return str(uuid.UUID(value))
    except (ValueError, TypeError, AttributeError):
        raise Failure("대화를 찾을 수 없습니다.", 404) from None


class Console:
    def __init__(self, cfg):
        self.cfg = cfg
        self.linux = Linux(cfg)
        self.delivery = Delivery(self.linux, cfg)
        self.db = sqlite3.connect(
            private(self.linux.root) / "console.db", isolation_level=None
        )
        self.db.row_factory = sqlite3.Row
        self.db.executescript("""
          PRAGMA journal_mode=WAL;
          CREATE TABLE IF NOT EXISTS room(
            id TEXT PRIMARY KEY,owner TEXT NOT NULL,app TEXT NOT NULL,name TEXT NOT NULL,release TEXT,
            thread TEXT,turn TEXT,status TEXT NOT NULL,grant_id TEXT,review TEXT,request TEXT,job TEXT);
          CREATE INDEX IF NOT EXISTS room_owner ON room(owner);
          CREATE TABLE IF NOT EXISTS event(id INTEGER PRIMARY KEY,room TEXT NOT NULL,kind TEXT NOT NULL,body TEXT NOT NULL);
          CREATE INDEX IF NOT EXISTS event_room ON event(room,id);
          CREATE TABLE IF NOT EXISTS sent(room TEXT,nonce TEXT,PRIMARY KEY(room,nonce));
        """)
        self.db.execute(
            "UPDATE room SET status='interrupted' WHERE status IN ('starting','running','waiting')"
        )
        for table, col in (
            ("room", "baseline"),
            ("room", "publishing"),
            ("event", "native_id"),
        ):
            if col not in {
                r[1] for r in self.db.execute(f"PRAGMA table_info({table})")
            }:
                self.db.execute(f"ALTER TABLE {table} ADD COLUMN {col} TEXT")
        self.db.execute(
            "CREATE UNIQUE INDEX IF NOT EXISTS event_native ON event(room,native_id)"
        )
        self.live = {}
        self.used = {}
        self.drafts = {}
        self.locks = defaultdict(asyncio.Lock)
        self.approvals = {}
        self.flows = {}

    def allowed(self, owner):
        try:
            ids = json.loads(Path(self.cfg["allowlist"]).read_bytes())
            return isinstance(ids, list) and owner in ids
        except (OSError, ValueError):
            return False

    def require_allowed(self, owner):
        if not self.allowed(owner):
            raise Failure("접근 권한이 없습니다.", 403)

    def room(self, owner, rid):
        row = self.db.execute(
            "SELECT * FROM room WHERE id=? AND owner=?", (uid(rid), owner)
        ).fetchone()
        if row is None:
            raise Failure("대화를 찾을 수 없습니다.", 404)
        return row

    def event(self, rid, kind, body, native_id=None):
        self.db.execute(
            "INSERT OR IGNORE INTO event(room,kind,body,native_id) VALUES(?,?,?,?)",
            (rid, kind, json.dumps(str(body)[:24000], ensure_ascii=False), native_id),
        )

    def status(self, rid, status):
        self.db.execute("UPDATE room SET status=? WHERE id=?", (status, rid))

    def item(self, rid, item):
        key = item.get("id")
        if item.get("type") == "agentMessage":
            self.event(rid, "assistant", item.get("text", ""), key)
            if self.drafts.get(rid, {}).get("item") == key:
                self.drafts.pop(rid, None)
        elif item.get("type") == "commandExecution":
            self.event(
                rid,
                "command",
                item.get("command", "") + " · " + str(item.get("status", "")),
                key,
            )
        elif item.get("type") == "mcpToolCall":
            self.event(
                rid,
                "command",
                str(item.get("server"))
                + " / "
                + str(item.get("tool"))
                + " · "
                + str(item.get("status")),
                key,
            )
        elif item.get("type") == "fileChange":
            self.event(rid, "command", "파일 변경 · " + str(item.get("status")), key)

    async def owner_grant(self, owner):
        r, w = await asyncio.open_unix_connection(self.cfg["owner_socket"])
        try:
            w.write(json.dumps({"owner": owner}).encode() + b"\n")
            await w.drain()
            raw = await asyncio.wait_for(r.readline(), 20)
            if not raw:
                raise Failure("서버 Codex 계정의 인증과 이메일을 확인해 주세요.")
            return json.loads(raw)
        finally:
            w.close()

    async def session(self, owner, rid):
        self.used[rid] = time.monotonic()
        if (
            rid in self.live
            and self.live[rid][0].process.returncode is None
            and not self.live[rid][0].reader.done()
        ):
            rpc = self.live[rid][0]
            if getattr(rpc, "expires", float("inf")) > time.time() + 300 or self.room(
                owner, rid
            )["status"] in ("starting", "running", "waiting"):
                return rpc
        await self.close(rid)
        links = self.linux.root / "links" / rid
        servers = await self.linux.links(rid, links)
        private(self.linux.root / "accounts" / owner / ".codex")

        def notice(method, p):
            if method == "account/login/completed":
                self.flows.pop(owner, None)
            row = self.room(owner, rid)
            if method == "disconnected":
                if row["status"] in ("starting", "running", "waiting"):
                    self.status(rid, "interrupted")
                self.approvals.pop(rid, None)
                return
            if not row["thread"] or p.get("threadId") != row["thread"]:
                return
            self.used[rid] = time.monotonic()
            if method == "turn/started":
                self.db.execute(
                    "UPDATE room SET turn=? WHERE id=?", (p["turn"]["id"], rid)
                )
            if p.get("turnId") and p["turnId"] != row["turn"]:
                return
            if method == "item/agentMessage/delta":
                key = p["itemId"]
                draft = self.drafts.get(rid, {})
                prev = draft.get("text", "") if draft.get("item") == key else ""
                self.drafts[rid] = {"item": key, "text": (prev + p["delta"])[:24000]}
            if method == "item/completed":
                self.item(rid, p.get("item") or {})
            if method == "turn/completed" and p["turn"]["id"] == row["turn"]:
                state = p["turn"].get("status")
                self.status(rid, "idle" if state == "completed" else str(state))
                self.drafts.pop(rid, None)
                self.approvals.pop(rid, None)
            if method == "serverRequest/resolved" and self.approvals.get(rid, {}).get(
                "id"
            ) == p.get("requestId"):
                self.approvals.pop(rid, None)

        async def request(rpc, msg):
            m, p = msg["method"], msg.get("params") or {}
            row = self.room(owner, rid)
            if (
                self.allowed(owner)
                and m
                in (
                    "item/commandExecution/requestApproval",
                    "item/fileChange/requestApproval",
                )
                and row["thread"]
                and p.get("threadId") == row["thread"]
                and row["turn"]
                and p.get("turnId") == row["turn"]
                and rid not in self.approvals
            ):
                self.approvals[rid] = {
                    "id": msg["id"],
                    "key": str(uuid.uuid4()),
                    "prompt": str(
                        p.get("command") or p.get("reason") or "파일 변경 승인"
                    )[:4000],
                }
                self.status(rid, "waiting")
                return
            await rpc.send(
                {
                    "id": msg["id"],
                    "error": {"code": -32601, "message": "Request unavailable"},
                }
            )

        try:
            if owner == self.cfg.get("local_owner"):
                grant = await self.owner_grant(owner)
                with tempfile.TemporaryDirectory(
                    dir=Path(self.cfg["runtime_socket"]).parent
                ) as tmp:
                    auth_file = Path(tmp) / "auth.json"
                    auth_file.write_text(json.dumps(grant["credential"]))
                    rpc = await Rpc.start(
                        self.linux.controller(owner, links, auth_file), notice, request
                    )
                rpc.expires = grant["expires"]
            else:
                rpc = await Rpc.start(
                    self.linux.controller(owner, links), notice, request
                )
            self.live[rid] = (rpc, servers)
            self.used[rid] = time.monotonic()
            if owner == self.cfg.get("local_owner"):
                account = (await rpc.call("account/read", {})).get("account") or {}
                if (
                    account.get("type") != "chatgpt"
                    or account.get("email", "").casefold()
                    != self.cfg["owner_email"].casefold()
                ):
                    raise Failure("지정한 서버 구독 계정을 확인할 수 없습니다.")
            return rpc
        except BaseException:
            await self.close(rid)
            for server in servers:
                server.close()
            raise

    async def close(self, rid):
        pair = self.live.pop(rid, None)
        if pair:
            rpc, servers = pair
            for server in servers:
                server.close()
            await rpc.close()
        self.approvals.pop(rid, None)
        self.drafts.pop(rid, None)
        self.used.pop(rid, None)

    async def thread(self, owner, row, rpc):
        if row["thread"] and getattr(rpc, "loaded_thread", None) == row["thread"]:
            return row["thread"]
        status, guide = await capture(
            self.linux.worker(row["id"]) + ["cat", "AGENTS.md"], limit=96 * 1024
        )
        if status or not guide.strip():
            raise Failure("프로젝트 AGENTS.md를 읽을 수 없습니다.")
        params = {
            "cwd": "/work/app",
            "sandbox": "workspace-write",
            "approvalPolicy": "on-request",
            "developerInstructions": (
                "Use the assigned MIY app, its project CLI, miy_app MCP and referenced skills. "
                "Publish through the user's web review. Apply nested AGENTS.md files in their directories."
                "\n\n# /work/app/AGENTS.md\n\n" + guide.decode("utf-8")
            ),
        }
        has_messages = self.db.execute(
            "SELECT 1 FROM sent WHERE room=? LIMIT 1", (row["id"],)
        ).fetchone()
        if row["thread"] and has_messages:
            result = await rpc.call(
                "thread/resume", {**params, "threadId": row["thread"]}
            )
            if result["thread"]["id"] != row["thread"]:
                raise Failure("thread_mismatch")
            for turn in result["thread"].get("turns", []):
                for item in turn.get("items", []):
                    self.item(row["id"], item)
        else:
            result = await rpc.call(
                "thread/start",
                {
                    **params,
                    "environments": [{"environmentId": "project", "cwd": "/work/app"}],
                },
            )
            self.db.execute(
                "UPDATE room SET thread=? WHERE id=? AND owner=?",
                (result["thread"]["id"], row["id"], owner),
            )
        rpc.loaded_thread = result["thread"]["id"]
        return rpc.loaded_thread

    async def setup_project(self, owner, rid):
        row = self.room(owner, rid)
        baseline = await self.delivery.prepare(
            owner, rid, row["app"], row["name"], row["release"]
        )
        self.db.execute(
            "UPDATE room SET baseline=?,status='configured' WHERE id=?", (baseline, rid)
        )

    async def ready(self, owner, row):
        rid = row["id"]
        await self.delivery.verify(owner)
        valid = False
        if row["grant_id"]:
            try:
                me = await self.delivery.project(rid, "auth", "status")
                valid = me.get("authenticated") is True and me.get("userId") == owner
            except Failure:
                pass
        if not valid:
            grant = await self.delivery.grant(owner, rid, row["app"])
            self.db.execute("UPDATE room SET grant_id=? WHERE id=?", (grant, rid))
            if row["grant_id"]:
                with contextlib.suppress(Failure):
                    await self.delivery.operator(
                        owner, "auth", "delegations", "revoke", row["grant_id"]
                    )
        for args in (
            ("component", "sync"),
            ("app", "check", "--harness-only"),
            ("doctor", "--for", "develop"),
        ):
            await self.delivery.project(rid, *args)
        rpc = await self.session(owner, rid)
        if not (await rpc.call("account/read", {})).get("account"):
            raise Failure("Codex 계정을 연결해 주세요.")
        tid = await self.thread(owner, row, rpc)
        for tool, args in (
            ("get_cli_help", {"topic": "harness"}),
            ("get_contract", {}),
        ):
            result = await rpc.call(
                "mcpServer/tool/call",
                {"threadId": tid, "server": "miy_app", "tool": tool, "arguments": args},
            )
            if result.get("isError") or not result.get("content"):
                raise Failure(tool + " 호출 실패")
        self.status(rid, "idle")
        self.event(rid, "status", "프로젝트 CLI·MCP 연결 확인")

    async def dispatch(self, owner, action, data):
        owner = uid(owner)
        self.require_allowed(owner)
        if not isinstance(data, dict):
            raise Failure("invalid_request", 400)
        if action == "home":
            rows = self.db.execute(
                "SELECT id,app,name,status FROM room WHERE owner=? ORDER BY rowid DESC",
                (owner,),
            )
            return {
                "rooms": [dict(r) for r in rows],
                "localOwner": owner == self.cfg.get("local_owner"),
                "localEmail": self.cfg.get("owner_email")
                if owner == self.cfg.get("local_owner")
                else None,
                "miyConnected": (self.delivery.folder(owner) / "active").is_file(),
            }
        if action == "sources":
            app = data.get("app", "")
            if not isinstance(app, str) or not re.fullmatch(
                "[a-z][a-z0-9-]{0,47}", app
            ):
                raise Failure("앱 ID를 확인해 주세요.", 400)
            detail = await self.delivery.api(owner, f"/api/v1/apps/{app}")
            return {
                "name": detail["app"]["name"],
                "releases": [
                    {k: i[k] for k in ("environment", "version", "releaseId")}
                    for i in detail["installations"]
                ],
            }
        if action in ("miyLogin", "miyWait", "create"):
            async with self.locks[owner]:
                self.require_allowed(owner)
                if action == "miyLogin":
                    return await self.delivery.connect(owner)
                if action == "miyWait":
                    return await self.delivery.wait(owner, uid(data.get("login")))
                app = data.get("app", "")
                name = data.get("name", "").strip()
                if (
                    not re.fullmatch("[a-z][a-z0-9-]{0,47}", app)
                    or not 0 < len(name.encode()) <= 120
                ):
                    raise Failure("앱 ID와 이름을 확인해 주세요.", 400)
                release = uid(data["release"]) if data.get("release") else None
                await self.delivery.verify(owner)
                rid = str(uuid.uuid4())
                self.db.execute(
                    "INSERT INTO room(id,owner,app,name,release,status) VALUES(?,?,?,?,?,'new')",
                    (rid, owner, app, name, release),
                )
                try:
                    async with self.locks[rid]:
                        await self.setup_project(owner, rid)
                except (Failure, OSError, TimeoutError, ValueError, KeyError) as e:
                    self.status(rid, "setup_failed")
                    self.event(
                        rid,
                        "status",
                        str(e) if isinstance(e, Failure) else "작업공간 준비 실패",
                    )
                    return {"id": rid, "setupFailed": True}
                return {"id": rid}
        rid = uid(data.get("room"))
        self.room(owner, rid)
        async with self.locks[rid]:
            self.require_allowed(owner)
            row = self.room(owner, rid)
            if action == "retrySetup" and row["status"] in ("new", "setup_failed"):
                await self.setup_project(owner, rid)
                return {}
            if action == "events":
                cursor = max(0, int(data.get("after", 0)))
                events = self.db.execute(
                    "SELECT id,kind,body FROM event WHERE room=? AND id>? ORDER BY id LIMIT 40",
                    (rid, cursor),
                )
                approval = self.approvals.get(rid)
                return {
                    "events": [
                        {**dict(e), "body": json.loads(e["body"])} for e in events
                    ],
                    "status": row["status"],
                    "draft": self.drafts.get(rid, {}).get("text"),
                    "approval": {k: approval[k] for k in ("key", "prompt")}
                    if approval
                    else None,
                    "job": row["job"],
                }
            if action == "resume":
                if row["status"] != "interrupted" or not row["thread"]:
                    return {}
                rpc = await self.session(owner, rid)
                await self.thread(owner, row, rpc)
                return {}
            if action == "codexStatus":
                rpc = await self.session(owner, rid)
                a = (await rpc.call("account/read", {})).get("account") or {}
                return {
                    "connected": a.get("type") in ("chatgpt", "apiKey"),
                    "email": a.get("email"),
                    "type": a.get("type"),
                }
            if action in ("codexLogin", "codexApiKey"):
                if owner == self.cfg.get("local_owner"):
                    raise Failure("서버 계정이 지정되어 있습니다.")
                rpc = await self.session(owner, rid)
                async with self.locks[owner]:
                    if (await rpc.call("account/read", {})).get("account"):
                        raise Failure("이미 연결된 계정입니다.")
                    if owner in self.flows and self.flows[owner][0] > time.time():
                        if action == "codexApiKey":
                            raise Failure(
                                "진행 중인 ChatGPT 승인을 먼저 완료해 주세요."
                            )
                        return self.flows[owner][1]
                    if action == "codexApiKey":
                        key = data.get("apiKey", "")
                        if (
                            not isinstance(key, str)
                            or not key.startswith("sk-")
                            or len(key) > 4096
                        ):
                            raise Failure("API 키 형식을 확인해 주세요.")
                        await rpc.call(
                            "account/login/start", {"type": "apiKey", "apiKey": key}
                        )
                        return {"connected": True, "type": "apiKey"}
                    r = await rpc.call(
                        "account/login/start", {"type": "chatgptDeviceCode"}
                    )
                    view = {k: r[k] for k in ("verificationUrl", "userCode")}
                    self.flows[owner] = (time.time() + 600, view)
                    return view
            if action == "approve":
                approval = self.approvals.get(rid)
                if not approval or data.get("key") != approval["key"]:
                    raise Failure("승인 요청이 만료됐습니다.")
                await self.live[rid][0].send(
                    {
                        "id": approval["id"],
                        "result": {
                            "decision": "accept"
                            if data.get("accept") is True
                            else "decline"
                        },
                    }
                )
                self.approvals.pop(rid, None)
                self.status(rid, "running")
                return {}
            if action == "interrupt":
                if rid not in self.live or not row["turn"] or not row["thread"]:
                    raise Failure("실행 중인 요청이 없습니다.")
                return await self.live[rid][0].call(
                    "turn/interrupt", {"threadId": row["thread"], "turnId": row["turn"]}
                )
            if (
                action == "send"
                and self.db.execute(
                    "SELECT 1 FROM sent WHERE room=? AND nonce=?",
                    (rid, uid(data.get("nonce"))),
                ).fetchone()
            ):
                return {}
            if row["status"] in ("starting", "running", "waiting"):
                raise Failure("실행이 끝난 뒤 다시 시도해 주세요.")
            if row["status"] in ("new", "setup_failed"):
                raise Failure("작업공간 준비를 다시 실행해 주세요.")
            if action == "prepare":
                await self.ready(owner, row)
                return {}
            if action == "send":
                text = data.get("text", "").strip()
                nonce = uid(data.get("nonce"))
                if not 0 < len(text) <= 24000:
                    raise Failure("내용을 확인해 주세요.", 400)
                if (
                    row["status"] not in ("idle", "interrupted", "failed")
                    or not row["thread"]
                ):
                    raise Failure("프로젝트 연결 확인을 먼저 실행해 주세요.")
                rpc = await self.session(owner, rid)
                tid = await self.thread(owner, row, rpc)
                self.require_allowed(owner)
                self.db.execute(
                    "UPDATE room SET status='starting',turn=NULL WHERE id=?", (rid,)
                )
                self.db.execute("INSERT INTO sent VALUES(?,?)", (rid, nonce))
                self.event(rid, "user", text)
                try:
                    r = await rpc.call(
                        "turn/start",
                        {
                            "threadId": tid,
                            "environments": [
                                {"environmentId": "project", "cwd": "/work/app"}
                            ],
                            "sandboxPolicy": {
                                "type": "externalSandbox",
                                "networkAccess": "enabled",
                            },
                            "clientUserMessageId": nonce,
                            "input": [{"type": "text", "text": text}],
                        },
                    )
                except BaseException:
                    self.status(rid, "interrupted")
                    raise
                self.db.execute(
                    "UPDATE room SET turn=?,status=CASE WHEN status='starting' THEN 'running' ELSE status END WHERE id=?",
                    (r["turn"]["id"], rid),
                )
                return {}
            if action == "diff":
                if not row["baseline"]:
                    raise Failure("작업공간 기준 커밋을 확인할 수 없습니다.")
                cmd = [
                    "git",
                    "-c",
                    "core.fsmonitor=false",
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    row["baseline"],
                    "--",
                ]
                code, out = await capture(self.linux.worker(rid) + cmd)
                if code:
                    raise Failure("변경 조회 실패")
                code, others = await capture(
                    self.linux.worker(rid)
                    + ["git", "ls-files", "--others", "--exclude-standard"]
                )
                if code:
                    raise Failure("새 파일 조회 실패")
                if others:
                    out += b"\n" + "새 파일\n".encode() + others
                return {"text": out[:60000].decode(errors="replace")}
            if action == "review":
                if row["publishing"] and row["publishing"] == row["request"]:
                    previous = json.loads(row["review"])
                    existing = await self.delivery.find_submission(
                        owner, row["app"], row["request"], previous["image"]
                    )
                    if existing:
                        self.db.execute(
                            "UPDATE room SET job=?,publishing=NULL WHERE id=?",
                            (uid(existing["id"]), rid),
                        )
                        return {
                            "key": row["request"],
                            **{
                                k: previous[k]
                                for k in ("app", "version", "commit", "hash", "image")
                            },
                        }
                review = await self.delivery.review(owner, rid, row["app"])
                key = (
                    row["request"]
                    if row["review"] and json.loads(row["review"]) == review
                    else str(uuid.uuid4())
                )
                self.db.execute(
                    "UPDATE room SET review=?,request=?,job=CASE WHEN request=? THEN job ELSE NULL END WHERE id=?",
                    (json.dumps(review), key, key, rid),
                )
                return {
                    "key": key,
                    **{
                        k: review[k]
                        for k in ("app", "version", "commit", "hash", "image")
                    },
                }
            if action == "publish":
                if not row["request"] or data.get("key") != row["request"]:
                    raise Failure("게시 검토가 필요합니다.")
                if row["job"]:
                    return {"job": row["job"]}
                review = json.loads(row["review"])
                # Reconcile an acknowledgement lost after submission before rechecking preflight.
                job = await self.delivery.find_submission(
                    owner, row["app"], row["request"], review["image"]
                )
                if job is None:
                    if review != await self.delivery.review(owner, rid, row["app"]):
                        raise Failure(
                            "빌드 또는 설치 상태가 바뀌었습니다. 다시 검토해 주세요."
                        )
                    self.require_allowed(owner)
                    self.db.execute(
                        "UPDATE room SET publishing=? WHERE id=?", (row["request"], rid)
                    )
                    job = await self.delivery.api(
                        owner,
                        f"/api/v1/apps/{row['app']}/runtime",
                        {
                            "action": "deploy",
                            "environment": "dev",
                            "imageId": review["image"],
                            "releaseId": None,
                            "idempotencyKey": row["request"],
                            "expectedState": review["state"],
                            "confirmed": False,
                        },
                    )
                jid = uid(job["id"])
                self.db.execute(
                    "UPDATE room SET job=?,publishing=NULL WHERE id=?", (jid, rid)
                )
                return {"job": jid}
            if action == "job" and row["job"]:
                job = await self.delivery.api(
                    owner, "/api/v1/runtime/jobs/" + row["job"]
                )
                installed = await self.delivery.installed(
                    owner, row["app"], job, json.loads(row["review"])["image"]
                )
                return {
                    "status": job.get("status"),
                    "releaseId": job.get("releaseId"),
                    "error": job.get("errorCode"),
                    "url": self.cfg.get("dev_origin", "https://dev.miy.works")
                    + "/apps/"
                    + row["app"]
                    if installed
                    else None,
                }
            raise Failure("unknown_action", 404)

    async def client(self, r, w):
        try:
            raw = await asyncio.wait_for(r.read(-1), 5)
            if len(raw) > 65536:
                raise Failure("request_too_large", 413)
            req = json.loads(raw)
            result = await self.dispatch(req["owner"], req["action"], req["input"])
            response = {"status": 200, "body": result}
        except Failure as e:
            response = {"status": e.status, "body": {"error": str(e)}}
        except Exception as e:  # noqa: BLE001 - never return raw service or credential errors to the browser
            print(
                "console operation failed:",
                type(e).__name__,
                file=sys.stderr,
                flush=True,
            )
            response = {"status": 503, "body": {"error": "작업을 완료하지 못했습니다."}}
        try:
            w.write(json.dumps(response, ensure_ascii=False).encode())
            await w.drain()
        finally:
            w.close()


async def main(cfg):
    os.umask(0o077)
    app = Console(cfg)
    path = Path(cfg["runtime_socket"])
    path.unlink(missing_ok=True)
    server = await asyncio.start_unix_server(app.client, path)
    os.chmod(path, 0o660)

    async def revoked():
        while True:
            await asyncio.sleep(10)
            for rid in list(app.live):
                owner = app.db.execute(
                    "SELECT owner FROM room WHERE id=?", (rid,)
                ).fetchone()[0]
                row = app.room(owner, rid)
                if not app.allowed(owner) or (
                    row["status"] not in ("waiting", "running", "starting")
                    and not app.locks[rid].locked()
                    and time.monotonic() - app.used.get(rid, 0) > 900
                ):
                    await app.close(rid)

    watcher = asyncio.create_task(revoked())
    try:
        async with server:
            await server.serve_forever()
    finally:
        watcher.cancel()
        for rid in list(app.live):
            await app.close(rid)


if __name__ == "__main__":
    asyncio.run(main(json.loads(Path(sys.argv[1]).read_bytes())))
