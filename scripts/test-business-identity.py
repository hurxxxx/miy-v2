#!/usr/bin/env python3
"""Offline tests of the exact OAuth registration and origin migration policy."""
import copy
import unittest
from urllib.parse import quote

from business_identity import (
    PATHS, SCOPES, client, plan_origin_change, resource_clients, upgrade_access, validate_redirect,
)


class Identity(unittest.TestCase):
    old = "https://old.example.test"
    new = "https://new.example.test"

    def test_redirects(self):
        for url in ("https://app.example.test/callback", "http://127.0.0.1:3020/login?client=app",
                    "http://localhost:43773/callback",
                    "http://[::1]:9020/", "https://app.example.test:8443/callback"):
            with self.subTest(url=url):
                validate_redirect(url)
        for url in ("http://localhost:0/callback", "http://localhost:90/callback",
                    "http://localhost:4444/callback?to=site", "http://localhost.example.test:4444/callback",
                    "http://localhost:4444/callback/", "http://localhost/callback",
                    "http://app.example.test/callback", "http://localhost:9000/", "http://127.0.0.1/",
                    "http://127.0.0.1:0/", "https://app.example.test:99999/", "https://app.example.test:x/",
                    "https://app.example.test:/", "https://[::1]ignored/", "https://user@app.example.test/",
                    "https://*.example.test/cb", "https://app.example.test/a#b", "https://app.example.test/?a=#",
                    "https://app.example.test", "https://app.example.test/\n", "https://a%2Eb.test/",
                    "https://app.example.test/\\cb", "https://app.example.test/%yy"):
            with self.subTest(url=url), self.assertRaises(ValueError):
                validate_redirect(url)

    def test_channels(self):
        for transport in PATHS:
            user = client(self.old, transport, "user-client", [self.old + "/cb"])
            self.assertEqual(user["defaultClientScopes"], [SCOPES[0]])
            self.assertEqual(user["optionalClientScopes"], [])
            self.assertEqual(user["attributes"]["pkce.code.challenge.method"], "S256")
            self.assertTrue(user["consentRequired"] and user["publicClient"])
            self.assertFalse(user["serviceAccountsEnabled"] or user["directAccessGrantsEnabled"])
            self.assertEqual(user["protocolMappers"][0]["config"]["included.custom.audience"], self.old + PATHS[transport])
            self.assertEqual(user["protocolMappers"][1]["config"]["claim.value"], "agent")
        for args in [
            ("service", "fixture", [self.old + "/cb"]), ("mcp", "fixture", []),
            ("api", "fixture", [self.old + "/cb"] * 2), ("api", "miy-web", [self.old + "/cb"]),
        ]:
            with self.assertRaises(ValueError):
                client(self.old, *args)

    def test_only_operator_verified_confidential_mcp_has_optional_writes(self):
        for kind, secret, proof in [("api", "test", "Trusted@1"), ("mcp", None, "Trusted@1"),
                                    ("mcp", "test", "Trusted"), ("mcp", "test", "")]:
            with self.assertRaises(ValueError):
                client(self.old, kind, "fixture", [self.old + "/cb"], secret, verified_client=proof)
        for proof in (None, "Trusted@1.2.3"):
            spec = client(self.old, "mcp", "fixture", [self.old + "/cb"], "test", verified_client=proof)
            self.assertFalse(spec["publicClient"] or spec["serviceAccountsEnabled"])
            self.assertEqual(spec["defaultClientScopes"], [SCOPES[0]])
            self.assertEqual(spec["optionalClientScopes"], [SCOPES[1]] if proof else [])
            self.assertEqual(bool(proof), any(m["config"].get("claim.name") == "miy_confirmation"
                                               for m in spec["protocolMappers"]))

    def resources(self, origin):
        return {origin + suffix: {"publicClient": False, "clientId": origin + suffix,
                                 "attributes": {"resource_url": origin + suffix}, "id": str(i)}
                for i, suffix in enumerate(["/mcp", *PATHS.values()])}

    def test_origin(self):
        def load(path):
            return models[path]
        entries = self.resources(self.old)
        models = {}
        for ident, transport in [("1a", "api"), ("2b", "mcp")]:
            spec = client(self.old, transport, ident, [self.old+"/cb"])
            entries[ident] = {**spec, "id": ident}
            models["/clients/"+ident+"/protocol-mappers/models"] = [
                {**model, "id": str(i)} for i, model in enumerate(spec["protocolMappers"])]
        entries["other"] = {"id": "app", "attributes": {"site.setting": "preserve"}}
        initial = copy.deepcopy(entries)
        remap, plan = plan_origin_change(load, entries, self.old, self.new)
        self.assertEqual(entries, initial)
        self.assertEqual(set(remap), set(self.resources(self.new)))
        self.assertEqual(len(plan), 2)
        for path, updated in plan:
            base, index = path.rsplit("/", 1)
            before = models[base][int(index)]
            after = copy.deepcopy(before)
            key = "included.custom.audience"
            after["config"][key] = before["config"][key].replace(self.old, self.new)
            self.assertEqual(updated, after)
            models[base][int(index)] = updated
        updated_clients = {**self.resources(self.new), "1a": entries["1a"], "2b": entries["2b"]}
        self.assertEqual(plan_origin_change(load, updated_clients, self.old, self.new), ({}, []))
        models[base][int(index)]["config"][key] = self.new + "/unrelated"
        with self.assertRaises(ValueError):
            plan_origin_change(load, updated_clients, self.old, self.new)
        with self.assertRaises(ValueError):
            plan_origin_change(load, {**entries, **updated_clients}, self.old, self.new)


class AccessUpgrade(unittest.TestCase):
    origin = "https://portal.example.test:8443"
    path = "/clients/site-web"
    mappings = path + "/protocol-mappers/models"

    def setUp(self):
        fixture = client(self.origin, "mcp", "fixture", [self.origin + "/cb"])
        self.auth = next(m for m in fixture["protocolMappers"] if m["name"] == "auth_time")
        self.logout = {"backchannel.logout.url": "https://console.example.test:8444/auth/backchannel",
                       "backchannel.logout.session.required": "true"}
        self.web = {"clientId": "miy-web", "publicClient": False, "enabled": True,
                    "redirectUris": [self.origin + "/auth/callback"], "attributes": self.logout,
                    "protocolMappers": [self.auth]}
        resources = resource_clients(self.origin, {"business_api": "fixture-api", "business_mcp": "fixture-mcp"})
        subject = {"protocolMapper": "oidc-sub-mapper", "config": {"access.token.claim": "true"}}
        scopes = [{"name": name, "protocol": "openid-connect", "attributes": {"include.in.token.scope": "true"},
                   "protocolMappers": [subject]} for name in SCOPES]
        self.realm = {"clients": [self.web, *resources], "clientScopes": scopes}
        live = {"id": "site-web", "clientId": "miy-web", "publicClient": False, "enabled": True,
                "redirectUris": self.web["redirectUris"],
                "attributes": {"site.option": "keep", "backchannel.logout.url": "",
                               "backchannel.logout.session.required": "false"}}
        self.data = {"/clients?clientId=miy-web": [live], self.path: live,
                     self.mappings: [{"name": "site-mapper", "config": None}], "/client-scopes": []}
        for scope in scopes:
            self.data["/client-scopes"].append({**scope, "id": scope["name"]})
            self.data["/client-scopes/" + scope["name"] + "/protocol-mappers/models"] = scope["protocolMappers"]
        for index, resource in enumerate(resources):
            self.data["/clients?clientId=" + quote(resource["clientId"], safe="")] = [{**resource, "id": str(index)}]
            self.data[f"/clients/{index}/client-secret"] = {"value": resource["secret"]}
        self.writes = []

    def call(self, path, method="GET", body=None):
        if method == "GET":
            return copy.deepcopy(self.data[path])
        self.writes.append((method, path))
        if method == "PUT":
            self.data[path] = body
        elif method == "POST":
            self.data[path].append(body)

    def test_missing_settings_are_added_once(self):
        expected = copy.deepcopy(self.data[self.path])
        expected["attributes"].update(self.logout)
        expected_mappings = [*self.data[self.mappings], self.auth]
        upgrade_access(self.call, self.realm, self.web, self.origin)
        self.assertEqual(self.data[self.path], expected)
        self.assertEqual(self.data[self.mappings], expected_mappings)
        upgrade_access(self.call, self.realm, self.web, self.origin)
        self.assertEqual(self.writes, [("PUT", self.path), ("POST", self.mappings)])

    def test_compatible_site_mapper_is_reused(self):
        alias = {**self.auth, "name": "site-time", "config": {**self.auth["config"], "site.option": "keep"}}
        self.data[self.mappings].append(alias)
        expected = copy.deepcopy(self.data[self.mappings])
        upgrade_access(self.call, self.realm, self.web, self.origin)
        self.assertEqual(self.writes, [("PUT", self.path)])
        self.assertEqual(self.data[self.mappings], expected)

    def test_conflicts_stop_before_changes(self):
        alias = {**self.auth, "name": "site-time"}
        for mappings in ([self.auth, alias], [{**alias, "protocol": "saml"}],
                         [{**alias, "config": {"claim.name": "auth_time"}}],
                         [{**self.auth, "config": {"claim.name": "other"}}]):
            self.data[self.mappings] = mappings
            with self.subTest(mappings=mappings), self.assertRaisesRegex(ValueError, "mapper differs"):
                upgrade_access(self.call, self.realm, self.web, self.origin)
            self.assertFalse(self.writes)
        self.data[self.mappings] = []
        self.data[self.path]["attributes"]["backchannel.logout.url"] = "https://site.example.test/logout"
        with self.assertRaisesRegex(ValueError, "logout callback differs"):
            upgrade_access(self.call, self.realm, self.web, self.origin)
        self.assertFalse(self.writes)


if __name__ == "__main__":
    unittest.main()
