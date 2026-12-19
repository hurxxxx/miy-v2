"""Start an isolated HTTPS gateway and runtime and exercise the built file workspace in Chromium."""

import hashlib
import json
import os
import secrets
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
import uuid
import zipfile
from contextlib import ExitStack
from pathlib import Path

from desktop_examples import add_desktop_turn
from render_nginx import render_nginx
from runtime import Console

repo = Path(__file__).resolve().parents[2]
ops = repo / "ops/codex-console"


def port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def stop(p):
    if p.poll() is None:
        p.terminate()
        try:
            p.wait(6)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()


with tempfile.TemporaryDirectory(prefix="miy-files-") as t, ExitStack() as end:
    base = Path(t)
    env = {**os.environ, "HOME": t, "PYTHONDONTWRITEBYTECODE": "1"}
    for d in ("web", "data", "run"):
        (base / d).mkdir()
    tls, gw = port(), port()
    origin = f"https://127.0.0.1:{tls}"
    ids = [str(uuid.uuid4()) for _ in range(2)]
    rooms = [str(uuid.uuid4()) for _ in ids]
    thread = str(uuid.uuid4())
    allow = base / "allow"
    allow.write_text(json.dumps(ids))
    cfg = {
        "origin": origin,
        "listen": f"127.0.0.1:{gw}",
        "state": str(base / "web"),
        "data": str(base / "data"),
        "tools": "/opt/miy-codex/tools",
        "allowlist": str(allow),
        "local_owner": ids[0],
        "owner_email": "test@example.invalid",
        "owner_socket": str(base / "not-used"),
        "runtime_socket": str(base / "run" / "rt"),
        "portal": "https://example.invalid",
        "issuer": "https://example.invalid",
        "client_id": "demo",
    }
    conf = base / "config.json"
    conf.write_text(json.dumps(cfg))
    c = Console(cfg)
    for rid, owner in zip(rooms, ids, strict=True):
        c.db.execute(
            "INSERT INTO room(id,owner,app,name,status,thread) VALUES(?,?,'test','샘플','idle',?)",
            (rid, owner, thread),
        )
        project = base / "data" / "rooms" / rid / "project"
        project.mkdir(parents=True)
        (project / "index.html").write_text(
            '<!doctype html><html><head><link rel="stylesheet" href="styles.css"></head><body><button id="increase">Count</button><output>0</output><script src="app.js"></script></body></html>'
        )
        (project / "app.js").write_text(
            'increase.onclick=()=>document.querySelector("output").textContent="1";'
        )
        (project / "styles.css").write_text("output{color:rgb(40,60,80)}")
        (project / "notes.txt").write_text("draft before edit")
        (project / "binary.bin").write_bytes(bytes(range(256)) * 8192)
        with zipfile.ZipFile(project / "report.odt", "w") as z:
            z.writestr("mimetype", "application/vnd.oasis.opendocument.text")
            z.writestr(
                "META-INF/manifest.xml",
                '<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>',
            )
            z.writestr(
                "content.xml",
                '<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"><office:body><office:text><text:p>MIY report preview</text:p></office:text></office:body></office:document-content>',
            )
        add_desktop_turn(c, rid, project, thread)
        c.event(rid, "user", {"text": "결과 확인"}, turn="T", thread=thread)
        c.item(
            rid,
            {
                "type": "agentMessage",
                "phase": "final_answer",
                "id": "msg",
                "text": "[페이지](./index.html) · [메모](./notes.txt) · [보고서](./report.odt)",
            },
            "T",
            thread,
        )
        c.item(
            rid,
            {
                "type": "imageGeneration",
                "id": "generated",
                "status": "completed",
                "result": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jDgsAAAAASUVORK5CYII=",
            },
            "T",
            thread,
        )
        c.planning.save_plan(
            rid, thread, "T", {"id": "plan-v1", "text": "재고 계획 첫 버전"}
        )
        c.planning.save_plan(rid,thread,"T2",{"id":"plan-v2","text":"재고 계획 둘째 버전"})
        c.event(rid, "turn", {"status": "completed"}, turn="T", thread=thread)
    c.db.close()

    def start(args):
        p = subprocess.Popen([str(a) for a in args], env=env)
        end.callback(stop, p)
        return p

    start([os.environ.get("MIY_CODEX_TEST_GATEWAY", repo / "target/release/miy-codex-console"), conf])
    start([sys.executable, "-B", ops / "runtime.py", conf])
    until = time.time() + 8
    while (
        not Path(cfg["runtime_socket"]).exists()
        or not (base / "web" / "browser.db").exists()
    ):
        if time.time() > until:
            raise RuntimeError("fixture not ready")
        time.sleep(0.05)
    secrets_ = [secrets.token_hex(32) for _ in ids]
    with sqlite3.connect(base / "web" / "browser.db") as db:
        db.executemany(
            "INSERT INTO sessions VALUES(?,?,unixepoch()+600)",
            [
                (hashlib.sha256(token.encode()).hexdigest(), owner)
                for token, owner in zip(secrets_, ids)
            ],
        )
    subprocess.run(
        [
            "openssl",
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-subj",
            "/CN=localhost",
            "-days",
            "1",
            "-keyout",
            base / "key",
            "-out",
            base / "cert",
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=True,
    )
    site = render_nginx(
        {
            "origin": origin,
            "preview_domain": "example.invalid",
            "tls_certificate": base / "cert",
            "tls_key": base / "key",
        },
        listen=f"127.0.0.1:{tls}",
        gateway=cfg["listen"],
        web_root=Path(os.environ.get("MIY_CODEX_WEB_DIST", repo / "web/codex-console/dist")),
    )
    nginx = base / "nginx.conf"
    nginx.write_text(
        f"pid {base}/pid; error_log stderr error; events {{}} http {{ include /etc/nginx/mime.types; client_body_temp_path {base}/body; proxy_temp_path {base}/proxy; fastcgi_temp_path {base}/fcgi; uwsgi_temp_path {base}/uwsgi; scgi_temp_path {base}/scgi; {site} }}"
    )
    start(
        [
            "/usr/sbin/nginx",
            "-p",
            base,
            "-e",
            "stderr",
            "-c",
            nginx,
            "-g",
            "daemon off;",
        ]
    )
    time.sleep(0.25)
    env.update(
        TEST_ORIGIN=origin,
        TEST_ROOMS=json.dumps(rooms),
        TEST_COOKIES=json.dumps(secrets_),
        TEST_THREAD=thread,
    )
    subprocess.run(["node", ops / "check-file-workspace.mjs"], env=env, check=True)
