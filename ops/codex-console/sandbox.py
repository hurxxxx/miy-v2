"""One disposable Linux container per invocation, with stable private workspace mounts."""

import asyncio
import os
from pathlib import Path

from native import Failure

IMAGE = "miy-codex-runner:1"
HERE = Path(__file__).resolve().parent


async def capture(args, *, timeout=120, stdin=None, env=None, limit=2 << 20):
    p = await asyncio.create_subprocess_exec(
        *map(str, args),
        stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.DEVNULL,
        env=env,
    )

    async def communicate():
        if stdin:
            p.stdin.write(stdin)
            await p.stdin.drain()
        p.stdin.close()
        out = bytearray()
        while chunk := await p.stdout.read(65536):
            out.extend(chunk)
            if len(out) > limit:
                raise Failure("명령 출력 한도 초과")
        return await p.wait(), bytes(out)

    try:
        return await asyncio.wait_for(communicate(), timeout)
    finally:
        if p.returncode is None:
            p.kill()
            await p.wait()


def private(path):
    path.mkdir(mode=0o700, parents=True, exist_ok=True)
    return path


def mount(src, dst, *, writable=False):
    return [
        "--mount",
        f"type=bind,src={src},dst={dst}" + ("" if writable else ",readonly"),
    ]


class Linux:
    def __init__(self, cfg):
        self.cfg = cfg
        self.root = Path(cfg["data"])
        self.tools = Path(cfg["tools"])

    def docker(self):
        return [
            "docker",
            "run",
            "--rm",
            "-i",
            "--init",
            "--log-driver=none",
            "--user",
            f"{os.getuid()}:{os.getgid()}",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--read-only",
            "--pids-limit=256",
            "--memory=3g",
            "--cpus=2",
            "--tmpfs",
            "/tmp:rw,nosuid,nodev,size=512m",
            "--network",
            "miy-codex-isolated",
            *mount(self.tools, "/tools"),
        ]

    def worker(self, room, project=None, *, planning=False, initialize_home=False):
        base = self.root / "rooms" / room
        home = private(base / ("plan-home" if planning else "home"))
        # MIY takes a local credential lock even for authenticated reads. Give each
        # planner a disposable copy of its read-only grant, never the build profile.
        transient = planning and not initialize_home
        home_mount = (
            (
                mount(home, "/plan-profile")
                + [
                    "--tmpfs",
                    f"/home/work:rw,nosuid,nodev,size=32m,uid={os.getuid()},gid={os.getgid()},mode=0700",
                ]
            )
            if transient
            else mount(home, "/home/work", writable=True)
        )
        return (
            self.docker()
            + (
                mount(base / "pinned-cli", "/tools/miy")
                if (base / "pinned-cli").exists()
                else []
            )
            + mount(self.cfg["toolchain"], "/tools/rust")
            + mount(self.cfg["node"], "/tools/node")
            + mount(self.cfg["pnpm"], "/tools/pnpm-package")
            + mount(
                private(project or base / "project"), "/work/app", writable=not planning
            )
            + mount(private(base / "outputs"), "/mnt/data", writable=not planning)
            + home_mount
            + mount(private(base / "selected-references"), "/mnt/references")
            + [
                "-e",
                "GIT_CONFIG_NOSYSTEM=1",
                "-e",
                "GIT_AUTHOR_NAME=MIY developer",
                "-e",
                "GIT_AUTHOR_EMAIL=developer@miy.works",
                "-e",
                "GIT_COMMITTER_NAME=MIY developer",
                "-e",
                "GIT_COMMITTER_EMAIL=developer@miy.works",
                IMAGE,
            ]
            + (
                [
                    "/bin/sh",
                    "-ec",
                    'umask 077; cp -R /plan-profile/. /home/work/; exec "$@"',
                    "planner",
                ]
                if transient
                else []
            )
        )

    def controller(self, owner, links, auth_file=None):
        return (
            self.docker()
            + mount(
                private(self.root / "accounts" / owner), "/home/work", writable=True
            )
            + (mount(auth_file, "/home/work/.codex/auth.json") if auth_file else [])
            + mount(links, "/links")
            + mount(links / "environments.toml", "/home/work/.codex/environments.toml")
            + [
                IMAGE,
                "/tools/codex",
                "app-server",
                "--stdio",
                "--disable",
                "plugins",
                "--disable",
                "hooks",
                "--disable",
                "memories",
                "--disable",
                "apps",
                "-c",
                'mcp_servers.miy_app.command="/work/app/.miy-tools/miy"',
                "-c",
                'mcp_servers.miy_app.args=["mcp"]',
                "-c",
                'mcp_servers.miy_app.cwd="/work/app"',
                "-c",
                'mcp_servers.miy_app.environment_id="project"',
            ]
        )

    async def bridge(self, room, reader, writer, planning=False):
        cmd = ["/tools/codex", "exec-server", "--listen", "stdio"]
        p = await asyncio.create_subprocess_exec(
            *self.worker(room, planning=planning),
            *cmd,
            stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.DEVNULL,
        )

        async def copy(source, target):
            try:
                while data := await source.read(65536):
                    target.write(data)
                    await target.drain()
            finally:
                target.close()

        tasks = [
            asyncio.create_task(copy(reader, p.stdin)),
            asyncio.create_task(copy(p.stdout, writer)),
        ]
        try:
            await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
        finally:
            for task in tasks:
                task.cancel()
            await asyncio.gather(*tasks, return_exceptions=True)
            p.stdin.close()
            writer.close()
            try:
                await asyncio.wait_for(p.wait(), 3)
            except TimeoutError:
                p.kill()
                await p.wait()

    async def links(self, room, directory, planning=False):
        private(directory)
        (directory / "environments.toml").write_text(
            'default = "project"\ninclude_local = false\n\n[[environments]]\nid = "project"\nprogram = "/usr/bin/python3"\nargs = ["/tools/relay.py", "executor"]\n'
        )
        path = directory / "executor"
        path.unlink(missing_ok=True)

        async def accept(r, w):
            await self.bridge(room, r, w, planning)

        return [await asyncio.start_unix_server(accept, path)]
