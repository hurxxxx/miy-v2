import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { formatDateTime } from "../platform/time/time-utils";
import { request, type AuditEntry as Entry, type AuditPage as Page } from "@miy/sdk";
import { LoadError } from "../components/LoadState";
import { Button, Field, Loading, Panel } from "../ui";

type Filter = { actor: string; action: string; from: string; to: string };

const noFilter: Filter = { actor: "", action: "", from: "", to: "" };
const actionKinds = [
  { value: "", label: "all" },
  { value: "group", label: "group" },
  { value: "grant.", label: "grant" },
  { value: "user.", label: "user" },
  { value: "app.", label: "app" },
  { value: "inspection.", label: "inspection" },
  { value: "signup.", label: "signup" },
  { value: "account_link.", label: "account_link" },
  { value: "dev.", label: "dev" },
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
  "app.admission_set",
  "app.disabled",
  "app.enabled",
  "user.profile.rename",
  "user.sign_in_as",
  "user.password_reset",
  "user.password_reset_uncertain",
  "signup.approved",
  "signup.rejected",
  "account_link.created",
  "account_link.revoked",
  "app.developer_settings",
  "app.deleted",
  "dev.job_cancelled",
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
  const params = new URLSearchParams({ limit: "50" });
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
                {u.name}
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
        <Button type="submit" variant="primary" disabled={busy}>
          {t("audit.search")}
        </Button>
        <Button variant="ghost" disabled={busy} onClick={event => {
          event.currentTarget.form?.reset();
          void load(noFilter, null);
        }}>{t("lists.reset")}</Button>
      </form>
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
                  <td>{e.actorName ?? e.actor ?? t("audit.system")}</td>
                  <td><span title={t("audit.kindHint") + " · " + e.action}>{describeAuditAction(t, e.action)}</span></td>
                  <td>
                    <code>{e.target ?? "—"}</code>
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
