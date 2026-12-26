"""Run one named, opt-in MIY test. Libtest returns 0 even if nothing matched."""
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def run_ignored(case, *, env=None, log=None, timeout=None, binary=None):
    if binary:
        cmd = [binary]
    else:
        cargo = shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")
        cmd = [cargo, "test", "--locked", "-p", "miy", "--bin", "miy", "--"]
    cmd += ["--ignored", "--exact", case, "--format", "pretty", "--color", "never"]
    if log:
        cmd.append("--show-output")
    result = subprocess.run(cmd, cwd=ROOT, env=env, timeout=timeout,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    matched = result.stdout.splitlines().count(f"test {case} ... ok")
    if log:
        log.write_text(result.stdout)
    else:
        print(result.stdout, end="")
    if result.returncode == 0 and matched != 1:
        print(f"Expected one passing test for {case}, observed {matched}", file=sys.stderr)
        return 1
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(run_ignored(sys.argv[1]))
