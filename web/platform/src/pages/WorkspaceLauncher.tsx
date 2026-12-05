import { useEffect, useMemo, useState, type ReactNode } from "react";
import { Link, Navigate } from "@tanstack/react-router";
import { AppWindow, ArrowRight, FlaskConical, Settings, Sparkles } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { Installation } from "@miy/sdk";
import { LoadError } from "../components/LoadState";
import { NewTabLink } from "../components/NewTabLink";
import { useRecentWork } from "../components/home/RecentWork";
import { useTabPath } from "../app/tab-paths";
import { installationsIn, runtimeAvailable, useInstallations } from "../data/installations";
import { useSession, useSurface, useUser } from "../data/session";
import { useSiteName } from "../data/site-brand";
import { appIconKey, AppMark, Loading, monograms } from "../ui";

type Destinations = { dev: boolean; console: "admin" | "prod" | "dev" | null; codexOrigin: string | null };

/** App icons on the "my apps" card; the rest are one click away in the portal. */
const STRIP_APPS = 6;

/**
 * Start page of the work portal for people who also build, test or manage apps.
 * Each place lives on its own address, so every card says what it is for and
 * where it opens. People who can only use apps go straight to their apps.
 */
export function WorkspaceLauncher() {
  const { t } = useTranslation("portal");
  const { devPortalOrigin, consoleOrigin } = useSurface();
  const { csrf } = useUser();
  const { retry } = useSession();
  const [access, setAccess] = useState<Destinations | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let current: AbortController | undefined;
    async function refresh() {
      current?.abort();
      const controller = new AbortController();
      current = controller;
      setFailed(false);
      setAccess(null);
      try {
        const response = await fetch("/api/v1/me/workspaces", { cache: "no-store", signal: controller.signal });
        if (response.status === 401) {
          retry();
          return;
        }
        if (!response.ok) throw new Error("workspace_access_failed");
        const result: Destinations = await response.json();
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
  }, [attempt, csrf, retry]);

  if (failed) return <LoadError message={t("workspaceLauncher.failed")} onRetry={() => setAttempt((n) => n + 1)} />;
  if (!access) return <Loading />;
  if (!access.dev && !access.console && !access.codexOrigin)
    return <Navigate to="/environments/$environment" params={{ environment: "prod" }} replace />;
  const manage = access.console && {
    href: access.console === "admin" ? consoleOrigin + "/admin/users" : consoleOrigin + "/environments/" + access.console,
    admin: access.console === "admin",
  };
  return (
    <section className="start-page">
      <StartHero build={!!access.codexOrigin} />
      <nav className="start-destinations" aria-label={t("workspaceLauncher.navLabel")}>
        <MyApps />
        <div className={access.codexOrigin && (access.dev || manage) ? "start-grid start-grid-split" : "start-grid"}>
          {access.codexOrigin && <BuildWithAi origin={access.codexOrigin} />}
          {(access.dev || manage) && (
            <div className="start-side">
              {access.dev && (
                <StartCard
                  icon={<FlaskConical aria-hidden="true" />}
                  title={t("workspaceLauncher.dev")}
                  description={t("workspaceLauncher.devHelp")}
                  href={devPortalOrigin}
                />
              )}
              {manage && (
                <StartCard
                  icon={<Settings aria-hidden="true" />}
                  title={t(manage.admin ? "workspaceLauncher.admin" : "workspaceLauncher.apps")}
                  description={t(manage.admin ? "workspaceLauncher.adminHelp" : "workspaceLauncher.appsHelp")}
                  href={manage.href}
                />
              )}
            </div>
          )}
        </div>
      </nav>
      <p className="start-note">{t("workspaceLauncher.addressNote")}</p>
    </section>
  );
}

function StartHero({ build }: { build: boolean }) {
  const { t } = useTranslation("portal");
  const site = useSiteName();
  const { name } = useUser();
  return (
    <header className="start-hero">
      <p className="start-eyebrow">{site}</p>
      <h1>{name ? t("workspaceLauncher.greeting", { name }) : t("workspaceLauncher.greetingAnonymous")}</h1>
      <p className="start-lead">{t(build ? "workspaceLauncher.leadBuild" : "workspaceLauncher.lead")}</p>
    </header>
  );
}

/** The work portal itself, with the apps the person used last (or pinned). */
function MyApps() {
  const { t } = useTranslation("portal");
  const installations = useInstallations();
  const recent = useRecentWork();
  const user = useUser();
  const apps = useMemo(() => installationsIn(installations.items, "prod").filter(runtimeAvailable), [installations.items]);
  const marks = useMemo(() => monograms(apps.map((a) => ({ key: a.id, name: a.name }))), [apps]);
  const byInstallation = new Map(apps.map((app) => [app.id, app]));
  const byApp = new Map(apps.map((app) => [app.appId, app]));
  const opened = (recent?.apps ?? []).flatMap((id) => byInstallation.get(id) ?? []);
  const pinned = (user.preferences?.pinnedApps ?? []).flatMap((id) => byApp.get(id) ?? []);
  const fromRecent = opened.length > 0;
  const strip = (fromRecent ? opened : pinned).slice(0, STRIP_APPS);
  return (
    <div className="start-card start-primary">
      <span className="start-icon" aria-hidden="true">
        <AppWindow />
      </span>
      <div className="start-card-body">
        <h2>
          <Link className="start-card-link" to="/environments/$environment" params={{ environment: "prod" }}>
            {t("workspaceLauncher.portal")}
          </Link>
        </h2>
        <p>{t("workspaceLauncher.portalHelp")}</p>
        {apps.length > 0 && (
          <span className="start-meta">{t("workspaceLauncher.appCount", { count: apps.length })}</span>
        )}
      </div>
      <span className="start-go" aria-hidden="true">
        {t("workspaceLauncher.open")}
        <ArrowRight size={16} />
      </span>
      {strip.length > 0 && (
        <div className="start-strip">
          <h3>{t(fromRecent ? "workspaceLauncher.recentApps" : "workspaceLauncher.shortcuts")}</h3>
          <ul>
            {strip.map((app) => (
              <StripApp key={app.id} app={app} mark={marks.get(app.id) ?? "?"} />
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}

function StripApp({ app, mark }: { app: Installation; mark: string }) {
  const { t } = useTranslation("portal");
  const href = useTabPath("prod", app);
  return (
    <li>
      <Link className="start-strip-app" to={href as "/"} aria-label={t("home.openApp", { name: app.name })}>
        <AppMark size="md" mark={mark} iconKey={appIconKey(app)} colorKey={app.appId} />
        <span>{app.name}</span>
      </Link>
    </li>
  );
}

function BuildWithAi({ origin }: { origin: string }) {
  const { t } = useTranslation("portal");
  const steps = ["describe", "test", "release"] as const;
  return (
    <div className="start-card start-feature">
      <span className="start-badge">
        <Sparkles size={14} aria-hidden="true" />
        {t("workspaceLauncher.codexBadge")}
      </span>
      <h2>
        <NewTabLink className="start-card-link" href={origin}>
          {t("workspaceLauncher.codex")}
        </NewTabLink>
      </h2>
      <p>{t("workspaceLauncher.codexLead")}</p>
      <ol className="start-steps">
        {steps.map((step, index) => (
          <li key={step}>
            <span className="start-step-number" aria-hidden="true">
              {index + 1}
            </span>
            <span>
              <strong>{t(`workspaceLauncher.steps.${step}`)}</strong>
              <small>{t(`workspaceLauncher.steps.${step}Help`)}</small>
            </span>
          </li>
        ))}
      </ol>
      <div className="start-feature-footer">
        <span className="start-feature-cta" aria-hidden="true">
          {t("workspaceLauncher.codexCta")}
          <ArrowRight size={16} />
        </span>
        <span className="start-host">{host(origin)}</span>
      </div>
    </div>
  );
}

function StartCard({
  icon,
  title,
  description,
  href,
}: {
  icon: ReactNode;
  title: string;
  description: string;
  href: string;
}) {
  return (
    <div className="start-card">
      <span className="start-icon" aria-hidden="true">
        {icon}
      </span>
      <div className="start-card-body">
        <h2>
          <NewTabLink className="start-card-link" href={href}>
            {title}
          </NewTabLink>
        </h2>
        <p>{description}</p>
        <span className="start-host">{host(href)}</span>
      </div>
    </div>
  );
}

function host(href: string) {
  try {
    return new URL(href).host;
  } catch {
    return href;
  }
}
