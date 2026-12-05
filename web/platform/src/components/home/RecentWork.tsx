import { useEffect, useState } from "react";
import { Link } from "@tanstack/react-router";
import { request, type Installation, type RecentWorkPage } from "@miy/sdk";
import { useTranslation } from "react-i18next";
import { appLink, environmentPath } from "../../lib/paths";

export function RecentWork({ apps }: { apps: Installation[] }) {
  const { t } = useTranslation("portal");
  const [page, setPage] = useState<RecentWorkPage>();
  useEffect(() => {
    let controller = new AbortController();
    const refresh = () => {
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
  const byId = new Map(apps.map((app) => [app.id, app]));
  const opened = (page?.apps ?? []).flatMap((id) => byId.get(id) ?? []);
  const items = (page?.items ?? []).flatMap((item) => {
    const app = byId.get(item.installationId);
    const href = app && appLink(environmentPath(app.environment, app), item.path);
    return href && app ? [{ ...item, href, appName: app.name }] : [];
  });
  return (
    <>
      {items.length > 0 && (
        <section>
          <h2>{t("shortcuts.resume")}</h2>
          <ul className="recent-links">
            {items.map((item) => (
              <li key={item.href}>
                <Link to={item.href as "/"}>
                  {item.title}
                  <small>{item.appName}</small>
                </Link>
              </li>
            ))}
          </ul>
        </section>
      )}
      {opened.length > 0 && (
        <section>
          <h2>{t("shortcuts.recentApps")}</h2>
          <ul className="recent-links">
            {opened.map((app) => (
              <li key={app.id}>
                <Link to={environmentPath(app.environment, app) as "/"}>{app.name}</Link>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}
