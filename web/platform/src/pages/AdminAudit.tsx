import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { formatDateTime } from "../platform/time/time-utils";
import { request, type AuditEntry as Entry, type AuditPage as Page } from "@miy/sdk";
import { LoadError } from "../components/LoadState";
import { permissionLabels } from "../components/PermissionApproval";
import { Button, Field, Loading, Panel } from "../ui";

type Filter = { actor: string; action: string; from: string; to: string; includeRequests: boolean };

const noFilter: Filter = { actor: "", action: "", from: "", to: "", includeRequests: false };
const actionKinds = [
  { value: "", label: "all" },
  { value: "group", label: "group" },
  { value: "grant.", label: "grant" },
  { value: "permission.", label: "permission" },
  { value: "user.", label: "user" },
  { value: "app.", label: "app" },
  { value: "inspection.", label: "inspection" },
  { value: "signup.", label: "signup" },
  { value: "account_link.", label: "account_link" },
  { value: "dev.", label: "dev" },
  { value: "runtime.", label: "runtime" },
  { value: "runtime_health.", label: "health" },
  { value: "promotion.", label: "promotion" },
  { value: "database.", label: "database" },
  { value: "file.", label: "file" },
  { value: "launcher.", label: "launcher" },
  { value: "steward.", label: "steward" },
  { value: "support.", label: "support" },
  { value: "delegation.", label: "delegation" },
  { value: "app_call.", label: "app_call" },
];
// Action IDs as translation keys: the dots of an ID become underscores.
const KNOWN_ACTIONS = new Set([
  "group.created",
  "group.renamed",
  "group.deactivated",
  "group.activated",
  "group.parent_set",
  "group.member_added",
  "group.member_removed",
  "user.primary_group_set",
  "promotion.submitted",
  "promotion.withdrawn",
  "promotion.rejected",
  "promotion.approved",
  "user.disabled",
  "user.enabled",
  "user.registered",
  "user.renamed",
  "user.admin.enabled",
  "user.admin.disabled",
  "user.developer.enabled",
  "user.developer.disabled",
  "group_grant.enabled",
  "group_grant.disabled",
  "grant.enabled",
  "grant.disabled",
  "grant.enable_denied",
  "grant.disable_denied",
  "permission.approved",
  "permission.declined",
  "permission.revoked",
  "app.admission_set",
  "app.disabled",
  "app.enabled",
  "user.profile.rename",
  "user.sign_in_as",
  "user.revoke_all",
  "runtime_health.healthy",
  "runtime_health.degraded",
  "runtime_health.unhealthy",
  "runtime_health.unknown",
  "runtime_health.not_applicable",
  "user.password_reset",
  "user.password_reset_uncertain",
  "signup.approved",
  "signup.rejected",
  "account_link.created",
  "account_link.revoked",
  "app.developer_settings",
  "app.deleted",
  "dev.job_cancelled",
  "runtime.deploy.requested", "runtime.deploy.succeeded", "runtime.deploy.failed", "runtime.deploy.cancelled",
  "runtime.promote.requested", "runtime.promote.succeeded", "runtime.promote.failed",
  "runtime.start.requested", "runtime.start.succeeded", "runtime.start.failed",
  "runtime.stop.requested", "runtime.stop.succeeded", "runtime.stop.failed",
  "runtime.restart.requested", "runtime.restart.succeeded", "runtime.restart.failed",
  "runtime.remove.requested", "runtime.remove.succeeded", "runtime.remove.failed",
  "database.archive.requested",
  "database.verify.requested",
  "database.restore.requested",
  "database.purge.requested",
  "database.delete_app.requested",
  "support.report.updated",
  "inspection.open",
  "inspection.rows",
  "inspection.record",
  "inspection.field",
  "inspection.files",
  "inspection.download",
  "launcher.category_created",
  "launcher.category_deleted",
  "launcher.category_updated",
  "launcher.layout_set",
  "steward.nominated",
  "steward.applied",
  "steward.recovery_requested",
  "steward.blocked",
  "steward.issued",
  "file.attached",
  "file.cancel_requested",
  "file.cancelled",
  "file.detach_requested",
  "file.detached",
  "file.quota_set",
  "file.ready",
  "file.reserved",
  "file.expired",
  "delegation.created",
  "delegation.revoked",
  "app_call.rejected",
]);

export function describeAuditAction(t: TFunction<"console">, action: string) {
  const request = action.match(/^([A-Z]+):(\d{3})$/);
  if (request) return t("audit.request", { method: request[1], status: request[2] });
  return KNOWN_ACTIONS.has(action) ? t(`audit.actions.${action.replaceAll(".", "_")}`) : action;
}

function query(filter: Filter, cursor: number | null) {
  const params = new URLSearchParams({ limit: "50", includeRequests: String(filter.includeRequests) });
  if (filter.actor) params.set("actor", filter.actor);
  if (filter.action) params.set("action", filter.action);
  // Dates are local calendar days; the end day is included.
  if (filter.from) params.set("from", new Date(`${filter.from}T00:00:00`).toISOString());
  if (filter.to) {
    const end = new Date(`${filter.to}T00:00:00`);
    end.setDate(end.getDate() + 1);
    params.set("to", end.toISOString());
  }
  if (cursor !== null) params.set("cursor", String(cursor));
  return `/api/v1/audit?${params}`;
}

function personLabel(action: string, target: Entry["target"]) {
  if (action === "signup.approved" || action === "signup.rejected") return "audit.signupName";
  if (action === "account_link.created" || action === "account_link.revoked") {
    if (target?.startsWith("invitation:")) return "audit.invitee";
    if (target?.startsWith("password_reset:")) return "audit.resetAccount";
  }
  return "audit.person";
}

function AuditTarget({ entry }: { entry: Entry }) {
  const { t } = useTranslation("console");
  const { target, targetUserName, targetAppName, targetGroupName, previousGroupName, action } = entry;
  const grant = /^(?:(?:user|group):[^:]+:app:[^:]+|user:[^:]+:app-unverified|app:[^:]+:user-unverified):(dev|prod):(use|develop|deploy)(?::|$)/.exec(target ?? "");
  const permission = action.startsWith("permission.")
    ? /:permission:((?:platform|frame|app):.+)$/.exec(target ?? "")?.[1] : undefined;
  const unchangedGrant = (action === "grant.enabled" || action === "grant.disabled")
    && /:from:(true|false):to:\1$/.test(target ?? "");
  const grantDenial = (action === "grant.enable_denied" || action === "grant.disable_denied")
    ? /:reason:(console_sign_in|cli_sign_in|cli_upgrade|deploy_requires_prod|forbidden)$/.exec(target ?? "")?.[1] : undefined;
  const transfer = action === "user.primary_group_set" && /^user:[^:]+:from:([^:]+):to:([^:]+)$/.exec(target ?? "");
  const rename = action === "user.renamed" || action === "user.profile.rename";
  const current = action === "user.profile.rename"
    ? target && entry.actor === target && entry.actorName
    : targetUserName;
  const labels = [
    current && t(rename ? "audit.presentName" : personLabel(action, target), { name: current }),
    rename && t("audit.renameScope"),
    transfer
      ? t("audit.transfer", {
        from: transfer[1] === "none" ? t("audit.noGroup") : previousGroupName ?? t("audit.unknownGroup"),
        to: transfer[2] === "none" ? t("audit.noGroup") : targetGroupName ?? t("audit.unknownGroup"),
      })
      : targetGroupName && t("audit.group", { name: targetGroupName }),
    targetAppName && t("audit.app", { name: action.startsWith("runtime_health.") && entry.targetAppId
      ? `${targetAppName} (${entry.targetAppId})` : targetAppName }),
    entry.targetEnvironment && t(`audit.${entry.targetEnvironment}`),
    entry.targetVersion && t("audit.version", { version: entry.previousVersion
      ? `${entry.previousVersion} → ${entry.targetVersion}` : entry.targetVersion }),
    entry.versionDowngrade === true && t("audit.downgrade"),
    permission && (Object.hasOwn(permissionLabels, permission)
      ? t("permissionApproval.labels." + permissionLabels[permission]) : permission),
    grant && [t("audit." + grant[1]), t("audit." + grant[2])].join(" "),
    grantDenial && target?.includes(":app-unverified:") && t("audit.unverifiedApp"),
    grantDenial && target?.includes(":user-unverified:") && t("audit.unverifiedPerson"),
    grantDenial && t("audit.grantDenial." + grantDenial),
    unchangedGrant && t("audit.grantUnchanged"),
  ].filter(Boolean);
  return <>
    {labels.length > 0 && <div className="audit-target">{labels.join(" · ")}</div>}
    <code>{target ?? "—"}</code>
  </>;
}

export function AuditLog({ report }: { report: (message: string) => void }) {
  const { t } = useTranslation("console");
  const [users, setUsers] = useState<{ id: string; name: string }[] | null | false>(null);
  const [directoryAttempt, retryDirectory] = useState(0);
  const [result, setResult] = useState<(Page & { filter: Filter }) | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [invalidRange, setInvalidRange] = useState(false);
  const sequence = useRef(0);
  useEffect(() => {
    const controller = new AbortController();
    setUsers(null);
    void request<{ id: string; name: string }[]>("/api/v1/users", undefined, { signal: controller.signal })
      .then(setUsers, () => {
        if (!controller.signal.aborted) setUsers(false);
      });
    return () => controller.abort();
  }, [directoryAttempt]);
  const load = useCallback(
    async (current: Filter, cursor: number | null) => {
      const requestId = ++sequence.current;
      setBusy(true);
      setFailed(false);
      setInvalidRange(false);
      report("");
      if (cursor === null) setResult(null);
      try {
        const page = await request<Page>(query(current, cursor));
        if (requestId !== sequence.current) return;
        setResult((previous) => ({
          ...page,
          filter: current,
          entries: cursor === null ? page.entries : [...(previous?.entries ?? []), ...page.entries],
        }));
      } catch (error) {
        if (requestId !== sequence.current) return;
        setFailed(true);
        report(t("audit.loadFailedWith", { error: String(error) }));
      } finally {
        if (requestId === sequence.current) setBusy(false);
      }
    },
    [report, t],
  );
  useEffect(() => {
    void load(noFilter, null);
    return () => {
      sequence.current++;
    };
  }, [load]);
  function apply(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const current = {
      actor: String(form.get("actor") ?? ""),
      action: String(form.get("action") ?? ""),
      from: String(form.get("from") ?? ""),
      to: String(form.get("to") ?? ""),
      includeRequests: form.has("includeRequests"),
    };
    if (current.from && current.to && current.from > current.to) {
      setInvalidRange(true);
      return;
    }
    void load(current, null);
  }
  const entries = result?.entries ?? null;
  return (
    <Panel title={t("audit.title")}>
      {users === false && <LoadError message={t("audit.actorLoadFailed")} onRetry={() => retryDirectory((attempt) => attempt + 1)} />}
      <form className="access-toolbar" onSubmit={apply} aria-label={t("audit.conditions")}>
        <Field label={t("audit.actor")}>
          <select name="actor" defaultValue="">
            <option value="">{t("audit.kinds.all")}</option>
            {(users || []).map((u) => (
              <option key={u.id} value={u.id}>
                {u.name} · {u.id}
              </option>
            ))}
          </select>
        </Field>
        <Field label={t("audit.action")}>
          <select name="action" defaultValue="">
            {actionKinds.map((k) => (
              <option key={k.value} value={k.value}>
                {t(`audit.kinds.${k.label}`)}
              </option>
            ))}
          </select>
        </Field>
        <Field label={t("audit.from")}>
          <input type="date" name="from" />
        </Field>
        <Field label={t("audit.to")}>
          <input type="date" name="to" />
        </Field>
        <label className="audit-include">
          <input type="checkbox" name="includeRequests" />
          {t("audit.includeRequests")}
        </label>
        <Button type="submit" variant="primary" disabled={busy}>
          {t("audit.search")}
        </Button>
        <Button variant="ghost" disabled={busy} onClick={event => {
          event.currentTarget.form?.reset();
          void load(noFilter, null);
        }}>{t("lists.reset")}</Button>
      </form>
      <p className="audit-names-hint">{t("audit.currentNames")}</p>
      {invalidRange && <p role="alert" className="audit-range-error">{t("audit.datesInvalid")}</p>}
      {entries === null ? (
        failed ? (
          <p className="ui-empty-inline">{t("audit.loadFailed")}</p>
        ) : (
          <Loading />
        )
      ) : entries.length === 0 ? (
        <p className="ui-empty-inline">{t("audit.empty")}</p>
      ) : (
        <div className="access-table-scroll" role="region" aria-label={t("audit.list")} tabIndex={0}>
          <table className="access-table audit-table" aria-label={t("audit.list")}>
            <thead>
              <tr>
                <th scope="col">{t("audit.at")}</th>
                <th scope="col">{t("audit.actor")}</th>
                <th scope="col">{t("audit.action")}</th>
                <th scope="col">{t("audit.target")}</th>
              </tr>
            </thead>
            <tbody>
              {entries.map((e) => (
                <tr key={e.id}>
                  <td>{formatDateTime(e.at, { dateStyle: "medium", timeStyle: "medium" })}</td>
                  <td>{e.actorName ?? e.actor ?? t("audit.system")}
                    {e.actorName && e.actor && e.actor !== e.actorName && <code className="audit-actor-id">{e.actor}</code>}
                  </td>
                  <td><span title={t("audit.kindHint") + " · " + e.action}>{describeAuditAction(t, e.action)}</span></td>
                  <td>
                    <AuditTarget entry={e} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {result && result.nextCursor !== null && (
        <div className="grant-form-actions">
          <Button onClick={() => void load(result.filter, result.nextCursor)} disabled={busy}>
            {t("audit.more")}
          </Button>
        </div>
      )}
    </Panel>
  );
}
