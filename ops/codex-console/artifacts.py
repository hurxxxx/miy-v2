"""Room-scoped workspace files and immutable native output attachments."""

import asyncio
import base64
import binascii
import codecs
import hashlib
import heapq
import json
import mimetypes
import os
import re
import shutil
import stat
import tempfile
from contextlib import contextmanager
from pathlib import Path
from urllib.parse import unquote

from native import Failure
from sandbox import capture, private

EDIT_LIMIT = 1024 * 1024
OFFICE = {
    ".xlsx",
    ".xls",
    ".ods",
    ".docx",
    ".doc",
    ".odt",
    ".pptx",
    ".ppt",
    ".odp",
    ".rtf",
}
ROOTS = {"/work/app": "project", "/mnt/data": "outputs", "artifact:": "attachments"}
DIR = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
BLOCKED = {
    ".git",
    ".miy-tools",
    ".miy",
    ".codex",
    ".ssh",
    "credentials.json",
    "auth.json",
}


def visible(part):
    return (
        bool(part)
        and part not in {".", ".."} | BLOCKED
        and not part.startswith((".env", ".miy-edit-"))
        and all(ord(c) >= 32 for c in part)
        and "\\" not in part
    )


def location(path):
    if not isinstance(path, str) or len(path) > 4096:
        raise Failure("파일 경로를 확인해 주세요.", 400)
    path = path.removeprefix("sandbox:")
    path = path.removeprefix("file://")
    path = path.removeprefix("./")
    if not path.startswith(("/", "artifact:")):
        path = "/work/app/" + path
    for prefix, directory in ROOTS.items():
        if path == prefix or path.startswith(prefix + "/"):
            rest = path[len(prefix) :].strip("/")
            parts = rest.split("/") if rest else []
            if all(visible(part) for part in parts) and len(parts) < 96:
                return prefix, directory, parts
    raise Failure("작업공간에서 열 수 없는 경로입니다.", 404)


def revision(s):
    return f"{s.st_dev:x}-{s.st_ino:x}-{s.st_size:x}-{s.st_ctime_ns:x}"


@contextmanager
def directory(root, parts):
    fd = None
    try:
        fd = os.open(root, DIR)
        for part in parts:
            child = os.open(part, DIR, dir_fd=fd)
            os.close(fd)
            fd = child
        yield fd
    except (FileNotFoundError, NotADirectoryError, PermissionError, OSError) as e:
        raise Failure("파일이나 폴더를 열 수 없습니다.", 404) from e
    finally:
        if fd is not None:
            os.close(fd)


def regular(fd, name):
    if not name:
        raise Failure("파일을 선택해 주세요.", 400)
    n = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=fd)
    info = os.fstat(n)
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
        os.close(n)
        raise Failure("일반 파일만 열 수 있습니다.", 404)
    return os.fdopen(n, "rb")


class Files:
    def __init__(self, room):
        self.room = room

    def resolve(self, path):
        prefix, directory_name, parts = location(path)
        root = self.room / directory_name
        if directory_name != "project":
            private(root)
        return prefix, root, parts

    @contextmanager
    def open(self, path, version=None):
        _, root, parts = self.resolve(path)
        with (
            directory(root, parts[:-1]) as fd,
            regular(fd, parts[-1] if parts else "") as f,
        ):
            info = os.fstat(f.fileno())
            if version is not None and revision(info) != version:
                raise Failure("파일이 바뀌었습니다. 다시 열어 주세요.", 409)
            yield f, info

    def info(self, path):
        prefix, _, parts = self.resolve(path)
        with self.open(path) as (f, s):
            sample = f.read(EDIT_LIMIT + 1 if s.st_size <= EDIT_LIMIT else 8192)
        name = parts[-1]
        extension = Path(name).suffix.lower()
        mime = mimetypes.guess_type(name)[0] or "application/octet-stream"
        try:
            codecs.getincrementaldecoder("utf-8")().decode(
                sample, final=len(sample) == s.st_size
            )
            is_text = b"\x00" not in sample
        except UnicodeDecodeError:
            is_text = False
        kind = (
            "office"
            if extension in OFFICE
            else "pdf"
            if extension == ".pdf"
            else "html"
            if extension in {".htm", ".html"}
            else "markdown"
            if extension in {".md", ".markdown"}
            else mime.split("/")[0]
            if mime.startswith(("image/", "audio/", "video/"))
            else "text"
            if is_text
            else "binary"
        )
        return {
            "path": prefix + "/" + "/".join(parts),
            "name": name,
            "kind": kind,
            "mime": mime,
            "size": s.st_size,
            "version": revision(s),
            "editable": is_text
            and s.st_size <= EDIT_LIMIT
            and prefix != "artifact:"
            and kind in {"text", "markdown", "html", "image"},
        }

    def list(self, path, after=""):
        prefix, root, parts = self.resolve(path)
        base = "/".join([prefix, *parts])
        if not root.exists() and not parts:
            return {"entries": [], "more": False}
        with directory(root, parts) as fd:

            def entries():
                with os.scandir(fd) as it:
                    for e in it:
                        if not visible(e.name) or e.name <= after:
                            continue
                        if e.is_dir(follow_symlinks=False):
                            yield (e.name, True)
                        elif (
                            e.is_file(follow_symlinks=False)
                            and e.stat(follow_symlinks=False).st_nlink == 1
                        ):
                            yield (e.name, False)

            rows = heapq.nsmallest(251, entries())
        return {
            "entries": [
                {"name": n, "path": base + "/" + n, "directory": d}
                for n, d in rows[:250]
            ],
            "more": len(rows) > 250,
        }

    def create_copy(self, name, text):
        if (
            not isinstance(name, str)
            or "/" in name
            or not visible(name)
            or len(name.encode()) > 240
        ):
            raise Failure("파일 이름을 확인해 주세요.", 400)
        if (
            not isinstance(text, str)
            or "\x00" in text
            or len(text.encode()) > EDIT_LIMIT
        ):
            raise Failure("1 MiB 이하의 UTF-8 텍스트만 저장할 수 있습니다.", 413)
        root = private(self.room / "outputs")
        with directory(root, []) as fd:
            temp = ".miy-edit-" + os.urandom(16).hex()
            try:
                with os.fdopen(
                    os.open(
                        temp, os.O_EXCL | os.O_CREAT | os.O_WRONLY, 0o600, dir_fd=fd
                    ),
                    "wb",
                ) as f:
                    f.write(text.encode())
                try:
                    os.link(
                        temp, name, src_dir_fd=fd, dst_dir_fd=fd, follow_symlinks=False
                    )
                except FileExistsError as e:
                    raise Failure(
                        "같은 이름의 파일이 있습니다. 다른 이름을 입력하세요.", 409
                    ) from e
            finally:
                os.unlink(temp, dir_fd=fd)
        return self.info("/mnt/data/" + name)

    def save(self, path, version, text):
        if not isinstance(text, str) or not isinstance(version, str):
            raise Failure("파일과 버전을 확인해 주세요.", 400)
        raw = text.encode()
        if len(raw) > EDIT_LIMIT:
            raise Failure("편집 한도는 1 MiB입니다.", 413)
        if not self.info(path)["editable"]:
            raise Failure("이 파일은 읽기 전용입니다.", 403)
        _, root, parts = self.resolve(path)
        with directory(root, parts[:-1]) as fd, regular(fd, parts[-1]) as source:
            s = os.fstat(source.fileno())
            previous = source.read(EDIT_LIMIT + 1)
            if (
                b"\r\n" in previous
                and b"\n" not in previous.replace(b"\r\n", b"")
                and b"\r\n" not in raw
            ):
                raw = raw.replace(b"\n", b"\r\n")
            if previous.startswith(codecs.BOM_UTF8) and not raw.startswith(
                codecs.BOM_UTF8
            ):
                raw = codecs.BOM_UTF8 + raw
            if b"\x00" in raw or len(raw) > EDIT_LIMIT:
                raise Failure("UTF-8 텍스트 편집 한도는 1 MiB입니다.", 413)
            tmp = ".miy-edit-" + os.urandom(16).hex()
            with os.fdopen(
                os.open(tmp, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600, dir_fd=fd),
                "wb",
            ) as out:
                try:
                    out.write(raw)
                    out.flush()
                    os.fchmod(out.fileno(), s.st_mode & 0o777)
                    if (
                        revision(os.stat(parts[-1], dir_fd=fd, follow_symlinks=False))
                        != version
                    ):
                        raise Failure(
                            "다른 작업이 파일을 수정했습니다. 작성 중인 내용을 복사하고 다시 열어 주세요.",
                            409,
                        )
                    os.rename(tmp, parts[-1], src_dir_fd=fd, dst_dir_fd=fd)
                finally:
                    try:
                        os.unlink(tmp, dir_fd=fd)
                    except FileNotFoundError:
                        pass
        return self.info(path)

    def store(self, name, chunks):
        name = re.sub(r"[/\\\x00-\x1f]", "_", name)[:160]
        if not visible(name):
            name = "output.bin"
        root = private(self.room / "attachments")
        with tempfile.NamedTemporaryFile(dir=root) as tmp:
            digest = hashlib.sha256()
            for chunk in chunks:
                digest.update(chunk)
                tmp.write(chunk)
            tmp.flush()
            key = digest.hexdigest()
            target = private(root / key) / name
            if not target.exists():
                os.link(tmp.name, target)
        return {"name": name, "path": "artifact:/" + key + "/" + name}

    def snapshot(self, path):
        with self.open(path) as (f, s):
            if s.st_size > 64 << 20:
                return {"name": Path(path).name, "path": path}
            return self.store(Path(path).name, iter(lambda: f.read(256 * 1024), b""))

    def turn_outputs(self, since):
        root = self.room / "outputs"
        if not root.is_dir():
            return []
        entries = []
        budget = 64 << 20
        scanned = 0
        for base, dirs, names, fd in os.fwalk(root, follow_symlinks=False):
            dirs[:] = [n for n in dirs if visible(n)]
            for name in names:
                scanned += 1
                if scanned > 5000 or len(entries) >= 80:
                    return entries
                if not visible(name):
                    continue
                try:
                    st = os.stat(name, dir_fd=fd, follow_symlinks=False)
                    if (
                        not stat.S_ISREG(st.st_mode)
                        or st.st_nlink != 1
                        or st.st_ctime_ns // 1000000 < since
                    ):
                        continue
                    path = "/mnt/data/" + str((Path(base) / name).relative_to(root))
                    entry = (
                        self.snapshot(path)
                        if st.st_size <= budget
                        else {"name": name, "path": path}
                    )
                    budget = max(0, budget - st.st_size)
                    entries.append({**entry, "source": path})
                except (OSError, Failure):
                    continue
        return entries

    async def document(self, path, version):
        ext = Path(path).suffix.lower()
        if ext not in OFFICE:
            raise Failure("문서 형식을 확인해 주세요.", 400)
        with self.open(path, version) as (f, s):
            cache = private(self.room / "previews") / (
                hashlib.sha256(path.encode()).hexdigest() + ".json"
            )
            current = revision(s)
            if cache.exists():
                entry = json.loads(cache.read_bytes())
                if entry["version"] == current:
                    return entry["file"]
            if s.st_size > 64 << 20:
                raise Failure("64 MiB를 넘는 문서는 원본을 다운로드하세요.", 413)
            with tempfile.TemporaryDirectory(
                dir=private(self.room / "previews")
            ) as tmp:
                base = Path(tmp)
                source = base / ("document" + ext)
                with source.open("wb") as w:
                    await asyncio.to_thread(shutil.copyfileobj, f, w)
                # Input is a private copy. The converter sees only this file and its
                # own bounded tmpfs; the PDF leaves through stdout, never a writable host mount.
                cmd = [
                    "docker",
                    "run",
                    "--rm",
                    "--network=none",
                    "--read-only",
                    "--cap-drop=ALL",
                    "--security-opt=no-new-privileges",
                    "--user",
                    f"{os.getuid()}:{os.getgid()}",
                    "--memory=768m",
                    "--cpus=1",
                    "--pids-limit=100",
                    "--tmpfs",
                    "/tmp:rw,nosuid,nodev,size=192m,mode=1777",
                    "--tmpfs",
                    "/output:rw,nosuid,nodev,size=96m,mode=1777",
                    "--mount",
                    f"type=bind,src={source},dst=/input/{source.name},readonly",
                    "--entrypoint",
                    "/bin/sh",
                    "miy-codex-document-preview:1",
                    "-ec",
                    'timeout -k 3 55 libreoffice -env:UserInstallation=file:///tmp/profile --headless --convert-to pdf --outdir /output "$1" >/dev/null && cat /output/document.pdf',
                    "preview",
                    "/input/" + source.name,
                ]
                code, pdf = await capture(cmd, timeout=70, limit=64 << 20)
                if code or not pdf.startswith(b"%PDF-"):
                    raise Failure(
                        "문서를 미리보기로 변환할 수 없습니다. 원본을 다운로드하세요.",
                        422,
                    )
                rendered = self.store(Path(path).stem + ".pdf", [pdf])
                new = cache.with_suffix(".new")
                new.write_text(json.dumps({"version": current, "file": rendered}))
                new.replace(cache)
                return rendered


def native_files(files, item, thread, account):
    """Extract public App Server content from completed items, outside the event feed."""
    result = []

    def add(name, raw):
        if raw:
            result.append(files.store(name, [raw]))

    def binary(name, data, mime):
        if not isinstance(data, str):
            return
        if data.startswith("data:"):
            head, sep, data = data.partition(",")
            if not sep or not head.endswith(";base64"):
                return
            mime = head[5:-7]
        try:
            if len(data) <= 90_000_000:
                ext = mimetypes.guess_extension(str(mime).split(";")[0]) or ".bin"
                add(
                    name if Path(name).suffix else name + ext,
                    base64.b64decode(data, validate=True),
                )
        except (ValueError, binascii.Error):
            pass

    kind = item.get("type")
    if kind == "imageGeneration":
        saved = item.get("savedPath") or ""
        if isinstance(item.get("result"), str):
            binary("generated-image", item["result"], "image/png")
        if not result and isinstance(saved, str) and saved:
            try:
                result.append(files.snapshot(saved))
            except Failure:
                # The native controller uses an account home shared by this user's rooms.
                prefix = "/home/work/.codex/generated_images/" + str(thread) + "/"
                if (
                    thread
                    and saved.startswith(prefix)
                    and "/" not in saved[len(prefix) :]
                    and visible(saved[len(prefix) :])
                ):
                    with (
                        directory(
                            account, [".codex", "generated_images", thread]
                        ) as fd,
                        regular(fd, saved[len(prefix) :]) as f,
                    ):
                        result.append(
                            files.store(
                                Path(saved).name, iter(lambda: f.read(262144), b"")
                            )
                        )
    tool = item.get("result") if kind == "mcpToolCall" else {}
    tool = tool if isinstance(tool, dict) else {}
    parts = tool.get("content") or item.get("contentItems") or item.get("output") or []
    if kind == "functionCallOutput" and isinstance(parts, str):
        add("tool-output.txt", parts.encode())
    elif isinstance(parts, list):
        for part in parts:
            if not isinstance(part, dict):
                continue
            resource = part.get("resource") or part
            if not isinstance(resource, dict):
                continue
            name = (
                Path(str(resource.get("uri", "")).split("?")[0]).name or "tool-output"
            )
            mime = str(
                resource.get("mimeType") or resource.get("mime_type") or ""
            ).split(";")[0]
            if mime and not Path(name).suffix:
                name += mimetypes.guess_extension(mime) or ""
            if resource.get("blob") or part.get("data"):
                binary(
                    name,
                    resource.get("blob") or part.get("data"),
                    resource.get("mimeType"),
                )
            for key in ("imageUrl", "image_url", "audioUrl", "audio_url"):
                url = part.get(key)
                if isinstance(url, str) and url.startswith("data:"):
                    binary(name, url, None)
            if resource is not part and isinstance(resource.get("text"), str):
                add(name, resource["text"].encode())
    if isinstance(parts, list):
        texts = [
            p.get("text")
            for p in parts
            if isinstance(p, dict) and isinstance(p.get("text"), str)
        ]
        if sum(map(len, texts)) > 12000:
            add("tool-output.txt", "\n".join(texts).encode())
    if tool.get("structuredContent") is not None:
        add(
            "tool-result.json",
            json.dumps(
                tool["structuredContent"], ensure_ascii=False, indent=2
            ).encode(),
        )
    if kind == "fileChange":
        changes = item.get("changes") or []
        if (
            len(changes) > 60
            or sum(len(c.get("diff", "")) for c in changes if isinstance(c, dict))
            > 140000
        ):
            add(
                "file-changes.json",
                json.dumps(changes, ensure_ascii=False, indent=2).encode(),
            )
    if kind == "reasoning":
        for field in ("summary", "content"):
            vals = [t for t in item.get(field) or [] if isinstance(t, str)]
            if len(vals) > 32 or any(len(t) > 8000 for t in vals):
                add("reasoning-" + field + ".md", "\n\n".join(vals).encode())
    for field, name, limit in (
        ("text", "answer.md", 60000),
        ("aggregatedOutput", "command-output.txt", 24000),
    ):
        val = item.get(field)
        if isinstance(val, str) and len(val) > limit:
            add(name, val.encode())
    if kind == "agentMessage":
        for path in dict.fromkeys(
            re.findall(
                r"\]\(<?((?:sandbox:)?/mnt/data/[^)>\n]+)>?\)", item.get("text") or ""
            )
        ):
            try:
                entry = files.snapshot(unquote(path))
                result.append({**entry, "source": path})
            except Failure:
                continue
    return result
