import { useEffect, useState } from "react";
import { Link } from "@tanstack/react-router";
import { request, type Installation, type RecentWorkPage } from "@miy/sdk";
import { useTranslation } from "react-i18next";
import { appLink, environmentPath } from "../../lib/paths";
import { formatRelativeTime } from "../../platform/time/time-utils";
import { appIconKey, AppMark } from "../../ui";

/** Returning to the window refreshes the list at most this often. */
const REFRESH_INTERVAL_MS = 30_000;

/** This portal's recent apps and visits; `undefined` until read or after a failure. */
export function useRecentWork() {
  const [page, setPage] = useState<RecentWorkPage>();
  useEffect(() => {
    let controller = new AbortController();
    let readAt = 0;
    const refresh = () => {
      if (Date.now() - readAt < REFRESH_INTERVAL_MS) return;
      readAt = Date.now();
      controller.abort();
      controller = new AbortController();
      const { signal } = controller;
      request<RecentWorkPage>("/api/v1/me/recent-work", undefined, { signal })
        .then((data) => {
          if (!signal.aborted) setPage(data);
        })
        .catch(() => {
          if (!signal.aborted) setPage(undefined);
        });
    };
    refresh();
    window.addEventListener("focus", refresh);
    return () => {
      controller.abort();
      window.removeEventListener("focus", refresh);
    };
  }, []);
  return page;
}

export function RecentWork({
  apps,
  page,
  marks,
}: {
  apps: Installation[];
  page: RecentWorkPage | undefined;
  marks: Map<string, string>;
}) {
  const { t, i18n } = useTranslation("portal");
  const byId = new Map(apps.map((app) => [app.id, app]));
  const opened = (page?.apps ?? []).flatMap((id) => byId.get(id) ?? []);
  const items = (page?.items ?? []).flatMap((item) => {
    const app = byId.get(item.installationId);
    const href = app && appLink(environmentPath(app.environment, app), item.path);
    return href && app ? [{ ...item, href, app }] : [];
  });
  if (items.length === 0 && opened.length === 0) return null;
  return (
    <div className="home-recent">
      {items.length > 0 && (
        <section aria-labelledby="home-resume">
          <div className="home-section-header">
            <h2 id="home-resume">{t("shortcuts.resume")}</h2>
          </div>
          <ul className="recent-list">
            {items.map((item) => (
              <li key={item.href}>
                <Link className="recent-row" to={item.href as "/"}>
                  <AppMark
                    size="sm"
                    mark={marks.get(item.app.id) ?? "?"}
                    iconKey={appIconKey(item.app)}
                    colorKey={item.app.appId}
                  />
                  <span className="recent-row-text">
                    <span className="recent-row-title">{item.title}</span>
                    <span className="recent-row-meta">
                      {item.app.name} · {formatRelativeTime(item.at, { locale: i18n.language })}
                    </span>
                  </span>
                </Link>
              </li>
            ))}
          </ul>
        </section>
      )}
      {opened.length > 0 && (
        <section aria-labelledby="home-recent-apps">
          <div className="home-section-header">
            <h2 id="home-recent-apps">{t("shortcuts.recentApps")}</h2>
          </div>
          <ul className="recent-list">
            {opened.map((app) => (
              <li key={app.id}>
                <Link className="recent-row" to={environmentPath(app.environment, app) as "/"}>
                  <AppMark size="sm" mark={marks.get(app.id) ?? "?"} iconKey={appIconKey(app)} colorKey={app.appId} />
                  <span className="recent-row-title">{app.name}</span>
                </Link>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
