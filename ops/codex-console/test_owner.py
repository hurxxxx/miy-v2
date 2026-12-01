import base64
import json
import tempfile
import time
import unittest
from pathlib import Path

from owner import access_grant


def token(claims):
    payload = base64.urlsafe_b64encode(json.dumps(claims).encode()).decode().rstrip("=")
    return "header." + payload + ".signature"


class OwnerAccessGrant(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.profile = Path(tmp.name)
        self.auth = self.profile / "auth.json"
        self.cfg = {"owner_profile": tmp.name, "owner_email": "owner@example.invalid"}
        self.account = {"sub": "owner", "https://api.openai.com/auth": {"chatgpt_account_id": "acct"}}
        self.access = dict(self.account, exp=time.time() + 3600)
        self.identity = dict(self.account, email=self.cfg["owner_email"])

    def save(self):
        self.auth.write_text(json.dumps({"auth_mode": "chatgpt", "tokens": {
            "id_token": token(self.identity), "access_token": token(self.access),
            "account_id": "acct", "refresh_token": "private-refresh-grant",
        }}))

    def test_only_derived_access_is_issued_without_profile_writes(self):
        self.save()
        before = self.auth.read_bytes(), self.auth.stat().st_mtime_ns
        result = access_grant(self.cfg)
        self.assertEqual(result["expires"], self.access["exp"])
        self.assertEqual(result["credential"]["tokens"]["refresh_token"], "")
        self.assertNotIn("private-refresh-grant", json.dumps(result))
        self.assertEqual(before, (self.auth.read_bytes(), self.auth.stat().st_mtime_ns))
        self.assertEqual(list(self.profile.iterdir()), [self.auth])

    def test_expired_or_foreign_access_cannot_be_issued(self):
        for claims, key, value in [
            (self.access, "exp", time.time()),
            (self.access, "sub", "other"),
            (self.access, "https://api.openai.com/auth", {"chatgpt_account_id": "other"}),
            (self.identity, "email", "other@example.invalid"),
        ]:
            with self.subTest(key=key):
                old = claims[key]
                claims[key] = value
                self.save()
                self.assertIsNone(access_grant(self.cfg))
                claims[key] = old
