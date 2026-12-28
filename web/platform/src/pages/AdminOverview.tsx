import { Activity, ArrowRight, CheckCircle2, ChevronRight, CircleAlert, Database, PackagePlus, RefreshCw, Rocket, ShieldCheck, UserRound } from "lucide-react";
import { useState } from "react";
import { Link } from "@tanstack/react-router";
import { type AdminOverviewResponse, type AuditPage } from "@miy/sdk";
import { useTranslation } from "react-i18next";
import { LoadError } from "../components/LoadState";
import { useAdminAppRead } from "../data/admin-apps";
import { formatDateTime } from "../platform/time/time-utils";
import { Badge, Button, Loading, Panel } from "../ui";
import { describeAuditAction } from "./AdminAudit";

function useOverviewPages() {
  const [pages, setPages] = useState<string[]>([]);
  return {
    cursor: pages.at(-1),
    previous: pages.length > 0 ? () => setPages((current) => current.slice(0, -1)) : undefined,
    next: (cursor: string) => setPages((current) => current.at(-1) === cursor ? current : [...current, cursor]),
  };
}

function OverviewPagination({ previous, next }: { previous?: () => void; next?: () => void }) {
  const { t } = useTranslation("console");
  if (!previous && !next) return null;
  return (
    <div className="mt-3 flex gap-2">
      <Button size="sm" disabled={!previous} onClick={previous}>{t("overview.previousPage")}</Button>
      <Button size="sm" disabled={!next} onClick={next}>{t("overview.nextPage")}</Button>
    </div>
  );
}

export function AdminOverview() {
  const { t, i18n } = useTranslation("console");
  const approvals = useOverviewPages();
  const runtime = useOverviewPages();
  const query = new URLSearchParams();
  if (approvals.cursor) query.set("approvalCursor", approvals.cursor);
  if (runtime.cursor) query.set("runtimeCursor", runtime.cursor);
  const overview = useAdminAppRead<AdminOverviewResponse>(`/api/v1/admin/overview${query.size ? `?${query}` : ""}`, 60_000);
  const audit = useAdminAppRead<AuditPage>("/api/v1/audit?limit=5&includeRequests=false", 60_000);
  const [refreshing, setRefreshing] = useState(false);
  const summary = overview.data;
  const number = new Intl.NumberFormat(i18n.language);
  const links = [
    { icon: Rocket, to: "/admin/deployments", label: "reviewReleases" },
    { icon: UserRound, to: "/admin/users", label: "manageUser" },
    { icon: ShieldCheck, to: "/admin/apps", label: "accessApps" },
    { icon: Database, to: "/admin/databases", label: "checkDb" },
  ] as const;
  const queues = [
    { id: "runtime", title: "runtimeIssues", empty: "allClear", items: summary?.runtimeExamples,
      count: summary?.runtimeIssues, pages: runtime, next: summary?.runtimeNextCursor },
    { id: "installations", title: "permissionQueue", empty: "noApprovals", items: summary?.approvalExamples.map(app => ({ ...app, issue: undefined })),
      count: summary?.pendingApprovals, pages: approvals, next: summary?.approvalNextCursor },
    { id: "registration", count: summary?.pendingRegistrations },
  ] as const;
  function focusQueue(id: string) {
    const section = document.getElementById(id);
    section?.focus({ preventScroll: true });
    section?.scrollIntoView({ block: "nearest" });
  }
  return (
    <div className="admin-overview">
      <div className="page-header console-overview-heading">
        <div><h1>{t("admin.title")}</h1><p>{t("overview.forBoth")}</p></div>
        <div className="overview-refresh">
          {overview.updatedAt && <time dateTime={new Date(overview.updatedAt).toISOString()}>
            {t("overview.asOf", { time: formatDateTime(new Date(overview.updatedAt), { timeStyle: "medium" }) })}
          </time>}
          <Button size="sm" disabled={refreshing} onClick={async () => {
            setRefreshing(true);
            try { await Promise.all([overview.refresh(), audit.refresh()]); }
            finally { setRefreshing(false); }
          }}><RefreshCw size={14} aria-hidden />{t("overview.reload")}</Button>
        </div>
      </div>
      {overview.error && <LoadError message={t("overview.loadFailed")} onRetry={overview.refresh} />}
      {!overview.error && !summary && <Loading />}
      {summary && <nav className="overview-metrics" aria-label={t("overview.summary")}>
        <button type="button" onClick={() => focusQueue("queue-runtime")}>
          <span className={summary.runtimeIssues ? "metric-mark trouble" : "metric-mark"}>
            <Activity aria-hidden size={20} />
          </span>
          <span>{t("overview.queueIssue")}<strong>{number.format(summary.runtimeIssues)}</strong></span>
          <ChevronRight aria-hidden size={16} />
        </button>
        <button type="button" onClick={() => focusQueue("queue-installations")}>
          <span className={summary.pendingApprovals ? "metric-mark pending" : "metric-mark"}>
            <ShieldCheck aria-hidden size={20} />
          </span>
          <span>{t("overview.queueRelease")}<strong>{number.format(summary.pendingApprovals)}</strong></span>
          <ChevronRight aria-hidden size={16} />
        </button>
        {summary.pendingPromotions != null && <Link to="/admin/deployments" search={{ view: "submitted" }}>
          <span className={summary.pendingPromotions ? "metric-mark pending" : "metric-mark"}>
            <Rocket aria-hidden size={20} />
          </span>
          <span>{t("overview.queuePromotions")}<strong>{number.format(summary.pendingPromotions)}</strong></span>
          <ChevronRight aria-hidden size={16} />
        </Link>}
        <Link to="/admin/apps" hash="registration-requests">
          <span className="metric-mark"><PackagePlus aria-hidden size={20} /></span>
          <span>{t("overview.queueRegister")}<strong>{number.format(summary.pendingRegistrations)}</strong></span>
          <ChevronRight aria-hidden size={16} />
        </Link>
      </nav>}
      <div className="overview-columns">
        <div className="overview-queues">
          {[...queues].sort((a, b) => Number(!!b.count) - Number(!!a.count)).map(queue => {
            if (queue.id === "registration") return (
              <div className="overview-queue queue-registration" key={queue.id}>
                <Panel title={t("overview.registrationQueue")} actions={
                  <Link to="/admin/apps" hash="registration-requests">{t("overview.openRegistrations")}<ArrowRight size={14} aria-hidden /></Link>
                }>
                  {summary && <p className="overview-quiet">
                    {summary.pendingRegistrations ? <CircleAlert size={16} aria-hidden /> : <CheckCircle2 size={16} aria-hidden />}
                    {t(summary.pendingRegistrations ? "overview.registrationNote" : "admin.noPendingRegistrations")}
                  </p>}
                </Panel>
              </div>
            );
            const { id, title, empty, items, count, pages, next } = queue;
            return <div key={id} tabIndex={-1} id={"queue-" + id} className={"overview-queue queue-" + id}>
              <Panel title={t(`overview.${title}`)}
                actions={count !== undefined && <Badge tone={count ? (id === "runtime" ? "danger" : "warning") : "neutral"}>{number.format(count)}</Badge>}>
                {items?.length ? <ul className="overview-tasks">
                  {items.map(app => (
                    <li key={app.appId + ":" + app.environment}>
                      <Link to="/admin/apps/$appId/$tab" params={{ appId: app.appId, tab: id }}
                        search={{ environment: app.environment }} aria-label={app.name}
                        aria-description={t(`environments.${app.environment}`) + " · " + t(id === "runtime" ? "overview.inspect" : "overview.review")}>
                        <span className={"console-scope is-" + app.environment}>{t(`environments.${app.environment}`)}</span>
                        <span className="overview-task-target">
                          <strong>{app.name}</strong>
                          {app.issue && <span>{t(`overview.issues.${app.issue}`)}</span>}
                        </span>
                        <span className="task-intent">{t(id === "runtime" ? "overview.inspect" : "overview.review")}<ArrowRight size={15} aria-hidden /></span>
                      </Link>
                    </li>
                  ))}
                </ul> : count === 0 && <p className="overview-quiet"><CheckCircle2 aria-hidden size={16} />{t(`overview.${empty}`)}</p>}
                <OverviewPagination previous={pages.previous} next={next ? () => pages.next(next) : undefined} />
              </Panel>
            </div>;
          })}
        </div>
        <div className="overview-secondary">
          <Panel title={t("overview.shortcuts")}>
            {links.map(({ icon: Icon, to, label }) => (
              <Link key={to} to={to} className="overview-shortcut">
                <Icon size={17} aria-hidden />{t(`overview.${label}`)}<ChevronRight size={14} aria-hidden />
              </Link>
            ))}
          </Panel>
          <Panel title={t("overview.recentAudit")} actions={<Link to="/admin/audit">{t("overview.openAudit")}</Link>}>
            {audit.error ? <LoadError message={t("audit.loadFailed")} onRetry={audit.refresh} />
              : !audit.data ? <Loading /> : audit.data.entries.length === 0 ? (
                <p className="ui-empty-inline">{t("audit.empty")}</p>
              ) : (
                <ul className="overview-audit">
                  {audit.data.entries.map(entry => (
                    <li key={entry.id}>
                      <strong>{describeAuditAction(t, entry.action)}</strong>
                      <span>{entry.actorName ?? entry.actor ?? t("audit.system")}</span>
                      <time dateTime={entry.at}>{formatDateTime(entry.at, { dateStyle: "short", timeStyle: "short" })}</time>
                    </li>
                  ))}
                </ul>
              )}
          </Panel>
        </div>
      </div>
    </div>
  );
}
