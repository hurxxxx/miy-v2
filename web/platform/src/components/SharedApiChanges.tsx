import { useTranslation } from "react-i18next";
import { Badge, Notice } from "../ui";

type Operation = { method: string; path: string; operation: string; summary: string | null };
const tones = { removed: "danger", changed: "warning", added: "info" } as const;
const kinds = ["removed", "changed", "added"] as const;
/** `releaseImpact.sharedApi` of a deployment preflight (crates/miy/src/shared_catalog.rs `changes`). */
export type SharedApi = Record<(typeof kinds)[number], Operation[]> & {
  approvals: { apps: number; readApps: number; writeApps: number; agent: boolean; agentWrite: boolean };
  removalMayAffectCallers: boolean;
};

export const changesSharedApi = (value: SharedApi) => kinds.some(kind => value[kind].length > 0);

/** What a release changes for the apps and personal agents that already use this app's data. */
export function SharedApiChanges({ value }: { value: SharedApi }) {
  const { t } = useTranslation("deployments");
  const { apps, readApps, writeApps, agent, agentWrite } = value.approvals;
  return <div className="shared-api-changes">
    {changesSharedApi(value) ? <ul>
      {kinds.flatMap(kind => value[kind].map(({ method, path, summary }) => <li key={kind + method + path}>
        <span><code>{method} {path}</code>{typeof summary === "string" && <> {summary}</>}</span>
        <Badge tone={tones[kind]}>{t(`sharedApi.${kind}`)}</Badge>
      </li>))}
    </ul> : <p>{t("sharedApi.none")}</p>}
    <p>{apps > 0 || agent
      ? t("sharedApi.approved", {
          count: apps, readApps, writeApps,
          agent: t(agentWrite ? "sharedApi.agentBoth" : agent ? "sharedApi.agentRead" : "sharedApi.agentNotAllowed"),
        })
      : t("sharedApi.unapproved")}</p>
    {value.removalMayAffectCallers && <Notice tone="warning">{t("sharedApi.removal")}</Notice>}
  </div>;
}
