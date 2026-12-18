import { createContext, useContext } from "react";
import type { RecentWorkPage } from "@miy/sdk";
import type { AppBarAppItem, AppBarCategoryGroup } from "./app-bar-model";
import type { portalCatalog } from "./portal-catalog";
import type { LauncherCategoriesState } from "./useAppBarController";

export type LibraryPlace = {
  query: string;
  filter: string;
  sort: string;
  view: "rows" | "tiles";
  scrollTop: number;
};

/** All projections use the same server-filtered list. Keys from recent work and tabs
 * identify installations. Categories and shortcut preferences use registration IDs. */
export type PortalDirectory = ReturnType<typeof portalCatalog> & {
  // Lives only inside the current user and environment's signed-in layout.
  library: { current: LibraryPlace | null };
  pinned: AppBarAppItem[];
  groups: AppBarCategoryGroup[];
  categories: LauncherCategoriesState;
  opened: readonly string[];
  recent?: RecentWorkPage;
  edit: () => void;
  browse: () => void;
  refreshCategories: () => void;
};

export const Directory = createContext<PortalDirectory | null>(null);

export function usePortalDirectory() {
  const directory = useContext(Directory);
  if (!directory) throw new Error("missing_portal_directory");
  return directory;
}

export function byInstallation(directory: PortalDirectory, ids: readonly string[]) {
  return [...new Set(ids)].flatMap(id => directory.byId.get(id) ?? []);
}
