import { useId } from "react";
import { Link } from "@tanstack/react-router";
import { Settings2, ShieldCheck } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useTabPath } from "../../app/tab-paths";
import { runtimeAvailable } from "../../data/installations";
import type { AppBarAppItem } from "../../layout/app-bar-model";
import { usePortalDirectory } from "../../layout/portal-directory";
import { AppMark } from "../../ui";
import { NewTabLink } from "../NewTabLink";
import { ShortcutButton } from "../ShortcutButton";

export function AppTile({ item, library = false }: { item: AppBarAppItem; library?: boolean }) {
  const { t } = useTranslation("portal");
  const catalog = usePortalDirectory();
  const app = catalog.installations.get(item.id)!;
  const href = useTabPath(app.environment, app);
  const readOnly = app.canInspect && (app.inspectionOnly || !runtimeAvailable(app));
  const openable = runtimeAvailable(app) || readOnly;
  const meta = item.qualifier ?? item.subtitle;
  const detail = useId();
  const title = [item.title, item.subtitle, item.distributionLabel].filter((v, i, all) => v && all.indexOf(v) === i).join(" · ");
  return (
    <li className={"shortcut-tile" + (openable ? "" : " shortcut-tile-unavailable")}>
      <div className="shortcut-tile-body" title={title}>
        <AppMark size="lg" mark={item.mark} iconKey={item.iconKey} colorKey={item.id} />
        <span className="tile-copy">
          {openable ? (
            <Link className="shortcut-tile-link shortcut-tile-name" to={(readOnly ? "/inspect/" + app.id : href) as "/"}
              aria-label={t("home.openApp", { name: item.title })} aria-describedby={detail}>{app.name}</Link>
          ) : <span className="shortcut-tile-name">{app.name}</span>}
          <span className="shortcut-tile-meta" id={detail}>
            {readOnly ? t("inspection.only") : openable ? meta : t("shortcuts.unavailable")}
            {openable && meta !== item.distributionLabel && <span className="visually-hidden"> · {item.distributionLabel}</span>}
          </span>
        </span>
        {library && catalog.opened.includes(app.id) && <span className="tile-open">{t("desktop.open")}</span>}
      </div>
      <div className="shortcut-tile-actions">
        {library && app.canInspect && !readOnly && (
          <Link className="shortcut-icon-link" to="/inspect/$installationId" params={{ installationId: app.id }}
            title={t("inspection.openFor", { name: item.title })} aria-label={t("inspection.openFor", { name: item.title })}>
            <ShieldCheck size={16} aria-hidden />
          </Link>
        )}
        {item.settingsUrl && <NewTabLink className="shortcut-icon-link" href={item.settingsUrl}
          aria-label={t("shortcuts.settingsFor", { name: item.title })}><Settings2 size={15} aria-hidden /></NewTabLink>}
        <ShortcutButton appId={app.appId} title={item.title} />
      </div>
    </li>
  );
}
