import { appTarget } from "@miy/sdk";
import type { BrowserSurface, LoginOptions } from "../data/session";

export type Environment = "dev" | "prod";

export function developerSettingsUrl(
  user: { consoleOrigin: string; developerSettingsApps?: string[] },
  instance: string | null | undefined,
) {
  return instance && user.developerSettingsApps?.includes(instance)
    ? surfaceUrl(user.consoleOrigin, "/developer/apps/" + encodeURIComponent(instance) + "/settings")
    : undefined;
}

export function environmentPath(environment: string, app?: string | { appId: string; appInstanceId?: string | null }) {
  if (app && typeof app !== "string" && app.appInstanceId) return "/a/" + encodeURIComponent(app.appInstanceId);
  const legacy = typeof app === "string" ? app : app?.appId;
  return `/environments/${environment}` + (legacy ? `/apps/${encodeURIComponent(legacy)}` : "");
}

/** Generic console entry. Explicit links to an app, user directory or environment keep their destination. */
export function consoleEntryPath(manage: boolean, administrator: boolean, environment: string) {
  if (!manage) return "/cli/sessions";
  return administrator ? "/admin" : environmentPath(environment);
}

export function libraryPath(environment: string) {
  return environmentPath(environment) + "/library";
}

export function appLink(base: string, relative: string | null | undefined) {
  if (!relative) return undefined;
  try {
    return appTarget(base, relative);
  } catch {
    return undefined;
  }
}

/**
 * The only app environment a portal runs; the console runs no apps. A server from
 * before the dev portal split serves both environments on its portal.
 */
export function portalEnvironment(
  surface: BrowserSurface,
  legacyPortal = false,
): Environment | null {
  if (legacyPortal) return null;
  return surface === "portal" ? "prod" : surface === "dev_portal" ? "dev" : null;
}

/**
 * Pages without an explicit environment use the surface's own environment (the
 * console defaults to dev management). Legacy `/apps/{app}` links are dev apps.
 */
export function currentEnvironment(
  path: string,
  fallback: Environment = "dev",
): Environment | "invalid" {
  const parts = path.split("/");
  if (parts[1] === "apps") return "dev";
  if (parts[1] !== "environments") return fallback;
  return parts[2] === "dev" || parts[2] === "prod" ? parts[2] : "invalid";
}

/** The environment a path explicitly names, or null for platform pages. */
export function pathEnvironment(path: string): Environment | null {
  const first = path.split("/")[1];
  if (first === "apps") return "dev";
  if (first !== "environments") return null;
  const environment = currentEnvironment(path);
  return environment === "invalid" ? null : environment;
}

export function environmentOrigin(
  options: Pick<LoginOptions, "portalOrigin" | "devPortalOrigin">,
  environment: Environment,
) {
  return environment === "prod" ? options.portalOrigin : options.devPortalOrigin;
}

export function isCliApprovalPath(path: string | null | undefined) {
  return !!path && /^\/cli\/(authorize|device)\/[^/?#\\]+$/.test(path);
}

function isDeveloperSettings(path: string) {
  return /^\/developer\/apps\/[0-9a-f-]{36}\/settings$/.test(path);
}

export function isConsolePath(path: string) {
  const normalized = path.replace(/\/+$/, "");
  return isDeveloperSettings(normalized) || isAdminPath(normalized) || normalized === "/cli/apps/new" || normalized === "/cli/sessions" || normalized === "/signup" ||
    isAccountLinkPath(normalized) ||
    /^\/cli\/(authorize|device)(?:\/|$)/.test(normalized);
}

export function isAdminPath(path: string) {
  return path === "/admin" || path.startsWith("/admin/");
}

/** Restore only known pages on the surface that started sign-in. */
export function loginReturnPath(target: string | null, origin: string, surface: BrowserSurface) {
  if (!target?.startsWith("/") || target.startsWith("//")) return null;
  try {
    const url = new URL(target, origin);
    if (url.origin !== origin) return null;
    if (/^\/(?:settings(?:\/[^/]+)?|search)\/?$/.test(url.pathname)) return url.pathname + url.search + url.hash;
    if (surface === "console") {
      if (isDeveloperSettings(url.pathname) || url.pathname === "/cli/apps/new" || url.pathname === "/cli/sessions" ||
        isCliApprovalPath(url.pathname) || /^\/environments\/(dev|prod)$/.test(url.pathname)) return url.pathname;
      return isAdminPath(url.pathname) ? url.pathname + url.search + url.hash : null;
    }
    if (url.pathname === "/business/download" && /^#[0-9a-f-]{36}$/.test(url.hash)) return url.pathname + url.hash;
    if (surface === "portal" && /^\/materials(?:\/[A-Za-z0-9_-]{1,100})?\/?$/.test(url.pathname))
      return url.pathname + url.search + url.hash;
    if (/^\/inspect\/[0-9a-f-]{36}$/.test(url.pathname)) return url.pathname;
    if (surface === "dev_portal" && previewReturnPath(url.pathname)) return url.pathname;
    const environment = surface === "portal" ? "prod" : "dev";
    const requested = pathEnvironment(url.pathname);
    if (requested && requested !== environment) return null;
    if (!isAppPath(url.pathname) && url.pathname !== environmentPath(environment) && url.pathname !== libraryPath(environment)) return null;
    return url.pathname + url.search + url.hash;
  } catch {
    return null;
  }
}

// Keep deep links within the tab and origin that initiated the sign-in.
// Browsers with site storage disabled can still use the login page.
export function savedLoginReturn() {
  try { return sessionStorage.getItem("miy.returnTo"); } catch { return null; }
}

export function saveLoginReturn(target: string | null) {
  try {
    if (target) sessionStorage.setItem("miy.returnTo", target);
    else sessionStorage.removeItem("miy.returnTo");
  } catch { /* Storage is unavailable in this browser. */ }
}

/** Invitation and password reset pages: public, and served by the console only. */
export function isAccountLinkPath(path: string) {
  const normalized = path.replace(/\/+$/, "");
  return normalized === "/join" || normalized === "/reset-password";
}

export function isAppPath(path: string) {
  return /^\/(?:a|(?:environments\/[^/]+\/)?apps)(?:\/|$)/.test(path);
}

/** Setting pathname cannot turn app input into an authority, query or fragment. */
export function surfaceUrl(origin: string, path = "/", search = "", hash = "") {
  const url = new URL(origin);
  url.pathname = path;
  url.search = search;
  url.hash = hash;
  return url.href;
}

// getRandomValues is available on internal HTTP origins as well as HTTPS.
// randomUUID requires a secure context and would break runtime controls on IP HTTP.
export function requestId() {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6]! & 0x0f) | 0x40;
  bytes[8] = (bytes[8]! & 0x3f) | 0x80;
  const hex = Array.from(bytes, (value) => value.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

/** Only the platform's local preview flow may resume here after dev sign-in. */
export function previewReturnPath(path: string | null) {
  return path && /^\/preview\/login\/[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(path) ? path : null;
}
