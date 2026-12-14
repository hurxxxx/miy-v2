"""Reconstitute a verified MIY build snapshot in an empty workspace."""

import shutil
import sys
import tarfile
from pathlib import Path

root = Path.cwd()
if any(root.iterdir()):
    raise SystemExit("nonempty destination")
blocked = {
    ".git",
    ".miy",
    ".miy-tools",
    ".codex",
    ".mcp.json",
    ".pi",
    ".gitmodules",
    ".config",
}
seen = set()
total = 0
with tarfile.open(fileobj=sys.stdin.buffer, mode="r|") as archive:
    for item in archive:
        path = Path(item.name)
        total += item.size
        if (
            not item.isfile()
            or path.is_absolute()
            or not path.parts
            or ".." in path.parts
            or blocked.intersection(path.parts)
            or path in seen
            or total > 64 << 20
            or len(seen) >= 10000
        ):
            raise SystemExit("invalid source member")
        seen.add(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("xb") as out:
            shutil.copyfileobj(archive.extractfile(item), out)
if not Path(".gitignore").exists():
    shutil.copyfile("/tools/project.gitignore", ".gitignore")
