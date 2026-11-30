"""Index this installation's immutable Linux CLI packages by their SDK bundle."""

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path


def main():
    repo, published, dest = map(Path, sys.argv[1:])
    dest.mkdir(exist_ok=True)
    catalog = {}
    for index in published.glob("*/release-index.json"):
        release = json.loads(index.read_bytes())
        commit = index.parent.name
        if release["commit"] != commit or not re.fullmatch("[a-f0-9]{40}", commit):
            continue
        found = subprocess.run(
            [
                "git",
                "-c",
                f"safe.directory={repo}",
                "-C",
                str(repo),
                "show",
                f"{commit}:crates/miy/src/bundle.rs",
            ],
            capture_output=True,
            check=False,
        )
        bundle = re.search(rb'pub const VERSION: &str = "([0-9.]+)";', found.stdout)
        if not bundle:
            continue
        version = tuple(map(int, release["version"].split(".")))
        key = bundle[1].decode()
        if key in catalog and tuple(catalog[key]["version"]) >= version:
            continue
        asset = next(
            x for x in release["assets"] if x["target"] == "x86_64-unknown-linux-gnu"
        )
        if asset["commit"] != commit or asset["version"] != release["version"]:
            raise ValueError("CLI provenance mismatch")
        name = f"miy-{release['version']}-x86_64-unknown-linux-gnu.tar.gz"
        if name != asset["file"]:
            raise ValueError("invalid published filename")
        catalog[key] = {
            "version": version,
            "source": index.parent / name,
            "sha256": asset["sha256"],
            "binary": asset["binarySha256"],
        }
    for item in catalog.values():
        source = item.pop("source")
        with source.open("rb") as f:
            if hashlib.file_digest(f, "sha256").hexdigest() != item["sha256"]:
                raise ValueError("package checksum mismatch")
        target = dest / (item["sha256"] + ".tar.gz")
        if not target.exists():
            if source.stat().st_mode & 4:
                try:
                    os.link(source, target)
                except OSError:
                    shutil.copyfile(source, target)
            else:
                shutil.copyfile(source, target)
    (dest / "index.new").write_text(json.dumps(catalog))
    (dest / "index.new").replace(dest / "index.json")
    print(f"Published MIY SDK bundles indexed: {len(catalog)}")


if __name__ == "__main__":
    main()
