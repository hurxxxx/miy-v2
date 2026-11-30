"""Socket-activated adapter for the explicitly mapped local subscription owner.

The native CLI owns refresh. Only the access grant is handed to the private
controller over a systemd-owned Unix socket. Never log the payload.
"""

import asyncio
import base64
import fcntl
import json
import socket
import sqlite3
import sys
import time
from contextlib import closing
from datetime import UTC, datetime
from pathlib import Path

from native import Rpc


def claims(token):
    payload = token.split(".")[1]
    return json.loads(base64.urlsafe_b64decode(payload + "=" * (-len(payload) % 4)))


def demo_names(cfg):
    directory = Path(cfg["state"]).with_name("miy-codex-demo")
    names = {}
    for name in ("testadmin1", "testadmin2"):
        path = directory / name
        if path.is_file():
            names[path.read_text().strip()] = name
    return names


def demo_authorized(cfg, subject, browser):
    """Check the real browser and the subscription owner's sponsoring login."""
    if not isinstance(browser, str) or len(browser) != 64:
        return False
    allow = Path(cfg["allowlist"])
    names = demo_names(cfg)
    allowed = json.loads(allow.read_bytes())
    if subject not in names or cfg["local_owner"] not in allowed:
        return False
    uri = (Path(cfg["state"]) / "browser.db").as_uri() + "?mode=ro"
    with closing(sqlite3.connect(uri, uri=True)) as db:
        return (
            db.execute(
                """SELECT 1 FROM demos d JOIN sessions viewer ON viewer.token=d.browser
               JOIN sessions sponsor ON sponsor.token=d.sponsor
               WHERE d.browser=? AND viewer.subject=? AND sponsor.subject=?
               AND viewer.expires>unixepoch() AND sponsor.expires>unixepoch()""",
                (browser, subject, cfg["local_owner"]),
            ).fetchone()
            is not None
        )


async def main():
    cfg = json.loads(Path(sys.argv[1]).read_bytes())
    conn = socket.socket(fileno=0)
    req = json.loads(conn.makefile("rb").readline(1024))

    def authorized():
        if req.get("owner") == cfg["local_owner"]:
            return cfg["local_owner"] in json.loads(Path(cfg["allowlist"]).read_bytes())
        return demo_authorized(cfg, req.get("owner"), req.get("browser"))

    if req.get("check"):
        conn.sendall(json.dumps({"active": authorized()}).encode() + b"\n")
        return

    async def deny(rpc, msg):
        await rpc.send(
            {"id": msg["id"], "error": {"code": -32601, "message": "unsupported"}}
        )

    # systemd starts a process per connection. Re-read expiry inside the shared lock.
    with (Path(cfg["owner_profile"]) / "miy-console-refresh.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if authorized():
            await issue(cfg, conn, deny)


async def issue(cfg, conn, deny):
    rpc = await Rpc.start(
        [cfg["owner_codex"], "app-server", "--stdio"],
        lambda *_: None,
        deny,
        {"HOME": "/root", "CODEX_HOME": cfg["owner_profile"], "PATH": "/usr/bin:/bin"},
    )
    try:
        path = Path(cfg["owner_profile"]) / "auth.json"
        native = json.loads(path.read_bytes())["tokens"]
        exp = claims(native["access_token"])["exp"]
        result = await rpc.call(
            "account/read", {"refreshToken": exp < time.time() + 1800}
        )
        account = result.get("account") or {}
        tokens = json.loads(path.read_bytes())["tokens"]
        if (
            account.get("type") != "chatgpt"
            or account.get("email", "").casefold() != cfg["owner_email"].casefold()
            or claims(tokens["id_token"]).get("email", "").casefold()
            != cfg["owner_email"].casefold()
        ):
            return
        exp = claims(tokens["access_token"])["exp"]
        if exp <= time.time() + 60:
            return
        # The canonical native store is the sole refresh authority. The controller reads a
        # short-lived file credential, bound read-only and removed when its mount is live.
        snapshot = {
            "auth_mode": "chatgpt",
            "tokens": {
                "id_token": tokens["id_token"],
                "access_token": tokens["access_token"],
                "account_id": tokens["account_id"],
                "refresh_token": "",
            },
            "last_refresh": datetime.now(UTC).isoformat(),
        }
        conn.sendall(
            json.dumps({"expires": exp, "credential": snapshot}).encode() + b"\n"
        )
    finally:
        await rpc.close()


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except (OSError, ValueError, KeyError, RuntimeError, sqlite3.Error, TimeoutError):
        sys.exit(1)
