"""Readiness diagnosis: classify a failed check, keep bounded private evidence and probe the host."""

import asyncio
import http.client
import json
import os
import re
import shutil
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

from native import Failure, RpcRejected
from sandbox import IMAGE, mount

STEPS = (
    ("miy_connection", "MIY CLI 연결과 앱 등록 확인"),
    ("dev_grant", "앱 dev 위임 확인"),
    ("component_sync", "컴포넌트 동기화"),
    ("harness", "하네스 검사"),
    ("doctor", "개발 환경 진단"),
    ("codex_session", "Codex 세션 시작"),
    ("thread", "대화 준비"),
    ("project_mcp", "프로젝트 MCP 확인"),
)
LABELS = dict(STEPS)
# What the console offers for each kind of failure. Only "project" opens a repair turn.
REMEDY = {
    "transient": "retry",
    "delegation": "retry",
    "reapprove": "approve",
    "subscription": "demo",
    "project": "repair",
    "operator": "operator",
    "denied": "report",
    "platform": "report",
}
RESTORABLE = ("transient", "project", "operator")
REPAIR_CYCLES = 2
RPC_CLOSED = "Codex 연결이 종료됐습니다"
CODE = re.compile(r"[a-z][a-z0-9_.-]{0,95}")
TRANSIENT = {
    "network_timeout", "network_request_failed", "authentication_in_use", "context_config_in_use",
    "auth_service_unavailable", "service_unavailable", "rate_limited", "unexpected_http_status",
}
# The personal approval ended: only its owner can renew it.
REAPPROVE = {
    "login_required", "unauthorized", "reauthentication_required", "session_expired_or_revoked",
    "invalid_grant", "refresh_result_unavailable", "refresh_reuse_detected", "credential_not_found",
    "authentication_subject_mismatch", "user_disabled", "access_denied",
}
# The workspace delegation was rejected: the runtime issues a new one from the personal approval.
DELEGATION = {
    "login_required", "unauthorized", "reauthentication_required", "session_expired_or_revoked",
    "delegation_expired_or_revoked", "refresh_result_unavailable", "refresh_reuse_detected",
    "delegation_scope_denied", "context_not_found", "credential_not_found",
}
PROJECT_STEPS = ("component_sync", "harness", "doctor")
TOOL_CHECKS = {"cargo", "rustc", "rustfmt", "node", "pnpm", "git", "rustLinker", "docker", "dockerEngine", "imagePlatform"}
INFRASTRUCTURE = re.compile(
    r"cannot connect to the docker daemon|permission denied while trying to connect|no such image|"
    r"unable to find image|network \S+ not found|error response from daemon|oci runtime|exec format error",
    re.I,
)
SECRET = re.compile(
    r"eyJ[\w-]{8,}\.[\w-]{8,}\.[\w-]{4,}|miy_[a-z]+_[A-Za-z0-9]{16,}|(?i:bearer)\s+[\w.~+/=-]{12,}"
    r"|(?i:(?:token|secret|password|authorization|cookie)\"?\s*[:=]\s*\"?)[^\s\",}]{8,}"
)


def marked(error, **fields):
    """Attach private diagnostic fields to a failure. Its browser text does not change."""
    for key, value in fields.items():
        if getattr(error, key, None) is None:
            setattr(error, key, value)
    return error


def scrub(text):
    return SECRET.sub("[redacted]", text)


def bounded(value, limit):
    text = scrub(value if isinstance(value, str) else json.dumps(value, ensure_ascii=False, default=str))
    return text if len(text) <= limit else text[:limit] + "…"


def evidence(error):
    """Private record of one failure. Typed CLI errors are safe by contract; other output is bounded."""
    detail = getattr(error, "detail", None) or {}
    record = {"type": type(error).__name__, "status": getattr(error, "status", None)}
    if isinstance(error, Failure):
        record["message"] = bounded(str(error), 500)
    for key, limit in (("error", 8000), ("stderr", 3000)):
        value = detail.get(key) or (getattr(error, "stderr", None) if key == "stderr" else None)
        if isinstance(value, bytes):
            value = value.decode(errors="replace")
        if value:
            record[key] = bounded(value, limit)
    if detail.get("exit") is not None:
        record["exit"] = detail["exit"]
    return record


def doctor_kind(report):
    """Which side must act on a failed development diagnosis."""
    checks = report.get("checks") if isinstance(report, dict) else None
    failed = [c for c in checks or () if isinstance(c, dict) and c.get("required") and c.get("status") != "pass"]
    ids = {str(c.get("id")) for c in failed}
    if ids & TOOL_CHECKS:
        return "operator", "toolchain_unavailable"
    if ids and all(i.startswith("project") for i in ids):
        return "project", "diagnostic_failed"
    return "platform", "diagnostic_failed"


def classify(error, step=None):
    """(kind, code) of a readiness failure. Unknown faults are never treated as repairable."""
    kind, code = getattr(error, "kind", None), getattr(error, "code", None)
    if kind:
        return kind, code or kind
    if isinstance(error, TimeoutError):
        return "transient", "timeout"
    if isinstance(error, OSError):
        return "operator", "disk_full" if getattr(error, "errno", None) == 28 else "host_io_error"
    if not isinstance(error, Failure):
        return "platform", "unexpected_" + type(error).__name__.lower()[:40]
    text = str(error)
    detail = getattr(error, "detail", None) or {}
    typed = detail.get("error") if isinstance(detail.get("error"), dict) else None
    code = text if CODE.fullmatch(text) else None
    if text.startswith(RPC_CLOSED):
        return "transient", "codex_connection_closed"
    if isinstance(error, RpcRejected):
        return "platform", "codex_request_rejected"
    if code in TRANSIENT or getattr(error, "status", 0) >= 500:
        return "transient", code or "service_unavailable"
    origin = getattr(error, "origin", None)
    if origin == "personal" and code in REAPPROVE:
        return "reapprove", code
    if origin == "project" and code in DELEGATION:
        return "delegation", code
    if code == "forbidden":
        return "denied", code
    if code == "diagnostic_failed" and typed:
        return doctor_kind(typed.get("details"))
    if typed and origin == "project" and step in PROJECT_STEPS:
        return "project", code or "project_check_failed"
    if detail and not typed:
        errors = str(detail.get("stderr") or "")
        if "no space left on device" in errors.lower():
            return "operator", "disk_full"
        if detail.get("exit") in (125, 126, 127, 137) or INFRASTRUCTURE.search(errors):
            return "operator", "runner_unavailable"
        return "platform", "cli_output_invalid"
    return "platform", code or "unclassified"


def repair_prompt(result, record):
    """The instruction a repair turn starts from. Evidence is the project CLI's own typed error."""
    commands = {
        "component_sync": "miy component sync",
        "harness": "miy app check --harness-only",
        "doctor": "miy doctor --for develop",
        "project_mcp": "miy doctor --for develop",
        "thread": "miy app setup",
    }
    step = result.get("step")
    lines = [
        f"작업공간 준비 검사의 '{result.get('label') or step}' 단계가 실패했습니다 (코드 {result.get('code')}).",
        "원인을 프로젝트 안에서 찾아 고쳐 주세요. 권한이나 자격증명은 바꾸지 말고, 프로젝트 파일과 설정만 수정합니다.",
    ]
    if result.get("code") == "project_bundle_invalid":
        lines.append("Git 기준 커밋의 miy.bundle.json을 확인하고 프로젝트의 원래 번들 잠금 파일을 복원하세요.")
    elif step in commands:
        lines.append(f"먼저 `{commands[step]}`를 직접 실행해 현재 오류를 확인하세요.")
    if step in ("project_mcp", "thread"):
        lines.append("프로젝트 CLI·MCP 설정이나 지침이 손상됐다면 전역 CLI로 `miy app setup`을 실행해 복구합니다.")
    lines.append("수정 후 `miy component sync`, `miy app check --harness-only`, `miy doctor --for develop`가 모두 통과하는지 확인하고 "
                 "무엇을 고쳤는지 알려 주세요. 고칠 수 없는 원인이면 수정하지 말고 이유를 설명해 주세요.")
    typed = (record or {}).get("error")
    if typed:
        lines += ["", "검사가 남긴 오류:", "```json", bounded(typed, 6000), "```"]
    return "\n".join(lines)


def report_text(origin, result, records, host, versions):
    """User-submitted report with bounded, scrubbed workspace diagnostics."""
    lines = [
        "[Codex 콘솔 준비 검사 자동 진단]",
        f"console: {origin}",
        f"step: {result.get('step')} ({result.get('label')})",
        f"kind: {result.get('kind')}  code: {result.get('code')}  remedy: {result.get('remedy')}",
        f"automatic re-checks used: {result.get('cycles', 0)}",
        "versions: " + json.dumps(versions, ensure_ascii=False, sort_keys=True),
        "host: " + json.dumps(host, ensure_ascii=False, sort_keys=True),
        "",
        "recent checks (newest first):",
    ]
    for row in records:
        stamp = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(row["at"] / 1000))
        lines.append(f"- {stamp} step={row['step']} kind={row['kind']} code={row['code']}")
    if records:
        lines += ["", "latest evidence:", bounded(json.loads(records[0]["detail"]), 14000)]
    return bounded("\n".join(lines), 30000)


class Host:
    """What every workspace needs from this installation. Issue texts name no path or identity."""

    def __init__(self, cfg, credential_expiry, linux=None):
        self.cfg = cfg
        self.credential_expiry = credential_expiry
        self.linux = linux
        self.state = None
        self.due = 0

    def summary(self):
        return self.state

    def blocking(self):
        return next((i for i in (self.state or {}).get("issues", ()) if i["level"] == "fail"), None)

    def stale(self):
        self.due = 0

    async def command(self, *args, timeout=15):
        """Exit status of a host command, or None when it cannot run or does not finish."""
        try:
            p = await asyncio.create_subprocess_exec(
                *args, stdin=asyncio.subprocess.DEVNULL, stdout=asyncio.subprocess.DEVNULL,
                stderr=asyncio.subprocess.DEVNULL)
        except OSError:
            return None
        try:
            return await asyncio.wait_for(p.wait(), timeout)
        except TimeoutError:
            p.kill()
            await p.wait()
            return None

    def runner(self):
        """A workspace runner with the tool mounts every project command gets, testing its tools.
        The service cannot see every mounted directory itself; the container engine can."""
        cfg = self.cfg
        tools = [(key, target, test) for key, target, test in (
            ("toolchain", "/tools/rust", "-x /tools/rust/bin/cargo"),
            ("node", "/tools/node", "-x /tools/node/bin/node"),
            ("pnpm", "/tools/pnpm-package", "-r /tools/pnpm-package/bin/pnpm.cjs"),
        ) if cfg.get(key)]
        tests = ["-x /tools/miy", "-x /tools/codex", *(test for _, _, test in tools)]
        return [*self.linux.docker(), *(part for key, target, _ in tools for part in mount(cfg[key], target)),
                IMAGE, "sh", "-c", " && ".join("test " + test for test in tests)]

    def portal(self):
        url = self.cfg["portal"] + "/api/v1/capabilities"
        try:
            with urllib.request.urlopen(url, timeout=8) as reply:
                if reply.status != 200 or reply.geturl() != url:
                    return False
                body = reply.read(65537)
                if len(body) > 65536:
                    return False
                caps = json.loads(body)
                return (isinstance(caps, dict) and caps.get("cliContractVersion") == 1
                        and isinstance(caps.get("features"), list) and "auth.delegations.v1" in caps["features"])
        except urllib.error.HTTPError as error:
            error.close()
            return False
        except (OSError, ValueError, http.client.HTTPException):
            return False

    async def probe(self):
        cfg, issues = self.cfg, []

        def add(name, level, text):
            issues.append({"id": name, "level": level, "text": text})

        started = await self.command(*self.runner(), timeout=60) if self.linux else 0
        if started != 0:
            # Name the cause when the engine can tell; otherwise the runner itself is the finding.
            if await self.command("docker", "version", "--format", "{{.Server.Version}}") != 0:
                add("runner_engine", "fail", "작업공간 실행 엔진(Docker)에 연결할 수 없습니다.")
            elif await self.command("docker", "image", "inspect", "--format", "{{.Id}}", IMAGE) != 0:
                add("runner_image", "fail", "작업공간 실행 이미지가 없습니다.")
            elif await self.command("docker", "network", "inspect", "--format", "{{.Name}}", "miy-codex-isolated") != 0:
                add("runner_network", "fail", "작업공간 격리 네트워크가 없습니다.")
            elif started == 1:
                add("tools", "fail", "작업공간에서 CLI·Codex·빌드 도구를 사용할 수 없습니다.")
            else:
                add("runner_start", "fail", "작업공간 실행기를 시작할 수 없습니다.")
        tools = Path(cfg["tools"])
        # The service runs this CLI itself for personal approvals and fault reports.
        if not os.access(tools / "miy", os.X_OK):
            add("host_cli", "fail", "콘솔의 MIY CLI를 실행할 수 없습니다.")
        try:
            catalog = json.loads((tools.parent / "archives" / "index.json").read_bytes())
            if not isinstance(catalog, dict) or not catalog:
                raise ValueError
        except (OSError, ValueError):
            add("cli_catalog", "fail", "게시 CLI 목록을 읽을 수 없습니다.")
        try:
            if not isinstance(json.loads(Path(cfg["allowlist"]).read_bytes()), list):
                raise ValueError
        except (OSError, ValueError):
            add("allowlist", "fail", "콘솔 허용 목록을 읽을 수 없습니다.")
        try:
            remaining = await self.credential_expiry() - time.time()
        except (Failure, OSError, TimeoutError, ValueError, KeyError, TypeError):
            remaining = None
        if remaining is None or remaining <= 0:
            add("codex_auth", "fail", "서버 Codex 계정 인증이 만료됐거나 확인되지 않습니다.")
        elif remaining < 86400:
            add("codex_auth", "warn", f"서버 Codex 계정 인증이 약 {max(1, round(remaining / 3600))}시간 뒤 만료됩니다.")
        try:
            free = shutil.disk_usage(cfg["data"]).free
        except OSError:
            free = None
        if free is None or free < 1 << 30:
            add("disk", "fail", "작업공간 저장 공간이 부족합니다.")
        elif free < 3 << 30:
            add("disk", "warn", "작업공간 저장 공간이 3GB 미만입니다.")
        if not await asyncio.to_thread(self.portal):
            add("portal", "fail", "MIY 포털에 연결할 수 없습니다.")
        return issues

    async def refresh(self, interval=300):
        """Probe when due and log each state change once, without detail."""
        if time.monotonic() < self.due:
            return self.state
        self.due = time.monotonic() + interval
        issues = await self.probe()
        level = "fail" if any(i["level"] == "fail" for i in issues) else "warn" if issues else "ok"
        previous = (self.state or {}).get("issues")
        self.state = {"state": level, "issues": issues, "at": int(time.time() * 1000)}
        if previous != issues:
            print("console host check:", level, ",".join(i["id"] for i in issues) or "-", file=sys.stderr, flush=True)
        return self.state
