"""Exercise native questions, versioned plans, selected inputs and execution in a disposable room."""

import argparse
import asyncio
import json
import os
import tempfile
import time
import uuid
from pathlib import Path

from delivery import cli
from runtime import BUSY, Console
from sandbox import capture


async def check(read_app):
    cfg = json.loads(Path("/etc/miy-codex/config.json").read_bytes())
    owner, room, key = cfg["local_owner"], str(uuid.uuid4()), str(uuid.uuid4())
    with tempfile.TemporaryDirectory(prefix="miy-planning-") as temp:
        c = Console({**cfg, "data": temp})
        project = Path(temp) / "rooms" / room / "project"
        app_id = read_app or "plan-check"
        c.db.execute(
            "INSERT INTO room(id,owner,app,name,status) VALUES(?,?,?,'Plan check','idle')",
            (room, owner, app_id),
        )
        grant = None
        try:
            status, _ = await capture(
                c.linux.worker(room)
                + [
                    "/tools/miy",
                    "--no-input",
                    "app",
                    "init",
                    ".",
                    "--id",
                    app_id,
                    "--name",
                    "Plan check",
                    "--url",
                    cfg["portal"],
                ]
            )
            assert status == 0
            if read_app:
                c.delivery.folder = (
                    lambda subject: Path(cfg["data"]) / "operators" / subject
                )
                grant = await c.delivery.grant(owner, room, read_app, planning=True)
                me = await cli(
                    c.linux.worker(room, planning=True)
                    + ["/tools/miy", "--output", "json", "--no-input", "auth", "status"]
                )
                assert me["authenticated"] and me["userId"] == owner
                c.db.execute(
                    "UPDATE room SET plan_grant_until=? WHERE id=?",
                    (int(time.time()) + 3600, room),
                )
                rpc = await c.session(owner, room, planning=True)
                tid = await c.thread(owner, c.room(owner, room), rpc)
                result = await rpc.call(
                    "mcpServer/tool/call",
                    {
                        "threadId": tid,
                        "server": "miy_app",
                        "tool": "get_contract",
                        "arguments": {},
                    },
                )
                assert result.get("content") and not result.get("isError")
                print("PASS authenticated read-only CLI and native MCP", flush=True)
            rpc = await c.session(owner, room)
            await c.thread(owner, c.room(owner, room), rpc)
            source = b"MIY_REFERENCE_487\n"
            stream = asyncio.StreamReader()
            stream.feed_data(source + b"!")
            stream.feed_eof()
            await c.planning.upload(
                room, key, "재고.txt", len(source), stream, lambda: None
            )
            status, _ = await capture(
                c.linux.worker(room, planning=True)
                + [
                    "sh",
                    "-c",
                    "! touch /work/app/readonly-probe && ! touch /mnt/data/probe && ! touch /home/work/.config/miy/probe",
                ]
            )
            assert status == 0 and not (project / "readonly-probe").exists()
            print("PASS read-only planning mounts", flush=True)

            async def send(text, mode, **extra):
                row = c.room(owner, room)
                await c.dispatch(
                    owner,
                    "send",
                    {
                        "room": room,
                        "expectedThread": row["thread"],
                        "expectedTurn": None,
                        "mode": mode,
                        "text": text,
                        "nonce": str(uuid.uuid4()),
                        **extra,
                    },
                )
                asked = False
                async with asyncio.timeout(210):
                    while c.room(owner, room)["status"] in BUSY:
                        for q in list(c.questions.get(room, {}).values()):
                            row = c.room(owner, room)
                            answers = {
                                p["id"]: (p.get("options") or [{"label": "blue"}])[0][
                                    "label"
                                ]
                                for p in q["questions"]
                            }
                            await c.dispatch(
                                owner,
                                "answerQuestion",
                                {
                                    "room": room,
                                    "expectedThread": row["thread"],
                                    "expectedTurn": row["turn"],
                                    "key": q["key"],
                                    "answers": answers,
                                },
                            )
                            history = await c.events(owner, room, {"thread": row["thread"]})
                            recorded = [e for e in history["events"] if e["kind"] == "questionAnswer" and e["turn"] == row["turn"]]
                            assert recorded[-1]["body"]["replies"] == [
                                {"question": p["question"], "answer": None if p.get("isSecret") else answers[p["id"]]}
                                for p in q["questions"]
                            ]
                            asked = True
                        await asyncio.sleep(0.25)
                assert c.room(owner, room)["status"] == "idle", (
                    "native turn did not complete"
                )
                return asked

            asked = await send(
                "Read the selected reference file. Use request_user_input to ask me one multiple-choice question about the language of the completion message only; then give a final plan whose only file change is to copy the attached original byte-for-byte to first.txt. Preserve the exact bytes including the trailing newline. Do not edit yet.",
                "plan",
                attachmentIds=[key],
            )
            tid = c.room(owner, room)["thread"]
            first = c.planning.revisions(room, tid)
            assert first and asked, "expected a native plan and question"
            feed = await c.events(owner, room, {"thread": tid})
            assert any(e["kind"] == "plan" and e["native_id"] == first[0]["item"] for e in feed["events"])
            v1 = c.planning.revision(room, tid, first[0]["id"])
            assert v1["refs"] == [key] and not (project / "first.txt").exists()
            await send(
                "Revise the proposed plan: use second.txt instead of first.txt. Return a complete final proposed plan.",
                "plan",
                planRevisionId=v1["id"],
            )
            assert len(c.planning.revisions(room, tid)) >= 2
            await c.close(room)
            await send("", "execute", planRevisionId=v1["id"])
            assert (project / "first.txt").read_bytes() == source, (
                "selected original content"
            )
            assert not (project / "second.txt").exists(), "selected v1 file name"
            print(
                "PASS native question/answer, plan v1/v2, reference retention, cold resume and selected version implementation",
                flush=True,
            )
        finally:
            await c.close(room)
            if grant:
                await c.delivery.operator(
                    owner, "--yes", "auth", "delegations", "revoke", grant
                )
            c.db.close()


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--read-app",
        help="Verify and revoke an app-scoped read grant with the existing MIY operator",
    )
    asyncio.run(check(parser.parse_args().read_app))
