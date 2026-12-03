"""Hosted room regressions. MIY_HOSTED_CONTAINER_TEST=1 also runs an isolated Docker relay."""

import asyncio
import json
import os
import shutil
import tempfile
import unittest
import uuid
from datetime import datetime, timedelta, timezone
from pathlib import Path
from unittest.mock import AsyncMock, patch

from delivery import RetiredApp
from native import Failure
from runtime import Console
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
        (self.project / "miy.bundle.json").write_text('{"bundleVersion":"test"}')

    async def test_grant_issues_mode_specific_dev_actions_for_bound_instance(self):
        delivery = self.c.delivery
        delivery.verify = AsyncMock()
        for planning, expected in (
            (True, ["read"]),
            (False, ["read", "build", "dev_session", "deploy"]),
        ):
            grant = str(uuid.uuid4())

            async def issue(owner, *args):
                self.assertEqual(owner, self.owner)
                self.assertEqual(args[args.index("--app-instance") + 1], self.instance)
                self.assertEqual(args[args.index("--environment") + 1], "dev")
                actions = [args[i + 1] for i, arg in enumerate(args) if arg == "--action"]
                self.assertCountEqual(actions, expected)
                Path(args[args.index("--credential-file") + 1]).write_bytes(b"fixture")
                return {"delegation": {
                    "id": grant, "appId": self.internal, "appInstanceId": self.instance,
                    "environment": "dev", "actions": actions,
                }}

            delivery.operator = AsyncMock(side_effect=issue)
            with (
                self.subTest(planning=planning),
                patch("delivery.cli", new_callable=AsyncMock, return_value={"name": "default"}) as worker_cli,
            ):
                issued = await delivery.grant(
                    self.owner, self.room, self.internal, planning=planning, instance=self.instance
                )
                self.assertEqual(issued, grant)
                selector = "MIY_CONTEXT=codex-grant-" + grant
                self.assertEqual(any(selector in call.args[0] for call in worker_cli.await_args_list), not planning)
                self.assertEqual(selector in delivery.linux.worker(self.room), not planning)
                self.assertNotIn(selector, delivery.linux.worker(self.room, planning=True))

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
            await c.execution_grant(self.owner, self.room)
            self.assertEqual(c.delivery.grant.await_count, int(bool(mutation)))
        for action in ("previewStart", "previewOpen", "previewStop"):
            with self.assertRaises(Failure):
                await c.dispatch(self.other, action, {"room": self.room})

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
