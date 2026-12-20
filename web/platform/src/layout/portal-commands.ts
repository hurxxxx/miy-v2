import type { TFunction } from "i18next";
import type { Command } from "../components/CommandPalette";
import { adminSections } from "./admin-sections";
import { runtimeAvailable } from "../data/installations";
import { appLink, environmentPath } from "../lib/paths";
import type { AppBarAppItem } from "./app-bar-model";
import { byInstallation, type PortalDirectory } from "./portal-directory";

export function portalCommands({ directory, t, environment, isConsole, admin, materials, appHref, go }: {
  directory: PortalDirectory;
  t: TFunction<"portal">;
  environment: string;
  isConsole: boolean;
  admin: boolean;
  materials: boolean;
  appHref: (id: string) => string;
  go: (href: string) => void;
}): Command[] {
  const pages: Command[] = [
    { id: "home", label: t("portal:commandPalette.home"), run: () => go(environmentPath(environment)) },
    { id: "settings", label: t("portal:commandPalette.settings"), run: () => go("/settings") },
  ];
  if (isConsole) {
    if (admin) {
      // Console searches are navigation-only. No account data or mutating action in the palette.
      pages.shift();
      pages.unshift(...adminSections.map(({ id, to }) => ({
        id: "admin-" + id,
        label: id === "overview" ? t("portal:commandPalette.admin") : t(`console:navigation.sections.${id}`),
        keywords: t(`console:navigation.keywords.${id}`),
        run: () => go(to),
      })));
      for (const env of ["dev", "prod"] as const) pages.push({
        id: "managed-" + env, label: t(`portal:shell.environments.${env}`),
        keywords: t("portal:managedApps.title"), run: () => go(environmentPath(env)),
      });
    }
    return [...pages,
      { id: "cli-sessions", label: t("portal:commandPalette.cliSessions"), run: () => go("/cli/sessions") },
      { id: "cli-install", label: t("portal:shell.cliInstall"), run: () => go("/cli/install") },
    ];
  }
  if (materials) pages.push({ id: "materials", label: t("portal:materials.title"), run: () => go("/materials") });
  const { groups, opened, recent } = directory;
  const category = new Map(groups.flatMap(group => group.items.map(item => [item.id, group.title] as const)));
  const result: Command[] = [];
  const added = new Set<string>();
  function append(section: string, entries: AppBarAppItem[]) {
    for (const item of entries) {
      const app = directory.installations.get(item.id);
      if (!app || added.has(item.id) || !runtimeAvailable(app)) continue;
      added.add(item.id);
      result.push({
        id: "app-" + item.id, label: item.title, hint: item.subtitle, section, item, appId: item.id,
        keywords: [item.id, category.get(item.id), ...(item.keywords ?? [])].join(" "),
        run: () => go(appHref(item.id)),
      });
    }
  }
  append(t("portal:appFrame.tabs"), byInstallation(directory, opened));
  append(t("portal:shortcuts.recentApps"), byInstallation(directory, recent?.apps ?? []).slice(0, 4));
  append(t("portal:shortcuts.title"), directory.pinned);
  for (const [index, visit] of (recent?.items ?? []).entries()) {
    const item = directory.byId.get(visit.installationId);
    const app = item && directory.installations.get(item.id);
    const href = app && appLink(environmentPath(environment, app), visit.path);
    if (!item || !app || !href || !runtimeAvailable(app)) continue;
    result.push({ id: "resume-" + index, label: visit.title, hint: item.title,
      section: t("portal:shortcuts.resume"), item, run: () => go(href) });
  }
  append(t("portal:desktop.moreApps"), directory.items);
  return [...result, ...pages.map(page => ({ ...page, section: t("portal:desktop.pages") }))];
}
