import { useEffect, useState } from "react";
import { request } from "@miy/sdk";
import { useSession } from "./session";

/** One of the signed-in person's own apps (GET /api/v1/me/making). */
export type MadeApp = {
  appId: string;
  appInstanceId: string | null;
  appKey: string | null;
  name: string;
  iconKey: string | null;
  testable: boolean;
  inReview: boolean;
  inUse: boolean;
};
export type Making = { connected: boolean; apps: MadeApp[] };

/**
 * Whether this person's AI coding tool is connected and which apps they made.
 * Presentation only. `undefined` while reading; `null` when unknown, on another
 * origin or after a failure: pages then leave the connection state out.
 */
export function useMaking(signedIn = true, intervalMs?: number) {
  // The install page is public: it can show before the surface is known.
  const surface = useSession().options?.surface;
  const enabled = signedIn && surface === "portal";
  const [making, setMaking] = useState<Making | null>();
  useEffect(() => {
    if (!enabled) return;
    let current: AbortController | undefined;
    const refresh = () => {
      if (document.visibilityState !== "visible") return;
      current?.abort();
      const controller = new AbortController();
      current = controller;
      request<Making>("/api/v1/me/making", undefined, { signal: controller.signal })
        .then(value => { if (!controller.signal.aborted) setMaking(Array.isArray(value?.apps) ? value : null); })
        .catch(() => { if (!controller.signal.aborted) setMaking(null); });
    };
    refresh();
    document.addEventListener("visibilitychange", refresh);
    const timer = intervalMs ? window.setInterval(refresh, intervalMs) : undefined;
    return () => {
      current?.abort();
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [enabled, intervalMs]);
  return enabled ? making : null;
}
