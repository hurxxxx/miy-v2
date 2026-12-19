import type { TFunction } from "i18next";
import { agentSetupRequest } from "../../lib/agent-setup";
import { environmentPath, surfaceUrl } from "../../lib/paths";
import { newKey, uuid, validKey, type Agent, type Receipt } from "./model";
import type { Check } from "./useCheck";

export const stops = ["register", "create", "preview", "deploy", "handoff"] as const;
export type Stop = (typeof stops)[number];
export type Bookmark = {
  key: string; agent: Agent; step: Stop; label: boolean;
  instance?: string; release?: string;
};

export function start(agent: Agent = "codex", label = true): Bookmark {
  return { key: newKey(), agent, label, step: "register" };
}

export function restorePrompt(storage: string): Bookmark {
  try {
    const b: Bookmark = JSON.parse(localStorage.getItem(storage) || "null");
    if (b && validKey(b.key) && (b.agent === "codex" || b.agent === "claude-code") && stops.includes(b.step)
      && (b.step === "register" ? b.instance === undefined : typeof b.instance === "string" && uuid.test(b.instance))
      && (b.step === "handoff" ? typeof b.release === "string" && uuid.test(b.release) : b.release === undefined)) {
      return { key: b.key, step: b.step, agent: b.agent, label: b.label === true, instance: b.instance, release: b.release };
    }
  } catch { /* This browser can still run the exercise in memory. */ }
  return start();
}

export function developmentLink(origin: string, project?: Receipt) {
  if (!project?.deployment) return;
  return surfaceUrl(origin, environmentPath("dev", { appId: project.appKey, appInstanceId: project.appInstanceId }));
}

// A reader can inspect every lesson. Only server evidence for the current
// account may populate a prompt with an instance or a deployment.
export function promptText(t: TFunction<"portal">, stop: Stop, b: Bookmark, origin: string,
  agent: string, project?: Receipt, url?: string) {
  const pending = t("portal:materials.prompts.pendingValue");
  const args = {
    key: b.key, agent, name: t("portal:materials.tutorial.app"), instance: project?.appInstanceId ?? pending,
    release: project?.deployment?.releaseId ?? pending, commit: project?.deployment?.commit ?? pending,
    version: project?.deployment?.version ?? pending, url: url ?? pending,
    interpolation: { escapeValue: false },
  };
  if (stop === "register") {
    const task = t("portal:materials.prompts.text.register", { ...args,
      label: b.label ? t("portal:materials.prompts.withName", { agent }) : t("portal:materials.prompts.noName") });
    return agentSetupRequest(t, origin, agent, task).prompt;
  }
  const target = t("portal:materials.prompts.target", args);
  return target + "\n\n" + t(`materials.prompts.text.${stop}`, args);
}

export function promptState(b: Bookmark, check: Check) {
  const { status, ready, receipt, evidence } = check;
  if (b.step === "handoff" && receipt?.deployment && receipt.deployment.releaseId !== b.release) return "changed";
  if (status === "reading" || status === "failed" || status === "instanceMismatch") return status;
  if (b.step === "register" && !ready) return evidence ? "waitingForApp" : "waitingForLogin";
  if (!evidence) return "signedOut";
  if (!receipt) return "unregistered";
  if (ready) return "ready";
  if (b.step === "preview") return "waitingForPreview";
  if (b.step === "handoff") return "unavailable";
  if (["receiving", "queued", "running"].includes(receipt.buildStatus ?? "")) return "building";
  if (["queued", "running"].includes(receipt.deployStatus ?? "")) return "deploying";
  if (receipt.buildStatus === "failed") return "buildFailed";
  if (receipt.deployStatus === "failed") return "deployFailed";
  if (receipt.buildStatus === "succeeded") return "built";
  return "waitingForDeploy";
}
