"""Socket-activated adapter for the explicitly mapped local subscription owner.

The native CLI owns refresh. Only the access grant is handed to the private
controller over a systemd-owned Unix socket. Never log the payload.
"""

import asyncio
import base64
import json
import socket
import sys
import time
from datetime import UTC, datetime
from pathlib import Path

from native import Rpc


def claims(token):
    payload = token.split(".")[1]
    return json.loads(base64.urlsafe_b64decode(payload + "=" * (-len(payload) % 4)))


async def main():
    cfg = json.loads(Path(sys.argv[1]).read_bytes())
    conn = socket.socket(fileno=0)
    req = json.loads(conn.makefile("rb").readline(1024))
    if not cfg["local_owner"] or req.get("owner") != cfg["local_owner"]:
        return

    async def deny(rpc, msg):
        await rpc.send(
            {"id": msg["id"], "error": {"code": -32601, "message": "unsupported"}}
        )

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
    except (OSError, ValueError, KeyError, RuntimeError, TimeoutError):
        sys.exit(1)
