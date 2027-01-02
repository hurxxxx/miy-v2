import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type SyntheticEvent } from "react";
import { Link, Outlet, useLocation, useNavigate, useRouter } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { InstallationsProvider, editorInterruption, installationsIn, runtimeAvailable, useInstallations } from "../data/installations";
import { useSession, useSurface, type Preferences, type User } from "../data/session";
import { SiteMark, useBrowserTitle, useSiteName } from "../data/site-brand";
import { loginReturnPath, savedLoginReturn, saveLoginReturn, previewReturnPath, currentEnvironment, consoleEntryPath, environmentOrigin, environmentPath, libraryPath, isAccountLinkPath, isAdminPath, isCliApprovalPath, isConsolePath, isAppPath, pathEnvironment, portalEnvironment, surfaceUrl, type Environment } from "../lib/paths";
import { ReviewReturn, ReviewTitle } from "../deployments/review-focus";
import { ProductionNotices } from "../deployments/ProductionNotices";
import { useBrowserSignOut } from "../lib/sign-out";
import { LoadError } from "../components/LoadState";
import { NewTabLink } from "../components/NewTabLink";
import { CommandPalette, useCommandPaletteShortcut } from "../components/CommandPalette";
import { NotificationBell } from "../components/notifications/NotificationBell";
import { PanelMenu } from "../components/panels/PanelMenu";
import { PANEL_MEDIA, SidePanel, panelKey, type OpenPanel } from "../components/panels/SidePanel";
import { leaveMessage, type FrameInput } from "../app/AppFrame";
import { request, UI_CONTRACT } from "@miy/sdk";
import { FocusPage } from "./FocusPage";
import { PreviewLogin } from "../pages/PreviewLogin";
import { Login } from "../pages/Login";
import { Signup } from "../pages/Signup";
import { CliInstall } from "../pages/CliInstall";
import { Join } from "../pages/Join";
import { SwitchUser } from "../pages/SwitchUser";
import { AppMark, Badge, Button, Loading, Notice, Panel } from "../ui";
import { CloseIcon, HomeIcon, MenuIcon, SettingsIcon } from "../ui/icons";
import { ShieldCheck, Expand, KeyRound, LayoutGrid, Minimize2, Maximize2, PanelLeftClose, PanelLeftOpen, Plus, Search, Shrink } from "lucide-react";
import { useAppDisplay } from "./useAppDisplay";
import { AppBarEditor } from "./AppBarEditor";
import { AppBarLauncherMenu, AppLauncherButton } from "./AppBarLauncherMenus";
import { buildCategoryGroups } from "./app-bar-model";
import { adminSection } from "./admin-sections";
import { ConsoleHeader, ConsoleNavigation } from "./ConsoleNavigation";
import { AccountMenu, DesktopNavigation, LibraryLink } from "./PortalNavigation";
import { portalCatalog } from "./portal-catalog";
import { portalCommands } from "./portal-commands";
import { useWorkspaces } from "../pages/WorkspaceLauncher";
import { byInstallation, Directory, type LibraryPlace, type PortalDirectory } from "./portal-directory";
import { useRecentWork } from "../components/home/RecentWork";
import { useAppBarController } from "./useAppBarController";
import { ShortcutButton } from "../components/ShortcutButton";

import { TabPaths } from "../app/tab-paths";
const AppView = lazy(() => import("../app/AppView").then(module => ({ default: module.AppView })));

export function Shell() {
  const { t } = useTranslation("portal");
  const { state, options, retry } = useSession();
  const location = useLocation();
  const router = useRouter();
  // SignedInLayout has the current user's app names. Login and other public
  // pages have no installation list and never put return URLs or codes in a tab.
  const path = location.pathname.replace(/\/+$/, "");
  const approving = options?.surface === "console" && isCliApprovalPath(path);
  const publicTitle = path === "/signup" ? t("signup.title")
    : path === "/join" ? t("join.createTitle")
    : path === "/reset-password" ? t("join.resetTitle")
    : path === "/switch-user" || previewReturnPath(path) ? t("login.title")
    : state.status === "ready" ? (approving ? t("shell.titles.cliApproval") : null)
    : path === "/cli/install" ? t("shell.titles.cliInstall")
    : state.status === "anonymous" ? t("login.title") : "";
  useBrowserTitle(options?.surface, publicTitle);
  const loginResult = location.pathname === "/" ? new URLSearchParams(location.searchStr).get("login") : null;
  const [checkedSso] = useState(() => loginResult === "checked");
  const checkedReturn = loginResult === "checked" && (state.status === "ready" || state.status === "anonymous");
  const resume = options && location.pathname === "/" && (state.status === "ready" || checkedReturn)
    ? loginReturnPath(savedLoginReturn(), window.location.origin, options.surface) : null;
  useEffect(() => {
    if (resume || checkedReturn) {
      saveLoginReturn(null);
      router.history.replace(resume ?? "/");
    }
  }, [resume, checkedReturn, router]);
  if (resume || checkedReturn) return <main className="boot"><Loading /></main>;
  // The end of a user switch runs before any session: it replaces it.
  if (location.pathname === "/switch-user" && options?.surface !== "console") return <SwitchUser />;
  // The installation guide is public; it needs no session. Render it directly:
  // during navigation the router outlet may already hold the next page.
  if (location.pathname === "/cli/install" && state.status !== "ready")
    return (
      <div className="cli-install-public">
        <header className="public-bar">
          <Link to="/" className="brand">
            <SiteMark />
          </Link>
          <Link to="/">{t("shell.backToPlatform")}</Link>
        </header>
        <main>
          <CliInstall />
        </main>
      </div>
    );
  // Invitation and password reset links need no session. They live on the console,
  // next to the sign-in page; a portal sends these paths there like other console
  // pages, without forwarding any input.
  if (options?.surface === "console" && /^\/signup\/?$/.test(location.pathname)) return <Signup />;
  if (options?.surface === "console" && isAccountLinkPath(location.pathname)) return <Join />;
  const ownEnvironment = options ? portalEnvironment(options.surface, options.legacyPortal) : null;
  if (options && options.surface !== "console" && isConsolePath(location.pathname))
    return <SurfaceRedirect href={surfaceUrl(options.consoleOrigin, location.pathname)} label={t("shell.console")} />;
  // Each portal runs one environment. Published CLI links and bookmarks name the
  // other environment's paths on this origin: move them before sign-in or any app
  // import, in the same tab.
  const requested = pathEnvironment(location.pathname);
  if (options && ownEnvironment && requested && requested !== ownEnvironment)
    return (
      <SurfaceRedirect
        href={surfaceUrl(environmentOrigin(options, requested), location.pathname)}
        label={t(requested === "dev" ? "surfaces.dev_portal" : "surfaces.portal")}
      />
    );
  if (options?.surface === "console" && isAppPath(location.pathname))
    return <main className="boot"><Panel title={t("shell.openAppsInPortal")}>
      <p>{t("shell.consoleRunsNoApps")}</p>
      <NewTabLink href={surfaceUrl(environmentOrigin(options, requested ?? "dev"), location.pathname)}>{t("shell.openInPortal")}</NewTabLink>
    </Panel></main>;
  if (state.status === "loading")
    return (
      <main className="boot">
        <Loading />
      </main>
    );
  if (state.status === "error")
    return (
      <FocusPage>
        <LoadError message={t("shell.serverUnreachable")} onRetry={retry} />
      </FocusPage>
    );
  if (state.status === "anonymous") {
    // Nobody is signed in at the identity provider either: open its form at once.
    // A sign-out, an ended session or a failed sign-in stops at this page instead.
    const automatic = !state.ended && !!options?.checkSso && !options.developmentLogin && window.top === window.self;
    return <Login ended={state.ended} redirect={!automatic ? undefined : checkedSso ? "form" : loginResult ? undefined : "check"} />;
  }
  // A person decides on a CLI login here and nothing else.
  if (approving) return <Outlet />;
  const preview = previewReturnPath(location.pathname);
  if (preview && options?.surface === "dev_portal") return <PreviewLogin key={preview + state.user.csrf} id={preview.split("/")[3]} csrf={state.user.csrf} />;
  const productionAdmin = options?.surface === "console" && (
    /^\/admin\/deployments(?:\/|$)/.test(location.pathname) ||
    (location.pathname.startsWith("/admin/apps/") && location.search.environment === "prod")
  );
  const environment = currentEnvironment(location.pathname, productionAdmin ? "prod" : ownEnvironment ?? "dev");
  if (environment === "invalid")
    return (
      <main className="boot">
        <Panel title={t("shell.unknownEnvironment")}>
          <p>{t("shell.useEnvironmentAddress")}</p>
          <Link to={environmentPath(ownEnvironment ?? "dev") as "/"}>
            {t(ownEnvironment === "prod" ? "shell.toProd" : "shell.toDev")}
          </Link>
        </Panel>
      </main>
    );
  return (
    <InstallationsProvider key={state.user.id + ":" + environment}>
      <SignedInLayout user={state.user} environment={environment} />
    </InstallationsProvider>
  );
}

function SurfaceRedirect({ href, label }: { href: string; label: string }) {
  const { t } = useTranslation("portal");
  useEffect(() => { window.location.replace(href); }, [href]);
  // This page replaces itself; the fallback must not open a second tab.
  return <main className="boot"><p>{t("shell.redirecting", { label })} <a href={href}>{t("shell.continue")}</a></p></main>;
}

const ENVIRONMENTS: Environment[] = ["dev", "prod"];
/** Shortcuts shown on the rail; the rest are on the home page. */
const RAIL_SHORTCUTS = 6;

function EnvironmentSwitch({
  environment,
  className,
}: {
  environment: Environment;
  className: string;
}) {
  const { t } = useTranslation("portal");
  return (
    <nav aria-label={t("shell.environment")} className={`env-switch ${className}`}>
      {ENVIRONMENTS.map((id) => (
        <Link
          key={id}
          to={environmentPath(id) as "/"}
          activeOptions={{ exact: true }}
          className={`env-option env-${id}`}
          aria-current={id === environment ? "true" : undefined}
        >
          {t(`shell.environments.${id}`)}
        </Link>
      ))}
    </nav>
  );
}

function RailLink({
  to,
  label,
  short,
  icon,
  active,
  opened,
}: {
  to: string;
  label: string;
  short?: string;
  icon: ReactNode;
  active: boolean;
  opened?: string;
}) {
  // Same-origin navigation stays in this tab (integrated routing). Links to another
  // origin (portal <-> console) use NewTabLink instead.
  return (
    <Link
      to={to as "/"}
      activeOptions={{ exact: true }}
      className="rail-item"
      aria-description={opened}
      aria-label={label}
      aria-current={active ? "page" : undefined}
    >
      <span className="rail-icon">{icon}</span>
      {short && short !== label ? (
        <>
          <span className="rail-label rail-label-short">{short}</span>
          <span className="rail-label rail-label-full">{label}</span>
        </>
      ) : (
        <span className="rail-label">{label}</span>
      )}
    </Link>
  );
}

function pageTitle(t: TFunction<"portal">, pathname: string, environment: Environment, appName?: string, console = false) {
  if (isAdminPath(pathname)) return t("shell.titles.admin");
  if (pathname.split("/")[1] === "materials") return t("materials.title");
  if (pathname === "/cli/apps/new") return t("cliAppRegistration.title");
  if (pathname === "/cli/install") return t("shell.titles.cliInstall");
  if (isCliApprovalPath(pathname)) return t("shell.titles.cliApproval");
  if (pathname === "/cli/sessions") return t("shell.titles.cliSessions");
  if (pathname === "/settings" || pathname.startsWith("/settings/")) return t("shell.titles.settings");
  if (pathname === "/search" && !console) return t("search.title");
  if (appName) return appName;
  if (console) return t("shell.titles.managedApps");
  return t(environment === "prod" ? "shell.titles.prodApps" : "shell.titles.devApps");
}

function SignedInLayout({ user, environment }: { user: User; environment: Environment }) {
  const logout = useBrowserSignOut(user.csrf);
  const { t } = useTranslation("portal");
  const siteName = useSiteName();
  const options = useSurface();
  const isConsole = options.surface === "console";
  const hasEnvironmentSwitch = isConsole || options.legacyPortal;
  const destinations = useWorkspaces();
  const materials = options.surface === "portal" && destinations.access?.console === "admin";
  const [menuOpen, setMenuOpen] = useState(false);
  const [tooltip, setTooltip] = useState<{ text: string; top: number } | null>(null);
  const location = useLocation();
  const installations = useInstallations();
  const [openedPromotion, setOpenedPromotion] = useState<string>();
  const paths = useMemo(() => new Map<string, string>(), []);
  const appHref = useCallback((id: string) => {
    const installed = installations.items?.find(a => a.environment === environment && a.appId === id);
    const base = environmentPath(environment, installed ?? id);
    return paths.get(base) ?? base;
  }, [paths, environment, installations.items]);
  const toggle = useRef<HTMLButtonElement>(null);
  const navigation = useRef<HTMLElement>(null);
  const pathname = location.pathname;
  const parts = pathname.split("/");
  const inspecting = parts[1] === "inspect";
  const activeAppId = inspecting ? installations.items?.find(a => a.id === parts[2] && a.environment === environment && a.canInspect)?.appId
    : parts[1] === "environments" && parts[3] === "apps"
    ? parts[4]
    : parts[1] === "apps" ? parts[2] : parts[1] === "a" ? installations.items?.find(a => "appInstanceId" in a && a.appInstanceId === parts[2] && a.environment === environment)?.appId : undefined;
  useEffect(() => setMenuOpen(false), [pathname]);
  const apps = useMemo(() => installationsIn(installations.items, environment), [installations.items, environment]);
  const catalog = useMemo(() => portalCatalog(isConsole ? [] : apps, user, t), [apps, isConsole, user, t]);
  const appItems = catalog.items;
  const library = useRef<LibraryPlace | null>(null);
  const homeActive = pathname === "/" || pathname === environmentPath(environment);
  const libraryActive = pathname === libraryPath(environment);
  // A palette shortcut can arrive while the tab menu has keyboard focus.
  // Only one modal may own focus and hide the rest of the portal at a time.
  const [popup, setPopup] = useState<"palette" | "tabs" | null>(null);
  const paletteOpen = popup === "palette";
  const [opened, setOpened] = useState<readonly string[]>([]);
  const recent = useRecentWork(!isConsole && (homeActive || libraryActive || paletteOpen));
  const launcher = useAppBarController({
    currentPathname: pathname, user, visibleItems: appItems, catalogReady: installations.status === "ready",
    directoryOpen: !isConsole && (libraryActive || paletteOpen),
  });
  const groups = useMemo(() => buildCategoryGroups({
    categories: launcher.categories.categories ?? [], items: appItems, t: launcher.t,
  }), [launcher.categories.categories, launcher.t, appItems]);
  const directory: PortalDirectory = {
    ...catalog, library, pinned: launcher.pinnedItems, groups, categories: launcher.categories, opened, recent,
    edit: launcher.onOpenEditor, refreshCategories: launcher.refreshCategories,
  };
  // Ctrl/⌘+K: go to an app or a platform page (frames forward the keys).
  const navigate = useNavigate();
  const paletteKey = /Mac/.test(navigator.platform) ? "⌘ K" : "Ctrl K";
  const openPalette = useCallback(() => {
    if (isConsole && document.querySelector('dialog[open], [role="dialog"][data-state="open"]')) return;
    setPopup("palette");
  }, [isConsole]);
  useCommandPaletteShortcut(openPalette);
  const routerHistory = useRouter().history;
  const commands = paletteOpen ? portalCommands({
    directory, t, environment, isConsole, admin: user.admin, materials, appHref,
    go: href => routerHistory.push(href),
  }) : [];
  // Side panels (M5): one secondary frame beside the main one; the address
  // follows the main frame only. Narrow screens open the app instead.
  const { updateUser } = useSession();
  const panels = useMemo<OpenPanel[]>(
    () => (isConsole ? [] : apps.filter(runtimeAvailable).flatMap((app) => (app.panels ?? []).map((panel) => ({ app, panel })))),
    [apps, isConsole],
  );
  const [openPanel, setOpenPanel] = useState<OpenPanel | null>(null);
  const [panelSaving, setPanelSaving] = useState(false);
  const [panelPinFailed, setPanelPinFailed] = useState(false);
  const panelInput = useRef<FrameInput>({ state: "unknown" });
  const mayLeavePanel = () => {
    const message = openPanel ? leaveMessage(panelInput.current) : undefined;
    return !message || window.confirm(message);
  };
  const showPanel = (open: OpenPanel) => {
    if (!window.matchMedia(PANEL_MEDIA).matches) {
      void navigate({ to: `${environmentPath(environment, open.app)}${open.panel.path}` as "/" });
      return;
    }
    const same = openPanel && panelKey(openPanel) === panelKey(open);
    if (!mayLeavePanel()) return;
    setOpenPanel(same ? null : open);
  };
  const closePanel = (force?: boolean) => {
    if (force || mayLeavePanel()) setOpenPanel(null);
  };
  // Unavailable installations cannot stay open. A new release removing the
  // panel declaration must leave an already opened document and its draft intact.
  const panelApp = openPanel && apps.find(app => app.id === openPanel.app.id);
  const interruption = openPanel && panelApp ? editorInterruption(openPanel.app, panelApp) : undefined;
  const keepPanel = !!panelApp && (runtimeAvailable(panelApp) || !!interruption);
  useEffect(() => {
    if (openPanel && installations.items !== null && !keepPanel) setOpenPanel(null);
  }, [installations.items, openPanel, keepPanel]);
  const setPanelPin = async (id: string, pinned: boolean) => {
    setPanelSaving(true);
    setPanelPinFailed(false);
    try {
      updateUser(
        user.csrf,
        await request<{ name: string; preferences: Preferences }>("/api/v1/me/preferences", user.csrf, {
          method: "PATCH",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ panelPin: { id, pinned } }),
        }),
        ["pinnedPanels"],
      );
    } catch {
      setPanelPinFailed(true);
    } finally {
      setPanelSaving(false);
    }
  };
  const launcherOpen = launcher.state.launcherOpen || launcher.state.appBarEditorOpen;
  const launcherOpenRef = useRef(launcherOpen);
  useEffect(() => {
    launcherOpenRef.current = launcherOpen;
  }, [launcherOpen]);
  useEffect(() => {
    if (!menuOpen) return;
    navigation.current?.querySelector<HTMLElement>("a, button")?.focus();
    const onKey = (event: KeyboardEvent) => {
      // Escape closes the launcher first; the drawer stays open behind it.
      if (event.key !== "Escape" || launcherOpenRef.current) return;
      setMenuOpen(false);
      toggle.current?.focus();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [menuOpen]);
  const activeApp = activeAppId ? apps.find((a) => a.appId === activeAppId) : undefined;
  const area = pathEnvironment(pathname);
  const adminDesk = isConsole && user.admin && (pathname === "/" || isAdminPath(pathname) || !!area);
  const heading = adminDesk
    ? area ? t(`shell.environments.${area}`) : t(`console:navigation.sections.${adminSection(pathname).id}`)
    : pathname === "/" && options.workspaceLauncher && options.surface === "portal"
      ? t("workspaceLauncher.title") : pageTitle(t, pathname, environment, activeApp?.name, isConsole);
  const reviewId = isConsole ? pathname.match(/^\/admin\/deployments\/([^/]+)\/?$/)?.[1] : undefined;
  const reviewReturn = useRef<string | null>(null);
  const [reviewLabel, setReviewLabel] = useState<string | null>(null);
  useLayoutEffect(() => {
    if (reviewId) reviewReturn.current = reviewId;
    else if (pathname !== (user.admin ? "/admin/deployments" : "/environments/prod")) reviewReturn.current = null;
  }, [pathname, reviewId, user.admin]);
  useBrowserTitle(options.surface, reviewId ? reviewLabel ?? t("deployments:review")
    : !isConsole && homeActive ? t("shell.home")
    : !isConsole && libraryActive ? t("desktop.library") : heading);
  const display = useAppDisplay(user.id, environment,
    !isConsole && activeApp && (inspecting || (runtimeAvailable(activeApp) && activeApp.ui.contractVersion === UI_CONTRACT)) ? activeApp.id : undefined);
  const fullButton = useRef<HTMLButtonElement>(null);
  const [tabHost, setTabHost] = useState<HTMLDivElement | null>(null);
  const railHidden = display.layout === "hidden";
  const wasFull = useRef(false);
  useLayoutEffect(() => {
    if (wasFull.current && !display.full && !paletteOpen) fullButton.current?.focus({ preventScroll: true });
    wasFull.current = display.full;
  }, [display.full, paletteOpen]);
  const wideLabel = t(display.wide ? "appDisplay.standard" : "appDisplay.wide");
  const railLabel = t(railHidden ? "appDisplay.showRail" : "appDisplay.hideRail");
  // Keep the same keyed links when the selection changes. Pins are registration
  // IDs, while each admitted tab is identified by its installation.
  const shortcuts = launcher.pinnedItems.slice(0, RAIL_SHORTCUTS);
  const running = byInstallation(directory, opened);
  const openIds = new Set(running.map(item => item.id));
  const railItems = [...shortcuts, ...running.filter(item => !shortcuts.some(pin => pin.id === item.id))];
  const railList = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const list = railList.current;
    if (!list || !display.desktop || display.full || railHidden || isConsole) return;
    const reveal = () => {
      const selected = list.querySelector<HTMLElement>('[aria-current="page"]');
      if (!selected) return;
      const bounds = list.getBoundingClientRect();
      const row = selected.getBoundingClientRect();
      if (row.top < bounds.top) list.scrollTop += row.top - bounds.top;
      else if (row.bottom > bounds.bottom) list.scrollTop += row.bottom - bounds.bottom;
    };
    reveal();
    const observer = new ResizeObserver(reveal);
    observer.observe(list);
    return () => observer.disconnect();
  }, [activeAppId, opened, display.desktop, display.full, railHidden, isConsole, user.preferences?.pinnedApps]);
  const desktopPortal = !isConsole && display.desktop;
  const overview = display.desktop && !display.enabled;
  const canSwitch = desktopPortal && !display.full && opened.length >= (overview ? 1 : 2);
  const tabMenuOpen = canSwitch && popup === "tabs";
  useLayoutEffect(() => {
    // History navigation and a removed tab can dismiss the menu without selection.
    setPopup(current => current === "tabs" ? null : current);
  }, [pathname, canSwitch]);
  const switcherHost = desktopPortal && <div className="app-header-tabs" ref={setTabHost} />;
  const tabMenu = canSwitch ? {
    open: tabMenuOpen,
    onOpenChange: (open: boolean) => setPopup(current => open ? "tabs" : current === "tabs" ? null : current),
  } : undefined;
  const switcher = desktopPortal ? { host: tabHost, showTabs: !overview, menu: tabMenu } : undefined;
  const quickLauncher = <AppLauncherButton buttonRef={launcher.launcherButtonRef} onToggle={launcher.onToggleLauncher}
    open={launcher.state.launcherOpen} t={launcher.t} />;
  // The portal's own pages name every destination; beside an app the rail is narrow.
  const labelled = overview && !isConsole;
  const homeLink = <RailLink to={environmentPath(environment)} label={t("shell.home")} icon={<HomeIcon />} active={homeActive} />;
  const makeLink = <RailLink to="/cli/install" label={t("shell.cliInstall")} icon={<Plus size={22} aria-hidden />} active={pathname === "/cli/install"} />;
  const manageName = t(user.canManageConsole ? "shell.console" : "shell.myCliSessions");
  const manageLink = <NewTabLink className="rail-item" aria-label={manageName}
    href={surfaceUrl(options.consoleOrigin, consoleEntryPath(user.canManageConsole, destinations.access?.console === "admin", environment))}>
    <span className="rail-icon"><SettingsIcon /></span>
    <span className="rail-label">{user.canManageConsole ? t("shell.administrationShort") : manageName}</span>
  </NewTabLink>;
  const environmentBadge = <span className={hasEnvironmentSwitch ? "env-badge env-badge-mobile" : "env-badge"}>
    <Badge tone={environment === "prod" ? "warning" : "info"}>{t(`shell.environmentBadges.${environment}`)}</Badge>
  </span>;

  function showTooltip(event: SyntheticEvent<HTMLElement>) {
    const item = (event.target as HTMLElement).closest<HTMLElement>(".rail-item");
    if (!item || window.matchMedia("(max-width: 767px)").matches) return;
    const rect = item.getBoundingClientRect();
    const text = [item.getAttribute("aria-label"), item.getAttribute("aria-description")].filter(Boolean).join(" · ");
    setTooltip({ text, top: rect.top + rect.height / 2 });
  }
  const settingsActive = pathname === "/settings" || pathname.startsWith("/settings/");
  return (
    <Directory.Provider value={directory}>
    <div className={`shell env-is-${environment}${openPanel ? " has-side-panel" : ""}${display.desktop ? " portal-desktop" : ""}${isConsole ? " console-shell" : ""}${adminDesk ? " console-desk" : ""}${overview ? " portal-overview" : ""}${labelled ? " portal-labelled" : ""}${libraryActive ? " portal-library" : ""}`}
      inert={tabMenuOpen || (display.desktop && paletteOpen)}
      data-app-layout={display.full ? "full" : display.enabled ? display.layout : undefined}>
      <a className="skip-link" href="#platform-main">
        {t("shell.skipToContent")}
      </a>
      <aside
        id="platform-navigation"
        ref={navigation}
        className={`rail ${menuOpen ? "navigation-open" : ""}`}
        aria-label={t("shell.platformNavigation")}
        onMouseOver={showTooltip}
        onFocus={showTooltip}
        onMouseLeave={() => setTooltip(null)}
        onBlur={() => setTooltip(null)}
      >
        {adminDesk ? <ConsoleNavigation site={siteName} /> : <>
        <Link to="/" activeOptions={{ exact: true }} className="brand rail-brand" aria-label={t("shell.homeLabel", { site: siteName })} title={siteName}>
          <SiteMark compact />
        </Link>
        {hasEnvironmentSwitch && <EnvironmentSwitch environment={environment} className="env-switch-drawer" />}
        {labelled && <nav aria-label={t("shell.platform")} className="rail-section rail-main">
          {homeLink}
          <RailLink to={libraryPath(environment)} label={t("desktop.library")} icon={<LayoutGrid size={22} aria-hidden />} active={libraryActive} />
          {makeLink}
          {manageLink}
        </nav>}
        <nav aria-label={t("shell.apps")} className="rail-section rail-apps">
          {!labelled && homeLink}
          {!isConsole && !labelled && !railHidden && quickLauncher}
          <div className="rail-links" ref={railList} onScroll={() => setTooltip(null)}>
            {railItems.map(item => (
              <RailLink
                key={item.id}
                to={appHref(item.id)}
                label={item.title}
                icon={<AppMark iconKey={item.iconKey} mark={item.mark} colorKey={item.id} />}
                opened={openIds.has(item.id) ? t("desktop.open") : undefined}
                active={item.id === activeAppId}
              />
            ))}
            {launcher.pinnedItems.length > RAIL_SHORTCUTS && (
              <Link className="rail-item" to={environmentPath(environment) as "/"} hash="my-shortcuts" aria-label={t("shortcuts.more")}>
                <span className="rail-icon" aria-hidden>
                  …
                </span>
                <span className="rail-label">{t("shortcuts.more")}</span>
              </Link>
            )}
            {!isConsole && installations.items === null && (
              <p className="rail-note">
                {t(installations.status === "error" ? "shell.appsLoadFailed" : "shell.appsLoading")}
              </p>
            )}
          </div>
        </nav>
        {!labelled && <nav aria-label={t("shell.platform")} className="rail-section rail-platform">
          {isConsole && user.admin && (
            <RailLink to="/admin" label={t("shell.administration")} short={t("shell.administrationShort")} icon={<SettingsIcon />} active={isAdminPath(pathname)} />
          )}
          {isConsole && <RailLink to="/cli/sessions" label={t("shell.myCliSessions")} icon={<KeyRound size={18} aria-hidden />} active={pathname === "/cli/sessions"} />}
          {!isConsole && manageLink}
          {isConsole && <NewTabLink className="rail-item" aria-label={t("shell.portal")} href={surfaceUrl(environmentOrigin(options, environment), environmentPath(environment))}>
            <span className="rail-icon"><LayoutGrid size={18} aria-hidden /></span><span className="rail-label">{t("shell.portal")}</span>
          </NewTabLink>}
          {makeLink}
        </nav>}
        </>}
      </aside>
      {!overview && menuOpen && <div className="drawer-backdrop" aria-hidden="true" onClick={() => setMenuOpen(false)} />}
      {!railHidden && tooltip && !launcherOpen && (
        <div className="rail-tooltip" aria-hidden="true" style={{ top: tooltip.top }}>
          {tooltip.text}
        </div>
      )}
      {launcher.state.launcherOpen && (
        <AppBarLauncherMenu
          appsStatus={installations.status}
          categories={launcher.categories}
          contextLabel={t(`shell.environments.${environment}`)}
          currentPathname={pathname}
          items={appItems}
          linkFor={appHref}
          menuRef={launcher.menuRef}
          onClose={launcher.onCloseLauncherMenus}
          onOpenEditor={launcher.onOpenEditor}
          t={launcher.t}
        />
      )}
      {launcher.state.appBarEditorOpen && (
        <AppBarEditor
          appBarLayoutError={launcher.state.appBarLayoutError}
          appBarLayoutSaving={launcher.state.appBarLayoutSaving}
          catalogReady={installations.status === "ready"}
          dialogRef={launcher.editorRef}
          draftItems={launcher.draftItems}
          draftPinnedAppIds={launcher.state.draftPinnedAppIds}
          launcherCategories={launcher.categories.categories ?? []}
          onClose={launcher.onCloseEditor}
          onMovePinnedApp={launcher.onMovePinnedApp}
          onReset={launcher.onResetDraft}
          onRestoreDefaults={launcher.onRestoreDefaults}
          onSave={launcher.onSaveLayout}
          onTogglePinnedApp={launcher.onTogglePinnedApp}
          pinnedEligibleAppIds={launcher.pinnedEligibleAppIds}
          t={launcher.t}
        />
      )}
      <div className="workspace">
        <header className="shell-header">
          {overview && adminDesk ? <ConsoleHeader shortcut={paletteKey} open={openPalette} /> : overview ? <>
            <DesktopNavigation environment={environment} home={homeActive}
              badge={hasEnvironmentSwitch ? <EnvironmentSwitch environment={environment} className="env-switch-header" /> : environment === "dev" && environmentBadge}
              openPalette={openPalette} />
            {switcherHost}
          </> : <>
          <button
            ref={toggle}
            type="button"
            className="navigation-toggle"
            aria-controls="platform-navigation"
            aria-expanded={menuOpen}
            onClick={() => setMenuOpen(!menuOpen)}
          >
            {menuOpen ? <CloseIcon /> : <MenuIcon />}
            <span className="visually-hidden">{t(menuOpen ? "shell.closeMenu" : "shell.openMenu")}</span>
          </button>
          {railHidden && (
            <div className="app-header-nav">
              <Link to={environmentPath(environment) as "/"} aria-label={t("shell.home")} title={t("shell.home")}><HomeIcon /></Link>
              {quickLauncher}
            </div>
          )}
          <div className="header-context">
            {!adminDesk && hasEnvironmentSwitch && <EnvironmentSwitch environment={environment} className="env-switch-header" />}
            {desktopPortal && <LibraryLink environment={environment} count={appItems.length} inApp />}
            {!adminDesk && (environment === "dev" || activeApp || isConsole) && environmentBadge}
            {switcherHost}
            <span className="header-title-group">
              <p className="header-title">{heading}</p>
              {activeApp && !isConsole && <ShortcutButton appId={activeApp.appId} title={activeApp.name} />}
            </span>
          </div>
          {!isConsole && display.desktop && (
            <div className="app-display-actions">
              {!inspecting && activeApp?.canInspect && runtimeAvailable(activeApp) && activeApp.ui.contractVersion === UI_CONTRACT &&
                <Link className="inspection-entry" to="/inspect/$installationId" params={{ installationId: activeApp.id }}
                  title={t("inspection.openFor", { name: activeApp.name })}>
                  <ShieldCheck size={16} aria-hidden /><span>{t("inspection.title")}</span>
                </Link>}
              <button type="button" aria-label={t("appDisplay.search") + " " + paletteKey} aria-keyshortcuts="Control+k Meta+k"
                title={t("appDisplay.search") + " (" + paletteKey + ")"} onClick={openPalette}>
                <Search size={17} aria-hidden /><kbd aria-hidden>{paletteKey}</kbd>
              </button>
              {display.enabled && <>
                {display.wide && (
                  <button type="button" title={railLabel} aria-label={railLabel} aria-controls="platform-navigation" onClick={display.toggleRail}>
                    {railHidden ? <PanelLeftOpen size={17} aria-hidden /> : <PanelLeftClose size={17} aria-hidden />}
                  </button>
                )}
                <button type="button" title={wideLabel} aria-label={wideLabel} onClick={display.toggleWide}>
                  {display.wide ? <Shrink size={17} aria-hidden /> : <Expand size={17} aria-hidden />}
                  <span>{wideLabel}</span>
                </button>
                <button type="button" className="enter-full" ref={fullButton} aria-label={t("appDisplay.full")} title={t("appDisplay.full")} onClick={display.enter}>
                  <Maximize2 size={17} aria-hidden />
                  <span>{t("appDisplay.full")}</span>
                </button>
              </>}
            </div>
          )}
          </>}
          <div className="header-account">
            {!isConsole && (
              <PanelMenu
                panels={panels}
                pinned={user.preferences?.pinnedPanels ?? []}
                current={openPanel ? panelKey(openPanel) : null}
                saving={panelSaving}
                failed={panelPinFailed}
                onOpen={showPanel}
                onSetPin={(id, pinned) => void setPanelPin(id, pinned)}
              />
            )}
            {isConsole && (user.admin || user.canManageConsole) &&
              <ProductionNotices key={user.id} admin={user.admin} />}
            <NotificationBell
              csrf={user.csrf}
              enabled={!isConsole}
              environmentPath={(appId) => environmentPath(environment, apps.find(a => a.appId === appId) ?? appId)}
            />
            {display.desktop ? <AccountMenu environment={environment} compact={!overview} destinations={destinations} onSignOut={logout.start} signingOut={logout.busy} /> : <>
            <Link
              to="/settings"
              className="account-name"
              title={t("shell.mySettings")}
              aria-current={settingsActive ? "page" : undefined}
            >
              {user.name}
            </Link>
            <Button size="sm" disabled={logout.busy} onClick={logout.start}>
              {t("shell.signOut")}
            </Button>
            </>}
          </div>
        </header>
        <main id="platform-main" tabIndex={-1}>
          {logout.failed && <Notice role="alert" tone="warning" actions={
            <Button size="sm" onClick={logout.dismiss}>{t("common:actions.close")}</Button>
          }>{t("settings.signOutFailed")}</Notice>}
          <TabPaths.Provider value={paths}>
            {!isConsole && <Suspense fallback={null}><AppView switcher={switcher} onOpened={setOpened} environment={environment} paths={paths} onPanelOpened={setOpenedPromotion} /></Suspense>}
            <ReviewReturn.Provider value={reviewReturn}>
              <ReviewTitle.Provider value={setReviewLabel}><Outlet /></ReviewTitle.Provider>
            </ReviewReturn.Provider>
          </TabPaths.Provider>
        </main>
        {display.full && (
          <button type="button" className="app-exit-full" autoFocus onClick={display.exit}
            aria-label={t("appDisplay.exit")} title={t("appDisplay.exit")}>
            <Minimize2 size={16} aria-hidden /><span>{t("appDisplay.exit")}</span>
          </button>
        )}
        <CommandPalette
          open={paletteOpen}
          onOpenChange={open => setPopup(open ? "palette" : null)}
          commands={commands}
          library={isConsole ? undefined : { count: appItems.length, open: () => void navigate({ to: libraryPath(environment) as "/" }) }}
          onSearch={isConsole ? undefined : (query) => void navigate({ to: "/search", search: { q: query } as never })}
        />
      </div>
      {openPanel && keepPanel && (
        <SidePanel
          interruption={interruption}
          releaseChanged={panelApp.releaseId !== openPanel.app.releaseId}
          completedPromotion={openedPromotion}
          key={panelKey(openPanel)}
          open={openPanel}
          environment={environment}
          csrf={user.csrf}
          input={panelInput}
          onClose={closePanel}
        />
      )}
    </div>
    </Directory.Provider>
  );
}
