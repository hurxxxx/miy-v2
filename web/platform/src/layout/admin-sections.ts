import { AppWindow, Cable, ClipboardList, Database, LayoutDashboard, LayoutGrid, LifeBuoy, Network, Rocket, UserRound, UsersRound } from "lucide-react";

/** The menu and command palette use the same set of administrator destinations. */
export const adminSections = [
  { id: "overview", to: "/admin", icon: LayoutDashboard, group: null },
  { id: "users", to: "/admin/users", icon: UserRound, group: "directory" },
  { id: "organization", to: "/admin/organization", icon: Network, group: "directory" },
  { id: "groups", to: "/admin/groups", icon: UsersRound, group: "directory" },
  { id: "apps", to: "/admin/apps", icon: AppWindow, group: "platform" },
  { id: "deployments", to: "/admin/deployments", icon: Rocket, group: "platform" },
  { id: "business", to: "/admin/business", icon: Cable, group: "platform" },
  { id: "launcher", to: "/admin/launcher", icon: LayoutGrid, group: "platform" },
  { id: "databases", to: "/admin/databases", icon: Database, group: "operations" },
  { id: "audit", to: "/admin/audit", icon: ClipboardList, group: "operations" },
  { id: "support", to: "/admin/support", icon: LifeBuoy, group: "operations" },
] as const;

export type AdminSectionId = (typeof adminSections)[number]["id"];
export function adminSection(path: string) {
  return adminSections.find(({ id, to }) => path === to || (id !== "overview" && path.startsWith(to + "/"))) ?? adminSections[0];
}
