"""Configuration and publication checks, independent of the installed server."""
import base64
import json
import os
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch
import zlib

import site_brand as site


def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))


def png(width=2):
    return (b"\x89PNG\r\n\x1a\n" +
            chunk(b"IHDR", struct.pack(">IIBBBBB", width, 2, 8, 2, 0, 0, 0)) +
            chunk(b"tEXt", b"description\0metadata") +
            chunk(b"IDAT", zlib.compress(bytes((1 + 3 * width) * 2))) + chunk(b"IEND", b""))


class Brand(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.folder = self.root / "customer"
        self.config = self.folder / "brand.json"
        self.output = site.public_path(self.folder)
        self.env = {"MIY_SITE_BRAND_DIR": str(self.folder)}

    def test_example_and_one_file_are_portable(self):
        site.init(self.folder, None, True)
        with self.assertRaises(ValueError):
            site.init(self.folder, "other", False)
        (self.folder / "unrelated.txt").write_text("local-only")
        data = site.prepare(self.folder)
        self.assertNotIn(b"local-only", data)
        self.assertNotIn(bytes(self.folder), data)
        public = json.loads(data)
        self.assertEqual(public["name"], "Example Workspace")
        for field in site.IMAGES:
            self.assertTrue(public[field].startswith("data:image/svg+xml;base64,"))
            self.assertIn(b'width="', base64.b64decode(public[field].split(",")[1]))
        site.atomic_write(self.output, data)
        inode = self.output.stat().st_ino
        site.atomic_write(self.output, data)
        self.assertEqual(inode, self.output.stat().st_ino)
        self.assertEqual(set(self.output.parent.iterdir()), {self.output})
        self.config.write_text('{"name":"Other"}')
        site.atomic_write(self.output, site.prepare(self.folder))
        self.assertNotEqual(inode, self.output.stat().st_ino)
        self.assertEqual(json.loads(self.output.read_bytes()), {"name": "Other"})

    def test_shared_settings_require_a_current_build_and_preserve_legacy_paths(self):
        site.init(self.folder, " Site ", False)
        with patch.dict(os.environ, self.env, clear=True):
            with self.assertRaisesRegex(ValueError, "missing or stale"):
                site.installation({})
            site.atomic_write(self.output, site.prepare(self.folder))
            cfg = site.installation({})
            self.assertEqual(cfg, {"siteBrandDir": str(self.folder), "siteBrandFile": str(self.output)})
        with patch.dict(os.environ, {}, clear=True):
            self.assertEqual(site.installation(cfg), cfg)
            self.config.write_text('{"name":"Replacement"}')
            with self.assertRaisesRegex(ValueError, "missing or stale"):
                site.installation(cfg)
            legacy = {"siteBrandFile": "/etc/site/public.json"}
            self.assertEqual(site.installation(legacy), legacy)
        with patch.dict(os.environ, {"MIY_SITE_BRAND_DIR": ""}, clear=True):
            self.assertEqual(site.installation(cfg), {})
        with patch.dict(os.environ, {**self.env, "MIY_SITE_BRAND_FILE": str(self.output)}, clear=True):
            with self.assertRaises(ValueError):
                site.installation(cfg)

    def test_checkout_default_and_overrides_are_external(self):
        self.assertEqual(site.DEFAULT_DIR, site.ROOT.parent / (site.ROOT.name + ".branding"))
        checkout = self.root / "source"
        default = self.root / "source.branding"
        with patch.object(site, "ROOT", checkout), patch.object(site, "DEFAULT_DIR", default):
            with patch.dict(os.environ, {}, clear=True):
                self.assertEqual(site.source_dir(), default)
            with patch.dict(os.environ, self.env, clear=True):
                self.assertEqual(site.source_dir(), self.folder)
                self.assertEqual(site.source_dir("../another-site"), self.root / "another-site")

    def test_reject_checkout_paths_before_writing(self):
        checkout = self.root / "source"
        checkout.mkdir()
        alias = self.root / "alias"
        alias.symlink_to(checkout, target_is_directory=True)
        with patch.object(site, "ROOT", checkout), patch.dict(os.environ, {}, clear=True):
            for path in (checkout, checkout / "branding/site", alias / "site"):
                with self.subTest(path=path):
                    with self.assertRaisesRegex(ValueError, "outside the source tree"):
                        site.source_dir(path)
                    with self.assertRaisesRegex(ValueError, "outside the source tree"):
                        site.init(path, None, True)
                    with self.assertRaisesRegex(ValueError, "outside the source tree"):
                        site.atomic_write(path / "preview.html", b"example")
                    with self.assertRaisesRegex(ValueError, "outside the source tree"):
                        site.installation({"siteBrandFile": str(path / "site-brand.json")})
            self.assertEqual(list(checkout.iterdir()), [])

    def test_local_build_is_not_installed_and_explicit_sites_stay_separate(self):
        with patch.object(site, "DEFAULT_DIR", self.folder), patch.dict(os.environ, {}, clear=True):
            site.init(self.folder, "First", False)
            self.assertEqual(site.installation({}), {})
            site.atomic_write(self.output, site.prepare(self.folder))
            self.assertEqual(site.installation({}), {})
            with patch.dict(os.environ, self.env):
                first = site.installation({})
            self.assertEqual(first["siteBrandFile"], str(self.output))
            other = self.root / "site-two"
            site.init(other, "Second", False)
            site.atomic_write(site.public_path(other), site.prepare(other))
            with patch.dict(os.environ, {"MIY_SITE_BRAND_DIR": str(other)}):
                second = site.installation({})
                self.assertEqual(site.source_dir(self.folder), self.folder)
            self.assertEqual(site.installation(second), second)
            self.assertNotEqual(first["siteBrandDir"], second["siteBrandDir"])
            self.assertEqual(json.loads(self.output.read_bytes()), {"name": "First"})

    def test_validation_cannot_replace_a_working_file(self):
        site.init(self.folder, "이름", False)
        original = site.prepare(self.folder)
        site.atomic_write(self.output, original)
        (self.root / "outside.png").write_bytes(png())
        (self.folder / "linked.png").symlink_to(self.root / "outside.png")
        for invalid in [
            {"name": "  "}, {"name": "long" * 21}, {"name": "x\n"}, {"name": "\u2066hidden"},
            {"accent": "red"}, {"accent": "#123456\n"}, {"shortName": "XY Z"}, {"shortName": "four"},
            {"loginMessage": "x" * 141}, {"loginMessageEn": ["a"]}, {"url": "https://example.invalid"},
            {"css": "html{}"}, {"icon": "linked.png"}, {"logo": "../outside.png"},
            {"logoDark": "https://example.invalid/image.png"}, {"logo": "data:image/png;base64,AA=="},
        ]:
            with self.subTest(invalid=list(invalid)), self.assertRaises(ValueError):
                self.config.write_text(json.dumps({"name": "Site", **invalid}))
                site.atomic_write(self.output, site.prepare(self.folder))
        self.config.write_text('{"name":"first","name":"second"}')
        with self.assertRaises(ValueError):
            site.prepare(self.folder)
        self.assertEqual(self.output.read_bytes(), original)
        with patch.object(os, "replace", side_effect=OSError("unavailable destination")):
            with self.assertRaises(OSError):
                site.atomic_write(self.output, b'{"name":"new"}')
        self.assertEqual(self.output.read_bytes(), original)
        self.assertEqual(list(self.output.parent.iterdir()), [self.output])

    @unittest.skipUnless(os.name == "posix", "POSIX installer permission modes")
    def test_private_umask_preserves_proxy_access_only_to_generated_files(self):
        previous = os.umask(0o077)
        try:
            site.init(self.folder, None, True)
            data = site.prepare(self.folder)
            site.atomic_write(self.output, data)
            site.atomic_write(self.folder / "preview.html", site.preview(data))
        finally:
            os.umask(previous)
        self.assertEqual(self.folder.stat().st_mode & 0o777, 0o711)
        self.assertEqual(self.output.parent.stat().st_mode & 0o777, 0o755)
        self.assertEqual(self.output.stat().st_mode & 0o777, 0o644)
        for entry in self.folder.iterdir():
            if entry.is_file():
                self.assertEqual(entry.stat().st_mode & 0o777, 0o600)
        preserved = self.root / "previous"
        preserved.mkdir(mode=0o700)
        site.init(preserved, "Existing", False)
        self.assertEqual(preserved.stat().st_mode & 0o777, 0o700)
        supplied = self.root / "external.json"
        self.output.rename(supplied)
        self.output.symlink_to(supplied)
        self.assertFalse(site.current_build(self.folder, data))
        with self.assertRaises(ValueError):
            site.atomic_write(self.output, data)

    def test_image_limits_and_metadata(self):
        image = png()
        self.assertNotIn(b"metadata", site.png(image, True))
        for invalid in (image[:-4], image + b"extra", image[:-1] + b"X", png(3), png(4096)):
            with self.assertRaises(ValueError):
                site.png(invalid, True)
        # A valid zlib checksum does not guarantee a decodable image.
        for rows in (bytes(1), bytes(15), b"\x05" + bytes(13)):
            corrupt = image.replace(chunk(b"IDAT", zlib.compress(bytes(14))), chunk(b"IDAT", zlib.compress(rows)))
            with self.assertRaises(ValueError):
                site.png(corrupt, True)
        site.init(self.folder, "Site", False)
        self.config.write_text('{"name":"Site","icon":"sample.png"}')
        file = self.folder / "sample.png"
        file.write_bytes(image)
        self.assertTrue(json.loads(site.prepare(self.folder))["icon"].startswith("data:image/png;base64,"))
        file.write_bytes(b"X" * (site.IMAGE_BYTES + 1))
        with self.assertRaises(ValueError):
            site.prepare(self.folder)

    def test_svg_is_a_static_drawing(self):
        def drawing(contents):
            return f'<svg xmlns="{site.SVG_NS}" viewBox="0 0 24 24">{contents}</svg>'.encode()
        for value in ('<script/>', '<rect onclick="a"/>', '<image href="file.svg"/>',
                      '<rect fill="url(https://example.invalid/file)"/>', '<style/>', '<foreignObject/>'):
            with self.assertRaises(ValueError):
                site.svg(drawing(value), True)
        with self.assertRaises(ValueError):
            site.svg(b"<!DOCTYPE svg>" + drawing(""), False)
        valid = site.svg(drawing('<rect width="20" height="20" fill="url(#local)"/>'), True)
        self.assertIn(b"url(#local)", valid)


if __name__ == "__main__":
    unittest.main()
