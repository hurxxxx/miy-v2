"""One disposable Linux container per invocation, with stable private workspace mounts."""

import asyncio
import os
import stat
from pathlib import Path
from urllib.parse import urlsplit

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
        origin_host = urlsplit(cfg.get("origin", "")).hostname or ""
        self.preview_domain = cfg.get("preview_domain") or (
            origin_host.removeprefix("codex.") if origin_host.startswith("codex.") else None
        )
        self.dev_origin = cfg.get("dev_origin") or (
            f"https://dev.{self.preview_domain}" if self.preview_domain else None
        )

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

    def worker(self, room, project=None, *, planning=False, initialize_home=False, hosted_run=None, preview_cli=None, project_cli=None):
        base = self.root / "rooms" / room
        home = private(base / ("plan-home" if planning else "home"))
        # MIY takes a local credential lock even for authenticated reads. Give each
        # planner a disposable copy of its read-only grant, never the build profile.
        transient = planning and not initialize_home
        # Project checkouts keep their original context binding. Only execution
        # workers override it with their broker-assigned, grant-specific context.
        marker = base / "execution-context"
        context_env = (
            ["-e", "MIY_CONTEXT=" + marker.read_text()]
            if not planning and marker.is_file() else []
        )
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
        hosted = []
        if hosted_run:
            # Build output stays separate from the server build receipt in dist/.
            # OCI creates a missing nested mountpoint as root. Create it under the
            # room UID and reject a symlink before mounting isolated preview output.
            project_fd = os.open(base / "project", os.O_DIRECTORY | os.O_NOFOLLOW)
            try:
                try:
                    os.mkdir("dist", 0o700, dir_fd=project_fd)
                except FileExistsError:
                    if not stat.S_ISDIR(os.stat("dist", dir_fd=project_fd, follow_symlinks=False).st_mode):
                        raise Failure("작업공간의 dist 디렉터리를 확인해 주세요.", 409)
            finally:
                os.close(project_fd)
            scratch = private(self.root / "preview-builds" / hosted_run)
            hosted = ["--name", "miy-codex-preview-" + hosted_run,
                      "--label", "org.miy.codex.preview=" + hosted_run,
                      "-e", "MIY_HOSTED_RUN_ID=" + hosted_run,
                      "-e", "MIY_HOSTED_DEV_PORTAL=" + self.dev_origin,
                      "-e", "MIY_HOSTED_PREVIEW_DOMAIN=" + self.preview_domain,
                      *mount(preview_cli, "/usr/local/bin/miy-preview-harness"),
                      *mount(scratch, "/work/app/dist", writable=True)]
        elif not planning and (base / "preview-control" / "control.sock").is_socket():
            hosted = [*mount(base / "preview-control", "/run/miy-project"),
                      "-e", "MIY_CODEX_PREVIEW_CONTROL=/run/miy-project/control.sock"]
        selected_cli = project_cli if project_cli is not None else base / "pinned-cli"
        return (
            self.docker()
            + (mount(selected_cli, "/tools/miy")
               if selected_cli != self.tools / "miy" and (project_cli is not None or selected_cli.is_file()) else [])
            + mount(self.cfg["toolchain"], "/tools/rust")
            + mount(self.cfg["node"], "/tools/node")
            + mount(self.cfg["pnpm"], "/tools/pnpm-package")
            + mount(
                private(project or base / "project"), "/work/app", writable=not planning
            )
            + mount(private(base / "outputs"), "/mnt/data", writable=not planning)
            + mount(self.tools / "miy", "/usr/local/bin/miy-platform")
            + home_mount
            + context_env
            + hosted
            + mount(private(base / "selected-references"), "/mnt/references")
            + [
                "-e",
                "GIT_CONFIG_NOSYSTEM=1",
                "-e",
                "GIT_AUTHOR_NAME=MIY developer",
                "-e",
                "GIT_AUTHOR_EMAIL=developer@miy.invalid",
                "-e",
                "GIT_COMMITTER_NAME=MIY developer",
                "-e",
                "GIT_COMMITTER_EMAIL=developer@miy.invalid",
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
