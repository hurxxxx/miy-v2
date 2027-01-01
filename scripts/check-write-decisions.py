#!/usr/bin/env python3
"""Refuse server writes that can commit without an in-transaction decision.

An authorized write commits through `policy::Write`: its transaction decides after
its locks and writes, and only the decided transaction commits. This check keeps new
code on that path. It reads the server sources and fails when

- a function opens a raw transaction (`.begin()`) and is not listed below, or
- a function that receives a `Principal` runs an INSERT, UPDATE or DELETE without
  `Write::begin` and is not listed below, or
- a listed function no longer needs its entry (the list stays exact).

Every entry says why the function is not an authorized write. Regression modules,
`integration.rs` and `#[cfg(test)]` code are not scanned.

Usage: scripts/check-write-decisions.py [--root crates/miy/src]
"""
import argparse
import pathlib
import re
import sys

REASONS = {
    "signup-intake": "anonymous, rate-limited signup requests only; creating the account requires a separate administrator approval",
    "support-intake": "explicit anonymous report intake; bounded unverified data, no authenticated authority or identity",
    "account-link": "completes an administrator's one-time link without a session; the transaction re-checks the link and that its issuer is still an enabled administrator",
    "user-switch": "exchanges an administrator's one-time switch code without a session; the transaction consumes the code and re-checks that the target is enabled and its issuer is still an enabled administrator (the issue itself is a decided policy::Write)",
    "identity": "signs a user in or issues a session; identity, not an app decision",
    "own": "reduces the caller's own credential or lease; the owner condition is in the statement",
    "snapshot": "read-only snapshot transaction",
    "app-migration": "worker runs SQLx migrations on the assigned app database, never the Core database",
    "worker": "worker bookkeeping without a request principal",
    "host-catalog": "local catalog-sync command with operator database access and publisher catalog input",
    "write-type": "the policy::Write type itself",
    "local-files": "CLI-only private Docker storage pool, no Core writes. The live preview grant and approval are checked again before commit",
}

# (module, function): reason key
TRANSACTIONS = {
    ("auth.rs","logout"): "own",
    ("session_control.rs","bind_codex"): "identity",
    ("session_control.rs","backchannel"): "identity",
    ("session_control.rs","emergency"): "own",
    ("accounts.rs", "request_signup"): "signup-intake",
    ("support.rs", "submit"): "support-intake",
    ("accounts.rs", "complete"): "account-link",
    ("accounts.rs", "claim_reset"): "account-link",
    ("accounts.rs", "change_password"): "account-link",
    ("accounts.rs", "finish_reset"): "identity",
    ("auth.rs", "callback"): "identity",
    ("user_switch.rs", "exchange"): "user-switch",
    ("auth.rs", "development_session"): "identity",
    ("auth.rs", "session_by_hash"): "identity",
    ("auth_sessions.rs", "admit"): "identity",
    ("auth_sessions.rs", "approve"): "identity",
    ("auth_sessions.rs", "decide_browser"): "identity",
    ("auth_sessions.rs", "exchange_code"): "identity",
    ("auth_sessions.rs", "exchange_device"): "identity",
    ("auth_sessions.rs", "limits"): "identity",
    ("auth_sessions.rs", "rotate"): "identity",
    ("cli_auth.rs", "revoke_legacy"): "own",
    ("delegations.rs", "revoke"): "own",
    ("database_lifecycle.rs", "delete_app"): "worker",
    ("development.rs", "close"): "own",
    ("app_frames.rs", "close"): "own",
    ("job_api.rs", "events"): "snapshot",
    ("policy/account_access.rs", "read"): "snapshot",
    ("inspection/data.rs", "begin"): "snapshot",
    ("official_catalog.rs", "sync"): "host-catalog",
    ("server_build.rs", "logs"): "snapshot",
    ("server_build.rs", "append_log"): "worker",
    ("runtime.rs", "finish_job"): "worker",
    ("runtime.rs", "record_failed_prepare"): "worker",  # reconcile DB status after a failed job
    ("runtime/activation.rs", "activate"): "worker",
    ("runtime/activation.rs", "finish_failed_deployment"): "worker",
    ("runtime_health.rs", "record"): "worker",
    ("runtime_health.rs", "scan"): "worker",
    ("preview/local_files.rs", "handle"): "local-files",
    ("storage.rs", "sweep"): "worker",
    ("storage.rs", "prepare_completion_digest"): "worker",
    ("storage.rs", "relocate"): "worker",
    ("storage.rs", "verify"): "worker",
    ("server_build_worker.rs", "tick"): "worker",
    ("worker.rs", "verify_migrations"): "snapshot",
    ("worker.rs", "prepare_resource"): "app-migration",
    ("policy.rs", "begin"): "write-type",
}
WRITERS = {
    ("session_control.rs","activity"): "identity",
    ("preview_auth.rs", "start"): "identity",
    ("preview_auth.rs", "authorize"): "identity",
    ("preview_auth.rs", "exchange"): "identity",
    ("auth.rs", "session_by_hash"): "identity",
    ("auth_sessions.rs", "approve"): "identity",
    ("auth_sessions.rs", "decide_browser"): "identity",
    ("auth_sessions.rs", "principal"): "identity",  # only authenticated last-used time, never grant or extend access
    ("auth_sessions.rs", "revoke_session"): "own",
    ("cli_auth.rs", "revoke_legacy"): "own",
    ("delegations.rs", "revoke"): "own",
    ("development.rs", "close"): "own",
    ("app_frames.rs", "close"): "own",
}

FUNCTION = re.compile(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?(?:async\s+)?fn\s+([a-z_0-9]+)")
WRITE = re.compile(r"INSERT INTO|UPDATE [a-z_]+ SET|DELETE FROM")
PRINCIPAL = re.compile(r"Principal|:\s*P\s*[,)]")
TEST_CODE = re.compile(r"^#\[cfg\((?:all\()?test")


def functions(path):
    """(name, signature, body) per function, up to the file's first test module."""
    found, current = [], None
    for line in path.read_text(encoding="utf-8").splitlines():
        if TEST_CODE.match(line):
            break
        match = FUNCTION.match(line)
        if match:
            current = {"name": match.group(1), "signature": "", "body": [], "open": True}
            found.append(current)
        if current is None:
            continue
        if current["open"]:
            current["signature"] += line + "\n"
            if line.rstrip().endswith(("{", ";")):
                current["open"] = False
        else:
            current["body"].append(line)
    return [(f["name"], f["signature"], "\n".join(f["body"])) for f in found]


def check(root):
    problems, used_transactions, used_writers = [], set(), set()
    root = pathlib.Path(root)
    # Rust submodules inherit cfg(test) from their parent declaration in main.rs.
    main = root / "main.rs"
    test_modules = set()
    if main.exists():
        test_only = r'(?m)^#\[cfg\((?:test|all\(test, feature = "server"\))\)\]\nmod (\w+);$'
        test_modules.update(re.findall(test_only, main.read_text(encoding="utf-8")))
    for path in sorted(root.rglob("*.rs")):
        if path.relative_to(root).parts[0] in test_modules:
            continue
        if path.name.endswith("_regression.rs") or path.name == "integration.rs":
            continue
        source = path.relative_to(root).as_posix()
        for name, signature, body in functions(path):
            key = (source, name)
            if ".begin()" in body:
                if key in TRANSACTIONS:
                    used_transactions.add(key)
                else:
                    problems.append(f"{source}: {name} opens a transaction outside policy::Write")
            if PRINCIPAL.search(signature) and WRITE.search(body) and "Write::begin" not in body:
                if key in WRITERS:
                    used_writers.add(key)
                else:
                    problems.append(f"{source}: {name} writes for a principal outside policy::Write")
    for key in sorted(set(TRANSACTIONS) - used_transactions):
        problems.append(f"{key[0]}: {key[1]} is listed for a raw transaction it no longer opens")
    for key in sorted(set(WRITERS) - used_writers):
        problems.append(f"{key[0]}: {key[1]} is listed as a principal writer it no longer is")
    return problems


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", default=str(pathlib.Path(__file__).resolve().parent.parent / "crates/miy/src"))
    args = parser.parse_args()
    assert set(TRANSACTIONS.values()) | set(WRITERS.values()) <= set(REASONS)
    problems = check(args.root)
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        return 1
    print(f"PASS write decisions: {len(TRANSACTIONS)} listed transactions, {len(WRITERS)} listed writers")
    return 0


if __name__ == "__main__":
    sys.exit(main())
