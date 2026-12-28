import { useEffect, useId, useLayoutEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { isApiError, type Environment } from "@miy/sdk";
import { LoadError } from "../components/LoadState";
import { useAdminAppRead } from "../data/admin-apps";
import { Badge, Button, Field, Loading, Notice } from "../ui";

type Membership = { id: string; name: string; source: "hr" | "local"; active: boolean };
type Entry = {
  appId: string; appInstanceId: string; name: string; environment: Environment;
  canUse: boolean; canManage: boolean; installed: boolean; appDisabled: boolean; owner: boolean; everyone: boolean;
  direct: ("use" | "develop" | "deploy")[];
  groupGrants: { id: string; permission: "use" | "develop" }[];
};
type Access = {
  userId: string; enabled: boolean; admin: boolean; deploymentManager: boolean;
  memberships: Membership[]; entries: Entry[];
};

export function AccountAccess({ userId, primaryGroupId }: { userId: string; primaryGroupId?: string | null }) {
  const { t } = useTranslation("console");
  const [open, setOpen] = useState(false);
  const content = useId();
  return <div className="account-access">
    <Button size="sm" variant="secondary" aria-expanded={open} aria-controls={content}
      onClick={() => setOpen(!open)}>{t("paths.title")}</Button>
    <div id={content}>{open && <AccessSources key={primaryGroupId} userId={userId} />}</div>
  </div>;
}

type Target = { userId: string } & (
  | { app: string; environment: Environment; revoked: Entry["direct"][number]; reactivation?: never }
  | { app?: undefined; environment?: undefined; revoked?: undefined;
      reactivation?: { admin: boolean; setReady: (ready: boolean) => void } }
);

export function AccessSources({ userId, app, environment, revoked, reactivation }: Target) {
  const { t } = useTranslation("console");
  const [query, setQuery] = useState("");
  const scope = app && environment ? "?" + new URLSearchParams({ appId: app, environment }) : "";
  const { data, error, refresh } = useAdminAppRead<Access>(
    "/api/v1/users/" + encodeURIComponent(userId) + "/app-access" + scope, 15000);
  useEffect(() => {
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [refresh]);
  const invalid = data && (data.userId !== userId || !Array.isArray(data.entries) || !Array.isArray(data.memberships)
    || (reactivation && (data.enabled !== false || data.admin !== reactivation.admin))
    || (app && (data.entries.length !== 1 || data.entries[0]?.appId !== app || data.entries[0]?.environment !== environment))
    || data.entries.some(e => typeof e?.canUse !== "boolean" || typeof e.canManage !== "boolean"
      || typeof e.installed !== "boolean" || !Array.isArray(e.direct) || !Array.isArray(e.groupGrants)));
  const ready = !!data && !error && !invalid;
  const setReady = reactivation?.setReady;
  useLayoutEffect(() => { setReady?.(ready); }, [ready, setReady]);
  // Never keep personal data in view after a forbidden or unsuccessful refresh.
  if (isApiError(error) && error.status === 403)
    return <Notice role="alert" tone="warning">{t("paths.denied")}</Notice>;
  if (error || invalid)
    return <LoadError message={t("paths.failed")} onRetry={refresh} />;
  if (!data) return <div className="access-sources">
    {app && <span className="sr-only" role="status" />}<Loading />
  </div>;
  const memberships = new Map(data.memberships.map(m => [m.id, m]));
  const groupLabel = (g: Membership) => [
    t(g.source === "hr" ? "paths.organization" : "paths.group", { name: g.name }),
    !g.active && t("groups.inactive"),
  ].filter(Boolean).join(" · ");
  const entries = data.entries;
  const search = !app && entries.length > 6;
  const shown = entries.filter(entry => !search ||
    [entry.name, entry.appId].some(s => s.toLowerCase().includes(query.trim().toLowerCase())));
  return <div className="access-sources">
    {app && <span className="sr-only" role="status">
      {t(entries[0].canUse ? "paths.allowed" : "paths.blocked")}.{" "}
      {t(entries[0].canManage ? "paths.manage" : "paths.noManage", {
        permission: t(environment === "prod" ? "access.permissions.deploy" : "access.permissions.develop"),
      })}
    </span>}
    <div className="access-sources-heading">
      <strong>{t(reactivation ? "paths.retained" : app ? "paths.after" : "paths.current")}</strong>
      <Button size="sm" variant="ghost" onClick={refresh}>{t("paths.refresh")}</Button>
    </div>
    {!data.enabled && <Badge tone="danger">{t("users.disabledBadge")}</Badge>}
    {!app && <p>{data.memberships.map(groupLabel).join(", ") || t("paths.noGroups")}</p>}
    {!reactivation && <p className="access-sources-note">{t("paths.scope")}</p>}
    {search && <Field label={t("paths.search")}>
      <input type="search" value={query} onChange={e => setQuery(e.target.value)} />
    </Field>}
    {shown.length === 0 && <p role="status">{t("paths.empty")}</p>}
    <ul className="access-sources-list">
      {shown.map(entry => {
        const sources = [
          data.admin && t("paths.admin"),
          data.deploymentManager && t("paths.manager"),
          entry.owner && t("paths.owner"),
          entry.everyone && t("paths.everyone"),
          ...entry.direct.map(permission => t("paths.direct", { permission: t(`access.permissions.${permission}`) })),
          ...entry.groupGrants.map(grant => {
            const group = memberships.get(grant.id);
            return (group ? groupLabel(group) : grant.id) + " · " + t(`access.permissions.${grant.permission}`);
          }),
        ].filter(Boolean);
        return <li key={entry.appInstanceId + entry.environment}>
          <div className="access-sources-heading">
            <strong>{entry.name} · {t(`environments.${entry.environment}`)}</strong>
          </div>
          {!reactivation && <div className="access-sources-heading">
            <Badge tone={entry.canUse ? (revoked === "use" ? "warning" : "success") : "neutral"}>
              {t(entry.canUse ? (revoked === "use" ? "paths.remains" : "paths.allowed") : "paths.blocked")}
            </Badge>
            <Badge tone={entry.canManage ? (revoked && revoked !== "use" ? "warning" : "success") : "neutral"}>
              {t(entry.canManage ? "paths.manage" : "paths.noManage", {
                permission: t(entry.environment === "prod" ? "access.permissions.deploy" : "access.permissions.develop"),
              })}
            </Badge>
          </div>}
          {!entry.installed && <Badge tone="neutral">{t("paths.uninstalled")}</Badge>}
          {entry.appDisabled && <Badge tone="warning">{t("access.stopped")}</Badge>}
          {sources.length > 0 && <p>{sources.join(" / ")}</p>}
          <code>{entry.appId}</code>
        </li>;
      })}
    </ul>
  </div>;
}
