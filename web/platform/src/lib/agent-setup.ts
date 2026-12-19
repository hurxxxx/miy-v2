import type { TFunction } from "i18next";

// Both surfaces point to the configured portal. Never derive the setup URL or
// interpolate agent instructions from a query parameter or a project name.
export function agentSetupRequest(t: TFunction<"portal">, origin: string, agent: string, task?: string) {
  const url = new URL("/api/v1/cli/agent-setup", origin).href;
  const intro = t("portal:cliInstall.agentConnection", { url, agent, interpolation: { escapeValue: false } });
  return { url, prompt: [intro, task ?? t("portal:cliInstall.agentPrompt")].join("\n\n") };
}
