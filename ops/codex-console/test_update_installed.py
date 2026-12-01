"""Test the existing-installation updater against isolated local paths and SQLite databases."""

import contextlib
import json
import os
import sqlite3
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import update_installed as deployment


class WebUpdate(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.stage = root / "candidate"
        self.backup = root / "rollback"
        self.payload = self.stage / "payload"
        self.payload.mkdir(parents=True)
        replacements = {
            "SERVICE": root / "service",
            "SITE": root / "web",
            "TOOLS": root / "tools",
            "ARCHIVES": root / "archives",
            "NGINX": root / "nginx.conf",
            "CONFIG": root / "config.json",
            "PERSONAL_CLIENT": root / "my-cli",
            "DBS": (root / "state/console.db", root / "state/browser.db"),
        }
        self.addCleanup(patch.stopall)
        patch.multiple(deployment, **replacements).start()
        self.command = patch.object(deployment, "command").start()
        self.probe = patch.object(
            deployment, "health", return_value={"web": 200}
        ).start()
        for folder in (
            deployment.SERVICE,
            deployment.SITE,
            deployment.TOOLS,
            deployment.ARCHIVES,
            root / "state",
        ):
            folder.mkdir()
        deployment.CONFIG.write_text("existing configuration")
        deployment.CONFIG.with_name("allow.json").write_text("existing allowlist")
        deployment.PERSONAL_CLIENT.write_text(
            "my personal CLI stays at its current version"
        )
        for path, sql in zip(
            deployment.DBS,
            [
                "CREATE TABLE room(id,user,status); INSERT INTO room VALUES(1,'synthetic','idle');",
                "CREATE TABLE sessions(token,expires); INSERT INTO sessions VALUES('synthetic',1);",
            ],
            strict=True,
        ):
            with contextlib.closing(sqlite3.connect(path)) as db:
                db.executescript(sql)
        keys = [
            "gateway",
            "client",
            "package",
            "preview_bridge.py",
            "nginx.conf",
            "index.html",
            "artifact-preview.html",
            "assets/pdf-v2/subdir/font",
            "assets/index-new.js",
            *deployment.PYTHON,
        ]
        for key in keys:
            src = self.payload / key
            src.parent.mkdir(parents=True, exist_ok=True)
            src.write_text("new " + key)
        files = {k: deployment.digest(self.payload / k) for k in keys}
        self.meta = {
            "files": files,
            "cli": "0.26.0",
            "bundle": "0.17.2",
            "packageHash": files["package"],
        }
        deployment.write_json(self.stage / "web-release.json", self.meta)
        self.paths = deployment.targets(self.meta)
        for key in (
            "gateway",
            "client",
            "runtime.py",
            "delivery.py",
            "nginx.conf",
            "index.html",
            "artifact-preview.html",
        ):
            self.paths[key].write_text("old " + key)
        (deployment.ARCHIVES / "index.json").write_text(
            '{"0.17.1":{"version":[0,25,0]}}'
        )
        self.private = deployment.protected()

    def test_rollback_keeps_new_conversation_and_prior_cli_catalog(self):
        # Simulate the root updater's private umask also when tests run as a normal account.
        previous = os.umask(0o077)
        try:
            deployment.install(self.stage, self.backup, self.meta)
        finally:
            os.umask(previous)
        self.assertEqual(deployment.protected(), self.private)
        self.assertEqual(self.paths["client"].read_text(), "new client")
        self.assertTrue(
            (self.paths["assets/pdf-v2/subdir/font"].parent.stat().st_mode & 0o005)
            == 0o005
        )
        self.assertIn(
            "0.17.1", json.loads((deployment.ARCHIVES / "index.json").read_bytes())
        )
        with contextlib.closing(sqlite3.connect(deployment.DBS[0])) as db:
            db.execute("INSERT INTO room VALUES(2,'synthetic','idle')")
            db.commit()
        deployment.verify_restore(self.backup, self.meta)
        deployment.restore(self.backup, self.meta)
        self.assertEqual(self.paths["client"].read_text(), "old client")
        self.assertFalse(self.paths["hosted.py"].exists())
        self.assertEqual(
            set(json.loads((deployment.ARCHIVES / "index.json").read_bytes())),
            {"0.17.1"},
        )
        self.assertEqual(deployment.protected(), self.private)
        with contextlib.closing(sqlite3.connect(deployment.DBS[0])) as db:
            self.assertEqual(db.execute("SELECT count(*) FROM room").fetchone(), (2,))

    def test_busy_room_is_preserved_before_any_service_change(self):
        with contextlib.closing(sqlite3.connect(deployment.DBS[0])) as db:
            db.execute("UPDATE room SET status='running'")
            db.commit()
        with self.assertRaisesRegex(ValueError, "turn or preview"):
            deployment.install(self.stage, self.backup, self.meta)
        self.command.assert_not_called()
        self.assertFalse(self.backup.exists())

    def test_failed_nginx_check_restores_previous_release_and_starts_services(self):
        failed = False

        def run(args):
            nonlocal failed
            if args == ["nginx", "-t"] and not failed:
                failed = True
                raise RuntimeError("invalid candidate nginx config")

        self.command.side_effect = run
        with self.assertRaisesRegex(RuntimeError, "invalid candidate nginx config"):
            deployment.install(self.stage, self.backup, self.meta)
        self.assertEqual(self.paths["gateway"].read_text(), "old gateway")
        self.assertEqual(self.paths["client"].read_text(), "old client")
        self.assertEqual(self.paths["nginx.conf"].read_text(), "old nginx.conf")
        self.assertFalse(self.paths["hosted.py"].exists())
        self.assertTrue((self.backup / "applied-release.json").is_file())
        self.assertEqual(self.private, deployment.protected())
        self.command.assert_any_call(
            ["systemctl", "start", deployment.RUNTIME, deployment.WEB]
        )
        self.command.assert_called_with(["systemctl", "reload", "nginx"])
