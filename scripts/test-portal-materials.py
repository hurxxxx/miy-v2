#!/usr/bin/env python3
"""Operator packaging checks run only on temporary, synthetic files."""
import hashlib
import json
from pathlib import Path
import runpy
from tempfile import TemporaryDirectory
import unittest

build = runpy.run_path(str(Path(__file__).with_name("prepare-portal-materials.py")))["build"]


class MaterialsTest(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.source = self.home / "input"
        self.source.mkdir()
        self.output = self.home / "result"
        self.selection = self.source / "selection.json"
        self.cover = b"\x89PNG\r\n\x1a\npreview"
        (self.source / "preview.png").write_bytes(self.cover)
        (self.source / "a.md").write_text("Report")
        (self.source / "other.md").write_text("Do not include")
        (self.source / "doc.pdf").write_bytes(b"%PDF-1.5")
        self.item = dict(id="report", source="a.md", topic="platform",
                         date="2026-12-19", title="Test report", summary="")

    def prepare(self, *items):
        self.selection.write_text(json.dumps(items))
        build(self.selection, self.output)

    def test_explicit_selection_only_and_shared_cover(self):
        self.prepare(self.item, dict(self.item, id="manual", source="doc.pdf", pages=["preview.png"]),
                     dict(self.item, id="screen", source="preview.png"))
        catalog = json.loads((self.output / "catalog.json").read_text())
        self.assertEqual(catalog["version"], 1)
        report, doc, screen = catalog["items"]
        self.assertEqual(len(list((self.output / "objects").iterdir())), 3)
        self.assertEqual(report["digest"], hashlib.sha256(b"Report").hexdigest())
        self.assertEqual(doc["pages"], [screen["cover"]])
        self.assertEqual(screen["digest"], doc["cover"])
        self.assertNotIn("source", report)
        for child in [self.output, *self.output.rglob("*")]:
            self.assertEqual(child.stat().st_mode & 0o077, 0)
        with self.assertRaises(FileExistsError):
            self.prepare()
        self.assertEqual(json.loads((self.output / "catalog.json").read_text()), catalog)

    def test_bad_selection_leaves_no_partial_publication(self):
        (self.source / "link.md").symlink_to(self.source / "a.md")
        (self.source / "folder").symlink_to(self.source, target_is_directory=True)
        (self.source / "wrong.png").write_text("<html>not an image</html>")
        (self.source / "config.env").write_text("private fixture")
        with (self.source / "huge.md").open("wb") as f:
            f.truncate(32 * 1024 * 1024 + 1)
        invalid = [dict(source=name) for name in [
            "../input/a.md", str(self.source / "a.md"), "link.md", "folder/a.md", "config.env",
            "wrong.png", "huge.md", "missing.md", "doc.pdf",
        ]] + [
            dict(id="../outside"), dict(cover="wrong.png"), dict(pages=["preview.png"]),
            dict(topic="unknown"), dict(title=" "),
        ]
        for fields in invalid:
            with self.subTest(fields=fields), self.assertRaises(ValueError):
                self.prepare(dict(self.item, **fields))
            self.assertFalse(self.output.exists())
        for duplicate in [dict(id="report", source="other.md"), dict(id="other")]:
            with self.assertRaises(ValueError):
                self.prepare(self.item, dict(self.item, **duplicate))
            self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
