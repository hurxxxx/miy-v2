// Ported from AI-DO apps/web/src/components/layout/useAppBarController.ts
// (0002af062): the launcher menu and pin editor state, closing on navigation
// and on a press outside, and the editor's reset and save flow. miy reads the
// categories from GET /api/v1/launcher/categories when the menu opens (AI-DO
// had them in its workspace bootstrap), saves the pins with
// PATCH /api/v1/me/preferences, and closes the menus on Escape.
import { ApiError, request } from "@miy/sdk";
import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { useSession, type User } from "../data/session";
import { launcherErrorKey, listLauncherCategories, restoreDefaultShortcuts, savePinnedApps, type LauncherCategory } from "../data/launcher";
import {
  INITIAL_APP_BAR_STATE,
  appBarReducer,
  buildAppBarItemsProjection,
  resolvePinnedAppIds,
  type AppBarAppItem,
  type AppBarTranslator,
} from "./app-bar-model";

export type LauncherCategoriesState = {
  status: "idle" | "loading" | "ready" | "error";
  categories: LauncherCategory[] | null;
};

export function useAppBarController({
  currentPathname,
  user,
  visibleItems,
}: {
  currentPathname: string;
  user: User;
  visibleItems: AppBarAppItem[];
}) {
  const { t, i18n } = useTranslation(["shell", "launcher", "common", "portal"]);
  const translate = t as unknown as AppBarTranslator;
  const { updateUser } = useSession();
  const [state, dispatch] = useReducer(appBarReducer, INITIAL_APP_BAR_STATE);
  const [categories, setCategories] = useState<LauncherCategoriesState>({ status: "idle", categories: null });
  const launcherButtonRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const editorRef = useRef<HTMLDialogElement>(null);
  const previousPathnameRef = useRef(currentPathname);
  const savedPinnedApps = user.preferences?.pinnedApps;
  const anyOpen = state.launcherOpen || state.appBarEditorOpen;

  useEffect(() => {
    if (previousPathnameRef.current === currentPathname) {
      return;
    }
    previousPathnameRef.current = currentPathname;
    if (state.launcherOpen || state.appBarEditorOpen) {
      dispatch({ type: "closeLauncherMenus" });
    }
  }, [currentPathname, state.appBarEditorOpen, state.launcherOpen]);

  useEffect(() => {
    if (!anyOpen) {
      return;
    }

    function handlePointerDown(event: MouseEvent) {
      const target = event.target as Node;
      if (
        launcherButtonRef.current?.contains(target) ||
        menuRef.current?.contains(target) ||
        editorRef.current?.contains(target)
      ) {
        return;
      }
      dispatch({ type: "closeLauncherMenus" });
    }

    function handleKeyDown(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      dispatch({ type: "closeLauncherMenus" });
      launcherButtonRef.current?.focus();
    }

    document.addEventListener("mousedown", handlePointerDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("mousedown", handlePointerDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [anyOpen]);

  // Each opening reads the current arrangement; the last good one stays shown
  // while it loads.
  useEffect(() => {
    if (!state.launcherOpen) return;
    const controller = new AbortController();
    setCategories((current) => ({ ...current, status: "loading" }));
    listLauncherCategories(controller.signal)
      .then((page) => {
        if (!controller.signal.aborted) setCategories({ status: "ready", categories: page.categories });
      })
      .catch(() => {
        if (!controller.signal.aborted) setCategories((current) => ({ ...current, status: "error" }));
      });
    return () => controller.abort();
  }, [state.launcherOpen]);

  const pinnedAppIds = useMemo(
    () => resolvePinnedAppIds(savedPinnedApps, visibleItems),
    [savedPinnedApps, visibleItems],
  );
  const itemProjection = useMemo(
    () =>
      buildAppBarItemsProjection({
        draftPinnedAppIds: state.draftPinnedAppIds,
        pinnedAppIds,
        visibleItems,
      }),
    [pinnedAppIds, state.draftPinnedAppIds, visibleItems],
  );
  const { draftItems, pinnedEligibleAppIds, pinnedItems } = itemProjection;

  const editorSnapshot = useRef<string[]>([]);
  const openAppBarEditor = useCallback(() => {
    editorSnapshot.current = [...(savedPinnedApps ?? [])];
    dispatch({
      type: "patch",
      patch: {
        appBarEditorOpen: true,
        launcherOpen: false,
        appBarLayoutError: null,
        draftPinnedAppIds: [...pinnedAppIds],
      },
    });
  }, [savedPinnedApps, pinnedAppIds]);
  const resetDraftPinnedApps = () =>
    dispatch({ type: "patch", patch: { draftPinnedAppIds: [], appBarLayoutError: null } });
  useEffect(() => {
    const open = () => dispatch({ type: "patch", patch: { launcherOpen: true, appBarEditorOpen: false } });
    window.addEventListener("miy:open-app-library", open);
    return () => window.removeEventListener("miy:open-app-library", open);
  }, []);
  // The home's "edit" opens the same editor as the launcher.
  useEffect(() => {
    window.addEventListener("miy:edit-shortcuts", openAppBarEditor);
    return () => window.removeEventListener("miy:edit-shortcuts", openAppBarEditor);
  }, [openAppBarEditor]);
  const restoreDefaults = useCallback(async () => {
    dispatch({ type: "patch", patch: { appBarLayoutError: null, appBarLayoutSaving: true } });
    try {
      const saved = await restoreDefaultShortcuts(user.csrf, editorSnapshot.current);
      updateUser(user.csrf, saved, ["pinnedApps"]);
      editorSnapshot.current = saved.preferences.pinnedApps;
      dispatch({ type: "patch", patch: { draftPinnedAppIds: [...saved.preferences.pinnedApps] } });
    } catch (caughtError) {
      const key = launcherErrorKey(caughtError);
      dispatch({
        type: "patch",
        patch: {
          appBarLayoutError:
            key && i18n.exists(key) ? translate(key) : translate("shell:appBarEditor.saveFailed"),
        },
      });
    } finally {
      dispatch({ type: "patch", patch: { appBarLayoutSaving: false } });
    }
  }, [i18n, translate, updateUser, user.csrf]);
  const saveAppBarLayout = useCallback(async () => {
    const nextPinnedAppIds = state.draftPinnedAppIds.filter((id) => pinnedEligibleAppIds.has(id));
    dispatch({
      type: "patch",
      patch: { appBarLayoutError: null, appBarLayoutSaving: true },
    });
    try {
      const saved = await savePinnedApps(user.csrf, nextPinnedAppIds, editorSnapshot.current);
      updateUser(user.csrf, saved, ["pinnedApps"]);
      dispatch({
        type: "patch",
        patch: { appBarEditorOpen: false },
      });
      launcherButtonRef.current?.focus();
    } catch (caughtError) {
      if (caughtError instanceof ApiError && caughtError.code === "app_shortcuts_changed") {
        try {
          const latest = await request<User>("/api/v1/me");
          updateUser(user.csrf, latest, ["pinnedApps"]);
          editorSnapshot.current = latest.preferences.pinnedApps;
          dispatch({ type: "patch", patch: { draftPinnedAppIds: [...editorSnapshot.current] } });
        } catch {
          /* The draft stays available while the portal reconnects. */
        }
      }
      const key = launcherErrorKey(caughtError);
      dispatch({
        type: "patch",
        patch: {
          appBarLayoutError:
            key && i18n.exists(key) ? translate(key) : translate("shell:appBarEditor.saveFailed"),
        },
      });
    } finally {
      dispatch({
        type: "patch",
        patch: { appBarLayoutSaving: false },
      });
    }
  }, [
    i18n,
    pinnedEligibleAppIds,
    savedPinnedApps,
    state.draftPinnedAppIds,
    translate,
    updateUser,
    user.csrf,
  ]);

  return {
    categories,
    draftItems,
    editorRef,
    launcherButtonRef,
    menuRef,
    onCloseEditor: () => {
      dispatch({ type: "patch", patch: { appBarEditorOpen: false } });
      launcherButtonRef.current?.focus();
    },
    onCloseLauncherMenus: () => dispatch({ type: "closeLauncherMenus" }),
    onMovePinnedApp: (appId: string, direction: -1 | 1) => dispatch({ type: "moveDraftPinned", appId, direction }),
    onOpenEditor: openAppBarEditor,
    onResetDraft: resetDraftPinnedApps,
    onRestoreDefaults: () => {
      void restoreDefaults();
    },
    onSaveLayout: () => {
      void saveAppBarLayout();
    },
    onToggleLauncher: () => dispatch({ type: "toggleLauncher" }),
    onTogglePinnedApp: (appId: string, checked: boolean) => {
      dispatch({ type: "toggleDraftPinned", appId, checked });
    },
    pinnedEligibleAppIds,
    pinnedItems,
    state,
    t: translate,
  };
}
