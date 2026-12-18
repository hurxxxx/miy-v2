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
  catalogReady,
  directoryOpen,
}: {
  currentPathname: string;
  user: User;
  visibleItems: AppBarAppItem[];
  catalogReady: boolean;
  directoryOpen: boolean;
}) {
  const { t, i18n } = useTranslation(["shell", "launcher", "common", "portal"]);
  const translate = t as unknown as AppBarTranslator;
  const { updateUser } = useSession();
  const [state, dispatch] = useReducer(appBarReducer, INITIAL_APP_BAR_STATE);
  const [categories, setCategories] = useState<LauncherCategoriesState>({ status: "idle", categories: null });
  const launcherButtonRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const editorRef = useRef<HTMLDialogElement>(null);
  const editorTrigger = useRef<HTMLElement | null>(null);
  const returnFocus = useCallback(() => {
    const trigger = editorTrigger.current;
    editorTrigger.current = null;
    (trigger?.isConnected ? trigger : launcherButtonRef.current)?.focus();
  }, []);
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
      editorTrigger.current = null;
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
      returnFocus();
    }

    document.addEventListener("mousedown", handlePointerDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("mousedown", handlePointerDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [anyOpen, returnFocus]);

  const [revision, setRevision] = useState(0);
  const needsCategories = directoryOpen || anyOpen;

  // Each opening reads the current arrangement; the last good one stays shown
  // while it loads.
  useEffect(() => {
    if (!needsCategories) return;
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
  }, [needsCategories, revision]);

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
    if (!catalogReady) return;
    const active = document.activeElement;
    editorTrigger.current = active instanceof HTMLElement && active !== document.body && !menuRef.current?.contains(active)
      ? active : launcherButtonRef.current;
    editorSnapshot.current = [...(savedPinnedApps ?? [])];
    dispatch({
      type: "patch",
      patch: {
        appBarEditorOpen: true,
        launcherOpen: false,
        appBarLayoutError: null,
        draftPinnedAppIds: [...editorSnapshot.current],
      },
    });
  }, [savedPinnedApps, catalogReady]);
  const resetDraftPinnedApps = () =>
    dispatch({ type: "patch", patch: { draftPinnedAppIds: [], appBarLayoutError: null } });
  // The home's "edit" opens the same editor as the launcher.
  useEffect(() => {
    window.addEventListener("miy:edit-shortcuts", openAppBarEditor);
    return () => window.removeEventListener("miy:edit-shortcuts", openAppBarEditor);
  }, [openAppBarEditor]);
  const saveAppBarLayout = useCallback(async (restoreDefaults: boolean) => {
    if (!catalogReady) return;
    dispatch({
      type: "patch",
      patch: { appBarLayoutError: null, appBarLayoutSaving: true },
    });
    try {
      const saved = restoreDefaults
        ? await restoreDefaultShortcuts(user.csrf, editorSnapshot.current)
        : await savePinnedApps(user.csrf, state.draftPinnedAppIds, editorSnapshot.current);
      updateUser(user.csrf, saved, ["pinnedApps"]);
      dispatch({
        type: "patch",
        patch: { appBarEditorOpen: false },
      });
      returnFocus();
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
    catalogReady,
    state.draftPinnedAppIds,
    returnFocus,
    translate,
    updateUser,
    user.csrf,
  ]);

  return {
    categories,
    refreshCategories: () => setRevision(n => n + 1),
    draftItems,
    editorRef,
    launcherButtonRef,
    menuRef,
    onCloseEditor: () => {
      dispatch({ type: "patch", patch: { appBarEditorOpen: false } });
      returnFocus();
    },
    onCloseLauncherMenus: () => dispatch({ type: "closeLauncherMenus" }),
    onMovePinnedApp: (appId: string, direction: -1 | 1) => dispatch({ type: "moveDraftPinned", appId, direction, eligible: pinnedEligibleAppIds }),
    onOpenEditor: openAppBarEditor,
    onResetDraft: resetDraftPinnedApps,
    onRestoreDefaults: () => {
      void saveAppBarLayout(true);
    },
    onSaveLayout: () => {
      void saveAppBarLayout(false);
    },
    onOpenLauncher: () => dispatch({ type: "patch", patch: { launcherOpen: true, appBarEditorOpen: false } }),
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
