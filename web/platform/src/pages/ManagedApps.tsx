import { useContext, useId, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ChevronDown } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Link, useLocation } from "@tanstack/react-router";
import { ListSearch, matchesQuery, useConsolePage } from "../components/ConsoleList";
import { useConsoleCatalog } from "../data/admin-apps";
import { distributionLabelKeys, useManagedInstallations, type ManagedInstallation } from "../data/installations";
import { useUser } from "../data/session";
import { currentEnvironment } from "../lib/paths";
import { LoadError, StaleNotice } from "../components/LoadState";
import { PortalAppLinks } from "../components/PortalAppLinks";
import { DevJobs } from "../components/DevJobs";
import { PromotionHistory } from "../deployments/PromotionHistory";
import { ReviewLink } from "../deployments/ReviewLink";
import { RecordAcceptance } from "../deployments/Acceptance";
import { ReviewReturn } from "../deployments/review-focus";
import { AssignedReviews } from "../deployments/AssignedReviews";
import { hasDevelopmentInstall, testable } from "../deployments/releases";
import { RuntimeControls } from "../components/RuntimeControls";
import { MigrationDiagnostic, RuntimeHealth } from "../components/RuntimeHealth";
import {
  AppMark,
  Badge,
  Button,
  Loading,
  Panel,
  appIconKey,
  monograms,
} from "../ui";
import "../styles/managed-apps.css";

// An administrator may promote the same build again outside this request.
// Never infer the running version from the result of the reviewed job.
function RequestOutcome({ app, runningVersion }: { app: ManagedInstallation; runningVersion?: string }) {
  const { t } = useTranslation("deployments");
  const result = app.promotionOutcome;
  if (!result || result.releaseId !== app.releaseId) return null;
  const label = t("submission.outcome." + result.status,
    { defaultValue: t("submission.outcome.unknown"), version: app.version });
  return (
    <div role="status" className="managed-review-notice">
      <strong>{t("submission.latestResult", { result: label })}</strong>
      {result.status === "failed" && <MigrationDiagnostic failure={result.migrationFailure} />}
      {runningVersion
        ? <p>{t("submission.runningVersion", { version: runningVersion })}</p>
        : <p>{t("submission.requestScope")}</p>}
    </div>
  );
}

export function ManagedApps() {
  const { t } = useTranslation("portal");
  const user = useUser();
  const managed = useManagedInstallations();
  const environment = currentEnvironment(useLocation().pathname);
  const heading = useRef<HTMLHeadingElement>(null);
  const returnToReview = useContext(ReviewReturn);
  useLayoutEffect(() => {
    if (!returnToReview?.current && document.activeElement === document.body) heading.current?.focus({ preventScroll: true });
  }, [environment, returnToReview]);
  const { data: catalog, error: catalogError, refresh: loadCatalog } = useConsoleCatalog();
  const [view, show] = useState<"installed" | "official" | "organization">("installed");
  const [query, search] = useState("");
  const [state, setState] = useState("");
  const environmentInstallations = (managed.items ?? []).filter(
    (app) => app.environment === environment,
  );
  const apps = environmentInstallations.filter((app) => app.runtimeStatus !== "removed");
  const matches = matchesQuery(query);
  const filtered = user.admin ? apps.filter(app =>
    matches(app.name, app.appId, app.appInstanceId, app.appKey, app.ownerSubject) &&
    (!state || (state === "attention"
      ? ["recovery_required", "failed"].includes(app.runtimeStatus) ||
        ["degraded", "unhealthy"].includes(app.health?.status ?? "") ||
        app.lastOperation?.status === "failed" ||
        (app.desiredState === "running" && app.runtimeStatus === "stopped")
      : app.runtimeStatus === state)),
  ) : apps;
  const { rows, pager } = useConsolePage(filtered, JSON.stringify([environment, query, state]), { limit: 12 });
  const candidates = new Map((managed.items ?? []).filter(hasDevelopmentInstall)
    .map(app => [app.appInstanceId, app.releaseId]));
  const runningVersions = new Map((managed.status === "ready" ? managed.items ?? [] : [])
    .filter(app => app.environment === "prod" && app.canManage && app.runtimeStatus === "running" && app.dbStatus === "ready")
    .map(app => [app.appId, app.version]));
  const installedIds = new Set(apps.map((app) => app.appId));
  const removedIds = new Set(environmentInstallations
    .filter((app) => app.runtimeStatus === "removed").map((app) => app.appId));
  const officialApps = catalog?.filter(
    (app) => app.distribution === "default_official" || app.distribution === "optional_official",
  );
  const organizationApps = catalog?.filter(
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
        <h1 tabIndex={-1} ref={heading}>{t("managedApps.title")}</h1>
        {user.admin && <Link className="ui-button ui-button-sm ui-button-secondary" to="/admin/deployments">
          {t("console:overview.reviewReleases")}
        </Link>}
      </div>
      {environment === "dev" && !user.admin && user.canManageConsole &&
        <Link className="ui-button ui-button-sm ui-button-secondary" to="/environments/$environment" params={{ environment: "prod" }}>
          {t("deployments:assigned.goToReviews")}
        </Link>}
      {environment === "prod" && !user.admin && <AssignedReviews />}
      {user.admin && <nav className="admin-views" aria-label={t("managedApps.title")}>
        {([
          ["installed", t("console:apps.installed"), managed.items ? apps.length : null],
          ["official", t("managedApps.officialTitle"), officialApps?.length],
          ["organization", t("console:apps.organizationList"), organizationApps?.length],
        ] as const).map(([key, name, count]) => (
          <button type="button" key={key} aria-pressed={view === key} data-selected={view === key} onClick={() => show(key)}>
            {name}{count != null && <Badge>{count}</Badge>}
          </button>
        ))}
      </nav>}
      {view === "installed" && environment === "dev" && <DevJobs csrf={user.csrf} />}
      {catalogError && (
        <LoadError
          message={t("managedApps.catalogLoadFailed")}
          onRetry={() => void loadCatalog()}
        />
      )}
      {!catalog && !catalogError && <Loading />}
      {view === "installed" && <section className="managed-apps-section" aria-labelledby="managed-installations">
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
            {user.admin && apps.length > 0 && <div className="console-filters">
              <ListSearch value={query} onChange={search} label={t("console:apps.filterInstalled")} />
              <select aria-label={t("console:apps.runtimeFilter")} value={state} onChange={event => setState(event.target.value)}>
                {(["all", "attention", "running", "stopped"] as const).map(value =>
                  <option key={value} value={value === "all" ? "" : value}>{t(`console:apps.runtimeStates.${value}`)}</option>)}
              </select>
              <span className="console-result-count" data-page-start tabIndex={-1} aria-live="polite">
                {t("console:lists.results", { shown: filtered.length, total: apps.length })}
              </span>
              {(query || state) && <Button size="sm" variant="ghost" onClick={() => { search(""); setState(""); }}>{t("console:lists.reset")}</Button>}
            </div>}
            {apps.length === 0 ? (
              <p className="managed-apps-empty">{t("managedApps.emptyTitle")}</p>
            ) : !filtered.length ? (
              <p className="managed-apps-empty">{t("console:apps.noMatches")}</p>
            ) : (
              <div className={user.admin ? "managed-inventory" : "card-grid"}>
                {(user.admin ? rows : apps).map((app) => (
                  <Panel
                    key={app.id}
                    className="app-card"
                    title={
                      <span className="app-card-title">
                        <AppMark
                          mark={marks.get(app.id) ?? "?"}
                          colorKey={app.appId}
                          size={user.admin ? "sm" : "md"}
                          iconKey={user.admin ? appIconKey(app) : undefined}
                        />
                        {user.admin && environment !== "invalid" ? (
                          <Link to="/admin/apps/$appId/$tab" params={{ appId: app.appInstanceId ?? app.appId, tab: "runtime" }}
                            search={{ environment }}>{app.name}</Link>
                        ) : <span>{app.name}</span>}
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
                    <RuntimeHealth app={app} />
                    <div className={user.admin ? "managed-links" : undefined}>
                      {environment === "dev" &&
                        app.appInstanceId &&
                        user.developerSettingsApps?.includes(app.appInstanceId) && (
                          <Link
                            to="/developer/apps/$appInstanceId/settings"
                            params={{ appInstanceId: app.appInstanceId }}
                          >
                            <span className="sr-only">{app.name} </span>{t("shortcuts.settings")}
                          </Link>
                        )}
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
                      <PortalAppLinks app={app} primaryClass="app-card-open" label={t("managedApps.openInPortal")}
                        unavailable={t(app.appDisabled ? "managedApps.disabledNotice" : "managedApps.cannotOpen")} />
                    </div>
                    {app.environment === "dev" && app.canManage && app.appInstanceId &&
                      <PromotionHistory key={app.appInstanceId} uuid={app.appInstanceId} name={app.name} stale={managed.status !== "ready"} />}
                    {app.environment === "dev" && app.canManage && (app.promotionRequest || app.promotionRejection) && (
                      <p role="status" className="managed-review-notice">
                        {app.promotionRequest
                          ? t(app.promotionRequest.releaseId === app.releaseId ? "deployments:submission.pending" : "deployments:submission.otherRelease")
                          : t("deployments:submission.rejected", { reason: app.promotionRejection })}
                      </p>
                    )}
                    {app.environment === "dev" && app.canManage && !app.promotionRequest && !app.promotionRejection && (
                      <RequestOutcome app={app} runningVersion={runningVersions.get(app.appId)} />
                    )}
                    {app.kind === "docker_app" && app.canManage && (user.admin ? (
                      <ControlDisclosure name={app.name}>
                        <RuntimeControls app={app} csrf={user.csrf} refresh={refresh} />
                      </ControlDisclosure>
                    ) : <RuntimeControls app={app} csrf={user.csrf} refresh={refresh} />)}
                  </Panel>
                ))}
              </div>
            )}
            {user.admin && pager}
          </>
        )}
      </section>}
      {(!user.admin || view === "official") && !!officialApps?.length && (
        <section className="managed-apps-section" aria-labelledby="managed-official-apps">
          <div className="managed-apps-section-heading">
            <h2 id="managed-official-apps">{t("managedApps.officialTitle")}</h2>
            {user.admin && <p>{t("managedApps.officialGuide")}</p>}
          </div>
          <ul className="managed-official-grid">
            {officialApps.map((app) => (
              <li key={app.id} className="managed-official-app">
                <AppMark size="sm" iconKey={user.admin ? appIconKey({ ...app, appId: app.id }) : undefined} mark={officialMarks.get(app.id) ?? "?"} colorKey={app.id} />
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
      {(!user.admin || view === "organization") && !!organizationApps?.length && (
        <section aria-labelledby="managed-organization-apps">
          <h2 id="managed-organization-apps" className="page-section-title">{t("managedApps.catalogTitle")}</h2>
          <p>{t("managedApps.catalogLead")}</p>
          {managed.status === "error" && <p>{t("managedApps.installationsUnknown")}</p>}
          <ul className="managed-organization-list">
            {organizationApps.map((app) => (
              <li key={app.id}>
                {environment === "dev" &&
                  app.appInstanceId &&
                  user.developerSettingsApps?.includes(app.appInstanceId) && (
                    <>
                      <Link
                        to="/developer/apps/$appInstanceId/settings"
                        params={{ appInstanceId: app.appInstanceId }}
                      >
                        <span className="sr-only">{app.name} </span>{t("shortcuts.settings")}
                      </Link>{" · "}
                    </>
                  )}
                {user.admin && environment !== "invalid" ? (
                  <Link to="/admin/apps/$appId/$tab" params={{ appId: app.appInstanceId ?? app.id, tab: "installations" }}
                    search={{ environment }}>{app.name}</Link>
                ) : app.name} · <code>{app.appKey ?? app.id}</code>
                {app.ownerSubject && <> · {app.ownerSubject}</>}
              </li>
            ))}
          </ul>
        </section>
      )}
      {(!user.admin && catalog?.length === 0 || view === "official" && officialApps?.length === 0 ||
        view === "organization" && organizationApps?.length === 0) && (
        <p className="ui-empty-inline">{t("managedApps.catalogEmpty")}</p>
      )}
    </>
  );
}

function ControlDisclosure({ name, children }: { name: string; children: ReactNode }) {
  const { t } = useTranslation("console");
  const [expanded, setExpanded] = useState(false);
  const id = useId();
  return <>
    <button className="ui-button ui-button-ghost ui-button-sm managed-toggle" type="button"
      aria-description={name} aria-expanded={expanded} aria-controls={id} onClick={() => setExpanded(!expanded)}>
      {t("apps.openControls")}<ChevronDown size={15} aria-hidden />
    </button>
    <div className="managed-controls" hidden={!expanded} id={id}>{children}</div>
  </>;
}
