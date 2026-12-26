"""Exercise the administrator reader against a disposable loopback-only Postgres.

No external state directory, Compose project, DATABASE_URL or production role is
used. The container, users, data, cookie keys and IAM stub last for this test.
"""
import argparse
import os
import secrets
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--shared", action="store_true", help="check server-side app connections")
    args = parser.parse_args()
    name = "miy-inspection-test-" + secrets.token_hex(8)
    env = {**os.environ, "POSTGRES_PASSWORD": secrets.token_hex(32),
           "MIY_ENCRYPTION_KEY": secrets.token_hex(32)}
    for key in ("DATABASE_URL", "PROVISION_DATABASE_URL", "MIY_STATE_DIR", "MIY_DATABASE_CONTAINER"):
        env.pop(key, None)
    subprocess.run([
        "docker", "run", "-d", "--rm", "--name", name, "--tmpfs", "/var/lib/postgresql:rw,size=384m",
        "--publish", "127.0.0.1::5432", "-e", "POSTGRES_PASSWORD", "-e", "POSTGRES_DB=miy_inspection_test",
        "postgres:18.3",
    ], check=True, env=env, stdout=subprocess.DEVNULL)
    try:
        address = subprocess.check_output(["docker", "port", name, "5432/tcp"], text=True).strip()
        host, port = address.split(":")
        if host != "127.0.0.1" or not port.isdecimal():
            raise RuntimeError("expected disposable loopback port")
        for _ in range(90):
            if subprocess.run(["docker", "exec", name, "pg_isready", "-h", "127.0.0.1",
                               "-U", "postgres", "-d", "miy_inspection_test"],
                              stdout=subprocess.DEVNULL).returncode == 0:
                break
            time.sleep(.25)
        else:
            raise RuntimeError("isolated test database did not become ready")
        env["MIY_INSPECTION_TEST_PORT"] = port
        case = ("permissions_regression::shared_apis" if args.shared
                else "auth::inspection_regression::administrator_viewer")
        # libtest exits successfully when a renamed or disabled test matches nothing.
        result = subprocess.run(
            ["cargo", "test", "--locked", "-p", "miy", "--bin", "miy", "--",
             "--ignored", "--exact", case, "--format", "pretty", "--color", "never"],
            cwd=ROOT, env=env, stdout=subprocess.PIPE, text=True,
        )
        print(result.stdout, end="")
        result.check_returncode()
        if result.stdout.splitlines().count(f"test {case} ... ok") != 1:
            raise SystemExit(f"expected one successful execution of {case}")
    finally:
        subprocess.run(["docker", "rm", "-f", name], check=True, stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    main()
