import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link, useLocation } from "@tanstack/react-router";
import { request, type App } from "@miy/sdk";
import { distributionLabelKeys, useManagedInstallations } from "../data/installations";
import { useSurface, useUser } from "../data/session";
import { currentEnvironment, environmentOrigin, environmentPath, surfaceUrl } from "../lib/paths";
import { LoadError, StaleNotice } from "../components/LoadState";
import { NewTabLink } from "../components/NewTabLink";
import { DevJobs } from "../components/DevJobs";
import { ReviewLink } from "../deployments/ReviewLink";
import { RecordAcceptance } from "../deployments/Acceptance";
import { hasDevelopmentInstall, testable } from "../deployments/releases";
import { RuntimeControls } from "../components/RuntimeControls";
import { RuntimeHealth } from "../components/RuntimeHealth";
import {
  AppMark,
  Badge,
  Button,
  Loading,
  Panel,
  monograms,
} from "../ui";
import "../styles/managed-apps.css";

type AppPage = {
  apps: App[];
  nextCursor?: string | null;
};

async function readApps(path: string) {
  const value = await request<AppPage>(path);
  if (!Array.isArray(value.apps)) throw new Error("invalid_app_list");
  return value;
}

export function ManagedApps() {
  const { t } = useTranslation("portal");
  const user = useUser();
  const surface = useSurface();
  const managed = useManagedInstallations();
  const environment = currentEnvironment(useLocation().pathname);
  const [catalog, setCatalog] = useState<AppPage>();
  const [catalogError, setCatalogError] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const loadCatalog = useCallback(async () => {
    try {
      setCatalog(await readApps("/api/v1/apps?limit=200"));
      setCatalogError(false);
    } catch {
      setCatalogError(true);
    }
  }, []);
  useEffect(() => {
    void loadCatalog();
  }, [loadCatalog]);
  async function moreApps() {
    if (!catalog?.nextCursor || loadingMore) return;
    setLoadingMore(true);
    try {
      const next = await readApps(
        `/api/v1/apps?limit=200&cursor=${encodeURIComponent(catalog.nextCursor)}`,
      );
      setCatalog({ ...next, apps: [...catalog.apps, ...next.apps] });
      setCatalogError(false);
    } catch {
      setCatalogError(true);
    } finally {
      setLoadingMore(false);
    }
  }
  const environmentInstallations = (managed.items ?? []).filter(
    (app) => app.environment === environment,
  );
  const apps = environmentInstallations.filter((app) => app.runtimeStatus !== "removed");
  const candidates = new Map((managed.items ?? []).filter(hasDevelopmentInstall)
    .map(app => [app.appInstanceId, app.releaseId]));
  const installedIds = new Set(apps.map((app) => app.appId));
  const removedIds = new Set(environmentInstallations
    .filter((app) => app.runtimeStatus === "removed").map((app) => app.appId));
  const officialApps = catalog?.apps.filter(
    (app) => app.distribution === "default_official" || app.distribution === "optional_official",
  );
  const organizationApps = catalog?.apps.filter(
    (app) => (app.distribution ?? "organization") === "organization" && (!removedIds.has(app.id) || app.ownerSubject === user.id),
  );
  const marks = useMemo(
    () => monograms(apps.map((app) => ({ key: app.id, name: app.name }))),
    [apps],
  );
  const officialMarks = monograms((officialApps ?? []).map((app) => ({ key: app.id, name: app.name })));
  const refresh = () => {
    void managed.refresh();
    void loadCatalog();
  };
  return (
    <>
      <div className="page-header">
        <h1>{t("managedApps.title")}</h1>
        {user.admin && <Link className="ui-button ui-button-sm ui-button-secondary" to="/admin/deployments">
          {t("console:navigation.sections.deployments")}
        </Link>}
      </div>
      {environment === "dev" && <DevJobs csrf={user.csrf} />}
      {catalogError && (
        <LoadError
          message={t("managedApps.catalogLoadFailed")}
          onRetry={() => void loadCatalog()}
        />
      )}
      {!catalog && !catalogError && <Loading />}
      {!!officialApps?.length && (
        <section className="managed-apps-section" aria-labelledby="managed-official-apps">
          <div className="managed-apps-section-heading">
            <h2 id="managed-official-apps">{t("managedApps.officialTitle")}</h2>
            {user.admin && <p>{t("managedApps.officialGuide")}</p>}
          </div>
          <ul className="managed-official-grid">
            {officialApps.map((app) => (
              <li key={app.id} className="managed-official-app">
                <AppMark size="sm" mark={officialMarks.get(app.id) ?? "?"} colorKey={app.id} />
                <div className="managed-official-identity">
                  {user.admin ? (
                    <Link
                      to="/admin/apps/$appId/$tab"
                      params={{ appId: app.appInstanceId ?? app.id, tab: "installations" }}
                      search={environment === "invalid" ? {} : { environment }}
                      className="managed-official-name managed-official-link"
                    >
                      {app.name}
                    </Link>
                  ) : <span className="managed-official-name">{app.name}</span>}
                  <span className="managed-official-type">{t(distributionLabelKeys[app.distribution ?? "organization"])}</span>
                </div>
                {installedIds.has(app.id) ? (
                  <Badge tone="success">{t("managedApps.catalogInstalled")}</Badge>
                ) : removedIds.has(app.id) ? (
                  <Badge>{t("managedApps.runtimeRemoved")}</Badge>
                ) : user.admin && managed.status === "ready" && environment !== "invalid" ? (
                  <Badge>{t("managedApps.catalogNotInstalled")}</Badge>
                ) : null}
              </li>
            ))}
          </ul>
        </section>
      )}
      <section className="managed-apps-section" aria-labelledby="managed-installations">
        <div className="managed-apps-section-heading">
          <h2 id="managed-installations">
            {t(environment === "prod" ? "managedApps.installationsProd" : "managedApps.installationsDev")}
          </h2>
        </div>
        {managed.items === null ? (
          managed.status === "error" ? (
            <LoadError
              message={t("managedApps.loadFailed")}
              onRetry={refresh}
            />
          ) : (
            <Loading>{t("managedApps.loading")}</Loading>
          )
        ) : (
          <>
            {managed.status === "error" && (
              <StaleNotice updatedAt={managed.updatedAt} onRetry={refresh} />
            )}
            {apps.length === 0 ? (
              <p className="managed-apps-empty">{t("managedApps.emptyTitle")}</p>
            ) : (
              <div className="card-grid">
                {apps.map((app) => (
                  <Panel
                    key={app.id}
                    className="app-card"
                    title={
                      <span className="app-card-title">
                        <AppMark
                          mark={marks.get(app.id) ?? "?"}
                          colorKey={app.appId}
                        />
                        <span>{app.name}</span>
                      </span>
                    }
                    actions={
                      app.appDisabled && (
                        <Badge tone="warning">{t("managedApps.disabled")}</Badge>
                      )
                    }
                  >
                    <div className="app-card-meta">
                      <Badge>{t(distributionLabelKeys[app.distribution ?? "organization"])}</Badge>
                      <Badge>{app.runtimeStatus === "recovery_required" ? t("managedApps.recoveryRequired") : app.runtimeStatus}</Badge>
                      <Badge>DB {app.dbStatus}</Badge>
                      <Badge>{app.runtimeStatus === "recovery_required" ? `${t("managedApps.lastGood")} ` : ""}v{app.version || "—"}</Badge>
                      <code>{app.appKey ?? app.appId}</code>{app.ownerSubject && <> · {app.ownerSubject}</>}
                    </div>
                    {environment === "dev" &&
                      app.appInstanceId &&
                      user.developerSettingsApps?.includes(app.appInstanceId) && (
                        <Link
                          to="/developer/apps/$appInstanceId/settings"
                          params={{ appInstanceId: app.appInstanceId }}
                        >
                          {t("shortcuts.settings")}
                        </Link>
                      )}
                    <RuntimeHealth app={app} />
                    {app.appInstanceId && candidates.has(app.appInstanceId) && app.canManage && (
                      <div className="managed-release">
                        {app.environment === "dev" && (app.acceptance ?
                          <Badge tone="success">{t("deployments:recorded")}</Badge> :
                          testable(app) && <RecordAcceptance dev={app} csrf={user.csrf} refresh={refresh} disabled={managed.status !== "ready"} />)}
                        {!user.admin && app.environment === "dev" && app.acceptance &&
                          <ReviewLink key={app.releaseId} uuid={app.appInstanceId} releaseId={app.releaseId} />}
                        {user.admin && <Link to="/admin/deployments/$appId" params={{ appId: app.appInstanceId }}
                          search={{ release: candidates.get(app.appInstanceId) }}>
                          {t("deployments:review")}
                        </Link>}
                      </div>
                    )}
                    {app.canOpen ? (
                      <NewTabLink
                        className="app-card-open"
                        href={surfaceUrl(
                          environment === "invalid" ? surface.portalOrigin : environmentOrigin(surface, environment),
                          environmentPath(environment, app),
                        )}
                      >
                        {t("managedApps.openInPortal")}
                      </NewTabLink>
                    ) : (
                      <p className="ui-empty-inline">
                        {t(app.appDisabled ? "managedApps.disabledNotice" : "managedApps.cannotOpen")}
                      </p>
                    )}
                    {app.kind === "docker_app" && app.canManage && (
                      <RuntimeControls
                        app={app}
                        csrf={user.csrf}
                        refresh={refresh}
                      />
                    )}
                  </Panel>
                ))}
              </div>
            )}
          </>
        )}
      </section>
      {!!organizationApps?.length && (
        <section aria-labelledby="managed-organization-apps">
          <h2 id="managed-organization-apps" className="page-section-title">{t("managedApps.catalogTitle")}</h2>
          <p>{t("managedApps.catalogLead")}</p>
          {managed.status === "error" && <p>{t("managedApps.installationsUnknown")}</p>}
          <ul>
            {organizationApps.map((app) => (
              <li key={app.id}>
                {environment === "dev" &&
                  app.appInstanceId &&
                  user.developerSettingsApps?.includes(app.appInstanceId) && (
                    <Link
                      to="/developer/apps/$appInstanceId/settings"
                      params={{ appInstanceId: app.appInstanceId }}
                    >
                      {t("shortcuts.settings")} ·{" "}
                    </Link>
                  )}
                {app.name} · <code>{app.appKey ?? app.id}</code>
                {app.ownerSubject && <> · {app.ownerSubject}</>}
              </li>
            ))}
          </ul>
        </section>
      )}
      {catalog?.apps.length === 0 && (
        <p className="ui-empty-inline">{t("managedApps.catalogEmpty")}</p>
      )}
      {catalog?.nextCursor && (
        <Button disabled={loadingMore} onClick={() => void moreApps()}>
          {t("managedApps.catalogMore")}
        </Button>
      )}
    </>
  );
}
