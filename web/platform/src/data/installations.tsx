import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { UI_CONTRACT, isApiError, request, type AppDistribution, type Installation } from "@miy/sdk";
import { useSession, useSurface, useUser } from "./session";

/** Portal translation keys of the distribution labels, in display order. */
export const distributionLabelKeys = {
  default_official: "installations.distributions.default_official",
  optional_official: "installations.distributions.optional_official",
  organization: "installations.distributions.organization",
} satisfies Record<AppDistribution, string>;

/**
 * Installations visible to the signed-in user, as decided by the server.
 * `items` stays null until the first successful read so a failure is never
 * presented as an empty list; a later failure keeps the last list as stale.
 */
export type InstallationsState<T = Installation> = {
  status: "loading" | "ready" | "error";
  items: T[] | null;
  error?: string;
  updatedAt?: number;
};

/**
 * Runtime view for the user's manageable installations. The company switch blocks use, not runtime control, so a
 * disabled app stays here; `canOpen` is the server's current decision about opening it.
 */
export type ManagedInstallation = Installation & { appDisabled: boolean; canOpen: boolean };

type InstallationsContextValue = InstallationsState & { refresh: () => Promise<void> };

const InstallationsContext = createContext<InstallationsContextValue | null>(null);

// Latest request wins: an older response never replaces a newer one.
function useServerList<T>(path: string) {
  const { csrf } = useUser();
  const { verifySession } = useSession();
  const [state, setState] = useState<InstallationsState<T>>({ status: "loading", items: null });
  const sequence = useRef(0);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const refresh = useCallback(async () => {
    const id = ++sequence.current;
    try {
      const items = await request<T[]>(path);
      if (!mounted.current || id !== sequence.current) return;
      if (!Array.isArray(items)) throw new Error("invalid_installations");
      setState({ status: "ready", items, updatedAt: Date.now() });
    } catch (error) {
      if (!mounted.current || id !== sequence.current) return;
      if (isApiError(error) && error.status === 401) verifySession(csrf);
      setState((previous) => ({
        ...previous,
        status: "error",
        error: error instanceof Error ? error.message : "network_error",
      }));
    }
  }, [path, csrf, verifySession]);
  return useMemo(() => ({ ...state, refresh }), [state, refresh]);
}

// Keep polls sequential: a slow response must be allowed to settle before another
// poll supersedes it. Explicit refreshes still use latest-wins.
function usePolling(refresh: () => Promise<void>, intervalMs: number, enabled = true) {
  useEffect(() => {
    if (!enabled) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      await refresh();
      if (active) timer = setTimeout(poll, intervalMs);
    }
    timer = setTimeout(poll, intervalMs);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [refresh, intervalMs, enabled]);
}

export function InstallationsProvider({ children }: { children: ReactNode }) {
  const { surface } = useSurface();
  const value = useServerList<Installation>(surface === "console" ? "/api/v1/runtime/installations" : "/api/v1/installations");
  const { refresh } = value;
  useEffect(() => { if (surface !== "console") void refresh(); }, [surface, refresh]);
  usePolling(refresh, 3000, surface !== "console");
  return <InstallationsContext.Provider value={value}>{children}</InstallationsContext.Provider>;
}

export function useInstallations() {
  const value = useContext(InstallationsContext);
  if (!value) throw new Error("useInstallations outside InstallationsProvider");
  return value;
}

/** Manageable runtime list, loaded on mount and kept fresh while mounted. */
export function useManagedInstallations(intervalMs = 3000) {
  const value = useServerList<ManagedInstallation>("/api/v1/runtime/installations");
  const { refresh } = value;
  useEffect(() => {
    void refresh();
  }, [refresh]);
  usePolling(refresh, intervalMs);
  return value;
}

export function runtimeAvailable(app: Installation) {
  // Inspection is a separate destination. It cannot satisfy an app launch.
  return app.canOpen !== false && !app.inspectionOnly && (app.kind !== "docker_app" || app.runtimeStatus === "running");
}

// An admitted editor can predate several releases of the same installation.
// A missing worker may mean an interrupted activation. Keep its form available
// to copy without granting a new launch or access to the new release.
export function editorInterruption(open: Installation, current: Installation) {
  if (current.id !== open.id || current.appId !== open.appId || current.environment !== open.environment ||
      current.canOpen !== true || current.inspectionOnly || current.ui.contractVersion !== UI_CONTRACT || current.appDisabled) return;
  if (["deploying", "starting", "recovery_required"].includes(current.runtimeStatus))
    return current.updateInProgress ? "updating" : "recoveryDraft";
}

export function installationsIn(items: Installation[] | null, environment: string) {
  return (items ?? []).filter((app) => app.environment === environment && app.runtimeStatus !== "removed");
}
