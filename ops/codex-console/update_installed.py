#!/usr/bin/env python3
"""Stage or update one site's web console independently of personal CLI profiles."""

import argparse
import contextlib
import fcntl
import gzip
import hashlib
import http.client
import json
import os
import re
import shutil
import sqlite3
import stat
import subprocess
import tarfile
import tempfile
import time
import tomllib
import uuid
from pathlib import Path
from urllib.parse import urlsplit

from render_nginx import render_nginx
from site_profile import load_profile, require_root_profile

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
SERVICE = Path("/opt/miy-codex/service")
TOOLS = Path("/opt/miy-codex/tools")
ARCHIVES = Path("/opt/miy-codex/archives")
SITE = Path("/var/www/miy-codex")
NGINX = Path("/etc/nginx/conf.d/miy-codex.conf")
CONFIG = Path("/etc/miy-codex/config.json")
WEB = "miy-codex-web.service"
RUNTIME = "miy-codex-runtime.service"
PYTHON = ("runtime.py", "delivery.py", "sandbox.py", "hosted.py", "readiness.py")
DBS = (Path("/var/lib/miy-codex/console.db"), Path("/var/lib/miy-codex-web/browser.db"))
HEX = re.compile(r"[0-9a-f]{64}")
BUNDLE = re.compile(r"\d+\.\d+\.\d+")


def need(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def command(args):
    subprocess.run(args, check=True, stdout=subprocess.DEVNULL)


def write_json(path, value):
    path.write_text(json.dumps(value, sort_keys=True, indent=2) + "\n")


def targets(metadata, *, rollback=False):
    files = {
        "gateway": SERVICE / "miy-codex-console",
        "client": TOOLS / "miy",
        "preview_bridge.py": TOOLS / "preview_bridge.py",
        "nginx.conf": NGINX,
        "index.html": SITE / "index.html",
        "artifact-preview.html": SITE / "artifact-preview.html",
        "package": ARCHIVES / (metadata["packageHash"] + ".tar.gz"),
        **{name: SERVICE / name for name in PYTHON},
    }
    if rollback and "readiness.py" not in metadata["files"]:
        # Older releases predate this module. New deployment candidates still require it.
        del files["readiness.py"]
    for key in metadata["files"]:
        if key.startswith("assets/"):
            parts = key.split("/")
            need(
                all(
                    re.fullmatch(r"[A-Za-z0-9_@.+=-]+", part)
                    and part not in (".", "..")
                    for part in parts
                ),
                "invalid web asset name",
            )
            files[key] = SITE.joinpath(*parts)
    need(set(metadata["files"]) == set(files), "incomplete release files")
    return files


def stage_release(args, profile):
    stage = args.stage.resolve()
    payload = stage / "payload"
    payload.mkdir(parents=True, exist_ok=True)
    # Identify the compiled client without selecting a personal server context.
    with tempfile.TemporaryDirectory(dir=stage) as tmp:
        root = Path(tmp)
        result = subprocess.run(
            [
                str(args.client.resolve()),
                "--output",
                "json",
                "--no-input",
                "app",
                "init",
                str(root / "app"),
                "--id",
                "web-release-check",
                "--name",
                "Build check",
                "--url",
                "https://portal.example.invalid",
            ],
            capture_output=True,
            env={**os.environ, "MIY_CONFIG_DIR": str(root / "config")},
            check=True,
        )
        identity = json.loads(result.stdout)["data"]
        cli, bundle = identity["cliVersion"], identity["bundleVersion"]
    need(
        cli
        == tomllib.loads((REPO / "crates/miy/Cargo.toml").read_text())["package"][
            "version"
        ],
        "CLI source version mismatch",
    )
    bundle_source = re.search(
        r'pub const VERSION: &str = "([0-9.]+)"',
        (REPO / "crates/miy/src/bundle.rs").read_text(),
    )
    need(bundle_source and bundle == bundle_source[1], "SDK source version mismatch")
    help_text = subprocess.check_output(
        [str(args.client.resolve()), "--help"], text=True
    )
    need(
        not re.search(r"^  (serve|worker)\s", help_text, re.M),
        "a CLI-only binary is required",
    )
    sources = {
        "gateway": args.gateway,
        "client": args.client,
        "preview_bridge.py": HERE / "preview_bridge.py",
        "index.html": args.web / "index.html",
        "artifact-preview.html": args.web / "artifact-preview.html",
        **{name: HERE / name for name in PYTHON},
    }
    sources.update(
        {
            p.relative_to(args.web).as_posix(): p
            for p in (args.web / "assets").rglob("*")
            if p.is_file()
        }
    )
    need(
        any(k.endswith(".js") and k.startswith("assets/") for k in sources),
        "missing compiled JS",
    )
    for key, src in sources.items():
        need(
            not src.is_symlink() and src.is_file(),
            "unexpected symbolic link in release",
        )
        target = payload / key
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, target)
    (payload / "nginx.conf").write_text(render_nginx(profile))
    # Private recovery archive for this SDK. Never publish it to the public CLI channel.
    with (payload / "package").open("wb") as out, gzip.GzipFile(
        fileobj=out, mode="wb", mtime=0
    ) as gz, tarfile.open(fileobj=gz, mode="w|") as tar:
        entry = tarfile.TarInfo("miy")
        entry.size = (payload / "client").stat().st_size
        entry.mode = 0o755
        with (payload / "client").open("rb") as f:
            tar.addfile(entry, f)
    hashes = {key: digest(payload / key) for key in (*sources, "nginx.conf", "package")}
    metadata = {
        "cli": cli,
        "bundle": bundle,
        "files": hashes,
        "packageHash": hashes["package"],
        "commit": subprocess.check_output(
            ["git", "-C", str(REPO), "rev-parse", "HEAD"], text=True
        ).strip(),
        "hasWorkingTreeChanges": bool(
            subprocess.check_output(
                [
                    "git", "-C", str(REPO), "status", "--porcelain", "--",
                    "crates", "ops/codex-console", "packages/site-brand", "templates", "web/codex-console",
                ]
            ).strip()
        ),
    }
    targets(metadata)
    write_json(stage / "web-release.json", metadata)
    print(
        json.dumps(
            {
                "stage": str(stage),
                "cli": cli,
                "bundle": bundle,
                "clientSha256": hashes["client"],
                "gatewaySha256": hashes["gateway"],
                "files": len(hashes),
            }
        )
    )


def metadata(file, *, rollback=False):
    result = json.loads(file.read_bytes())
    need(
        BUNDLE.fullmatch(result["cli"]) and BUNDLE.fullmatch(result["bundle"]),
        "invalid release versions",
    )
    need(HEX.fullmatch(result["packageHash"]), "invalid CLI archive identity")
    need(
        result["packageHash"] == result["files"]["package"],
        "CLI archive manifest mismatch",
    )
    for key in targets(result, rollback=rollback):
        need(HEX.fullmatch(result["files"][key]), "invalid file checksum")
    return result


def manifest(stage):
    result = metadata(stage / "web-release.json")
    for key, path in targets(result).items():
        expected = result["files"][key]
        need(
            HEX.fullmatch(expected) and digest(stage / "payload" / key) == expected,
            "release checksum mismatch",
        )
        if key.startswith("assets/") and path.exists():
            need(digest(path) == expected, "a versioned asset has conflicting content")
    return result


def verify_site(meta, profile):
    expected = hashlib.sha256(render_nginx(profile).encode()).hexdigest()
    need(
        meta["files"]["nginx.conf"] == expected,
        "staged Nginx configuration does not match this site profile",
    )


def verify_installed(profile):
    config = json.loads(CONFIG.read_bytes())
    for key in ("origin", "portal", "issuer", "local_owner", "owner_email"):
        need(config.get(key) == profile[key], "installed configuration does not match this site profile")
    if "dev_origin" in config:
        need(
            config["dev_origin"] == profile["dev_origin"],
            "installed development portal does not match this site profile",
        )


def db_read(path):
    return sqlite3.connect("file:" + str(path) + "?mode=ro", uri=True, timeout=10)


def activity():
    with contextlib.closing(db_read(DBS[0])) as db:
        busy = db.execute(
            "SELECT count(*) FROM room WHERE status IN ('running','starting','waiting')"
        ).fetchone()[0]
        previews = (
            db.execute(
                "SELECT count(*) FROM workspace_preview WHERE state IN ('starting','ready','stopping')"
            ).fetchone()[0]
            if db.execute(
                "SELECT 1 FROM sqlite_master WHERE name='workspace_preview'"
            ).fetchone()
            else 0
        )
    with contextlib.closing(db_read(DBS[1])) as db:
        logins = db.execute(
            "SELECT count(*) FROM sessions WHERE expires>unixepoch()"
        ).fetchone()[0]
    return {"busyRooms": busy, "activePreviews": previews, "activeLogins": logins}


def idle():
    state = activity()
    need(
        not (state["busyRooms"] or state["activePreviews"]),
        "a turn or preview is active; retry after it ends",
    )
    return state


def protected(profile):
    # Configuration and personal CLI must stay byte-identical across a web update.
    paths = [CONFIG, CONFIG.with_name("allow.json")]
    if personal := profile.get("personal_client"):
        paths.append(Path(personal))
    return {str(path): digest(path) for path in paths}


def catalog_entry(meta):
    return {
        "version": [int(n) for n in meta["cli"].split(".")],
        "sha256": meta["packageHash"],
        "binary": meta["files"]["client"],
    }


def atomic(src, dst, expected, mode, owner=None):
    if dst.is_relative_to(SITE / "assets"):
        parent = SITE
        for part in dst.parent.relative_to(SITE).parts:
            parent = parent / part
            if not parent.exists():
                parent.mkdir()
                parent.chmod(0o755)
    need(dst.parent.is_dir(), "missing installation directory")
    with tempfile.NamedTemporaryFile(
        dir=dst.parent, prefix=".miy-web-", delete=False
    ) as out:
        temp = Path(out.name)
        try:
            with src.open("rb") as data:
                shutil.copyfileobj(data, out)
            out.flush()
            os.fsync(out.fileno())
            need(digest(temp) == expected, "source changed during installation")
            os.fchmod(out.fileno(), mode)
            if owner:
                os.fchown(out.fileno(), *owner)
            os.replace(temp, dst)
        finally:
            temp.unlink(missing_ok=True)


def backup(stage, directory, meta):
    directory.mkdir(mode=0o700)
    need(
        directory.stat().st_uid == os.geteuid()
        and stat.S_IMODE(directory.stat().st_mode) == 0o700,
        "private rollback directory required",
    )
    saved = {}
    for key, dest in {
        **targets(meta),
        "archives-index": ARCHIVES / "index.json",
    }.items():
        if key.startswith("assets/"):
            # Existing content hashes never change. Both bundles can serve old tabs after rollback.
            continue
        saved[key] = None
        if dest.exists():
            info = dest.stat()
            copy = directory / key
            shutil.copyfile(dest, copy)
            saved[key] = [
                digest(copy),
                stat.S_IMODE(info.st_mode),
                info.st_uid,
                info.st_gid,
            ]
    for src in DBS:
        with contextlib.closing(db_read(src)) as db, contextlib.closing(
            sqlite3.connect(directory / src.name)
        ) as snapshot:
            db.backup(snapshot)
            need(
                snapshot.execute("PRAGMA quick_check").fetchone() == ("ok",),
                "SQLite snapshot check failed",
            )
    shutil.copyfile(stage / "web-release.json", directory / "applied-release.json")
    write_json(
        directory / "rollback.json",
        {"saved": saved, "release": digest(directory / "applied-release.json")},
    )


def verify_restore(directory, meta):
    receipt = json.loads((directory / "rollback.json").read_bytes())
    need(
        receipt["release"] == digest(directory / "applied-release.json"),
        "wrong release for rollback",
    )
    paths = {**targets(meta, rollback=True), "archives-index": ARCHIVES / "index.json"}
    for key, old in receipt["saved"].items():
        path = paths[key]
        if not path.exists():
            continue
        current = digest(path)
        if old and old[0] == current or meta["files"].get(key) == current:
            continue
        if key == "archives-index" and old:
            before = json.loads((directory / key).read_bytes())
            previous = before.get(meta["bundle"])
            if not previous or previous["binary"] != meta["files"]["client"]:
                before[meta["bundle"]] = catalog_entry(meta)
            if json.loads(path.read_bytes()) == before:
                continue
        raise ValueError("installed web release has newer changes; rollback refused")


def restore(directory, meta):
    receipt = json.loads((directory / "rollback.json").read_bytes())
    need(
        receipt["release"] == digest(directory / "applied-release.json"),
        "wrong release for rollback",
    )
    paths = {**targets(meta, rollback=True), "archives-index": ARCHIVES / "index.json"}
    for key, old in receipt["saved"].items():
        dest = paths[key]
        if old is None:
            if dest.is_file() and digest(dest) == meta["files"].get(key):
                dest.unlink()
        else:
            atomic(directory / key, dest, old[0], old[1], old[2:])
    # Schema additions are compatible. Current workspace and browser sessions stay intact.
    command(["nginx", "-t"])
    command(["systemctl", "start", RUNTIME, WEB])
    command(["systemctl", "reload", "nginx"])


def health(profile):
    origin = profile["origin"]
    host = urlsplit(origin).netloc
    preview = f"preview-{uuid.uuid4().hex}.{profile['preview_domain']}"

    def call(host, method, path, body=None, headers=None):
        conn = http.client.HTTPSConnection(host, timeout=5)
        try:
            conn.request(method, path, body, headers or {})
            reply = conn.getresponse()
            return reply.status, reply.read(65536)
        finally:
            conn.close()

    home = call(host, "GET", "/")[0]
    login = call(
        host,
        "POST",
        "/api/home",
        b"{}",
        {"Origin": origin, "Content-Type": "application/json"},
    )[0]
    denied, body = call(preview, "GET", "/__miy/context")
    need(
        (home, login, denied) == (200, 401, 403) and body == b"access_denied",
        "HTTPS web or preview boundary check failed",
    )
    return {
        "web": home,
        "unauthenticatedConsole": login,
        "unauthenticatedPreview": denied,
    }


def catalog(meta):
    existing = json.loads((ARCHIVES / "index.json").read_bytes())
    entry = catalog_entry(meta)
    if previous := existing.get(meta["bundle"]):
        # A previously published package may have a different tar wrapper.
        need(
            digest(ARCHIVES / (previous["sha256"] + ".tar.gz")) == previous["sha256"],
            "existing SDK archive is corrupt",
        )
    if not previous or previous["binary"] != entry["binary"]:
        existing[meta["bundle"]] = entry
    return existing


def install_catalog(stage, meta):
    existing = catalog(meta)
    archive = ARCHIVES / (meta["packageHash"] + ".tar.gz")
    if not archive.exists() or digest(archive) != meta["packageHash"]:
        atomic(stage / "payload/package", archive, meta["packageHash"], 0o644)
    with tempfile.TemporaryDirectory() as tmp:
        updated = Path(tmp) / "index.json"
        write_json(updated, existing)
        atomic(updated, ARCHIVES / "index.json", digest(updated), 0o644)


def check_candidate_mcp(stage):
    # Test the staged client and changed runtime modules with the installed
    # App Server and runner. The fixture supplies all identities and endpoints.
    with tempfile.TemporaryDirectory(prefix="miy-mcp-preflight-") as tmp:
        probe = Path(tmp)
        for name in ("check-project-mcp.py", "native.py", "artifacts.py", "planning.py", "owner.py", *PYTHON):
            source = stage / "payload" / name if name in PYTHON else (
                HERE / name if name == "check-project-mcp.py" else SERVICE / name)
            shutil.copyfile(source, probe / name)
        client = probe / "miy"
        shutil.copyfile(stage / "payload/client", client)
        client.chmod(0o550)
        argv = ["env", "PYTHONDONTWRITEBYTECODE=1", "DOCKER_CONFIG=/nonexistent",
                "MIY_MCP_TEST_CLIENT=" + str(client), "python3", "-B", str(probe / "check-project-mcp.py")]
        if os.geteuid() == 0:
            for path in (probe, *probe.iterdir()):
                shutil.chown(path, group="miy-codex")
                path.chmod(0o550 if path in (probe, client) else 0o440)
            argv = ["setpriv", "--reuid=miy-codex", "--regid=miy-codex", "--groups=docker,miy-codex", *argv]
        command(argv)


def install(stage, directory, meta, profile):
    verify_site(meta, profile)
    verify_installed(profile)
    catalog(meta)
    check_candidate_mcp(stage)
    before = protected(profile)
    idle()
    command(["systemctl", "stop", WEB])
    saved = False
    try:
        idle()
        command(["systemctl", "stop", RUNTIME])
        backup(stage, directory, meta)
        saved = True
        files = targets(meta)
        for key, dest in files.items():
            if key in ("package", "index.html") or (
                dest.is_file() and digest(dest) == meta["files"][key]
            ):
                continue
            atomic(
                stage / "payload" / key,
                dest,
                meta["files"][key],
                0o755 if key in ("client", "gateway") else 0o644,
            )
        install_catalog(stage, meta)
        command(["nginx", "-t"])
        command(["systemctl", "start", RUNTIME, WEB])
        atomic(
            stage / "payload/index.html",
            SITE / "index.html",
            meta["files"]["index.html"],
            0o644,
        )
        command(["systemctl", "reload", "nginx"])
        for attempt in range(12):
            try:
                result = health(profile)
                break
            except (ValueError, OSError, http.client.HTTPException):
                if attempt == 11:
                    raise
                time.sleep(1)
        need(
            before == protected(profile),
            "protected console configuration or personal CLI changed",
        )
        print(
            json.dumps(
                {"state": "applied", "health": result, **activity()}, sort_keys=True
            )
        )
    except BaseException:
        if saved:
            command(["systemctl", "stop", WEB, RUNTIME])
            restore(directory, meta)
        else:
            command(["systemctl", "start", RUNTIME, WEB])
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--site-profile", required=True, type=Path)
    commands = parser.add_subparsers(dest="command", required=True)
    stage = commands.add_parser("stage")
    for name in ("stage", "gateway", "client", "web"):
        stage.add_argument(
            name if name == "stage" else "--" + name,
            type=Path,
            **({} if name == "stage" else {"required": True}),
        )
    for action in ("preflight", "apply", "bootstrap-client"):
        cmd = commands.add_parser(action)
        cmd.add_argument("stage", type=Path)
        if action == "apply":
            cmd.add_argument("backup", type=Path)
    commands.add_parser("rollback").add_argument("backup", type=Path)
    args = parser.parse_args()
    if args.command in {"apply", "rollback", "bootstrap-client"}:
        need(os.geteuid() == 0, "root console deployment environment required")
        require_root_profile(args.site_profile)
    profile = load_profile(args.site_profile)
    if args.command == "stage":
        stage_release(args, profile)
        return
    meta = (
        metadata(args.backup / "applied-release.json", rollback=True)
        if args.command == "rollback"
        else manifest(args.stage)
    )
    if args.command == "preflight":
        verify_site(meta, profile)
        verify_installed(profile)
        check_candidate_mcp(args.stage)
        print(json.dumps({"cli": meta["cli"], "bundle": meta["bundle"], **activity()}))
        return
    os.umask(0o077)
    if args.command == "bootstrap-client":
        verify_site(meta, profile)
        need(not CONFIG.exists(), "use the existing installation update workflow")
        install_catalog(args.stage, meta)
        atomic(
            args.stage / "payload/client", TOOLS / "miy", meta["files"]["client"], 0o755
        )
        return
    with Path("/run/lock/miy-codex-rollout.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if args.command == "apply":
            need(not args.backup.exists(), "rollback directory already exists")
            install(args.stage, args.backup, meta, profile)
        else:
            verify_installed(profile)
            idle()
            verify_restore(args.backup, meta)
            command(["systemctl", "stop", WEB, RUNTIME])
            restore(args.backup, meta)
            print(json.dumps({"state": "rolledBack"}))


if __name__ == "__main__":
    main()
