import { useState, type CSSProperties } from "react";
import { Link, useLocation } from "@tanstack/react-router";
import { ChevronDown, ChevronRight, Pencil, Plus, Star } from "lucide-react";
import { useTranslation } from "react-i18next";
import { LoadError, StaleNotice } from "../components/LoadState";
import { HomeCards } from "../components/home/HomeCards";
import { RecentWork } from "../components/home/RecentWork";
import { AppTile } from "../components/home/AppTile";
import { runtimeAvailable, useInstallations } from "../data/installations";
import { currentSettings } from "../data/display-settings-store";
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

export function Home() {
  const { t, i18n } = useTranslation("portal");
  const installations = useInstallations();
  const location = useLocation();
  const surface = useSurface();
  const environment = currentEnvironment(location.pathname, portalEnvironment(surface.surface, surface.legacyPortal) ?? "dev");
  const { pinned, items, recent, edit, browse, apps, marks, installations: byApp } = usePortalDirectory();
  const [expanded, setExpanded] = useState(location.hash === "my-shortcuts");
  const refresh = () => void installations.refresh();
  // Never promote a shared test installation into a user's shortcuts. On the
  // first visit to production, offer the visible apps without saving any pins.
  const suggestions = !pinned.length && environment === "prod";
  const entries = suggestions ? items : pinned;
  const visible = expanded ? entries : entries.slice(0, 6);
  const noPins = pinned.length === 0;
  // A small production catalog fits in one row. Keep the app choices
  // separate from the user's saved order, even if only one app is pinned.
  const others = environment === "prod" && !noPins && items.length <= 6 && pinned.length < 5
    ? items.filter(item => !pinned.includes(item) && runtimeAvailable(byApp.get(item.id)!))
    : [];
  const library = libraryPath(environment);
  const today = new Intl.DateTimeFormat(i18n.language, { month: "long", day: "numeric", weekday: "long", timeZone: currentSettings().timeZone }).format(new Date());

  const actions = (
    <div className="home-section-actions">
      {entries.length > 6 && <button type="button" aria-expanded={expanded} aria-controls="shortcuts-list"
        onClick={() => setExpanded(!expanded)}>
        {expanded ? t("desktop.collapse") : t("desktop.more", { count: entries.length - 6 })}
        <ChevronDown size={15} aria-hidden />
      </button>}
      <Link to={library as "/"}>{t("shortcuts.allApps", { count: apps.length })}<ChevronRight size={16} aria-hidden /></Link>
      <button type="button" aria-label={t("shortcuts.browse")} title={t("shortcuts.browse")}
        onClick={browse}><Plus size={17} aria-hidden /></button>
    </div>
  );

  return (
    <div className="work-home">
      <div className="desktop-title">
        <h1>{t(environment === "prod" ? "desktop.home" : "desktop.devHome")}</h1>
        <time>{today}</time>
        {!!apps.length && <EditShortcuts />}
      </div>
      {installations.items === null ? installations.status === "error"
        ? <LoadError message={t("home.loadFailed")} onRetry={refresh} />
        : <Loading>{t("home.loading")}</Loading>
        : <>
          {installations.status === "error" && <StaleNotice updatedAt={installations.updatedAt} onRetry={refresh} />}
          {apps.length === 0 ? <EmptyState title={t("home.emptyTitle")}>{t("home.emptyHint")}</EmptyState> : <>
            <section id="my-shortcuts" className="home-section" aria-labelledby="my-shortcuts-title">
              <div className={others.length ? "home-split" : undefined}
                style={others.length ? { "--pinned": pinned.length, "--slots": Math.max(5, visible.length + others.length) } as CSSProperties : undefined}>
                <div>
                  <div className="home-section-header">
                    <h2 id="my-shortcuts-title">
                      {t(suggestions ? "desktop.available" : "shortcuts.title")}
                      <span className="portal-count">{entries.length}</span>
                    </h2>
                    {others.length === 0 && actions}
                  </div>
                  {visible.length > 0 && <ul id="shortcuts-list" aria-labelledby="my-shortcuts-title" className="shortcut-grid">
                    {visible.map(item => <AppTile key={item.id} item={item} />)}
                  </ul>}
                </div>
                {others.length > 0 && <div>
                  <div className="home-section-header">
                    <h2 id="other-apps-title">{t("desktop.moreApps")}</h2>
                    {actions}
                  </div>
                  <ul className="shortcut-grid" aria-labelledby="other-apps-title">
                    {others.map(item => <AppTile key={item.id} item={item} />)}
                  </ul>
                </div>}
              </div>
              {noPins && <div className="home-welcome">
                <div><h3>{t("desktop.welcome")}</h3><p>{t("desktop.welcomeHint")}</p></div>
                <button type="button" onClick={edit} disabled={installations.status !== "ready"}>
                  <Star size={16} aria-hidden />{t("desktop.choose")}
                </button>
              </div>}
            </section>
            <div className="home-overview">
              <HomeCards key={environment} apps={apps} exclude={recent?.coveredHomeCards} />
              <RecentWork apps={apps} page={recent} marks={marks} />
            </div>
          </>}
        </>}
    </div>
  );
}
