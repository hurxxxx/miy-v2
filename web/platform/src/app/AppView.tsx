import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown, PanelsTopLeft } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Link, useLocation, useRouter } from "@tanstack/react-router";
import { UI_CONTRACT, createNavigationGuards, type Installation } from "@miy/sdk";
import { DropdownMenu, type DropdownItem } from "@miy/ui";
import { usePortalDirectory } from "../layout/portal-directory";
import { AppMark, appIconKey, Button, Loading, Notice, Panel } from "../ui";
import { editorInterruption, runtimeAvailable, useInstallations } from "../data/installations";
import { useUser } from "../data/session";
import { environmentPath, isAppPath } from "../lib/paths";
import { FrameCapacity } from "./FrameCapacity";
import { activeGuards } from "../lib/navigation-guards";
import { AppFrame, appNavigation, leaveMessage, type FrameInput } from "./AppFrame";

type Tab = {
  app: Installation;
  input: { current: FrameInput };
  admitted: boolean;
  failed?: boolean;
  basePath: string;
};

function editorStatus(tab: Tab, current: Installation) {
  return tab.admitted && editorInterruption(tab.app, current);
}

// A legacy display key is valid only on its original registration. Owner-scoped
// links printed by CLI 0.28.0 carry the ID generated from that registration's UUID.
function matchesRegisteredId(app: Installation, id: string) {
  if (app.appId !== id) return false;
  if (!("appKey" in app) || app.appKey === id) return true;
  return !!app.appInstanceId && id === "i-" + app.appInstanceId.replaceAll("-", "");
}

type TabMenu = { open: boolean; onOpenChange: (open: boolean) => void };

export function AppView({ environment, paths, onPanelOpened, switcher, onOpened }: {
  switcher?: { host: HTMLElement | null; showTabs: boolean; menu?: TabMenu };
  onOpened: (ids: readonly string[]) => void;
  environment: string; paths: Map<string, string>; onPanelOpened: (promotion: string) => void;
}) {
  const { t } = useTranslation("portal");
  const router = useRouter();
  const location = useLocation();
  const installs = useInstallations();
  const { marks } = usePortalDirectory();
  const parts = location.pathname.split("/");
  const appId = isAppPath(location.pathname) ? (parts[1] === "environments" ? parts[4] : parts[2]) : undefined;
  const instanceRoute = parts[1] === "a";
  const requested = appId ? installs.items?.find(a => a.environment === environment && (instanceRoute
    ? ("appInstanceId" in a && a.appInstanceId === appId)
    : matchesRegisteredId(a, appId))) : undefined;
  const routeBase = parts[1] === "environments" ? parts.slice(0, 5).join("/") : parts.slice(0, 3).join("/");
  const base = requested ? environmentPath(environment, requested) : "";
  const canonicalize = requested && base.startsWith("/a/") && base !== routeBase;
  // App URLs never navigate to the administrator's record viewer.
  const [tabs, setTabs] = useState<Tab[]>([]);
  const launchable = requested && runtimeAvailable(requested) && requested.ui.contractVersion === UI_CONTRACT;
  const available = requested && (launchable || tabs.some(tab => editorStatus(tab, requested)));
  const [limit, setLimit] = useState<{ id: string; href: string; from: string }>();
  const refused = limit && installs.items?.find(app => app.id === limit.id && runtimeAvailable(app));
  const [previous, setPrevious] = useState<string>();
  const lastPage = useRef(environmentPath(environment));
  const selected = available ? tabs.find(tab => tab.app.id === requested.id) : undefined;
  // Keep the old editor active until the destination has secured a server slot.
  const active = appId && available ? (selected?.admitted ? selected.app.id : selected?.failed ? undefined : previous) : undefined;
  const href = location.pathname + location.searchStr + (location.hash ? "#" + location.hash : "");
  const locationRef = useRef(href);
  locationRef.current = href;
  useLayoutEffect(() => {
    if (canonicalize) router.history.replace(base + href.slice(routeBase.length), location.state);
  }, [canonicalize, base, href, routeBase, router, location.state]);
  useLayoutEffect(() => {
    if (!appId) {
      lastPage.current = href;
      setPrevious(undefined);
    } else if (selected?.admitted) {
      paths.set(base, href);
      lastPage.current = href;
      setPrevious(selected.app.id);
      const promotion = (location.state as { sidePanelPromotion?: string }).sidePanelPromotion;
      if (promotion) onPanelOpened(promotion);
    }
  }, [appId, selected, href, base, paths, location.state, onPanelOpened]);
  useEffect(() => {
    if (!installs.items) return;
    setTabs(old => {
      const next = old.filter(tab => {
        const current = installs.items!.find(a => a.id === tab.app.id);
        const keep = current && (runtimeAvailable(current) || editorStatus(tab, current)) &&
          (tab.admitted || current.id === requested?.id);
        if (!keep) paths.delete(environmentPath(environment, tab.app));
        return keep;
      });
      if (launchable && !canonicalize && !next.some(tab => tab.app.id === requested.id)) {
        const basePath = location.pathname.startsWith("/apps/") ? "/apps/" + requested.appId : base;
        next.push({ app: requested, basePath, input: { current: { state: "clean" } }, admitted: false });
      }
      return old.length === next.length && old.every((t,i) => t === next[i]) ? old : next;
    });
  }, [installs.items, requested, launchable, canonicalize, base, location.pathname, environment, paths]);

  const close = (tab: Tab, retry?: string) => {
    const message = leaveMessage(tab.input.current);
    if (message && !window.confirm(message)) return;
    const remaining = tabs.filter(t => t !== tab);
    const fallback = remaining.filter(t => t.admitted).at(-1);
    if (selected === tab || previous === tab.app.id) {
      const next = fallback && paths.get(environmentPath(environment, fallback.app));
      lastPage.current = next ?? environmentPath(environment);
      router.history.replace(retry ?? lastPage.current);
      setPrevious(fallback?.app.id);
    } else if (retry) {
      router.history.push(retry);
    }
    paths.delete(environmentPath(environment, tab.app));
    setTabs(remaining);
    setLimit(undefined);
  };
  const tabHost = switcher?.host;
  const strip = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const list = strip.current;
    const current = list?.querySelector<HTMLElement>('[data-active="true"]');
    if (!list || !current || !tabHost) return;
    const reveal = () => current.scrollIntoView({ block: "nearest", inline: "nearest" });
    const observer = new ResizeObserver(reveal);
    observer.observe(list);
    reveal();
    return () => observer.disconnect();
  }, [active, tabHost]);

  // The header can switch between tabs and a single menu. Keep the frames mounted here.
  const opened = tabs.filter(tab => tab.admitted);
  const knownOpened = useRef<readonly string[]>([]);
  useLayoutEffect(() => {
    const ids = opened.map(tab => tab.app.id);
    if (ids.length === knownOpened.current.length && ids.every((id, i) => id === knownOpened.current[i])) return;
    knownOpened.current = ids;
    onOpened(ids);
  }, [opened, onOpened]);
  const label = ({ app }: Tab) => opened.some(tab => tab.app.id !== app.id && tab.app.name === app.name)
    ? [app.name, app.appKey ?? app.appId, app.ownerSubject].filter(Boolean).join(" · ")
    : app.name;
  const activate = ({ app }: Tab) => {
    const key = environmentPath(environment, app);
    router.history.push(paths.get(key) ?? key);
  };
  const icon = ({ app }: Tab) => <AppMark iconKey={appIconKey(app)} mark={marks.get(app.id) ?? "?"}
    colorKey={app.appId} size="sm" />;
  const tabStrip = opened.length > 0 && <div className="open-app-switcher">
    {(!switcher || switcher.showTabs) && <nav ref={strip} className="open-app-tabs" aria-label={t("appFrame.tabs")}>
      {opened.map(tab => <div key={tab.app.id} className="open-app-tab" data-active={tab.app.id === active}>
        <button type="button" title={label(tab)} aria-current={tab.app.id === active ? "page" : undefined}
          onClick={() => activate(tab)}>
          {switcher && icon(tab)}
          <span className="open-app-name">{label(tab)}</span>
          {tab.input.current.state === "dirty" && <span aria-label={t("appFrame.unsaved")}> ●</span>}
        </button>
        <button type="button" aria-label={t("appFrame.closeTab", { name: label(tab) })} onClick={() => close(tab)}>×</button>
      </div>)}
    </nav>}
    {switcher?.menu && (
      <OpenAppsMenu {...switcher.menu} items={opened.map(tab => ({
        id: tab.app.id,
        onSelect: () => activate(tab),
        label: (
          <span className="open-app-choice" aria-current={tab.app.id === active ? "page" : undefined}>
            {icon(tab)}
            <span className="open-app-label">{label(tab)}</span>
            {tab.input.current.state === "dirty" && <span className="open-app-unsaved">{t("appFrame.unsaved")}</span>}
            {tab.app.id === active && <Check size={17} role="img" aria-label={t("appFrame.current")} />}
          </span>
        ),
      }))} />
    )}
  </div>;
  return <>
    {switcher ? tabHost && createPortal(tabStrip, tabHost) : appId && tabStrip}
    {limit && limit.from === href && refused && <FrameCapacity name={refused.name}
      choices={opened.map(tab => ({
        id: tab.app.id, name: label(tab), iconKey: appIconKey(tab.app), unsaved: tab.input.current.state !== "clean",
      }))}
      onDismiss={() => setLimit(undefined)}
      retry={id => {
        if (!id) {
          setLimit(undefined);
          router.history.push(limit.href);
          return;
        }
        const tab = opened.find(entry => entry.app.id === id);
        if (tab) close(tab, limit.href);
      }} />}
    {appId && !available && (installs.items === null
      ? installs.status === "error" ? <Panel title={t("appView.loadFailedTitle")}><Button onClick={() => void installs.refresh()}>{t("common:actions.retry")}</Button></Panel> : <Loading />
      : <Panel title={t(!requested || requested.inspectionOnly ? "appView.noAccessTitle" :
        requested.ui.contractVersion !== UI_CONTRACT ? "appView.unsupportedTitle" : "appView.notRunningTitle")}>
        <p>{t(!requested || requested.inspectionOnly ? "appView.noAccess" :
          requested.ui.contractVersion !== UI_CONTRACT ? "appView.unsupported" :
            requested.environment === "dev" && requested.runtimeStatus === "stopped" && requested.dbStatus === "not_prepared"
              ? "appView.devDatabaseStopped" : "appView.notRunning")}</p>
        <Link className="ui-button ui-button-sm ui-button-secondary" to="/environments/$environment" params={{ environment }}>
          {t("appView.home")}
        </Link>
        {requested?.canInspect && <Link className="ui-button ui-button-sm ui-button-secondary"
          to="/inspect/$installationId" params={{ installationId: requested.id }}>
          {t("inspection.openFor", { name: requested.name })}
        </Link>}
      </Panel>)}
    {tabs.map(tab => {
      const current = installs.items?.find(a => a.id === tab.app.id);
      if (!current || (!runtimeAvailable(current) && !editorStatus(tab, current))) return null;
      const canonical = environmentPath(environment, tab.app);
      const shown = active === current.id || (!active && selected === tab);
      const saved = paths.get(canonical) ?? tab.basePath;
      const url = new URL(selected === tab ? href : saved, window.location.origin);
      const frameBase = url.pathname.startsWith("/apps/") ? "/apps/" + tab.app.appId : canonical;
      return <section className="app-tab-content" key={tab.app.id} hidden={!shown} inert={!shown} aria-label={tab.app.name}>
        <TabFrame tab={tab} current={current} active={shown} basePath={frameBase}
          relative={{ pathname: url.pathname.slice(frameBase.length) || "/", search: url.search, hash: url.hash }}
          onInput={() => setTabs(old => [...old])}
          onSlot={result => {
            if (result === "full") {
              if (locationRef.current === href && selected === tab) {
                const from = lastPage.current === href ? environmentPath(environment) : lastPage.current;
                router.history.replace(from, undefined, { ignoreBlocker: true });
                setLimit({ id: tab.app.id, href, from });
              }
              setTabs(old => old.filter(t => t.app.id !== tab.app.id));
            } else {
              if (result === "opened") setLimit(undefined);
              setTabs(old => old.map(t => t.app.id === tab.app.id && !t.admitted ? { ...t, admitted: result === "opened", failed: result === "failed" } : t));
            }
          }} />
      </section>;
    })}
  </>;
}

function OpenAppsMenu({ items, open, onOpenChange }: TabMenu & { items: DropdownItem[] }) {
  const { t } = useTranslation("portal");
  return <DropdownMenu items={items} open={open} onOpenChange={onOpenChange}
    side="bottom" align="end" sideOffset={8} contentClassName="open-app-menu"
    trigger={
      <button type="button" className="open-app-select" title={t("appFrame.switchApp")}>
        <PanelsTopLeft size={16} aria-hidden />
        <span className="open-count-label">{t("appFrame.tabs")}</span>
        <span className="open-count">{items.length}</span>
        <span className="visually-hidden">{t("appFrame.switchApp")}</span>
        <ChevronDown size={14} aria-hidden />
      </button>
    }
  />;
}

function TabFrame({ tab, current, active, basePath, relative, onInput, onSlot }: {
  tab: Tab; current: Installation; active: boolean; basePath: string;
  relative: { pathname: string; search: string; hash: string };
  onInput: () => void; onSlot: (result: "opened" | "failed" | "full") => void;
}) {
  const { t } = useTranslation("portal");
  const { csrf } = useUser();
  const router = useRouter();
  const [updated, setUpdated] = useState(false);
  const guards = useMemo(() => {
    const g = createNavigationGuards();
    g.register(() => leaveMessage(tab.input.current));
    return g;
  }, [tab.input]);
  useEffect(() => {
    const needsPrompt = () => !tab.input.current.nativeUnload && !!guards.message();
    activeGuards.set(guards, needsPrompt);
    const unblock = router.history.block({
      blockerFn: ({ nextLocation }: { nextLocation: { pathname: string } }) => active && !appNavigation.active &&
        (nextLocation.pathname === basePath || nextLocation.pathname.startsWith(basePath + "/")) && !guards.confirmNavigation(),
      enableBeforeUnload: needsPrompt,
    });
    return () => { unblock(); activeGuards.delete(guards); };
  }, [guards, router, active, basePath, tab.input]);
  const health = current.health?.status;
  const paused = editorStatus(tab, current);
  return <>
    <div className="app-session-bar">
      {paused && <Notice role="status" tone="warning">{t("appView." + paused)}</Notice>}
      {!paused && (updated || current.releaseId !== tab.app.releaseId) && <Notice tone="warning" actions={<Button onClick={() => window.location.reload()}>{t("appView.reload")}</Button>}>
        <strong>{t("appView.changedTitle")}</strong><p>{t("appView.changed")}</p></Notice>}
      {(health === "unhealthy" || health === "degraded") && <Notice role="status" aria-label={t("appView.availabilityLabel")} tone="warning">{t(health === "unhealthy" ? "appView.unhealthy" : "appView.degraded")}</Notice>}
    </div>
    <AppFrame app={tab.app} active={active && !paused} paused={paused === "updating"} csrf={csrf} basePath={basePath} input={tab.input}
      tabLocation={relative} onSlot={onSlot} onInput={onInput} onReleaseChanged={() => setUpdated(true)} />
  </>;
}
