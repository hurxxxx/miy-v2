import { useState } from "react";
import { Link, useParams, useSearch } from "@tanstack/react-router";
import { ChevronLeft } from "lucide-react";
import { useTranslation } from "react-i18next";
import { isApiError, request, type App, type AppDetail, type Installation } from "@miy/sdk";
import { FileQuota } from "../components/FileQuota";
import { LoadError, StaleNotice } from "../components/LoadState";
import { NewTabLink } from "../components/NewTabLink";
import { PermissionApproval } from "../components/PermissionApproval";
import { RuntimeControls } from "../components/RuntimeControls";
import { RuntimeHealth } from "../components/RuntimeHealth";
import { hasDevelopmentInstall } from "../deployments/releases";
import { useAdminAppRead } from "../data/admin-apps";
import { distributionLabelKeys } from "../data/installations";
import { useSurface } from "../data/session";
import { environmentOrigin, environmentPath, surfaceUrl } from "../lib/paths";
import { Badge, Button, EmptyState, Field, Loading, Panel } from "../ui";
import { AppAccessAdmin, PreRegistrationGrant } from "./AdminAccess";
import "../styles/admin-app-detail.css";

type Props = { csrf: string; report: (message: string) => void };
type Registration = { id: string; appId: string; appKey?: string; name: string; requestedBy: string; status: string };
type AppPage = { apps: App[]; nextCursor: string | null };
const tabs = ["access", "installations", "runtime"] as const;
const catalogPath = "/admin/apps";
const refreshInterval = 3000;

export function AdminApps({ csrf }: { csrf: string }) {
  const { appId, tab } = useParams({ strict: false }) as { appId?: string; tab?: string };
  return appId
    ? <AdminAppDetail key={appId} appId={appId} tab={tab ?? "access"} csrf={csrf} />
    : <AdminAppsCatalog csrf={csrf} />;
}

function AdminAppsCatalog({ csrf }: { csrf: string }) {
  const { t, i18n } = useTranslation(["console", "portal"]);
  const [message, report] = useState("");
  const [cursors, setCursors] = useState<string[]>([]);
  const [search, setSearch] = useState("");
  const cursor = cursors.at(-1);
  const catalog = useAdminAppRead<AppPage>(
    `/api/v1/apps?limit=50${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ""}`,
  );
  const normalized = search.trim().toLocaleLowerCase(i18n.language);
  const filtered = catalog.data?.apps.filter((app) =>
    `${app.name} ${app.appKey ?? app.id} ${app.ownerSubject ?? ""}`.toLocaleLowerCase(i18n.language).includes(normalized),
  );
  function showNewApp() {
    if (cursors.length) setCursors([]);
    else void catalog.refresh();
  }

  return (
    <>
      {message && <p role="status" className="status-message">{message}</p>}
      <Panel title={t("apps.catalog")} actions={<Link className="ui-button ui-button-sm ui-button-secondary" to="/admin/deployments">
        {t("navigation.sections.deployments")}
      </Link>}>
        <div className="access-toolbar">
          <Field label={t("apps.filterPage")}>
            <input type="search" value={search} onChange={(event) => setSearch(event.target.value)} placeholder={t("apps.filterPlaceholder")} />
          </Field>
        </div>
        {catalog.error && <LoadError message={t("admin.appsLoadFailed")} onRetry={catalog.refresh} />}
        {!catalog.data && !catalog.error && <Loading />}
        {filtered && (filtered.length ? (
          <div className="access-table-scroll">
            <table className="access-table">
              <thead>
                <tr>
                  <th scope="col">{t("apps.name")}</th>
                  <th scope="col">{t("apps.distribution")}</th>
                  <th scope="col">{t("apps.companyUse")}</th>
                </tr>
              </thead>
              <tbody>
                {filtered.map((app) => (
                  <tr key={app.id}>
                    <td>
                      <Link to="/admin/apps/$appId" params={{ appId: app.appInstanceId ?? app.id }} className="font-semibold">{app.name}</Link>
                      <div><code>{app.appKey ?? app.id}</code>{app.ownerSubject && <> · <span>{app.ownerSubject}</span></>}</div>
                    </td>
                    <td>{t(distributionLabelKeys[app.distribution ?? "organization"], { ns: "portal" })}</td>
                    <td><Badge tone={app.disabled ? "warning" : "neutral"}>{t(app.disabled ? "admin.companyDisabled" : "apps.allowed")}</Badge></td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          <EmptyState title={t(normalized ? "apps.noMatches" : "apps.noCatalogApps")} />
        ))}
        {(cursor || catalog.data?.nextCursor) && (
          <div className="mt-4 flex flex-wrap items-center gap-2">
            <Button size="sm" disabled={!cursor} onClick={() => setCursors((current) => current.slice(0, -1))}>
              {t("apps.previousPage")}
            </Button>
            <span>{t("apps.page", { page: cursors.length + 1 })}</span>
            <Button
              size="sm"
              disabled={!catalog.data?.nextCursor}
              onClick={() => {
                const next = catalog.data?.nextCursor;
                if (next) setCursors((current) => [...current, next]);
              }}
            >
              {t("apps.nextPage")}
            </Button>
          </div>
        )}
      </Panel>
      <div id="registration-requests" className="mt-4">
        <RegistrationRequests csrf={csrf} report={report} onApproved={showNewApp} />
      </div>
    </>
  );
}

function RegistrationRequests({ csrf, report, onApproved }: Props & { onApproved: () => void }) {
  const { t } = useTranslation("console");
  const registrations = useAdminAppRead<Registration[]>("/api/v1/app-registrations", refreshInterval);
  const [saving, setSaving] = useState<string>();
  const [preassignOpen, setPreassignOpen] = useState(false);
  const pending = registrations.data?.filter((entry) => entry.status === "pending");
  async function decide(id: string, approve: boolean) {
    if (saving) return;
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

  return (
    <Panel title={t("admin.registrations")} actions={pending && <Badge tone={pending.length ? "info" : "neutral"}>{pending.length}</Badge>}>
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
              <Button size="sm" variant="primary" disabled={!!saving} onClick={() => void decide(entry.id, true)}>
                {t("admin.approve")}
              </Button>
              <Button size="sm" disabled={!!saving} onClick={() => void decide(entry.id, false)}>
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
    </Panel>
  );
}

function AdminAppDetail({ appId, tab, csrf }: { appId: string; tab: string; csrf: string }) {
  const { t } = useTranslation(["console", "portal"]);
  const canonical = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(appId);
  const detail = useAdminAppRead<AppDetail>(`/api/v1/${canonical ? "app-instances" : "apps"}/${encodeURIComponent(appId)}`, tab === "access" ? undefined : refreshInterval);
  const app = detail.data && (canonical ? detail.data.app.appInstanceId : detail.data.app.id) === appId ? detail.data.app : undefined;
  const { environment } = useSearch({ strict: false });
  const allInstallations = detail.data?.installations.filter((installation) =>
    installation.kind === "docker_app" && installation.appId === app?.id,
  ) ?? [];
  const missing = isApiError(detail.error) && detail.error.status === 404;
  const failed = detail.error || (detail.data && !app);
  const official = app?.distribution === "default_official" || app?.distribution === "optional_official";
  const candidate = allInstallations.find(hasDevelopmentInstall);
  const installations = environment ? allInstallations.filter((item) => item.environment === environment) : allInstallations;

  return (
    <>
      <Link to={catalogPath} className="app-detail-back"><ChevronLeft size={16} aria-hidden="true" />{t("apps.backToCatalog")}</Link>
      {missing ? <EmptyState title={t("apps.notFound")} /> : failed && (
        app ? <StaleNotice updatedAt={detail.updatedAt} onRetry={detail.refresh} /> : (
          <LoadError message={t("apps.detailLoadFailed")} onRetry={detail.refresh} />
        )
      )}
      {!app && !failed && <Loading />}
      {app && !missing && (
        <>
          <header className="app-detail-header">
            <div className="app-detail-title">
              <h1>{app.name}</h1>
              {environment && <Badge>{t(`environments.${environment}`)}</Badge>}
              {official && !installations.length && !failed && <Badge>{t("managedApps.catalogNotInstalled", { ns: "portal" })}</Badge>}
              {app.disabled && <Badge tone="warning">{t("admin.companyDisabled")}</Badge>}
              {!failed && !official && app.appInstanceId && candidate && (
                <Link className="ui-button ui-button-sm ui-button-secondary" to="/admin/deployments/$appId"
                  params={{ appId: app.appInstanceId }} search={{ release: candidate.releaseId }}>{t("navigation.sections.deployments")}</Link>
              )}
            </div>
            <p>{t(distributionLabelKeys[app.distribution ?? "organization"], { ns: "portal" })} · <code>{app.appKey ?? app.id}</code>{app.ownerSubject && <> · {app.ownerSubject}</>}</p>
          </header>
          <nav aria-label={t("apps.sections")} className="app-detail-tabs">
            {tabs.map((section) => (
              <Link
                key={section}
                to="/admin/apps/$appId/$tab"
                params={{ appId, tab: section }}
                search={environment ? { environment } : {}}
                aria-current={tab === section ? "page" : undefined}
                className={tab === section ? "selected" : undefined}
              >
                {t(`apps.tabs.${section}`)}
              </Link>
            ))}
          </nav>
          {tab === "access" && <AppAccessAdmin appId={app.id} appName={app.name} csrf={csrf} environment={environment} refreshApp={detail.refresh} />}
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
    <div className="card-grid">
      {installations.map((app) => (
        <Panel
          key={app.id}
          title={t(`environments.${app.environment}`)}
          actions={app.appDisabled && mode === "runtime" && <Badge tone="warning">{t("admin.companyDisabled")}</Badge>}
        >
          <p className="app-card-meta">
            <Badge>{t("apps.version", { version: app.version || "—" })}</Badge>
            <Badge>DB {app.dbStatus}</Badge>
          </p>
          {mode === "installations" ? (
            <>
              {app.runtimeStatus === "removed" && <p>{t("apps.installGuide.removed")}</p>}
              <p>{t("apps.release")} <code>{app.releaseId}</code></p>
              <PermissionApproval showStewards key={app.releaseId} installationId={app.id} releaseId={app.releaseId} csrf={csrf} />
            </>
          ) : (
            <>
              {app.canOpen ? (
                <NewTabLink href={surfaceUrl(environmentOrigin(surface, app.environment), environmentPath(app.environment, app))}>
                  {t("admin.openInPortal")}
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
