import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { Link, useLocation } from "@tanstack/react-router";
import { Clock3, LayoutGrid, List, PanelsTopLeft, Search, Star, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { LoadError, StaleNotice } from "../components/LoadState";
import { AppTile } from "../components/home/AppTile";
import { runtimeAvailable, useInstallations } from "../data/installations";
import { byInstallation, usePortalDirectory, type LibraryPlace } from "../layout/portal-directory";
import { filterCategoryGroups, UNCATEGORIZED_GROUP_ID, type AppBarAppItem } from "../layout/app-bar-model";
import { launcherIconForKey } from "../layout/launcher-icons";
import { appMatcher } from "../lib/app-search";
import { EmptyState, Loading } from "../ui";
import { EditShortcuts } from "./Home";

type View = LibraryPlace["view"];

function AppList({ items, view }: { items: AppBarAppItem[]; view: View }) {
  return <ul className={"shortcut-grid library-results " + view}>
    {items.map(item => <AppTile key={item.id} item={item} library />)}
  </ul>;
}

export function AppLibrary() {
  const { t, i18n } = useTranslation("portal");
  const { items: loaded, status, refresh, updatedAt } = useInstallations();
  const directory = usePortalDirectory();
  const { groups, items, categories, pinned, library } = directory;
  const { searchStr } = useLocation();
  const [place] = useState(() => {
    const q = new URLSearchParams(searchStr).get("q");
    return q === null ? library.current : null;
  });
  const [query, setQuery] = useState(() => place?.query ?? new URLSearchParams(searchStr).get("q") ?? "");
  const [filter, setFilter] = useState(place?.filter ?? "all");
  const [sort, setSort] = useState(place?.sort ?? "category");
  const [view, setView] = useState<View>(place?.view ?? "tiles");
  const input = useRef<HTMLInputElement>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const categoryFilters = groups.map(group => ({
    ...group, id: "category:" + group.id, icon: launcherIconForKey(group.iconKey),
  }));
  const recent = byInstallation(directory, directory.recent?.apps ?? [])
    .filter(item => runtimeAvailable(directory.installations.get(item.id)!));
  const tabs = byInstallation(directory, directory.opened);
  const filters = [
    { id: "all", title: t("desktop.library"), icon: LayoutGrid, items },
    { id: "pins", title: t("shortcuts.title"), icon: Star, items: pinned },
    { id: "opened", title: t("appFrame.tabs"), icon: PanelsTopLeft, items: tabs },
    { id: "recent", title: t("shortcuts.recentApps"), icon: Clock3, items: recent },
  ];
  const selected = [...filters, ...categoryFilters].find(group => group.id === filter) ?? filters[0]!;
  const all = selected.id === "all";
  const grouped = all && sort === "category" && !query.trim() && groups.some(group => group.id !== UNCATEGORIZED_GROUP_ID);
  const matches = useMemo(() => new Set(filterCategoryGroups(groups, query).flatMap(group => group.items.map(item => item.id))), [groups, query]);
  const results = (all ? groups.flatMap(group => group.items) : selected.items).filter(item => matches.has(item.id));
  if (query.trim()) {
    const titleMatches = appMatcher(query);
    const pinIds = new Set(pinned.map(item => item.id));
    const score = (item: AppBarAppItem) => Number(titleMatches(item.title)) * 2 + Number(pinIds.has(item.id));
    results.sort((a, b) => score(b) - score(a));
  } else if (all && sort === "name") {
    results.sort((a, b) => a.title.localeCompare(b.title, i18n.language, { numeric: true }));
  }
  useLayoutEffect(() => {
    // Keep a return position for this session only. Changing the results or
    // their presentation starts a new list at the top.
    const previous = library.current;
    const scrollTop = previous && previous.query === query && previous.filter === selected.id &&
      previous.sort === sort && previous.view === view ? previous.scrollTop : 0;
    library.current = { query, filter: selected.id, sort, view, scrollTop };
    scroll.current?.scrollTo(0, scrollTop);
  }, [library, selected.id, query, view, sort]);
  const groupButton = (group: typeof filters[number]) => (
    <button type="button" key={group.id} aria-pressed={selected.id === group.id}
      onClick={() => setFilter(group.id)} title={group.title}>
      <group.icon size={17} aria-hidden /><span>{group.title}</span><small>{group.items.length}</small>
    </button>
  );

  return (
    <section className="app-directory" aria-labelledby="directory-heading">
      <aside className="directory-filters" aria-label={t("desktop.find")}>
        <h2>{t("desktop.find")}</h2>
        {filters.map(groupButton)}
        {categoryFilters.length > 0 && <>
          <h3>{t("desktop.byCategory")}</h3>
          {categoryFilters.map(groupButton)}
        </>}
      </aside>
      <div className="directory-main">
        <div className="desktop-title">
          <h1 id="directory-heading">{selected.title}
            <span className="portal-count" aria-live="polite">{results.length}</span>
          </h1>
          <EditShortcuts />
        </div>
        <select className="directory-scope" aria-label={t("desktop.byCategory")}
          value={selected.id} onChange={event => setFilter(event.target.value)}>
          {[...filters, ...categoryFilters].map(group => (
            <option key={group.id} value={group.id}>{group.title} ({group.items.length})</option>
          ))}
        </select>
        <div className="directory-tools">
          <div className="directory-field">
            <Search size={19} aria-hidden />
            <input type="search" value={query} ref={input} aria-label={t("desktop.find")}
              placeholder={t("desktop.findHint")} autoComplete="off"
              onChange={e => setQuery(e.target.value)} onKeyDown={event => {
                if (event.nativeEvent.isComposing) return;
                if (event.key === "Escape" && query) { event.preventDefault(); setQuery(""); }
                if (event.key === "Enter" && query.trim()) scroll.current?.querySelector<HTMLAnchorElement>("a.shortcut-tile-link")?.click();
              }} />
            {query && <button type="button" aria-label={t("desktop.clear")}
              onClick={() => { setQuery(""); input.current?.focus(); }}><X size={17} aria-hidden /></button>}
          </div>
          <select aria-label={t("desktop.sort")} disabled={!all || !!query.trim()} value={sort} onChange={e => setSort(e.target.value)}>
            <option value="category">{t("desktop.categoryOrder")}</option>
            <option value="name">{t("desktop.nameOrder")}</option>
          </select>
          <div role="group" className="directory-view" aria-label={t("desktop.view")}>
            <button type="button" aria-pressed={view === "rows"} title={t("desktop.rows")} aria-label={t("desktop.rows")}
              onClick={() => setView("rows")}><List size={18} aria-hidden /></button>
            <button type="button" aria-pressed={view === "tiles"} title={t("desktop.tiles")} aria-label={t("desktop.tiles")}
              onClick={() => setView("tiles")}><LayoutGrid size={18} aria-hidden /></button>
          </div>
        </div>
        {status === "error" && loaded !== null && <StaleNotice updatedAt={updatedAt} onRetry={() => void refresh()} />}
        {categories.status === "error" &&
          <LoadError message={t("launcher:menu.categoriesLoadFailed")} onRetry={directory.refreshCategories} />}
        <div className="directory-scroll" ref={scroll} role="region" aria-label={t("desktop.results")} tabIndex={0}
          onScroll={event => { if (library.current) library.current.scrollTop = event.currentTarget.scrollTop; }}>
          {loaded === null ? status === "error"
            ? <LoadError message={t("home.loadFailed")} onRetry={() => void refresh()} />
            : <Loading>{t("home.loading")}</Loading>
            : items.length === 0 ? <EmptyState title={t("home.emptyTitle")}>{t("home.emptyHint")}</EmptyState>
            : results.length === 0 ? (
              <EmptyState title={query.trim() ? t("desktop.noResults") : t("desktop.noItems")}>
                <button type="button" className="directory-reset" onClick={() => {
                  if (all) setQuery(""); else setFilter("all");
                  input.current?.focus();
                }}>{all ? t("desktop.clear") : t("launcher:menu.searchAll")}</button>
              </EmptyState>
            ) : grouped ? groups.map(group => {
              const Icon = launcherIconForKey(group.iconKey);
              return <section key={group.id} aria-label={group.title} className="directory-group">
                <h2><Icon size={17} aria-hidden />{group.title}<span className="portal-count">{group.items.length}</span></h2>
                <AppList items={group.items} view={view} />
              </section>;
            }) : <AppList items={results} view={view} />}
          {query.trim() && <Link className="directory-content-search" to="/search" search={{ q: query.trim() }}>
            <Search size={16} aria-hidden />{t("commandPalette.searchApps", { query: query.trim() })}
          </Link>}
        </div>
      </div>
    </section>
  );
}
