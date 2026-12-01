"""Private worker helper for a single validated MIY application database.

The worker supplies the immutable resource ID and the observed PostgreSQL OID.
No SQL, connection string, filename or upstream host comes from a browser.
"""
import contextlib
from datetime import datetime, timedelta, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import uuid


def check(ok, code):
    if not ok:
        raise ValueError(code)


def run(args, *, data=None, stdin=None, stdout=subprocess.PIPE):
    return subprocess.run(args, input=data, stdin=stdin, stdout=stdout, stderr=subprocess.DEVNULL,
                          check=True, timeout=1800).stdout


def sql(container, query, db="postgres"):
    return run(["docker", "exec", "-i", container, "psql", "-XqAt", "-v", "ON_ERROR_STOP=1",
                "-U", "postgres", "-d", db], data=(query + "\n").encode()).decode().strip()


def safe_digest(value):
    check(re.fullmatch("[0-9a-f]{64}", value or ""), "invalid_archive_digest")
    return value


def sha(path):
    check(path.is_file() and not path.is_symlink(), "archive_not_found")
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def require_identity(c, db, oid):
    actual = sql(c, f"SELECT oid::bigint FROM pg_database WHERE datname='{db}'")
    check(actual == (str(oid) if oid else ""), "database_identity_changed")


def prove_owned(c, db, suffix):
    check(sql(c,f"SELECT datdba=(SELECT oid FROM pg_catalog.pg_roles WHERE rolname=current_user)"
                f" FROM pg_catalog.pg_database WHERE datname='{db}'")=="t","database_owner_mismatch")
    check(sql(c,f"SELECT nspowner=(SELECT oid FROM pg_catalog.pg_roles WHERE rolname='miy_o_{suffix}')"
                " FROM pg_catalog.pg_namespace WHERE nspname='app'",db)=="t","database_owner_mismatch")


def prove_quiescent(c, db, suffix):
    check(sql(c, f"SELECT NOT EXISTS(SELECT FROM pg_stat_activity WHERE datname='{db}')") == "t",
          "database_in_use")
    check(sql(c, f"SELECT count(*)=3 AND NOT bool_or(rolcanlogin OR rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls) FROM pg_roles "
                 f"WHERE rolname IN ('miy_o_{suffix}','miy_m_{suffix}','miy_r_{suffix}')") == "t",
          "roles_not_quarantined")

    if not sql(c,f"SELECT oid FROM pg_database WHERE datname='{db}'"):
        return
    check(sql(c,f"SELECT NOT EXISTS(SELECT FROM pg_roles WHERE rolcanlogin AND NOT rolsuper "
                f"AND (has_database_privilege(oid,'{db}','CONNECT') OR pg_has_role(oid,'miy_o_{suffix}','MEMBER') "
                f"OR pg_has_role(oid,'miy_r_{suffix}','MEMBER')))")=="t","database_access_not_quarantined")


def cleanup_backup_login(c, suffix):
    role = "miy_backup_" + suffix
    marker = "miy-backup-role-" + suffix
    existing = sql(c, f"SELECT coalesce(shobj_description(oid,'pg_authid'),'other') FROM pg_roles WHERE rolname='{role}'")
    if not existing:
        return
    check(existing == marker, "backup_role_mismatch")
    check(sql(c,f"SELECT NOT EXISTS(SELECT FROM pg_stat_activity WHERE usename='{role}')")=="t","backup_session_in_use")
    # An interrupted capture or staging restore may have left a scoped grant.
    for db in ["miy_app_"+suffix, "miy_restore_"+suffix]:
        if sql(c,f"SELECT oid FROM pg_database WHERE datname='{db}'"):
            sql(c,f"REVOKE CONNECT ON DATABASE {db} FROM {role}")
    sql(c,f"DROP ROLE {role}")


@contextlib.contextmanager
def backup_login(c, suffix, db):
    # Authenticate the tool as an app-scoped non-superuser, including its session user.
    role = "miy_backup_" + suffix
    password = secrets.token_hex(32)
    expiry = (datetime.now(timezone.utc)+timedelta(minutes=35)).isoformat()
    cleanup_backup_login(c,suffix)
    sql(c, f"BEGIN; CREATE ROLE {role} LOGIN PASSWORD '{password}' VALID UNTIL '{expiry}' NOSUPERUSER NOCREATEDB NOCREATEROLE; "
           f"COMMENT ON ROLE {role} IS 'miy-backup-role-{suffix}'; "
           f"GRANT miy_o_{suffix} TO {role}; GRANT CONNECT ON DATABASE {db} TO {role}; COMMIT")
    try:
        yield role, password
    finally:
        cleanup_backup_login(c,suffix)


def authenticated(c, role, password, command, extra, *, outgoing=None, incoming=None):
    # Only the generated password line and archive bytes pass through stdin.
    args = ["docker", "exec", "-i", c, "sh", "-c",
            'IFS= read -r PGPASSWORD && export PGPASSWORD && exec "$@"', "db-tool",
            command, "-h", "127.0.0.1", "-U", role, *extra]
    with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=outgoing or subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL) as child:
        try:
            child.stdin.write((password + "\n").encode())
            if incoming:
                shutil.copyfileobj(incoming, child.stdin, length=1024*1024)
            child.stdin.close()
            check(child.wait(timeout=1800) == 0, "archive_tool_failed")
        finally:
            if child.poll() is None:
                child.kill()


def verify(c, path, suffix):
    # Restore on a fresh, isolated PostgreSQL of the exact running server image.
    image = run(["docker", "inspect", "--format", "{{.Image}}", c]).decode().strip()
    check(re.fullmatch(r"sha256:[0-9a-f]{64}", image), "invalid_database_image")
    name = "miy-archive-verify-" + uuid.uuid4().hex
    label = "org.miy.database-archive-verification=" + name
    run(["docker", "run", "-d", "--rm", "--name", name, "--label", label,
         "--network", "none", "--pids-limit", "128", "--memory", "768m", "--cpus", "1",
         "--log-driver", "none", "--env", "POSTGRES_HOST_AUTH_METHOD=trust", "--entrypoint", "sh", image,
         "-c", 'pid=$$; (sleep 2000; kill -TERM "$pid") & exec docker-entrypoint.sh postgres'])
    try:
        for _ in range(120):
            ready = subprocess.run(["docker", "exec", name, "pg_isready", "-h", "127.0.0.1"],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            if ready.returncode == 0:
                break
            time.sleep(.25)
        else:
            raise ValueError("restore_verification_unavailable")
        for role in [f"miy_o_{suffix}", f"miy_m_{suffix}", f"miy_r_{suffix}"]:
            sql(name,f"CREATE ROLE {role} NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE")
        sql(name, f"CREATE ROLE miy_check LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE; GRANT miy_o_{suffix} TO miy_check")
        sql(name, f"CREATE DATABASE miy_check OWNER miy_o_{suffix}")
        with path.open("rb") as source:
            run(["docker", "exec", "-i", name, "pg_restore", "-U", "miy_check", "-d", "miy_check",
                 "--role",f"miy_o_{suffix}", "--no-owner", "--exit-on-error", "--single-transaction"],
                stdin=source, stdout=subprocess.DEVNULL)
        check(sql(name, "SELECT EXISTS (SELECT FROM pg_namespace WHERE nspname='app')", "miy_check")=="t",
              "archive_app_schema_missing")
    finally:
        if run(["docker", "inspect", "--format", '{{index .Config.Labels "org.miy.database-archive-verification"}}', name]).decode().strip()==name:
            run(["docker", "rm", "-f", "-v", name])


def archive(c, db, suffix, oid, folder):
    require_identity(c, db, oid)
    prove_owned(c,db,suffix)
    check(sql(c, f"SELECT NOT EXISTS(SELECT FROM pg_stat_activity WHERE datname='{db}')")=="t", "database_in_use")
    sql(c, f"ALTER ROLE miy_m_{suffix} NOLOGIN; ALTER ROLE miy_r_{suffix} NOLOGIN")
    prove_quiescent(c, db, suffix)
    with tempfile.NamedTemporaryFile(dir=folder, prefix=".capture-") as target:
        with backup_login(c, suffix, db) as (role, password):
            authenticated(c, role, password, "pg_dump", ["-Fc","--no-owner","-d",db],outgoing=target)
        target.flush()
        os.fsync(target.fileno())
        path = Path(target.name)
        digest = sha(path)
        verify(c,path,suffix)
        final = folder / (digest + ".dump")
        if not final.exists():
            os.link(path,final)
        check(sha(final)==digest,"archive_digest_changed")
        fd=os.open(folder,os.O_RDONLY|os.O_DIRECTORY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)
    return {"digest":digest,"oid":oid}


def restore(c, db, suffix, oid, archive_path, digest, tracked):
    # A retained database can be reactivated in-place once the same physical
    # database, unchanged archive, inactive connections and roles are confirmed.
    if oid:
        require_identity(c,db,oid)
        prove_owned(c,db,suffix)
        prove_quiescent(c,db,suffix)
    else:
        staging="miy_restore_"+suffix
        marker="miy-restore-"+suffix+"-"+safe_digest(digest)
        def ownership(name):
            return sql(c,f"SELECT coalesce(shobj_description(oid,'pg_database'),'other') FROM pg_database WHERE datname='{name}'")
        existing=ownership(db)
        if existing:
            check(existing==marker,"database_identity_changed")
            prove_quiescent(c,db,suffix)
            return {"oid":int(sql(c,f"SELECT oid::bigint FROM pg_database WHERE datname='{db}'"))}
        roles = [f"miy_{prefix}_{suffix}" for prefix in ("o","m","r")]
        for role in roles:
            exists=sql(c,f"SELECT EXISTS(SELECT FROM pg_roles WHERE rolname='{role}')")=="t"
            if not exists:
                check(not tracked,"registered_roles_missing")
                sql(c,f"CREATE ROLE {role} NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION")
        if tracked:
            # Restore a verified archive after external loss of the live database.
            # The registry still owns these scoped roles and the runtime lane is held.
            sql(c,f"ALTER ROLE miy_m_{suffix} NOLOGIN; ALTER ROLE miy_r_{suffix} NOLOGIN")
        prove_quiescent(c,db,suffix)
        staged=ownership(staging)
        if staged:
            check(staged==marker,"restore_staging_exists")
            sql(c,f"DROP DATABASE {staging}")
        sql(c,f"CREATE DATABASE {staging} OWNER miy_o_{suffix} ALLOW_CONNECTIONS false")
        try:
            sql(c,f"COMMENT ON DATABASE {staging} IS '{marker}'")
            sql(c,f"REVOKE ALL ON DATABASE {staging} FROM PUBLIC; "
                  f"ALTER DATABASE {staging} ALLOW_CONNECTIONS true")
            with backup_login(c,suffix,staging) as (role,password), archive_path.open("rb") as source:
                authenticated(c,role,password,"pg_restore",
                              ["-d",staging,"--role","miy_o_"+suffix,"--no-owner",
                               "--exit-on-error","--single-transaction"],incoming=source)
            # Restore the exact object/default ACLs from the dump. In particular a
            # migration may intentionally have revoked runtime access to a table.
            sql(c,"REVOKE ALL ON SCHEMA public FROM PUBLIC",staging)
            sql(c,f"ALTER DATABASE {staging} OWNER TO postgres; "
                  f"GRANT CONNECT ON DATABASE {staging} TO miy_m_{suffix},miy_r_{suffix}; "
                  f"ALTER ROLE miy_m_{suffix} IN DATABASE {staging} SET search_path=app; "
                  f"ALTER ROLE miy_r_{suffix} IN DATABASE {staging} SET search_path=app")
            sql(c,f"ALTER DATABASE {staging} RENAME TO {db}")
        except BaseException:
            sql(c,f"DROP DATABASE IF EXISTS {staging}")
            raise
    return {"oid":int(sql(c,f"SELECT oid::bigint FROM pg_database WHERE datname='{db}'"))}


def main():
    os.umask(0o077)
    op, raw, raw_oid, digest, setting = sys.argv[1:]
    suffix=uuid.UUID(raw).hex
    oid=int(raw_oid) or None
    c=os.environ["MIY_DATABASE_CONTAINER"]
    check(re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]{0,126}",c),"invalid_database_container")
    folder=Path(os.environ["MIY_STATE_DIR"])/"database-archives"
    folder.mkdir(mode=0o700,exist_ok=True)
    check(not folder.is_symlink() and folder.is_dir(),"invalid_archive_directory")
    db="miy_app_"+suffix
    if op in ("archive","restore","purge","retire_roles","activate"):
        cleanup_backup_login(c,suffix)
    if op=="retire_roles":
        require_identity(c,db,None)
        check(sql(c,f"SELECT NOT EXISTS(SELECT FROM pg_roles WHERE rolname IN ('miy_o_{suffix}','miy_m_{suffix}','miy_r_{suffix}') AND (rolcanlogin OR rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls))")=="t","roles_not_quarantined")
        sql(c,f"DROP ROLE IF EXISTS miy_r_{suffix},miy_m_{suffix},miy_o_{suffix}")
        return {"retired":True}
    if op=="archive":
        return archive(c,db,suffix,oid,folder)
    if op=="activate":
        check(oid is not None,"database_identity_changed")
        require_identity(c,db,oid)
        prove_owned(c,db,suffix)
        check(digest in ("","m","r","mr"),"invalid_login_policy")
        check(sql(c,f"SELECT count(*)=3 AND NOT bool_or(rolsuper OR rolcreaterole OR rolcreatedb OR rolreplication OR rolbypassrls) FROM pg_roles WHERE rolname IN ('miy_m_{suffix}','miy_r_{suffix}','miy_o_{suffix}')")=="t","database_owner_mismatch")
        privileges=[f"ALTER ROLE miy_{kind}_{suffix} {'LOGIN' if kind in digest else 'NOLOGIN'}" for kind in ("m","r")]
        sql(c,"BEGIN; "+"; ".join(privileges)+"; COMMIT")
        return {"oid":oid}
    path=folder/(safe_digest(digest)+".dump")
    check(sha(path)==digest,"archive_digest_changed")
    verify(c,path,suffix)
    if op=="verify": return {"digest":digest}
    if op=="restore": return restore(c,db,suffix,oid,path,digest,setting=="activate")
    check(op=="purge","invalid_archive_operation")
    # Rename out of the live namespace first. Re-read its immutable catalog OID
    # before DROP, including when a worker resumes between the two DDL steps.
    staging="miy_purge_"+suffix
    def physical(name):
        value=sql(c,f"SELECT oid::bigint FROM pg_catalog.pg_database WHERE datname='{name}'")
        return int(value) if value else None
    original, staged = physical(db),physical(staging)
    if original:
        check(original==oid and staged is None,"database_identity_changed")
        prove_owned(c,db,suffix)
        prove_quiescent(c,db,suffix)
        sql(c,f"ALTER DATABASE {db} RENAME TO {staging}")
        staged=physical(staging)
    if staged:
        check(staged==oid,"database_identity_changed")
        prove_owned(c,staging,suffix)
        prove_quiescent(c,staging,suffix)
        sql(c,f"DROP DATABASE {staging}")
    return {"digest":digest}


if __name__=="__main__":
    try:
        print(json.dumps(main()))
    except (OSError, ValueError, subprocess.SubprocessError, KeyError) as exc:
        # Neither subprocess output nor connection details are suitable for a job record.
        print(json.dumps({"error":str(exc) if isinstance(exc,ValueError) and re.fullmatch(r"[a-z_]+",str(exc)) else "archive_operation_failed"}))
        sys.exit(1)
