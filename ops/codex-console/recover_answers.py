"""Import answered questions from console sessions predating answer history."""

import argparse
import json
import sqlite3
from pathlib import Path

from runtime import epoch_ms, question_replies


def recover(db, state, before):
    inserted = 0
    for path in (state / "accounts").glob("*/.codex/sessions/*/*/*/rollout-*.jsonl"):
        owner = path.relative_to(state / "accounts").parts[0]
        with path.open("rb") as stream:
            first = json.loads(next(stream, b"{}"))
            if first.get("type") != "session_meta":
                continue
            thread = first["payload"].get("id")
            if not thread or not path.name.endswith(f"-{thread}.jsonl"):
                continue
            rooms = db.execute(
                """SELECT id FROM room WHERE owner=? AND
                   (thread=? OR EXISTS(SELECT 1 FROM event WHERE event.room=room.id AND event.thread=?))""",
                (owner, thread, thread),
            ).fetchall()
            if len(rooms) != 1:
                continue
            room = rooms[0][0]
            turns = {r[0] for r in db.execute(
                "SELECT DISTINCT turn FROM event WHERE room=? AND thread=? UNION SELECT turn FROM room WHERE id=? AND thread=?",
                (room, thread, room, thread),
            )}
            calls = {}
            turn = None
            for line in stream:
                if not line.endswith(b"\n"):
                    break
                entry = json.loads(line)
                payload = entry.get("payload", {})
                if entry.get("type") == "turn_context":
                    turn = payload.get("turn_id")
                if entry.get("type") != "response_item" or not turn or turn not in turns:
                    continue
                kind, call = payload.get("type"), payload.get("call_id")
                if not call:
                    continue
                if kind == "function_call" and payload.get("name") == "request_user_input":
                    try:
                        calls[turn, call] = json.loads(payload["arguments"])["questions"]
                    except (ValueError, KeyError, TypeError):
                        continue
                if kind != "function_call_output" or not (questions := calls.pop((turn, call), None)):
                    continue
                at = epoch_ms(entry.get("timestamp"))
                if at is None or at >= before:
                    continue
                try:
                    answers = json.loads(payload["output"])["answers"]
                    if not all(answers[q["id"]]["answers"] for q in questions):
                        continue
                    replies = question_replies(questions, answers)
                except (ValueError, KeyError, TypeError):
                    continue  # Interrupted requests can have a plain-text tool result.
                cursor = db.execute(
                    "INSERT OR IGNORE INTO event(room,kind,body,native_id,thread,turn,at) VALUES(?,'questionAnswer',?,?,?,?,?)",
                    (room, json.dumps({"replies": replies}, ensure_ascii=False), f"question-answer:{thread}:{call}", thread, turn, at),
                )
                inserted += cursor.rowcount
    return inserted


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--state", required=True, type=Path)
    parser.add_argument("--before", required=True, type=int, help="First millisecond with live answer recording")
    args = parser.parse_args()
    with sqlite3.connect((args.state.resolve() / "console.db").as_uri() + "?mode=rw", uri=True) as db:
        print("Recovered question groups:", recover(db, args.state, args.before))
