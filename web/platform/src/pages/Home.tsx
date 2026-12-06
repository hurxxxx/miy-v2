import { ShortcutButton } from "../components/ShortcutButton";
import { RecentWork, useRecentWork } from "../components/home/RecentWork";
import { NewTabLink } from "../components/NewTabLink";
import { useTabPath } from "../app/tab-paths";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { Link, useLocation } from "@tanstack/react-router";
import { Plus, Settings2 } from "lucide-react";
import type { Installation } from "@miy/sdk";
import { installationsIn, runtimeAvailable, useInstallations } from "../data/installations";
import { currentEnvironment, developerSettingsUrl, portalEnvironment } from "../lib/paths";
import { useSurface, useUser } from "../data/session";
import { LoadError, StaleNotice } from "../components/LoadState";
import { HomeCards } from "../components/home/HomeCards";
import { appIconKey, AppMark, Button, EmptyState, Loading, monograms } from "../ui";

/** Opens the all-apps launcher (layout/useAppBarController). */
export const OPEN_APP_LIBRARY_EVENT = "miy:open-app-library";
/** Opens the shortcut editor (layout/useAppBarController). */
export const EDIT_SHORTCUTS_EVENT = "miy:edit-shortcuts";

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
  const recent = useRecentWork();
  const byId = new Map(apps.map((app) => [app.appId, app]));
  const pinned = (user.preferences?.pinnedApps ?? []).flatMap((id) => byId.get(id) ?? []);
  const marks = useMemo(() => monograms(apps.map((a) => ({ key: a.id, name: a.name }))), [apps]);
  const names = new Set<string>(),
    duplicates = new Set<string>();
  for (const app of apps) {
    if (names.has(app.name)) duplicates.add(app.name);
    names.add(app.name);
  }
  const openLibrary = () => window.dispatchEvent(new Event(OPEN_APP_LIBRARY_EVENT));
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
      ) : apps.length === 0 ? (
        <>
          {installations.status === "error" && (
            <StaleNotice updatedAt={installations.updatedAt} onRetry={refresh} />
          )}
          <EmptyState title={t("home.emptyTitle")}>{t("home.emptyHint")}</EmptyState>
        </>
      ) : (
        <>
          {installations.status === "error" && (
            <StaleNotice updatedAt={installations.updatedAt} onRetry={refresh} />
          )}
          <section id="my-shortcuts" className="home-section" aria-labelledby="my-shortcuts-title">
            <div className="home-section-header">
              <div>
                <h2 id="my-shortcuts-title">{t("shortcuts.title")}</h2>
                <p>{t("shortcuts.lead")}</p>
              </div>
              <div className="home-section-actions">
                {pinned.length > 1 && (
                  <Button size="sm" variant="ghost" disabled={installations.status !== "ready"} onClick={() => window.dispatchEvent(new Event(EDIT_SHORTCUTS_EVENT))}>
                    {t("shortcuts.edit")}
                  </Button>
                )}
                <Button size="sm" variant="secondary" onClick={openLibrary}>
                  {t("shortcuts.allApps", { count: apps.length })}
                </Button>
              </div>
            </div>
            {pinned.length === 0 && <p className="home-empty-hint">{t("shortcuts.empty")}</p>}
            <ul className="shortcut-grid">
              {pinned.map((app) => (
                <ShortcutTile
                  key={app.id}
                  app={app}
                  showIdentity={duplicates.has(app.name)}
                  mark={marks.get(app.id) ?? "?"}
                  environment={environment}
                />
              ))}
              <li className="shortcut-tile">
                <button type="button" className="shortcut-tile-link shortcut-tile-add" onClick={openLibrary}>
                  <span className="shortcut-add-mark" aria-hidden="true">
                    <Plus size={20} />
                  </span>
                  <span className="shortcut-tile-name">{t("shortcuts.browse")}</span>
                </button>
              </li>
            </ul>
          </section>
          <RecentWork apps={apps} page={recent} marks={marks} />
          <HomeCards key={environment} apps={apps} exclude={recent?.coveredHomeCards} />
        </>
      )}
    </>
  );
}

function ShortcutTile({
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
  const openable = runtimeAvailable(a);
  const meta = !openable
    ? t("home.unavailable")
    : showIdentity
      ? [a.appKey ?? a.appId, a.ownerSubject].filter(Boolean).join(" · ")
      : environment === "dev" && a.devVisibility
        ? t(a.devVisibility === "shared" ? "home.sharedDevApp" : "home.privateDevApp")
        : null;
  const body = (
    <>
      <AppMark size="lg" mark={mark} iconKey={appIconKey(a)} colorKey={a.appId} />
      <span className="shortcut-tile-name">{a.name}</span>
      {meta && <span className="shortcut-tile-meta">{meta}</span>}
    </>
  );
  return (
    <li className={openable ? "shortcut-tile" : "shortcut-tile shortcut-tile-unavailable"}>
      {openable ? (
        <Link className="shortcut-tile-link" to={href as "/"} aria-label={t("home.openApp", { name: a.name })}>
          {body}
        </Link>
      ) : (
        <div className="shortcut-tile-link">{body}</div>
      )}
      <div className="shortcut-tile-actions">
        {settingsUrl && (
          <NewTabLink className="shortcut-icon-link" href={settingsUrl} aria-label={t("shortcuts.settingsFor", { name: a.name })}>
            <Settings2 size={15} aria-hidden="true" />
          </NewTabLink>
        )}
        <ShortcutButton appId={a.appId} title={a.name} />
      </div>
    </li>
  );
}
