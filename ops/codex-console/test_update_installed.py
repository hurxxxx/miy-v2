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
            "DBS": (root / "state/console.db", root / "state/browser.db"),
        }
        self.profile = {
            "origin": "https://codex.example.test",
            "portal": "https://portal.example.test",
            "issuer": "https://account.example.test/identity/realms/miy",
            "local_owner": "1cf982fb-e502-49f3-b8f2-c434b1288d14",
            "owner_email": "admin@example.test",
            "dev_origin": "https://development.example.test",
            "preview_domain": "example.test",
            "tls_certificate": str(root / "cert.pem"),
            "tls_key": str(root / "privkey.pem"),
            "site_brand_file": str(root / "brand.json"),
            "personal_client": str(root / "my-cli"),
        }
        self.addCleanup(patch.stopall)
        patch.multiple(deployment, **replacements).start()
        self.mcp_check = patch.object(deployment, "check_candidate_mcp").start()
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
        deployment.write_json(deployment.CONFIG, self.profile)
        deployment.CONFIG.with_name("allow.json").write_text("existing allowlist")
        Path(self.profile["personal_client"]).write_text(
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
        (self.payload / "nginx.conf").write_text(deployment.render_nginx(self.profile))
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
        self.private = deployment.protected(self.profile)

    def test_rollback_reads_backup_from_before_readiness_module(self):
        del self.meta["files"]["readiness.py"]
        release = self.stage / "web-release.json"
        deployment.write_json(release, self.meta)
        with self.assertRaisesRegex(ValueError, "incomplete release"):
            deployment.manifest(self.stage)
        meta = deployment.metadata(release, rollback=True)
        paths = deployment.targets(meta, rollback=True)
        old = self.paths["client"]
        self.backup.mkdir()
        (self.backup / "client").write_bytes(old.read_bytes())
        deployment.write_json(self.backup / "applied-release.json", meta)
        deployment.write_json(self.backup / "rollback.json", {
            "release": deployment.digest(self.backup / "applied-release.json"),
            "saved": {"client": [deployment.digest(old), 0o700, os.getuid(), os.getgid()]},
        })
        old.write_bytes((self.payload / "client").read_bytes())
        deployment.verify_restore(self.backup, meta)
        deployment.restore(self.backup, meta)
        self.assertNotIn("readiness.py", paths)
        self.assertEqual(old.read_text(), "old client")

    def test_rollback_keeps_new_conversation_and_prior_cli_catalog(self):
        # Simulate the root updater's private umask also when tests run as a normal account.
        previous = os.umask(0o077)
        try:
            deployment.install(self.stage, self.backup, self.meta, self.profile)
        finally:
            os.umask(previous)
        self.assertEqual(deployment.protected(self.profile), self.private)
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
        self.assertEqual(deployment.protected(self.profile), self.private)
        with contextlib.closing(sqlite3.connect(deployment.DBS[0])) as db:
            self.assertEqual(db.execute("SELECT count(*) FROM room").fetchone(), (2,))

    def test_failed_candidate_mcp_check_precedes_service_changes(self):
        self.mcp_check.side_effect = ValueError("fixture MCP failed")
        with self.assertRaisesRegex(ValueError, "fixture MCP failed"):
            deployment.install(self.stage, self.backup, self.meta, self.profile)
        self.command.assert_not_called()
        self.assertFalse(self.backup.exists())

    def test_busy_room_is_preserved_before_any_service_change(self):
        with contextlib.closing(sqlite3.connect(deployment.DBS[0])) as db:
            db.execute("UPDATE room SET status='running'")
            db.commit()
        with self.assertRaisesRegex(ValueError, "turn or preview"):
            deployment.install(self.stage, self.backup, self.meta, self.profile)
        self.command.assert_not_called()
        self.assertFalse(self.backup.exists())

    def test_stage_for_other_site_is_rejected_before_any_service_change(self):
        wrong_site = {
            **self.profile,
            "origin": "https://codex.other.test",
            "preview_domain": "other.test",
        }
        with self.assertRaisesRegex(ValueError, "staged Nginx configuration"):
            deployment.install(self.stage, self.backup, self.meta, wrong_site)
        self.command.assert_not_called()
        self.assertFalse(self.backup.exists())

    def test_wrong_portal_is_rejected_before_any_service_change(self):
        wrong_site = {**self.profile, "portal": "https://portal.other.test"}
        with self.assertRaisesRegex(ValueError, "installed configuration"):
            deployment.install(self.stage, self.backup, self.meta, wrong_site)
        self.command.assert_not_called()

    def test_render_uses_site_origin_tls_and_isolated_brand_file(self):
        config = (self.payload / "nginx.conf").read_text()
        self.assertIn("server_name codex.example.test;", config)
        self.assertIn(r'~^preview-[0-9a-f]{32}\.example\.test$', config)
        self.assertIn(f"ssl_certificate {self.profile['tls_certificate']};", config)
        self.assertIn(f"alias {self.profile['site_brand_file']};", config)
        self.assertNotIn("miy.works", config)
        without_brand = deployment.render_nginx({**self.profile, "site_brand_file": None})
        self.assertIn("location = /site-brand.json { default_type application/json; return 200 'null'; }", without_brand)

    def test_failed_nginx_check_restores_previous_release_and_starts_services(self):
        failed = False

        def run(args):
            nonlocal failed
            if args == ["nginx", "-t"] and not failed:
                failed = True
                raise RuntimeError("invalid candidate nginx config")

        self.command.side_effect = run
        with self.assertRaisesRegex(RuntimeError, "invalid candidate nginx config"):
            deployment.install(self.stage, self.backup, self.meta, self.profile)
        self.assertEqual(self.paths["gateway"].read_text(), "old gateway")
        self.assertEqual(self.paths["client"].read_text(), "old client")
        self.assertEqual(self.paths["nginx.conf"].read_text(), "old nginx.conf")
        self.assertFalse(self.paths["hosted.py"].exists())
        self.assertTrue((self.backup / "applied-release.json").is_file())
        self.assertEqual(self.private, deployment.protected(self.profile))
        self.command.assert_any_call(
            ["systemctl", "start", deployment.RUNTIME, deployment.WEB]
        )
        self.command.assert_called_with(["systemctl", "reload", "nginx"])
