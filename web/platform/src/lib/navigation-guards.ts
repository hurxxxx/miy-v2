import type { createNavigationGuards } from "@miy/sdk";

// Guards of mounted app sessions; logout must ask each before leaving.
export const activeGuards = new Set<ReturnType<typeof createNavigationGuards>>();

// The recovery script also runs when the main entry fails to load. It asks
// the mounted app tabs and panel about drafts only when a person requests reload.
window.addEventListener("miy:check-build-reload", event => {
  if ([...activeGuards].some(guards => guards.message())) event.preventDefault();
});

export function confirmLeaveAllApps() {
  return [...activeGuards].every((guards) => guards.confirmNavigation());
}

export function clearAllAppGuards() {
  for (const guards of activeGuards) guards.clear();
}
