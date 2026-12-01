export function duration(ms) {
  if (ms == null || Number.isNaN(ms)) return "";
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 1) return "1초 미만";
  if (s < 60) return `${s}초`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}분 ${s % 60}초`;
  return `${Math.floor(m / 60)}시간 ${m % 60}분`;
}

export function ago(at) {
  if (!at) return "";
  const s = Math.round((Date.now() - at) / 1000);
  if (s < 45) return "방금";
  if (s < 3600) return `${Math.round(s / 60)}분 전`;
  if (s < 86400) return `${Math.round(s / 3600)}시간 전`;
  if (s < 86400 * 7) return `${Math.round(s / 86400)}일 전`;
  return new Date(at).toLocaleDateString("ko-KR", { month: "short", day: "numeric" });
}

export function clock(at) {
  if (!at) return "";
  return new Date(at).toLocaleString("ko-KR", {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function tokens(n) {
  if (!n) return "0";
  if (n < 1000) return String(n);
  if (n < 1_000_000) return `${(n / 1000).toFixed(n < 10_000 ? 1 : 0)}K`;
  return `${(n / 1_000_000).toFixed(1)}M`;
}

// eslint-disable-next-line no-control-regex
const ANSI = /\u001b\[[0-9;?]*[ -/]*[@-~]|\u001b\][^\u0007]*\u0007/g;
export const stripAnsi = (s) => (s || "").replace(ANSI, "");

export function shellCommand(command) {
  const c = (command || "").trim();
  const m = c.match(/^(?:\/\S+\/)?(?:ba|z)?sh\s+-l?c\s+(['"])([\s\S]*)\1$/);
  return m ? m[2].replace(/'\\''/g, "'") : c;
}

const base = (p) => (p || "").split("/").filter(Boolean).pop() || p;

export function commandLabel(body) {
  const actions = body.actions || [];
  if (actions.length && actions.every((a) => a.type === "read")) {
    return { verb: "읽기", detail: actions.map((a) => a.name || base(a.path)).join(", ") };
  }
  if (actions.length === 1 && actions[0].type === "search") {
    const a = actions[0];
    return { verb: "검색", detail: [a.query, a.path && base(a.path)].filter(Boolean).join(" · ") };
  }
  if (actions.length === 1 && actions[0].type === "list") {
    return { verb: "목록", detail: actions[0].path || "." };
  }
  return { verb: "실행", detail: shellCommand(body.command) };
}

/** First bold heading in a reasoning summary, as Codex clients show while it streams. */
export function reasoningTitle(body) {
  const text = [...(body.summary || [])].reverse().find((s) => s.trim()) || "";
  const m = text.match(/\*\*(.+?)\*\*/);
  if (m) return m[1];
  const line = text.split("\n").find((l) => l.trim());
  return line ? line.replace(/[#*_`]/g, "").slice(0, 80) : "";
}

export function parseDiff(text) {
  const files = [];
  let file = null;
  for (const line of (text || "").split("\n")) {
    if (line.startsWith("diff --git ")) {
      const m = line.match(/^diff --git a\/(.+?) b\/(.+)$/);
      file = { path: m ? m[2] : line.slice(11), from: m?.[1], lines: [], add: 0, del: 0, status: "modified" };
      files.push(file);
      continue;
    }
    if (!file) {
      if (!line.startsWith("--- ") && !line.startsWith("+++ ") && !line.startsWith("@@")) continue;
      file = { path: "", lines: [], add: 0, del: 0, status: "modified" };
      files.push(file);
    }
    if (line.startsWith("new file")) file.status = "added";
    else if (line.startsWith("deleted file")) file.status = "deleted";
    else if (line.startsWith("rename to ")) file.status = "renamed";
    else if (line.startsWith("Binary files")) file.binary = true;
    else if (line.startsWith("+++ ")) {
      const p = line.slice(4).replace(/^b\//, "");
      if (p !== "/dev/null" && !file.path) file.path = p;
    } else if (line.startsWith("--- ")) {
      const p = line.slice(4).replace(/^a\//, "");
      if (p !== "/dev/null" && !file.path) file.path = p;
    } else if (line.startsWith("@@")) file.lines.push({ t: "hunk", s: line });
    else if (file.lines.length || line.startsWith("+") || line.startsWith("-") || line.startsWith(" ")) {
      if (line.startsWith("+")) {
        file.add++;
        file.lines.push({ t: "add", s: line.slice(1) });
      } else if (line.startsWith("-")) {
        file.del++;
        file.lines.push({ t: "del", s: line.slice(1) });
      } else if (line.startsWith("\\")) file.lines.push({ t: "meta", s: line });
      else if (file.lines.length) file.lines.push({ t: "ctx", s: line.slice(1) });
    }
  }
  return files.filter((f) => f.path || f.lines.length);
}

/** Per-file diff from a fileChange item: unified hunks, or whole content for an added file. */
export function changeDiff(change) {
  const diff = change.diff || "";
  if (/^(@@|---|\+\+\+|diff --git)/m.test(diff)) {
    const [parsed] = parseDiff(diff.startsWith("diff --git") || diff.startsWith("---") ? diff : `--- a/${change.path}\n+++ b/${change.path}\n${diff}`);
    if (parsed) return { ...parsed, path: change.path, status: kindStatus(change.kind) };
  }
  const lines = diff.replace(/\n$/, "").split("\n");
  const del = change.kind === "delete";
  return {
    path: change.path,
    status: kindStatus(change.kind),
    add: del ? 0 : diff ? lines.length : 0,
    del: del ? lines.length : 0,
    lines: diff ? lines.map((s) => ({ t: del ? "del" : "add", s })) : [],
  };
}

function kindStatus(kind) {
  return { add: "added", delete: "deleted", update: "modified" }[kind] || "modified";
}

export function diffStats(files) {
  return files.reduce((a, f) => ({ add: a.add + f.add, del: a.del + f.del }), { add: 0, del: 0 });
}

export function langOf(path) {
  const ext = (path || "").split(".").pop().toLowerCase();
  return (
    {
      rs: "rust", ts: "typescript", tsx: "typescript", js: "javascript", jsx: "javascript", mjs: "javascript",
      json: "json", py: "python", sh: "bash", css: "css", html: "xml", xml: "xml", svg: "xml",
      toml: "ini", yaml: "yaml", yml: "yaml", sql: "sql", md: "markdown",
    }[ext] || null
  );
}

export const statusLabel = {
  new: "준비 중",
  configured: "연결 확인 필요",
  registration_pending: "앱 등록 계속",
  registration_rejected: "앱 등록 거절",
  idle: "대기",
  starting: "시작 중",
  running: "작업 중",
  waiting: "승인 대기",
  interrupted: "중단됨",
  failed: "실패",
  setup_failed: "준비 실패",
};

export function planExecutionLabel(plan, waitingLabel = "입력 대기") {
  const phase = {
    starting: "구현 시작 중", running: "구현 중", waiting: "구현 중 · " + waitingLabel,
    completed: "구현 작업 완료", interrupted: "구현 중단", failed: "구현 실패",
  }[plan.execution.status] || "구현 상태 확인 필요";
  return `계획 v${plan.version} ${phase}`;
}

export function tone(status) {
  if (["running", "starting"].includes(status)) return "run";
  if (["waiting", "registration_pending"].includes(status)) return "warn";
  if (["failed", "setup_failed", "registration_rejected"].includes(status)) return "bad";
  if (status === "idle" || status === "completed") return "ok";
  return "mute";
}
