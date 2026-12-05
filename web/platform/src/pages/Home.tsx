import { ShortcutButton } from "../components/ShortcutButton";
import { RecentWork } from "../components/home/RecentWork";
import { useTabPath } from "../app/tab-paths";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { Link, useLocation } from "@tanstack/react-router";
import type { Installation } from "@miy/sdk";
import { installationsIn, useInstallations } from "../data/installations";
import { currentEnvironment, developerSettingsUrl, portalEnvironment } from "../lib/paths";
import { useSurface, useUser } from "../data/session";
import { LoadError, StaleNotice } from "../components/LoadState";
import { HomeCards } from "../components/home/HomeCards";
import { appIconKey, AppMark, EmptyState, Loading, Panel, monograms } from "../ui";

export function Home() {
  const { t } = useTranslation("portal");
  const installations = useInstallations();
  const location = useLocation();
  const surface = useSurface();
  const environment = currentEnvironment(
    location.pathname,
    portalEnvironment(surface.surface, surface.legacyPortal) ?? "dev",
  );
  const refresh = () => void installations.refresh();
  const apps = installationsIn(installations.items, environment);
  const user = useUser();
  const byId = new Map(apps.map((app) => [app.appId, app]));
  const pinned = (user.preferences?.pinnedApps ?? []).flatMap((id) => byId.get(id) ?? []);
  const marks = useMemo(() => monograms(apps.map((a) => ({ key: a.id, name: a.name }))), [apps]);
  const names = new Set<string>(),
    duplicates = new Set<string>();
  for (const app of apps) {
    if (names.has(app.name)) duplicates.add(app.name);
    names.add(app.name);
  }
  return (
    <>
      <div className="page-header">
        <div>
          <h1>{t(environment === "prod" ? "home.prodApps" : "home.devApps")}</h1>
        </div>
      </div>
      {installations.items === null ? (
        installations.status === "error" ? (
          <LoadError message={t("home.loadFailed")} onRetry={refresh} />
        ) : (
          <Loading>{t("home.loading")}</Loading>
        )
      ) : (
        <>
          {installations.status === "error" && (
            <StaleNotice updatedAt={installations.updatedAt} onRetry={refresh} />
          )}
          <section id="my-shortcuts">
            <div className="home-shortcuts-heading">
              <h2>{t("shortcuts.title")}</h2>
              <button
                className="ui-button"
                onClick={() => window.dispatchEvent(new Event("miy:open-app-library"))}
              >
                {t("shortcuts.browse")}
              </button>
            </div>
            {pinned.length === 0 && <p>{t("shortcuts.empty")}</p>}
            <div className="card-grid">
              {pinned.map((app) => (
                <AppCard
                  key={app.id}
                  app={app}
                  showIdentity={duplicates.has(app.name)}
                  mark={marks.get(app.id) ?? "?"}
                  environment={environment}
                />
              ))}
            </div>
          </section>
          {apps.length > 0 ? (
            <>
              <RecentWork key={environment + user.id} apps={apps} />
              <HomeCards key={environment} apps={apps} />
            </>
          ) : (
            <EmptyState title={t("home.emptyTitle")}>{t("home.emptyHint")}</EmptyState>
          )}
        </>
      )}
    </>
  );
}

function AppCard({
  app: a,
  mark,
  showIdentity,
  environment,
}: {
  app: Installation;
  mark: string;
  showIdentity: boolean;
  environment: string;
}) {
  const { t } = useTranslation("portal");
  const user = useUser();
  const settingsUrl = environment === "dev" ? developerSettingsUrl(user, a.appInstanceId) : undefined;
  const href = useTabPath(environment, a);
  const openable = a.kind !== "docker_app" || a.runtimeStatus === "running";
  return (
    <Panel
      className="app-card"
      actions={<ShortcutButton appId={a.appId} title={a.name} />}
      title={
        <span className="app-card-title">
          <AppMark mark={mark} iconKey={appIconKey(a)} colorKey={a.appId} />
          <span>{a.name}</span>
        </span>
      }
    >
      {environment === "dev" && a.devVisibility && (
        <p>{t(a.devVisibility === "shared" ? "home.sharedDevApp" : "home.privateDevApp")}</p>
      )}
      {showIdentity && (
        <p>
          <code>{a.appKey ?? a.appId}</code>
          {a.ownerSubject && <> · {a.ownerSubject}</>}
        </p>
      )}
      {openable && (
        <Link className="app-card-open" to={href as "/"}>
          {t("home.open")}
        </Link>
      )}
      {settingsUrl && <a href={settingsUrl}>{t("shortcuts.settings")}</a>}
      {!openable && <p>{t("home.unavailable")}</p>}
    </Panel>
  );
}
