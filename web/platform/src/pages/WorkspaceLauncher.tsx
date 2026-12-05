import { useEffect, useState } from "react";
import { Link, Navigate } from "@tanstack/react-router";
import { AppWindow, Bot, FlaskConical, Settings } from "lucide-react";
import { useTranslation } from "react-i18next";
import { LoadError } from "../components/LoadState";
import { NewTabLink } from "../components/NewTabLink";
import { useSession, useSurface, useUser } from "../data/session";
import { Loading } from "../ui";

type Destinations = { dev: boolean; console: "admin" | "prod" | "dev" | null; codexOrigin: string | null };

export function WorkspaceLauncher() {
  const { t } = useTranslation("portal");
  const { devPortalOrigin, consoleOrigin } = useSurface();
  const { csrf } = useUser();
  const { retry } = useSession();
  const [access, setAccess] = useState<Destinations | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let current: AbortController;
    async function refresh() {
      current?.abort();
      const controller = new AbortController();
      current = controller;
      setFailed(false);
      setAccess(null);
      try {
        const response = await fetch("/api/v1/me/workspaces", { cache: "no-store", signal: controller.signal });
        if (response.status === 401) { retry(); return; }
        if (!response.ok) throw new Error("workspace_access_failed");
        const result: Destinations = await response.json();
        if (!controller.signal.aborted) setAccess(result);
      } catch {
        if (!controller.signal.aborted) setFailed(true);
      }
    }
    function visible() { if (document.visibilityState === "visible") void refresh(); }
    void refresh();
    document.addEventListener("visibilitychange", visible);
    return () => { current.abort(); document.removeEventListener("visibilitychange", visible); };
  }, [attempt, csrf, retry]);

  if (failed) return <LoadError message={t("workspaceLauncher.failed")} onRetry={() => setAttempt(n => n + 1)} />;
  if (!access) return <Loading />;
  if (!access.dev && !access.console && !access.codexOrigin) return <Navigate to="/environments/$environment" params={{ environment: "prod" }} replace />;
  return (
    <section>
      <div className="page-header"><h1>{t("workspaceLauncher.title")}</h1></div>
      <nav className="workspace-choices" aria-label={t("workspaceLauncher.title")}>
        <Link to="/environments/$environment" params={{ environment: "prod" }}>
          <AppWindow aria-hidden="true" />{t("workspaceLauncher.portal")}
        </Link>
        {access.codexOrigin && <NewTabLink href={access.codexOrigin}>
          <Bot aria-hidden="true" />{t("workspaceLauncher.codex")}
        </NewTabLink>}
        {access.dev && <NewTabLink href={devPortalOrigin}>
          <FlaskConical aria-hidden="true" />{t("workspaceLauncher.dev")}
        </NewTabLink>}
        {access.console && <NewTabLink href={access.console === "admin" ? consoleOrigin + "/admin/users" : consoleOrigin + "/environments/" + access.console}>
          <Settings aria-hidden="true" />{t(access.console === "admin" ? "workspaceLauncher.admin" : "workspaceLauncher.apps")}
        </NewTabLink>}
      </nav>
    </section>
  );
}
