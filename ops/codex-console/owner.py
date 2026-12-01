"""Socket-activated adapter for the explicitly mapped local subscription owner.

The personal CLI owns its profile and token renewal. The adapter reads one
credential snapshot and passes only the access grant over the private socket.
"""

import asyncio
import base64
import json
import socket
import sqlite3
import sys
import time
from contextlib import closing
from datetime import UTC, datetime
from pathlib import Path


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

    if authorized():
        grant = access_grant(cfg)
        if grant:
            conn.sendall(json.dumps(grant).encode() + b"\n")


def access_grant(cfg):
    # Read only once: the owner's CLI can atomically rotate the file at any time.
    document = json.loads((Path(cfg["owner_profile"]) / "auth.json").read_bytes())
    if document.get("auth_mode", "chatgpt") != "chatgpt":
        return None
    tokens = document["tokens"]
    identity = claims(tokens["id_token"])
    access = claims(tokens["access_token"])
    account_id = tokens["account_id"]
    account_claim = "https://api.openai.com/auth"
    if (
        not account_id
        or identity.get("email", "").casefold() != cfg["owner_email"].casefold()
        or identity.get(account_claim, {}).get("chatgpt_account_id") != account_id
        or access.get(account_claim, {}).get("chatgpt_account_id") != account_id
        or not identity.get("sub")
        or identity["sub"] != access.get("sub")
        or access["exp"] <= time.time() + 60
    ):
        return None
    return {
        "expires": access["exp"],
        "credential": {
            "auth_mode": "chatgpt",
            "tokens": {
                "id_token": tokens["id_token"],
                "access_token": tokens["access_token"],
                "account_id": account_id,
                "refresh_token": "",
            },
            "last_refresh": datetime.now(UTC).isoformat(),
        },
    }


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except (OSError, ValueError, KeyError, RuntimeError, sqlite3.Error, TimeoutError):
        sys.exit(1)
