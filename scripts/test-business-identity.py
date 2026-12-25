#!/usr/bin/env python3
"""Offline tests of the exact OAuth registration and origin migration policy."""
import copy
import unittest

from business_identity import PATHS, SCOPES, client, plan_origin_change, validate_redirect


class Identity(unittest.TestCase):
    old = "https://old.example.test"
    new = "https://new.example.test"

    def test_redirects(self):
        for url in ("https://app.example.test/callback", "http://127.0.0.1:3020/login?client=app",
                    "http://[::1]:9020/", "https://app.example.test:8443/callback"):
            with self.subTest(url=url):
                validate_redirect(url)
        for url in ("http://app.example.test/callback", "http://localhost:9000/", "http://127.0.0.1/",
                    "http://127.0.0.1:0/", "https://app.example.test:99999/", "https://app.example.test:x/",
                    "https://app.example.test:/", "https://[::1]ignored/", "https://user@app.example.test/",
                    "https://*.example.test/cb", "https://app.example.test/a#b", "https://app.example.test/?a=#",
                    "https://app.example.test", "https://app.example.test/\n", "https://a%2Eb.test/",
                    "https://app.example.test/\\cb", "https://app.example.test/%yy"):
            with self.subTest(url=url), self.assertRaises(ValueError):
                validate_redirect(url)

    def test_channels(self):
        for transport in PATHS:
            user = client(self.old, transport, "agent", "user-client", [self.old + "/cb"], SCOPES[1:])
            self.assertEqual(user["defaultClientScopes"], [SCOPES[0]])
            self.assertEqual(set(user["optionalClientScopes"]), set(SCOPES[1:]))
            self.assertEqual(user["attributes"]["pkce.code.challenge.method"], "S256")
            self.assertTrue(user["consentRequired"] and user["publicClient"])
            self.assertFalse(user["serviceAccountsEnabled"] or user["directAccessGrantsEnabled"])
        service = client(self.old, "api", "service", "service-client", [], [], "fixture")
        self.assertFalse(service["publicClient"] or service["standardFlowEnabled"])
        self.assertTrue(service["serviceAccountsEnabled"])
        self.assertEqual(service["attributes"]["use.refresh.tokens"], "false")
        for args in [
            ("mcp", "service", "fixture", [], [], "fixture"), ("api", "service", "fixture", [], []),
            ("api", "service", "fixture", [self.old + "/cb"], [], "fixture"),
            ("mcp", "agent", "fixture", [self.old + "/cb"], ["offline_access"]),
            ("api", "agent", "fixture", [], []), ("mcp", "agent", "miy-web", [self.old + "/cb"], []),
        ]:
            with self.assertRaises(ValueError):
                client(self.old, *args)

    def resources(self, origin):
        return {origin + suffix: {"publicClient": False, "clientId": origin + suffix,
                                 "attributes": {"resource_url": origin + suffix}, "id": str(i)}
                for i, suffix in enumerate(["/mcp", *PATHS.values()])}

    def test_origin(self):
        def load(path):
            return models[path]
        entries = self.resources(self.old)
        models = {}
        for ident, transport, kind in [("1a", "api", "service"), ("2b", "mcp", "agent")]:
            agent = kind == "agent"
            spec = client(self.old, transport, kind, ident, [self.old+"/cb"] if agent else [], [],
                          None if agent else "fixture")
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


if __name__ == "__main__":
    unittest.main()
