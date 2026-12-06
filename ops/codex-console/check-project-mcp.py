"""Native App Server, project CLI and rotating fixture grants. Run as the console runtime UID."""

import asyncio
import json
import os
import subprocess
import sys
import tempfile
import time
import uuid
from contextlib import asynccontextmanager
from unittest.mock import AsyncMock
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

from delivery import Delivery, cli
from native import Failure, Rpc
from readiness import classify
from runtime import Console, check_mcp_tool, check_workspace_actions
from sandbox import IMAGE, Linux, mount, private


def token(prefix):
    return prefix + uuid.uuid4().hex


def serve(folder):
    fixture = json.loads((folder / "fixture.json").read_text())
    grants = fixture["grants"]

    class Portal(BaseHTTPRequestHandler):
        def reply(self, status, value):
            self.send_response(status)
            self.end_headers()
            self.wfile.write(json.dumps(value).encode())

        def do_GET(self):
            bearer = self.headers.get("Authorization", "").removeprefix("Bearer ")
            for name, grant in grants.items():
                if bearer == grant["accessToken"]:
                    break
            else:
                return self.reply(401, {"error": {"code": "unauthorized"}})
            if (folder / ("revoked-" + name)).exists():
                return self.reply(403, {"error": {"code": "delegation_expired_or_revoked"}})
            scope = fixture["scopes"][name]
            target = fixture["targets"][scope["appKey"]]
            if self.path == "/api/v1/me":
                return self.reply(200, {"id": fixture["owner"], "delegation": scope})
            if self.path == "/api/v1/contracts":
                return self.reply(200, {"bundleVersion": "fixture"})
            if self.path in (f"/api/v1/app-keys/{target['appKey']}/development-context",
                             f"/api/v1/app-instances/{target['appInstanceId']}/development-context"):
                return self.reply(200, {"target": target, "actions": {a: a in scope["actions"]
                                       for a in ("read", "build", "dev_session", "deploy")}})
            self.reply(404, {})

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            grant = grants["plan"]
            if self.path != "/auth/cli/token" or body.get("refreshToken") != grant["refreshToken"]:
                return self.reply(401, {})
            grant.update(accessToken=token("miy_access_"), refreshToken=token("miy_refresh_"))
            self.reply(200, {**grant, "status": "approved", "userId": fixture["owner"],
                             "tokenType": "Bearer", "expiresIn": 900, "refreshExpiresAt":
                             datetime.fromtimestamp(time.time() + 3600, timezone.utc).isoformat()})

    HTTPServer(("", 8000), Portal).serve_forever()


class FixtureLinux(Linux):
    def __init__(self, cfg, network, db):
        super().__init__(cfg, db)
        self.network = network
        self.bridges = set()

    async def bridge(self, *args):
        task = asyncio.current_task()
        self.bridges.add(task)
        try:
            await super().bridge(*args)
        finally:
            self.bridges.remove(task)

    def docker(self):
        argv = super().docker()
        argv[argv.index("--network") + 1] = self.network
        if candidate := os.getenv("MIY_MCP_TEST_CLIENT"):
            argv += mount(candidate, "/tools/miy")
        return argv

    def worker(self, *args, **kwargs):
        argv = super().worker(*args, **kwargs)
        if candidate := os.getenv("MIY_MCP_TEST_CLIENT"):
            binding = mount(self.tools / "miy", "/usr/local/bin/miy-platform")[1]
            argv[argv.index(binding)] = mount(candidate, "/usr/local/bin/miy-platform")[1]
        return argv


@asynccontextmanager
async def connection(linux, room, owner, planning):
    links = private(linux.root / "links" / room)
    private(linux.root / "accounts" / owner / ".codex")
    servers = await linux.links(room, links, planning)
    try:
        rpc = await Rpc.start(linux.controller(owner, links, context=linux.project_context(room, planning)),
                              lambda *_: None, lambda *_: None)
        try:
            reply = await rpc.call("thread/start", {"cwd": "/work/app",
                                   "environments": [{"environmentId": "project", "cwd": "/work/app"}]})
            yield rpc, reply["thread"]["id"]
        finally:
            await rpc.close()
    finally:
        for sock in servers:
            sock.close()
            await sock.wait_closed()


async def check(tmp, network):
    tools = Path(os.getenv("MIY_MCP_TEST_TOOLS", "/opt/miy-codex/tools")).resolve()
    owner, room, peer = (str(uuid.uuid4()) for _ in range(3))
    server = "miy-mcp-test-" + uuid.uuid4().hex
    origin = "http://" + server + ":8000"
    cfg = {"data": str(tmp), "portal": origin, "tools": tools, "toolchain": tools / "rust",
           "node": tools / "node", "pnpm": tools / "pnpm-package"}
    console = Console(cfg)
    linux = FixtureLinux(cfg, network, console.db)
    delivery = Delivery(linux, cfg)
    targets = {key: {"appKey": key, "appId": key, "appInstanceId": str(uuid.uuid4()), "environment": "dev"}
               for key in ("probe", "peer")}
    names = ("execute", "plan", "replacement", "repair", "peer")
    grants = {name: {"accessToken": token("miy_access_"), "refreshToken": token("miy_refresh_"),
                     "sessionId": str(uuid.uuid4())} for name in names}
    scopes = {name: {**targets["peer" if name == "peer" else "probe"], "id": str(uuid.uuid4()),
                     "actions": ["read"] if name == "plan" else ["read", "build", "dev_session", "deploy"],
                     "expiresAt": datetime.fromtimestamp(time.time()+3600, timezone.utc).isoformat()} for name in names}
    folder = private(tmp / "portal")
    (folder / "fixture.json").write_text(json.dumps({"owner": owner, "targets": targets, "grants": grants, "scopes": scopes}))
    subprocess.run(["docker", "run", "-d", "--rm", "--name", server, "--network", network,
                    "--cap-drop=ALL", "--read-only", "--user", f"{os.getuid()}:{os.getgid()}",
                    "-v", f"{folder}:/fixture:ro", "-v", f"{Path(__file__).resolve().parent}:/check:ro",
                    IMAGE, "python3", "-B", "/check/check-project-mcp.py", "serve"], check=True, stdout=subprocess.DEVNULL)
    try:
        # Only the upstream issue/revoke endpoints are simulated. Import, binding,
        # activation, profile selection, refresh and native MCP run normally.
        delivery.verify = AsyncMock()
        issuance = iter(("peer", "execute", "plan", "replacement", "repair"))
        async def operator(subject, *args):
            assert subject == owner
            if "revoke" in args:
                name = next(k for k, scope in scopes.items() if scope["id"] == args[-1])
                (folder / ("revoked-" + name)).touch()
                return {"revoked": True}
            name = next(issuance)
            scope = scopes[name]
            assert args[args.index("--app-instance") + 1] == scope["appInstanceId"]
            now = int(time.time())
            credential = {**grants[name], "schemaVersion": 1, "origin": origin, "userId": owner,
                          "expiresAt": now + (25 if name == "plan" else 900), "refreshExpiresAt": now + 3600,
                          "reauthRequired": False}
            Path(args[args.index("--credential-file") + 1]).write_text(json.dumps(
                {"schemaVersion": 1, "delegationId": scope["id"], "credential": credential}))
            return {"delegation": scope}
        delivery.operator = operator
        for rid, key in ((peer, "peer"), (room, "probe")):
            instance = targets[key]["appInstanceId"]
            console.db.execute("INSERT INTO room(id,owner,app,name,status,app_instance) VALUES(?,?,?,?,'configured',?)",
                               (rid, owner, key, key, instance))
            cmd = linux.worker(rid) + ["/tools/miy", "--output", "json", "--no-input"]
            await cli(cmd + ["context", "init", "--url", origin])
            await cli(cmd + ["app", "init", ".", "--id", key, "--name", key])
            await delivery.grant(owner, rid, key, instance=instance)
        async with connection(linux, peer, owner, False) as (peer_rpc, peer_thread):
            for mode in ("execute", "plan", "replacement", "plan", "revoked"):
                planning = mode == "plan"
                instance = targets["probe"]["appInstanceId"]
                if mode == "replacement" or (planning and not linux.active_grant(room, True)):
                    await delivery.grant(owner, room, "probe", instance=instance, planning=planning)
                if mode == "revoked":
                    (folder / "revoked-replacement").touch()
                async with connection(linux, room, owner, planning) as (rpc, tid):
                    if mode == "revoked":
                        try:
                            await check_mcp_tool(rpc, tid, "get_contract", {})
                        except Failure as error:
                            assert "delegation_expired_or_revoked" in str(error)
                        else:
                            raise AssertionError("revoked grant accepted")
                    else:
                        contract = await check_mcp_tool(rpc, tid, "get_contract", {})
                        assert contract["platformBundleVersion"] == "fixture"
                        check_workspace_actions(await check_mcp_tool(rpc, tid, "get_development_context", {}), instance, planning)
                    check_workspace_actions(await check_mcp_tool(peer_rpc, peer_thread, "get_development_context", {}),
                                            targets["peer"]["appInstanceId"], False)
                    print("PASS native project MCP", mode, "and concurrent peer", flush=True)
            # A project MCP server that cannot start blocks an ordinary turn. Its repair turn compares
            # the same delegated permissions through the platform CLI, which a revoked grant still fails.
            instance = targets["probe"]["appInstanceId"]
            await delivery.grant(owner, room, "probe", instance=instance)
            console.delivery = delivery
            row = console.room(owner, room)
            project = linux.root / "rooms" / room / "project"
            lock = project / "miy.bundle.json"
            original = lock.read_bytes()
            lock.write_text("{")
            try:
                delivery.project_cli(room)
            except Failure as error:
                diagnosis = console.diagnose(room, error, "component_sync")
                assert diagnosis["code"] == "project_bundle_invalid"
                console.conclude(room, "fixture", "error", diagnosis)
            else:
                raise AssertionError("invalid project lock accepted")
            async with connection(linux, room, owner, False) as (rpc, tid):
                broken = console.room(owner, room)
                try:
                    await console.verify_workspace(broken, rpc, tid, planning=False)
                except Failure:
                    pass
                else:
                    raise AssertionError("ordinary turn accepted invalid lock")
                await console.verify_workspace(broken, rpc, tid, planning=False, repair=True)
                assert getattr(rpc, "verified_workspace", None) is None
            lock.write_bytes(original)
            console.conclude(room, "restored", "success")
            print("PASS malformed project lock blocks ordinary use and its repair verifies the bound dev grant", flush=True)
            server_binary = project / ".miy-tools" / "miy"
            server_binary.unlink()
            server_binary.write_text("#!/bin/sh\nexit 1\n")
            server_binary.chmod(0o700)
            async with connection(linux, room, owner, False) as (rpc, tid):
                try:
                    await console.verify_workspace(row, rpc, tid, planning=False)
                except Failure as error:
                    fault = classify(error, "project_mcp")
                    assert fault[0] in ("project", "transient"), fault
                else:
                    raise AssertionError("broken project MCP accepted")
                await console.verify_workspace(row, rpc, tid, planning=False, repair=True)
                assert getattr(rpc, "verified_workspace", None) is None
                (folder / "revoked-repair").touch()
                try:
                    await console.verify_workspace(row, rpc, tid, planning=False, repair=True)
                except Failure as error:
                    assert classify(error, "project_mcp") == ("delegation", "delegation_expired_or_revoked"), str(error)
                else:
                    raise AssertionError("revoked grant accepted by the repair comparison")
            print("PASS broken project MCP is", fault[1], "and its repair compares permissions through the platform CLI", flush=True)
        await asyncio.gather(*linux.bridges)
    finally:
        console.db.close()
        subprocess.run(["docker", "rm", "-f", server], check=True, stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    if sys.argv[1:] == ["serve"]:
        serve(Path("/fixture"))
    else:
        os.umask(0o077)
        with tempfile.TemporaryDirectory(prefix="miy-project-mcp-") as directory:
            network = "miy-mcp-check-" + uuid.uuid4().hex
            subprocess.run(["docker", "network", "create", "--internal", network], check=True, stdout=subprocess.DEVNULL)
            try:
                asyncio.run(check(Path(directory), network))
            finally:
                # Docker can finish detaching an auto-removed runner after it exits.
                for attempt in range(20):
                    removed = subprocess.run(["docker", "network", "rm", network], capture_output=True)
                    if removed.returncode == 0:
                        break
                    if attempt == 19:
                        removed.check_returncode()
                    time.sleep(0.25)
