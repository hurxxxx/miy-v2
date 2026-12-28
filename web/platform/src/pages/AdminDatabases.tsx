import { useRef, useState } from "react";
import { ChevronRight, Database as DatabaseIcon, RefreshCw, Trash2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { ListSearch, matchesQuery, useConsolePage } from "../components/ConsoleList";
import { LoadError } from "../components/LoadState";
import { useAdminAppRead } from "../data/admin-apps";
import { formatDateTime } from "../platform/time/time-utils";
import { Badge, Button, Loading, Notice, Panel, type Tone } from "../ui";
import { DatabaseReview, type Job, type Operation, type Resource } from "./DatabaseReview";
import "../styles/admin-databases.css";

type Database = {
  id: string; appId?: string; appKey?: string; environment?: string; status: string; verifiedAt?: string;
  runtimeStatus?: string; archiveSha256?: string;
};
type App = { id: string; key: string; name?: string; owner: string };
type Inventory = { unclassifiedPhysicalOids: number[]; databases: Database[]; apps: App[]; jobs: Job[] };
type View = "inventory" | "appRegistrations" | "jobs";

const tone = (state: string): Tone => {
  if (["installed", "ready", "succeeded"].includes(state)) return "success";
  if (["missing", "mismatch", "failed", "failed_credentials"].includes(state)) return "danger";
  if (["archived", "retained", "purged"].includes(state)) return "neutral";
  return "info";
};
const time = (value?: string) => value ? formatDateTime(value, { dateStyle: "medium", timeStyle: "short" }) : "—";

export function AdminDatabases({ csrf }: { csrf: string }) {
  const { t } = useTranslation("console");
  const { data, error, refresh } = useAdminAppRead<Inventory>("/api/v1/admin/databases", 5000);
  const [view, setView] = useState<View>("inventory");
  const [submitted, setSubmitted] = useState("");
  const count = { inventory: data?.databases.length, appRegistrations: data?.apps.length, jobs: data?.jobs.length };
  return <>
    {error && <LoadError message={t("databases.refreshFailed")} onRetry={refresh} />}
    {!data && !error && <Loading />}
    {data && <>
      {submitted && <Notice role="status" tone="info" actions={<Button size="sm" onClick={() => setView("jobs")}>
        {t("databases.viewJobs")}
      </Button>}>{t("databases.submitted", { id: submitted })}</Notice>}
      {data.unclassifiedPhysicalOids.length > 0 && <Notice role="alert" tone="warning">
        {t("databases.unclassified", { ids: data.unclassifiedPhysicalOids.join(", ") })}
      </Notice>}
      <nav className="admin-views" aria-label={t("databases.sections")}>
        {(["inventory", "appRegistrations", "jobs"] as const).map(id => (
          <button type="button" key={id} aria-pressed={id === view} data-selected={id === view} onClick={() => setView(id)}>
            {t(`databases.${id}`)}<Badge>{count[id]}</Badge>
          </button>
        ))}
      </nav>
      <InventoryView key={view} view={view} data={data} stale={!!error} csrf={csrf}
        onRefresh={refresh} onSubmitted={id => { setSubmitted(id); void refresh(); }} />
    </>}
  </>;
}

function InventoryView({ view, data, stale, csrf, onRefresh, onSubmitted }: {
  view: View; data: Inventory; stale: boolean; csrf: string; onRefresh: () => void; onSubmitted: (id: string) => void;
}) {
  const { t } = useTranslation("console");
  const [q, setQ] = useState("");
  const [environment, setEnvironment] = useState("");
  const [status, setStatus] = useState("");
  const [selectedId, select] = useState("");
  const [review, setReview] = useState<{ resource: Resource; action: Operation }>();
  const lastRow = useRef<HTMLButtonElement>(null);
  const reviewButton = useRef<HTMLButtonElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const label = (code: string) => t(`databases.values.${code}`, { defaultValue: code });
  const dbView = view === "inventory";
  const jobs = view === "jobs";
  const appById = new Map(data.apps.map(app => [app.id, app]));
  const matches = matchesQuery(q);
  const rows: Resource[] = dbView ? data.databases.map(db => {
    const app = db.appId ? appById.get(db.appId) : undefined;
    return { ...db, kind: "database", owner: app?.owner, name: app?.name || db.appKey || t("databases.noOwner") };
  }) : view === "appRegistrations" ? data.apps.map(app => ({
    kind: "app", id: app.id, appId: app.id, appKey: app.key, owner: app.owner, name: app.name || app.key,
  })) : data.jobs.map(job => ({
    kind: "job", id: job.id, name: label(job.operation), status: job.state, job,
  }));
  const states = Array.from(new Set(rows.flatMap(row => row.status ? [row.status] : [])));
  if (status && !states.includes(status)) states.push(status);
  const visible = rows.filter(row =>
    (!environment || row.environment === environment) && (!status || row.status === status) &&
    matches(row.id, row.name, row.appId, row.appKey, row.owner, row.job?.target, row.job?.operation),
  );
  const page = useConsolePage(visible, JSON.stringify([q, environment, status]), { onPage: () => select("") });
  const selected = page.rows.find(row => row.id === selectedId);
  const env = (value?: string) => value === "prod" || value === "dev"
    ? <span className={"console-scope is-" + value}>{t(`environments.${value}`)}</span>
    : <Badge>{value || t("databases.unknown")}</Badge>;
  const filters = !!(q || environment || status);
  function close() {
    if (lastRow.current?.isConnected) lastRow.current.focus();
    select("");
  }
  function preview(action: Operation, trigger: HTMLButtonElement) {
    if (!selected || stale) return;
    reviewButton.current = trigger;
    setReview({ resource: selected, action });
  }
  function closeReview() {
    setReview(undefined);
    requestAnimationFrame(() => {
      const trigger = reviewButton.current;
      if (trigger?.isConnected && !trigger.disabled) trigger.focus();
      else closeButton.current?.focus();
    });
  }
  const deletion = selected?.kind === "app" ? "delete_app" : "purge";
  return <div className="db-view" data-inspecting={!!selected}>
    <Panel title={t(`databases.${view}`)} actions={<Button size="sm" onClick={onRefresh}><RefreshCw size={14} aria-hidden />{t("overview.reload")}</Button>}>
      <div className="console-filters">
        <ListSearch label={t(jobs ? "databases.jobSearch" : "databases.search")} value={q} onChange={value => { select(""); setQ(value); }} />
        {dbView && <select aria-label={t("admin.environment")} value={environment} onChange={event => { select(""); setEnvironment(event.target.value); }}>
          <option value="">{t("apps.allEnvironments")}</option>
          {(["dev", "prod"] as const).map(value => <option key={value} value={value}>{t(`environments.${value}`)}</option>)}
        </select>}
        {(dbView || jobs) && <select aria-label={t("databases.state")} value={status} onChange={event => { select(""); setStatus(event.target.value); }}>
          <option value="">{t("databases.allStates")}</option>
          {states.map(value => <option key={value} value={value}>{label(value)}</option>)}
        </select>}
        {filters && <Button size="sm" variant="ghost" onClick={() => { select(""); setEnvironment(""); setStatus(""); setQ(""); }}>
          {t("lists.reset")}
        </Button>}
      </div>
      <div className="console-result-count" data-page-start tabIndex={-1} aria-live="polite">
        {t("lists.results", { shown: visible.length, total: rows.length })}{jobs && " · " + t("databases.jobsRecent")}
      </div>
      {visible.length ? <div className="access-table-scroll">
        <table className="access-table db-table" aria-label={t(`databases.${view}`)}>
          <thead><tr>
            <th scope="col">{t(jobs ? "users.actions" : dbView ? "databases.database" : "apps.name")}</th>
            {dbView && <th scope="col">{t("admin.environment")}</th>}
            <th scope="col">{t(dbView || jobs ? "databases.state" : "databases.owner")}</th>
            {(dbView || jobs) && <th className="db-date" scope="col">{t(jobs ? "databases.updated" : "databases.verified")}</th>}
            <th scope="col">{t("databases.open")}</th>
          </tr></thead>
          <tbody>{page.rows.map(row => <tr key={row.id} aria-current={selected === row || undefined}>
            <td><strong>{row.name}</strong><code>{row.appKey && row.appKey !== row.name ? row.appKey + " · " : ""}{row.id.slice(0, 8)}</code></td>
            {dbView && <td>{env(row.environment)}</td>}
            <td>{row.status ? <Badge tone={tone(row.status)}>{label(row.status)}</Badge> : row.owner}</td>
            {(dbView || jobs) && <td className="db-date">{time(row.job?.updatedAt ?? row.verifiedAt)}</td>}
            <td><button type="button" className="ui-button ui-button-ghost ui-button-sm db-open"
              aria-label={t("databases.details", { name: row.name + " · " + row.id.slice(0, 8) })}
              aria-expanded={selected === row} aria-controls={selected === row ? "db-inspector" : undefined}
              onClick={event => {
                lastRow.current = event.currentTarget;
                if (selected === row) return close();
                select(row.id);
                requestAnimationFrame(() => closeButton.current?.focus());
              }}>
              {t("databases.open")}<ChevronRight size={14} aria-hidden />
            </button></td>
          </tr>)}</tbody>
        </table>
      </div> : <p className="ui-empty-inline">{t(filters ? "databases.noMatch" : "databases.empty")}</p>}
      {page.pager}
    </Panel>
    {selected && <aside id="db-inspector" aria-label={t("databases.detailsHeading")}
      onKeyDown={e => { if (e.key === "Escape" && !review) { e.stopPropagation(); close(); } }}>
      <Panel title={t("databases.detailsHeading")} actions={<button className="db-close" type="button" ref={closeButton} aria-label={t("databases.close")} onClick={close}><X size={17} aria-hidden /></button>}>
        <div className="db-title"><DatabaseIcon size={17} aria-hidden /><strong>{selected.name}</strong>
          {dbView && env(selected.environment)}
        </div>
        <dl>
          <dt>{t(dbView ? "databases.databaseId" : jobs ? "databases.jobs" : "databases.appId")}</dt><dd><code>{selected.id}</code></dd>
          {selected.appKey && <><dt>{t("apps.name")}</dt><dd>{selected.appKey}</dd></>}
          {selected.owner && <><dt>{t("databases.owner")}</dt><dd>{selected.owner}</dd></>}
          {dbView && selected.appId && <><dt>{t("databases.appId")}</dt><dd><code>{selected.appId}</code></dd></>}
          {selected.status && <><dt>{t("databases.state")}</dt><dd>{label(selected.status)}</dd></>}
          {dbView && <><dt>{t("databases.verified")}</dt><dd>{time(selected.verifiedAt)}</dd></>}
          {selected.job && <>
            <dt>{t("databases.target")}</dt><dd><code>{selected.job.target}</code></dd>
            <dt>{t("databases.updated")}</dt><dd>{time(selected.job.updatedAt)}</dd>
            {selected.job.previousAppInstanceId && <><dt>{t("databases.previous")}</dt><dd><code>{selected.job.previousAppInstanceId}</code></dd></>}
          </>}
        </dl>
        {selected.job?.error && <Notice tone="danger">{label(selected.job.error)}</Notice>}
        {!jobs && <>
          {dbView && <p>{t("databases.onlineBackup")}</p>}
          <p>{t("databases.reviewHint")}</p>
          {dbView && <div className="db-actions">{(["archive", "verify", "restore"] as const).map(op =>
            <Button size="sm" key={op} disabled={stale} onClick={event => preview(op, event.currentTarget)}>{label(op)}</Button>)}</div>}
          <details key={selected.id} className="db-danger">
            <summary><Trash2 size={15} aria-hidden />{t("databases.destructive")}</summary>
            <p>{t(`databases.effect.${deletion}`)}</p>
            <Button size="sm" disabled={stale} onClick={event => preview(deletion, event.currentTarget)}>{label(deletion)}</Button>
          </details>
        </>}
      </Panel>
    </aside>}
    {review && <DatabaseReview {...review} csrf={csrf} stale={
      stale || selected?.id !== review.resource.id || selected.appKey !== review.resource.appKey ||
      selected.appId !== review.resource.appId || selected.environment !== review.resource.environment ||
      selected.owner !== review.resource.owner || selected.status !== review.resource.status ||
      selected.runtimeStatus !== review.resource.runtimeStatus || selected.archiveSha256 !== review.resource.archiveSha256
    }
      close={closeReview} onSubmitted={id => { closeReview(); onSubmitted(id); }} />}
  </div>;
}
