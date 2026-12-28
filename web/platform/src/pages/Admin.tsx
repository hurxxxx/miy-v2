import { useState } from "react";
import { useLocation } from "@tanstack/react-router";
import { adminSection, type AdminSectionId } from "../layout/admin-sections";
import { useTranslation } from "react-i18next";
import { useSurface, useUser } from "../data/session";
import { Panel } from "../ui";
import { AdminApps } from "./AdminApps";
import { AssignedReview } from "../deployments/AssignedReviews";
import { Deployments } from "../deployments/Deployments";
import { AdminDatabases } from "./AdminDatabases";
import { AuditLog } from "./AdminAudit";
import { OrganizationAdmin, PermissionGroupsAdmin } from "./AdminGroups";
import { LauncherCategoriesAdmin } from "./AdminLauncher";
import { AdminOverview } from "./AdminOverview";
import { SupportReports } from "./AdminReports";
import { UserAdmin } from "./AdminUsers";

export function Admin() {
  const { t } = useTranslation("console");
  const user = useUser();
  const { surface } = useSurface();
  const pathname = useLocation({ select: (location) => location.pathname });
  if (surface === "console" && !user.admin && /^\/admin\/deployments\/[^/]+$/.test(pathname)) {
    return <AssignedReview key={pathname} csrf={user.csrf} />;
  }
  if (surface !== "console" || !user.admin) {
    return <Panel title={t("admin.adminRequired")}><p>{t("admin.signInAsAdmin")}</p></Panel>;
  }

  const section = adminSection(pathname).id;
  const appDetail = /^\/admin\/apps\/[^/]+/.test(pathname);

  return (
    <div className={appDetail ? "admin-workspace admin-app-workspace" : "admin-workspace"}>
      <div className="admin-workspace-content">
        {section !== "overview" && !appDetail && !pathname.startsWith("/admin/deployments/") && <div className="page-header">
          <h1>{t(`navigation.sections.${section}`)}</h1>
        </div>}
        <AdminSection key={section} section={section} csrf={user.csrf} selfId={user.id} />
      </div>
    </div>
  );
}

function AdminSection({ section, csrf, selfId }: { section: AdminSectionId; csrf: string; selfId: string }) {
  const [message, report] = useState("");
  const props = { csrf, report };
  const pages = {
    overview: <AdminOverview />,
    users: <UserAdmin {...props} selfId={selfId} />,
    organization: <OrganizationAdmin {...props} />,
    groups: <PermissionGroupsAdmin {...props} />,
    apps: <AdminApps csrf={csrf} />,
    deployments: <Deployments csrf={csrf} />,
    launcher: <LauncherCategoriesAdmin csrf={csrf} />,
    databases: <AdminDatabases csrf={csrf} />,
    audit: <AuditLog report={report} />,
    support: <SupportReports csrf={csrf} />,
  };
  return (
    <>
      {message && <p role="status" className="status-message">{message}</p>}
      {pages[section]}
    </>
  );
}
