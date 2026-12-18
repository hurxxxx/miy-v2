import { appMatcher } from "../lib/app-search";
import type { LauncherCategory } from "../data/launcher";

export type AppBarTranslator = (key: string, options?: Record<string, unknown>) => string;

/** An app of this portal's environment the person can open. */
export type AppBarAppItem = {
  /** The app ID (what `pinnedApps` holds). */
  id: string;
  title: string;
  /** Monogram shown in place of an app icon. */
  mark: string;
  iconKey?: string | null;
  /** Supply class (default official, official or organization), shown under the name. */
  distributionLabel?: string;
  settingsUrl?: string;
  subtitle?: string;
  qualifier?: string;
  suggestedGroup?: Omit<AppBarCategoryGroup, "items"> & { order: number };
  keywords?: string[];
};

export type AppBarState = {
  appBarEditorOpen: boolean;
  appBarLayoutError: string | null;
  appBarLayoutSaving: boolean;
  draftPinnedAppIds: string[];
  launcherOpen: boolean;
};

export type AppBarAction =
  | { type: "patch"; patch: Partial<AppBarState> }
  | { type: "toggleLauncher" }
  | { type: "closeLauncherMenus" }
  | { type: "toggleDraftPinned"; appId: string; checked: boolean }
  | { type: "moveDraftPinned"; appId: string; direction: -1 | 1; eligible: ReadonlySet<string> };

export const INITIAL_APP_BAR_STATE: AppBarState = {
  appBarEditorOpen: false,
  appBarLayoutError: null,
  appBarLayoutSaving: false,
  draftPinnedAppIds: [],
  launcherOpen: false,
};

export function appBarReducer(state: AppBarState, action: AppBarAction): AppBarState {
  switch (action.type) {
    case "patch":
      return { ...state, ...action.patch };
    case "toggleLauncher":
      return {
        ...state,
        appBarEditorOpen: false,
        launcherOpen: !state.launcherOpen,
      };
    case "closeLauncherMenus":
      return {
        ...state,
        appBarEditorOpen: false,
        launcherOpen: false,
      };
    case "toggleDraftPinned":
      if (action.checked) {
        return state.draftPinnedAppIds.includes(action.appId)
          ? state
          : {
              ...state,
              appBarLayoutError: null,
              draftPinnedAppIds: [...state.draftPinnedAppIds, action.appId],
            };
      }
      return {
        ...state,
        appBarLayoutError: null,
        draftPinnedAppIds: state.draftPinnedAppIds.filter((item) => item !== action.appId),
      };
    case "moveDraftPinned": {
      const index = state.draftPinnedAppIds.indexOf(action.appId);
      const visible = state.draftPinnedAppIds.filter((id) => action.eligible.has(id));
      const neighbor = visible[visible.indexOf(action.appId) + action.direction];
      const nextIndex = neighbor ? state.draftPinnedAppIds.indexOf(neighbor) : -1;
      if (index < 0 || nextIndex < 0) {
        return state;
      }

      const next = [...state.draftPinnedAppIds];
      [next[index], next[nextIndex]] = [next[nextIndex]!, next[index]!];
      return { ...state, draftPinnedAppIds: next };
    }
  }
}

/** Stored order, restricted to this portal's visible installations. */
export function resolvePinnedAppIds(pins: readonly string[] | null | undefined, items: readonly { id: string }[] = []) {
  const visible = new Set(items.map((item) => item.id));
  return [...new Set(pins ?? [])].filter((id) => visible.has(id));
}

export function orderItemsByPinnedIds(visibleItems: AppBarAppItem[], pinnedAppIds: string[]): AppBarAppItem[] {
  const itemById = new Map(visibleItems.map((item) => [item.id, item]));
  return pinnedAppIds.flatMap((appId) => {
    const item = itemById.get(appId);
    return item ? [item] : [];
  });
}

export interface AppBarItemsProjection {
  draftItems: AppBarAppItem[];
  pinnedEligibleAppIds: Set<string>;
  pinnedItems: AppBarAppItem[];
}

export function buildAppBarItemsProjection({
  draftPinnedAppIds,
  pinnedAppIds,
  visibleItems,
}: {
  draftPinnedAppIds: string[];
  pinnedAppIds: string[];
  visibleItems: AppBarAppItem[];
}): AppBarItemsProjection {
  const pinnedItems = orderItemsByPinnedIds(visibleItems, pinnedAppIds);
  const pinnedEligibleAppIds = new Set(visibleItems.map((item) => item.id));
  const draftPinnedAppIdSet = new Set(draftPinnedAppIds);
  const draftItems = [
    ...orderItemsByPinnedIds(visibleItems, draftPinnedAppIds),
    ...visibleItems.filter((item) => !draftPinnedAppIdSet.has(item.id)),
  ];

  return {
    draftItems,
    pinnedEligibleAppIds,
    pinnedItems,
  };
}

export interface AppBarCategoryGroup {
  id: string;
  title: string;
  iconKey: string;
  items: AppBarAppItem[];
}

export const UNCATEGORIZED_GROUP_ID = "__uncategorized";

/**
 * The person's apps grouped by the administrator's categories, in category
 * order; apps in no category follow in one group. Ported from the original
 * buildEditorCategoryGroups (AppBarEditor.tsx), shared here by the launcher
 * menu and the editor.
 */
export function buildCategoryGroups({
  categories,
  items,
  t,
}: {
  categories: readonly LauncherCategory[];
  items: readonly AppBarAppItem[];
  t: AppBarTranslator;
}): AppBarCategoryGroup[] {
  const itemById = new Map(items.map((item) => [item.id, item]));
  const groupedAppIds = new Set<string>();
  const groups: AppBarCategoryGroup[] = [];

  for (const category of categories) {
    const categoryItems = category.appIds.flatMap((appId) => {
      const item = itemById.get(appId);
      if (!item || groupedAppIds.has(appId)) {
        return [];
      }
      groupedAppIds.add(appId);
      return [item];
    });
    if (categoryItems.length > 0) {
      groups.push({
        id: category.id,
        title: category.title,
        iconKey: category.iconKey,
        items: categoryItems,
      });
    }
  }

  if (categories.length === 0) {
    const defaults = new Map<number, AppBarCategoryGroup>();
    for (const item of items) {
      if (!item.suggestedGroup) continue;
      const { order, ...group } = item.suggestedGroup;
      const entry = defaults.get(order) ?? { ...group, items: [] };
      entry.items.push(item);
      defaults.set(order, entry);
      groupedAppIds.add(item.id);
    }
    for (const [, group] of [...defaults].sort(([a], [b]) => a - b)) groups.push(group);
  }

  const uncategorizedItems = items.filter((item) => !groupedAppIds.has(item.id));
  if (uncategorizedItems.length > 0) {
    groups.push({
      id: UNCATEGORIZED_GROUP_ID,
      title: t("shell:appBarEditor.uncategorized"),
      iconKey: "layout",
      items: uncategorizedItems,
    });
  }

  return groups;
}

export function filterCategoryGroups(groups: AppBarCategoryGroup[], query: string): AppBarCategoryGroup[] {
  const matches = appMatcher(query);
  if (!query.trim()) {
    return groups;
  }
  return groups
    .map((group) => ({
      ...group,
      items: group.items.filter((item) =>
        matches([group.title, item.title, item.id, item.subtitle, ...(item.keywords ?? [])].join(" ")),
      ),
    }))
    .filter((group) => group.items.length > 0);
}

export type LauncherGridColumnCount = 3 | 4 | 5;

export function launcherGridColumnCount(itemCount: number): LauncherGridColumnCount {
  if (itemCount > 16) {
    return 5;
  }
  if (itemCount > 9) {
    return 4;
  }
  return 3;
}

export function isLauncherPathActive({ currentPathname, link }: { currentPathname: string; link: string }): boolean {
  const pathname = link.split(/[?#]/)[0] || "/";
  return currentPathname === pathname || currentPathname.startsWith(`${pathname}/`);
}
