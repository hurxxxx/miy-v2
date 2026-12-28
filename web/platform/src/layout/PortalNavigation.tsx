import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { Link, useLocation } from "@tanstack/react-router";
import { BookOpen, ChevronDown, Ellipsis, Layers, LayoutGrid, LogOut, Search, Settings, SquareTerminal, UserRound } from "lucide-react";
import { useTranslation } from "react-i18next";
import { NewTabLink } from "../components/NewTabLink";
import { useSurface, useUser } from "../data/session";
import { consoleEntryPath, environmentOrigin, environmentPath, isAdminPath, libraryPath, surfaceUrl, type Environment } from "../lib/paths";
import { WorkspaceLauncher, type useWorkspaces } from "../pages/WorkspaceLauncher";

function Disclosure({ label, name, button, children }: {
  label: string; name: string; button: ReactNode; children: ReactNode;
}) {
  const id = useId();
  const container = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const { pathname } = useLocation();
  useEffect(() => setOpen(false), [pathname]);
  useEffect(() => {
    if (!open) return;
    function away(event: Event) {
      if (!container.current?.contains(event.target as Node)) setOpen(false);
    }
    function escape(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      setOpen(false);
      trigger.current?.focus();
    }
    document.addEventListener("pointerdown", away);
    document.addEventListener("focusin", away);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", away);
      document.removeEventListener("focusin", away);
      document.removeEventListener("keydown", escape);
    };
  }, [open]);
  return (
    <div className={"portal-menu " + name} ref={container}>
      <button ref={trigger} type="button" className="portal-menu-button" aria-expanded={open} aria-label={label}
        title={label} aria-controls={open ? id : undefined} onClick={() => setOpen(!open)}>{button}</button>
      {open && <div id={id} className="portal-menu-surface" onClick={event => {
        const action = (event.target as Element).closest("a,button");
        if (!action) return;
        setOpen(false);
        // Button commands can be cancelled without navigating. Their focused
        // menu item is about to unmount, so leave a keyboard target behind.
        if (action instanceof HTMLButtonElement) trigger.current?.focus({ preventScroll: true });
      }}>{children}</div>}
    </div>
  );
}

export function AccountMenu({ environment, compact, destinations, onSignOut, signingOut }: {
  onSignOut: () => void; signingOut: boolean;
  environment: Environment; compact: boolean; destinations: ReturnType<typeof useWorkspaces>;
}) {
  const { t } = useTranslation("portal");
  const options = useSurface();
  const user = useUser();
  const workspaces = destinations.access || destinations.failed;
  const initial = Array.from(user.name.trim())[0]?.toUpperCase();
  return <>
    {!compact && workspaces && (
      <Disclosure label={t("workspaceLauncher.navLabel")} name="workspace-switcher"
        button={<><Layers size={17} aria-hidden /><span>{t("workspaceLauncher.navLabel")}</span><ChevronDown size={14} aria-hidden /></>}>
        <WorkspaceLauncher {...destinations} />
      </Disclosure>
    )}
    <Disclosure label={t("desktop.account", { name: user.name })} name="portal-account"
      button={compact ? <Ellipsis size={19} aria-hidden /> : <>
        <span className="portal-avatar" aria-hidden data-initial={initial}>{!initial && <UserRound size={15} />}</span>
        <span className="account-name">{user.name}</span><ChevronDown size={15} aria-hidden />
      </>}>
      <div className="portal-account-label">{user.name}</div>
      {compact && workspaces && <WorkspaceLauncher {...destinations} />}
      {compact && destinations.access?.console === "admin" && <Link to="/materials"><BookOpen aria-hidden />{t("materials.title")}</Link>}
      <Link to="/settings"><UserRound aria-hidden />{t("shell.mySettings")}</Link>
      {options.surface === "console" ? (
        <NewTabLink href={surfaceUrl(environmentOrigin(options, environment), environmentPath(environment))}>
          <LayoutGrid aria-hidden />{t("shell.portal")}
        </NewTabLink>
      ) : <NewTabLink href={surfaceUrl(options.consoleOrigin, consoleEntryPath(user.canManageConsole, destinations.access?.console === "admin", environment))}
        aria-label={t(user.canManageConsole ? "shell.console" : "shell.myCliSessions")}>
        <Settings aria-hidden />{t(user.canManageConsole ? "shell.console" : "shell.myCliSessions")}
      </NewTabLink>}
      <Link to="/cli/install"><SquareTerminal aria-hidden />{t("shell.cliInstall")}</Link>
      <button type="button" disabled={signingOut} onClick={onSignOut}><LogOut aria-hidden />{t("shell.signOut")}</button>
    </Disclosure>
  </>;
}

export function LibraryLink({ environment, count, inApp = false }: { environment: string; count: number; inApp?: boolean }) {
  const { t } = useTranslation("portal");
  return <Link to={libraryPath(environment) as "/"} className="portal-library-link"
    activeOptions={{ exact: true }} title={t("shortcuts.allApps", { count })}>
    {inApp && <LayoutGrid size={15} aria-hidden />}<span>{t("desktop.library")}</span><span className="portal-count">{count}</span>
  </Link>;
}

export function DesktopNavigation({ environment, count, home, badge, openPalette, materials }: {
  materials: boolean;
  environment: string; count: number; home: boolean; badge: ReactNode; openPalette: () => void;
}) {
  const { t } = useTranslation("portal");
  const { pathname } = useLocation();
  const { admin } = useUser();
  const isConsole = useSurface().surface === "console";
  const search = t(isConsole ? "commandPalette.search" : "desktop.search");
  const shortcut = /Mac/.test(navigator.platform) ? "⌘ K" : "Ctrl K";
  return <>
    {badge}
    <nav aria-label={t(isConsole ? "shell.console" : environment === "prod" ? "surfaces.portal" : "surfaces.dev_portal")} className="portal-page-nav">
      <Link to={environmentPath(environment) as "/"} activeOptions={{ exact: true }} aria-current={home ? "page" : undefined}>
        {t("shell.home")}
      </Link>
      {isConsole ? <>
        {admin && <Link to="/admin" aria-current={isAdminPath(pathname) ? "page" : undefined}>
          {t("shell.administrationShort")}
        </Link>}
        <Link to="/cli/sessions">{t("shell.myCliSessions")}</Link>
      </> : <LibraryLink environment={environment} count={count} />}
      {materials && <Link to="/materials">{t("materials.title")}</Link>}
    </nav>
    <button type="button" className="portal-search-trigger" title={search + " " + shortcut} aria-keyshortcuts="Control+k Meta+k" onClick={openPalette}>
      <Search size={18} aria-hidden /><span>{search}</span>
      <kbd aria-hidden>{shortcut}</kbd>
    </button>
  </>;
}
