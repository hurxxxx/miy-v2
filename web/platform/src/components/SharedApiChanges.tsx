import { useTranslation } from "react-i18next";
import { Badge, Notice } from "../ui";

type Operation = { method: string; path: string; operation: string; summary: string | null };
const tones = { removed: "danger", changed: "warning", added: "info" } as const;
const kinds = ["removed", "changed", "added"] as const;
/** `releaseImpact.sharedApi` of a deployment preflight (crates/miy/src/shared_catalog.rs `changes`). */
export type SharedApi = Record<(typeof kinds)[number], Operation[]> & { approvals: { apps: number; agent: boolean } };

export const changesSharedApi = (value: SharedApi) => kinds.some(kind => value[kind].length > 0);

/** What a release changes for the apps and personal agents that already use this app's data. */
export function SharedApiChanges({ value }: { value: SharedApi }) {
  const { t } = useTranslation("deployments");
  if (!changesSharedApi(value)) return <p>{t("sharedApi.none")}</p>;
  const { apps, agent } = value.approvals;
  return <div className="shared-api-changes">
    <ul>
      {kinds.flatMap(kind => value[kind].map(({ method, path, summary }) => <li key={kind + method + path}>
        <span><code>{method} {path}</code>{summary && <> {summary}</>}</span>
        <Badge tone={tones[kind]}>{t(`sharedApi.${kind}`)}</Badge>
      </li>))}
    </ul>
    <p>{apps > 0 || agent
      ? t("sharedApi.approved", { count: apps, agent: t(agent ? "sharedApi.agentAllowed" : "sharedApi.agentNotAllowed") })
      : t("sharedApi.unapproved")}</p>
    {value.removed.length > 0 && (apps > 0 || agent) && <Notice tone="warning">{t("sharedApi.removal")}</Notice>}
  </div>;
}
