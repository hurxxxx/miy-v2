#!/usr/bin/env python3
"""Build a private, immutable portal-materials directory from a reviewed selection.

No folder discovery, network access or in-place publication. Paths are relative
to the selection's directory. Only an operator should prepare a selection.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
from tempfile import TemporaryDirectory

LIMIT = 32 * 1024 * 1024
KINDS = {".html": "demo", ".png": "image", ".jpg": "image", ".jpeg": "image",
         ".pdf": "pdf", ".md": "markdown", ".csv": "csv", ".json": "json", ".txt": "text"}
TOPICS = {"promotion", "design", "portal", "cli", "codex", "agents", "platform", "review"}
RASTER = (b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff")


def build(selection, output):
    items = json.loads(selection.read_text(encoding="utf-8"))
    base = selection.resolve().parent
    if output.exists() or output.is_symlink():
        raise FileExistsError("Use a new staging directory")
    if not isinstance(items, list):
        raise ValueError("Expected a list of reviewed items")
    with TemporaryDirectory(dir=output.parent) as tmp:
        staging = Path(tmp)
        objects = staging / "objects"
        objects.mkdir(mode=0o700)

        def store(name, kind):
            path = base
            for part in Path(name).parts:
                if not re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9_.-]*", part):
                    raise ValueError("Invalid source path")
                path = path / part
                if path.is_symlink():
                    raise ValueError("Symlinks are not allowed")
            if not path.is_file() or not 0 < path.stat().st_size <= LIMIT:
                raise ValueError("Expected a nonempty file of at most 32 MiB")
            if KINDS.get(path.suffix.lower()) != kind:
                raise ValueError("Unexpected source type")
            data = path.read_bytes()
            if kind == "image" and not data.startswith(RASTER):
                raise ValueError("A preview must be a PNG or JPEG")
            if kind == "pdf" and not data.startswith(b"%PDF-"):
                raise ValueError("Invalid PDF")
            if kind not in ("pdf", "image"):
                data.decode("utf-8")
            digest = hashlib.sha256(data).hexdigest()
            target = objects / digest
            if not target.exists():
                target.write_bytes(data)
                target.chmod(0o600)
            return digest, len(data)

        catalog = []
        ids, originals = set(), set()
        for item in items:
            key = item["id"]
            if not re.fullmatch(r"[A-Za-z0-9_-]{1,100}", key) or key in ids:
                raise ValueError("Invalid or duplicate id")
            ids.add(key)
            meta = {k: item[k] for k in ("title", "summary", "topic", "date")}
            if not all(isinstance(v, str) for v in meta.values()) or not meta["title"].strip():
                raise ValueError("Missing metadata")
            if meta["topic"] not in TOPICS:
                raise ValueError("Unknown topic")
            source = item["source"]
            name = Path(source).name
            kind = KINDS.get(Path(name).suffix.lower())
            if not kind or len(name) > 180:
                raise ValueError("Unsupported file")
            digest, size = store(source, kind)
            if digest in originals:
                raise ValueError("Duplicate original")
            originals.add(digest)
            pages = [store(page, "image")[0] for page in item.get("pages", [])]
            if (kind == "pdf") != bool(pages):
                raise ValueError("Only PDFs require page images")
            cover = digest if kind == "image" else pages[0] if pages else None
            if item.get("cover"):
                if kind == "image":
                    raise ValueError("An image always previews its original")
                cover = store(item["cover"], "image")[0]
            catalog.append(dict(id=key, **meta, kind=kind, filename=name, size=size,
                                digest=digest, cover=cover, pages=pages))
        index = staging / "catalog.json"
        index.write_text(json.dumps({"version": 1, "items": catalog}, ensure_ascii=False) + "\n",
                         encoding="utf-8")
        index.chmod(0o600)
        if index.stat().st_size > 2 * 1024 * 1024:
            raise ValueError("Catalog exceeds 2 MiB")
        staging.rename(output)
        print(f"Prepared {len(catalog)} items in {output}")


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("selection", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    build(args.selection, args.output)
