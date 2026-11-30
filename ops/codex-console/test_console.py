"""Tests for tenant separation, RPC admission and private Codex events."""

import json
import tempfile
import unittest
import uuid
from pathlib import Path
from unittest.mock import AsyncMock

from native import Failure
from runtime import Console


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
                "tools": p,
                "data": p / "data",
                "portal": "https://portal.invalid",
            }
        )
        self.addCleanup(self.console.db.close)
        self.ids = []
        for own in (self.a, self.b):
            room = str(uuid.uuid4())
            self.console.db.execute(
                "INSERT INTO room(id,owner,app,name,status) VALUES(?,?, 'test','test','idle')",
                (room, own),
            )
            self.ids.append(room)
            self.console.event(room, "user", own)

    async def test_list_and_history(self):
        home = await self.console.dispatch(self.a, "home", {})
        self.assertEqual([r["id"] for r in home["rooms"]], self.ids[:1])
        info = await self.console.dispatch(self.a, "events", {"room": self.ids[0]})
        self.assertEqual([e["body"] for e in info["events"]], [self.a])
        info = await self.console.dispatch(
            self.a, "events", {"room": self.ids[0], "after": info["events"][-1]["id"]}
        )
        self.assertFalse(info["events"])

    async def test_foreign_room_is_indistinguishable_from_unknown(self):
        for op in (
            "events",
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

    async def test_send_retry_and_recovered_events_do_not_duplicate(self):
        console = self.console
        room = self.ids[0]
        nonce = str(uuid.uuid4())
        console.db.execute("INSERT INTO sent VALUES(?,?)", (room, nonce))
        console.status(room, "running")
        self.assertEqual(
            await console.dispatch(
                self.a, "send", {"room": room, "nonce": nonce, "text": "test"}
            ),
            {},
        )
        item = {"type": "agentMessage", "id": "message-1", "text": "test"}
        console.item(room, item)
        console.item(room, item)
        state = await console.dispatch(self.a, "events", {"room": room})
        self.assertEqual(sum(e["kind"] == "assistant" for e in state["events"]), 1)


if __name__ == "__main__":
    unittest.main()
