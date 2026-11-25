import fcntl
import hashlib
import json
import os
import runpy
import subprocess
import tempfile
import unittest
import uuid
from contextlib import ExitStack
from pathlib import Path

HERE = Path(__file__).resolve().parent
rotate_online = runpy.run_path(str(HERE / "miy-prod-backup-retention"))["rotate_online"]
rotate_full = rotate_online.__globals__["rotate_full"]
scratch = runpy.run_path(str(HERE / "miy-prod-project-cache"))["scratch"]


class RetentionTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        rotate_online.__globals__["ROOT"] = self.root
        (self.root / "online").mkdir()

    def online(self, day, kind):
        p = self.root / "online" / f"202611{day:02d}T000000Z"
        p.mkdir()
        (p / "core-verify.json").write_text('{"status":"PASS","mismatchedTables":[]}')
        (p / "miy_identity.dump").write_bytes(b"identity")
        if kind:
            (p / ".retention-class").write_text(kind)
        (p / "SHA256SUMS").write_text("".join(
            f"{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.name}\n" for f in p.iterdir()))
        return p

    def test_online_retains_both_classes_and_survives_bad_new_backup(self):
        legacy = self.online(1, None)
        change = self.online(2, "legacy-change")
        pinned = self.online(3, "daily")
        (pinned / ".keep").touch()
        old = self.online(4, "daily")
        new = self.online(5, "daily")
        (new / "miy_identity.dump").write_bytes(b"damaged")
        with self.assertRaises(subprocess.CalledProcessError):
            rotate_online(False)
        self.assertTrue(old.exists())
        (new / "miy_identity.dump").write_bytes(b"identity")
        self.assertEqual(rotate_online(False), 1)
        self.assertTrue(legacy.exists())
        self.assertEqual(rotate_online(True), 1)
        self.assertTrue(all(p.exists() for p in (pinned, new, change)))
        self.assertFalse(old.exists() or legacy.exists())

    def test_full_rotation_requires_restore_results(self):
        old, new = (self.root / f"prod-202611{d}T000000Z" for d in (10, 11))
        for p in (old, new):
            p.mkdir()
            (p / "SHA256SUMS").touch()
            for name in ("core-counts.txt", "identity-count.txt"):
                (p / name).write_bytes(b"2")
                (p / ("restored-" + name)).write_bytes(b"2")
            (p / "restored-databases.txt").write_bytes(b"miy_core")
        self.assertEqual(rotate_full(old), 0)
        (new / "restored-core-counts.txt").write_bytes(b"1")
        with self.assertRaises(RuntimeError):
            rotate_full(new)
        self.assertTrue(old.exists())
        (new / "restored-core-counts.txt").write_bytes(b"2")
        self.assertEqual(rotate_full(new), 1)
        self.assertTrue(new.exists())

    def test_setup_keeps_active_recovery_and_originals(self):
        app = self.root / "app"
        meta = app / ".miy"
        tx = meta / "file-transactions" / str(uuid.uuid4())
        stage, backup = tx / "stage", tx / "backup"
        stage.mkdir(parents=True)
        backup.mkdir()
        manifest = backup / "manifest.json"
        manifest.write_text(json.dumps(dict(version=1, id=tx.name, phase="committed",
            root_hash=hashlib.sha256(os.fsencode(app)).hexdigest(), entries=[])))
        lock = meta / "cli-setup.lock"
        lock.touch()
        with lock.open() as held, ExitStack() as locks:
            fcntl.flock(held, fcntl.LOCK_EX)
            self.assertEqual(scratch(app, locks, {}), 0)
        journal = meta / "file-transaction.json"
        journal.touch()
        with ExitStack() as locks:
            self.assertEqual(scratch(app, locks, {}), 0)
        journal.unlink()
        with ExitStack() as locks:
            self.assertEqual(scratch(app, locks, {}), 1)
        self.assertTrue(manifest.exists())
        self.assertFalse(stage.exists())


if __name__ == "__main__":
    unittest.main()
