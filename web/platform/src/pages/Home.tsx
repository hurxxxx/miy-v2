import { useState } from "react";
import { Link, useLocation } from "@tanstack/react-router";
import { ChevronDown, Pencil } from "lucide-react";
import { useTranslation } from "react-i18next";
import { LoadError, StaleNotice } from "../components/LoadState";
import { HomeCards } from "../components/home/HomeCards";
import { MakeApps } from "../components/home/MakeApps";
import { RecentWork } from "../components/home/RecentWork";
import { AppTile } from "../components/home/AppTile";
import { runtimeAvailable, useInstallations } from "../data/installations";
import { useSurface } from "../data/session";
import { usePortalDirectory } from "../layout/portal-directory";
import { currentEnvironment, libraryPath, portalEnvironment } from "../lib/paths";
import { EmptyState, Loading } from "../ui";

export function EditShortcuts() {
  const { t } = useTranslation("portal");
  const { edit } = usePortalDirectory();
  const installs = useInstallations();
  return <button type="button" className="desktop-edit" onClick={edit} disabled={installs.status !== "ready"}>
    <Pencil size={15} aria-hidden />{t("desktop.edit")}
  </button>;
}

/** The apps shown before "more". */
const FIRST_APPS = 8;

export function Home() {
  const { t } = useTranslation("portal");
  const installations = useInstallations();
  const location = useLocation();
  const surface = useSurface();
  const environment = currentEnvironment(location.pathname, portalEnvironment(surface.surface, surface.legacyPortal) ?? "dev");
  const { pinned, items, recent, apps, marks, installations: byApp } = usePortalDirectory();
  const [expanded, setExpanded] = useState(location.hash === "my-shortcuts");
  const refresh = () => void installations.refresh();
  // The person's own order first. In production the other apps follow while few
  // are pinned; a shared test installation never becomes a shortcut by itself.
  const others = environment === "prod" && pinned.length < 5
    ? items.filter(item => !pinned.includes(item) && (!pinned.length || runtimeAvailable(byApp.get(item.id)!)))
    : [];
  const entries = [...pinned, ...others];
  const visible = expanded ? entries : entries.slice(0, FIRST_APPS);

  return (
    <div className="work-home">
      <h1>{t(environment === "prod" ? "desktop.home" : "desktop.devHome")}</h1>
      {installations.items === null ? installations.status === "error"
        ? <LoadError message={t("home.loadFailed")} onRetry={refresh} />
        : <Loading>{t("home.loading")}</Loading>
        : <>
          {installations.status === "error" && <StaleNotice updatedAt={installations.updatedAt} onRetry={refresh} />}
          {apps.length === 0 ? <EmptyState title={t("home.emptyTitle")}>{t("home.emptyHint")}</EmptyState> : <>
            <section id="my-shortcuts" className="home-section" aria-labelledby="my-shortcuts-title">
              <div className="home-section-header">
                <h2 id="my-shortcuts-title">{t("desktop.myApps")}</h2>
                {entries.length > FIRST_APPS && <button type="button" className="desktop-edit" aria-expanded={expanded}
                  aria-controls="shortcuts-list" onClick={() => setExpanded(!expanded)}>
                  {expanded ? t("desktop.collapse") : t("desktop.more", { count: entries.length - FIRST_APPS })}
                  <ChevronDown size={15} aria-hidden />
                </button>}
              </div>
              {visible.length > 0 ? <ul id="shortcuts-list" aria-labelledby="my-shortcuts-title" className="shortcut-grid">
                {visible.map(item => <AppTile key={item.id} item={item} />)}
              </ul> : <Link to={libraryPath(environment) as "/"} className="ui-button ui-button-secondary">{t("desktop.pick")}</Link>}
            </section>
            <div className="home-overview">
              <HomeCards key={environment} apps={apps} exclude={recent?.coveredHomeCards} />
              <RecentWork apps={apps} page={recent} marks={marks} />
            </div>
          </>}
          {surface.surface === "portal" && environment === "prod" && <MakeApps />}
        </>}
    </div>
  );
}
