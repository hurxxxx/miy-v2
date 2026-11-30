"""The trusted broker supplies this worker a single app-scoped grant on stdin."""

import subprocess
import sys
import tempfile

with tempfile.NamedTemporaryFile() as f:
    data = sys.stdin.buffer.read(65537)
    if len(data) > 65536:
        sys.exit(1)
    f.write(data)
    f.flush()
    common = ["/tools/miy", "--output", "json", "--no-input", "auth"]
    subprocess.run(
        common + ["logout", "--local-only"],
        check=False,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    sys.exit(
        subprocess.run(
            common + ["delegations", "import", "--credential-file", f.name], check=False
        ).returncode
    )
