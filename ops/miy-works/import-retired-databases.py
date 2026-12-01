#!/usr/bin/env python3
"""Register retired database dumps from exact operator-owned retirement manifests."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import uuid

import database_archive as archive


def inventory(root):
    archive.check(root.is_dir() and not root.is_symlink(), "retirement_directory_missing")
    records = {}
    for manifest in sorted(root.glob("*/manifest.json")):
        archive.check(not manifest.parent.is_symlink() and not manifest.is_symlink(), "invalid_manifest")
        for row in json.loads(manifest.read_text())["installations"]:
            installation = str(uuid.UUID(row["id"]))
            db = row["database_name"]
            # This host's pre-registry retirement manifests used the installation UUID as the physical ID.
            archive.check(db == "miy_app_" + uuid.UUID(installation).hex, "retirement_identity_mismatch")
            key, environment = row["app_id"], row["environment"]
            archive.check(isinstance(key, str) and re.fullmatch("[a-z][a-z0-9-]{0,47}", key)
                          and environment in {"dev", "prod"}, "invalid_retirement_scope")
            source = manifest.parent / (db + ".dump")
            expected = (installation, key, environment, source, archive.sha(source))
            archive.check(db not in records, "duplicate_retirement_identity")
            records[db] = expected
    return records


def checked_state(c, core, rid, db, key, env, digest):
    existing = archive.sql(c, f"SELECT COALESCE((SELECT CASE WHEN app_instance_id IS NULL AND "
        f"app_key='{key}' AND environment='{env}' AND installation_id='{rid}' AND database_name='{db}' "
        f"AND import_sha256='{digest}' THEN 'known' ELSE 'mismatch' END FROM database_archives "
        f"WHERE resource_id='{rid}'),'new')", core)
    archive.check(existing in {"known","new"}, "ledger_mismatch")
    conflict = archive.sql(c, f"SELECT EXISTS(SELECT FROM db_resources WHERE id='{rid}' OR database_name='{db}' "
        f"OR installation_id='{rid}') OR EXISTS(SELECT FROM installations WHERE id='{rid}')",core)
    archive.check(conflict == "f", "current_registration_conflict")
    oid = archive.sql(c, f"SELECT oid::bigint FROM pg_database WHERE datname='{db}'")
    if oid:
        archive.prove_owned(c, db, uuid.UUID(rid).hex)
        archive.prove_quiescent(c, db, uuid.UUID(rid).hex)
    return existing, int(oid) if oid else None


def import_all(args):
    records = inventory(args.archive_root)
    if args.files_only:
        return {"manifestEntries":len(records),"filesChecked":len(records)}
    c = os.environ["MIY_DATABASE_CONTAINER"]
    core = args.core_database
    archive.check(re.fullmatch("[a-z][a-z0-9_]{0,62}", core), "invalid_core_database")
    counts = {"manifestEntries":len(records),"existing":0,"ready":0,"withoutPhysicalDatabase":0,"imported":0}
    folder = Path(os.environ["MIY_STATE_DIR"]) / "database-archives"
    service_owner = folder.parent.stat()
    if args.apply:
        folder.mkdir(mode=0o700,exist_ok=True)
        archive.check(folder.is_dir() and not folder.is_symlink(), "invalid_archive_directory")
        if os.geteuid() == 0:
            os.chown(folder,service_owner.st_uid,service_owner.st_gid)
    for db,(rid,key,env,path,digest) in records.items():
        known,oid=checked_state(c,core,rid,db,key,env,digest)
        counts["withoutPhysicalDatabase"] += oid is None
        if known == "known":
            counts["existing"] += 1
            continue
        counts["ready"] += 1
        if not args.apply:
            continue
        # Only verified bytes enter the durable archive registry. The source stays untouched.
        with tempfile.NamedTemporaryFile(dir=folder,prefix=".import-") as temp, path.open("rb") as stream:
            shutil.copyfileobj(stream,temp,length=1024*1024)
            temp.flush()
            os.fsync(temp.fileno())
            source = Path(temp.name)
            archive.check(archive.sha(source)==digest,"archive_digest_changed")
            archive.verify(c,source,uuid.UUID(rid).hex)
            if os.geteuid()==0: os.fchown(temp.fileno(),service_owner.st_uid,service_owner.st_gid)
            destination = folder/(digest+".dump")
            try:
                os.link(source,destination)
            except FileExistsError:
                pass
            archive.check(archive.sha(destination)==digest, "archive_digest_changed")
            fd=os.open(folder,os.O_DIRECTORY|os.O_RDONLY)
            try: os.fsync(fd)
            finally: os.close(fd)
        # Serialize with lifecycle actions and refuse a source that has reappeared in the live registry.
        oid_clause = f"oid::bigint={oid}" if oid is not None else "true"
        physical = f"EXISTS(SELECT FROM pg_database WHERE datname='{db}' AND {oid_clause})"
        if oid is None: physical="NOT "+physical
        status = "archived" if oid else "purged"
        result=archive.sql(c,f"""BEGIN;
            LOCK TABLE db_resources, installations IN SHARE MODE;
            SELECT pg_advisory_xact_lock(hashtextextended('database-archive:{rid}',0));
            INSERT INTO database_archives(resource_id,app_key,environment,installation_id,database_name,
                physical_oid,state,sha256,import_sha256,verified_at,reason)
            SELECT '{rid}','{key}','{env}','{rid}','{db}',{oid or 'NULL'},'{status}','{digest}','{digest}',
                   clock_timestamp(),'Verified historical retirement manifest'
            WHERE NOT EXISTS(SELECT FROM db_resources WHERE id='{rid}' OR database_name='{db}' OR installation_id='{rid}')
              AND NOT EXISTS(SELECT FROM installations WHERE id='{rid}') AND {physical}
            ON CONFLICT DO NOTHING RETURNING resource_id;
            COMMIT;""",core)
        if result.strip() != rid:
            current,_ = checked_state(c,core,rid,db,key,env,digest)
            archive.check(current=="known","inventory_changed")
        else:
            counts["imported"] += 1
    return counts


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive-root",type=Path,default=Path("/srv/miy-backups/retired-apps"))
    parser.add_argument("--core-database",default="miy_core")
    mode=parser.add_mutually_exclusive_group()
    mode.add_argument("--apply",action="store_true",help="verify restores and register files in the private core archive ledger")
    mode.add_argument("--files-only",action="store_true",help="check manifest/UUID/file matches without contacting PostgreSQL")
    try:
        print(json.dumps(import_all(parser.parse_args())))
    except (ValueError,KeyError,OSError,subprocess.SubprocessError) as error:
        code=str(error)
        print(json.dumps({"error":code if re.fullmatch("[a-z_]+",code) else "retirement_import_failed"}))
        sys.exit(1)
