"""Run the installed controller on disposable workspaces. Requires the runtime OS identity."""

import asyncio
import json
import os
import tempfile
import uuid
from pathlib import Path

from runtime import Console
from sandbox import capture


async def main():
    os.umask(0o077)
    cfg = json.loads(Path("/etc/miy-codex/config.json").read_bytes())
    owner = cfg["local_owner"]
    with tempfile.TemporaryDirectory(prefix="miy-codex-check-") as tmp:
        cfg["data"] = tmp
        other = str(uuid.uuid4())
        allow = Path(tmp) / "allow.json"
        allow.write_text(json.dumps([owner, other]))
        cfg["allowlist"] = str(allow)
        app = Console(cfg)
        rid, other_room = (str(uuid.uuid4()) for _ in range(2))
        for room, who in ((rid, owner), (other_room, other)):
            app.db.execute(
                "INSERT INTO room(id,owner,app,name,status) VALUES(?,?,'console-proof','Proof','configured')",
                (room, who),
            )
        try:
            status, _ = await capture(
                app.linux.worker(rid)
                + [
                    "/tools/miy",
                    "--no-input",
                    "app",
                    "init",
                    ".",
                    "--id",
                    "console-proof",
                    "--name",
                    "Proof",
                    "--url",
                    cfg["portal"],
                ]
            )
            assert status == 0, "app init"
            account = await app.dispatch(owner, "codexStatus", {"room": rid})
            assert (
                account["connected"]
                and account["email"].casefold() == cfg["owner_email"].casefold()
            ), "owner account"
            rpc = await app.session(owner, rid)
            tid = await app.thread(owner, app.room(owner, rid), rpc)
            reply = await rpc.call(
                "mcpServer/tool/call",
                {
                    "threadId": tid,
                    "server": "miy_app",
                    "tool": "get_cli_help",
                    "arguments": {"topic": "harness"},
                },
            )
            assert not reply.get("isError") and reply.get("content"), "native MCP"
            app.status(rid, "idle")
            await app.dispatch(
                owner,
                "send",
                {
                    "room": rid,
                    "nonce": str(uuid.uuid4()),
                    "expectedThread": tid,
                    "expectedTurn": None,
                    "text": "Use your shell to create console-smoke.txt containing the single line MIY_CONSOLE_OK in the workspace. Also copy that file to /mnt/data/console-smoke.txt. Read the file and reply with that line and a Markdown link to the downloadable copy. Do not deploy.",
                },
            )
            streamed = set()
            async with asyncio.timeout(120):
                while app.room(owner, rid)["status"] in (
                    "starting",
                    "running",
                    "waiting",
                ):
                    live = app.live_view(rid, None, None) or {}
                    streamed |= {i["kind"] for i in live.get("items", [])}
                    await asyncio.sleep(0.2)
            assert streamed, "streamed in-progress items"
            assert (
                Path(tmp) / "rooms" / rid / "project" / "console-smoke.txt"
            ).read_text().strip() == "MIY_CONSOLE_OK", "file edit"
            history = await app.dispatch(owner, "events", {"room": rid})
            assert any(
                e["kind"] == "assistant" and "MIY_CONSOLE_OK" in e["body"]["text"]
                for e in history["events"]
            ), "reply"
            files = [
                attachment
                for e in history["events"]
                for attachment in e["body"].get("files", [])
            ]
            result_file = next(f for f in files if f["name"] == "console-smoke.txt")
            with app.files(rid).open(result_file["path"]) as (stream, _):
                assert stream.read().strip() == b"MIY_CONSOLE_OK", (
                    "native artifact bytes"
                )
            print("PASS native model produced downloadable workspace result")
            kinds = {e["kind"] for e in history["events"]}
            assert {"command", "turn"} <= kinds, "structured command and turn events"
            print("streamed kinds:", sorted(streamed), "stored kinds:", sorted(kinds))
            await app.close(rid)
            rpc = await app.session(owner, rid)
            assert await app.thread(owner, app.room(owner, rid), rpc) == tid, (
                "cold resume"
            )
            recovered = await app.dispatch(owner, "events", {"room": rid})
            assert len(recovered["events"]) == len(history["events"]), (
                "deduplicated history"
            )
            await app.dispatch(
                owner,
                "send",
                {
                    "room": rid,
                    "nonce": str(uuid.uuid4()),
                    "expectedThread": tid,
                    "expectedTurn": None,
                    "text": "Read the console-smoke.txt you wrote in our previous turn and reply only with its contents.",
                },
            )
            async with asyncio.timeout(120):
                while app.room(owner, rid)["status"] in (
                    "starting",
                    "running",
                    "waiting",
                ):
                    await asyncio.sleep(1)
            continuation = await app.dispatch(
                owner, "events", {"room": rid, "after": recovered["events"][-1]["id"]}
            )
            assert any(
                e["kind"] == "assistant" and "MIY_CONSOLE_OK" in e["body"]["text"]
                for e in continuation["events"]
            ), "continuation"
            code, _ = await capture(
                app.linux.worker(other_room)
                + [
                    "sh",
                    "-c",
                    "test ! -e /work/app/console-smoke.txt && test ! -e /home/work/.codex/auth.json && test ! -S /var/run/docker.sock",
                ]
            )
            assert code == 0, "isolated executor mount"
            print(
                "PASS server account, project MCP, real shell edit, reply, cold resume and history"
            )
            info = await app.dispatch(other, "home", {})
            assert [r["id"] for r in info["rooms"]] == [other_room] and info[
                "localEmail"
            ] is None, "room isolation"
            personal = await app.dispatch(other, "codexStatus", {"room": other_room})
            assert not personal["connected"], "no inherited credential"
            print("PASS second user workspace and subscription isolation")
        finally:
            for room in list(app.live):
                await app.close(room)
            app.db.close()


if __name__ == "__main__":
    asyncio.run(main())
