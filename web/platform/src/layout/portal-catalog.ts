import type { Installation } from "@miy/sdk";
import type { TFunction } from "i18next";
import { distributionLabelKeys, runtimeAvailable } from "../data/installations";
import type { User } from "../data/session";
import { developerSettingsUrl } from "../lib/paths";
import { resources } from "../platform/i18n/resources";
import { appIconKey, monograms } from "../ui";
import type { AppBarAppItem } from "./app-bar-model";

const normalizeName = (name: string) => name.normalize("NFKC").toLowerCase().replace(/\s+/g, "");

// A multilingual team can use either language to find the same app. Only
// translate the first (display) term. Build the search index once, independently
// of the three-second installation refresh.
type AppKind = keyof typeof resources["ko-KR"]["portal"]["appTerms"];
const synonyms = new Map<string, { key: AppKind; aliases: string[] }>();
for (const key of Object.keys(resources["ko-KR"].portal.appTerms) as AppKind[]) {
  const aliases = [key, ...Object.values(resources).flatMap(locale => locale.portal.appTerms[key].split("|"))];
  for (const alias of aliases) synonyms.set(normalizeName(alias), { key, aliases });
}

// Local presentation only. A saved organization layout always takes priority.
// Exact names and standard icon keys are signals, never a grant or a trust label.
const categoryKinds = [
  { id: "communication", iconKey: "messages-square", names: ["messenger", "board", "whiteboard", "mail", "chat"], icons: ["message-square", "messages-square", "mail", "megaphone", "newspaper"] },
  { id: "documents", iconKey: "folder-open", names: ["docs", "drive", "spreadsheet", "wiki"], icons: ["book-open", "file-text", "folder", "folder-open", "sheet"] },
  { id: "operations", iconKey: "target", names: ["planner", "pms", "plm", "calendar", "tasks"], icons: ["target", "folder-kanban", "calendar", "clipboard-list", "briefcase"] },
  { id: "people", iconKey: "users", names: ["hr", "hrm"], icons: ["users", "users-round", "contact"] },
  { id: "finance", iconKey: "banknote", names: ["expenses", "accounting", "payroll"], icons: ["banknote", "calculator", "wallet", "receipt"] },
  { id: "sales", iconKey: "briefcase", names: ["crm", "sales"], icons: ["handshake", "shopping-cart"] },
  { id: "development", iconKey: "flask-conical", names: [], icons: ["monitor-cog", "folder-code", "terminal", "code", "flask-conical"] },
] as const;

function defaultGroups(t: TFunction<"portal">) {
  const titles = {
    communication: t("portal:appGroups.communication"),
    documents: t("portal:appGroups.documents"),
    operations: t("portal:appGroups.operations"),
    people: t("portal:appGroups.people"),
    finance: t("portal:appGroups.finance"),
    sales: t("portal:appGroups.sales"),
    development: t("portal:appGroups.development"),
  };
  const groups = categoryKinds.map((kind, order) => ({
    id: "suggested-" + kind.id, title: titles[kind.id], iconKey: kind.iconKey, order,
  }));
  return (names: string[], icon: string | null | undefined, testApp: boolean) => {
    const byName = categoryKinds.findIndex(kind => kind.names.some(name => names.includes(name)));
    const byIcon = categoryKinds.findIndex(kind => kind.icons.some(key => key === icon));
    return groups[byName >= 0 ? byName : byIcon] ?? (testApp ? groups.find(group => group.id === "suggested-development") : undefined);
  };
}

export function portalCatalog(apps: Installation[], user: User, t: TFunction<"portal">) {
  const marks = monograms(apps.map(app => ({ key: app.id, name: app.name })));
  const counts = new Map<string, number>();
  for (const app of apps) counts.set(app.name, (counts.get(app.name) ?? 0) + 1);
  const defaultGroup = defaultGroups(t);
  const items = apps.map((app): AppBarAppItem => {
    const qualifier = counts.get(app.name)! > 1
      ? [app.appKey ?? app.appId, app.ownerSubject].filter(Boolean).join(" · ")
      : undefined;
    const distributionLabel = t(distributionLabelKeys[app.distribution ?? "organization"]);
    const names = [app.name, app.manifestName, app.appKey, app.appId].filter((s): s is string => !!s);
    const normalized = names.map(normalizeName);
    const matches = normalized.flatMap(name => synonyms.get(name) ?? []);
    const aliases = new Set(matches.flatMap(match => match.aliases));
    const kind = app.distribution?.endsWith("_official") && synonyms.get(app.appId)?.key;
    const purpose = kind ? t(`portal:appTerms.${kind}`).split("|")[0] : undefined;
    const iconKey = appIconKey(app);
    const suggestedGroup = defaultGroup([...normalized, ...matches.map(match => match.key)], iconKey,
      app.environment === "dev" && !!app.devVisibility);
    const subtitle = app.canInspect && (app.inspectionOnly || !runtimeAvailable(app)) ? t("portal:inspection.only")
      : !runtimeAvailable(app) ? t("portal:shortcuts.unavailable")
      : app.environment === "dev" && app.devVisibility
        ? t(app.devVisibility === "shared" ? "home.sharedDevApp" : "home.privateDevApp")
        : app.manifestName && app.manifestName !== app.name ? app.manifestName
        : purpose ?? distributionLabel;
    return {
      id: app.appId,
      title: qualifier ? app.name + " · " + qualifier : app.name,
      qualifier, subtitle, distributionLabel,
      mark: marks.get(app.id) ?? "?",
      iconKey, suggestedGroup,
      keywords: [...names, ...aliases, ...(app.panels ?? []).map(panel => panel.title)],
      settingsUrl: app.environment === "dev" ? developerSettingsUrl(user, app.appInstanceId) : undefined,
    };
  });
  return {
    apps, marks, items,
    installations: new Map(apps.map(app => [app.appId, app])),
    byId: new Map(apps.map((app, index) => [app.id, items[index]!])),
  };
}
