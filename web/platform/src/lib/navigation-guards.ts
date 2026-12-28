import { useLayoutEffect, useState } from "react";
import { flushSync } from "react-dom";
import type { createNavigationGuards } from "@miy/sdk";

// Guards of mounted app sessions; logout must ask each before leaving.
// The portal still confirms explicit navigation and sign-out for every app.
export const activeGuards = new Map<ReturnType<typeof createNavigationGuards>, () => boolean>();

// The recovery script also runs when the main entry fails to load. It asks
// the mounted app tabs and panel about drafts only when a person requests reload.
window.addEventListener("miy:check-build-reload", event => {
  if ([...activeGuards.values()].some(needsPrompt => needsPrompt())) event.preventDefault();
});

export function confirmLeaveAllApps() {
  return [...activeGuards.keys()].every((guards) => guards.confirmNavigation());
}

const removeFrames = new Set<() => void>();

export function useFrameDeparture() {
  const [leaving, setLeaving] = useState(false);
  useLayoutEffect(() => {
    const detach = () => setLeaving(true);
    removeFrames.add(detach);
    return () => { removeFrames.delete(detach); };
  }, []);
  return leaving;
}

// Called immediately before a confirmed full-page departure. Detach via
// React before location.assign so a child document cannot ask a second time.
// Cancellation and failed sign-out leave every frame and its drafts intact.
export function clearAllAppGuards() {
  for (const guards of activeGuards.keys()) guards.clear();
  if (!removeFrames.size) return;
  flushSync(() => { for (const remove of removeFrames) remove(); });
  // A browser may restore this exact document, including the cleared guards.
  // Obtain a fresh session and new frames instead of reusing detached ones.
  window.addEventListener("pageshow", event => {
    if (event.persisted) window.location.reload();
  }, { once: true });
}
