"""Hosted room regressions. MIY_HOSTED_CONTAINER_TEST=1 also runs an isolated Docker relay."""

import asyncio
import json
import os
import shutil
import tempfile
import time
import unittest
import uuid
from datetime import datetime, timedelta, timezone
from pathlib import Path
from unittest.mock import AsyncMock, Mock, patch

from delivery import RetiredApp
from native import Failure
from runtime import Console, check_workspace_actions
from sandbox import private


class HostedRoom(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        allow = self.root / "allow.json"
        self.owner, self.other, self.room, self.instance = [
            str(uuid.uuid4()) for _ in range(4)
        ]
        self.internal = "i-" + uuid.UUID(self.instance).hex
        allow.write_text(json.dumps([self.owner, self.other]))
        self.c = Console(
            {
                "allowlist": str(allow),
                "local_owner": self.owner,
                "data": self.root / "data",
                "tools": self.root / "tools",
                "portal": "https://portal.example.test",
                "origin": "https://codex.example.test",
                "dev_origin": "https://dev.example.test",
                "runtime_socket": str(self.root / "runtime.sock"),
                "toolchain": "/usr/bin",
                "node": "/usr/bin",
                "pnpm": "/usr/bin",
            }
        )
        self.addCleanup(self.c.db.close)
        self.c.db.execute(
            "INSERT INTO room(id,owner,app,app_key,app_instance,app_owner,name,status,baseline,grant_id) VALUES(?,?,?,?,?,?,'Demo','idle','commit','old')",
            (self.room, self.owner, self.internal, "demo", self.instance, self.owner),
        )
        self.project = private(self.root / "data" / "rooms" / self.room / "project")
        (self.project / "miy.bundle.json").write_text('{"bundleVersion":"0.17.2"}')

    async def test_grant_issues_mode_specific_dev_actions_for_bound_instance(self):
        delivery = self.c.delivery
        delivery.verify = AsyncMock()
        self.c.db.execute("UPDATE room SET grant_id=NULL WHERE id=?", (self.room,))
        for planning, expected in (
            (True, ["read"]),
            (False, ["read", "build", "dev_session", "deploy"]),
        ):
            grant = str(uuid.uuid4())

            async def issue(owner, *args):
                self.assertEqual(owner, self.owner)
                if "revoke" in args:
                    return {}
                self.assertEqual(args[args.index("--app-instance") + 1], self.instance)
                self.assertEqual(args[args.index("--environment") + 1], "dev")
                actions = [args[i + 1] for i, arg in enumerate(args) if arg == "--action"]
                self.assertCountEqual(actions, expected)
                Path(args[args.index("--credential-file") + 1]).write_bytes(b"fixture")
                return {"delegation": {
                    "id": grant, "appId": self.internal, "appInstanceId": self.instance,
                    "environment": "dev", "actions": actions,
                }}

            identity = {"authenticated": True, "userId": self.owner, "sessionId": str(uuid.uuid4()),
                        "context": "default" if planning else "codex-grant-" + grant,
                        "delegation": {"id": grant, "appId": self.internal, "appInstanceId": self.instance,
                                       "environment": "dev", "actions": expected, "expiresAt": "2099-01-01"}}
            delivery.operator = AsyncMock(side_effect=issue)
            with (
                self.subTest(planning=planning),
                patch("delivery.cli", new_callable=AsyncMock, return_value=identity) as worker_cli,
            ):
                issued = await delivery.grant(
                    self.owner, self.room, self.internal, planning=planning, instance=self.instance
                )
                self.assertEqual(issued, grant)
                selector = "MIY_CONTEXT=codex-grant-" + grant
                self.assertEqual(any(selector in call.args[0] for call in worker_cli.await_args_list), not planning)
                self.assertEqual(selector in delivery.linux.worker(self.room), not planning)
                self.assertNotIn(selector, delivery.linux.worker(self.room, planning=True))

    async def test_candidate_failures_and_crash_recovery_preserve_active_profile(self):
        c = self.c
        old = str(uuid.uuid4())
        db = c.db
        db.execute("UPDATE room SET grant_id=? WHERE id=?", (old, self.room))
        db.execute("INSERT INTO room_grant(operation,room,planning,grant_id,state) VALUES(?,?,0,?,'active')",
                   (str(uuid.uuid4()), self.room, old))
        old_profile = private(c.linux.profile(self.room, old))
        (old_profile / "sentinel").write_text("working")
        c.delivery.verify = AsyncMock()
        revoked = []
        for stage in ("import", "bind"):
            candidate = str(uuid.uuid4())
            scope = {"id": candidate, "appId": self.internal, "appInstanceId": self.instance, "environment": "dev",
                     "actions": ["read", "build", "deploy", "dev_session"], "expiresAt": "2099-01-01"}
            async def operator(owner, *args):
                if "revoke" in args:
                    revoked.append(args[-1])
                    return {}
                Path(args[args.index("--credential-file") + 1]).write_bytes(b"fixture")
                return {"delegation": scope}
            async def cli(args, **kwargs):
                self.assertIn("MIY_CONTEXT=codex-grant-" + candidate, args)
                if (stage == "import" and "/tools/import_grant.py" in args) or (stage == "bind" and "bind" in args):
                    raise Failure(stage)
                return {"delegation": scope, "sessionId": candidate, "context": "codex-grant-" + candidate,
                        "authenticated": True, "userId": self.owner}
            c.delivery.operator = operator
            with patch("delivery.cli", side_effect=cli), self.assertRaisesRegex(Failure, stage):
                await c.delivery.grant(self.owner, self.room, self.internal, instance=self.instance)
            self.assertEqual(c.linux.active_grant(self.room, False), old)
            self.assertEqual(revoked[-1], candidate)
            self.assertFalse(c.linux.profile(self.room, candidate).exists())
            self.assertEqual((old_profile / "sentinel").read_text(), "working")

        # A fresh runtime sees either side of the durable activation transaction.
        for committed in (False, True):
            candidate = str(uuid.uuid4())
            private(c.linux.profile(self.room, candidate))
            if committed:
                db.execute("UPDATE room_grant SET state='retired' WHERE grant_id=?", (old,))
                db.execute("UPDATE room SET grant_id=? WHERE id=?", (candidate, self.room))
            db.execute("INSERT INTO room_grant(operation,room,planning,grant_id,state) VALUES(?,?,0,?,?)",
                       (str(uuid.uuid4()), self.room, candidate, "active" if committed else "staging"))
            reopened = Console(c.cfg)
            try:
                reopened.delivery.operator = AsyncMock()
                await reopened.delivery.cleanup_grants(self.owner, self.room, False)
                retained, discarded = (candidate, old) if committed else (old, candidate)
                self.assertEqual(reopened.linux.active_grant(self.room, False), retained)
                self.assertTrue(reopened.linux.profile(self.room, retained).is_dir())
                reopened.delivery.operator.assert_awaited_once_with(self.owner, "--yes", "auth", "delegations", "revoke", discarded)
                self.assertFalse(reopened.linux.profile(self.room, discarded).exists())
                await reopened.delivery.cleanup_grants(self.owner, self.room, False)
                self.assertEqual(reopened.delivery.operator.await_count, 1)
            finally:
                reopened.db.close()

    async def test_room_mode_switch_and_grant_renewal_replace_the_controller(self):
        c = self.c
        c.cfg["owner_email"] = "fixture@example.invalid"
        c.owner_grant = AsyncMock(return_value={"credential": {}, "expires": time.time() + 3600})
        c.execution_grant = AsyncMock()
        async def issue(*args, **kwargs):
            c.db.execute("UPDATE room SET plan_grant_until=? WHERE id=?", (int(time.time()) + 86400, self.room))
        c.delivery.grant = AsyncMock(side_effect=issue)
        c.previews.control = AsyncMock()
        c.linux.links = AsyncMock(return_value=[])
        plan_identity = {"authenticated": True, "userId": self.owner, "context": "default",
                         "delegation": {"id": "plan", "appId": self.internal, "appInstanceId": self.instance,
                                        "environment": "dev", "actions": ["read"], "expiresAt": "2099-01-01"}}
        c.delivery.project_identity = AsyncMock(return_value=plan_identity)

        async def start(*_):
            rpc = Mock()
            rpc.process.returncode = None
            rpc.reader.done.return_value = False
            rpc.call = AsyncMock(return_value={"account": {"type": "chatgpt", "email": c.cfg["owner_email"]}})
            rpc.close = AsyncMock()
            return rpc

        marker = self.project.parent / "execution-context"
        marker.write_text("codex-grant-old")
        with patch("runtime.Rpc.start", side_effect=start):
            execution = await c.session(self.owner, self.room, planning=False)
            self.assertEqual(execution.project_context, "codex-grant-old")
            plan = await c.session(self.owner, self.room, planning=True)
            execution.close.assert_awaited_once()
            self.assertEqual(plan.project_context, "default")
            self.assertIs(plan, await c.session(self.owner, self.room, planning=True))
            # Recovery may finish publishing a plan profile before the old RPC closes.
            # Both profiles use the context name "default".
            next_id = str(uuid.uuid4())
            c.db.execute("INSERT INTO room_grant(operation,room,planning,grant_id,state) VALUES(?,?,1,?,'active')",
                         (str(uuid.uuid4()), self.room, next_id))
            c.db.execute("UPDATE room SET plan_grant_id=? WHERE id=?", (next_id, self.room))
            plan_identity["delegation"]["id"] = next_id
            replaced = await c.session(self.owner, self.room, planning=True)
            plan.close.assert_awaited_once()
            self.assertEqual(replaced.profile_grant, next_id)
            plan = replaced
            c.delivery.project_identity.side_effect = Failure("delegation_expired_or_revoked")
            renewed = await c.session(self.owner, self.room, planning=True)
            plan.close.assert_awaited_once()
            self.assertEqual(c.delivery.grant.await_count, 2)
            execution = await c.session(self.owner, self.room, planning=False)
            renewed.close.assert_awaited_once()
            marker.write_text("codex-grant-new")
            new = await c.session(self.owner, self.room, planning=False)
            execution.close.assert_awaited_once()
            self.assertEqual(new.project_context, "codex-grant-new")
            preview = c.linux.worker(self.room, hosted_run=str(uuid.uuid4()), preview_cli=c.linux.tools / "miy")
            self.assertIn("MIY_CONTEXT=codex-grant-new", preview)
            self.assertNotIn("MIY_CONTEXT=codex-grant-new", c.linux.worker(str(uuid.uuid4())))

    async def test_grant_rechecks_actions_owner_instance_and_expiry(self):
        c = self.c
        expires = (datetime.now(timezone.utc) + timedelta(hours=1)).isoformat()
        actions = ["read", "build", "dev_session", "deploy"]
        expected = {
            "id": "old",
            "appId": self.internal,
            "appInstanceId": self.instance,
            "environment": "dev",
            "actions": actions,
            "expiresAt": expires,
        }
        c.delivery.grant = AsyncMock(return_value="new")
        c.delivery.operator = AsyncMock()
        for mutation in (
            {},
            {"actions": ["read", "build", "dev_session"]},
            {"actions": actions + ["promote"]},
            {"environment": "prod"},
            {"appInstanceId": str(uuid.uuid4())},
            {"expiresAt": "2000-01-01"},
        ):
            c.db.execute("UPDATE room SET grant_id='old' WHERE id=?", (self.room,))
            c.delivery.project_identity = AsyncMock(
                return_value={
                    "userId": self.owner,
                    "context": "codex-grant-old",
                    "authenticated": True,
                    "delegation": {**expected, **mutation},
                }
            )
            c.delivery.grant.reset_mock()
            if mutation and "expiresAt" not in mutation:
                with self.assertRaisesRegex(Failure, "일치하지"):
                    await c.execution_grant(self.owner, self.room)
            else:
                await c.execution_grant(self.owner, self.room)
            self.assertEqual(c.delivery.grant.await_count, int("expiresAt" in mutation))
        for action in ("previewStart", "previewOpen", "previewStop"):
            with self.assertRaises(Failure):
                await c.dispatch(self.other, action, {"room": self.room})

    async def test_transient_lookup_retries_once_without_changing_live_grant(self):
        c = self.c
        rpc = Mock()
        c.live[self.room] = (rpc, [])
        c.delivery.grant = AsyncMock()
        c.delivery.operator = AsyncMock()
        for planning in (False, True):
            for error in (Failure("network_timeout"), Failure("authentication_in_use"), Failure("backend_failure", 502)):
                c.delivery.project_identity = AsyncMock(side_effect=error)
                with self.assertRaisesRegex(Failure, "권한 확인 일시 실패"):
                    if planning:
                        c.db.execute("UPDATE room SET plan_grant_until=1 WHERE id=?", (self.room,))
                        await c.session(self.owner, self.room, planning=True)
                    else:
                        await c.execution_grant(self.owner, self.room)
                self.assertEqual(c.delivery.project_identity.await_count, 2)
                self.assertIs(c.live[self.room][0], rpc)
        c.delivery.grant.assert_not_awaited()
        c.delivery.operator.assert_not_awaited()

    async def test_transient_readiness_failure_keeps_previously_ready_room(self):
        c = self.c
        c.delivery.verify = AsyncMock()
        c.delivery.project_identity = AsyncMock(side_effect=Failure("network_timeout"))
        c.delivery.grant = AsyncMock()
        await c.dispatch(self.owner, "prepare", {"room": self.room})
        await c.tasks[self.room]
        state = await c.events(self.owner, self.room, {})
        self.assertEqual(state["status"], "idle")
        self.assertIn("권한 확인 일시 실패", state["setupError"])
        c.delivery.grant.assert_not_awaited()

    async def test_lost_issuance_ack_recovers_only_the_matching_operation(self):
        c = self.c
        op, grant = str(uuid.uuid4()), str(uuid.uuid4())
        c.db.execute("INSERT INTO room_grant(operation,room,planning,state) VALUES(?,?,0,'issuing')", (op,self.room))
        c.delivery.operator = AsyncMock(side_effect=[
            {"delegations": [{"name":"other", "id":self.other}], "nextCursor": "continue"},
            {"delegations": [{"name":"codex-"+op, "id":grant}], "nextCursor": None},
            {"revoked": True}])
        await c.delivery.cleanup_grants(self.owner, self.room, False)
        self.assertEqual(c.delivery.operator.await_args.args, (self.owner, "--yes", "auth", "delegations", "revoke", grant))
        self.assertIsNone(c.db.execute("SELECT 1 FROM room_grant WHERE operation=?", (op,)).fetchone())
        self.assertEqual(c.room(self.owner, self.room)["grant_id"], "old")

    def test_effective_mcp_actions_depend_on_mode(self):
        ctx = {"target": {"appInstanceId": self.instance, "environment": "dev"},
               "actions": {"read": True, "build": False, "deploy": False, "dev_session": False}}
        check_workspace_actions(ctx, self.instance, True)
        with self.assertRaisesRegex(Failure, "build"):
            check_workspace_actions(ctx, self.instance, False)
        ctx["actions"]["deploy"] = True
        with self.assertRaisesRegex(Failure, "읽기 이외"):
            check_workspace_actions(ctx, self.instance, True)

    async def test_bound_room_never_registers_replacement_and_reuse_requires_confirmation(
        self,
    ):
        c = self.c
        c.delivery.prepare = AsyncMock(return_value="commit")
        c.delivery.register = AsyncMock()
        await c.setup_project(self.owner, self.room)
        c.delivery.register.assert_not_awaited()
        old, new = self.instance, str(uuid.uuid4())
        c.db.execute(
            "UPDATE room SET app_instance=NULL,app='demo',baseline=NULL,status='new' WHERE id=?",
            (self.room,),
        )
        c.delivery.register.side_effect = [
            RetiredApp(old),
            {
                "appId": "i-" + uuid.UUID(new).hex,
                "appKey": "demo",
                "appInstanceId": new,
                "ownerSubject": self.owner,
                "requestedBy": self.owner,
                "status": "approved",
            },
        ]
        with self.assertRaises(RetiredApp):
            await c.setup_project(self.owner, self.room)
        self.assertEqual(c.room(self.owner, self.room)["retired_instance"], old)
        with self.assertRaises(Failure):
            await c.dispatch(
                self.owner,
                "retrySetup",
                {"room": self.room, "previousAppInstanceId": new},
            )
        await c.dispatch(
            self.owner, "retrySetup", {"room": self.room, "previousAppInstanceId": old}
        )
        await c.tasks[self.room]
        self.assertEqual(c.room(self.owner, self.room)["app_instance"], new)
        self.assertEqual(c.delivery.register.await_args.args[-1], old)

    @unittest.skipUnless(
        os.environ.get("MIY_HOSTED_CONTAINER_TEST") == "1", "owned Docker fixture"
    )
    async def test_real_runner_relay_stop_and_receipt_isolation(self):
        # Synthetic CLI/lease, two temporary accounts, actual broker, container, UDS and TCP.
        lease = str(uuid.uuid4())
        tools = private(self.root / "tools")
        for folder in ("rust", "node", "pnpm-package"):
            (tools / folder).mkdir()
        shutil.copy(Path(__file__).with_name("preview_bridge.py"), tools)
        binary = tools / "miy"
        binary.write_text("""#!/usr/bin/python3
import json, os, pathlib, socket, sys
lease=%r
if sys.argv[-2:]==['app','dev-stop']:
    pathlib.Path('/tmp/test-stop').write_text('stop')
    raise SystemExit
s=socket.socket()
s.bind(('127.0.0.1',19102)); s.listen(); s.settimeout(.2)
pathlib.Path('dist/image.json').write_text('isolated')
print(json.dumps({'hostedSessionId':lease,'url':'https://preview-'+lease.replace('-','')+'.example.test/',
                  'database':'server-dev'}),flush=True)
while not pathlib.Path('/tmp/test-stop').exists():
    try: conn,_=s.accept()
    except TimeoutError: continue
    with conn:
        data=b''
        while b'\\r\\n\\r\\n' not in data: data+=conn.recv(1000)
        conn.sendall(b'HTTP/1.1 200 OK\\r\\nContent-Length: 8\\r\\nConnection: close\\r\\n\\r\\nroom-app')
""" % lease)
        binary.chmod(0o755)
        c = self.c
        dist = private(self.project / "dist")
        receipt = dist / "image.json"
        receipt.write_text("server-receipt")
        c.delivery.published_cli = lambda _: binary
        c.delivery.project_context = AsyncMock(
            side_effect=[
                {
                    "target": {"appInstanceId": self.instance},
                    "actions": {"dev_session": True},
                    "preview": {"status": "available"},
                },
                {
                    "target": {"appInstanceId": self.instance},
                    "preview": {
                        "status": "owned",
                        "state": "ready",
                        "sessionId": lease,
                    },
                },
            ]
        )
        await c.previews.start(self.owner, self.room, "synthetic-browser")
        try:
            for _ in range(160):
                status = c.previews.status(self.room)
                if status["status"] != "starting":
                    break
                await asyncio.sleep(0.1)
            self.assertEqual(status["status"], "ready", status)
            await c.previews.start(self.owner, self.room, "synthetic-browser")
            opened = await c.dispatch(self.owner, "previewOpen", {"room": self.room})
            self.assertEqual(opened["lease"], lease)
            endpoint = self.root / "previews" / (uuid.UUID(lease).hex + ".sock")
            reader, writer = await asyncio.open_unix_connection(endpoint)
            writer.write(
                b"GET /a/demo HTTP/1.1\r\nHost: preview.test\r\nConnection: close\r\n\r\n"
            )
            await writer.drain()
            data = await asyncio.wait_for(reader.read(), 10)
            writer.close()
            await writer.wait_closed()
            self.assertTrue(data.endswith(b"room-app"))
            self.assertEqual(receipt.read_text(), "server-receipt")
        finally:
            await c.previews.stop(self.room)
        self.assertEqual(c.previews.status(self.room)["status"], "stopped")
        self.assertFalse(endpoint.exists())
