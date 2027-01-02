import { Link } from "@tanstack/react-router";
import { Check, Plus } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useMaking, type MadeApp } from "../../data/making";
import { useSurface } from "../../data/session";
import { environmentPath, surfaceUrl } from "../../lib/paths";
import { AppMark, Badge, monograms } from "../../ui";
import { NewTabLink } from "../NewTabLink";

function state(app: MadeApp) {
  if (app.inReview) return { key: "inReview", tone: "warning" } as const;
  if (app.inUse) return { key: "inUse", tone: "success" } as const;
  return app.testable ? { key: "testing", tone: "info" } as const : { key: "draft", tone: "neutral" } as const;
}

/** How to make an app, and the apps this person made, on the business portal's home. */
export function MakeApps() {
  const { t } = useTranslation("portal");
  const { devPortalOrigin } = useSurface();
  const making = useMaking();
  const apps = making?.apps ?? [];
  const marks = monograms(apps.map(app => ({ key: app.appId, name: app.name })));
  const steps = ["connect", "ask", "release"] as const;
  return <>
    <section className="make-app" aria-labelledby="make-app-title">
      <div>
        <h2 id="make-app-title">{t("makeApp.title")}</h2>
        <ol>
          {steps.map((step, index) => {
            const done = step === "connect" && making?.connected;
            return <li key={step} className={done ? "is-done" : undefined}>
              <span className="step-mark" aria-hidden>{done ? <Check size={16} /> : index + 1}</span>
              {t(`makeApp.steps.${step}`)}
              {done && <span className="visually-hidden">{t("makeApp.done")}</span>}
            </li>;
          })}
        </ol>
      </div>
      <Link to="/cli/install" className="ui-button ui-button-primary"><Plus size={17} aria-hidden />{t("makeApp.start")}</Link>
    </section>
    {apps.length > 0 && <section aria-labelledby="made-apps-title" className="made-apps">
      <div className="home-section-header"><h2 id="made-apps-title">{t("makeApp.mine")}</h2></div>
      <ul>
        {apps.map(app => {
          const { key, tone } = state(app);
          return <li key={app.appId}>
            <AppMark mark={marks.get(app.appId) ?? "?"} iconKey={app.iconKey} colorKey={app.appId} />
            <strong>{app.name}</strong>
            <Badge tone={tone}>{t(`makeApp.states.${key}`)}</Badge>
            <span className="made-app-actions">
              {app.testable && <NewTabLink className="ui-button ui-button-secondary"
                href={surfaceUrl(devPortalOrigin, environmentPath("dev", app))}
                aria-label={t("makeApp.testFor", { name: app.name })}>{t("makeApp.test")}</NewTabLink>}
              <Link className="ui-button ui-button-secondary" to="/cli/install" hash="change-app"
                aria-label={t("makeApp.changeFor", { name: app.name })}>{t("makeApp.change")}</Link>
            </span>
          </li>;
        })}
      </ul>
    </section>}
  </>;
}
