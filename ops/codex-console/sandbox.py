"""One disposable Linux container per invocation, with stable private workspace mounts."""

import asyncio
import json
import os
import stat
import uuid
from pathlib import Path
from urllib.parse import urlsplit

from native import Failure

IMAGE = "miy-codex-runner:1"
STDERR_TAIL = 4096
HERE = Path(__file__).resolve().parent


async def execute(args, *, timeout=120, stdin=None, env=None, limit=2 << 20):
    """Exit status, bounded stdout and the end of stderr, which stays in private diagnostics."""
    p = await asyncio.create_subprocess_exec(
        *map(str, args),
        stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
        env=env,
    )
    errors = bytearray()

    async def drain():
        while chunk := await p.stderr.read(65536):
            errors.extend(chunk)
            del errors[:-STDERR_TAIL]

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

    reader = asyncio.create_task(drain())
    try:
        code, out = await asyncio.wait_for(communicate(), timeout)
        # A descendant can keep stderr open after the command itself has exited.
        await asyncio.wait({reader}, timeout=2)
        return code, out, bytes(errors)
    except TimeoutError as error:
        error.stderr = bytes(errors)
        raise
    finally:
        if p.returncode is None:
            p.kill()
            await p.wait()
        reader.cancel()
        await asyncio.gather(reader, return_exceptions=True)


async def capture(args, **options):
    code, out, _ = await execute(args, **options)
    return code, out


def private(path):
    path.mkdir(mode=0o700, parents=True, exist_ok=True)
    return path


def cli_mountpoint(home):
    # OCI otherwise creates missing nested bind targets as root in a writable home.
    fd = os.open(home, os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        for name in (".config", "miy"):
            try:
                os.mkdir(name, 0o700, dir_fd=fd)
            except FileExistsError:
                pass
            child = os.open(name, os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=fd)
            os.close(fd)
            fd = child
    finally:
        os.close(fd)


def mount(src, dst, *, writable=False):
    return [
        "--mount",
        f"type=bind,src={src},dst={dst}" + ("" if writable else ",readonly"),
    ]


class Linux:
    def __init__(self, cfg, db=None):
        self.db = db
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

    def active_grant(self, room, planning):
        if self.db is not None:
            row = self.db.execute(
                "SELECT grant_id FROM room_grant WHERE room=? AND planning=? AND state='active'",
                (room, planning),
            ).fetchone()
            if row:
                return row[0]
        return None

    def profile(self, room, grant):
        return self.root / "rooms" / room / "grant-profiles" / str(uuid.UUID(grant))

    def project_context(self, room, planning):
        if planning:
            return "default"
        active = self.active_grant(room, planning)
        if active:
            return "codex-grant-" + active
        marker = self.root / "rooms" / room / "execution-context"
        return marker.read_text() if marker.is_file() else None

    def worker(self, room, project=None, *, planning=False, initialize_home=False, hosted_run=None, preview_cli=None, project_cli=None, candidate=None):
        base = self.root / "rooms" / room
        home = private(base / ("plan-home" if planning else "home"))
        grant = candidate or self.active_grant(room, planning)
        context = ("default" if planning else "codex-grant-" + grant) if grant else self.project_context(room, planning)
        config = self.profile(room, grant) if grant else home / ".config" / "miy"
        if planning and not initialize_home:
            # One rotating credential and one CLI lock per plan grant, across workers.
            # Keep the configuration, source and outputs read-only to the planner.
            private(config)
            destination = "/home/work/.config/miy"
            home_mount = [
                "--tmpfs",
                f"/home/work:rw,nosuid,nodev,size=32m,uid={os.getuid()},gid={os.getgid()},mode=0700",
                *mount(config, destination),
                *mount(private(config / "credentials"), destination + "/credentials", writable=True),
                *mount(private(config / "auth-locks"), destination + "/auth-locks", writable=True),
            ]
        else:
            home_mount = mount(home, "/home/work", writable=True)
            if grant:
                cli_mountpoint(home)
                # Keep caches in the existing home; only the CLI profile rotates.
                home_mount += mount(private(config), "/home/work/.config/miy", writable=True)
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
            + (["-e", "MIY_CONTEXT=" + context] if context else [])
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
        )

    def controller(self, owner, links, auth_file=None, *, context):
        mcp_args = ["--context", context, "mcp"] if context else ["mcp"]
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
                *(["-c", "shell_environment_policy.set.MIY_CONTEXT=" + json.dumps(context)] if context else []),
                "-c",
                'mcp_servers.miy_app.command="/work/app/.miy-tools/miy"',
                "-c",
                "mcp_servers.miy_app.args=" + json.dumps(mcp_args),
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
