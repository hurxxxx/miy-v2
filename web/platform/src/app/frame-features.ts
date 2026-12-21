import type { AppFrameLaunch } from "@miy/sdk";

import { isBrowserPermission } from "./browser-permissions";

const CHECK_MS = 10_000;
const RETRY_WINDOW_MS = 60_000;

function devices(launch: AppFrameLaunch) {
  const allowed = Array.isArray(launch.allow) ? launch.allow : [];
  return [...new Set(allowed.filter(feature => typeof feature === "string" && isBrowserPermission("frame:" + feature)))];
}

/** Only Core-approved browser features, bound to this exact frame origin. */
export function frameAllow(launch: AppFrameLaunch | undefined): string | undefined {
  if (!launch) return undefined;
  try {
    const { origin, protocol } = new URL(launch.frameOrigin);
    if (origin !== launch.frameOrigin || !["https:", "http:"].includes(protocol)) return undefined;
    return devices(launch).map(feature => feature + " " + origin).join("; ") || undefined;
  } catch {
    return undefined;
  }
}

/**
 * Changing iframe.allow cannot withdraw a permission from a loaded document.
 * Only delegated frames need this check. New approvals wait for a new launch.
 * A brief outage preserves the document and its input while we retry.
 */
export function watchFrameFeatures(
  launch: AppFrameLaunch,
  frame: HTMLIFrameElement,
  retrying: (value: boolean) => void,
  end: () => void,
) {
  if (!frameAllow(launch)) return;
  const original = devices(launch);
  const controller = new AbortController();
  let pending = false;
  let deadline: number | undefined;
  function expire() {
    if (controller.signal.aborted) return;
    stop();
    end();
  }
  async function check() {
    // The initial same-origin about:blank has no session. A focus event
    // during form submission must not be mistaken for a revoked frame.
    if (pending || controller.signal.aborted || frame.contentDocument !== null) return;
    pending = true;
    try {
      const response = await fetch("/api/v1/app-frames/" + encodeURIComponent(launch.frameId), {
        credentials: "same-origin",
        cache: "no-store",
        signal: AbortSignal.any([controller.signal, AbortSignal.timeout(5_000)]),
      });
      if ([401, 403, 404, 409, 410].includes(response.status)) return expire();
      if (!response.ok) throw new Error("frame_features_unavailable");
      const value: unknown = await response.json();
      if (controller.signal.aborted) return;
      const allowed = (value as { allow?: unknown } | null)?.allow;
      if (!Array.isArray(allowed) || !original.every(feature => allowed.includes(feature))) return expire();
      window.clearTimeout(deadline);
      deadline = undefined;
      retrying(false);
    } catch {
      if (controller.signal.aborted || deadline !== undefined) return;
      retrying(true);
      deadline = window.setTimeout(expire, RETRY_WINDOW_MS);
    } finally {
      pending = false;
    }
  }
  function visible() {
    if (document.visibilityState === "visible") void check();
  }
  // Wait for the form navigation to establish a frame session. Revalidate on
  // return from the background even if the browser suspended its timers.
  const timer = window.setInterval(check, CHECK_MS);
  frame.addEventListener("load", check);
  window.addEventListener("pageshow", visible);
  window.addEventListener("focus", visible);
  document.addEventListener("visibilitychange", visible);
  function stop() {
    controller.abort();
    window.clearInterval(timer);
    window.clearTimeout(deadline);
    frame.removeEventListener("load", check);
    window.removeEventListener("pageshow", visible);
    window.removeEventListener("focus", visible);
    document.removeEventListener("visibilitychange", visible);
  }
  return stop;
}
