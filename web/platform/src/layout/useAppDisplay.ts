import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { PANEL_MEDIA } from "../components/panels/SidePanel";

type Layout = "standard" | "icons" | "hidden";

function readLayout(key: string): Layout {
  try {
    const stored = window.localStorage.getItem(key);
    if (stored === "icons" || stored === "hidden" || stored === "standard") return stored;
  } catch { /* Storage may be disabled. */ }
  return "icons";
}

/** Local display preferences only. Never save app locations, content or frame sessions. */
export function useAppDisplay(userId: string, environment: string, installationId?: string) {
  const [desktop, setDesktop] = useState(() => window.matchMedia(PANEL_MEDIA).matches);
  useEffect(() => {
    const media = window.matchMedia(PANEL_MEDIA);
    const update = () => setDesktop(media.matches);
    media.addEventListener("change", update);
    update();
    return () => media.removeEventListener("change", update);
  }, []);

  const key = desktop && installationId
    ? "miy.appDisplay.v1:" + JSON.stringify([userId, environment, installationId])
    : undefined;
  const [choices, setChoices] = useState<Record<string, Layout>>({});
  const layout = useMemo(() => key ? choices[key] ?? readLayout(key) : "standard", [key, choices]);
  const choose = (value: Layout) => {
    if (!key) return;
    setChoices(previous => ({ ...previous, [key]: value }));
    try {
      if (value === "icons") window.localStorage.removeItem(key);
      else window.localStorage.setItem(key, value);
    } catch { /* The in-memory choice remains in effect. */ }
  };

  // Fullscreen belongs to the portal, never to the app origin. Keep a window-sized
  // layout if the browser declines the request. Only a user action can enter it.
  const requested = useRef(false);
  const [fullKey, setFullKey] = useState<string>();
  const full = !!key && fullKey === key;
  const exit = useCallback(() => {
    requested.current = false;
    setFullKey(undefined);
    if (document.fullscreenElement === document.documentElement)
      void document.exitFullscreen().catch(() => {});
  }, []);
  const enter = () => {
    if (!key) return;
    requested.current = true;
    setFullKey(key);
    if (document.fullscreenEnabled && !document.fullscreenElement) {
      void document.documentElement.requestFullscreen().then(() => {
        // The user can leave this app while the browser processes the request.
        if (!requested.current && document.fullscreenElement === document.documentElement)
          return document.exitFullscreen();
      }).catch(() => {});
    }
  };
  useLayoutEffect(() => {
    if (!fullKey) return;
    if (fullKey !== key) {
      exit();
      return;
    }
    const changed = () => {
      if (!document.fullscreenElement) exit();
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented && !event.isComposing &&
          !document.querySelector('[role="dialog"], dialog[open]')) exit();
    };
    document.addEventListener("fullscreenchange", changed);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("fullscreenchange", changed);
      document.removeEventListener("keydown", escape);
    };
  }, [key, fullKey, exit]);
  useLayoutEffect(() => () => {
    const wasRequested = requested.current;
    requested.current = false;
    if (wasRequested && document.fullscreenElement === document.documentElement)
      void document.exitFullscreen().catch(() => {});
  }, []);

  return {
    desktop, enabled: !!key, layout, full, enter, exit,
    wide: full || layout !== "standard",
    toggleWide: () => choose(layout === "standard" ? "icons" : "standard"),
    toggleRail: () => choose(layout === "hidden" ? "icons" : "hidden"),
  };
}
