"""Verify that each site registers exactly its own PKCE callback."""

import importlib.util
import io
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock

spec = importlib.util.spec_from_file_location(
    "register_client", Path(__file__).with_name("register-client.py")
)
registration = importlib.util.module_from_spec(spec)
spec.loader.exec_module(registration)


def response(document, status=200):
    reply = io.BytesIO(json.dumps(document).encode())
    reply.status = status
    return reply


class RegisterClient(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        state = Path(directory.name)
        (state / "credentials.json").write_text('{"identity_admin":"synthetic"}')
        self.profile = {
            "core_state": str(state),
            "identity_admin_url": "http://127.0.0.1:18181/identity",
            "origin": "https://codex.example.test",
            "issuer": "https://console.example.test/identity/realms/miy",
        }
        self.http = Mock()
        self.existing = {
            "id": "site-client", "clientId": "miy-codex-web", "protocol": "openid-connect",
            "enabled": True, "publicClient": True, "standardFlowEnabled": True,
            "directAccessGrantsEnabled": False, "implicitFlowEnabled": False,
            "serviceAccountsEnabled": False, "webOrigins": [],
            "redirectUris": [self.profile["origin"] + "/auth/callback"],
            "attributes": {"pkce.code.challenge.method": "S256", "site.option": "keep",
                           "backchannel.logout.url": "", "backchannel.logout.session.required": "false"},
        }

    def upgrade(self, mappings, *changes):
        self.http.reset_mock()
        self.http.open.side_effect = [
            response({"access_token": "synthetic"}), response([self.existing]), response(mappings), *changes
        ]
        registration.register(self.profile, self.http)

    def admin_requests(self):
        return [call.args[0] for call in self.http.open.call_args_list[1:]]

    def test_new_client_uses_only_the_site_callback_and_s256(self):
        self.http.open.side_effect = [
            response({"access_token": "synthetic"}),
            response([]),
            response({}, status=201),
        ]
        registration.register(self.profile, self.http)
        sent = self.http.open.call_args.args[0]
        self.assertEqual(sent.get_method(), "POST")
        document = json.loads(sent.data)
        self.assertEqual(document["clientId"], "miy-codex-web")
        self.assertEqual(document["redirectUris"], ["https://codex.example.test/auth/callback"])
        self.assertEqual(document["protocolMappers"], [registration.AUTH_TIME])
        self.assertEqual(document["attributes"], {
            "pkce.code.challenge.method": "S256",
            "backchannel.logout.url": "https://console.example.test/auth/backchannel",
            "backchannel.logout.session.required": "true",
        })

    def test_upgrade_adds_missing_settings_and_is_idempotent(self):
        self.upgrade([{"name": "unrelated", "config": None}], response({}, status=204), response({}, status=201))
        requests = self.admin_requests()
        self.assertEqual([r.get_method() for r in requests], ["GET", "GET", "PUT", "POST"])
        self.assertEqual(requests[3].full_url, requests[2].full_url + "/protocol-mappers/models")
        self.assertEqual(json.loads(requests[3].data), registration.AUTH_TIME)
        self.existing["attributes"].update({
            "backchannel.logout.url": "https://console.example.test/auth/backchannel",
            "backchannel.logout.session.required": "true",
        })
        self.assertEqual(json.loads(requests[2].data), self.existing)
        for name in ("auth_time", "site-login-time"):
            self.upgrade([{**registration.AUTH_TIME, "name": name}])
            self.assertEqual([r.get_method() for r in self.admin_requests()], ["GET", "GET"])

    def test_upgrade_preserves_a_different_logout_callback(self):
        self.existing["attributes"]["backchannel.logout.url"] = "https://site.example.test/logout"
        with self.assertRaisesRegex(ValueError, "logout callback differs"):
            self.upgrade([])
        self.assertEqual([r.get_method() for r in self.admin_requests()], ["GET"])

    def test_upgrade_does_not_overwrite_an_ambiguous_claim(self):
        other = {"name": "other", "config": {"claim.name": "auth_time"}}
        alias = {**registration.AUTH_TIME, "name": "other"}
        for mappings in ([other], [registration.AUTH_TIME, alias], [{**alias, "protocol": "saml"}],
                         [{"name": "auth_time", "config": {"claim.name": "other"}}]):
            with self.subTest(mappings=mappings), self.assertRaisesRegex(ValueError, "mapper differs"):
                self.upgrade(mappings)
            self.assertEqual([r.get_method() for r in self.admin_requests()], ["GET", "GET"])

    def test_remote_identity_administrator_is_rejected_before_connecting(self):
        self.profile["identity_admin_url"] = "https://identity.example.test/identity"
        with self.assertRaisesRegex(ValueError, "loopback identity administrator"):
            registration.register(self.profile, self.http)
        self.http.open.assert_not_called()
