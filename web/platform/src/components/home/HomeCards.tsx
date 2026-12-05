import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "@tanstack/react-router";
import type { HomeCard, Installation } from "@miy/sdk";
import { useHomeCards } from "../../data/home";
import { appLink, environmentPath } from "../../lib/paths";
import { formatDateTime } from "../../platform/time/time-utils";
import { Badge, Button, Panel } from "../../ui";

/**
 * The home's summary cards (docs/COMMON-FEATURES-PLAN.md M5): read-only lines
 * the apps return to the platform call, shown as text. Each line opens its app
 * at the app-relative path. Nothing shows when no app declares a card.
 */
export function HomeCards({ apps, exclude = [] }: { apps: Installation[]; exclude?: string[] }) {
  const { t, i18n } = useTranslation("portal");
  const [attempt, setAttempt] = useState(0);
  const state = useHomeCards(true, attempt);
  const installations = new Map(apps.map((app) => [app.id, app]));
  const hidden = new Set(exclude);
  const cards = state.cards.flatMap((card) => {
    const app = hidden.has(card.installationId) ? undefined : installations.get(card.installationId);
    return app ? [{ card, base: environmentPath(app.environment, app) }] : [];
  });
  if (state.status !== "error" && cards.length === 0) return null;
  return (
    <section aria-labelledby="home-cards" className="home-cards home-section">
      <div className="home-section-header">
        <h2 id="home-cards">{t("homeCards.title")}</h2>
        <Button size="sm" variant="ghost" disabled={state.status === "loading"} onClick={() => setAttempt((value) => value + 1)}>
          {t("homeCards.refresh")}
        </Button>
      </div>
      {state.status === "error" && <p role="status" className="home-card-note">{t("homeCards.loadFailed")}</p>}
      <div className="card-grid">
        {cards.map(({ card, base }) => (
          <SummaryCard key={card.installationId} card={card} base={base} locale={i18n.language} />
        ))}
      </div>
    </section>
  );
}

function SummaryCard({ card, base, locale }: { card: HomeCard; base: string; locale: string }) {
  const { t } = useTranslation("portal");
  const heading = card.title ?? card.appName;
  return (
    <Panel
      className="home-card"
      title={
        <span className="home-card-title">
          <span>{heading}</span>
          {card.status === "ok" && typeof card.count === "number" && <Badge tone="info">{card.count}</Badge>}
        </span>
      }
    >
      {card.title && <p className="home-card-app">{card.appName}</p>}
      {card.status !== "ok" ? (
        <p className="home-card-note">{t("homeCards.unavailable")}</p>
      ) : card.items.length === 0 ? (
        <p className="home-card-note">{t("homeCards.empty")}</p>
      ) : (
        <ul className="home-card-items">
          {card.items.map((item, index) => {
            const destination = appLink(base, item.path);
            const body = (
              <>
                <span className="home-card-item-title">{item.title}</span>
                {(item.subtitle || item.at) && (
                  <span className="home-card-item-meta">
                    {[item.subtitle, item.at ? formatDateTime(item.at, { locale }) : null].filter(Boolean).join(" · ")}
                  </span>
                )}
              </>
            );
            return (
              <li key={index}>
                {destination ? (
                  <Link to={destination as "/"} className="home-card-item">
                    {body}
                  </Link>
                ) : (
                  <span className="home-card-item">{body}</span>
                )}
              </li>
            );
          })}
        </ul>
      )}
      <Link to={base as "/"} className="home-card-open">
        {t("home.open")}
      </Link>
    </Panel>
  );
}
