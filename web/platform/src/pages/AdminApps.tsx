import { useState } from "react";
import { Link, useLocation, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { ChevronLeft } from "lucide-react";
import { useTranslation } from "react-i18next";
import { isApiError, request, type App, type AppDetail, type Installation } from "@miy/sdk";
import { ListSearch, matchesQuery, useConsolePage } from "../components/ConsoleList";
import { FileQuota } from "../components/FileQuota";
import { LoadError, StaleNotice } from "../components/LoadState";
import { NewTabLink } from "../components/NewTabLink";
import { PermissionApproval } from "../components/PermissionApproval";
import { RuntimeControls } from "../components/RuntimeControls";
import { RuntimeHealth } from "../components/RuntimeHealth";
import { hasDevelopmentInstall } from "../deployments/releases";
import { useAdminAppRead, useConsoleCatalog } from "../data/admin-apps";
import { distributionLabelKeys } from "../data/installations";
import { useSurface } from "../data/session";
import { environmentOrigin, environmentPath, surfaceUrl } from "../lib/paths";
import { AppMark, Badge, Button, EmptyState, Loading, Panel, appIconKey, useConfirm } from "../ui";
import { AppAccessAdmin, PreRegistrationGrant } from "./AdminAccess";
import "../styles/admin-app-detail.css";

type Props = { csrf: string; report: (message: string) => void };
type Registration = { id: string; appId: string; appKey?: string; name: string; requestedBy: string; status: string };
const tabs = ["access", "installations", "runtime"] as const;
const catalogPath = "/admin/apps";
const refreshInterval = 3000;
const catalogPageSize = 15;

function useCatalogFilters() {
  const { q, distribution, usage, appPage } = useSearch({ strict: false });
  return { q, distribution, usage, appPage };
}

export function AdminApps({ csrf }: { csrf: string }) {
  const { appId, tab } = useParams({ strict: false }) as { appId?: string; tab?: string };
  return appId
    ? <AdminAppDetail key={appId} appId={appId} tab={tab ?? "access"} csrf={csrf} />
    : <AdminAppsCatalog csrf={csrf} />;
}

function AdminAppsCatalog({ csrf }: { csrf: string }) {
  const { t } = useTranslation(["console", "portal"]);
  const [message, report] = useState("");
  const navigate = useNavigate();
  const catalogFilters = useCatalogFilters();
  const { q: search = "", distribution: type = "", usage = "", appPage = 1 } = catalogFilters;
  function update(q: string, distribution: string, usage: string, page = 1) {
    void navigate({ to: catalogPath, replace: true, resetScroll: false, search: {
      q: q || undefined, distribution: distribution || undefined, usage: usage || undefined,
      appPage: page > 1 ? page : undefined,
    } });
  }
  const catalog = useConsoleCatalog();
  const matches = matchesQuery(search);
  const filtered = (catalog.data ?? []).filter(app =>
    (!type || (app.distribution ?? "organization") === type) &&
    (!usage || (usage === "disabled") === !!app.disabled) &&
    matches(app.name, app.appKey, app.id, app.appInstanceId, app.ownerSubject),
  );
  const { rows, pager } = useConsolePage(filtered, JSON.stringify([search, type, usage]), {
    limit: catalogPageSize, offset: (appPage - 1) * catalogPageSize,
    onPage: offset => update(search, type, usage, offset / catalogPageSize + 1),
  });
  const filters = !!(search || type || usage);
  return (
    <>
      {message && <p role="status" className="status-message">{message}</p>}
      <div id="registration-requests">
        <RegistrationRequests csrf={csrf} report={report} onApproved={catalog.refresh} />
      </div>
      <Panel title={t("apps.catalog")} actions={<Link className="ui-button ui-button-sm ui-button-secondary" to="/admin/deployments">
        {t("overview.reviewReleases")}
      </Link>}>
        <div className="console-filters">
          <ListSearch label={t("apps.filterAll")} value={search} onChange={value => update(value, type, usage)} />
          <select aria-label={t("apps.distribution")} value={type} onChange={event => update(search, event.target.value, usage)}>
            <option value="">{t("apps.allTypes")}</option>
            {(["default_official", "optional_official", "organization"] as const).map(distribution =>
              <option key={distribution} value={distribution}>{t(distributionLabelKeys[distribution], { ns: "portal" })}</option>)}
          </select>
          <select aria-label={t("apps.companyUse")} value={usage} onChange={event => update(search, type, event.target.value)}>
            <option value="">{t("apps.allUsage")}</option>
            <option value="allowed">{t("apps.allowed")}</option>
            <option value="disabled">{t("admin.companyDisabled")}</option>
          </select>
          {filters && <Button size="sm" variant="ghost" onClick={() => update("", "", "")}>{t("lists.reset")}</Button>}
        </div>
        {catalog.error && <LoadError message={t("admin.appsLoadFailed")} onRetry={catalog.refresh} />}
        {!catalog.data && !catalog.error && <Loading />}
        {catalog.data && !catalog.error && <>
          <div className="console-result-count" data-page-start tabIndex={-1} aria-live="polite">{t("lists.results", { shown: filtered.length, total: catalog.data.length })}</div>
          {rows.length ? <div className="access-table-scroll">
            <table className="access-table catalog-table" aria-label={t("apps.catalog")}>
              <thead><tr>
                <th scope="col">{t("apps.name")}</th>
                <th scope="col">{t("apps.distribution")}</th>
                <th scope="col">{t("apps.companyUse")}</th>
                <th scope="col">{t("users.actions")}</th>
              </tr></thead>
              <tbody>
                {rows.map(app => {
                  const id = app.appInstanceId ?? app.id;
                  return <tr key={id}>
                    <td><div className="catalog-identity">
                      <AppMark size="sm" iconKey={appIconKey({ ...app, appId: app.id })} colorKey={id} mark={Array.from(app.name)[0] ?? "?"} />
                      <div>
                        <Link to="/admin/apps/$appId" params={{ appId: id }} search={catalogFilters}>{app.name}</Link>
                        <div><code>{app.appKey ?? app.id}</code>{app.ownerSubject && <> · {app.ownerSubject}</>}</div>
                      </div>
                    </div></td>
                    <td>{t(distributionLabelKeys[app.distribution ?? "organization"], { ns: "portal" })}</td>
                    <td><Badge tone={app.disabled ? "warning" : "success"}>{t(app.disabled ? "admin.companyDisabled" : "apps.allowed")}</Badge></td>
                    <td><Link to="/admin/apps/$appId/$tab" params={{ appId: id, tab: "installations" }} search={catalogFilters} aria-description={app.name}>
                      {t("apps.tabs.installations")}
                    </Link></td>
                  </tr>;
                })}
              </tbody>
            </table>
          </div> : <EmptyState title={t(filters ? "apps.noMatches" : "apps.noCatalogApps")} />}
          {pager}
        </>}
      </Panel>
    </>
  );
}

function RegistrationRequests({ csrf, report, onApproved }: Props & { onApproved: () => void }) {
  const { t } = useTranslation("console");
  const registrations = useAdminAppRead<Registration[]>("/api/v1/app-registrations", refreshInterval);
  const [saving, setSaving] = useState<string>();
  const { confirm, dialog } = useConfirm();
  const atRequests = useLocation({ select: route => route.hash === "registration-requests" });
  const [expanded, setExpanded] = useState<boolean>();
  const [preassignOpen, setPreassignOpen] = useState(false);
  const pending = registrations.data?.filter((entry) => entry.status === "pending");
  async function decide(entry: Registration, approve: boolean) {
    if (saving || !await confirm({
      title: t(approve ? "apps.approveTitle" : "apps.rejectTitle"),
      body: <><p><strong>{entry.name}</strong> · {entry.appKey ?? entry.appId}</p>
        <p>{t("apps.requestedBy")} {entry.requestedBy}</p>
        {approve && <p>{t("apps.registerImpact")}</p>}</>,
      confirmLabel: t(approve ? "admin.approve" : "admin.reject"),
      tone: approve ? "primary" : "danger",
    })) return;
    const { id } = entry;
    setSaving(id);
    try {
      await request(`/api/v1/app-registrations/${encodeURIComponent(id)}/decision`, csrf, {
        method: "POST",
        body: JSON.stringify({ approve }),
      });
      report(t(approve ? "admin.registrationApproved" : "admin.registrationRejected"));
      if (approve) onApproved();
    } catch (error) {
      report(String(error));
    } finally {
      await registrations.refresh();
      setSaving(undefined);
    }
  }

  const show = expanded ?? (atRequests || !!pending?.length || !!registrations.error);
  return (
    <Panel title={t("admin.registrations")} actions={<div className="registration-actions">
      {pending && <Badge tone={pending.length ? "warning" : "neutral"}>{pending.length}</Badge>}
      <Button size="sm" aria-expanded={show} onClick={() => setExpanded(!show)}>
        {t(show ? "apps.collapseRequests" : "overview.openRegistrations")}
      </Button>
    </div>}>
      {dialog}
      {show && <>
      {registrations.error && <LoadError message={t("apps.registrationsLoadFailed")} onRetry={registrations.refresh} />}
      {!pending && !registrations.error && <Loading />}
      {pending && (pending.length ? (
        pending.map((entry) => (
          <div key={entry.id} className="registration-row">
            <div>
              <p><strong>{entry.name}</strong> · <code>{entry.appKey ?? entry.appId}</code></p>
              <p className="text-sm text-app-ink-muted">{t("apps.requestedBy")} <code>{entry.requestedBy}</code></p>
            </div>
            <div className="registration-actions">
              <Button size="sm" variant="primary" disabled={!!saving} onClick={() => void decide(entry, true)}>
                {t("admin.approve")}
              </Button>
              <Button size="sm" disabled={!!saving} onClick={() => void decide(entry, false)}>
                {t("admin.reject")}
              </Button>
            </div>
          </div>
        ))
      ) : (
        <p className="ui-empty-inline">{t("admin.noPendingRegistrations")}</p>
      ))}
      <details className="mt-4" onToggle={(event) => setPreassignOpen(event.currentTarget.open)}>
        <summary>{t("access.preRegistration")}</summary>
        {preassignOpen && <PreRegistrationGrant csrf={csrf} report={report} />}
      </details>
      </>}
    </Panel>
  );
}

function AdminAppDetail({ appId, tab, csrf }: { appId: string; tab: string; csrf: string }) {
  const { t } = useTranslation(["console", "portal"]);
  const canonical = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(appId);
  const detail = useAdminAppRead<AppDetail>(`/api/v1/${canonical ? "app-instances" : "apps"}/${encodeURIComponent(appId)}`, tab === "access" ? undefined : refreshInterval);
  const app = detail.data && (canonical ? detail.data.app.appInstanceId : detail.data.app.id) === appId ? detail.data.app : undefined;
  const { environment } = useSearch({ strict: false });
  const catalogFilters = useCatalogFilters();
  const allInstallations = detail.data?.installations.filter((installation) =>
    installation.kind === "docker_app" && installation.appId === app?.id,
  ) ?? [];
  const missing = isApiError(detail.error) && detail.error.status === 404;
  const failed = detail.error || (detail.data && !app);
  const official = app?.distribution === "default_official" || app?.distribution === "optional_official";
  const candidate = allInstallations.find(hasDevelopmentInstall);
  const scope = environment ?? (official && tab === "installations" ? "dev" : undefined);
  const installations = scope ? allInstallations.filter((item) => item.environment === scope) : allInstallations;

  return (
    <>
      <Link to={catalogPath} search={catalogFilters} className="app-detail-back"><ChevronLeft size={16} aria-hidden="true" />{t("apps.backToCatalog")}</Link>
      {missing ? <EmptyState title={t("apps.notFound")} /> : failed && (
        app ? <StaleNotice updatedAt={detail.updatedAt} onRetry={detail.refresh} /> : (
          <LoadError message={t("apps.detailLoadFailed")} onRetry={detail.refresh} />
        )
      )}
      {!app && !failed && <Loading />}
      {app && !missing && !failed && (
        <>
          <header className="app-detail-header">
            <div className="app-detail-title">
              <h1>{app.name}</h1>
              {official && !installations.length && !failed && <Badge>{t("managedApps.catalogNotInstalled", { ns: "portal" })}</Badge>}
              {app.disabled && <Badge tone="warning">{t("admin.companyDisabled")}</Badge>}
              {!failed && !official && app.appInstanceId && candidate && (
                <Link className="ui-button ui-button-sm ui-button-secondary" to="/admin/deployments/$appId"
                  params={{ appId: app.appInstanceId }} search={{ release: candidate.releaseId }}>{t("navigation.sections.deployments")}</Link>
              )}
            </div>
            <p>{t(distributionLabelKeys[app.distribution ?? "organization"], { ns: "portal" })} · <code>{app.appKey ?? app.id}</code>{app.ownerSubject && <> · {app.ownerSubject}</>}</p>
          </header>
          <div className="app-detail-controls">
          <nav aria-label={t("apps.sections")} className="app-detail-tabs">
            {tabs.map((section) => (
              <Link
                key={section}
                to="/admin/apps/$appId/$tab"
                params={{ appId, tab: section }}
                search={{ ...catalogFilters, environment: scope }}
                aria-current={tab === section ? "page" : undefined}
                className={tab === section ? "selected" : undefined}
              >
                {t(`apps.tabs.${section}`)}
              </Link>
            ))}
          </nav>
          <nav aria-label={t("apps.scope")} className="app-scope-links">
            {!(official && tab === "installations") && <Link
              to="/admin/apps/$appId/$tab" params={{ appId, tab }} search={catalogFilters}
              activeOptions={{ exact: true }} aria-current={!scope ? "page" : undefined}>
              {t("apps.allEnvironments")}
            </Link>}
            {(["dev", "prod"] as const).map(env => (
              <Link key={env} to="/admin/apps/$appId/$tab" params={{ appId, tab }}
                search={{ ...catalogFilters, environment: env }} activeOptions={{ exact: true }}
                aria-current={scope === env ? "page" : undefined} className={"is-" + env}>
                {t(`environments.${env}`)}
              </Link>
            ))}
          </nav>
          </div>
          {tab === "access" && <AppAccessAdmin key={environment ?? "all"} appId={app.id} appName={app.name} csrf={csrf} environment={environment} refreshApp={detail.refresh} />}
          {tab === "installations" && (
            <>
              {official && <OfficialReleasePanel key={app.id + (environment ?? "dev")} app={app} routeId={appId}
                environment={environment ?? "dev"} installations={allInstallations} csrf={csrf} refresh={detail.refresh} />}
              {(!official || installations.length > 0) && <InstallationView installations={installations} csrf={csrf} mode="installations" refresh={detail.refresh} />}
            </>
          )}
          {tab === "runtime" && (
            <InstallationView installations={installations} csrf={csrf} mode="runtime" refresh={detail.refresh} />
          )}
          {!tabs.some((section) => tab === section) && <EmptyState title={t("apps.unknownSection")} />}
        </>
      )}
    </>
  );
}

type OfficialRelease = { version: string | null; imageId: string | null; canDeploy: boolean; canPromote: boolean };

function OfficialReleasePanel({ app, routeId, environment, installations, csrf, refresh }: {
  app: App; routeId: string; environment: "dev" | "prod"; installations: Installation[]; csrf: string; refresh: () => void;
}) {
  const { t } = useTranslation("console");
  const info = useAdminAppRead<OfficialRelease>(`/api/v1/admin/apps/${encodeURIComponent(app.id)}/official-release`, refreshInterval);
  const installed = installations.find((row) => row.environment === environment);
  const dev = installations.find((row) => row.environment === "dev");
  const release = info.data;
  const target = installed ?? { appId: app.id, name: app.name, environment };
  const otherEnv = environment === "dev" ? "prod" : "dev";
  function content() {
    if (info.error) return <p role="alert">{t("apps.publisher.loadFailed")}</p>;
    if (!release) return <p role="status">{t("apps.publisher.loading")}</p>;
    if (!release.version) return <p>{t("apps.publisher.unreleased")}</p>;
    if (app.disabled || (installed && (installed.desiredState !== "running" || installed.runtimeStatus !== "running")))
      return <p>{t("apps.publisher.paused")}</p>;
    if (installed?.version === release.version) return <p>{t("apps.publisher.current")}</p>;
    if (installed && installed.version.localeCompare(release.version, "en", { numeric: true }) > 0)
      return <p>{t("apps.publisher.newer")}</p>;
    if (environment === "dev") {
      if (!release.imageId) return <p>{t("apps.publisher.awaitingBuild")}</p>;
      if (!release.canDeploy) return <p>{t("apps.publisher.permission")}</p>;
      const label = t(installed ? "apps.publisher.update" : "apps.publisher.install", { version: release.version });
      return <RuntimeControls app={target} csrf={csrf} refresh={refresh} releaseAction={{ action: "deploy", imageId: release.imageId, label }} />;
    }
    if (dev?.version !== release.version || dev.runtimeStatus !== "running" || !dev.acceptance?.structured)
      return <p>{t("apps.publisher.awaitingTest")}</p>;
    if (!release.canPromote) return <p>{t("apps.publisher.permission")}</p>;
    return <RuntimeControls app={target} csrf={csrf} refresh={refresh} releaseAction={{
      action: "promote", releaseId: dev.releaseId, label: t("apps.publisher.promote", { version: release.version }),
    }} />;
  }
  return (
    <Panel title={t(environment === "dev" ? "apps.publisher.dev" : "apps.publisher.prod")} className="official-install-guide">
      {release?.version && <p>{t("apps.publisher.available", { version: release.version })}</p>}
      {installed && <p>{t("apps.publisher.installed", { version: installed.version })}</p>}
      {content()}
      <Link to="/admin/apps/$appId/$tab" params={{ appId: routeId, tab: "installations" }} search={{ environment: otherEnv }}>
        {t(otherEnv === "dev" ? "apps.installGuide.viewDev" : "apps.publisher.viewProd")}
      </Link>
    </Panel>
  );
}

function InstallationView({
  installations,
  csrf,
  mode,
  refresh,
}: {
  installations: Installation[];
  csrf: string;
  mode: "installations" | "runtime";
  refresh: () => void;
}) {
  const { t } = useTranslation(["console", "portal"]);
  const surface = useSurface();
  if (!installations.length) return <EmptyState title={t("admin.noDeployedApps")} />;

  return (
    <div className="admin-installations">
      {installations.map((app) => (
        <Panel
          key={app.id}
          className={"admin-installation is-" + app.environment}
          title={<span className={"console-scope is-" + app.environment}>{t(`environments.${app.environment}`)}</span>}
          actions={app.appDisabled && mode === "runtime" && <Badge tone="warning">{t("admin.companyDisabled")}</Badge>}
        >
          <p className="app-card-meta">
            <Badge>{t("apps.version", { version: app.version || "—" })}</Badge>
            <Badge>DB {app.dbStatus}</Badge>
          </p>
          {mode === "installations" ? (
            <>
              {app.runtimeStatus === "removed" && <p>{t("apps.installGuide.removed")}</p>}
              <p className="installation-release">{t("apps.release")} <code>{app.releaseId}</code></p>
              <PermissionApproval showStewards productionApp={app.environment === "prod" ? app.name : undefined} key={app.releaseId} installationId={app.id} releaseId={app.releaseId} csrf={csrf} />
            </>
          ) : (
            <>
              {app.canOpen ? (
                <NewTabLink href={surfaceUrl(environmentOrigin(surface, app.environment), app.inspectionOnly ? "/inspect/" + app.id : environmentPath(app.environment, app))}>
                  {app.inspectionOnly ? t("portal:inspection.title") : t("admin.openInPortal")}
                </NewTabLink>
              ) : (
                <p className="ui-empty-inline">{t(app.appDisabled ? "admin.disabledCannotOpen" : "admin.cannotOpen")}</p>
              )}
              <RuntimeHealth app={app} />
              {app.lastOperation && (
                <p>
                  {t("apps.lastOperation")}{" "}
                  {t(`runtimeControls.actions.${app.lastOperation.action}`, { ns: "portal", defaultValue: app.lastOperation.action })}
                  {" · "}<code>{app.lastOperation.status}/{app.lastOperation.step}</code>
                </p>
              )}
              {app.canManage && <RuntimeControls app={app} csrf={csrf} refresh={refresh} />}
              <FileQuota installationId={app.id} csrf={csrf} />
            </>
          )}
        </Panel>
      ))}
    </div>
  );
}
