"""Only the root-owned installed service directory is a local import source."""

import os
import runpy
import sys
from pathlib import Path

base = Path(__file__).resolve().parent
sys.path.insert(0, str(base))
runpy.run_path(
    str(
        base
        / (
            "owner.py"
            if os.environ.get("MIY_CODEX_OWNER_SERVICE") == "1"
            else "runtime.py"
        )
    ),
    run_name="__main__",
)
