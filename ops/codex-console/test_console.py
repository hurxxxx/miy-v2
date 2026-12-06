"""Tests for tenant separation, RPC admission and private Codex events."""

import asyncio
import json
import sqlite3
import tempfile
import time
import unittest
import uuid
from contextlib import closing
from pathlib import Path
from unittest.mock import AsyncMock, Mock

from native import Failure
from owner import demo_authorized
from runtime import Console, check_mcp_tool

T1, T2 = (str(uuid.uuid4()) for _ in range(2))


class Isolation(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        p = Path(tmp.name)
        self.a, self.b, self.c = (str(uuid.uuid4()) for _ in range(3))
        self.allow = p / "allow.json"
        self.allow.write_text(json.dumps([self.a, self.b]))
        self.console = Console(
            {
                "allowlist": str(self.allow),
                "local_owner": self.a,
                "tools": p,
                "data": p / "data",
                "portal": "https://portal.invalid",
                "dev_origin": "https://dev2.example.invalid",
            }
        )
        self.addCleanup(self.console.db.close)
        self.ids = []
        for own in (self.a, self.b):
            room = str(uuid.uuid4())
            self.console.db.execute(
                "INSERT INTO room(id,owner,app,app_key,app_instance,app_owner,name,status) VALUES(?,?, 'test','test',?,?,'test','idle')",
                (room, own, str(uuid.uuid4()), own),
            )
            self.ids.append(room)
            self.console.event(room, "user", {"text": own})

    async def test_list_and_history(self):
        home = await self.console.dispatch(self.a, "home", {})
        self.assertEqual([r["id"] for r in home["rooms"]], self.ids[:1])
        info = await self.console.dispatch(self.a, "events", {"room": self.ids[0]})
        self.assertEqual([e["body"]["text"] for e in info["events"]], [self.a])
        info = await self.console.dispatch(
            self.a, "events", {"room": self.ids[0], "after": info["events"][-1]["id"]}
        )
        self.assertFalse(info["events"])

    async def test_setup_error_tracks_the_workspace_across_threads_and_events_pages(self):
        c, room = self.console, self.ids[0]
        c.db.execute("UPDATE room SET thread=? WHERE id=?", (T1, room))
        c.note(room, "invalid_auth_request", "error")
        c.note(room, "등록 대기 중")
        c.note(room, "프로젝트 CLI·MCP 연결 확인", "success")
        c.event(room, "assistant", {"text": "작업 결과"})
        state = await c.events(self.a, room, {})
        self.assertIsNone(state["setupError"])
        self.assertEqual(state["events"][-1]["body"]["text"], "작업 결과")
        cursor = state["events"][-1]["id"]
        c.db.execute("UPDATE room SET thread=? WHERE id=?", (T2, room))
        c.note(room, "MCP 확인 실패", "error")
        c.note(self.ids[1], "다른 작업공간 준비 완료", "success")
        current = await c.events(self.a, room, {"after": cursor})
        self.assertEqual(current["setupError"], "MCP 확인 실패")
        self.assertGreater(current["setupResult"]["at"], 0)
        cursor = current["events"][-1]["id"]
        self.assertEqual((await c.events(self.a, room, {"after": cursor}))["setupError"], "MCP 확인 실패")
        self.assertIsNone((await c.events(self.a, room, {"thread": T1}))["setupError"])
        c.note(room, "프로젝트 CLI·MCP 연결 확인", "success")
        self.assertIsNone((await c.events(self.a, room, {"after": cursor}))["setupError"])

    async def test_ultra_is_removed_from_saved_preferences_model_options_and_new_turns(self):
        c, room = self.console, self.ids[0]
        c.db.execute("UPDATE room SET thread=?,model='sample',effort='ultra' WHERE id=?", (T1, room))
        c.db.execute("UPDATE room SET effort='high' WHERE id=?", (self.ids[1],))
        restarted = Console(c.cfg)
        self.addCleanup(restarted.db.close)
        self.assertIsNone(restarted.room(self.a, room)["effort"])
        self.assertEqual(restarted.room(self.b, self.ids[1])["effort"], "high")
        rpc = AsyncMock()
        rpc.models = None
        rpc.call.return_value = {"data": [
            {"id": "sample", "isDefault": True, "defaultReasoningEffort": "ultra",
             "supportedReasoningEfforts": [{"reasoningEffort": x} for x in ("high", "medium", "xhigh", "ultra")]},
            {"id": "other", "defaultReasoningEffort": "high",
             "supportedReasoningEfforts": [{"reasoningEffort": "high"}, {"reasoningEffort": "ultra"}]},
        ]}
        restarted.session = AsyncMock(return_value=rpc)
        catalog = await restarted.dispatch(self.a, "models", {"room": room})
        self.assertEqual([m["defaultEffort"] for m in catalog["models"]], ["medium", "high"])
        self.assertEqual([e["id"] for e in catalog["models"][0]["efforts"]], ["high", "medium", "xhigh"])
        data = {"room": room, "model": "sample", "effort": "ultra", "expectedThread": T1,
                "expectedTurn": None, "nonce": str(uuid.uuid4()), "text": "test"}
        with self.assertRaises(Failure) as failure:
            await restarted.dispatch(self.a, "send", data)
        self.assertEqual(failure.exception.status, 400)
        rpc.call.assert_awaited_once_with("model/list", {"limit": 50}, timeout=20)
        restarted.thread = AsyncMock(return_value=T1)
        rpc.verified_workspace = (T1, False)
        rpc.call.return_value = {"turn": {"id": "test-turn"}}
        await restarted.dispatch(self.a, "send", {**data, "effort": "xhigh"})
        method, params = rpc.call.await_args.args
        self.assertEqual((method, params["effort"]), ("turn/start", "xhigh"))

    async def test_foreign_room_is_indistinguishable_from_unknown(self):
        for op in (
            "events",
            "fileInfo",
            "fileList",
            "fileSave",
            "documentPreview",
            "resourceFile",
            "send",
            "approve",
            "interrupt",
            "prepare",
            "diff",
            "review",
            "publish",
            "codexLogin",
            "codexStatus",
            "codexApiKey",
            "retrySetup",
            "resume",
            "job",
            "models",
            "newChat",
            "openChat",
        ):
            for rid in (self.ids[1], str(uuid.uuid4())):
                with self.assertRaises(Failure) as ctx:
                    await self.console.dispatch(
                        self.a,
                        op,
                        {"room": rid, "owner": self.b, "threadId": "foreign"},
                    )
                self.assertEqual(ctx.exception.status, 404)

    async def test_revocation_and_unknown_user(self):
        for owner in (self.c, self.b):
            self.allow.write_text(json.dumps([self.a]))
            with self.assertRaises(Failure) as ctx:
                await self.console.dispatch(owner, "home", {})
            self.assertEqual(ctx.exception.status, 403)

    async def test_missing_or_invalid_allowlist_closes_access(self):
        self.allow.unlink()
        for data in (None, "{}", '["unterminated"'):
            if data is not None:
                self.allow.write_text(data)
            with self.assertRaises(Failure) as caught:
                await self.console.dispatch(self.a, "events", {"room": self.ids[0]})
            self.assertEqual(caught.exception.status, 403)

    async def test_owner_account_cannot_be_replaced(self):
        self.console.cfg["local_owner"] = self.a
        for method in ("codexLogin", "codexApiKey"):
            with self.assertRaises(Failure):
                await self.console.dispatch(self.a, method, {"room": self.ids[0]})

    async def test_cli_login_must_match_browser_without_replacing_profile(self):
        delivery = self.console.delivery
        root = delivery.folder(self.a)
        original = str(uuid.uuid4())
        (root / "active").write_text(original)
        for approved in (self.b, self.a):
            login, profile = (str(uuid.uuid4()) for _ in range(2))
            (root / ("flow-" + login)).write_text(profile)
            delivery.operator = AsyncMock(
                side_effect=[{}, {"userId": approved, "authenticated": True}, {}]
            )
            if approved != self.a:
                with self.assertRaises(Failure):
                    await delivery.wait(self.a, login)
                self.assertEqual((root / "active").read_text(), original)
                delivery.operator.assert_awaited_with(
                    self.a, "auth", "logout", profile=profile
                )
            else:
                await delivery.wait(self.a, login)
                self.assertEqual((root / "active").read_text(), profile)

    def test_demo_needs_both_live_browser_sessions(self):
        base = self.allow.parent
        state = base / "web"
        state.mkdir()
        directory = base / "miy-codex-demo"
        directory.mkdir()
        (directory / "testadmin1").write_text(self.b)
        cfg = dict(self.console.cfg, state=state)
        browser, sponsor = "a" * 64, "b" * 64
        with closing(sqlite3.connect(state / "browser.db")) as db:
            db.executescript(
                "CREATE TABLE sessions(token,subject,expires); CREATE TABLE demos(browser,sponsor);"
            )
            db.executemany(
                "INSERT INTO sessions VALUES(?,?,unixepoch()+300)",
                [(browser, self.b), (sponsor, self.a)],
            )
            db.execute("INSERT INTO demos VALUES(?,?)", (browser, sponsor))
            db.commit()
            self.assertTrue(demo_authorized(cfg, self.b, browser))
            self.assertFalse(demo_authorized(cfg, self.b, "c" * 64))
            db.execute("DELETE FROM sessions WHERE token=?", (sponsor,))
            db.commit()
            self.assertFalse(demo_authorized(cfg, self.b, browser))

    async def test_mcp_resource_reads_the_recorded_uri_and_survives_restart(self):
        app = self.console
        rid = self.ids[0]
        app.db.execute("UPDATE room SET thread=? WHERE id=?", (T1, rid))
        app.item(
            rid,
            {
                "id": "call-1",
                "type": "mcpToolCall",
                "server": "miy_app",
                "tool": "sample",
                "result": {
                    "content": [
                        {
                            "type": "resource_link",
                            "name": "report",
                            "uri": "report://current",
                        }
                    ]
                },
            },
            "turn",
            T1,
        )
        event = app.db.execute(
            "SELECT id FROM event WHERE room=? AND native_id='call-1'", (rid,)
        ).fetchone()[0]
        rpc = AsyncMock()
        rpc.call.return_value = {
            "contents": [
                {
                    "uri": "report://current/report.html",
                    "mimeType": "text/html",
                    "text": "<p>report</p>",
                }
            ]
        }
        app.session = AsyncMock(return_value=rpc)
        app.thread = AsyncMock(return_value=T1)
        inputs = {"room": rid, "event": event, "index": 0, "uri": "ignored"}
        saved = await app.dispatch(self.a, "resourceFile", inputs)
        self.assertEqual(rpc.call.await_args.args[1]["uri"], "report://current")
        self.assertEqual(saved, await app.dispatch(self.a, "resourceFile", inputs))
        rpc.call.assert_awaited_once()
        with app.files(rid).open(saved["path"]) as (stream, _):
            self.assertEqual(stream.read(), b"<p>report</p>")
        with self.assertRaises(Failure):
            await app.dispatch(self.b, "resourceFile", inputs)

    async def test_stale_action_keeps_current_turn(self):
        self.start_turn(self.ids[0])
        for action in ("approve", "interrupt", "send"):
            with self.assertRaises(Failure) as failed:
                await self.console.dispatch(
                    self.a,
                    action,
                    {
                        "room": self.ids[0],
                        "expectedThread": T2,
                        "expectedTurn": "turn-1",
                        "nonce": str(uuid.uuid4()),
                        "text": "hello",
                    },
                )
            self.assertEqual(failed.exception.status, 409)
        self.assertEqual(self.console.room(self.a, self.ids[0])["turn"], "turn-1")

    async def test_two_independent_cli_approvals_and_disconnect(self):
        console = self.console
        delivery = console.delivery
        approved = {owner: asyncio.Event() for owner in (self.a, self.b)}
        revoked = []

        async def operator(owner, *args, profile=None, timeout=None):
            if args[:2] == ("auth", "login"):
                return {
                    "loginId": str(uuid.uuid4()),
                    "userCode": "EXAMPLE",
                    "verificationUrl": "https://portal.invalid",
                    "expiresAt": int(time.time()) + 300,
                    "expiresIn": 300,
                }
            if args[:2] == ("auth", "wait"):
                self.assertGreaterEqual(timeout, 300)
                await approved[owner].wait()
            if args[:2] == ("auth", "status"):
                return {"userId": owner, "authenticated": True}
            if args[:2] == ("auth", "logout"):
                revoked.append(owner)
            return {}

        delivery.operator = operator
        requests = await asyncio.gather(
            *(console.dispatch(owner, "miyLogin", {}) for owner in approved)
        )
        self.assertEqual(await console.dispatch(self.a, "miyLogin", {}), requests[0])
        approved[self.b].set()
        await asyncio.sleep(0)
        self.assertTrue(
            (
                await console.dispatch(
                    self.b, "miyPoll", {"login": requests[1]["loginId"]}
                )
            )["connected"]
        )
        self.assertFalse(
            (
                await console.dispatch(
                    self.a, "miyPoll", {"login": requests[0]["loginId"]}
                )
            )["connected"]
        )
        approved[self.a].set()
        await asyncio.sleep(0)
        await console.dispatch(self.a, "miyDisconnect", {})
        self.assertEqual(revoked, [self.a])
        self.assertEqual(await delivery.connection(self.a), "unlinked")
        self.assertEqual(await delivery.connection(self.b), "connected")

    async def test_publish_recovers_lost_reply_and_checks_installed_release(self):
        app = self.console
        room = {"room": self.ids[0]}
        image = "sha256:" + "a" * 64
        review = {
            "job": str(uuid.uuid4()),
            "app": "test",
            "version": "1",
            "commit": "f" * 40,
            "image": image,
            "hash": "a" * 64,
            "state": {"generation": 1},
        }
        app.delivery.review = AsyncMock(return_value=review)
        receipt = await app.dispatch(self.a, "review", room)
        self.assertEqual(receipt, await app.dispatch(self.a, "review", room))
        job = {
            "id": str(uuid.uuid4()),
            "requestId": receipt["key"],
            "action": "deploy",
            "appId": "test",
            "environment": "dev",
            "imageId": image,
            "installationId": str(uuid.uuid4()),
            "releaseId": str(uuid.uuid4()),
            "status": "succeeded",
        }
        app.delivery.operator = AsyncMock(return_value={"jobs": [job]})
        app.delivery.api = AsyncMock()
        self.assertEqual(
            await app.dispatch(self.a, "publish", {**room, "key": receipt["key"]}),
            {"job": job["id"]},
        )
        app.delivery.api.assert_not_awaited()
        installation = {
            "id": job["installationId"],
            "releaseId": job["releaseId"],
            "environment": "dev",
            "appId": "test",
            "imageId": image,
            "runtimeStatus": "running",
        }
        for candidate, valid in (
            (installation, True),
            ({**installation, "releaseId": str(uuid.uuid4())}, False),
        ):
            app.delivery.api.side_effect = [job, {"installations": [candidate]}]
            state = await app.dispatch(self.a, "job", room)
            self.assertEqual(bool(state["url"]), valid)
            if valid:
                self.assertTrue(state["url"].startswith("https://dev2.example.invalid/a/"))

    async def test_source_picker_lists_apps_and_merges_release_history(self):
        r0, r1, r2, r3 = (str(uuid.uuid4()) for _ in range(4))
        jobs = [
            ("deploy", "dev", r0, "succeeded", "2026-11-20T01:00:00Z"),
            ("deploy", "dev", r1, "succeeded", "2026-11-21T01:00:00.5Z"),
            ("promote", "prod", r1, "succeeded", "2026-11-22T01:00:00Z"),
            ("restart", "dev", r1, "succeeded", "2026-11-23T01:00:00Z"),
            ("deploy", "dev", r3, "failed", "2026-11-24T01:00:00Z"),
            ("deploy", "dev", r2, "succeeded", "2026-11-25T01:00:00Z"),
        ]
        history = {"open": True}
        paths = []

        async def call(path, body=None):
            paths.append(path)
            if path == "/api/v1/me":
                return {
                    "admin": False,
                    "grants": [
                        {
                            "appId": "stock",
                            "environment": "dev",
                            "permission": "develop",
                        },
                        {"appId": "hr", "environment": "prod", "permission": "deploy"},
                    ],
                }
            if path.startswith("/api/v1/apps?"):
                if "cursor=" not in path:
                    return {
                        "apps": [
                            {
                                "id": "hr",
                                "name": "인사",
                                "disabled": True,
                                "distribution": "default_official",
                            }
                        ],
                        "nextCursor": "c/1",
                    }
                self.assertIn("cursor=c%2F1", path)
                return {
                    "apps": [
                        {
                            "id": "stock",
                            "name": "재고 관리",
                            "distribution": "organization",
                        }
                    ]
                }
            if path == "/api/v1/apps/stock":
                return {
                    "app": {"name": "재고 관리"},
                    "installations": [
                        {
                            "environment": "dev",
                            "version": "1.2.0",
                            "releaseId": r2,
                            "sourceCommit": "abc1234def",
                        },
                        {"environment": "prod", "version": "1.1.0", "releaseId": r1},
                    ],
                }
            if path.startswith("/api/v1/runtime/jobs?appId=stock&limit=200"):
                if not history["open"]:
                    raise Failure("forbidden", 403)
                return {
                    "jobs": [
                        dict(
                            zip(
                                (
                                    "action",
                                    "environment",
                                    "releaseId",
                                    "status",
                                    "createdAt",
                                ),
                                j,
                            )
                        )
                        for j in jobs
                    ]
                }
            raise AssertionError(path)

        self.console.delivery.session = AsyncMock(return_value=call)
        listing = await self.console.dispatch(self.a, "sourceApps", {})
        self.assertEqual(
            [
                (a["id"], a["canDevelop"], a["official"], a["disabled"])
                for a in listing["apps"]
            ],
            [("stock", True, False, False), ("hr", False, True, True)],
        )
        self.assertTrue(listing["complete"])
        self.assertEqual(self.console.delivery.session.await_count, 1)

        source = await self.console.dispatch(self.a, "sources", {"app": "stock"})
        rows = source["releases"]
        self.assertEqual([r["releaseId"] for r in rows], [r2, r1, r3, r0])
        self.assertEqual(
            (rows[0]["installed"], rows[0]["sourceCommit"]), (["dev"], "abc1234def")
        )
        self.assertEqual(
            (
                rows[1]["installed"],
                rows[1]["deployments"],
                rows[1]["action"],
                rows[1]["version"],
                rows[1]["deployed"],
            ),
            (["prod"], 2, "promote", "1.1.0", ["dev", "prod"]),
        )
        self.assertEqual(
            (rows[2]["status"], rows[2]["version"], rows[2]["installed"]),
            ("failed", None, []),
        )
        self.assertTrue(source["history"] and source["complete"])

        history["open"] = False
        source = await self.console.dispatch(self.a, "sources", {"app": "stock"})
        self.assertEqual([r["releaseId"] for r in source["releases"]], [r2, r1])
        self.assertFalse(source["history"])

        before = len(paths)
        with self.assertRaises(Failure):
            await self.console.dispatch(self.a, "sources", {"app": "../me"})
        with self.assertRaises(Failure):
            await self.console.dispatch(self.c, "sourceApps", {})
        self.assertEqual(len(paths), before)

    async def test_send_retry_and_recovered_events_do_not_duplicate(self):
        console = self.console
        room = self.ids[0]
        nonce = str(uuid.uuid4())
        console.db.execute("INSERT INTO sent VALUES(?,?)", (room, nonce))
        console.status(room, "running")
        self.assertEqual(
            await console.dispatch(
                self.a,
                "send",
                {
                    "room": room,
                    "nonce": nonce,
                    "text": "test",
                    "expectedThread": None,
                    "expectedTurn": None,
                },
            ),
            {},
        )
        item = {"type": "agentMessage", "id": "message-1", "text": "test"}
        console.item(room, item)
        console.item(room, item)
        state = await console.dispatch(self.a, "events", {"room": room})
        self.assertEqual(sum(e["kind"] == "assistant" for e in state["events"]), 1)

    def start_turn(self, room, thread=T1, turn="turn-1"):
        console = self.console
        console.db.execute(
            "UPDATE room SET thread=?,status='running' WHERE id=?", (thread, room)
        )
        console.db.execute(
            "UPDATE event SET thread=? WHERE room=? AND thread IS NULL", (thread, room)
        )
        console.on_notice(
            self.a, room, "turn/started", {"threadId": thread, "turn": {"id": turn}}
        )
        return lambda method, **p: console.on_notice(
            self.a, room, method, {"threadId": thread, "turnId": turn, **p}
        )

    async def test_stream_exposes_reasoning_output_plan_and_turn_summary(self):
        console, room = self.console, self.ids[0]
        notify = self.start_turn(room)
        notify(
            "item/started",
            item={"type": "reasoning", "id": "r1", "summary": [], "content": []},
        )
        notify("item/reasoning/summaryPartAdded", itemId="r1", summaryIndex=0)
        notify(
            "item/reasoning/summaryTextDelta",
            itemId="r1",
            summaryIndex=0,
            delta="**Plan** ",
        )
        notify(
            "item/reasoning/summaryTextDelta",
            itemId="r1",
            summaryIndex=0,
            delta="read files",
        )
        notify("item/commandExecution/outputDelta", itemId="c1", delta="line 1\n")
        notify("item/agentMessage/delta", itemId="m1", delta="Hel")
        notify("item/agentMessage/delta", itemId="m1", delta="lo")
        notify(
            "turn/plan/updated",
            explanation=None,
            plan=[{"step": "Edit", "status": "inProgress"}],
        )
        notify("turn/diff/updated", diff="diff --git a/x b/x")
        notify(
            "thread/tokenUsage/updated",
            tokenUsage={
                "total": {"totalTokens": 9},
                "last": {"totalTokens": 5},
                "modelContextWindow": 100,
            },
        )
        state = await console.dispatch(self.a, "events", {"room": room})
        live = state["live"]
        self.assertEqual(live["ids"], ["r1", "c1", "m1"])
        by_id = {i["id"]: i for i in live["items"]}
        self.assertEqual(by_id["r1"]["body"]["summary"], ["**Plan** read files"])
        self.assertEqual(by_id["c1"]["body"]["output"], "line 1\n")
        self.assertEqual(by_id["m1"]["body"]["text"], "Hello")
        self.assertEqual(live["plan"]["steps"][0]["status"], "inProgress")
        self.assertEqual(state["usage"]["window"], 100)
        # Only items changed after the browser's revision are sent again.
        notify("item/agentMessage/delta", itemId="m1", delta="!")
        again = await console.dispatch(
            self.a,
            "events",
            {
                "room": room,
                "after": state["events"][-1]["id"],
                "seen": live["rev"],
                "liveTurn": live["turn"],
            },
        )
        self.assertEqual([i["id"] for i in again["live"]["items"]], ["m1"])
        self.assertNotIn("diff", again["live"])
        notify(
            "item/completed",
            item={
                "type": "commandExecution",
                "id": "c1",
                "command": "ls",
                "cwd": "/work/app",
                "status": "completed",
                "exitCode": 0,
                "durationMs": 12,
                "aggregatedOutput": "line 1\n",
                "commandActions": [],
            },
        )
        notify(
            "item/completed",
            item={
                "type": "agentMessage",
                "id": "m1",
                "text": "Hello!",
                "phase": "final_answer",
            },
        )
        notify(
            "turn/completed",
            turn={
                "id": "turn-1",
                "status": "completed",
                "durationMs": 1500,
                "error": None,
            },
        )
        done = await console.dispatch(self.a, "events", {"room": room})
        kinds = [e["kind"] for e in done["events"]]
        self.assertEqual(kinds[-3:], ["command", "assistant", "turn"])
        turn = done["events"][-1]["body"]
        self.assertEqual(
            (turn["status"], turn["durationMs"], turn["diff"]),
            ("completed", 1500, "diff --git a/x b/x"),
        )
        self.assertEqual(done["events"][-3]["body"]["exitCode"], 0)
        self.assertIsNone(done["live"])
        self.assertEqual(done["status"], "idle")
        # A delta from another turn or thread is ignored.
        console.on_notice(
            self.a,
            room,
            "item/agentMessage/delta",
            {"threadId": "other", "turnId": "turn-1", "itemId": "x", "delta": "no"},
        )
        self.assertNotIn(room, console.streams)

    async def test_waiting_poll_returns_on_change_and_history_is_per_conversation(self):
        console, room = self.console, self.ids[0]
        notify = self.start_turn(room)
        first = await console.dispatch(self.a, "events", {"room": room})
        cursor = first["events"][-1]["id"]
        waiter = asyncio.create_task(
            console.dispatch(
                self.a,
                "events",
                {
                    "room": room,
                    "after": cursor,
                    "wait": True,
                    "version": first["version"],
                },
            )
        )
        await asyncio.sleep(0.05)
        self.assertFalse(waiter.done())
        notify("item/agentMessage/delta", itemId="m1", delta="hi")
        woke = await asyncio.wait_for(waiter, 2)
        self.assertEqual(woke["live"]["items"][0]["body"]["text"], "hi")
        notify(
            "turn/completed",
            turn={"id": "turn-1", "status": "interrupted", "error": None},
        )
        console.db.execute("UPDATE room SET thread=? WHERE id=?", (T2, room))
        console.event(room, "user", {"text": "second"})
        home = await console.dispatch(self.a, "home", {})
        chats = home["rooms"][0]["chats"]
        self.assertEqual({c["thread"] for c in chats}, {T1, T2})
        old = await console.dispatch(self.a, "events", {"room": room, "thread": T1})
        self.assertTrue(old["readonly"])
        self.assertEqual(old["events"][0]["body"]["text"], self.a)
        self.assertNotIn("second", [e["body"].get("text") for e in old["events"]])
        with self.assertRaises(Failure) as ctx:
            await console.dispatch(
                self.a, "openChat", {"room": room, "thread": str(uuid.uuid4())}
            )
        self.assertEqual(ctx.exception.status, 404)

    async def test_approval_accepts_only_offered_decisions(self):
        console, room = self.console, self.ids[0]
        self.start_turn(room)
        rpc = AsyncMock()
        rpc.process.returncode = None
        console.live[room] = (rpc, [])
        console.approvals[room] = {
            "id": 7,
            "key": "k",
            "decisions": ["accept", "decline"],
        }
        with self.assertRaises(Failure):
            await console.dispatch(
                self.a,
                "approve",
                {
                    "room": room,
                    "key": "k",
                    "expectedThread": T1,
                    "expectedTurn": "turn-1",
                    "decision": "acceptForSession",
                },
            )
        await console.dispatch(
            self.a,
            "approve",
            {
                "room": room,
                "key": "k",
                "expectedThread": T1,
                "expectedTurn": "turn-1",
                "decision": "decline",
            },
        )
        rpc.send.assert_awaited_with({"id": 7, "result": {"decision": "decline"}})
        self.assertEqual(console.room(self.a, room)["status"], "running")

    async def test_workspace_setup_runs_in_background_and_reports_failure(self):
        console, room = self.console, self.ids[0]
        console.db.execute("UPDATE room SET status='setup_failed' WHERE id=?", (room,))
        gate = asyncio.Event()

        async def prepare(*_):
            await gate.wait()
            raise Failure("릴리스 소스 복원 실패")

        console.delivery.prepare = prepare
        await console.dispatch(self.a, "retrySetup", {"room": room})
        await asyncio.sleep(0)
        state = await console.dispatch(self.a, "events", {"room": room})
        self.assertEqual(state["progress"]["label"], "소스 복원과 프로젝트 설정")
        with self.assertRaises(Failure):
            await console.dispatch(self.a, "diff", {"room": room})
        gate.set()
        await asyncio.sleep(0.05)
        state = await console.dispatch(self.a, "events", {"room": room})
        self.assertIsNone(state["progress"])
        self.assertEqual(state["status"], "setup_failed")
        self.assertEqual(
            state["events"][-1]["body"],
            {"text": "릴리스 소스 복원 실패", "level": "error"},
        )

    async def test_create_rejects_invalid_app_id_before_side_effects(self):
        self.console.delivery.verify = AsyncMock()
        for app in ("stock_v2", "a b", "한글", "a/1", "a!", "-a", "1a", "A", "a" * 49, "a\n"):
            with self.subTest(app=app), self.assertRaises(Failure) as err:
                await self.console.dispatch(self.a, "create", {"app": app, "name": "테스트"})
            self.assertEqual(err.exception.status, 400)
        self.console.delivery.verify.assert_not_awaited()

    async def test_new_workspace_requires_and_registers_the_selected_dev_audience(self):
        c = self.console
        c.delivery.verify = AsyncMock()
        c.background = Mock()
        data = {"app": "audience", "name": "Test"}
        for choice in (None, "open"):
            with self.assertRaises(Failure):
                await c.dispatch(self.a, "create", {**data, "devVisibility": choice})
        c.delivery.verify.assert_not_awaited()
        for choice in ("private", "shared"):
            rid = (await c.dispatch(self.a, "create", {**data, "devVisibility": choice}))["id"]
            self.assertEqual(c.room(self.a, rid)["dev_visibility"], choice)
            c.delivery.register = AsyncMock(return_value={"status": "pending", "appId": "audience",
                "appInstanceId": str(uuid.uuid4()), "appKey": "audience", "ownerSubject": self.a, "requestedBy": self.a})
            c.delivery.prepare = AsyncMock(return_value="commit")
            await c.setup_project(self.a, rid)
            c.delivery.register.assert_awaited_once_with(self.a, "audience", "Test", None, visibility=choice)

    async def test_prepare_rechecks_own_registration_before_issuing_grant(self):
        c, room = self.console, self.ids[0]
        c.db.execute("UPDATE room SET status='registration_pending' WHERE id=?", (room,))
        instance = c.room(self.a, room)["app_instance"]
        entry = {"appId":"test", "appKey":"test", "appInstanceId":instance, "requestedBy":self.a, "ownerSubject":self.a, "status":"pending"}
        c.delivery.verify = AsyncMock()
        c.delivery.api = AsyncMock(return_value={"registrations":[entry]})
        c.delivery.register = AsyncMock(return_value=entry)
        c.delivery.grant = AsyncMock(return_value="grant")
        c.delivery.project = AsyncMock(return_value={})
        rpc = AsyncMock()
        rpc.call.side_effect = [{"account": {"type": "chatgpt"}}, *(
            {"content": [{"text": json.dumps(value)}]} for value in
            ({}, {"platformBundleVersion": "0.17.2"}, {"target": {"appInstanceId": instance, "environment": "dev"}, "actions": dict.fromkeys(("read","build","dev_session","deploy"), True)})
        )]
        c.session = AsyncMock(return_value=rpc)
        c.thread = AsyncMock(return_value=T1)
        for decision, expected in (("pending", "registration_pending"), ("rejected", "registration_rejected"), ("approved", "idle")):
            entry["status"] = decision
            await c.dispatch(self.a, "prepare", {"room": room})
            await c.tasks[room]
            self.assertEqual(c.room(self.a, room)["status"], expected)
            if decision != "approved":
                c.delivery.grant.assert_not_awaited()
                c.session.assert_not_awaited()
        c.delivery.api.assert_awaited_with(self.a, "/api/v1/app-registrations?limit=2&appId=test")
        c.delivery.grant.assert_awaited_once_with(self.a, room, "test", instance=instance)
        c.session.assert_awaited_once_with(self.a, room, planning=False)
        self.assertEqual([call.args[1]["tool"] for call in rpc.call.await_args_list[1:]],
                         ["get_cli_help", "get_contract", "get_development_context"])

    async def test_mcp_readiness_errors_keep_codes_and_omit_raw_output(self):
        rpc = AsyncMock()
        for code in ("login_required", "delegation_expired_or_revoked", "delegation_scope_denied"):
            rpc.call.return_value = {"isError": True, "content": [{"text": json.dumps(
                {"error": {"code": code, "message": "PRIVATE-DIAGNOSTIC"}}
            )}]}
            with self.assertRaises(Failure) as error:
                await check_mcp_tool(rpc, T1, "get_contract", {})
            self.assertIn(code, str(error.exception))
            self.assertIn("CLI·MCP 다시 확인", str(error.exception))
            self.assertNotIn("PRIVATE", str(error.exception))

    async def test_successful_mcp_replies_still_require_the_expected_target(self):
        c, room = self.console, self.ids[0]
        instance = c.room(self.a, room)["app_instance"]
        c.execution_grant = AsyncMock()
        c.delivery.verify = AsyncMock()
        c.delivery.project = AsyncMock()
        rpc = AsyncMock()
        c.session = AsyncMock(return_value=rpc)
        c.thread = AsyncMock(return_value=T1)
        for version, target, message in [
            ("", {}, "서버 번들 버전"),
            ("1", {"appInstanceId": self.ids[1], "environment": "dev"}, "앱 또는 환경"),
            ("1", {"appInstanceId": instance, "environment": "prod"}, "앱 또는 환경"),
        ]:
            rpc.call.side_effect = [{"account": {"type": "chatgpt"}}, *(
                {"content": [{"text": json.dumps(v)}]} for v in
                ({}, {"platformBundleVersion": version}, {"target": target})
            )]
            with self.assertRaisesRegex(Failure, message):
                await c.ready(self.a, room)
            self.assertEqual(c.room(self.a, room)["status"], "configured")


    async def test_older_project_uses_bound_platform_cli_for_development_context(self):
        c, room = self.console, self.ids[0]
        instance = c.room(self.a, room)["app_instance"]
        c.execution_grant = AsyncMock()
        c.delivery.verify = AsyncMock()
        c.delivery.project = AsyncMock()
        c.delivery.project_context = AsyncMock(return_value={"target": {"appInstanceId": instance, "environment": "dev"}, "actions": dict.fromkeys(("read","build","dev_session","deploy"), True)})
        rpc = AsyncMock()
        rpc.call.side_effect = [
            {"account": {"type": "chatgpt"}}, {"content": [{"text": "{}"}]},
            {"content": [{"text": '{"bundleVersion":"0.17.1","platformBundleVersion":"0.17.2"}'}]},
        ]
        c.session = AsyncMock(return_value=rpc)
        c.thread = AsyncMock(return_value=T1)
        await c.ready(self.a, room)
        c.delivery.project_context.assert_awaited_once_with(room, instance, planning=False)
        self.assertEqual(c.room(self.a, room)["status"], "idle")

    async def test_setup_persists_pending_registration_with_prepared_source(self):
        c, room = self.console, self.ids[0]
        instance = str(uuid.uuid4())
        c.db.execute("UPDATE room SET app_instance=NULL WHERE id=?", (room,))
        c.delivery.register = AsyncMock(return_value={"appInstanceId":instance, "appId":"test", "appKey":"test",
                                                     "ownerSubject":self.a, "requestedBy":self.a, "status":"pending"})
        c.delivery.prepare = AsyncMock(return_value="commit")
        await c.setup_project(self.a, room)
        row = c.room(self.a, room)
        self.assertEqual((row["baseline"], row["status"]), ("commit", "registration_pending"))

    async def test_restored_release_reports_the_failing_cli_step(self):
        c, room = self.console, self.ids[0]
        c.db.execute("UPDATE room SET release=?,status='configured' WHERE id=?", (T2, room))
        c.delivery.verify = AsyncMock()
        c.delivery.api = AsyncMock()
        c.delivery.grant = AsyncMock(return_value="grant")
        c.delivery.project = AsyncMock(side_effect=Failure("component_sync_failed"))
        await c.dispatch(self.a, "prepare", {"room": room})
        await c.tasks[room]
        state = await c.dispatch(self.a, "events", {"room": room})
        self.assertEqual(state["events"][-1]["body"], {
            "level": "error", "text": "컴포넌트 동기화 단계에서 실패했습니다. component_sync_failed"
        })
        c.delivery.api.assert_not_awaited()


if __name__ == "__main__":
    unittest.main()
