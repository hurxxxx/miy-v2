import json
import tempfile
import unittest
from pathlib import Path

from site_profile import load_profile


class SiteProfileTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.source = self.root / "site.json"
        self.site = json.loads(Path(__file__).with_name("site-profile.example.json").read_bytes())
        self.site["core_state"] = str(self.root)
        self.core = {
            "origin": "https://portal.example.org",
            "consoleOrigin": "https://identity.example.org",
            "devPortalOrigin": "https://dev2.example.org",
            "identityAdminUrl": "http://127.0.0.1:18181/identity",
            "cliReleaseDir": "/srv/platform/downloads",
        }

    def load(self):
        self.source.write_text(json.dumps(self.site))
        (self.root / "server.json").write_text(json.dumps(self.core))
        return load_profile(self.source)

    def test_installation_origins_follow_the_selected_core(self):
        cfg = self.load()
        self.assertEqual(cfg["portal"], self.core["origin"])
        self.assertEqual(cfg["dev_origin"], self.core["devPortalOrigin"])
        self.assertEqual(cfg["issuer"], "https://identity.example.org/identity/realms/miy")
        self.assertEqual(cfg["preview_domain"], "example.org")
        self.assertEqual(cfg["cli_release_dir"], "/srv/platform/downloads")

    def test_shared_brand_and_explicit_local_override(self):
        self.assertIsNone(self.load()["site_brand_file"])
        self.core["siteBrandFile"] = "/srv/site/public/site-brand.json"
        self.assertEqual(self.load()["site_brand_file"], self.core["siteBrandFile"])
        self.site["site_brand_file"] = "/srv/other/public/brand.json"
        self.assertEqual(self.load()["site_brand_file"], self.site["site_brand_file"])
        del self.site["site_brand_file"]
        self.core["siteBrandFile"] = "/srv/../bad"
        with self.assertRaisesRegex(ValueError, "siteBrandFile"):
            self.load()

    def test_brand_cannot_point_into_the_checkout(self):
        internal = str(Path(__file__).resolve().parents[2] / "branding/site/public/site-brand.json")
        self.core["siteBrandFile"] = internal
        with self.assertRaisesRegex(ValueError, "outside the source tree"):
            self.load()
        self.site["site_brand_file"] = internal
        del self.core["siteBrandFile"]
        with self.assertRaisesRegex(ValueError, "outside the source tree"):
            self.load()

    def test_reject_unsafe_path_and_foreign_identity_admin(self):
        self.site["owner_auth"] = "/home/source:/run/service"
        with self.assertRaisesRegex(ValueError, "owner_auth"):
            self.load()
        self.site["owner_auth"] = "/home/service/.codex/auth.json"
        self.core["identityAdminUrl"] = "http://remote.example.org:18181/identity"
        with self.assertRaisesRegex(ValueError, "identityAdminUrl"):
            self.load()

    def test_reject_cross_site_preview_and_shared_origin(self):
        self.core["devPortalOrigin"] = "https://dev.other.example"
        with self.assertRaisesRegex(ValueError, "preview domain"):
            self.load()
        self.core["devPortalOrigin"] = self.site["origin"]
        with self.assertRaisesRegex(ValueError, "must be distinct"):
            self.load()
