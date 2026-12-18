import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "@tanstack/react-router";
import type { HomeCard, Installation } from "@miy/sdk";
import { useHomeCards } from "../../data/home";
import { appLink, environmentPath } from "../../lib/paths";
import { currentSettings } from "../../data/display-settings-store";
import { formatDateTime, isSameDateInTimeZone, parseApiDateTime } from "../../platform/time/time-utils";
import { ChevronRight, RefreshCw } from "lucide-react";
import { runtimeAvailable } from "../../data/installations";

/**
 * The home's summary cards (docs/COMMON-FEATURES-PLAN.md M5): read-only lines
 * the apps return to the platform call, shown as text. Each line opens its app
 * at the app-relative path. Nothing shows when no app declares a card.
 */
export function HomeCards({ apps, exclude = [] }: { apps: Installation[]; exclude?: string[] }) {
  const { t, i18n } = useTranslation("portal");
  const [attempt, setAttempt] = useState(0);
  const state = useHomeCards(true, attempt);
  const installations = new Map(apps.filter(runtimeAvailable).map((app) => [app.id, app]));
  const hidden = new Set(exclude);
  const cards = state.cards.flatMap((card) => {
    const app = hidden.has(card.installationId) ? undefined : installations.get(card.installationId);
    return app ? [{ card, base: environmentPath(app.environment, app) }] : [];
  });
  if (state.status !== "error" && cards.length === 0) return null;
  return (
    <section aria-label={t("homeCards.title")} className="home-cards">
      {state.status === "error" && <p role="status" className="home-card-note">{t("homeCards.loadFailed")}</p>}
      {cards.map(({ card, base }) => (
        <SummaryCard key={card.installationId} card={card} base={base} locale={i18n.language} />
      ))}
      <button type="button" className="refresh-summaries" disabled={state.status === "loading"}
        onClick={() => setAttempt(value => value + 1)}>
        <RefreshCw size={14} aria-hidden />{t("homeCards.refresh")}
      </button>
    </section>
  );
}

function SummaryCard({ card, base, locale }: { card: HomeCard; base: string; locale: string }) {
  const { t } = useTranslation("portal");
  const heading = card.title || card.appName;
  return (
    <section className="work-panel home-card">
      <div className="work-panel-heading">
        <h2>{heading}
          {card.status === "ok" && typeof card.count === "number" && <span className="work-count">{card.count}</span>}
        </h2>
        <Link to={base as "/"} className="home-card-open" aria-label={t("home.openApp", { name: card.appName })}>
          {card.title && card.title !== card.appName ? card.appName : t("workspaceLauncher.open")}
          <ChevronRight size={16} aria-hidden />
        </Link>
      </div>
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
                <span className="home-card-item-text">
                  <span className="home-card-item-title">{item.title}</span>
                  {item.subtitle && <span className="home-card-item-meta">{item.subtitle}</span>}
                </span>
                {item.at && <CardTime value={item.at} locale={locale} />}
                {destination && <ChevronRight size={15} aria-hidden />}
              </>
            );
            return (
              <li key={index}>
                {destination ? (
                  <Link to={destination as "/"} className="home-card-item">{body}</Link>
                ) : (
                  <span className="home-card-item">{body}</span>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

function CardTime({ value, locale }: { value: string; locale: string }) {
  const time = parseApiDateTime(value);
  const { timeZone } = currentSettings();
  const { t } = useTranslation("portal");
  if (!time) return null;
  const today = isSameDateInTimeZone(time, new Date(), timeZone);
  const stamp = formatDateTime(time, { locale, hour: "2-digit", minute: "2-digit", hour12: false });
  const clock = new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit", hourCycle: "h23", timeZone }).format(time);
  return <time dateTime={value} title={stamp} className={today ? "work-time-today" : undefined}>
    {today ? t("desktop.today", { time: clock }) : stamp}
  </time>;
}
