"""Integration tests use temporary databases in a labelled PostgreSQL container only."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
import uuid

import database_archive as archive

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from checked_rust import run_ignored


class ArchiveTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tag = "miy-lifecycle-test-" + uuid.uuid4().hex
        cls.image = os.getenv("MIY_LIFECYCLE_TEST_IMAGE", "postgres:18.3")
        cls.private = tempfile.TemporaryDirectory(prefix="miy-lifecycle-work-")
        cls.folder = Path(cls.private.name) / "database-archives"
        cls.container = cls.tag
        cls.cleanup_done = False
        cls.addClassCleanup(cls.private.cleanup)
        subprocess.run(["docker", "run", "--name", cls.tag, "-d", "--rm", "--network", "bridge",
                        "-p", "127.0.0.1::5432", "--label", "org.miy.lifecycle-test=" + cls.tag,
                        "--env", "POSTGRES_HOST_AUTH_METHOD=trust", cls.image],
                       check=True, stdout=subprocess.DEVNULL)
        cls.addClassCleanup(cls.stop_container)
        for _ in range(120):
            if subprocess.run(["docker", "exec", cls.tag, "pg_isready", "-h", "127.0.0.1"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0:
                break
            time.sleep(.25)
        else:
            raise RuntimeError("test_cluster_not_ready")
        cls.env = dict(os.environ, MIY_STATE_DIR=cls.private.name, MIY_DATABASE_CONTAINER=cls.tag,
                       MIY_ARTIFACTS=str(Path(cls.private.name) / "artifacts"))
        Path(cls.env["MIY_ARTIFACTS"]).mkdir(mode=0o700)

    @classmethod
    def stop_container(cls):
        label = subprocess.check_output(["docker", "inspect", "--format",
                    '{{index .Config.Labels "org.miy.lifecycle-test"}}', cls.tag], text=True).strip()
        if label == cls.tag:
            subprocess.run(["docker", "rm", "-fv", cls.tag], check=True, stdout=subprocess.DEVNULL)

    def invoke(self, op, resource, oid, digest="", success=True):
        result = subprocess.run([sys.executable, "-I", str(Path(archive.__file__).resolve()), op,
                                 str(resource), str(oid or 0), digest, "quarantine"],
                                env=self.env, capture_output=True, text=True)
        output = json.loads(result.stdout)
        self.assertEqual(result.returncode == 0, success, f"{op}: {output.get('error')}")
        return output

    def test_frozen_dump_verified_purge_and_restore(self):
        resource = uuid.uuid4()
        s = resource.hex
        db = "miy_app_" + s
        c = self.container
        archive.sql(c, f"CREATE ROLE miy_o_{s} NOLOGIN; CREATE ROLE miy_m_{s} LOGIN; CREATE ROLE miy_r_{s} LOGIN; GRANT miy_o_{s} TO miy_m_{s}")
        archive.sql(c, f"CREATE DATABASE {db}")
        archive.sql(c, f"REVOKE ALL ON DATABASE {db} FROM PUBLIC; GRANT CONNECT ON DATABASE {db} TO miy_m_{s},miy_r_{s}")
        archive.sql(c, f"CREATE SCHEMA app AUTHORIZATION miy_o_{s}; SET ROLE miy_o_{s}; CREATE TABLE app.example (value int); CREATE TABLE app.private (value int); GRANT USAGE ON SCHEMA app TO miy_r_{s}; GRANT SELECT ON app.example TO miy_r_{s}; COMMENT ON TABLE app.example IS 'saved-comment'; INSERT INTO app.example VALUES(42)", db)
        oid = int(archive.sql(c, f"SELECT oid::bigint FROM pg_database WHERE datname='{db}'"))
        self.assertEqual(self.invoke("archive", resource, oid+1, success=False)["error"], "database_identity_changed")
        frozen = self.invoke("archive", resource, oid)
        digest = frozen["digest"]
        self.assertEqual(self.invoke("verify", resource, oid, digest)["digest"], digest)
        self.assertEqual(archive.sql(c, f"SELECT rolcanlogin FROM pg_roles WHERE rolname='miy_r_{s}'"), "f")
        self.assertEqual(self.invoke("purge", resource, oid, "0"*64, success=False)["error"], "archive_not_found")
        saved=self.folder/(digest+".dump")
        original=saved.read_bytes()
        saved.write_bytes(original+b"changed")
        self.assertEqual(self.invoke("purge",resource,oid,digest,success=False)["error"],"archive_digest_changed")
        saved.write_bytes(original)
        self.assertEqual(self.invoke("purge", resource, oid+1, digest, success=False)["error"], "database_identity_changed")
        self.invoke("purge", resource, oid, digest)
        self.assertEqual(archive.sql(c, f"SELECT count(*) FROM pg_database WHERE datname='{db}'"), "0")
        restored = self.invoke("restore", resource, None, digest)
        self.assertNotEqual(oid, restored["oid"])
        self.assertEqual(archive.sql(c,"SELECT value FROM app.example", db), "42")
        self.assertEqual(archive.sql(c,"SELECT obj_description('app.example'::regclass)",db),"saved-comment")
        self.assertEqual(archive.sql(c,f"SELECT has_table_privilege('miy_r_{s}','app.example','SELECT') AND NOT has_table_privilege('miy_r_{s}','app.private','SELECT')",db),"t")
        self.assertEqual(archive.sql(c, f"SELECT rolcanlogin FROM pg_roles WHERE rolname='miy_r_{s}'"), "f")
        self.invoke("activate",resource,restored["oid"],"mr")
        self.assertEqual(archive.sql(c, f"SELECT rolcanlogin FROM pg_roles WHERE rolname='miy_r_{s}'"), "t")

    def create_core(self, name):
        root = Path(__file__).resolve().parents[2]
        archive.sql(self.container, "CREATE DATABASE " + name)
        for migration in sorted((root / "migrations" / "core").glob("*.sql")):
            # Match sqlx's transaction per migration. psql on stdin otherwise
            # commits every statement and cannot take 0054's table locks.
            try:
                archive.sql(self.container, f"BEGIN;\n{migration.read_text()}\nCOMMIT;", name)
            except subprocess.SubprocessError:
                self.fail("migration_failed: " + migration.name)

    def test_core_migrations_and_worker(self):
        name = "miy_lifecycle_test"
        self.create_core(name)
        self.assertEqual(archive.sql(self.container, "SELECT count(*) FROM admin_database_inventory", name),"0")
        caller=os.getenv("MIY_LIFECYCLE_TEST_BINARY")
        if not caller:
            self.assertNotEqual(os.geteuid(),0,"Run this fixture as the miy account or provide the previously built Rust test binary.")
        port=subprocess.check_output(["docker","port",self.container,"5432/tcp"],text=True).strip()
        self.assertRegex(port,r"^127\.0\.0\.1:[0-9]+$")
        env = dict(self.env, CARGO_NET_OFFLINE="true", MIY_LIFECYCLE_TEST_URL=f"postgresql://postgres@{port}/{name}")
        self.assertEqual(run_ignored("database_lifecycle::tests::delete_isolated_app_preserves_peers",
                                     binary=caller, env=env), 0)

    def test_imports_only_verified_matching_retirements(self):
        root=Path(__file__).resolve().parents[2]
        core="miy_lifecycle_import_test"
        c=self.container
        self.create_core(core)
        group=Path(self.private.name)/"old-retirements"/"group"
        group.mkdir(parents=True)
        records=[]
        for physically_present in (True, False):
            resource=uuid.uuid4()
            s=resource.hex
            db="miy_app_"+s
            archive.sql(c,f"CREATE ROLE miy_o_{s} NOLOGIN; CREATE ROLE miy_m_{s} NOLOGIN; CREATE ROLE miy_r_{s} NOLOGIN")
            archive.sql(c,f"CREATE DATABASE {db}")
            archive.sql(c,f"REVOKE ALL ON DATABASE {db} FROM PUBLIC")
            archive.sql(c,f"CREATE SCHEMA app AUTHORIZATION miy_o_{s}; SET ROLE miy_o_{s}; CREATE TABLE app.value(id int); INSERT INTO app.value VALUES(7)",db)
            with (group/(db+".dump")).open("wb") as file:
                archive.run(["docker","exec",c,"pg_dump","-U","postgres","-Fc",db],stdout=file)
            if not physically_present:
                archive.sql(c,f"DROP DATABASE {db}")
                archive.sql(c,f"DROP ROLE miy_r_{s},miy_m_{s},miy_o_{s}")
            records.append({"app_id":"same-key","environment":"dev","id":str(resource),"database_name":db})
        (group/"manifest.json").write_text(json.dumps({"installations":records}))
        cmd=[sys.executable,str(root/"ops/miy-works/import-retired-databases.py"),
             "--archive-root",str(group.parent),"--core-database",core]
        def execute(options):
            result=subprocess.run([*cmd,*options],env=self.env,stdout=subprocess.PIPE,text=True)
            out=json.loads(result.stdout)
            self.assertEqual(result.returncode,0,out)
            return out
        self.assertEqual(execute([])["ready"],2)
        self.assertEqual(archive.sql(c,"SELECT count(*) FROM database_archives",core),"0")
        self.assertEqual(execute(["--apply"])["imported"],2)
        self.assertEqual(execute(["--apply"])["existing"],2)
        self.assertEqual(archive.sql(c,"SELECT string_agg(classification,',' ORDER BY classification) FROM admin_database_inventory WHERE app_key='same-key'",core),"archived,purged")
        recovered=records[1]
        sha=archive.sql(c,f"SELECT sha256 FROM database_archives WHERE resource_id='{recovered['id']}'",core)
        self.invoke("restore",uuid.UUID(recovered["id"]),None,sha)
        self.assertEqual(archive.sql(c,"SELECT id FROM app.value",recovered["database_name"]),"7")


if __name__ == "__main__":
    unittest.main()
