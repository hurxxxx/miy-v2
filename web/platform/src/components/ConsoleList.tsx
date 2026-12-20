import { useState } from "react";
import { Search, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { appMatcher } from "../lib/app-search";
import { Button } from "../ui";

export function matchesQuery(text: string) {
  const matches = text.trim().split(/\s+/).filter(Boolean).map(appMatcher);
  return (...fields: (string | null | undefined)[]) =>
    matches.every(match => fields.some(field => field && match(field)));
}

export function ListSearch({ value, onChange, label }: {
  value: string; onChange: (value: string) => void; label: string;
}) {
  const { t } = useTranslation("console");
  return <div className="console-search">
    <Search size={16} aria-hidden />
    <input type="search" aria-label={label} placeholder={label} value={value}
      onChange={event => onChange(event.target.value)} maxLength={200} />
    {value && <button type="button" aria-label={t("lists.clearSearch")} onClick={event => {
      event.currentTarget.parentElement?.querySelector("input")?.focus();
      onChange("");
    }}><X size={15} aria-hidden /></button>}
  </div>;
}

/** Local pagination only for complete collections. Server cursors remain authoritative elsewhere. */
export function useConsolePage<T>(rows: T[], key: string, options: {
  limit?: number; offset?: number; onPage?: (offset: number) => void;
} = {}) {
  const limit = options.limit ?? 15;
  const { t } = useTranslation("console");
  const [position, setPosition] = useState({ key, offset: 0 });
  const total = rows.length;
  const last = Math.max(0, Math.ceil(total / limit) - 1) * limit;
  const offset = Math.min(options.offset ?? (position.key === key ? position.offset : 0), last);
  const end = Math.min(total, offset + limit);
  // Forget the last position when a filter changes, including when it gets cleared again.
  if (position.key !== key) setPosition({ key, offset: 0 });
  const page = (offset: number) => {
    options.onPage?.(offset);
    setPosition({ key, offset });
    requestAnimationFrame(() => {
      const start = document.querySelector<HTMLElement>("main [data-page-start]");
      start?.focus({ preventScroll: true });
      start?.scrollIntoView({ block: "start" });
    });
  };
  return {
    rows: rows.slice(offset, end),
    offset,
    pager: total > limit && <div className="console-pagination">
      <span aria-live="polite">{t("lists.page", { from: offset + 1, to: end, total })}</span>
      <Button size="sm" disabled={!offset} onClick={() => page(offset - limit)}>{t("lists.previous")}</Button>
      <Button size="sm" disabled={end >= total} onClick={() => page(end)}>{t("lists.next")}</Button>
    </div>,
  };
}
