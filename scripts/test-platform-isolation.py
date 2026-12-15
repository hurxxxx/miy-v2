"""Offline negative controls for the installed platform checks."""
import importlib.util
import json
from pathlib import Path
import unittest
from unittest.mock import patch
from uuid import uuid4

spec = importlib.util.spec_from_file_location("isolation", Path(__file__).with_name("check-platform-isolation.py"))
audit = importlib.util.module_from_spec(spec)
spec.loader.exec_module(audit)


class RuntimeChecks(unittest.TestCase):
    def setUp(self):
        self.uid, self.release = str(uuid4()), str(uuid4())
        self.key = self.uid.replace("-", "")
        self.image = "sha256:" + "1" * 64
        self.app = {
            "id": "app", "image": self.image, "running": True, "paused": False, "restarting": False,
            "user": "10001:10001", "installation": self.uid, "release": self.release, "mounted": 0,
            "ports": {"8080/tcp": [{"HostIp": "127.0.0.1", "HostPort": "30000"}]},
            "Privileged": False, "ReadonlyRootfs": True, "CapDrop": ["ALL"], "CapAdd": [],
            "SecurityOpt": ["no-new-privileges"], "Memory": 256 * 1024**2, "NanoCpus": 10**9,
            "PidsLimit": 128, "Tmpfs": {"/tmp": "rw,noexec,nosuid,size=16m"}, "PidMode": "",
            "IpcMode": "private", "UsernsMode": "", "PublishAllPorts": False, "Devices": [],
            "DeviceRequests": [], "DeviceCgroupRules": [], "networks": "network ",
            "name": "/miy-app-" + self.key,
        }
        self.network = {"id": "network", "driver": "bridge", "installation": self.uid,
                        "peers": "app db ", "name": "miy-runtime-" + self.key}
        self.db = {"id": "db", "networks": [
            {"id": "base", "priority": 0, "alias": ""},
            {"id": "network", "priority": -1, "alias": "yes"}, None]}

    def checks(self, **changes):
        return audit.runtime_checks(self.uid, self.release, self.image,
                                    {**self.app, **changes}, self.network, self.db)

    def test_valid_and_scoped(self):
        self.assertTrue(all(self.checks().values()))
        self.assertNotIn(".Env", audit.APP_FORMAT + audit.DB_FORMAT)
        self.assertNotIn("{{json .Config}}", audit.APP_FORMAT)

    def test_detects_configuration_drift(self):
        for field, bad, check in [
            ("name", "/other", "names"), ("image", "stale", "identity"),
            ("release", "old", "identity"), ("restarting", True, "identity"),
            ("Privileged", True, "user"), ("user", "0", "user"),
            ("CapAdd", ["extra"], "capabilities"), ("SecurityOpt", [], "capabilities"),
            ("Devices", [1], "devices"), ("PidMode", "host", "namespaces"),
            ("mounted", 1, "filesystem"), ("ReadonlyRootfs", False, "filesystem"),
            ("Tmpfs", {}, "filesystem"), ("NanoCpus", 0, "limits"),
            ("PidsLimit", 0, "limits"), ("ports", {}, "loopback"),
            ("ports", {"8080/tcp": [{"HostIp": "0.0.0.0", "HostPort": "30000"}]}, "loopback"),
            ("networks", "network other", "private_network"),
        ]:
            with self.subTest(field=field):
                self.assertFalse(self.checks(**{field: bad})[check])

    def test_rejects_extra_network_peer_and_wrong_db_gateway(self):
        self.network["peers"] += "other"
        self.db["networks"][1]["priority"] = 0
        self.assertFalse(self.checks()["only_app_and_database"])
        self.assertFalse(self.checks()["database_route"])

    def test_no_identifiers_in_report(self):
        metadata = "\t".join([self.uid, self.release, self.app["name"][1:], self.image, "1"])
        with patch.object(audit, "docker", side_effect=[[self.app], [self.network]]):
            report = audit.runtimes(lambda sql: metadata, self.db)
        self.assertEqual(report["verdict"], "PASS")
        for value in (self.key, self.uid, self.release, self.image):
            self.assertNotIn(value, json.dumps(report))

    def test_cannot_select_an_unrelated_container_or_database(self):
        with patch.object(audit, "docker") as daemon, self.assertRaises(ValueError):
            audit.runtimes(lambda sql: "\t".join([self.uid, self.release, "other", self.image, "1"]), self.db)
        daemon.assert_not_called()
        with self.assertRaises(ValueError):
            audit.schemas(lambda sql: "postgres\truntime\tmigration\towner")
        self.assertEqual(audit.runtimes(lambda sql: "", self.db)["verdict"], "NOT_RUN")

    def test_schema_reports_preserve_failures_and_missing_data(self):
        rows = [{"verdict": "PASS", "scope": {"app_tables": 2}, "violations": {"ddl": 0}},
                {"verdict": "FAIL", "scope": {"app_tables": 1}, "violations": {"ddl": 1}}]
        summary = audit.aggregate(rows)
        self.assertEqual(summary["scope"]["app_tables"], 3)
        self.assertEqual(summary["violations"]["ddl"], 1)
        self.assertEqual(summary["verdict"], "FAIL")
        self.assertEqual(audit.aggregate([])["verdict"], "NOT_RUN")

    def test_digest_checks_require_the_complete_owned_sample(self):
        with patch.object(audit, "command") as checker, self.assertRaises(ValueError):
            audit.storage(lambda *a, **kw: "", Path("."), [uuid4(), uuid4()], True)
        checker.assert_not_called()


if __name__ == "__main__":
    unittest.main()
