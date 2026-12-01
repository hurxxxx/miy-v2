import asyncio
import json
import tempfile
import unittest
import uuid
from pathlib import Path
from unittest.mock import AsyncMock

from native import Failure
from planning import FILE_LIMIT
from recover_answers import recover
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
        self.assertTrue(all("execution" not in p for p in self.store.revisions(self.room, self.thread)))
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
        turn = self.rpc.call.return_value["turn"]["id"]
        current, previous = self.store.revisions(self.room, self.thread)
        self.assertNotIn("execution", current)
        self.assertEqual(previous["execution"], {"turn": turn, "status": "running"})
        self.c.status(self.room, "waiting")
        self.assertEqual(self.store.revisions(self.room, self.thread)[-1]["execution"]["status"], "waiting")
        self.c.event(self.room, "turn", {"status": "interrupted"}, "turn:" + turn, turn, self.thread)
        self.c.status(self.room, "interrupted")
        self.assertEqual(self.store.revisions(self.room, self.thread)[-1]["execution"]["status"], "interrupted")
        self.rpc.call.return_value = {"turn": {"id": "retry"}}
        await self.c.dispatch(self.a, "send", {**data, "nonce": key()})
        self.c.event(self.room, "turn", {"status": "completed"}, "turn:retry", "retry", self.thread)
        self.c.db.execute("UPDATE room SET thread=?,turn='unrelated',status='running' WHERE id=?", (key(), self.room))
        past = await self.c.dispatch(self.a, "events", {"room": self.room, "thread": self.thread})
        self.assertTrue(past["readonly"])
        self.assertEqual(past["plans"][-1]["execution"], {"turn": "retry", "status": "completed"})
        self.assertNotIn("execution", past["plans"][0])

    async def test_expired_and_foreign_question(self):
        q = {"id": "q", "question": "Choose", "options": [{"label": "one"}]}
        self.c.questions[self.room][10] = {
            "key": "k",
            "questions": [q, {"id": "message", "question": "Details?"}, {"id": "password", "question": "Private?", "isSecret": True}],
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
            "answers": {"q": "one", "message": "직접 쓴 답변", "password": "sample-private-value"},
        }
        with self.assertRaises(Failure):
            await self.c.dispatch(self.b, "answerQuestion", data)
        self.rpc.send.side_effect = BrokenPipeError
        with self.assertRaises(BrokenPipeError):
            await self.c.dispatch(self.a, "answerQuestion", data)
        self.assertEqual(self.c.db.execute("SELECT COUNT(*) FROM event").fetchone()[0], 0)
        self.rpc.send.side_effect = None
        await self.c.dispatch(self.a, "answerQuestion", data)
        self.assertEqual(self.rpc.send.await_args.args[0]["result"]["answers"], {
            k: {"answers": [v]} for k, v in data["answers"].items()
        })
        with self.assertRaises(Failure):
            await self.c.dispatch(self.a, "answerQuestion", data)
        feed = await self.c.dispatch(self.a, "events", {"room": self.room, "thread": self.thread})
        self.assertEqual(len(feed["events"]), 1)
        event = feed["events"][0]
        self.assertEqual((event["kind"], event["thread"], event["turn"]), ("questionAnswer", self.thread, "t"))
        self.assertEqual(event["body"]["replies"], [
            {"question": "Choose", "answer": "one"},
            {"question": "Details?", "answer": "직접 쓴 답변"},
            {"question": "Private?", "answer": None},
        ])
        self.assertNotIn("sample-private-value", json.dumps(feed))

    async def test_revising_old_version_uses_that_text_in_read_only_plan_mode(self):
        for turn, body in [("first", "원본 계획"), ("second", "다른 계획")]:
            self.store.save_plan(self.room, self.thread, turn, {"id": turn, "text": body})
        older = self.store.revisions(self.room, self.thread)[-1]
        data = {
            "room": self.room, "mode": "plan", "planRevisionId": older["id"],
            "expectedThread": self.thread, "expectedTurn": None, "nonce": key(),
        }
        with self.assertRaises(Failure):
            await self.c.dispatch(self.a, "send", data)
        await self.c.dispatch(self.a, "send", {**data, "text": "수량 추가"})
        self.c.session.assert_awaited_once_with(self.a, self.room, planning=True)
        method, params = self.rpc.call.await_args.args
        self.assertEqual(method, "turn/start")
        self.assertEqual(params["collaborationMode"]["mode"], "plan")
        self.assertEqual(params["additionalContext"], {"plan_to_revise": {"kind": "application", "value": "원본 계획"}})
        self.assertTrue(all("execution" not in p for p in self.store.revisions(self.room, self.thread)))

    def test_recover_only_paired_answers_in_the_owners_thread(self):
        self.c.event(self.room, "assistant", {"text": "hello"}, turn="T", thread=self.thread)
        state = self.c.linux.root
        entries = [
            ("session_meta", {"id": self.thread}),
            ("turn_context", {"turn_id": "T"}),
            ("response_item", {"type": "function_call", "name": "request_user_input", "call_id": "c",
                               "arguments": json.dumps({"questions": [{"id": "q", "question": "Which?"}]})}),
            ("response_item", {"type": "function_call_output", "call_id": "c",
                               "output": json.dumps({"answers": {"q": {"answers": ["A"]}}})}),
        ]
        for owner in [self.b, self.a]:
            folder = state / "accounts" / owner / ".codex/sessions/2026/12/01"
            folder.mkdir(parents=True)
            path = folder / f"rollout-test-{self.thread}.jsonl"
            path.write_text("".join(json.dumps({"type": t, "payload": b, "timestamp": "2026-12-01T00:00:00Z"}) + "\n" for t, b in entries))
        self.assertEqual(recover(self.c.db, state, 0), 0)
        self.assertEqual(recover(self.c.db, state, 2_000_000_000_000), 1)
        self.assertEqual(recover(self.c.db, state, 2_000_000_000_000), 0)
        row = self.c.db.execute("SELECT room,body FROM event WHERE kind='questionAnswer'").fetchone()
        self.assertEqual(row["room"], self.room)
        self.assertEqual(json.loads(row["body"])["replies"], [{"question": "Which?", "answer": "A"}])
