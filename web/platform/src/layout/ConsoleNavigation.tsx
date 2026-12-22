import { SiteMark } from "@miy/site-brand";
import { Fragment } from "react";
import { Link, useLocation } from "@tanstack/react-router";
import { ChevronRight, KeyRound, LayoutGrid, Search, SquareTerminal } from "lucide-react";
import { useTranslation } from "react-i18next";
import { NewTabLink } from "../components/NewTabLink";
import { useSurface } from "../data/session";
import { environmentPath, pathEnvironment, surfaceUrl } from "../lib/paths";
import { adminSection, adminSections } from "./admin-sections";

export function ConsoleNavigation({ site }: { site: string }) {
  const { t } = useTranslation(["console", "portal"]);
  const { pathname } = useLocation();
  const { portalOrigin } = useSurface();
  const environment = pathEnvironment(pathname);
  const active = environment ? null : adminSection(pathname).id;
  return <>
    <Link to="/admin" className="console-brand" aria-label={t("admin.title")} activeProps={{ "aria-current": undefined }}>
      <strong title={site}><SiteMark dark /></strong><span>Console</span>
    </Link>
    <nav aria-label={t("admin.title")} className="console-sections">
      {adminSections.map(({ id, to, icon: Icon, group }, index) => (
        <Fragment key={id}>
          {group && group !== adminSections[index - 1]?.group && <p>{t(`navigation.categories.${group}`)}</p>}
          <Link to={to} aria-current={id === active ? "page" : undefined}
            activeOptions={{ exact: id === "overview", includeSearch: false }}>
            <Icon size={17} aria-hidden />{t(`navigation.sections.${id}`)}
          </Link>
          {id === "apps" && <div className="console-environments">
            {(["dev", "prod"] as const).map(env => <Link key={env} to={environmentPath(env) as "/"}
              aria-current={environment === env ? "page" : undefined} activeOptions={{ exact: true }}>
              <span aria-hidden className={"console-env-dot env-" + env} />
              {t(`portal:shell.environments.${env}`)}
            </Link>)}
          </div>}
        </Fragment>
      ))}
    </nav>
    <nav className="console-shortcuts" aria-label={t("navigation.tools")}>
      <Link to="/cli/sessions"><KeyRound size={16} aria-hidden />{t("portal:shell.myCliSessions")}</Link>
      <Link to="/cli/install"><SquareTerminal size={16} aria-hidden />{t("portal:shell.cliInstall")}</Link>
      <NewTabLink href={surfaceUrl(portalOrigin, environmentPath("prod"))}><LayoutGrid size={16} aria-hidden />{t("portal:shell.portal")}</NewTabLink>
    </nav>
  </>;
}

export function ConsoleHeader({ shortcut, open }: { shortcut: string; open: () => void }) {
  const { t } = useTranslation(["console", "portal"]);
  const { pathname, search } = useLocation();
  const section = adminSection(pathname);
  const target = pathEnvironment(pathname);
  const scope = target || (section.id === "deployments" ? "prod" :
    section.id === "apps" && pathname.startsWith("/admin/apps/") &&
    (search.environment === "prod" || search.environment === "dev") ? search.environment : null);
  return <>
    <nav className="console-breadcrumb" aria-label={t("navigation.location")}>
      <Link to="/admin">{t("portal:shell.console")}</Link><ChevronRight size={14} aria-hidden />
      <span>{target ? t("portal:managedApps.title") : t(`navigation.sections.${section.id}`)}</span>
      {scope && <span className={"console-scope is-" + scope}>{t(`portal:shell.environments.${scope}`)}</span>}
    </nav>
    <button type="button" className="portal-search-trigger" aria-keyshortcuts="Control+k Meta+k" onClick={open}>
      <Search size={17} aria-hidden /><span>{t("navigation.find")}</span><kbd aria-hidden>{shortcut}</kbd>
    </button>
  </>;
}
