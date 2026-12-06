"""MIY Codex console worker. The gateway supplies the authenticated subject over a private socket."""

import asyncio
import contextlib
import hashlib
import json
import os
import re
import sqlite3
import sys
import tempfile
import time
import uuid
from collections import defaultdict
from contextvars import ContextVar
from datetime import datetime
from pathlib import Path
from urllib.parse import urlencode

from artifacts import Files, native_files
from delivery import EXECUTION_ACTIONS, Delivery, GrantLookupUnavailable, RetiredApp, cli, grant_expiry, grant_lookup
from hosted import HostedPreviews
from native import Failure, Rpc, RpcRejected
from owner import demo_names
from planning import Planning
from readiness import (LABELS, REMEDY, REPAIR_CYCLES, RESTORABLE, STEPS, Host, classify, evidence, marked,
                       repair_prompt, report_text)
from sandbox import IMAGE, Linux, capture, private

# Stored and streamed fields are bounded so one long tool result cannot fill a reply.
TEXT_CAP = 60000
OUTPUT_CAP = 24000
LIVE_OUTPUT_CAP = 16000
DIFF_CAP = 160000
PAGE_BYTES = 1_500_000
POLL_SECONDS = 25
PHASES = ("commentary", "partial_answer", "final_answer")
DECISIONS = ("accept", "acceptForSession", "decline", "cancel")
browser_session = ContextVar("browser_session", default=None)
BUSY = ("starting", "running", "waiting")
USABLE = ("idle", "interrupted", "failed")
CHECK_PASSED = "프로젝트 CLI·MCP 연결 확인"
RETRY_DELAY = 2
APP_ID = re.compile(r"[a-z][a-z0-9-]{0,47}")
REGISTRATION_STATE = {
    "pending": "registration_pending",
    "rejected": "registration_rejected",
    "approved": "configured",
}
ERROR_HINTS = {
    "contextWindowExceeded": "대화가 모델의 컨텍스트 한도를 넘었습니다. 새 대화를 시작해 주세요.",
    "usageLimitExceeded": "Codex 사용 한도에 도달했습니다. 한도가 초기화된 뒤 다시 시도해 주세요.",
    "unauthorized": "Codex 계정 인증을 다시 확인해 주세요.",
    "badRequest": "모델이 요청을 처리하지 못했습니다.",
    "sandboxError": "프로젝트 실행 환경에서 오류가 발생했습니다.",
}


def uid(value):
    try:
        return str(uuid.UUID(value))
    except (ValueError, TypeError, AttributeError):
        raise Failure("대화를 찾을 수 없습니다.", 404) from None


def now_ms():
    return int(time.time() * 1000)


def clip(value, limit):
    if value is None:
        return ""
    value = value if isinstance(value, str) else str(value)
    return value if len(value) <= limit else value[:limit] + "\n…"


def question_replies(questions, native):
    return [
        {
            "question": q["question"],
            "answer": None if q.get("isSecret") or q.get("is_secret") else "\n".join(native[q["id"]]["answers"]),
        }
        for q in questions
    ]


def tail(value, limit):
    value = value or ""
    return value if len(value) <= limit else "…" + value[-limit:]


def number(value):
    return value if isinstance(value, int) and not isinstance(value, bool) else None


def command_actions(actions):
    out = []
    for a in (actions or [])[:20]:
        if not isinstance(a, dict):
            continue
        kind = a.get("type")
        if kind == "read":
            out.append(
                {
                    "type": "read",
                    "name": clip(a.get("name"), 300),
                    "path": clip(a.get("path"), 600),
                }
            )
        elif kind == "listFiles":
            out.append({"type": "list", "path": clip(a.get("path"), 600)})
        elif kind == "search":
            out.append(
                {
                    "type": "search",
                    "query": clip(a.get("query"), 300),
                    "path": clip(a.get("path"), 600),
                }
            )
        else:
            out.append({"type": "run"})
    return out


def tool_text(result):
    parts = []
    for c in (result or {}).get("content") or []:
        if isinstance(c, dict) and c.get("type") == "text":
            parts.append(str(c.get("text", "")))
    return clip("\n".join(parts), 12000)


def view(item):
    """Typed, bounded projection of a native thread item for the owner's browser."""
    t = item.get("type")
    if t == "agentMessage":
        kind, body = (
            "assistant",
            {
                "text": clip(item.get("text"), TEXT_CAP),
                "phase": item.get("phase") if item.get("phase") in PHASES else None,
            },
        )
    elif t == "reasoning":
        kind, body = (
            "reasoning",
            {
                "summary": [clip(s, 8000) for s in (item.get("summary") or [])[:32]],
                "content": [clip(s, 8000) for s in (item.get("content") or [])[:32]],
            },
        )
    elif t == "commandExecution":
        kind, body = (
            "command",
            {
                "command": clip(item.get("command"), 4000),
                "cwd": clip(item.get("cwd"), 600),
                "status": item.get("status"),
                "exitCode": number(item.get("exitCode")),
                "durationMs": number(item.get("durationMs")),
                "output": tail(item.get("aggregatedOutput"), OUTPUT_CAP),
                "actions": command_actions(item.get("commandActions")),
            },
        )
    elif t == "fileChange":
        budget, changes = DIFF_CAP, []
        for c in (item.get("changes") or [])[:300]:
            if not isinstance(c, dict):
                continue
            kind_info = c.get("kind") if isinstance(c.get("kind"), dict) else {}
            diff = c.get("diff") if isinstance(c.get("diff"), str) else ""
            take = diff[: max(0, budget)]
            budget -= len(take)
            changes.append(
                {
                    "path": clip(c.get("path"), 600),
                    "kind": kind_info.get("type"),
                    "movePath": clip(kind_info.get("move_path"), 600) or None,
                    "diff": take,
                    "truncated": len(take) < len(diff),
                }
            )
        kind, body = "fileChange", {"status": item.get("status"), "changes": changes}
    elif t in ("mcpToolCall", "dynamicToolCall"):
        error = item.get("error")
        kind, body = (
            "tool",
            {
                "server": clip(
                    item.get("server") or item.get("namespace") or "tool", 200
                ),
                "tool": clip(item.get("tool"), 200),
                "status": item.get("status"),
                "arguments": clip(
                    json.dumps(item.get("arguments"), ensure_ascii=False), 6000
                ),
                "result": tool_text(item.get("result"))
                if t == "mcpToolCall"
                else clip(
                    "\n".join(
                        str(c.get("text", ""))
                        for c in item.get("contentItems") or []
                        if isinstance(c, dict)
                    ),
                    12000,
                ),
                "error": clip(error.get("message"), 2000)
                if isinstance(error, dict)
                else None,
                "durationMs": number(item.get("durationMs")),
            },
        )
        if t == "mcpToolCall":
            resources = []
            for entry in (item.get("result") or {}).get("content") or []:
                if (
                    isinstance(entry, dict)
                    and entry.get("type") == "resource_link"
                    and isinstance(entry.get("uri"), str)
                ):
                    resources.append(
                        {
                            "uri": entry["uri"][:4096],
                            "name": clip(entry.get("name") or entry["uri"], 200),
                            "mime": clip(entry.get("mimeType"), 100),
                        }
                    )
            presentation = (item.get("mcpAppUi") or {}).get("resourceUri") or item.get(
                "mcpAppResourceUri"
            )
            if isinstance(presentation, str):
                resources.append(
                    {
                        "uri": presentation[:4096],
                        "name": "도구 화면",
                        "mime": "text/html",
                    }
                )
            if resources:
                body["resources"] = resources[:64]
                body["environment"] = item.get("environmentId")
    elif t == "webSearch":
        action = item.get("action") if isinstance(item.get("action"), dict) else {}
        kind, body = (
            "webSearch",
            {
                "query": clip(item.get("query") or action.get("query"), 1000),
                "action": action.get("type"),
                "url": clip(action.get("url"), 1000) or None,
            },
        )
    elif t == "plan":
        kind, body = "plan", {"text": clip(item.get("text"), TEXT_CAP)}
    elif t == "imageView":
        kind, body = "image", {"path": clip(item.get("path"), 600)}
    elif t == "imageGeneration":
        kind, body = (
            "generation",
            {
                "status": item.get("status"),
                "text": clip(item.get("revisedPrompt"), 4000),
                "fileId": clip(item.get("fileId"), 300),
                "failure": (item.get("failure") or {}).get("type"),
            },
        )
    elif t in {
        "functionCallOutput",
        "hookPrompt",
        "collabAgentToolCall",
        "subAgentActivity",
        "sleep",
    }:
        if t == "functionCallOutput":
            output = item.get("output", "")
            text = (
                output
                if isinstance(output, str)
                else "\n".join(
                    p["text"]
                    for p in output or []
                    if isinstance(p, dict) and isinstance(p.get("text"), str)
                )
            )
        else:
            text = json.dumps(
                {
                    k: v
                    for k, v in item.items()
                    if k not in {"id", "type", "startedAtMs", "completedAtMs"}
                },
                ensure_ascii=False,
                indent=2,
            )
        kind, body = (
            "activity",
            {"type": t, "text": clip(text, 12000), "name": clip(item.get("name"), 300)},
        )
    elif t == "contextCompaction":
        kind, body = "compaction", {}
    elif t in ("enteredReviewMode", "exitedReviewMode"):
        kind, body = (
            "review",
            {
                "entered": t == "enteredReviewMode",
                "text": clip(item.get("review"), TEXT_CAP),
            },
        )
    else:
        return None
    for key in ("startedAtMs", "completedAtMs"):
        if number(item.get(key)):
            body[key] = item[key]
    return kind, body


def failure(error):
    if not isinstance(error, dict):
        return None
    info = error.get("codexErrorInfo")
    code = (
        info
        if isinstance(info, str)
        else next(iter(info), None)
        if isinstance(info, dict)
        else None
    )
    return {
        "code": clip(code, 80) or None,
        "message": clip(error.get("message"), 2000),
        "hint": ERROR_HINTS.get(code),
    }


def token_usage(usage):
    def part(b):
        if not isinstance(b, dict):
            return None
        return {
            k: number(b.get(k)) or 0
            for k in (
                "totalTokens",
                "inputTokens",
                "cachedInputTokens",
                "outputTokens",
                "reasoningOutputTokens",
            )
        }

    if not isinstance(usage, dict):
        return None
    return {
        "total": part(usage.get("total")),
        "last": part(usage.get("last")),
        "window": number(usage.get("modelContextWindow")),
    }


def rate_window(w):
    if not isinstance(w, dict) or not isinstance(w.get("usedPercent"), (int, float)):
        return None
    return {
        "usedPercent": w["usedPercent"],
        "windowMins": number(w.get("windowDurationMins")),
        "resetsAt": number(w.get("resetsAt")),
    }


async def pages(call, path, key, most=25):
    """Read a cursor-paged MIY list (200 rows a page); returns (rows, complete)."""
    rows, cursor = [], None
    for _ in range(most):
        query = {"limit": 200, **({"cursor": cursor} if cursor else {})}
        page = await call(path + ("&" if "?" in path else "?") + urlencode(query))
        rows += [r for r in page.get(key) or [] if isinstance(r, dict)]
        cursor = page.get("nextCursor")
        if not cursor:
            return rows, True
    return rows, False


def epoch_ms(text):
    try:
        return int(datetime.fromisoformat(str(text)).timestamp() * 1000)
    except ValueError:
        return None


def release_id(value):
    try:
        return str(uuid.UUID(str(value)))
    except ValueError:
        return None


def source_apps(me, apps):
    """Visible apps, marking those the account may develop in dev (admin or develop grant)."""
    admin = me.get("admin") is True
    develop = {
        g.get("appId")
        for g in me.get("grants") or []
        if isinstance(g, dict)
        and g.get("environment") == "dev"
        and g.get("permission") == "develop"
    }
    out = [
        {
            "id": a["id"],
            **{key: a[key] for key in ("appKey", "appInstanceId", "ownerSubject") if key in a},
            "name": clip(a.get("name") or a["id"], 120),
            "disabled": a.get("disabled") is True,
            "official": a.get("distribution") not in (None, "organization"),
            "canDevelop": admin or a["id"] in develop,
        }
        for a in apps
        if isinstance(a.get("id"), str)
    ]
    out.sort(key=lambda a: (not a["canDevelop"], a["name"].casefold(), a["id"]))
    return out


def release_rows(installations, jobs):
    """One row per release: where it runs now and when it was deployed or promoted."""
    rows = {}

    def row(rid):
        return rows.setdefault(
            rid,
            {
                "releaseId": rid,
                "version": None,
                "sourceCommit": None,
                "installed": [],
                "deployed": [],
                "deployments": 0,
                "at": None,
                "action": None,
                "status": None,
            },
        )

    for i in installations:
        rid = release_id(i.get("releaseId"))
        if rid:
            r = row(rid)
            r["installed"].append(i.get("environment"))
            r["version"] = i.get("version") or r["version"]
            r["sourceCommit"] = i.get("sourceCommit") or r["sourceCommit"]
    for j in jobs:
        rid = release_id(j.get("releaseId"))
        if not rid or j.get("action") not in ("deploy", "promote"):
            continue
        r = row(rid)
        r["deployments"] += 1
        if j.get("environment") not in r["deployed"]:
            r["deployed"].append(j.get("environment"))
        at = epoch_ms(j.get("createdAt"))
        if at is not None and (r["at"] is None or at >= r["at"]):
            r.update(at=at, action=j["action"], status=j.get("status"))
    place = {"dev": 0, "prod": 1}
    return sorted(
        rows.values(),
        key=lambda r: (
            min((place.get(e, 2) for e in r["installed"]), default=3),
            -(r["at"] or 0),
        ),
    )


def check_workspace_actions(context, instance, planning):
    def denied(message, code, status=409):
        return marked(Failure(message, status), kind="denied", code=code)

    target = context.get("target") if isinstance(context, dict) else None
    if not instance or not isinstance(target, dict) or target.get("appInstanceId") != instance or target.get("environment") != "dev":
        raise denied("개발 컨텍스트의 앱 또는 환경이 이 작업공간과 다릅니다.", "workspace_target_mismatch")
    actions = context.get("actions")
    if not isinstance(actions, dict):
        raise denied("개발 컨텍스트의 유효 권한을 확인할 수 없습니다.", "workspace_actions_unavailable")
    expected = ("read",) if planning else EXECUTION_ACTIONS
    for action in expected:
        if actions.get(action) is not True:
            mode = "계획" if planning else "실행"
            raise denied(f"{mode} 모드에 {action} 권한이 없습니다.", "workspace_action_missing", 403)
    if planning and (any(actions.get(name) is not False for name in ("build", "dev_session", "deploy"))
                     or any(enabled is not False for name, enabled in actions.items() if name != "read")):
        raise denied("계획 모드 위임에 읽기 이외의 권한이 있습니다.", "workspace_action_excess", 403)


MCP_DELEGATION = {"login_required", "unauthorized", "reauthentication_required",
                  "session_expired_or_revoked", "delegation_expired_or_revoked", "refresh_result_unavailable",
                  "delegation_scope_denied", "context_not_found"}


async def check_mcp_tool(rpc, thread, tool, arguments):
    try:
        result = await rpc.call("mcpServer/tool/call", {
            "threadId": thread, "server": "miy_app", "tool": tool, "arguments": arguments,
        })
    except (Failure, TimeoutError) as error:
        reason = str(error) if isinstance(error, Failure) else "응답 시간 초과"
        # A closed controller or a slow first start is temporary. A rejected call means the
        # project's own MCP server cannot serve it, which the project can repair.
        kind, code = (("project", "mcp_unavailable") if isinstance(error, RpcRejected)
                      else ("transient", "mcp_timeout" if isinstance(error, TimeoutError) else "codex_connection_closed"))
        raise marked(Failure(f"{tool} 호출 실패 ({reason})"), kind=kind, code=code) from error
    try:
        value = json.loads(result["content"][0]["text"])
        if not isinstance(value, dict):
            raise ValueError()
    except (KeyError, IndexError, TypeError, ValueError):
        raise marked(Failure(f"{tool} 응답 형식을 확인할 수 없습니다."), kind="project", code="mcp_invalid_reply") from None
    if result.get("isError"):
        error = value.get("error")
        code = error.get("code") if isinstance(error, dict) else None
        if not isinstance(code, str) or not re.fullmatch(r"[a-z][a-z0-9_]{0,63}", code):
            code = "mcp_tool_error"
        hint = ""
        if code in MCP_DELEGATION:
            hint = " 작업공간 메뉴에서 CLI·MCP 다시 확인을 실행해 주세요."
        failure = marked(Failure(f"{tool} 호출 실패 ({code}).{hint}"), origin="project",
                         detail={"error": error if isinstance(error, dict) else {"code": code}})
        failure.kind, failure.code = classify(marked(Failure(code), origin="project"), "project_mcp")
        raise failure
    return value


class Console:
    def __init__(self, cfg):
        self.cfg = cfg
        self.db = sqlite3.connect(
            private(Path(cfg["data"])) / "console.db", isolation_level=None
        )
        self.db.row_factory = sqlite3.Row
        self.linux = Linux(cfg, self.db)
        self.delivery = Delivery(self.linux, cfg)
        self.db.executescript("""
          PRAGMA journal_mode=WAL;
          CREATE TABLE IF NOT EXISTS room(
            id TEXT PRIMARY KEY,owner TEXT NOT NULL,app TEXT NOT NULL,name TEXT NOT NULL,release TEXT,
            thread TEXT,turn TEXT,status TEXT NOT NULL,grant_id TEXT,review TEXT,request TEXT,job TEXT);
          CREATE TABLE IF NOT EXISTS miy_login(owner TEXT PRIMARY KEY,flow TEXT NOT NULL,state TEXT NOT NULL,error TEXT);
          CREATE INDEX IF NOT EXISTS room_owner ON room(owner);
          CREATE TABLE IF NOT EXISTS event(id INTEGER PRIMARY KEY,room TEXT NOT NULL,kind TEXT NOT NULL,body TEXT NOT NULL);
          CREATE INDEX IF NOT EXISTS event_room ON event(room,id);
          CREATE INDEX IF NOT EXISTS event_room_status ON event(room,id) WHERE kind='status';
          CREATE TABLE IF NOT EXISTS room_grant(
            operation TEXT PRIMARY KEY,room TEXT NOT NULL,planning INTEGER NOT NULL,
            grant_id TEXT,state TEXT NOT NULL,session_id TEXT,created INTEGER DEFAULT (unixepoch()));
          CREATE UNIQUE INDEX IF NOT EXISTS active_room_grant ON room_grant(room,planning) WHERE state='active';
          CREATE TABLE IF NOT EXISTS room_check(
            id INTEGER PRIMARY KEY,room TEXT NOT NULL,at INTEGER NOT NULL,step TEXT,kind TEXT NOT NULL,
            code TEXT,detail TEXT NOT NULL);
          CREATE INDEX IF NOT EXISTS room_check_room ON room_check(room,id);
          CREATE TABLE IF NOT EXISTS sent(room TEXT,nonce TEXT,PRIMARY KEY(room,nonce));
        """)
        self.db.execute(
            "UPDATE room SET status='interrupted' WHERE status IN ('starting','running','waiting')"
        )
        for table, col, kind in (
            ("room", "baseline", "TEXT"),
            ("room", "publishing", "TEXT"),
            ("room", "created", "INTEGER"),
            ("room", "model", "TEXT"),
            ("room", "effort", "TEXT"),
            ("room", "plan_grant_until", "INTEGER"),
            ("room", "plan_grant_id", "TEXT"),
            ("room", "usage", "TEXT"),
            ("room", "app_instance", "TEXT"),
            ("room", "app_key", "TEXT"),
            ("room", "app_owner", "TEXT"),
            ("room", "dev_visibility", "TEXT"),
            ("room", "retired_instance", "TEXT"),
            ("room", "confirmed_instance", "TEXT"),
            ("room", "check_result", "TEXT"),
            ("event", "native_id", "TEXT"),
            ("event", "thread", "TEXT"),
            ("event", "turn", "TEXT"),
            ("event", "at", "INTEGER"),
        ):
            if col not in {
                r[1] for r in self.db.execute(f"PRAGMA table_info({table})")
            }:
                self.db.execute(f"ALTER TABLE {table} ADD COLUMN {col} {kind}")
                if (table, col) == ("event", "thread"):
                    # Earlier rooms had one conversation: attach its history to that thread.
                    self.db.execute(
                        "UPDATE event SET thread=(SELECT thread FROM room WHERE room.id=event.room)"
                    )
        self.db.execute(
            "CREATE UNIQUE INDEX IF NOT EXISTS event_native ON event(room,native_id)"
        )
        self.db.execute(
            "CREATE INDEX IF NOT EXISTS event_thread ON event(room,thread,id)"
        )
        self.db.execute("UPDATE room SET effort=NULL WHERE effort='ultra'")
        self.planning = Planning(self.db, self.linux.root)
        self.previews = HostedPreviews(self)
        self.host = Host(cfg, self.codex_credential_expiry, self.linux)
        self.questions = defaultdict(dict)
        self.live = {}
        self.used = {}
        self.locks = defaultdict(asyncio.Lock)
        self.approvals = {}
        self.document_slots = asyncio.Semaphore(2)
        self.miy_waiters = {}
        # Browser-visible turn state that is not yet a completed, stored item.
        self.streams = {}
        self.usage = {}
        self.progress = {}
        self.tasks = {}
        self.versions = {}
        self.signals = {}
        self.epoch = uuid.uuid4().hex[:8]

    def allowed(self, owner):
        try:
            ids = json.loads(Path(self.cfg["allowlist"]).read_bytes())
            return isinstance(ids, list) and (
                owner in ids
                or (self.cfg.get("local_owner") in ids and owner in self.demo_names())
            )
        except (OSError, ValueError):
            return False

    def require_allowed(self, owner):
        if not self.allowed(owner):
            raise Failure("접근 권한이 없습니다.", 403)

    def room(self, owner, rid):
        row = self.db.execute(
            "SELECT * FROM room WHERE id=? AND owner=?", (uid(rid), owner)
        ).fetchone()
        if row is None:
            raise Failure("대화를 찾을 수 없습니다.", 404)
        return row

    def version(self, rid):
        return f"{self.epoch}:{self.versions.get(rid, 0)}"

    def bump(self, rid):
        self.versions[rid] = self.versions.get(rid, 0) + 1
        signal = self.signals.pop(rid, None)
        if signal:
            signal.set()

    async def changed(self, rid, timeout):
        signal = self.signals.setdefault(rid, asyncio.Event())
        with contextlib.suppress(TimeoutError):
            await asyncio.wait_for(signal.wait(), timeout)

    def event(self, rid, kind, body, native_id=None, turn=None, thread=...):
        if thread is ...:
            thread = self.db.execute(
                "SELECT thread FROM room WHERE id=?", (rid,)
            ).fetchone()
            thread = thread[0] if thread else None
        self.db.execute(
            "INSERT OR IGNORE INTO event(room,kind,body,native_id,thread,turn,at) VALUES(?,?,?,?,?,?,?)",
            (
                rid,
                kind,
                json.dumps(body, ensure_ascii=False),
                native_id,
                thread,
                turn,
                now_ms(),
            ),
        )
        self.bump(rid)

    def note(self, rid, text, level="info"):
        self.event(rid, "status", {"text": clip(text, 2000), "level": level})

    def status(self, rid, status):
        self.db.execute("UPDATE room SET status=? WHERE id=?", (status, rid))
        self.bump(rid)

    def step(self, rid, label, index=None, total=None):
        if label is None:
            self.progress.pop(rid, None)
        else:
            self.progress[rid] = {"label": label, "step": index, "total": total}
        self.bump(rid)

    def files(self, rid):
        return Files(self.linux.root / "rooms" / rid)

    def item(self, rid, item, turn=None, thread=..., *, completed=True):
        if item.get("type") == "userMessage" and item.get("clientId") and turn:
            self.db.execute("UPDATE console_submission SET turn=?,state='accepted' WHERE room=? AND thread=? AND nonce=?", (turn,rid,thread if thread is not ... else self.db.execute("SELECT thread FROM room WHERE id=?", (rid,)).fetchone()[0],item["clientId"]))
        shown = view(item)
        if shown:
            row = self.db.execute(
                "SELECT owner,thread FROM room WHERE id=?", (rid,)
            ).fetchone()
            previous = self.db.execute(
                "SELECT id, body FROM event WHERE room=? AND native_id=?",
                (rid, item.get("id")),
            ).fetchone()
            if completed and item.get("type") == "plan":
                self.planning.save_plan(rid, row["thread"] if thread is ... else thread, turn, item)
            if previous and json.loads(previous["body"]).get("outputVersion") == 1:
                return
            try:
                attachments = native_files(
                    self.files(rid),
                    item,
                    row["thread"] if thread is ... else thread,
                    self.linux.root / "accounts" / row["owner"],
                )
            except (Failure, OSError, ValueError):
                attachments = []
                shown[1]["attachmentError"] = "첨부 파일을 저장하지 못했습니다."
            shown[1]["outputVersion"] = 1
            if attachments:
                shown[1]["files"] = attachments
            if previous:
                self.db.execute(
                    "UPDATE event SET body=? WHERE id=?",
                    (json.dumps(shown[1], ensure_ascii=False), previous["id"]),
                )
                self.bump(rid)
                return
            self.event(rid, shown[0], shown[1], item.get("id"), turn, thread)

    def stream(self, rid, turn):
        current = self.streams.get(rid)
        if not current or current["turn"] != turn:
            current = self.streams[rid] = {
                "turn": turn,
                "startedAt": now_ms(),
                "rev": 0,
                "items": {},
                "plan": None,
                "planRev": 0,
                "diff": "",
                "diffRev": 0,
                "retry": None,
            }
        return current

    def live_item(self, stream, key, kind):
        entry = stream["items"].get(key)
        if entry is None:
            entry = stream["items"][key] = {
                "id": key,
                "kind": kind,
                "body": {},
                "rev": 0,
            }
        stream["rev"] += 1
        entry["rev"] = stream["rev"]
        return entry["body"]

    def live_view(self, rid, seen, turn):
        stream = self.streams.get(rid)
        if not stream:
            return None
        floor = seen if turn == stream["turn"] and isinstance(seen, int) else -1
        view_ = {
            "turn": stream["turn"],
            "startedAt": stream["startedAt"],
            "rev": stream["rev"],
            "ids": list(stream["items"]),
            "items": [
                {k: e[k] for k in ("id", "kind", "body")}
                for e in stream["items"].values()
                if e["rev"] > floor
            ],
            "retry": stream["retry"],
        }
        if stream["planRev"] > floor:
            view_["plan"] = stream["plan"]
        if stream["diffRev"] > floor:
            view_["diff"] = stream["diff"]
        return view_

    def on_notice(self, owner, rid, method, p):
        row = self.room(owner, rid)
        if method == "disconnected":
            self.questions.pop(rid, None)
            if row["status"] in BUSY:
                self.status(rid, "interrupted")
            self.approvals.pop(rid, None)
            self.streams.pop(rid, None)
            self.bump(rid)
            return
        if not row["thread"] or p.get("threadId") != row["thread"]:
            return
        self.used[rid] = time.monotonic()
        if method == "turn/started":
            self.db.execute("UPDATE room SET turn=? WHERE id=?", (p["turn"]["id"], rid))
            self.db.execute("UPDATE console_submission SET turn=?,state='accepted' WHERE rowid=(SELECT max(rowid) FROM console_submission WHERE room=? AND thread=? AND state='starting' AND turn IS NULL)", (p["turn"]["id"],rid,row["thread"]))
            self.stream(rid, p["turn"]["id"])
            self.bump(rid)
            return
        if p.get("turnId") and p["turnId"] != row["turn"]:
            return
        if method == "thread/tokenUsage/updated":
            self.usage[rid] = token_usage(p.get("tokenUsage"))
            self.bump(rid)
            return
        if not row["turn"]:
            return
        s = self.stream(rid, row["turn"])
        key = p.get("itemId")
        delta = p.get("delta") if isinstance(p.get("delta"), str) else ""
        if method == "item/started":
            item = p.get("item") or {}
            shown = view(item)
            if shown and item.get("id"):
                body = self.live_item(s, item["id"], shown[0])
                body.update(shown[1])
                body.setdefault("startedAtMs", number(p.get("startedAtMs")) or now_ms())
        elif method == "item/agentMessage/delta" and key:
            body = self.live_item(s, key, "assistant")
            body["text"] = clip(body.get("text", "") + delta, TEXT_CAP)
        elif (
            method
            in ("item/reasoning/summaryPartAdded", "item/reasoning/summaryTextDelta")
            and key
        ):
            body = self.live_item(s, key, "reasoning")
            parts = body.setdefault("summary", [])
            index = min(max(number(p.get("summaryIndex")) or 0, 0), 31)
            while len(parts) <= index:
                parts.append("")
            parts[index] = clip(parts[index] + delta, 8000)
        elif method == "item/reasoning/textDelta" and key:
            body = self.live_item(s, key, "reasoning")
            parts = body.setdefault("content", [])
            index = min(max(number(p.get("contentIndex")) or 0, 0), 31)
            while len(parts) <= index:
                parts.append("")
            parts[index] = clip(parts[index] + delta, 8000)
        elif method == "item/commandExecution/outputDelta" and key:
            body = self.live_item(s, key, "command")
            body["output"] = tail(body.get("output", "") + delta, LIVE_OUTPUT_CAP)
        elif method == "item/plan/delta" and key:
            body = self.live_item(s, key, "plan")
            body["text"] = clip(body.get("text", "") + delta, TEXT_CAP)
        elif method == "item/fileChange/patchUpdated" and key:
            body = self.live_item(s, key, "fileChange")
            body["changes"] = view({"type": "fileChange", "changes": p.get("changes")})[
                1
            ]["changes"]
        elif method == "item/mcpToolCall/progress" and key:
            body = self.live_item(s, key, "tool")
            body["progress"] = clip(p.get("message"), 500)
        elif method == "item/completed":
            item = p.get("item") or {}
            self.item(rid, item, row["turn"], row["thread"])
            s["items"].pop(item.get("id"), None)
            s["rev"] += 1
        elif method == "turn/plan/updated":
            s["plan"] = {
                "explanation": clip(p.get("explanation"), 2000) or None,
                "steps": [
                    {"step": clip(x.get("step"), 500), "status": x.get("status")}
                    for x in (p.get("plan") or [])[:50]
                    if isinstance(x, dict)
                ],
            }
            s["rev"] += 1
            s["planRev"] = s["rev"]
        elif method == "turn/diff/updated":
            s["diff"] = clip(p.get("diff"), DIFF_CAP)
            s["rev"] += 1
            s["diffRev"] = s["rev"]
        elif method == "error":
            if p.get("willRetry"):
                s["retry"] = failure(p.get("error"))
                s["rev"] += 1
        elif method == "turn/completed" and p["turn"]["id"] == row["turn"]:
            self.questions.pop(rid, None)
            turn = p["turn"]
            state = turn.get("status")
            self.event(
                rid,
                "turn",
                {
                    "status": state,
                    "durationMs": number(turn.get("durationMs"))
                    or now_ms() - s["startedAt"],
                    "diff": s["diff"],
                    "plan": s["plan"],
                    "files": self.files(rid).turn_outputs(s["startedAt"]),
                    "error": failure(turn.get("error")),
                    "usage": (self.usage.get(rid) or {}).get("last"),
                },
                "turn:" + turn["id"],
                turn["id"],
                row["thread"],
            )
            if self.usage.get(rid):
                self.db.execute(
                    "UPDATE room SET usage=? WHERE id=?",
                    (json.dumps(self.usage[rid]), rid),
                )
            self.status(rid, "idle" if state == "completed" else str(state))
            self.streams.pop(rid, None)
            self.approvals.pop(rid, None)
            self.recheck_after_repair(owner, rid, state)
        elif method == "serverRequest/resolved" and p.get(
            "requestId"
        ) in self.questions.get(rid, {}):
            self.questions[rid].pop(p["requestId"])
            if (
                row["status"] == "waiting"
                and not self.approvals.get(rid)
                and not any(q["blocking"] for q in self.questions[rid].values())
            ):
                self.status(rid, "running")
        elif method == "serverRequest/resolved" and self.approvals.get(rid, {}).get(
            "id"
        ) == p.get("requestId"):
            self.approvals.pop(rid, None)
            if row["status"] == "waiting":
                self.status(rid, "running")
        else:
            return
        self.bump(rid)

    async def owner_grant(self, owner, *, check=False, browser=None):
        r, w = await asyncio.open_unix_connection(self.cfg["owner_socket"])
        try:
            w.write(
                json.dumps(
                    {
                        "owner": owner,
                        "browser": browser or browser_session.get(),
                        "check": check,
                    }
                ).encode()
                + b"\n"
            )
            await w.drain()
            raw = await asyncio.wait_for(r.readline(), 45)
            if not raw:
                raise marked(Failure("서버 Codex 계정의 인증과 이메일을 확인해 주세요."),
                             kind="operator", code="codex_auth_unavailable")
            return json.loads(raw)
        finally:
            w.close()

    async def codex_credential_expiry(self):
        """When the server subscription's access expires. The credential itself is discarded."""
        return float((await self.owner_grant(self.cfg["local_owner"], browser=""))["expires"])

    def demo_names(self):
        return demo_names(self.cfg) if "state" in self.cfg else {}

    async def subscription(self, owner, browser=None):
        if owner == self.cfg.get("local_owner"):
            return True
        if owner not in self.demo_names() or not (browser or browser_session.get()):
            return False
        return (await self.owner_grant(owner, check=True, browser=browser)).get(
            "active"
        ) is True

    async def session(self, owner, rid, *, planning=None):
        if not await self.subscription(owner):
            raise marked(Failure("이 브라우저에서 데모 구독 연결이 필요합니다.", 403),
                         kind="subscription", code="demo_session_required")
        self.used[rid] = time.monotonic()
        current = self.room(owner, rid)
        if planning is False and current["grant_id"] and current["status"] not in BUSY:
            await self.execution_grant(owner, rid)
            current = self.room(owner, rid)
        if current["app_instance"] and planning is not True:
            await self.previews.control(owner, rid)
        renew_plan_grant = False
        if planning and current["grant_id"] and current["status"] not in BUSY:
            if not current["app_instance"]:
                current = await self.bound_grant_room(owner, rid)
            renew_plan_grant = not current["plan_grant_until"] or not await self.grant_current(current, planning=True)
        if (
            not renew_plan_grant and rid in self.live
            and self.live[rid][0].process.returncode is None
            and not self.live[rid][0].reader.done()
        ):
            rpc = self.live[rid][0]
            if (planning is None or rpc.planning == planning) and (
                rpc.project_context == self.linux.project_context(rid, rpc.planning)
                and rpc.profile_grant == self.linux.active_grant(rid, rpc.planning)
            ) and (
                getattr(rpc, "expires", float("inf")) > time.time() + 300
                or self.room(owner, rid)["status"] in BUSY
            ):
                return rpc
        if renew_plan_grant:
            await self.delivery.grant(owner, rid, current["app"], planning=True, instance=current["app_instance"])
        await self.close(rid)
        links = self.linux.root / "links" / rid
        row = self.room(owner, rid)
        profile_grant = self.linux.active_grant(rid, bool(planning))
        project_context = self.linux.project_context(rid, bool(planning))
        servers = await self.linux.links(rid, links, bool(planning))
        private(self.linux.root / "accounts" / owner / ".codex")

        def notice(method, p):
            self.on_notice(owner, rid, method, p)

        async def request(rpc, msg):
            m, p = msg["method"], msg.get("params") or {}
            row = self.room(owner, rid)
            if (
                m == "item/tool/requestUserInput"
                and self.allowed(owner)
                and row["thread"]
                and p.get("threadId") == row["thread"]
                and p.get("turnId") == row["turn"]
                and row["turn"]
                and p.get("questions")
            ):
                self.questions[rid][msg["id"]] = {
                    "key": str(uuid.uuid4()),
                    "itemId": p.get("itemId"),
                    "questions": p["questions"],
                    "blocking": p.get("isBlocking", True),
                }
                if p.get("isBlocking", True):
                    self.status(rid, "waiting")
                self.bump(rid)
                return
            if (
                self.allowed(owner)
                and m
                in (
                    "item/commandExecution/requestApproval",
                    "item/fileChange/requestApproval",
                )
                and row["thread"]
                and p.get("threadId") == row["thread"]
                and row["turn"]
                and p.get("turnId") == row["turn"]
                and rid not in self.approvals
            ):
                offered = [
                    d
                    for d in p.get("availableDecisions") or DECISIONS
                    if d in DECISIONS
                ] or ["accept", "decline"]
                network = p.get("networkApprovalContext")
                self.approvals[rid] = {
                    "id": msg["id"],
                    "key": str(uuid.uuid4()),
                    "kind": "command"
                    if m.startswith("item/commandExecution")
                    else "fileChange",
                    "itemId": clip(p.get("itemId"), 200),
                    "command": clip(p.get("command"), 4000) or None,
                    "cwd": clip(p.get("cwd"), 600) or None,
                    "reason": clip(p.get("reason"), 4000) or None,
                    "grantRoot": clip(p.get("grantRoot"), 600) or None,
                    "network": {
                        "host": clip(network.get("host"), 300),
                        "protocol": clip(network.get("protocol"), 40),
                    }
                    if isinstance(network, dict)
                    else None,
                    "decisions": offered,
                }
                self.status(rid, "waiting")
                return
            await rpc.send(
                {
                    "id": msg["id"],
                    "error": {"code": -32601, "message": "Request unavailable"},
                }
            )

        try:
            grant = await self.owner_grant(owner)
            with tempfile.TemporaryDirectory(
                dir=Path(self.cfg["runtime_socket"]).parent
            ) as tmp:
                auth_file = Path(tmp) / "auth.json"
                auth_file.write_text(json.dumps(grant["credential"]))
                rpc = await Rpc.start(
                    self.linux.controller(owner, links, auth_file, context=project_context), notice, request
                )
            rpc.verified_workspace = None
            rpc.profile_grant = profile_grant
            rpc.project_context = project_context
            rpc.planning = bool(planning)
            rpc.expires = grant["expires"]
            rpc.browser = browser_session.get()
            self.live[rid] = (rpc, servers)
            self.used[rid] = time.monotonic()
            account = (await rpc.call("account/read", {})).get("account") or {}
            if (
                account.get("type") != "chatgpt"
                or account.get("email", "").casefold()
                != self.cfg["owner_email"].casefold()
            ):
                raise marked(Failure("지정한 서버 구독 계정을 확인할 수 없습니다."),
                             kind="operator", code="codex_account_mismatch")
            return rpc
        except BaseException:
            await self.close(rid)
            for server in servers:
                server.close()
            raise

    async def close(self, rid):
        pair = self.live.pop(rid, None)
        if pair:
            rpc, servers = pair
            for server in servers:
                server.close()
            await rpc.close()
        self.approvals.pop(rid, None)
        self.streams.pop(rid, None)
        self.questions.pop(rid, None)
        self.used.pop(rid, None)

    async def thread(self, owner, row, rpc, *, repair=False):
        """Load row["thread"] into the controller, or start a new one when it is empty."""
        if row["thread"] and getattr(rpc, "loaded_thread", None) == row["thread"]:
            return row["thread"]
        try:
            with self.files(row["id"]).open("/work/app/AGENTS.md") as (source, _):
                guide = source.read(96 * 1024 + 1)
            if len(guide) > 96 * 1024 or not guide.strip():
                raise Failure("프로젝트 AGENTS.md를 읽을 수 없습니다.")
            guide.decode("utf-8")
        except (Failure, OSError, UnicodeError) as error:
            if not repair:
                raise marked(Failure("프로젝트 AGENTS.md를 읽을 수 없습니다."), kind="project",
                             code="project_guide_unreadable") from error
            # The repair turn restores the guide; it cannot wait for it.
            guide = "(이 프로젝트의 AGENTS.md를 읽을 수 없습니다. 전역 CLI의 miy app setup으로 복구하세요.)".encode()
        params = {
            "cwd": "/work/app",
            "sandbox": "workspace-write",
            "approvalPolicy": "on-request",
            "developerInstructions": (
                "Use the assigned MIY app, its project CLI, miy_app MCP and referenced skills. "
                "This installation grants the creator dev access upon app registration. "
                "Use the bound app instance. Read get_development_context for this project before preview, build or deployment. "
                "Plan mode has read access. In execution mode use app dev --runtime native --database server or app dev-stop to control this workspace's preview. "
                "For a previous SDK use the trusted /usr/local/bin/miy-platform with the bound --app-instance UUID for dev-context, preview, build and deployment. Use the pinned project CLI for source and harness checks. "
                "Device credentials are issued by an authorized operator. After a dev grant renews, earlier build jobs are private to the previous grant. "
                "If actions.build and actions.deploy are true but the checkout's server receipt is unavailable or belongs to an earlier context, "
                "build the same committed source with miy app build, then deploy the fresh receipt. Use job resume for a missing receipt from this grant. "
                "A deployment request with no environment defaults to dev. Production promotion requires a separate workflow. "
                "For a requested dev deployment check actions.deploy, stop an owned preview if it blocks deployment, "
                "run miy app deploy --environment dev --dry-run, then miy app deploy --environment dev if preflight allows it. "
                "A build or dry-run alone does not fulfill a deployment request. Poll the job to succeeded and check the running release in the dev portal before reporting its link. The console also offers manual build review and deployment. "
                "Place downloadable deliverables in /mnt/data and link them in the final answer as [name](sandbox:/mnt/data/name). "
                "Use /work/app for project source and relative links for project files. "
                "Apply nested AGENTS.md files in their directories."
                "\n\n# /work/app/AGENTS.md\n\n" + guide.decode("utf-8")
            ),
        }
        has_messages = self.db.execute(
            "SELECT 1 FROM event WHERE room=? AND thread=? AND kind<>'status' LIMIT 1", (row["id"],row["thread"])
        ).fetchone()
        if row["thread"] and has_messages:
            result = await rpc.call(
                "thread/resume", {**params, "threadId": row["thread"]}
            )
            if result["thread"]["id"] != row["thread"]:
                raise Failure("thread_mismatch")
            for turn in result["thread"].get("turns", []):
                for item in turn.get("items", []):
                    self.item(row["id"], item, turn.get("id"), row["thread"], completed=turn.get("status")=="completed")
        else:
            result = await rpc.call(
                "thread/start",
                {
                    **params,
                    "environments": [{"environmentId": "project", "cwd": "/work/app"}],
                },
            )
            tid = result["thread"]["id"]
            self.db.execute(
                "UPDATE room SET thread=? WHERE id=? AND owner=?",
                (tid, row["id"], owner),
            )
            # Workspace notes written before the first conversation open it.
            self.db.execute(
                "UPDATE event SET thread=? WHERE room=? AND (thread IS NULL OR thread=?)",
                (tid, row["id"], row["thread"]),
            )
            self.bump(row["id"])
        rpc.loaded_thread = result["thread"]["id"]
        return rpc.loaded_thread

    async def models(self, rpc):
        if getattr(rpc, "models", None) is None:
            listed = []
            with contextlib.suppress(Failure, KeyError, TypeError):
                result = await rpc.call("model/list", {"limit": 50}, timeout=20)
                for m in result.get("data") or []:
                    if m.get("hidden"):
                        continue
                    efforts = [
                        {
                            "id": clip(e["reasoningEffort"], 40),
                            "description": clip(e.get("description"), 200),
                        }
                        for e in m.get("supportedReasoningEfforts") or []
                        if isinstance(e, dict) and e.get("reasoningEffort")
                        and e["reasoningEffort"] != "ultra"
                    ]
                    default_effort = m.get("defaultReasoningEffort")
                    if default_effort == "ultra":
                        ids = [e["id"] for e in efforts]
                        default_effort = "medium" if "medium" in ids else next(iter(ids), None)
                    listed.append(
                        {
                            "id": clip(m.get("id"), 120),
                            "model": clip(m.get("model") or m.get("id"), 120),
                            "name": clip(m.get("displayName") or m.get("id"), 120),
                            "description": clip(m.get("description"), 400),
                            "efforts": efforts,
                            "defaultEffort": default_effort,
                            "default": m.get("isDefault") is True,
                        }
                    )
            if not listed:
                return []  # Retry after the account is connected.
            rpc.models = listed
        return rpc.models

    def bind_room(self, row, application):
        instance = uid(application.get("appInstanceId"))
        internal = application.get("appId") or application.get("id")
        key = application.get("appKey")
        if not isinstance(internal, str) or not APP_ID.fullmatch(internal) or not isinstance(key, str) or not APP_ID.fullmatch(key):
            raise Failure("앱 등록 정보를 확인해 주세요.", 409)
        if row["app_instance"] and (row["app_instance"] != instance or row["app"] != internal):
            raise Failure("작업공간에 연결된 앱이 다릅니다.", 409)
        if not row["app_instance"] and (row["app_key"] or row["app"]) != key:
            raise Failure("작업공간의 앱 키가 다릅니다.", 409)
        self.db.execute("UPDATE room SET app_instance=?,app=?,app_key=?,app_owner=? WHERE id=?",
                        (instance, internal, key, application.get("ownerSubject"), row["id"]))

    async def setup_project(self, owner, rid):
        row = self.room(owner, rid)
        status = "configured"
        if not row["app_instance"]:
            if not row["app_key"] or row["release"] or row["baseline"]:
                # A previously created room can resolve only its original internal identity.
                app = (await self.delivery.api(owner, f"/api/v1/apps/{row['app']}"))["app"]
                if app["id"] != row["app"]:
                    raise Failure("기존 작업공간의 앱을 확인할 수 없습니다.", 409)
            else:
                try:
                    app = await self.delivery.register(owner, row["app"], row["name"], row["confirmed_instance"],
                                                       visibility=row["dev_visibility"])
                except RetiredApp as error:
                    self.db.execute("UPDATE room SET retired_instance=?,confirmed_instance=NULL WHERE id=? AND app_instance IS NULL", (error.previous, rid))
                    raise
                status = REGISTRATION_STATE[app["status"]]
            self.bind_room(row, app)
            row = self.room(owner, rid)
        baseline = await self.delivery.prepare(owner, rid, row["app"], row["name"], row["release"], row["app_key"], row["app_instance"])
        self.db.execute(
            "UPDATE room SET baseline=?,status=? WHERE id=?", (baseline, status, rid)
        )
        self.bump(rid)

    async def grant_current(self, row, *, planning):
        rid = row["id"]
        expected = row["plan_grant_id"] if planning else row["grant_id"]
        try:
            me = await grant_lookup(self.delivery.project_identity, rid, planning=planning)
        except Failure as error:
            code = str(error)
            if expected and code in {"login_required", "context_not_found", "credential_not_found"}:
                # The local workspace profile is missing. Replacement verifies the personal
                # approval and retires the original grant after the new one is active.
                return False
            if code in {"session_expired_or_revoked", "delegation_expired_or_revoked", "refresh_reuse_detected"}:
                return False
            if expected and code in {"unauthorized", "forbidden", "reauthentication_required", "refresh_result_unavailable"}:
                if await grant_lookup(self.delivery.confirm_revoked, row["owner"], expected):
                    return False
            raise
        grant = expected or (me.get("delegation") or {}).get("id")
        expires_at = grant_expiry(me, row["owner"], row["app"], row["app_instance"], grant, planning)
        if planning and not expected:
            # Older planning profiles predate the stored grant ID.
            self.db.execute("UPDATE room SET plan_grant_id=? WHERE id=?", (grant, rid))
        return expires_at > time.time()

    async def bound_grant_room(self, owner, rid):
        row = self.room(owner, rid)
        if not row["app_instance"]:
            if not row["baseline"] and not row["release"]:
                raise Failure("작업공간 준비를 먼저 완료해 주세요.", 409)
            detail = await self.delivery.api(owner, f"/api/v1/apps/{row['app']}")
            application = detail["app"]
            # Pre-UUID rooms can only resolve their original global internal ID.
            if application.get("id") != row["app"] or application.get("appKey") != row["app"]:
                raise Failure("기존 작업공간의 앱을 확인할 수 없습니다.", 409)
            self.bind_room(row, application)
            row = self.room(owner, rid)
        return row

    async def execution_grant(self, owner, rid):
        async with self.locks[("grant", rid)]:
            row = await self.bound_grant_room(owner, rid)
            if row["grant_id"] and await self.grant_current(row, planning=False):
                return
            if row["status"] in BUSY:
                raise Failure("현재 대화 실행이 끝난 뒤 개발 권한을 다시 확인해 주세요.", 409)
            if self.previews.status(rid)["status"] in ("starting", "ready", "stopping"):
                raise Failure("개발 권한을 갱신하려면 실행 중인 프리뷰를 먼저 중지해 주세요.", 409)
            await self.delivery.grant(owner, rid, row["app"], instance=row["app_instance"])
            if rid in self.live:
                await self.close(rid)

    def check_state(self, row):
        """The structured outcome of the latest readiness check, while its note is still the latest."""
        try:
            state = json.loads(row["check_result"]) if row["check_result"] else None
        except ValueError:
            return None
        return state if isinstance(state, dict) else None

    def repairing(self, row):
        """The latest check failed inside the project, so a Codex turn may repair it."""
        state = self.check_state(row)
        return state if state and state.get("level") == "error" and state.get("kind") == "project" else None

    def conclude(self, rid, text, level, result=None):
        """Publish a readiness outcome. The visible note and its structured result change together."""
        row = self.db.execute("SELECT check_result FROM room WHERE id=?", (rid,)).fetchone()
        self.note(rid, text, level)
        note = self.db.execute("SELECT max(id) FROM event WHERE room=? AND kind='status'", (rid,)).fetchone()[0]
        state = None
        if result:
            state = {**result, "level": level, "note": note}
            if level == "error" and state.get("kind") == "project":
                prior = self.repairing(row) if row else None
                state["cycles"] = prior.get("cycles", 0) if prior else 0
        self.db.execute("UPDATE room SET check_result=? WHERE id=?",
                        (json.dumps(state, ensure_ascii=False) if state else None, rid))
        self.bump(rid)

    def diagnose(self, rid, error, step):
        """Classify a failed check and keep its evidence privately. Only codes reach the log."""
        kind, code = classify(error, step)
        blocking = self.host.blocking()
        if blocking and kind in ("platform", "transient") and step in ("component_sync", "harness", "doctor", "codex_session", "project_mcp"):
            kind, code = "operator", blocking["id"]
        result = {"step": step, "label": LABELS.get(step), "kind": kind, "code": code, "remedy": REMEDY[kind]}
        self.db.execute("INSERT INTO room_check(room,at,step,kind,code,detail) VALUES(?,?,?,?,?,?)",
                        (rid, now_ms(), step, kind, code, json.dumps(evidence(error), ensure_ascii=False)))
        self.db.execute("DELETE FROM room_check WHERE room=? AND id NOT IN "
                        "(SELECT id FROM room_check WHERE room=? ORDER BY id DESC LIMIT 20)", (rid, rid))
        print("console check failed:", f"room={rid[:8]} step={step} kind={kind} code={code}", file=sys.stderr, flush=True)
        if kind == "operator":
            self.host.stale()
        return result

    async def recovering(self, owner, rid, call, *args, **kwargs):
        """Run an idempotent readiness step. A temporary fault is retried once; a rejected workspace
        delegation is renewed from the personal approval and the step repeated once."""
        try:
            return await call(*args, **kwargs)
        except (Failure, TimeoutError) as error:
            kind, _ = classify(error)
            # A grant lookup already retried: leave the grant untouched.
            if isinstance(error, GrantLookupUnavailable) or kind not in ("transient", "delegation"):
                raise
            if kind == "delegation":
                await self.close(rid)
                await self.execution_grant(owner, rid)
            else:
                await asyncio.sleep(RETRY_DELAY)
            return await call(*args, **kwargs)

    async def ready(self, owner, rid):
        previous = self.room(owner, rid)["status"]
        track = {"step": STEPS[0][0]}
        try:
            await self.check_readiness(owner, rid, track)
        except Exception as error:  # noqa: BLE001 - an unknown fault is recorded too, then raised
            error.check = self.diagnose(rid, error, track["step"])
            # Only a fault of this workspace's own permissions invalidates a usable workspace.
            if error.check["kind"] in RESTORABLE and previous in USABLE:
                self.status(rid, previous)
            raise

    async def check_readiness(self, owner, rid, track):
        def at(i):
            track["step"] = STEPS[i][0]
            self.step(rid, STEPS[i][1], i + 1, len(STEPS))

        at(0)
        row = self.room(owner, rid)
        if row["status"] in ("registration_pending", "registration_rejected"):
            records = (await self.delivery.api(owner, f"/api/v1/app-registrations?limit=2&appId={row['app']}")).get("registrations", [])
            registered = next((r for r in records if r.get("requestedBy") == owner
                               and r.get("appId") == row["app"]
                               and (not row["app_instance"] or r.get("appInstanceId") == row["app_instance"])), None)
            if not registered:
                raise Failure("기존 작업공간의 앱 등록을 찾을 수 없습니다.", 409)
            self.bind_room(row, registered)
            if registered["status"] == "pending":
                registered = await self.delivery.register(owner, registered["appKey"], row["name"])
                self.bind_room(self.room(owner, rid), registered)
            status = registered["status"]
            if status != "approved":
                self.status(rid, REGISTRATION_STATE[status])
                self.conclude(rid, "앱 등록 상태를 확인해 주세요." if status == "pending" else "앱 등록 요청이 거절됐습니다.", "error")
                return
        self.status(rid, "configured")
        await grant_lookup(self.delivery.verify, owner)
        at(1)
        await self.execution_grant(owner, rid)
        for i, args in (
            (2, ("component", "sync")),
            (3, ("app", "check", "--harness-only")),
            (4, ("doctor", "--for", "develop")),
        ):
            at(i)
            await self.recovering(owner, rid, self.delivery.project, rid, *args)
        at(5)
        rpc = await self.recovering(owner, rid, self.session, owner, rid, planning=False)
        if not (await rpc.call("account/read", {})).get("account"):
            raise marked(Failure("Codex 계정을 연결해 주세요."), kind="operator", code="codex_account_unavailable")
        at(6)
        tid = await self.thread(owner, self.room(owner, rid), rpc)
        at(7)
        for attempt in (0, 1):
            try:
                await check_mcp_tool(rpc, tid, "get_cli_help", {"topic": "harness"})
                await self.verify_workspace(self.room(owner, rid), rpc, tid, planning=False)
                break
            except Failure as error:
                if attempt or classify(error, track["step"])[0] not in ("transient", "delegation"):
                    raise
                # A stale or slow controller, or a rejected delegation: start over once.
                # Opening the execution session renews a delegation that is no longer valid.
                await self.close(rid)
                rpc = await self.session(owner, rid, planning=False)
                tid = await self.thread(owner, self.room(owner, rid), rpc)
        self.status(rid, "idle")
        self.conclude(rid, CHECK_PASSED, "success", {"step": None, "kind": "passed"})

    async def verify_workspace(self, row, rpc, tid, *, planning, repair=False):
        instance = row["app_instance"]
        if repair and instance and (self.repairing(row) or {}).get("code") == "project_bundle_invalid":
            # get_contract needs the very lock file this turn must restore.
            context = await self.delivery.project_context(row["id"], instance, planning=planning)
            check_workspace_actions(context, instance, planning)
            return
        try:
            contract = await check_mcp_tool(rpc, tid, "get_contract", {})
            if not isinstance(contract.get("platformBundleVersion"), str) or not contract["platformBundleVersion"].strip():
                raise marked(Failure("get_contract 응답에 서버 번들 버전이 없습니다."),
                             kind="platform", code="mcp_contract_incomplete")
            # Published SDKs before 0.17.2 predate the app-instance MCP tool.
            if contract.get("bundleVersion") in {"0.11.0", "0.12.0", "0.13.0", "0.14.0",
                                                 "0.15.0", "0.16.0", "0.17.0", "0.17.1"}:
                context = await self.delivery.project_context(row["id"], instance, planning=planning)
            else:
                context = await check_mcp_tool(rpc, tid, "get_development_context", {})
        except Failure as error:
            # A broken project MCP must not lock out its own repair. The trusted platform CLI reads
            # the same delegated permissions; a rejected credential or a mismatch never falls back.
            if not repair or not instance or classify(error, "project_mcp")[0] not in ("project", "transient"):
                raise
            context = await self.delivery.project_context(row["id"], instance, planning=planning)
            check_workspace_actions(context, instance, planning)
            return  # Not cached: every repair turn compares the permissions again.
        check_workspace_actions(context, instance, planning)
        rpc.verified_workspace = (tid, planning)

    def recheck_after_repair(self, owner, rid, state):
        """After a turn that worked on a failed check, run the check again, a bounded number of times."""
        repair = self.repairing(self.room(owner, rid))
        if state != "completed" or not repair or repair.get("cycles", 0) >= REPAIR_CYCLES or self.busy(rid):
            return
        repair["cycles"] = repair.get("cycles", 0) + 1
        self.db.execute("UPDATE room SET check_result=? WHERE id=?", (json.dumps(repair, ensure_ascii=False), rid))
        self.background(owner, rid, "prepare")

    def busy(self, rid):
        task = self.tasks.get(rid)
        return task is not None and not task.done()

    def background(self, owner, rid, kind):
        """Run a long workspace operation; the browser follows it through events."""

        async def run():
            async with self.locks[rid]:
                stage = kind
                try:
                    if kind == "setup":
                        self.step(rid, "소스 복원과 프로젝트 설정")
                        await self.setup_project(owner, rid)
                        self.conclude(rid, "작업공간 준비 완료", "success")
                        # Continue into the readiness check when nothing needs the user first.
                        if (self.room(owner, rid)["status"] != "configured" or not await self.subscription(owner)
                                or await self.delivery.connection(owner) != "connected"):
                            return
                        stage = "prepare"
                    await self.ready(owner, rid)
                except (Failure, OSError, TimeoutError, ValueError, KeyError) as e:
                    if stage == "setup":
                        self.status(rid, "setup_failed")
                    reason = str(e) if isinstance(e, Failure) else "작업을 완료하지 못했습니다."
                    if stage == "prepare" and rid in self.progress:
                        reason = f"{self.progress[rid]['label']} 단계에서 실패했습니다. {reason}"
                    self.conclude(rid, reason, "error", getattr(e, "check", None))
                except Exception as e:  # noqa: BLE001 - keep raw native errors out of the browser
                    print(
                        "console task failed:",
                        type(e).__name__,
                        file=sys.stderr,
                        flush=True,
                    )
                    if stage == "setup":
                        self.status(rid, "setup_failed")
                    self.conclude(rid, "작업을 완료하지 못했습니다.", "error", getattr(e, "check", None))
                finally:
                    self.tasks.pop(rid, None)
                    self.step(rid, None)

        self.tasks[rid] = asyncio.create_task(run())

    def chats(self, owner):
        rows = self.db.execute(
            """SELECT e.room, e.thread, MIN(e.at) started, MAX(e.at) updated,
                 SUM(e.kind='user') messages,
                 (SELECT u.body FROM event u WHERE u.room=e.room AND u.thread=e.thread AND u.kind='user'
                  ORDER BY u.id LIMIT 1) first
               FROM event e JOIN room r ON r.id=e.room
               WHERE r.owner=? AND e.thread IS NOT NULL
               GROUP BY e.room, e.thread ORDER BY updated DESC""",
            (owner,),
        )
        grouped = defaultdict(list)
        for r in rows:
            title = ""
            if r["first"]:
                body = json.loads(r["first"])
                title = body.get("text", "") if isinstance(body, dict) else str(body)
            grouped[r["room"]].append(
                {
                    "thread": r["thread"],
                    "title": " ".join(title.split())[:100],
                    "started": r["started"],
                    "updated": r["updated"],
                    "messages": r["messages"] or 0,
                }
            )
        return grouped

    async def events(self, owner, rid, data):
        after = data.get("after", 0)
        if not isinstance(after, int) or isinstance(after, bool) or after < 0:
            raise Failure("invalid_request", 400)
        target = uid(data["thread"]) if data.get("thread") else None

        def query(row):
            active = row["thread"]
            shown = target or active
            if shown == active:
                where, args = "(thread IS ? OR thread IS NULL)", (active,)
            else:
                where, args = "thread=?", (shown,)
            return (
                shown,
                shown == active,
                self.db.execute(
                    f"""SELECT id,kind,body,thread,turn,at,CASE WHEN kind='plan' THEN native_id END AS native_id
                        FROM event WHERE room=? AND id>? AND {where} ORDER BY id LIMIT 400""",
                    (rid, after, *args),
                ).fetchall(),
            )

        row = self.room(owner, rid)
        shown, active, rows = query(row)
        if (
            data.get("wait") is True
            and not rows
            and data.get("version") == self.version(rid)
        ):
            await self.changed(rid, POLL_SECONDS)
            await asyncio.sleep(0.06)  # Coalesce a burst of deltas into one reply.
            self.require_allowed(owner)
            row = self.room(owner, rid)
            shown, active, rows = query(row)
        events, size = [], 0
        for e in rows:
            size += len(e["body"])
            if events and size > PAGE_BYTES:
                break
            events.append({**dict(e), "body": json.loads(e["body"])})
        approval = self.approvals.get(rid) if active else None
        stored_usage = json.loads(row["usage"]) if row["usage"] else None
        setup_error = None
        check_result = None
        if active:
            latest = self.db.execute(
                "SELECT id,body,at FROM event WHERE room=? AND kind='status' ORDER BY id DESC LIMIT 1",
                (rid,),
            ).fetchone()
            if latest:
                note = json.loads(latest["body"])
                if note.get("level") == "error":
                    setup_error = note.get("text")
                if setup_error or note.get("text") == CHECK_PASSED:
                    check_result = {"at": latest["at"], "level": note.get("level")}
                    state = self.check_state(row)
                    if state and state.get("note") == latest["id"] and state.get("level") == "error":
                        check_result.update({k: state[k] for k in ("step", "label", "kind", "code", "remedy", "cycles", "reportId")
                                             if state.get(k) is not None})
                        check_result["cyclesLeft"] = max(0, REPAIR_CYCLES - state.get("cycles", 0)) if state.get("kind") == "project" else 0
        return {
            "events": events,
            "setupError": setup_error,
            "setupResult": check_result,
            "registrationPrevious": row["retired_instance"] if not row["app_instance"] else None,
            "preview": self.previews.status(rid) if active else None,
            "questions": list(self.questions.get(rid, {}).values()) if active else [],
            "mode": "plan"
            if rid in self.live
            and getattr(self.live[rid][0], "planning", False) is True
            else "execute",
            "planRefs": self.planning.last_plan_refs(rid, shown),
            "plans": self.planning.revisions(rid, shown),
            "references": self.planning.catalog(rid),
            "more": len(events) < len(rows),
            "status": row["status"],
            "thread": row["thread"],
            "viewing": shown,
            "activeTurn": row["turn"] if active and row["status"] in BUSY else None,
            "readonly": not active,
            "version": self.version(rid),
            "live": self.live_view(rid, data.get("seen"), data.get("liveTurn"))
            if active
            else None,
            "approval": {k: v for k, v in approval.items() if k != "id"}
            if approval
            else None,
            "progress": self.progress.get(rid),
            "job": row["job"],
            "usage": self.usage.get(rid) or stored_usage,
            "model": row["model"],
            "effort": row["effort"],
        }

    def login_record(self, owner):
        return self.db.execute(
            "SELECT * FROM miy_login WHERE owner=?", (owner,)
        ).fetchone()

    def track_login(self, owner, flow):
        if owner in self.miy_waiters:
            return

        async def watch():
            login = flow["loginId"]
            try:
                self.require_allowed(owner)
                await self.delivery.wait(owner, login, self.require_allowed)
                state, error = "connected", None
            except (Failure, TimeoutError, OSError) as e:
                state, error = (
                    "failed",
                    str(e)
                    if isinstance(e, Failure)
                    else "승인 상태를 확인하지 못했습니다.",
                )
            self.db.execute(
                "UPDATE miy_login SET state=?,error=? WHERE owner=? AND flow=?",
                (state, error, owner, json.dumps(flow)),
            )
            if state == "connected":
                (self.delivery.folder(owner) / ("flow-" + login)).unlink(
                    missing_ok=True
                )

        task = asyncio.create_task(watch())
        self.miy_waiters[owner] = task
        task.add_done_callback(
            lambda done: (
                self.miy_waiters.pop(owner, None)
                if self.miy_waiters.get(owner) is done
                else None
            )
        )

    async def login_action(self, owner, action, data):
        record = self.login_record(owner)
        flow = json.loads(record["flow"]) if record else None
        if action == "miyDisconnect":
            task = self.miy_waiters.pop(owner, None)
            if task:
                task.cancel()
                await asyncio.gather(task, return_exceptions=True)
            if flow:
                await self.cleanup_flow(owner, flow)
            rooms = self.db.execute(
                "SELECT r.id FROM room r JOIN workspace_preview p ON r.id=p.room "
                "WHERE r.owner=? AND p.state IN ('starting','ready','stopping')",
                (owner,),
            ).fetchall()
            for room in rooms:
                await self.previews.stop(room["id"])
            await self.delivery.disconnect(owner)
            self.db.execute("DELETE FROM miy_login WHERE owner=?", (owner,))
            return {"connected": False}
        if action == "miyLogin":
            if (
                record
                and record["state"] == "pending"
                and flow["expiresAt"] > time.time()
            ):
                self.track_login(owner, flow)
                return flow
            if owner in self.miy_waiters:
                return flow
            if flow:
                await self.cleanup_flow(owner, flow)
            flow = await self.delivery.connect(owner)
            self.db.execute(
                "INSERT OR REPLACE INTO miy_login VALUES(?,?,'pending',NULL)",
                (owner, json.dumps(flow)),
            )
            self.track_login(owner, flow)
            return flow
        if not record or uid(data.get("login")) != flow["loginId"]:
            raise Failure("승인 요청을 다시 시작해 주세요.", 409)
        if record["state"] == "failed":
            raise Failure(record["error"] or "승인 요청을 다시 시작해 주세요.", 409)
        if record["state"] == "pending":
            self.track_login(owner, flow)
        return {"connected": record["state"] == "connected"}

    async def cleanup_flow(self, owner, flow):
        root = self.delivery.folder(owner)
        link = root / ("flow-" + uid(flow["loginId"]))
        if link.exists():
            profile = uid(link.read_text())
            if (
                not (root / "active").exists()
                or (root / "active").read_text() != profile
            ):
                (root / ("retire-" + profile)).touch()
            link.unlink()
            await self.delivery.retire(owner)

    async def dispatch(self, owner, action, data):
        owner = uid(owner)
        self.require_allowed(owner)
        if not isinstance(data, dict):
            raise Failure("invalid_request", 400)
        if action == "home":
            rows = self.db.execute(
                """SELECT * FROM (SELECT r.id,COALESCE(r.app_key,r.app) AS app,r.app_instance,r.name,r.status,r.thread,r.created,r.rowid AS position,
                     (SELECT MAX(at) FROM event e WHERE e.room=r.id) AS updated
                   FROM room r WHERE r.owner=?)
                   ORDER BY COALESCE(updated, created, 0) DESC, position DESC""",
                (owner,),
            )
            chats = self.chats(owner)
            names = self.demo_names()
            active = await self.subscription(owner)
            miy_state = await self.delivery.connection(owner)
            login = self.login_record(owner)
            return {
                "viewer": owner,
                "viewerName": "admin"
                if owner == self.cfg.get("local_owner")
                else names.get(owner, owner),
                "demoEligible": owner in names,
                "demoTargets": names if owner == self.cfg.get("local_owner") else {},
                "subscriptionActive": active,
                "miyState": miy_state,
                "miyPending": bool(login and login["state"] == "pending"),
                "rooms": [
                    {
                        **{
                            k: r[k]
                            for k in (
                                "id",
                                "app",
                                "name",
                                "status",
                                "thread",
                                "created",
                                "updated",
                            )
                        },
                        "busy": self.busy(r["id"]),
                        "appInstanceId": r["app_instance"],
                        "chats": chats.get(r["id"], []),
                    }
                    for r in rows
                ],
                "localOwner": owner == self.cfg.get("local_owner"),
                "localEmail": self.cfg.get("owner_email") if active else None,
                "miyConnected": miy_state == "connected",
                "host": self.host.summary(),
            }
        if action == "sourceApps":
            call = await self.delivery.session(owner)
            me = await call("/api/v1/me")
            apps, complete = await pages(call, "/api/v1/apps", "apps")
            return {"apps": source_apps(me, apps), "complete": complete}
        if action == "sources":
            app = data.get("app", "")
            if not isinstance(app, str) or not APP_ID.fullmatch(app):
                raise Failure("앱 ID를 확인해 주세요.", 400)
            call = await self.delivery.session(owner)
            detail = await call(f"/api/v1/apps/{app}")
            try:
                jobs, complete = await pages(
                    call, f"/api/v1/runtime/jobs?appId={app}", "jobs"
                )
                history = True
            except Failure:
                # Deployment history needs a management read; installations remain usable.
                jobs, complete, history = [], False, False
            return {
                "name": detail["app"]["name"],
                "releases": release_rows(detail.get("installations") or [], jobs),
                "history": history,
                "complete": complete,
            }
        if action in ("miyLogin", "miyPoll", "miyDisconnect"):
            async with self.locks[owner]:
                return await self.login_action(owner, action, data)
        if action == "create":
            async with self.locks[owner]:
                self.require_allowed(owner)
                app = data.get("app", "")
                name = data.get("name", "")
                name = name.strip() if isinstance(name, str) else ""
                if not isinstance(app, str) or not APP_ID.fullmatch(app):
                    raise Failure("앱 ID는 영문 소문자로 시작하고 소문자·숫자·대시(-)만 사용해 48자 이내로 입력해 주세요.", 400)
                if not 0 < len(name.encode()) <= 120:
                    raise Failure("작업공간 이름을 확인해 주세요.", 400)
                release = uid(data["release"]) if data.get("release") else None
                visibility = data.get("devVisibility")
                if not release and visibility not in ("private", "shared"):
                    raise Failure("새 앱의 개발 테스트 범위를 선택해 주세요.", 400)
                if release and visibility is not None:
                    raise Failure("기존 앱의 테스트 범위는 작업공간에서 변경할 수 없습니다.", 400)
                await self.delivery.verify(owner)
                chosen = None
                if release:
                    instance = uid(data.get("appInstanceId"))
                    chosen = (await self.delivery.api(owner, f"/api/v1/app-instances/{instance}"))["app"]
                    if chosen.get("appKey") != app or uid(chosen.get("appInstanceId")) != instance:
                        raise Failure("선택한 앱과 릴리스가 일치하지 않습니다.", 409)
                rid = str(uuid.uuid4())
                self.db.execute(
                    "INSERT INTO room(id,owner,app,app_key,name,release,dev_visibility,status,created) VALUES(?,?,?,?,?,?,?,'new',?)",
                    (rid, owner, app, app, name, release, visibility, now_ms()),
                )
                if chosen:
                    self.bind_room(self.room(owner, rid), chosen)
                self.background(owner, rid, "setup")
                return {"id": rid}
        rid = uid(data.get("room"))
        self.room(owner, rid)
        if action in ("previewStart", "previewOpen", "previewStop"):
            if not await self.subscription(owner):
                raise Failure("콘솔 세션을 다시 확인해 주세요.", 403)
            if action == "previewStart":
                await self.execution_grant(owner, rid)
                await self.previews.start(owner, rid, browser_session.get())
            elif action == "previewStop":
                await self.previews.stop(rid)
            else:
                preview = self.previews.row(rid)
                if not preview or preview["state"] != "ready":
                    raise Failure("프리뷰가 준비되지 않았습니다.", 409)
                return {"lease":preview["lease"], "origin":self.previews.url(preview["lease"])}
            return self.previews.status(rid)
        if action == "planRevision":
            return self.planning.revision(rid, uid(data.get("thread")), data.get("id"))
        if action == "events":
            return await self.events(owner, rid, data)
        files = self.files(rid)
        if action == "fileList":
            return files.list(data.get("path"), str(data.get("after", "")))
        if action == "fileInfo":
            return files.info(data.get("path"))
        if action == "documentPreview":
            async with self.locks[("document", rid)], self.document_slots:
                self.require_allowed(owner)
                return await files.document(data.get("path"), data.get("version"))
        if self.busy(rid):
            raise Failure("작업공간 준비가 진행 중입니다. 끝난 뒤 다시 시도해 주세요.")
        async with self.locks[rid]:
            self.require_allowed(owner)
            row = self.room(owner, rid)
            if action == "resourceFile":
                event = self.db.execute(
                    "SELECT id,thread,native_id,body FROM event WHERE room=? AND kind='tool' AND id=?",
                    (rid, data.get("event")),
                ).fetchone()
                index = data.get("index")
                if not event or type(index) is not int:
                    raise Failure("리소스를 찾을 수 없습니다.", 404)
                body = json.loads(event["body"])
                resources = body.get("resources") or []
                if not 0 <= index < len(resources):
                    raise Failure("리소스를 찾을 수 없습니다.", 404)
                resource = resources[index]
                if resource.get("file"):
                    return resource["file"]
                if event["thread"] != row["thread"] or not await self.subscription(
                    owner
                ):
                    raise Failure("리소스를 열려면 이 대화를 이어가 주세요.", 409)
                rpc = await self.session(owner, rid)
                await self.thread(owner, row, rpc)
                result = await rpc.call(
                    "mcpServer/resource/read",
                    {
                        "server": body["server"],
                        "threadId": row["thread"],
                        "originCallId": event["native_id"],
                        "environmentId": body.get("environment"),
                        "uri": resource["uri"],
                    },
                )
                parts = [
                    {"type": "resource", "resource": r}
                    for r in result.get("contents", [])
                    if isinstance(r, dict)
                ]
                saved = native_files(
                    files,
                    {"type": "mcpToolCall", "result": {"content": parts}},
                    row["thread"],
                    None,
                )
                if not saved:
                    raise Failure("도구가 열 수 있는 파일을 반환하지 않았습니다.", 422)
                resource["file"] = saved[0]
                body.setdefault("files", []).extend(saved)
                self.db.execute(
                    "UPDATE event SET body=? WHERE id=?",
                    (json.dumps(body, ensure_ascii=False), event["id"]),
                )
                self.bump(rid)
                return saved[0]
            if action == "removeReference":
                if row["status"] in BUSY:
                    raise Failure("실행이 끝난 뒤 삭제해 주세요.", 409)
                self.planning.remove(rid, data.get("id"))
                self.bump(rid)
                return {}
            if action == "fileSave":
                if not await self.subscription(owner):
                    raise Failure("Codex 연결이 필요합니다.", 403)
                if row["status"] in BUSY or row["thread"] != data.get("expectedThread"):
                    raise Failure("현재 대화와 실행 상태를 다시 확인해 주세요.", 409)
                if data.get("createCopy") is True:
                    return files.create_copy(data.get("name"), data.get("text"))
                return files.save(
                    data.get("path"), data.get("version"), data.get("text")
                )
            if action == "retrySetup" and row["status"] in ("new", "setup_failed"):
                if data.get("previousAppInstanceId"):
                    previous = uid(data["previousAppInstanceId"])
                    if self.busy(rid) or row["app_instance"] or previous != row["retired_instance"]:
                        raise Failure("이전 앱 인스턴스를 다시 확인해 주세요.", 409)
                    self.db.execute("UPDATE room SET confirmed_instance=? WHERE id=?", (previous, rid))
                self.background(owner, rid, "setup")
                return {}
            if action == "resume":
                if row["status"] != "interrupted" or not row["thread"]:
                    return {}
                rpc = await self.session(owner, rid)
                await self.thread(owner, row, rpc)
                return {}
            if action == "codexStatus":
                if not await self.subscription(owner):
                    return {"connected": False}
                rpc = await self.session(owner, rid)
                a = (await rpc.call("account/read", {})).get("account") or {}
                limits = None
                if a.get("type") == "chatgpt":
                    with contextlib.suppress(
                        Failure, KeyError, TypeError, AttributeError
                    ):
                        snap = (
                            await rpc.call("account/rateLimits/read", {}, timeout=10)
                        )["rateLimits"]
                        limits = {
                            "primary": rate_window(snap.get("primary")),
                            "secondary": rate_window(snap.get("secondary")),
                        }
                return {
                    "connected": a.get("type") == "chatgpt",
                    "email": a.get("email"),
                    "type": a.get("type"),
                    "plan": a.get("planType"),
                    "limits": limits,
                }
            if action == "models":
                if row["status"] in ("new", "setup_failed"):
                    return {
                        "models": [],
                        "model": row["model"],
                        "effort": row["effort"],
                    }
                rpc = await self.session(owner, rid)
                return {
                    "models": await self.models(rpc),
                    "model": row["model"],
                    "effort": row["effort"],
                }
            if action in ("codexLogin", "codexApiKey"):
                raise Failure("서버에 지정된 구독을 사용합니다.", 403)
            if action in {
                "approve",
                "answerQuestion",
                "interrupt",
                "send",
                "prepare",
                "newChat",
                "openChat",
            } and not await self.subscription(owner):
                raise Failure("이 브라우저의 데모 연결이 종료됐습니다.", 403)
            if action == "send":
                nonce = uid(data.get("nonce"))
                prior = self.db.execute(
                    "SELECT signature,state FROM console_submission WHERE room=? AND nonce=?",
                    (rid, nonce),
                ).fetchone()
                if prior:
                    if (
                        prior["signature"] != self.signature(data)
                        or prior["state"] != "accepted"
                    ):
                        raise Failure(
                            "요청의 내용 또는 실행 상태가 바뀌었습니다. 대화를 확인해 주세요.",
                            409,
                        )
                    return {}
                if self.db.execute(
                    "SELECT 1 FROM sent WHERE room=? AND nonce=?", (rid, nonce)
                ).fetchone():
                    return {}
            if action in ("approve", "answerQuestion", "interrupt", "send") and (
                data.get("expectedThread") != row["thread"]
                or "expectedTurn" not in data
                or data["expectedTurn"]
                != (row["turn"] if row["status"] in BUSY else None)
            ):
                raise Failure(
                    "대화 또는 실행이 바뀌었습니다. 대상을 다시 확인해 주세요.", 409
                )
            if action == "answerQuestion":
                pending = self.questions.get(rid, {})
                for req_id, question in list(pending.items()):
                    if question["key"] != data.get("key"):
                        continue
                    answers = data.get("answers")
                    if not isinstance(answers, dict) or set(answers) != {
                        q["id"] for q in question["questions"]
                    }:
                        raise Failure("모든 질문에 답해 주세요.", 400)
                    native = {}
                    for q in question["questions"]:
                        a = answers[q["id"]]
                        if not isinstance(a, str) or not 0 < len(a.strip()) <= 4000:
                            raise Failure("응답을 확인해 주세요.", 400)
                        native[q["id"]] = {"answers": [a.strip()]}
                    await self.live[rid][0].send(
                        {"id": req_id, "result": {"answers": native}}
                    )
                    self.event(
                        rid,
                        "questionAnswer",
                        {"replies": question_replies(question["questions"], native)},
                        f"question-answer:{row['thread']}:{question.get('itemId') or question['key']}",
                        row["turn"],
                        row["thread"],
                    )
                    pending.pop(req_id, None)
                    if (
                        self.room(owner, rid)["status"] == "waiting"
                        and not self.approvals.get(rid)
                        and not any(q["blocking"] for q in pending.values())
                    ):
                        self.status(rid, "running")
                    self.bump(rid)
                    return {}
                raise Failure("종료된 질문입니다.",409)
            if action == "approve":
                approval = self.approvals.get(rid)
                if not approval or data.get("key") != approval["key"]:
                    raise Failure("승인 요청이 만료됐습니다.")
                decision = data.get("decision")
                if decision is None:
                    decision = "accept" if data.get("accept") is True else "decline"
                if decision not in approval["decisions"]:
                    raise Failure("이 요청에서 선택할 수 없는 응답입니다.", 400)
                await self.live[rid][0].send(
                    {"id": approval["id"], "result": {"decision": decision}}
                )
                self.approvals.pop(rid, None)
                if not any(q["blocking"] for q in self.questions.get(rid, {}).values()):
                    self.status(rid, "running")
                return {}
            if action == "interrupt":
                if rid not in self.live or not row["turn"] or not row["thread"]:
                    raise Failure("실행 중인 요청이 없습니다.")
                return await self.live[rid][0].call(
                    "turn/interrupt", {"threadId": row["thread"], "turnId": row["turn"]}
                )
            if action == "send" and row["status"] == "running" and row["turn"]:
                if data.get("planRevisionId") is not None:
                    raise Failure("현재 실행이 끝난 뒤 계획을 실행해 주세요.",409)
                if data.get("repair") is True:
                    raise Failure("현재 실행이 끝난 뒤 수정을 요청해 주세요.", 409)
                # Add guidance to the active turn instead of waiting for it to finish.
                text, nonce = self.message(data)
                if rid not in self.live:
                    raise Failure("실행이 끝난 뒤 다시 시도해 주세요.")
                rpc = self.live[rid][0]
                mode = "plan" if getattr(rpc, "planning", False) is True else "execute"
                if data.get("mode", mode) != mode:
                    raise Failure("현재 실행이 끝난 뒤 모드를 변경해 주세요.", 409)
                ids = data.get("attachmentIds", [])
                inputs = self.planning.inputs(rid, ids, text, append=True)
                self.record_submission(row, data, mode, ids, row["turn"])
                await self.submission_call(rpc,rid,nonce,
                    "turn/steer",
                    {
                        "threadId": row["thread"],
                        "expectedTurnId": row["turn"],
                        "clientUserMessageId": nonce,
                        "input": inputs,
                    },
                )
                self.accept_submission(rid, nonce, row["turn"])
                self.event(rid, "user", {"text": text, "steer": True, "refs": ids}, turn=row["turn"])
                return {"steered": True}
            if row["status"] in BUSY:
                raise Failure("실행이 끝난 뒤 다시 시도해 주세요.")
            if row["status"] in ("new", "setup_failed"):
                raise Failure("작업공간 준비를 다시 실행해 주세요.")
            if action == "prepare":
                self.background(owner, rid, "prepare")
                return {}
            if action == "reportCheck":
                return await self.report_check(row)
            if row["status"] in ("registration_pending", "registration_rejected"):
                raise Failure("앱 등록 승인이 필요합니다.")
            if action == "newChat":
                if not row["thread"]:
                    raise Failure("프로젝트 연결 확인을 먼저 실행해 주세요.")
                await self.close(rid)
                self.planning.inputs(rid, [], "")
                rpc = await self.session(owner, rid)
                tid = await self.thread(owner, {**dict(row), "thread": None}, rpc)
                self.db.execute(
                    "UPDATE room SET turn=NULL,status=CASE WHEN status='configured' THEN status ELSE 'idle' END WHERE id=?",
                    (rid,),
                )
                self.streams.pop(rid, None)
                self.bump(rid)
                return {"thread": tid}
            if action == "openChat":
                tid = uid(data.get("thread"))
                if tid == row["thread"]:
                    return {"thread": tid}
                if not self.db.execute(
                    "SELECT 1 FROM event WHERE room=? AND thread=? LIMIT 1", (rid, tid)
                ).fetchone():
                    raise Failure("대화를 찾을 수 없습니다.", 404)
                await self.close(rid)
                self.planning.inputs(rid, [], "")
                rpc = await self.session(owner, rid)
                await self.thread(owner, {**dict(row), "thread": tid}, rpc)
                self.db.execute(
                    "UPDATE room SET thread=?,turn=NULL,status=CASE WHEN status='configured' THEN status ELSE 'idle' END WHERE id=?",
                    (tid, rid),
                )
                self.streams.pop(rid, None)
                self.bump(rid)
                return {"thread": tid}
            if action == "send":
                text, nonce = self.message(data)
                # A check that failed inside the project opens the conversation for its repair,
                # also before the workspace has ever passed. Permissions are still compared below.
                repair = self.repairing(row)
                if not (repair and row["status"] in ("configured", *USABLE)) and (
                    row["status"] not in USABLE
                    or not row["thread"]
                ):
                    raise Failure("프로젝트 연결 확인을 먼저 실행해 주세요.")
                mode = data.get("mode", "execute")
                if mode not in ("plan", "execute"):
                    raise Failure("모드를 확인해 주세요.", 400)
                if data.get("repair") is True:
                    if not repair or mode != "execute" or data.get("planRevisionId") is not None:
                        raise Failure("수정할 준비 검사 오류가 없습니다. 상태를 다시 확인해 주세요.", 409)
                    record = self.db.execute("SELECT detail FROM room_check WHERE room=? ORDER BY id DESC LIMIT 1", (rid,)).fetchone()
                    text = repair_prompt(repair, json.loads(record["detail"]) if record else None)
                ids = data.get("attachmentIds", [])
                revision = None
                if data.get("planRevisionId") is not None:
                    revision = self.planning.revision(
                        rid, row["thread"], data["planRevisionId"]
                    )
                    if mode == "execute":
                        ids = list(dict.fromkeys(revision["refs"] + ids))
                        text = text or f"계획 v{revision['version']}을 구현해 주세요."
                    else:
                        ids = data.get("attachmentIds", revision["refs"])
                        if not text:
                            raise Failure("계획에서 수정할 내용을 입력해 주세요.", 400)
                elif mode == "plan" and "attachmentIds" not in data:
                    ids = self.planning.last_plan_refs(rid, row["thread"])
                rpc = await self.session(owner, rid, planning=mode=="plan")
                overrides = {}
                model, effort = data.get("model"), data.get("effort")
                if model is not None:
                    chosen = next(
                        (m for m in await self.models(rpc) if m["id"] == model), None
                    )
                    if chosen is None:
                        raise Failure("선택한 모델을 사용할 수 없습니다.", 400)
                    overrides["model"] = chosen["model"]
                    if effort is not None:
                        if effort not in {e["id"] for e in chosen["efforts"]}:
                            raise Failure("선택한 추론 강도를 사용할 수 없습니다.", 400)
                        overrides["effort"] = effort
                    self.db.execute(
                        "UPDATE room SET model=?,effort=? WHERE id=?",
                        (chosen["id"], overrides.get("effort"), rid),
                    )
                if model is None and (mode == "plan" or data.get("mode") or revision):
                    models = await self.models(rpc)
                    chosen = next(
                        (m for m in models if m["default"]),
                        models[0] if models else None,
                    )
                    if not chosen:
                        raise Failure("모델 목록을 다시 확인해 주세요.")
                    overrides["model"] = chosen["model"]
                if overrides.get("model"):
                    overrides["collaborationMode"] = {
                        "mode": "plan" if mode == "plan" else "default",
                        "settings": {
                            "model": overrides["model"],
                            "reasoning_effort": overrides.get("effort"),
                            "developer_instructions": None,
                        },
                    }
                if revision:
                    overrides["additionalContext"] = {
                        ("approved_plan" if mode == "execute" else "plan_to_revise"): {
                            "kind": "application",
                            "value": revision["body"],
                        }
                    }
                inputs = self.planning.inputs(rid, ids, text)
                tid = await self.thread(owner, row, rpc, repair=bool(repair))
                current = self.room(owner, rid)
                if (current["app_instance"] or current["grant_id"]) and (
                    repair or getattr(rpc, "verified_workspace", None) != (tid, mode == "plan")
                ):
                    await self.verify_workspace(current, rpc, tid, planning=mode == "plan", repair=bool(repair))
                self.require_allowed(owner)
                self.record_submission({**dict(row),"thread":tid}, data, mode, ids)
                self.streams.pop(rid, None)
                self.event(rid, "user", {"text": text, "refs": ids, "mode":mode, "planRevisionId":data.get("planRevisionId")}, native_id="input:"+nonce)
                try:
                    r = await self.submission_call(rpc,rid,nonce,
                        "turn/start",
                        {
                            "threadId": tid,
                            "environments": [
                                {"environmentId": "project", "cwd": "/work/app"}
                            ],
                            "sandboxPolicy": {
                                "type": "externalSandbox",
                                "networkAccess": "enabled",
                            },
                            "clientUserMessageId": nonce,
                            "input": inputs,
                            "summary": "auto",
                            **overrides,
                        },
                    )
                except Exception:
                    confirmed = self.db.execute(
                        "SELECT state FROM console_submission WHERE room=? AND nonce=?",
                        (rid, nonce),
                    ).fetchone()
                    if confirmed and confirmed["state"] == "accepted":
                        return {}
                    self.status(rid, "interrupted")
                    raise
                self.db.execute(
                    "UPDATE room SET turn=?,status=CASE WHEN status='starting' THEN 'running' ELSE status END WHERE id=?",
                    (r["turn"]["id"], rid),
                )
                self.accept_submission(rid,nonce,r["turn"]["id"])
                self.stream(rid, r["turn"]["id"])
                self.bump(rid)
                return {}
            if action == "diff":
                if not row["baseline"]:
                    raise Failure("작업공간 기준 커밋을 확인할 수 없습니다.")
                cmd = [
                    "git",
                    "-c",
                    "core.fsmonitor=false",
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    row["baseline"],
                    "--",
                ]
                code, out = await capture(self.linux.worker(rid) + cmd)
                if code:
                    raise Failure("변경 조회 실패")
                code, others = await capture(
                    self.linux.worker(rid)
                    + ["git", "ls-files", "--others", "--exclude-standard"]
                )
                if code:
                    raise Failure("새 파일 조회 실패")
                return {
                    "text": out[:400000].decode(errors="replace"),
                    "truncated": len(out) > 400000,
                    "untracked": others.decode(errors="replace").splitlines()[:500],
                }
            if action == "review":
                if row["publishing"] and row["publishing"] == row["request"]:
                    previous = json.loads(row["review"])
                    existing = await self.delivery.find_submission(
                        owner, row["app"], row["request"], previous["image"], row["app_instance"]
                    )
                    if existing:
                        self.db.execute(
                            "UPDATE room SET job=?,publishing=NULL WHERE id=?",
                            (uid(existing["id"]), rid),
                        )
                        return {
                            "key": row["request"],
                            **{
                                k: previous[k]
                                for k in ("app", "version", "commit", "hash", "image")
                            },
                        }
                review = await self.delivery.review(owner, rid, row["app"])
                key = (
                    row["request"]
                    if row["review"] and json.loads(row["review"]) == review
                    else str(uuid.uuid4())
                )
                self.db.execute(
                    "UPDATE room SET review=?,request=?,job=CASE WHEN request=? THEN job ELSE NULL END WHERE id=?",
                    (json.dumps(review), key, key, rid),
                )
                return {
                    "key": key,
                    **{
                        k: review[k]
                        for k in ("app", "version", "commit", "hash", "image")
                    },
                }
            if action == "publish":
                if not row["request"] or data.get("key") != row["request"]:
                    raise Failure("게시 검토가 필요합니다.")
                if row["job"]:
                    return {"job": row["job"]}
                review = json.loads(row["review"])
                # Reconcile an acknowledgement lost after submission before rechecking preflight.
                job = await self.delivery.find_submission(
                    owner, row["app"], row["request"], review["image"], row["app_instance"]
                )
                if job is None:
                    if review != await self.delivery.review(owner, rid, row["app"]):
                        raise Failure(
                            "빌드 또는 설치 상태가 바뀌었습니다. 다시 검토해 주세요."
                        )
                    self.require_allowed(owner)
                    self.db.execute(
                        "UPDATE room SET publishing=? WHERE id=?", (row["request"], rid)
                    )
                    job = await self.delivery.api(
                        owner,
                        f"/api/v1/apps/{row['app']}/runtime",
                        {
                            "action": "deploy",
                            "environment": "dev",
                            "imageId": review["image"],
                            "releaseId": None,
                            "idempotencyKey": row["request"],
                            "expectedState": review["state"],
                            "confirmed": False,
                        },
                    )
                jid = uid(job["id"])
                self.db.execute(
                    "UPDATE room SET job=?,publishing=NULL WHERE id=?", (jid, rid)
                )
                self.bump(rid)
                return {"job": jid}
            if action == "job" and row["job"]:
                job = await self.delivery.api(
                    owner, "/api/v1/runtime/jobs/" + row["job"]
                )
                installed = await self.delivery.installed(
                    owner, row["app"], job, json.loads(row["review"])["image"]
                )
                return {
                    "status": job.get("status"),
                    "releaseId": job.get("releaseId"),
                    "error": job.get("errorCode"),
                    "url": self.linux.dev_origin
                    + "/a/"
                    + uid(row["app_instance"])
                    if installed
                    else None,
                }
            raise Failure("unknown_action", 404)

    async def report_check(self, row):
        """Send the failed check's diagnosis to this installation's fault reports, once."""
        rid = row["id"]
        state = self.check_state(row)
        if not state or state.get("level") != "error" or not state.get("kind"):
            raise Failure("신고할 준비 검사 오류가 없습니다.", 409)
        if state.get("reportId"):
            return {"id": state["reportId"]}
        report = state.get("pendingReportId")
        try:
            if not report:
                records = self.db.execute("SELECT at,step,kind,code,detail FROM room_check WHERE room=? ORDER BY id DESC LIMIT 5", (rid,)).fetchall()
                bundle = None
                with contextlib.suppress(OSError, ValueError, KeyError, TypeError, Failure):
                    with self.files(rid).open("/work/app/miy.bundle.json") as (source, _):
                        bundle = str(json.loads(source.read(2 << 20))["bundleVersion"])[:30]
                text = report_text(self.cfg.get("origin"), state, records, self.host.summary(),
                                   {"projectBundle": bundle, "runner": IMAGE, "room": rid, "appInstance": row["app_instance"]})
                report = await self.delivery.report_cli("send", "--save-only", "--server", self.delivery.portal,
                                                       "--message-file", "-", stdin=text.encode())
                state["pendingReportId"] = report
                # A background check may finish while the CLI saves the outbox file.
                self.db.execute("UPDATE room SET check_result=? WHERE id=? AND check_result=?",
                                (json.dumps(state, ensure_ascii=False), rid, row["check_result"]))
            await self.delivery.report_cli("retry", report)
        except (Failure, TimeoutError, OSError, KeyError, ValueError):
            raise Failure("신고를 보내지 못했습니다. 잠시 후 다시 시도해 주세요.", 503) from None
        current = self.check_state(self.room(row["owner"], rid))
        if current and current.get("note") == state.get("note"):
            current.pop("pendingReportId", None)
            current["reportId"] = report
            self.db.execute("UPDATE room SET check_result=? WHERE id=?", (json.dumps(current, ensure_ascii=False), rid))
            self.bump(rid)
        print("console check reported:", f"room={rid[:8]} report={report}", file=sys.stderr, flush=True)
        return {"id": report}

    @staticmethod
    def signature(data):
        fields = {
            k: data.get(k)
            for k in (
                "expectedThread",
                "expectedTurn",
                "text",
                "model",
                "effort",
                "mode",
                "attachmentIds",
                "planRevisionId",
            )
        }
        return hashlib.sha256(json.dumps(fields, sort_keys=True).encode()).hexdigest()

    async def submission_call(self, rpc, rid, nonce, method, params):
        try:
            return await rpc.call(method, params)
        except RpcRejected:
            self.db.execute(
                "DELETE FROM console_submission WHERE room=? AND nonce=? AND state='starting'",
                (rid, nonce),
            )
            raise
        except BaseException:
            self.db.execute(
                "UPDATE console_submission SET state='uncertain' WHERE room=? AND nonce=? AND state='starting'",
                (rid, nonce),
            )
            raise

    def record_submission(self, row, data, mode, ids, turn=None):
        with self.db:
            self.db.execute("BEGIN")
            self.db.execute(
                "INSERT INTO console_submission VALUES(?,?,?,?,?,?,?,?)",
                (
                    row["id"],
                    uid(data["nonce"]),
                    row["thread"],
                    turn,
                    mode,
                    json.dumps(ids),
                    self.signature(data),
                    "starting",
                ),
            )
            if turn is None:
                self.db.execute(
                    "UPDATE room SET status='starting',turn=NULL WHERE id=?",
                    (row["id"],),
                )

    def accept_submission(self, rid, nonce, turn):
        self.db.execute(
            "UPDATE console_submission SET state='accepted',turn=? WHERE room=? AND nonce=?",
            (turn, rid, nonce),
        )

    @staticmethod
    def message(data):
        text = data.get("text", "")
        text = text.strip() if isinstance(text, str) else ""
        nonce = uid(data.get("nonce"))
        ids = data.get("attachmentIds", [])
        if (
            not isinstance(ids, list)
            or len(ids) > 20
            or any(not isinstance(i, str) for i in ids)
            or len(set(ids)) != len(ids)
        ):
            raise Failure("메시지당 참조 파일은 20개까지 선택할 수 있습니다.", 400)
        if len(text) > 24000 or not (text or data.get("attachmentIds") or data.get("planRevisionId")):
            raise Failure("내용을 확인해 주세요.", 400)
        return text, nonce

    async def download(self, req, w):
        owner, room = uid(req["owner"]), uid(req["room"])
        self.require_allowed(owner)
        self.room(owner, room)
        path = req.get("path", "")
        if path.startswith("reference:"):
            record = self.planning.reference(room, path.removeprefix("reference:"))
            f = (self.planning.folder(room) / record["id"]).open("rb")
            name = record["name"]
        else:
            name = None
        with contextlib.ExitStack() as stack:
            if name is None:
                f, info = stack.enter_context(
                    self.files(room).open(path, req.get("version"))
                )
            else:
                stack.enter_context(f)
                info = os.fstat(f.fileno())
            w.write(json.dumps({"size":info.st_size,"name":name}).encode()+b"\n")
            try:
                remaining = info.st_size
                while remaining:
                    chunk = await asyncio.to_thread(f.read, min(262144, remaining))
                    if not chunk:
                        break
                    w.write(chunk)
                    await w.drain()
                    remaining -= len(chunk)
            except (ConnectionError, OSError):
                pass
            finally:
                w.close()

    async def client(self, r, w):
        try:
            prefix = await asyncio.wait_for(r.readexactly(1), 5)
            if prefix == b"R":
                header = await asyncio.wait_for(r.readline(), 5)
                if len(header) > 8192:
                    raise Failure("invalid_upload", 400)
                meta = json.loads(header)
                owner, rid = uid(meta["owner"]), uid(meta["room"])

                def authorize():
                    self.require_allowed(owner)
                    self.room(owner, rid)

                authorize()
                w.write(b"OK\n")
                await w.drain()
                async with self.locks[("upload", rid)]:
                    result = await asyncio.wait_for(
                        self.planning.upload(
                            rid, meta["id"], meta["name"], meta["size"], r, authorize
                        ),
                        150,
                    )
                self.bump(rid)
                w.write(json.dumps({"status": 200, "body": result}).encode())
                await w.drain()
                w.close()
                return
            raw = prefix + await asyncio.wait_for(r.read(-1), 5)
            if len(raw) > 3 * 1024 * 1024:
                raise Failure("request_too_large", 413)
            req = json.loads(raw)
            if len(raw) > 65536 and req.get("action") != "fileSave":
                raise Failure("request_too_large", 413)
            if req.get("download"):
                await self.download(req, w)
                return
            browser_session.set(req.get("browser"))
            result = await self.dispatch(req["owner"], req["action"], req["input"])
            response = {"status": 200, "body": result}
        except Failure as e:
            response = {"status": e.status, "body": {"error": str(e)}}
        except Exception as e:  # noqa: BLE001 - never return raw service or credential errors to the browser
            print(
                "console operation failed:",
                type(e).__name__,
                file=sys.stderr,
                flush=True,
            )
            response = {"status": 503, "body": {"error": "작업을 완료하지 못했습니다."}}
        try:
            w.write(json.dumps(response, ensure_ascii=False).encode())
            await w.drain()
        except ConnectionError:
            pass  # The browser may have abandoned a long poll.
        finally:
            w.close()


async def main(cfg):
    os.umask(0o077)
    app = Console(cfg)
    await app.previews.recover()
    for record in app.db.execute(
        "SELECT owner, flow FROM miy_login WHERE state='pending'"
    ):
        app.track_login(record["owner"], json.loads(record["flow"]))
    path = Path(cfg["runtime_socket"])
    path.unlink(missing_ok=True)
    server = await asyncio.start_unix_server(app.client, path)
    os.chmod(path, 0o660)

    async def revoked():
        while True:
            await asyncio.sleep(10)
            await app.previews.expire()
            for rid in list(app.live):
                owner = app.db.execute(
                    "SELECT owner FROM room WHERE id=?", (rid,)
                ).fetchone()[0]
                row = app.room(owner, rid)
                rpc = app.live[rid][0]
                try:
                    authorized = app.allowed(owner) and await app.subscription(
                        owner, getattr(rpc, "browser", None)
                    )
                except (Failure, OSError, TimeoutError, ValueError):
                    authorized = False
                if app.live.get(rid, (None,))[0] is not rpc:
                    continue
                if not authorized and row["status"] in BUSY:
                    app.status(rid, "interrupted")
                if not authorized or (
                    row["status"] not in BUSY
                    and not app.locks[rid].locked()
                    and time.monotonic() - app.used.get(rid, 0) > 900
                ):
                    await app.close(rid)

    async def recover_grants():
        while True:
            await app.delivery.recover_grants()
            await asyncio.sleep(60)

    async def preflight():
        while True:
            try:
                await app.host.refresh()
            except Exception as e:  # noqa: BLE001 - a failed probe must not stop the console
                print("console host check failed:", type(e).__name__, file=sys.stderr, flush=True)
            await asyncio.sleep(30)

    recovery = asyncio.create_task(recover_grants())
    watcher = asyncio.create_task(revoked())
    host = asyncio.create_task(preflight())
    try:
        async with server:
            await server.serve_forever()
    finally:
        watcher.cancel()
        recovery.cancel()
        host.cancel()
        await asyncio.gather(watcher, recovery, host, return_exceptions=True)
        for rid in list(app.previews.jobs):
            await app.previews.stop(rid)
        for rid in list(app.live):
            await app.close(rid)


if __name__ == "__main__":
    asyncio.run(main(json.loads(Path(sys.argv[1]).read_bytes())))
