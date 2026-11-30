import base64
import os
import tempfile
import unittest
from pathlib import Path

from artifacts import Files, native_files
from native import Failure


class Artifacts(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.room = Path(folder.name)
        self.project = self.room / "project"
        self.project.mkdir()
        self.files = Files(self.room)

    def test_versioned_save_and_download(self):
        (self.project / "hello.md").write_text("first")
        current = self.files.info("hello.md")
        saved = self.files.save("hello.md", current["version"], "한글 문서")
        with self.assertRaises(Failure):
            self.files.save("hello.md", current["version"], "stale")
        with self.files.open("hello.md", saved["version"]) as (file, _):
            self.assertEqual(file.read(), "한글 문서".encode())

    def test_only_regular_workspace_files(self):
        outside = self.room / "outside"
        outside.write_text("outside")
        (self.project / "link").symlink_to(outside)
        os.link(outside, self.project / "hardlink")
        for path in [
            "link",
            "hardlink",
            "../outside",
            "/home/work/.codex/auth.json",
            ".git/config",
        ]:
            with self.subTest(path=path), self.assertRaises(Failure):
                self.files.info(path)
        self.assertEqual(self.files.list("/work/app")["entries"], [])

    def test_native_and_turn_outputs_are_replayable(self):
        (self.room / "outputs").mkdir()
        source = self.room / "outputs" / "report.html"
        source.write_text("<h1>old</h1>")
        saved = self.files.turn_outputs(0)[0]
        source.write_text("<h1>new</h1>")
        with self.files.open(saved["path"]) as (file, _):
            self.assertIn(b"old", file.read())
        data = base64.b64encode(b"sample").decode()
        for item in [
            {"type": "imageGeneration", "result": data},
            {
                "type": "dynamicToolCall",
                "contentItems": [
                    {"type": "inputImage", "imageUrl": "data:image/png;base64," + data}
                ],
            },
            {
                "type": "functionCallOutput",
                "output": [
                    {
                        "type": "input_audio",
                        "audio_url": "data:audio/wav;base64," + data,
                    }
                ],
            },
            {
                "type": "mcpToolCall",
                "result": {
                    "content": [
                        {
                            "type": "resource",
                            "resource": {
                                "uri": "file:///image.png",
                                "blob": data,
                                "mimeType": "image/png",
                            },
                        }
                    ]
                },
            },
        ]:
            with self.subTest(kind=item["type"]):
                entry = native_files(self.files, item, "thread", self.room)[0]
                with self.files.open(entry["path"]) as (f, _):
                    self.assertEqual(f.read(), b"sample")
                self.assertFalse(self.files.info(entry["path"])["editable"])
