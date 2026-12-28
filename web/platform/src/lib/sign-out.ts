import { useState } from "react";
import { request } from "@miy/sdk";
import { clearReviewDraft } from "../data/review-draft";
import { clearAllAppGuards, confirmLeaveAllApps } from "./navigation-guards";

/** Sign out of this surface, asking first when an open app has unsaved work. */
export async function signOut(csrf: string, scope: "browser" | "local" | "all" = "browser") {
  if (!confirmLeaveAllApps()) return;
  const data = await request<{ redirect: string }>(scope === "browser" ? "/auth/logout" : "/auth/logout?scope=" + scope, csrf, { method: "POST" });
  clearReviewDraft();
  clearAllAppGuards();
  window.location.assign(data.redirect);
}

/** Keep the current document usable if the request fails, including its drafts. */
export function useBrowserSignOut(csrf: string) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const start = async () => {
    if (busy) return;
    setBusy(true);
    setFailed(false);
    try { await signOut(csrf); }
    catch { setFailed(true); }
    finally { setBusy(false); }
  };
  return { start, busy, failed, dismiss: () => setFailed(false) };
}

/** Leave for another page of the sign-in server (e.g. its password form). */
export function leaveForIdentityProvider(href: string) {
  if (!confirmLeaveAllApps()) return;
  clearAllAppGuards();
  window.location.assign(href);
}
