#!/usr/bin/env python3
"""Read-only aggregate checks on one installed Core, its DBs and Docker host.

No env dumps, connection URLs, names, role IDs, application rows or file paths
are included in the results. Run when no deployments are in flight. Each
PostgreSQL check is a separate snapshot and Docker state can change too.
"""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from uuid import UUID

ROOT = Path(__file__).resolve().parent
EXITS = {"PASS": 0, "FAIL": 1, "NOT_RUN": 2}


def require(condition):
    if not condition:
        raise ValueError("unexpected metadata")


def command(argv, data="", codes=(0,)):
    run = subprocess.run(argv, text=True, input=data, stdout=subprocess.PIPE,
                         stderr=subprocess.DEVNULL, timeout=45)
    require(run.returncode in codes)
    return run.stdout.strip()


def aggregate(rows):
    if not rows:
        return {"verdict": "NOT_RUN", "databases": 0}
    scope, violations = Counter(), Counter()
    for row in rows:
        require(row["verdict"] in ("PASS", "FAIL"))
        scope.update(row["scope"])
        violations.update(row["violations"])
    return {"verdict": "PASS" if all(r["verdict"] == "PASS" for r in rows) else "FAIL",
            "databases": len(rows), "scope": scope, "violations": violations}


def schemas(query):
    rows = []
    sql = (ROOT / "check-installation-schema.sql").read_text()
    for row in query("""
        BEGIN READ ONLY;
        SELECT database_name, runtime_role, migration_role, owner_role
        FROM db_resources WHERE status='ready' ORDER BY id;
        COMMIT;
    """).splitlines():
        database, runtime, migration, owner = row.split("\t")
        require(re.fullmatch(r"miy_app_[a-z0-9_]+", database))
        require(all(re.fullmatch(r"[a-z0-9_]+", role) for role in (runtime, migration, owner)))
        rows.append(json.loads(query(sql, database, runtime_role=runtime,
                                     migration_role=migration, owner_role=owner)))
    return aggregate(rows)


# Request only the Docker fields under review. Do not request Config.Env,
# inspect full objects or write raw daemon results to logs.
APP_FIELDS = {
    "id": ".Id", "name": ".Name", "image": ".Image", "running": ".State.Running",
    "paused": ".State.Paused", "restarting": ".State.Restarting", "user": ".Config.User",
    "installation": '(index .Config.Labels "org.miy.installation")',
    "release": '(index .Config.Labels "org.miy.release")',
    "mounted": "(len .Mounts)", "ports": ".NetworkSettings.Ports",
}
for field in ("Privileged", "ReadonlyRootfs", "CapDrop", "CapAdd", "SecurityOpt",
              "Memory", "NanoCpus", "PidsLimit", "Tmpfs", "PidMode", "IpcMode",
              "UsernsMode", "PublishAllPorts", "Devices", "DeviceRequests", "DeviceCgroupRules"):
    APP_FIELDS[field] = ".HostConfig." + field
APP_FORMAT = "{" + ",".join(json.dumps(k) + ":{{json " + v + "}}" for k, v in APP_FIELDS.items()) + (
    ',"networks":"{{range .NetworkSettings.Networks}}{{.NetworkID}} {{end}}"}')
NETWORK_FORMAT = (
    '{"id":{{json .Id}},"name":{{json .Name}},"driver":{{json .Driver}},'
    '"installation":{{json (index .Labels "org.miy.installation")}},'
    '"peers":"{{range $id, $v := .Containers}}{{$id}} {{end}}"}')
DB_FORMAT = (
    '{"id":{{json .Id}},"networks":[{{range .NetworkSettings.Networks}}'
    '{"id":{{json .NetworkID}},"priority":{{json .GwPriority}},'
    '"alias":"{{range .Aliases}}{{if eq . "postgres"}}yes{{end}}{{end}}"},'
    '{{end}}null]}')


def docker(kind, template, names):
    # Pair records by label, not the order in which the Docker CLI prints them.
    require(names)
    records = command(["docker", kind, "inspect", "--format", template, *names]).splitlines()
    require(len(records) == len(names))
    return [json.loads(line) for line in records]


def runtime_checks(installation, release, image, app, network, db):
    ports = app["ports"] or {}
    listen = ports.get("8080/tcp") or []
    expected_network = network["id"]
    routes = [r for r in db["networks"] if r]
    own = [r for r in routes if r["id"] == expected_network]
    return {
        "names": app["name"] == "/miy-app-" + UUID(installation).hex
                 and network["name"] == "miy-runtime-" + UUID(installation).hex,
        "identity": app["installation"] == installation and app["release"] == release
                    and app["image"] == image and app["running"] and not app["paused"] and not app["restarting"],
        "user": app["user"] == "10001:10001" and not app["Privileged"] and not app["UsernsMode"],
        "capabilities": app["CapDrop"] == ["ALL"] and not app["CapAdd"]
                        and app["SecurityOpt"] == ["no-new-privileges"],
        "devices": not app["Devices"] and not app["DeviceRequests"] and not app["DeviceCgroupRules"],
        "namespaces": not app["PidMode"] and app["IpcMode"] == "private",
        "filesystem": app["ReadonlyRootfs"] and not app["mounted"]
                      and app["Tmpfs"] == {"/tmp": "rw,noexec,nosuid,size=16m"},
        "limits": app["Memory"] == 256 * 1024**2 and app["NanoCpus"] == 10**9 and app["PidsLimit"] == 128,
        "loopback": not app["PublishAllPorts"] and len(ports) == len(listen) == 1
                    and listen[0]["HostIp"] == "127.0.0.1" and 0 < int(listen[0]["HostPort"]) < 65536,
        "private_network": network["driver"] == "bridge" and network["installation"] == installation
                           and app["networks"].split() == [expected_network],
        "only_app_and_database": set(network["peers"].split()) == {db["id"], app["id"]},
        "database_route": len(own) == 1 and own[0]["alias"] == "yes"
                          and own[0]["priority"] < max(r["priority"] for r in routes),
    }


def runtimes(query, db):
    expected = {}
    for row in query("""
        BEGIN READ ONLY;
        SELECT i.id,i.release_id,i.runtime_container,COALESCE(i.runtime_local_image,i.runtime_image),
               (i.runtime_status='running' AND i.runtime_image=r.image_id AND i.app_id=r.app_id
                AND i.desired_state='running')::int
        FROM installations i LEFT JOIN releases r ON i.release_id=r.id
        WHERE i.desired_state='running' OR i.runtime_status='running' ORDER BY i.id;
        COMMIT;
    """).splitlines():
        uid, release, name, image, consistent = row.split("\t")
        key = UUID(uid).hex
        require(str(UUID(uid)) == uid and str(UUID(release)) == release and consistent == "1")
        require(name == "miy-app-" + key and re.fullmatch("sha256:[a-f0-9]{64}", image))
        require(uid not in expected)
        expected[uid] = (name, "miy-runtime-" + key, release, image)
    if not expected:
        return {"verdict": "NOT_RUN", "running": 0}
    violations = Counter()
    keys = list(expected)
    network_ids, app_ids = set(), set()
    for start in range(0, len(keys), 64):
        batch = keys[start:start+64]
        apps = {a["installation"]: a for a in docker("container", APP_FORMAT, [expected[i][0] for i in batch])}
        nets = {n["installation"]: n for n in docker("network", NETWORK_FORMAT, [expected[i][1] for i in batch])}
        require(set(batch) == apps.keys() == nets.keys())
        for uid in batch:
            _, _, release, image = expected[uid]
            app, network = apps[uid], nets[uid]
            app_ids.add(app["id"])
            network_ids.add(network["id"])
            checks = runtime_checks(uid, release, image, app, network, db)
            violations.update({k: int(not v) for k, v in checks.items()})
    violations["shared_objects"] = 2 * len(expected) - len(network_ids) - len(app_ids)
    return {"verdict": "FAIL" if any(violations.values()) else "PASS", "running": len(keys),
            "containers": len(app_ids), "networks": len(network_ids), "violations": violations}


def storage(query, artifacts, sample, verify):
    # Bounded sample, up to eight attached files per installation. Byte
    # verification requires the caller to name the owned installations.
    requested = set(map(str, sample))
    if len(requested) > 512:
        return {"verdict": "FAIL", "reason": "too_many_requested_installations"}
    if verify:
        require(len(requested) >= 2)
    rows = query("""
        BEGIN READ ONLY;
        SET LOCAL statement_timeout='20s';
        WITH ranked AS (
            SELECT installation_id, id, size, sha256,
              row_number() OVER (PARTITION BY installation_id ORDER BY id) AS rn
            FROM app_files WHERE status='attached'
                AND (:'ids'='' OR installation_id=ANY(string_to_array(:'ids',',')::uuid[]))
        ), candidates AS (
            SELECT installation_id, id::text, size, sha256, rn FROM ranked WHERE rn <= 8
            UNION ALL
            -- Include explicitly selected installations without attachments so
            -- an empty fixture is distinguishable from a wrong installation ID.
            SELECT i.id, 'empty', 0, '-', 1 FROM installations i
            WHERE :'ids' <> '' AND i.id=ANY(string_to_array(:'ids',',')::uuid[])
              AND NOT EXISTS (SELECT 1 FROM ranked WHERE installation_id=i.id)
        )
        SELECT installation_id,id,size,sha256 FROM candidates
        ORDER BY rn,installation_id LIMIT 512;
        COMMIT;
    """, ids=",".join(sorted(requested)))
    if requested:
        fields = [line.split("\t") for line in rows.splitlines()]
        require(all(len(row) == 4 for row in fields))
        require({row[0] for row in fields} == requested)
        empty = sum(row[1:] == ["empty", "0", "-"] for row in fields)
        if empty:
            # Never verify a different or smaller set than the one requested.
            return {"verdict": "FAIL" if verify else "NOT_RUN",
                    "reason": "selected_installations_without_attachments",
                    "selected": len(requested), "withoutAttachments": empty}
    args = [sys.executable, ROOT / "check-storage-isolation.py", "--artifacts", artifacts]
    if verify:
        args.append("--verify-bytes")
    return json.loads(command(args, rows, codes=(0, 1, 2)))


def check(args):
    wrapper = args.compose_wrapper
    container = os.environ["MIY_DATABASE_CONTAINER"]
    require(Path(os.environ["MIY_STATE_DIR"]).is_absolute())
    require(wrapper.is_absolute() and re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]+", container))
    db, = docker("container", DB_FORMAT, [container])
    require(db["id"] == command([wrapper, "ps", "-q", "postgres"]))

    def query(sql, database="miy_core", **params):
        argv = [wrapper, "exec", "-T", "postgres", "psql", "-X", "-qAt", "-F", "\t",
                "-v", "ON_ERROR_STOP=1", "-U", "postgres", "-d", database]
        for key, value in params.items():
            argv.extend(["-v", key + "=" + value])
        return command(argv, sql)

    checks = {
        "catalog": lambda: json.loads(query((ROOT / "check-database-isolation.sql").read_text())),
        "schemas": lambda: schemas(query),
        "runtimes": lambda: runtimes(query, db),
        "storage": lambda: storage(query, Path(os.environ["MIY_STATE_DIR"]) / "artifacts",
                                   args.installation, args.verify_bytes),
    }
    results = {}
    for key, run in checks.items():
        try:
            result = run()
            require(result["verdict"] in EXITS)
            results[key] = result
        except (OSError, ValueError, TypeError, KeyError, subprocess.SubprocessError):
            results[key] = {"verdict": "FAIL", "reason": "check_or_metadata_invalid"}
    if results["catalog"].get("scope", {}).get("ready_databases") != results["schemas"].get("databases"):
        results["snapshot"] = {"verdict": "FAIL", "reason": "database_count_mismatch"}
    verdicts = {r["verdict"] for r in results.values()}
    verdict = "FAIL" if "FAIL" in verdicts else "NOT_RUN" if "NOT_RUN" in verdicts else "PASS"
    return {"verdict": verdict, "checks": results}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compose-wrapper", type=Path, required=True)
    parser.add_argument("--installation", action="append", type=UUID, default=[],
                        help="Restrict attachment sampling to these owned installations")
    parser.add_argument("--verify-bytes", action="store_true")
    options = parser.parse_args()
    if options.verify_bytes and len(set(options.installation)) < 2:
        parser.error("byte checks require at least two distinct --installation values")
    try:
        result = check(options)
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError):
        result = {"verdict": "FAIL", "reason": "installation_or_database_mismatch"}
    print(json.dumps(result, sort_keys=True))
    sys.exit(EXITS[result["verdict"]])
