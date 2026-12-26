#!/usr/bin/env python3
"""Exercise the packaged browser gateway and room broker using two disposable local identities."""

import argparse
import asyncio
import hashlib
import http.client
import json
import os
import socket
import ssl
import subprocess
import sqlite3
import sys
import tempfile
import uuid
from contextlib import closing
from pathlib import Path
from urllib.parse import urlsplit


async def issuer_fixture(root, active):
    """Check real gateway session proofs over HTTPS without contacting a live issuer."""
    cert, key = root / "issuer.pem", root / "issuer.key"
    subprocess.run(
        ["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
         "-keyout", str(key), "-out", str(cert), "-subj", "/CN=localhost",
         "-addext", "subjectAltName=IP:127.0.0.1",
         "-addext", "basicConstraints=critical,CA:FALSE"],
        check=True,
        stderr=subprocess.DEVNULL,
    )
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(cert, key)

    async def check(reader, writer):
        try:
            line = await reader.readline()
            size = 0
            while header := (await reader.readline()).strip():
                if header.lower().startswith(b"content-length:"):
                    size = int(header.split(b":", 1)[1])
            valid = False
            if line.startswith(b"POST /auth/codex/check ") and 0 < size <= 1024:
                body = json.loads(await reader.readexactly(size))
                valid = body["subject"] in active and active[body["subject"]] == body["proof"]
            status = b"204 No Content" if valid else b"401 Unauthorized"
            writer.write(b"HTTP/1.1 " + status + b"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            await writer.drain()
        finally:
            writer.close()

    return await asyncio.start_server(check, "127.0.0.1", 0, ssl=tls), cert


async def verify(args):
    # The deployed service directory is the only application import source in installed checks.
    if args.fallback:
        sys.path.insert(0, str(args.fallback.resolve()))
    sys.path.insert(0, str(args.service.resolve()))
    from runtime import Console

    with tempfile.TemporaryDirectory(prefix="miy-codex-qa-") as temp:
        root = Path(temp)
        owner, other, room, lease, instance = (str(uuid.uuid4()) for _ in range(5))
        allow = root / "allow.json"
        allow.write_text(json.dumps([owner, other]))
        origin = "https://codex.example.invalid"
        with socket.socket() as tcp:
            tcp.bind(("127.0.0.1", 0))
            port = tcp.getsockname()[1]
        active = {}
        issuer, ca = await issuer_fixture(root, active)
        cfg = {
            "origin": origin,
            "issuer": f"https://127.0.0.1:{issuer.sockets[0].getsockname()[1]}",
            "client_id": "fixture",
            "allowlist": str(allow),
            "local_owner": owner,
            "state": str(root / "browser"),
            "tools": str(root / "tools"),
            "data": str(root / "work"),
            "portal": "https://portal.example.invalid",
            "runtime_socket": str(root / "broker.sock"),
            "listen": f"127.0.0.1:{port}",
        }
        (root / "browser").mkdir()
        file = root / "config.json"
        file.write_text(json.dumps(cfg))
        broker = Console(cfg)
        broker.db.execute(
            "INSERT INTO room(id,owner,name,app,app_key,app_instance,app_owner,status) VALUES(?,?,'QA','demo','demo',?,?,'idle')",
            (room, owner, instance, owner),
        )
        broker.db.execute(
            "INSERT INTO workspace_preview(room,run,state,lease) VALUES(?,?,'ready',?)",
            (room, str(uuid.uuid4()), lease),
        )
        broker.event(room, "user", {"text": "test-room-owner-only"})
        runtime = await asyncio.start_unix_server(
            broker.client, path=cfg["runtime_socket"]
        )
        process = await asyncio.create_subprocess_exec(
            str(args.gateway.resolve()),
            str(file),
            env={**os.environ, "MIY_CODEX_ISSUER_CA": str(ca)},
            stdout=asyncio.subprocess.DEVNULL,
            stderr=asyncio.subprocess.DEVNULL,
        )

        def call(action, user, request, host="codex.example.invalid"):
            con = http.client.HTTPConnection("127.0.0.1", port, timeout=4)
            try:
                con.request(
                    "POST",
                    "/api/" + action,
                    json.dumps(request),
                    {
                        "Host": host,
                        "Origin": origin,
                        "Content-Type": "application/json",
                        "Cookie": "__Host-miycodex=" + user,
                    },
                )
                reply = con.getresponse()
                return reply.status, reply.read(65536)
            finally:
                con.close()

        try:
            for _ in range(100):
                if process.returncode is not None:
                    raise RuntimeError("fixture gateway failed to start")
                try:
                    if (await asyncio.to_thread(call, "events", "", {"room": room}))[
                        0
                    ] == 401:
                        break
                except OSError:
                    pass
                await asyncio.sleep(0.05)
            else:
                raise RuntimeError("fixture gateway readiness timed out")
            alice, bob = (uuid.uuid4().hex + uuid.uuid4().hex for _ in range(2))
            with closing(sqlite3.connect(root / "browser" / "browser.db")) as db:
                for token, subject in ((alice, owner), (bob, other)):
                    browser = hashlib.sha256(token.encode()).hexdigest()
                    active[subject] = hashlib.sha256(("codex-status/" + browser).encode()).hexdigest()
                    db.execute(
                        "INSERT INTO sessions VALUES(?,?,unixepoch()+90)",
                        (browser, subject),
                    )
                db.commit()
            data = {"room": room}
            read, body = await asyncio.to_thread(call, "events", alice, data)
            if read != 200 or b"test-room-owner-only" not in body:
                raise RuntimeError("owner could not read fixture room")
            hidden, body = await asyncio.to_thread(call, "events", bob, data)
            if hidden != 404 or b"test-room-owner-only" in body:
                raise RuntimeError("cross-owner fixture room exposed")
            opened, body = await asyncio.to_thread(call, "previewOpen", alice, data)
            if (
                opened != 200
                or urlsplit(json.loads(body)["url"]).hostname
                != "preview-" + uuid.UUID(lease).hex + ".example.invalid"
            ):
                raise RuntimeError("owner preview handoff failed")
            denied, body = await asyncio.to_thread(call, "previewOpen", bob, data)
            if denied != 404 or b"ticket=" in body:
                raise RuntimeError("cross-owner preview handoff exposed")
            proof = active.pop(owner)
            revoked, _ = await asyncio.to_thread(call, "events", alice, data)
            active[owner] = proof
            expired, _ = await asyncio.to_thread(call, "events", alice, data)
            if revoked != 401 or expired != 401:
                raise RuntimeError("revoked browser session retained access")
            print(
                json.dumps(
                    {
                        "fixture": "isolated local browser and workspaces",
                        "ownerRoom": read,
                        "otherRoom": hidden,
                        "ownerPreview": opened,
                        "otherPreview": denied,
                        "revoked": revoked,
                        "replayed": expired,
                    }
                )
            )
        finally:
            if process.returncode is None:
                process.terminate()
            await process.wait()
            issuer.close()
            await issuer.wait_closed()
            runtime.close()
            await runtime.wait_closed()
            broker.db.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gateway", required=True, type=Path)
    parser.add_argument("--service", required=True, type=Path)
    parser.add_argument(
        "--fallback", type=Path, help="source of unchanged modules for staging only"
    )
    asyncio.run(verify(parser.parse_args()))
