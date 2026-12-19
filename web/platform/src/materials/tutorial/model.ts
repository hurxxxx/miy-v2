import { requestId } from "../../lib/paths";

export const chapters = [
  { id: "agent", steps: ["choose", "install", "signIn"] },
  { id: "miy", steps: ["setup", "account"] },
  { id: "project", steps: ["init", "prepare", "register"] },
  { id: "connection", steps: ["launch", "create"] },
  { id: "development", steps: ["code", "preview"] },
  { id: "delivery", steps: ["build", "deploy", "verify"] },
  { id: "review", steps: ["handoff"] },
] as const;

export type Step = (typeof chapters)[number]["steps"][number];
export const sequence = chapters.flatMap<Step>(chapter => chapter.steps);
export const agents = {
  codex: {
    label: "Codex CLI", command: "codex", config: ".codex/config.toml",
    docs: "https://learn.chatgpt.com/docs/codex/cli",
    unix: "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
    windows: "irm https://chatgpt.com/codex/install.ps1 | iex",
    login: "codex login", status: "codex login status",
  },
  "claude-code": {
    label: "Claude Code", command: "claude", config: ".mcp.json",
    docs: "https://code.claude.com/docs/en/quickstart",
    unix: "curl -fsSL https://claude.ai/install.sh | bash",
    windows: "irm https://claude.ai/install.ps1 | iex",
    login: "claude auth login", status: "claude auth status --text",
  },
};
export type Agent = keyof typeof agents;
export type Computer = "unix" | "windows";
export type Progress = {
  key: string; step: Step; agent: Agent; computer: Computer;
  instance?: string; release?: string; resume?: Step;
};
export type Receipt = {
  appKey: string; appInstanceId: string; previewOpen: boolean;
  buildStatus: string | null; deployStatus: string | null;
  deployment: null | { releaseId: string; version: string; commit: string };
};
export const labels = {
  codex: "Codex", "claude-code": "Claude Code", pi: "Pi", hermes: "Hermes",
  opencode: "OpenCode", kilo: "Kilo", cline: "Cline",
};
export type Evidence = { authenticatedAt: string; agent: keyof typeof labels | null; project: Receipt | null };

export const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
export function newKey() {
  return "supply-" + requestId().replaceAll("-", "").slice(0, 12);
}
export const validKey = (s: unknown): s is string =>
  typeof s === "string" && /^supply-[a-f0-9]{12}$/.test(s);

export function fresh(): Progress {
  return {
    key: newKey(),
    step: "choose", agent: "codex",
    computer: /Windows/i.test(navigator.userAgent) ? "windows" : "unix",
  };
}

// This is a bookmark, never proof of a check-in. Restore only safe values:
// the project key is interpolated into commands copied to a real shell.
export function restore(storage: string): Progress {
  try {
    const s: Progress = JSON.parse(localStorage.getItem(storage) || "null");
    if (s && validKey(s.key) &&
      sequence.includes(s.step) && (s.agent === "codex" || s.agent === "claude-code") &&
      (s.computer === "unix" || s.computer === "windows") &&
      (s.resume === undefined || sequence.indexOf(s.resume) > sequence.indexOf(s.step)) &&
      (s.instance === undefined || (typeof s.instance === "string" && uuid.test(s.instance))) &&
      (s.release === undefined || (typeof s.release === "string" && uuid.test(s.release)))) {
      return { key: s.key, agent: s.agent, computer: s.computer, step: s.step, resume: s.resume, instance: s.instance, release: s.release };
    }
  } catch { /* A locked-down browser can still complete the walkthrough in memory. */ }
  return fresh();
}

export function validEvidence(value: unknown, key: string): value is Evidence {
  if (!value || typeof value !== "object") return false;
  const e = value as Evidence;
  if (typeof e.authenticatedAt !== "string" || !Number.isFinite(Date.parse(e.authenticatedAt)) ||
    !(e.agent === null || (typeof e.agent === "string" && Object.hasOwn(labels, e.agent)))) return false;
  const r = e.project;
  if (r === null) return true;
  return !!r && r.appKey === key &&
    typeof r.appInstanceId === "string" && uuid.test(r.appInstanceId) &&
    typeof r.previewOpen === "boolean" &&
    (r.buildStatus === null || typeof r.buildStatus === "string") &&
    (r.deployStatus === null || typeof r.deployStatus === "string") &&
    (r.deployment === null || (typeof r.deployment?.releaseId === "string" &&
      uuid.test(r.deployment.releaseId) && typeof r.deployment.version === "string" &&
      /^\d+\.\d+\.\d+$/.test(r.deployment.version) && typeof r.deployment.commit === "string" &&
      /^[a-f0-9]{40}$/.test(r.deployment.commit)));
}

export function checkedStage(step: Step) {
  if (step === "account") return "auth";
  if (step === "register" || step === "launch" || step === "create") return "project";
  if (step === "code" || step === "preview") return "preview";
  if (step === "build") return "build";
  if (step === "deploy" || step === "verify" || step === "handoff") return "deployment";
}
