import { appMatcher } from "../lib/app-search";
import type { TFunction } from "i18next";

export const endpoint = "/api/v1/me/materials";
export const topics = ["promotion", "design", "portal", "cli", "codex", "agents", "platform", "review"] as const;
export const groups = ["all", "demo", "image", "docs", "data"] as const;
export type Group = (typeof groups)[number];
export type Material = {
  id: string;
  title: string;
  summary: string;
  topic: (typeof topics)[number];
  kind: "demo" | "image" | "markdown" | "text" | "pdf" | "json" | "csv";
  date: string;
  filename: string;
  size: number;
  cover: boolean;
  pages: number;
};

export function asset(item: Material, part: string) {
  return endpoint + "/" + encodeURIComponent(item.id) + "/" + part;
}

export function fileSize(bytes: number) {
  return bytes < 1024 * 1024 ? Math.ceil(bytes / 1024) + " KB" : (bytes / 1048576).toFixed(1) + " MB";
}

function groupOf(item: Material): Group {
  if (item.kind === "image" || item.kind === "demo") return item.kind;
  return item.kind === "json" || item.kind === "csv" ? "data" : "docs";
}

export type Filters = { q?: string; group?: Group; topic?: Material["topic"]; view?: "list"; limit?: number };

export function readFilters(search: string, total: number): Filters {
  const params = new URLSearchParams(search);
  const limit = Number(params.get("limit"));
  return {
    q: params.get("q") || undefined,
    group: groups.find(value => value !== "all" && params.get("group") === value),
    topic: topics.find(value => params.get("topic") === value),
    view: params.get("view") === "list" ? "list" : undefined,
    limit: Number.isSafeInteger(limit) && limit > 0 ? Math.min(limit, total) : undefined,
  };
}

export function filterMaterials(items: Material[], filters: Filters, t: TFunction<"portal">) {
  const match = appMatcher(filters.q || "");
  const counts = { all: 0, demo: 0, image: 0, docs: 0, data: 0 };
  const filtered = items.filter(item => {
    if (filters.topic && item.topic !== filters.topic) return false;
    if (filters.q && !match([item.title, item.filename, item.summary, item.date,
      t(`portal:materials.topics.${item.topic}`), t(`portal:materials.kind.${item.kind}`)].join(" "))) return false;
    const group = groupOf(item);
    counts.all++;
    counts[group]++;
    return !filters.group || group === filters.group;
  });
  return { filtered, counts };
}
