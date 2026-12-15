#!/usr/bin/env python3
"""Check a sample of attached app files across installation roots on Linux.

Read tab-separated installation UUID, file UUID, size and SHA-256 from stdin.
Only the aggregate outcome is printed. Use --verify-bytes for owned test data.
"""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import sys
import uuid


@contextmanager
def directory(path, parent=None, *, optional=False):
    try:
        fd = os.open(path, os.O_DIRECTORY | os.O_NOFOLLOW | os.O_RDONLY, dir_fd=parent)
    except FileNotFoundError:
        if not optional:
            raise
        yield None
        return
    try:
        yield fd
    finally:
        os.close(fd)


def check_blob(folder, file, size, sha, verify_bytes):
    name = file + ".blob"
    try:
        info = os.stat(name, dir_fd=folder, follow_symlinks=False)
    except FileNotFoundError:
        return None
    if not stat.S_ISREG(info.st_mode) or info.st_size != size or info.st_nlink != 1:
        raise ValueError("invalid storage entry")
    if verify_bytes:
        fd = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=folder)
        with os.fdopen(fd, "rb") as stream:
            current = os.fstat(fd)
            if (not os.path.samestat(current, info) or not stat.S_ISREG(current.st_mode)
                    or current.st_nlink != 1 or current.st_size != size):
                raise ValueError("changed during check")
            if hashlib.file_digest(stream, "sha256").hexdigest() != sha:
                raise ValueError("file digest mismatch")
    return info.st_dev, info.st_ino


def inspect(artifacts, lines, verify_bytes):
    sample = {}
    for line in lines:
        installation, file, size, sha = line.rstrip("\n").split("\t")
        if (str(uuid.UUID(installation)) != installation or str(uuid.UUID(file)) != file
                or file in sample or not re.fullmatch(r"[0-9]+", size)
                or not re.fullmatch(r"[a-f0-9]{64}", sha)):
            raise ValueError("invalid storage sample")
        sample[file] = (installation, int(size), sha)
    roots = {row[0] for row in sample.values()}
    if len(roots) < 2:
        return {"verdict": "NOT_RUN", "reason": "need_multiple_installations"}
    nodes = set()
    misplaced = missing = duplicated = 0
    with directory(artifacts) as base, directory(".files", base) as files:
        for installation in roots:
            with directory(installation, files) as folder:
                for file, (owner, size, sha) in sample.items():
                    # Never read the contents of a file in a different installation.
                    check = verify_bytes and owner == installation
                    legacy = check_blob(folder, file, size, sha, check)
                    with directory(file[:2], folder, optional=True) as shard:
                        current = None if shard is None else check_blob(shard, file, size, sha, check)
                    matches = [node for node in (legacy, current) if node is not None]
                    if owner != installation:
                        misplaced += len(matches)
                    elif not matches:
                        missing += 1
                    else:
                        duplicated += int(len(matches) > 1 or matches[0] in nodes)
                        nodes.add(matches[0])
    return {
        "verdict": "FAIL" if misplaced or missing or duplicated else "PASS",
        "installations": len(roots), "files": len(sample), "inodes": len(nodes),
        "crossInstallationChecks": (len(roots) - 1) * len(sample),
        "misplaced": misplaced, "missing": missing, "duplicates": duplicated,
        "verifiedDigests": bool(verify_bytes),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifacts", type=Path, required=True)
    parser.add_argument("--verify-bytes", action="store_true")
    args = parser.parse_args()
    try:
        result = inspect(args.artifacts, sys.stdin, args.verify_bytes)
    except (OSError, ValueError):
        result = {"verdict": "FAIL", "reason": "invalid_sample_or_storage"}
    print(json.dumps(result, sort_keys=True))
    return {"PASS": 0, "FAIL": 1, "NOT_RUN": 2}[result["verdict"]]


if __name__ == "__main__":
    sys.exit(main())
