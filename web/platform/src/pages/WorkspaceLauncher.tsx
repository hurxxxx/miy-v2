import { useEffect, useState } from "react";
import { Link } from "@tanstack/react-router";
import { AppWindow, FlaskConical, Settings, Sparkles } from "lucide-react";
import { useTranslation } from "react-i18next";
import { NewTabLink } from "../components/NewTabLink";
import { useSession, useSurface, useUser } from "../data/session";

type Destinations = { dev: boolean; console: "admin" | "prod" | "dev" | null; codexOrigin: string | null };

/** Additional workplaces never gate the user's home. Fail closed and refresh
 * on return to the tab, including when access changed on another origin. */
export function useWorkspaces() {
  const { csrf } = useUser();
  const { retry } = useSession();
  const options = useSurface();
  const enabled = options.surface === "portal" && options.workspaceLauncher;
  const [access, setAccess] = useState<Destinations | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (!enabled) return;
    let current: AbortController | undefined;
    async function refresh() {
      current?.abort();
      const controller = new AbortController();
      current = controller;
      setFailed(false);
      setAccess(null);
      try {
        const response = await fetch("/api/v1/me/workspaces", { cache: "no-store", signal: controller.signal });
        if (controller.signal.aborted) return;
        if (response.status === 401) {
          retry();
          return;
        }
        if (!response.ok) throw new Error("workspace_access_failed");
        const result: Destinations = await response.json();
        if (result.codexOrigin) {
          const url = new URL(result.codexOrigin);
          if (!["http:", "https:"].includes(url.protocol) || url.origin !== result.codexOrigin)
            throw new Error("invalid_workspace_origin");
        }
        if (!controller.signal.aborted) setAccess(result);
      } catch {
        if (!controller.signal.aborted) setFailed(true);
      }
    }
    function visible() {
      if (document.visibilityState === "visible") void refresh();
    }
    void refresh();
    document.addEventListener("visibilitychange", visible);
    return () => {
      current?.abort();
      document.removeEventListener("visibilitychange", visible);
    };
  }, [enabled, attempt, csrf, retry]);

  return {
    access: enabled && access && (access.dev || access.console || access.codexOrigin) ? access : null,
    failed: enabled && failed,
    refresh: () => setAttempt(n => n + 1),
  };
}

function Destination({ label, href }: { label: string; href: string }) {
  return <span>{label}<small>{new URL(href).host}</small></span>;
}

export function WorkspaceLauncher({ access, failed, refresh }: ReturnType<typeof useWorkspaces>) {
  const { t } = useTranslation("portal");
  const { devPortalOrigin, consoleOrigin } = useSurface();
  if (failed) return <div className="workplace-error">
    <span role="status">{t("workspaceLauncher.failed")}</span>
    <button type="button" onClick={refresh}>{t("common:actions.retry")}</button>
  </div>;
  if (!access) return null;
  const manage = access.console && {
    href: access.console === "admin" ? consoleOrigin + "/admin/users" : consoleOrigin + "/environments/" + access.console,
    admin: access.console === "admin",
  };
  return (
    <nav className="workplaces" aria-label={t("workspaceLauncher.navLabel")}>
      <Link to="/environments/$environment" params={{ environment: "prod" }}>
        <AppWindow aria-hidden />{t("workspaceLauncher.portal")}
      </Link>
      {access.codexOrigin && <NewTabLink href={access.codexOrigin} title={t("workspaceLauncher.codexLead")}>
        <Sparkles aria-hidden /><Destination href={access.codexOrigin} label={t("workspaceLauncher.codex")} />
      </NewTabLink>}
      {access.dev && <NewTabLink href={devPortalOrigin} title={t("workspaceLauncher.devHelp")}>
        <FlaskConical aria-hidden /><Destination href={devPortalOrigin} label={t("workspaceLauncher.dev")} />
      </NewTabLink>}
      {manage && <NewTabLink href={manage.href} title={t(manage.admin ? "workspaceLauncher.adminHelp" : "workspaceLauncher.appsHelp")}>
        <Settings aria-hidden /><Destination href={manage.href} label={t(manage.admin ? "workspaceLauncher.admin" : "workspaceLauncher.apps")} />
      </NewTabLink>}
    </nav>
  );
}
