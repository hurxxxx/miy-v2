"""Build an SDK app and exercise Core, several isolated app DBs and MCP.

Only disposable PostgreSQL on loopback. No platform state or Compose stack.
Secrets are generated in-process and never passed as command-line arguments.
"""
import argparse
import asyncio
import os
import secrets
import socket
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def build_provider(env, work):
    fixture = work / "provider"
    shutil.copytree(ROOT / "templates/rust-react", fixture,
                    ignore=shutil.ignore_patterns("target", "node_modules", ".git", "dist"))
    shutil.copyfile(ROOT / "crates/miy/tests/business-model.json", fixture / "src/business.json")
    # Separate the template build graph from the CLI tests. Both bins share
    # package names with generated clients and can otherwise mask stale builds.
    app_target = str(Path(env["CARGO_TARGET_DIR"]) / "provider")
    for mode in ("--write-openapi", "--check-openapi"):
        subprocess.run(["cargo", "run", "--locked", "--offline", "--bin", "miy-app", "--", mode],
                       cwd=fixture, env={**env, "CARGO_TARGET_DIR": app_target}, check=True)
    env["MIY_BUSINESS_FIXTURE"] = str(fixture)
    env["MIY_BUSINESS_PROVIDER"] = str(Path(app_target) / "debug/miy-app")


async def run_with_local_postgres(env, work, command):
    # Docker's host port forwarding is outside the test's isolated network
    # namespace. Adapt the disposable PG socket to a loopback-only TCP port.
    async def copy(reader, writer):
        try:
            while data := await reader.read(65536):
                writer.write(data)
                await writer.drain()
        except (ConnectionError, asyncio.CancelledError):
            pass
        finally:
            writer.close()

    async def relay(client, response):
        server, request = await asyncio.open_unix_connection(work / "socket/.s.PGSQL.5432")
        await asyncio.gather(copy(client, request), copy(server, response))

    async with await asyncio.start_server(relay, "127.0.0.1", 0) as listener:
        port = str(listener.sockets[0].getsockname()[1])
        await asyncio.to_thread(subprocess.run, command, check=True, cwd=ROOT,
                                env={**env, "MIY_BUSINESS_TEST_PORT": port, "MIY_TEST_HARNESSES": "1"})


def run(env, work, permissions=False, harnesses=False):
    if not permissions:
        subprocess.run(["cargo", "build", "--locked", "--offline", "-p", "miy"], cwd=ROOT, env=env, check=True)
    env["MIY_COMPONENT_SEED"] = str(ROOT / "registry/components/ui/2.1.2")
    if not permissions:
        build_provider(env, work)
    if permissions:
        cases = ["installation_permissions"]
    else:
        cases = ["capabilities"] if harnesses else ["capabilities", "recovery"]
    for case in cases:
        run_case(env, work, case, harnesses)


def run_case(env, work, case, harnesses):
    name = "miy-business-test-" + secrets.token_hex(8)
    if harnesses:
        (work / "socket").mkdir()
        network = ["--network", "none", "--mount", f"type=bind,src={work / 'socket'},dst=/var/run/postgresql"]
    else:
        network = ["--publish", "127.0.0.1::5432"]
    subprocess.run([
        "docker", "run", "-d", "--rm", "--name", name,
        "--tmpfs", "/var/lib/postgresql:rw,size=512m",
        *network, "-e", "POSTGRES_PASSWORD", "-e", "POSTGRES_DB=miy_business_test",
        "postgres:18.3",
    ], check=True, env=env, stdout=subprocess.DEVNULL)
    try:
        for _ in range(90):
            if subprocess.run(["docker", "exec", name, "pg_isready", "-h", "127.0.0.1",
                               "-U", "postgres", "-d", "miy_business_test"],
                              stdout=subprocess.DEVNULL).returncode == 0:
                break
            time.sleep(.25)
        else:
            raise RuntimeError("isolated test database did not become ready")
        command = ["cargo", "test", "--offline", "--locked", "-p", "miy",
                   f"business_regression::{case}", "--", "--ignored", "--nocapture"]
        if harnesses:
            asyncio.run(run_with_local_postgres(env, work, command))
        else:
            address = subprocess.check_output(["docker", "port", name, "5432/tcp"], text=True).strip()
            host, port = address.split(":")
            if host != "127.0.0.1" or not port.isdecimal():
                raise RuntimeError("expected disposable loopback port")
            subprocess.run(command, check=True, cwd=ROOT, env={**env, "MIY_BUSINESS_TEST_PORT": port})
    finally:
        subprocess.run(["docker", "stop", "-t", "5", name], check=True, stdout=subprocess.DEVNULL)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    tests = parser.add_mutually_exclusive_group()
    tests.add_argument("--harnesses", action="store_true",
                       help="also verify Codex, Claude Code and Gemini CLI in a loopback-only network namespace")
    tests.add_argument("--permissions", action="store_true", help="exercise installation, account and storage policy")
    args = parser.parse_args()
    if args.harnesses:
        if {name for _, name in socket.if_nameindex()} != {"lo"}:
            parser.error("--harnesses requires a separate network namespace with only loopback")
        for client in ("codex", "claude", "gemini"):
            if not shutil.which(client):
                parser.error(f"{client} not installed")
    env = {**os.environ, "POSTGRES_PASSWORD": secrets.token_hex(32),
           "MIY_ENCRYPTION_KEY": secrets.token_hex(32),
           "MIY_BUSINESS_MCP_SECRET": secrets.token_hex(32),
           "MIY_BUSINESS_API_SECRET": secrets.token_hex(32)}
    for key in ("DATABASE_URL", "PROVISION_DATABASE_URL", "MIY_STATE_DIR", "MIY_DATABASE_CONTAINER", "MIY_TEST_HARNESSES"):
        env.pop(key, None)
    with tempfile.TemporaryDirectory(prefix="miy-business-") as directory:
        work = Path(directory)
        env["CARGO_TARGET_DIR"] = str(Path(env.get("CARGO_TARGET_DIR", work / "target")).resolve())
        run(env, work, args.permissions, args.harnesses)


if __name__ == "__main__":
    main()
