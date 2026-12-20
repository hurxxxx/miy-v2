import { ApiError, request, type App } from "@miy/sdk";
import type { Preferences } from "./session";

/** One launcher category with its app IDs in display order. */
export type LauncherCategory = {
  id: string;
  title: string;
  iconKey: string;
  position: number;
  appIds: string[];
  updatedAt: string;
};

/** `GET /api/v1/launcher/categories` and the answer of every category change. */
export type LauncherCategoriesResponse = { categories: LauncherCategory[]; revision: string };

/** One category of `PUT /api/v1/launcher/categories/layout`, in display order. */
export type LauncherLayoutCategory = {
  id: string;
  title: string;
  iconKey: string;
  appIds: string[];
};

/** An app of the platform catalog (`GET /api/v1/apps`). */
export type CatalogApp = Pick<App, "id" | "name" | "appKey" | "ownerSubject">;

const CATEGORIES_PATH = "/api/v1/launcher/categories";

function text(value: unknown) {
  return typeof value === "string" ? value : "";
}

// A malformed answer is a failed read, never an empty arrangement.
function checkedCategories(value: unknown): LauncherCategoriesResponse {
  const response = value as { categories?: unknown; revision?: unknown } | null;
  const categories = response?.categories;
  if (!Array.isArray(categories)) throw new ApiError("parse", "invalid_launcher_categories");
  return {
    revision: text(response?.revision),
    categories: categories.flatMap((item) => {
      const category = item as Partial<LauncherCategory> | null;
      if (!category || typeof category.id !== "string") return [];
      return [
        {
          id: category.id,
          title: text(category.title),
          iconKey: text(category.iconKey),
          position: typeof category.position === "number" ? category.position : 0,
          appIds: Array.isArray(category.appIds)
            ? category.appIds.filter((appId): appId is string => typeof appId === "string")
            : [],
          updatedAt: text(category.updatedAt),
        },
      ];
    }),
  };
}

export async function listLauncherCategories(signal?: AbortSignal): Promise<LauncherCategoriesResponse> {
  return checkedCategories(await request<unknown>(CATEGORIES_PATH, undefined, { signal }));
}

export async function createLauncherCategory(
  csrf: string,
  payload: { title: string; iconKey: string },
): Promise<LauncherCategoriesResponse> {
  return checkedCategories(
    await request<unknown>(CATEGORIES_PATH, csrf, {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  );
}

export async function deleteLauncherCategory(csrf: string, categoryId: string): Promise<LauncherCategoriesResponse> {
  return checkedCategories(
    await request<unknown>(`${CATEGORIES_PATH}/${encodeURIComponent(categoryId)}`, csrf, {
      method: "DELETE",
    }),
  );
}

export async function updateLauncherCategoryLayout(
  csrf: string,
  payload: { categories: LauncherLayoutCategory[]; expectedRevision: string },
): Promise<LauncherCategoriesResponse> {
  return checkedCategories(
    await request<unknown>(`${CATEGORIES_PATH}/layout`, csrf, {
      method: "PUT",
      body: JSON.stringify(payload),
    }),
  );
}

export const catalogPath = "/api/v1/apps?limit=200";

// The API paginates by cursor and has no free-text query. Do not show partial
// search results as a complete catalog if a later page fails.
export async function listCatalogApps(path = catalogPath, signal?: AbortSignal): Promise<App[]> {
  const entries = new Map<string, App>();
  const visited = new Set<string>();
  let cursor = "";
  do {
    if (visited.has(cursor)) throw new ApiError("parse", "invalid_catalog_cursor");
    visited.add(cursor);
    const response = await request<{ apps: App[]; nextCursor?: string | null }>(
      path + (cursor ? "&cursor=" + encodeURIComponent(cursor) : ""), undefined, { signal },
    );
    if (!Array.isArray(response?.apps) || (response.nextCursor != null && typeof response.nextCursor !== "string"))
      throw new ApiError("parse", "invalid_app_catalog");
    for (const app of response.apps) {
      if (!app || typeof app.id !== "string" || !app.id) throw new ApiError("parse", "invalid_app_catalog");
      entries.set(app.appInstanceId ?? app.id, { ...app, name: text(app.name) || app.id });
    }
    cursor = response.nextCursor ?? "";
  } while (cursor && !signal?.aborted);
  return [...entries.values()];
}

/** Replace shortcuts in the current portal. */
export function savePinnedApps(csrf: string, pinnedApps: string[], expectedPinnedApps: string[]) {
  return request<{ name: string; preferences: Preferences }>("/api/v1/me/preferences", csrf, {
    method: "PATCH",
    body: JSON.stringify({ pinnedApps, expectedPinnedApps }),
  });
}

/** Return the current portal's shortcuts to the defaults (default official apps, own dev apps). */
export function restoreDefaultShortcuts(csrf: string, expectedPinnedApps: string[]) {
  return request<{ name: string; preferences: Preferences }>("/api/v1/me/preferences", csrf, {
    method: "PATCH",
    body: JSON.stringify({ resetAppShortcuts: true, expectedPinnedApps }),
  });
}

/** Translation key of a server error code the launcher screens explain, if any. */
export function launcherErrorKey(error: unknown): string | null {
  return error instanceof ApiError && /^[a-z_]+$/.test(error.code) ? `launcher:errors.${error.code}` : null;
}
