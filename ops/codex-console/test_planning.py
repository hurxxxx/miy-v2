import asyncio
import json
import tempfile
import unittest
import uuid
from pathlib import Path
from unittest.mock import AsyncMock

from native import Failure
from planning import FILE_LIMIT
from runtime import Console


def key():
    return str(uuid.uuid4())


class PlanWorkflow(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        self.a, self.b, self.room, self.foreign, self.thread = (key() for _ in range(5))
        (root / "allow").write_text(json.dumps([self.a, self.b]))
        self.c = Console(
            {
                "local_owner": self.a,
                "tools": root,
                "data": root / "data",
                "portal": "https://example.invalid",
                "allowlist": root / "allow",
            }
        )
        self.addCleanup(self.c.db.close)
        self.store = self.c.planning
        for room, owner in ((self.room, self.a), (self.foreign, self.b)):
            self.c.db.execute(
                "INSERT INTO room(id,owner,app,name,status,thread) VALUES(?,?,'same','test','idle',?)",
                (room, owner, self.thread),
            )
        self.rpc = AsyncMock()
        self.rpc.models = [
            {"id": "test", "model": "test", "efforts": [], "default": True}
        ]
        self.rpc.call.return_value = {"turn": {"id": "turn-test"}}
        self.c.session = AsyncMock(return_value=self.rpc)
        self.c.thread = AsyncMock(return_value=self.thread)

    async def upload(self, id, content, *, commit=True, name="재고표"):
        stream = asyncio.StreamReader()
        stream.feed_data(content + (b"!" if commit else b""))
        stream.feed_eof()
        return await self.store.upload(
            self.room, id, name, len(content), stream, lambda: None
        )

    async def test_original_retries_quota_deletion_and_recovery(self):
        id, other = key(), key()
        with self.assertRaises(Failure):
            await self.upload(id, b"old", commit=False)
        self.assertEqual(self.store.catalog(self.room), [])
        await self.upload(id, b"old")
        await self.upload(id, b"old")
        await self.upload(other, b"new")
        self.assertEqual(len(self.store.catalog(self.room)), 2)
        with self.assertRaises(Failure):
            await self.store.upload(
                self.room, key(), "large", FILE_LIMIT + 1, None, lambda: None
            )
        with self.assertRaises(Failure):
            await self.upload(key(), b"x", name="../x")
        self.store.inputs(self.room, [id], "")
        self.assertEqual(
            (self.store.view(self.room) / id / "재고표").read_bytes(), b"old"
        )
        self.assertFalse((self.store.view(self.room) / other).exists())
        self.store.remove(self.room, id)
        self.assertFalse((self.store.view(self.room) / id).exists())
        with self.assertRaises(Failure):
            await self.upload(id, b"new")
        await self.upload(id, b"old", name="renamed")
        self.assertEqual(self.store.reference(self.room, id)["name"], "재고표")
        with self.assertRaises(Failure):
            self.store.reference(self.foreign, id)

    async def test_selected_plan_with_missing_file_and_simultaneous_submissions(self):
        id = key()
        await self.upload(id, b"source")
        self.c.db.execute(
            "INSERT INTO console_submission VALUES(?,?,?,?,?,?,?,?)",
            (
                self.room,
                key(),
                self.thread,
                "T1",
                "plan",
                json.dumps([id]),
                "",
                "accepted",
            ),
        )

        def plan(turn, body):
            self.c.item(
                self.room, {"type": "plan", "id": turn, "text": body}, turn, self.thread
            )

        plan("T1", "first")
        plan("T1", "first")
        plan("T2", "second")
        versions = self.store.revisions(self.room, self.thread)
        self.assertEqual([p["version"] for p in versions], [2, 1])
        version = versions[-1]["id"]
        for room, owner in ((self.foreign, self.b), (self.room, self.b)):
            with self.assertRaises(Failure):
                await self.c.dispatch(
                    owner,
                    "planRevision",
                    {"id": version, "room": room, "thread": self.thread},
                )
        self.store.remove(self.room, id)
        data = {
            "room": self.room,
            "planRevisionId": version,
            "mode": "execute",
            "expectedThread": self.thread,
            "expectedTurn": None,
            "nonce": key(),
        }
        with self.assertRaises(Failure):
            await self.c.dispatch(self.a, "send", data)
        self.rpc.call.assert_not_awaited()
        await self.upload(id, b"source")
        results = await asyncio.gather(
            *(
                self.c.dispatch(self.a, "send", d)
                for d in (data, data, {**data, "nonce": key()})
            ),
            return_exceptions=True,
        )
        self.assertEqual(results[:2], [{}, {}])
        self.assertIsInstance(results[2], Failure)
        self.rpc.call.assert_awaited_once()
        method, params = self.rpc.call.await_args.args
        self.assertEqual(method, "turn/start")
        self.assertEqual(params["additionalContext"]["approved_plan"]["value"], "first")
        self.assertIn(id, params["input"][-1]["text"])
        with self.assertRaises(Failure):
            await self.c.dispatch(
                self.a, "send", {**data, "planRevisionId": versions[0]["id"]}
            )

    async def test_expired_and_foreign_question(self):
        q = {"id": "q", "question": "Choose", "options": [{"label": "one"}]}
        self.c.questions[self.room][10] = {
            "key": "k",
            "questions": [q],
            "blocking": True,
        }
        self.c.db.execute(
            "UPDATE room SET status='waiting', turn='t' WHERE id=?", (self.room,)
        )
        self.c.live[self.room] = (self.rpc, [])
        data = {
            "room": self.room,
            "expectedThread": self.thread,
            "expectedTurn": "t",
            "key": "k",
            "answers": {"q": "one"},
        }
        with self.assertRaises(Failure):
            await self.c.dispatch(self.b, "answerQuestion", data)
        await self.c.dispatch(self.a, "answerQuestion", data)
        self.rpc.send.assert_awaited_once_with(
            {"id": 10, "result": {"answers": {"q": {"answers": ["one"]}}}}
        )
        with self.assertRaises(Failure):
            await self.c.dispatch(self.a, "answerQuestion", data)
