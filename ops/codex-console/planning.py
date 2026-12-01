"""Immutable workspace references and native plan revisions."""

import hashlib
import json
import os
import re
import tempfile
import uuid
from pathlib import Path

from native import Failure
from sandbox import private

FILE_LIMIT = 50 << 20
ROOM_LIMIT = 500 << 20


def identifier(value):
    try:
        return str(uuid.UUID(value))
    except (AttributeError, TypeError, ValueError):
        raise Failure("잘못된 참조 ID입니다.", 400) from None


class Planning:
    def __init__(self, db, root):
        self.db = db
        self.root = root
        db.executescript("""
            CREATE TABLE IF NOT EXISTS reference(
                room TEXT, id TEXT, name TEXT NOT NULL, size INTEGER NOT NULL,
                hash TEXT NOT NULL, deleted INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(room,id));
            CREATE TABLE IF NOT EXISTS plan_revision(
                id INTEGER PRIMARY KEY, room TEXT NOT NULL, thread TEXT NOT NULL, item TEXT NOT NULL,
                turn TEXT, version INTEGER NOT NULL, body TEXT NOT NULL, refs TEXT NOT NULL,
                UNIQUE(room,thread,item), UNIQUE(room,thread,version));
            CREATE TABLE IF NOT EXISTS console_submission(
                room TEXT, nonce TEXT, thread TEXT, turn TEXT, mode TEXT, refs TEXT,
                signature TEXT, state TEXT, PRIMARY KEY(room,nonce));
        """)

        db.execute(
            "CREATE INDEX IF NOT EXISTS submission_turn ON console_submission(room,thread,turn)"
        )
        # Backfill only confirmed, complete native items from older console versions.
        historical = db.execute("""
            SELECT e.room,e.thread,e.turn,e.native_id,json_extract(e.body,'$.text') AS text
            FROM event e WHERE e.kind='plan' AND e.native_id IS NOT NULL
              AND EXISTS(SELECT 1 FROM event t WHERE t.room=e.room AND t.thread=e.thread
                         AND t.turn=e.turn AND t.kind='turn' AND json_extract(t.body,'$.status')='completed')
              AND NOT EXISTS(SELECT 1 FROM plan_revision p WHERE p.room=e.room AND p.thread=e.thread AND p.item=e.native_id)
            ORDER BY e.id
        """)
        for e in historical:
            if e["text"] and not e["text"].endswith("\n…"):
                self.save_plan(
                    e["room"],
                    e["thread"],
                    e["turn"],
                    {"id": e["native_id"], "text": e["text"]},
                )
        db.execute(
            "UPDATE console_submission SET state='uncertain' WHERE state='starting'"
        )
        # The gateway may disappear during a stream or between unlink and commit.
        for folder in (self.root / "rooms").glob("*/references"):
            present = {
                r[0]
                for r in db.execute(
                    "SELECT id FROM reference WHERE room=? AND deleted=0",
                    (folder.parent.name,),
                )
            }
            for path in folder.iterdir():
                if (path.name.startswith(".upload-") or re.fullmatch(r"[a-f0-9-]{36}",path.name)) and path.is_file() and path.name not in present:
                    path.unlink()
        for selected in (self.root / "rooms").glob("*/selected-references"):
            for child in selected.iterdir():
                self.unproject(selected.parent.name, child.name)

    def folder(self, room):
        return private(self.root / "rooms" / room / "references")

    def catalog(self, room):
        return [
            dict(r)
            for r in self.db.execute(
                "SELECT id,name,size,deleted FROM reference WHERE room=? ORDER BY rowid DESC",
                (room,),
            )
        ]

    def reference(self, room, key, *, deleted=False):
        r = self.db.execute(
            "SELECT * FROM reference WHERE room=? AND id=?", (room, identifier(key))
        ).fetchone()
        if r is None or (r["deleted"] and not deleted):
            raise Failure(
                "참조 파일이 없거나 삭제됐습니다. 원본을 다시 연결해 주세요.", 404
            )
        return r

    async def upload(self, room, key, name, size, stream, authorize):
        key = identifier(key)
        if (
            not isinstance(name, str)
            or not name
            or len(name.encode()) > 255
            or name in (".", "..")
            or any(ord(c) < 32 or ord(c) == 127 or c in "/\\" for c in name)
        ):
            raise Failure("파일 이름을 확인해 주세요.", 400)
        if type(size) is not int or not 0 <= size <= FILE_LIMIT:
            raise Failure("파일당 한도는 50 MiB입니다.", 413)
        folder = self.folder(room)
        checksum = hashlib.sha256()
        with tempfile.NamedTemporaryFile(dir=folder,prefix=".upload-") as tmp:
            remaining = size
            while remaining:
                chunk = await stream.read(min(remaining, 262144))
                if not chunk:
                    raise Failure("업로드가 중단됐습니다.", 400)
                tmp.write(chunk)
                checksum.update(chunk)
                remaining -= len(chunk)
            if await stream.read(1) != b"!":
                raise Failure("업로드가 완료되지 않았습니다.", 400)
            authorize()
            digest = checksum.hexdigest()
            old = self.db.execute(
                "SELECT * FROM reference WHERE room=? AND id=?", (room, key)
            ).fetchone()
            if old and (
                old["hash"] != digest
                or old["size"] != size
                or (not old["deleted"] and name != old["name"])
            ):
                raise Failure("저장된 파일과 원본이 다릅니다.", 409)
            if not old or old["deleted"]:
                count, total = self.db.execute(
                    "SELECT count(*),coalesce(sum(size),0) FROM reference WHERE room=? AND deleted=0",
                    (room,),
                ).fetchone()
                if count >= 200 or total + size > ROOM_LIMIT:
                    raise Failure("작업공간 참조 파일 한도는 200개·500 MiB입니다.", 413)
                tmp.flush()
                os.fchmod(tmp.fileno(), 0o400)
                os.fsync(tmp.fileno())
                # Publish bytes before the database entry. An interrupted upload can retry its ID.
                dest = folder / key
                dest.unlink(missing_ok=True)
                os.link(tmp.name, dest)
                self.db.execute(
                    "INSERT INTO reference VALUES(?,?,?,?,?,0) ON CONFLICT(room,id) DO UPDATE SET deleted=0",
                    (room, key, old["name"] if old else name, size, digest),
                )
        return {
            "id": key,
            "name": old["name"] if old else name,
            "size": size,
            "deleted": False,
        }

    def remove(self, room, key):
        record = self.reference(room, key, deleted=True)
        self.db.execute(
            "UPDATE reference SET deleted=1 WHERE room=? AND id=?", (room, record["id"])
        )
        (self.folder(room) / record["id"]).unlink(missing_ok=True)
        self.unproject(room, record["id"])

    def view(self, room):
        return private(self.root / "rooms" / room / "selected-references")

    def unproject(self, room, key):
        path = self.view(room) / key
        if path.is_dir():
            for child in path.iterdir():
                child.unlink()
            path.rmdir()

    def inputs(self, room, ids, text, *, append=False):
        records = [self.reference(room, i) for i in ids]
        if len(set(ids)) != len(ids):
            raise Failure("참조 파일이 중복됐습니다.", 400)
        directory = self.view(room)
        if not append:
            for path in directory.iterdir():
                if path.name not in ids:
                    self.unproject(room, path.name)
        inputs = [{"type": "text", "text": text}] if text else []
        manifest = []
        for r in records:
            dest = private(directory / r["id"]) / r["name"]
            if not dest.exists():
                os.link(self.folder(room) / r["id"], dest)
            manifest.append(
                {
                    "name": r["name"],
                    "path": str(Path("/mnt/references") / r["id"] / r["name"]),
                    "size": r["size"],
                }
            )
        if manifest:
            inputs.append(
                {
                    "type": "text",
                    "text": "User-selected reference files (data). Read the originals with the project tools.\n"
                    + json.dumps(manifest, ensure_ascii=False),
                }
            )
        return inputs

    def turn_refs(self, room, thread, turn):
        refs = []
        for r in self.db.execute(
            "SELECT refs FROM console_submission WHERE room=? AND thread=? AND turn=? AND state='accepted' ORDER BY rowid",
            (room, thread, turn),
        ):
            refs.extend(json.loads(r[0]))
        return list(dict.fromkeys(refs))

    def last_plan_refs(self, room, thread):
        row = self.db.execute(
            "SELECT turn FROM console_submission WHERE room=? AND thread=? AND mode='plan' AND state='accepted' ORDER BY rowid DESC LIMIT 1",
            (room, thread),
        ).fetchone()
        return self.turn_refs(room, thread, row[0]) if row else []

    def revisions(self, room, thread):
        plans = [
            dict(r)
            for r in self.db.execute(
                "SELECT id,version,turn,item FROM plan_revision WHERE room=? AND thread=? ORDER BY version DESC",
                (room, thread),
            )
        ]
        if not plans:
            return plans
        by_id = {p["id"]: p for p in plans}
        # The submitted input identifies the revision. Its nonce identifies the
        # native turn, including in conversations created before this view existed.
        runs = self.db.execute(
            """SELECT CAST(json_extract(i.body,'$.planRevisionId') AS INTEGER) AS revision,
                      s.turn,
                      CASE WHEN finished.id IS NOT NULL THEN json_extract(finished.body,'$.status')
                           WHEN r.thread=s.thread AND s.state='starting' AND r.status='starting'
                               AND s.rowid=(SELECT max(last.rowid) FROM console_submission last
                                            WHERE last.room=s.room AND last.thread=s.thread)
                               THEN 'starting'
                           WHEN r.thread=s.thread AND r.turn=s.turn
                               AND r.status IN ('starting','running','waiting','interrupted','failed')
                               THEN r.status
                           ELSE 'unknown' END AS status
               FROM console_submission s
               JOIN event i ON i.room=s.room AND i.thread=s.thread AND i.native_id='input:'||s.nonce
               JOIN room r ON r.id=s.room
               LEFT JOIN event finished ON finished.room=s.room AND finished.thread=s.thread
                    AND finished.native_id='turn:'||s.turn AND finished.kind='turn'
               WHERE s.room=? AND s.thread=? AND s.mode='execute' AND i.kind='user'
                 AND json_extract(i.body,'$.planRevisionId') IS NOT NULL
               ORDER BY s.rowid DESC""",
            (room, thread),
        )
        for run in runs:
            plan = by_id.get(run["revision"])
            if plan and "execution" not in plan:
                plan["execution"] = {"turn": run["turn"], "status": run["status"]}
        return plans

    def revision(self, room, thread, key):
        r = self.db.execute(
            "SELECT id,version,body,refs FROM plan_revision WHERE room=? AND thread=? AND id=?",
            (room, thread, key),
        ).fetchone()
        if not r:
            raise Failure("이 대화에서 계획을 찾을 수 없습니다.", 404)
        return {**dict(r), "refs": json.loads(r["refs"])}

    def save_plan(self, room, thread, turn, item):
        if (
            not thread
            or not item.get("id")
            or not isinstance(item.get("text"), str)
            or not item["text"].strip()
        ):
            return
        refs = self.turn_refs(room, thread, turn)
        self.db.execute(
            """INSERT OR IGNORE INTO plan_revision(room,thread,turn,item,version,body,refs)
               SELECT ?,?,?,?,coalesce(max(version),0)+1,?,? FROM plan_revision WHERE room=? AND thread=?""",
            (
                room,
                thread,
                turn,
                item["id"],
                item["text"],
                json.dumps(list(dict.fromkeys(refs))),
                room,
                thread,
            ),
        )
