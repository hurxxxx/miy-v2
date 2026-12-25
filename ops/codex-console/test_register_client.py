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

    def test_upgrade_adds_only_the_missing_sign_in_time_and_is_idempotent(self):
        self.http.open.side_effect = [response([{"name": "unrelated"}]), response({}, status=201)]
        registration.ensure_auth_time(self.http, "https://test.invalid/client", {})
        sent = self.http.open.call_args.args[0]
        self.assertEqual(sent.get_method(), "POST")
        self.assertEqual(sent.full_url, "https://test.invalid/client/protocol-mappers/models")
        self.assertEqual(json.loads(sent.data), registration.AUTH_TIME)
        self.http.reset_mock()
        self.http.open.side_effect = [response([{"id": "one", **registration.AUTH_TIME}])]
        registration.ensure_auth_time(self.http, "https://test.invalid/client", {})
        self.assertEqual(self.http.open.call_count, 1)
        self.assertEqual(self.http.open.call_args.args[0].get_method(), "GET")

    def test_upgrade_does_not_overwrite_an_ambiguous_claim(self):
        other = {"name": "other", "config": {"claim.name": "auth_time"}}
        for mappings in ([other], [registration.AUTH_TIME, other]):
            self.http.reset_mock()
            self.http.open.side_effect = [response(mappings)]
            with self.assertRaisesRegex(ValueError, "mapper differs"):
                registration.ensure_auth_time(self.http, "https://test.invalid/client", {})
            self.assertEqual(self.http.open.call_count, 1)

    def test_remote_identity_administrator_is_rejected_before_connecting(self):
        self.profile["identity_admin_url"] = "https://identity.example.test/identity"
        with self.assertRaisesRegex(ValueError, "loopback identity administrator"):
            registration.register(self.profile, self.http)
        self.http.open.assert_not_called()
