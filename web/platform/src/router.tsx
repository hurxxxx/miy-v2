import { lazy, Suspense, type ReactNode } from "react";
import { createRootRoute, createRoute, createRouter, defaultParseSearch, defaultStringifySearch } from "@tanstack/react-router";
import { Shell } from "./layout/Shell";
import { Home } from "./pages/Home";
import { AppLibrary } from "./pages/AppLibrary";
import { CliAppRegistration } from "./pages/CliAppRegistration";
import { CliInstall } from "./pages/CliInstall";
import { CliAuthorize, CliDeviceApprove } from "./pages/CliAuthorize";
import { useSurface, useUser } from "./data/session";
import { DeveloperSettings } from "./pages/DeveloperSettings";
import { CliSessions } from "./pages/CliSessions";
import { SettingsPage } from "./pages/settings/SettingsPage";
import { Search } from "./pages/Search";
import { Loading } from "./ui";

// The console never imports the remote runtime module, including through a direct
// business-app URL. Shell rejects those URLs before rendering this route.
const Admin = lazy(() => import("./pages/Admin").then((module) => ({ default: module.Admin })));
const Management = lazy(() => import("./pages/ManagedApps").then((module) => ({ default: module.ManagedApps })));
function ManagedApps() {
  return <Suspense fallback={<Loading />}><Management /></Suspense>;
}
// The authenticated shell owns the persistent app frames.
function AppRoute() { return null; }
function AdminRoute() {
  if (useSurface().surface !== "console") return null;
  return <Suspense fallback={<Loading />}><Admin /></Suspense>;
}
function SearchRoute() {
  // The console has no business apps to search.
  return useSurface().surface === "console" ? <ManagedApps /> : <Search />;
}
function HomeRoute() {
  const surface = useSurface().surface;
  const user = useUser();
  if (surface !== "console") return <Home />;
  return user.admin ? <AdminRoute /> : <ManagedApps />;
}
function EnvironmentRoute() {
  return useSurface().surface === "console" ? <ManagedApps /> : <Home />;
}

const Inspection = lazy(() => import("./inspection/Inspection"));
function InspectionRoute() {
  if (useSurface().surface === "console") return <HomeRoute />;
  return <Suspense fallback={<Loading />}><Inspection /></Suspense>;
}

const FileDownload = lazy(() => import("./business/FileDownload"));
function FileDownloadRoute() {
  if (useSurface().surface === "console") return <HomeRoute />;
  return <Suspense fallback={<Loading />}><FileDownload /></Suspense>;
}

const Materials = lazy(() => import("./materials/Materials"));
function MaterialsRoute() {
  if (useSurface().surface !== "portal") return <HomeRoute />;
  return <Suspense fallback={<Loading />}><Materials /></Suspense>;
}

const root = createRootRoute({ component: Shell });
const page = (path: string, component: () => ReactNode) =>
  createRoute({ getParentRoute: () => root, path, component });

const adminAppPage = (path: "/admin/apps" | "/admin/apps/$appId" | "/admin/apps/$appId/$tab") =>
  createRoute({
    getParentRoute: () => root, path, component: AdminRoute,
    validateSearch: (search): {
      environment?: "dev" | "prod"; q?: string; distribution?: string; usage?: string; appPage?: number;
    } => ({
      environment: search.environment === "dev" || search.environment === "prod" ? search.environment : undefined,
      q: typeof search.q === "string" ? search.q.slice(0, 200) : undefined,
      distribution: search.distribution === "default_official" || search.distribution === "optional_official" ||
        search.distribution === "organization" ? search.distribution : undefined,
      usage: search.usage === "allowed" || search.usage === "disabled" ? search.usage : undefined,
      appPage: typeof search.appPage === "number" && Number.isSafeInteger(search.appPage) && search.appPage > 1
        ? search.appPage : undefined,
    }),
  });

// Paths are a compatibility contract: environment URLs, legacy /apps, CLI approval and admin.
export const router = createRouter({
  // q is literal search text, including values that happen to be valid JSON.
  parseSearch: (search) => {
    const params = defaultParseSearch(search);
    const q = new URLSearchParams(search).get("q");
    return q === null ? params : { ...params, q };
  },
  stringifySearch: (search) => {
    const encoded = defaultStringifySearch(search);
    if (typeof search.q !== "string") return encoded;
    const params = new URLSearchParams(encoded);
    params.set("q", search.q);
    return `?${params}`;
  },
  routeTree: root.addChildren([
    page("/", HomeRoute),
    page("/materials", MaterialsRoute),
    page("/business/download", FileDownloadRoute),
    page("/materials/$materialId", MaterialsRoute),
    page("/environments/$environment/library", () =>
      useSurface().surface === "console" ? <ManagedApps /> : <AppLibrary />),
    page("/inspect/$installationId", InspectionRoute),
    page("/apps/$appId/$", AppRoute),
    page("/apps/$appId", AppRoute),
    page("/a/$appInstanceId/$", AppRoute),
    page("/a/$appInstanceId", AppRoute),
    page("/environments/$environment", EnvironmentRoute),
    page("/environments/$environment/apps/$appId", AppRoute),
    page("/environments/$environment/apps/$appId/$", AppRoute),
    page("/developer/apps/$appInstanceId/settings", DeveloperSettings),
    page("/cli/install", CliInstall),
    page("/cli/apps/new", CliAppRegistration),
    page("/cli/authorize/$id", CliAuthorize),
    page("/cli/device/$id", CliDeviceApprove),
    page("/cli/sessions", CliSessions),
    page("/admin", AdminRoute),
    page("/admin/users", AdminRoute),
    page("/admin/organization", AdminRoute),
    page("/admin/groups", AdminRoute),
    adminAppPage("/admin/apps"),
    page("/admin/deployments", AdminRoute),
    page("/admin/deployments/$appId", AdminRoute),
    adminAppPage("/admin/apps/$appId"),
    adminAppPage("/admin/apps/$appId/$tab"),
    page("/admin/business", AdminRoute),
    page("/admin/launcher", AdminRoute),
    page("/admin/databases", AdminRoute),
    page("/admin/audit", AdminRoute),
    page("/admin/support", AdminRoute),
    page("/settings", SettingsPage),
    page("/settings/$section", SettingsPage),
    page("/search", SearchRoute),
    // The end of a user switch; the shell renders it before any session check.
    page("/preview/login/$id", () => null),
    page("/switch-user", () => null),
    // Public account-link pages; the shell renders them before any session check.
    page("/signup", () => null),
    page("/join", () => null),
    page("/reset-password", () => null),
  ]),
});
