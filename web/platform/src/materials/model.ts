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

export type Lesson = { item: string; title: string; tip: string };
export type Section = { id: string; title: string; items: string[] };
export type Course = { id: string; title: string; description: string; lessons: Lesson[]; sections: Section[] };
export type Guide = { revision: number; courses: Course[] };
export type Catalog = { items: Material[]; guide?: Guide };

export type Filters = {
  mode?: "all"; course?: string; category?: string; section?: string;
  q?: string; group?: Group; topic?: Material["topic"]; view?: "list"; limit?: number;
};

export function readFilters(search: string, { items, guide }: Catalog, id?: string): Filters {
  const params = new URLSearchParams(search);
  const course = guide?.courses.find(c => c.id === params.get("course"));
  const category = guide?.courses.find(c => c.sections.length && c.id === params.get("category"));
  const section = guide?.courses.flatMap(c => c.sections).find(s => s.id === params.get("section"));
  const limit = Number(params.get("limit"));
  const filters: Filters = {
    q: params.get("q") || undefined,
    group: groups.find(value => value !== "all" && params.get("group") === value),
    topic: topics.find(value => params.get("topic") === value),
    view: params.get("view") === "list" ? "list" : undefined,
    limit: Number.isSafeInteger(limit) && limit > 0 ? Math.min(limit, items.length) : undefined,
    category: section ? undefined : category?.id,
    section: section?.id,
  };
  // Only explicit lesson links traverse a course. Direct material links and
  // searches always retain the archive's order, even for items used twice.
  if (!guide || params.get("mode") === "all" || Object.values(filters).some(Boolean) ||
      (id && !course?.lessons.some(l => l.item === id))) {
    return { ...filters, mode: "all" };
  }
  return { course: course?.id };
}

export function filterMaterials({ items, guide }: Catalog, filters: Filters, t: TFunction<"portal">) {
  const match = appMatcher(filters.q || "");
  const counts = { all: 0, demo: 0, image: 0, docs: 0, data: 0 };
  const scope: string[] = [];
  const tags = new Map<string, string>();
  function tag(id: string, text: string) {
    if (filters.q) tags.set(id, (tags.get(id) || "") + " " + text);
  }
  for (const course of guide?.courses || []) {
    for (const step of course.lessons) tag(step.item, course.title + " " + step.title + " " + step.tip);
    for (const section of course.sections) {
      if (course.id === filters.category || section.id === filters.section) scope.push(...section.items);
      for (const id of section.items) tag(id, course.title + " " + section.title);
    }
  }
  const byId = new Map(items.map(item => [item.id, item]));
  const ordered = filters.category || filters.section ? scope.map(id => byId.get(id)!) : items;
  const filtered = ordered.filter(item => {
    if (filters.topic && item.topic !== filters.topic) return false;
    if (filters.q && !match([item.title, item.filename, item.summary, item.date, tags.get(item.id),
      t(`portal:materials.topics.${item.topic}`), t(`portal:materials.kind.${item.kind}`)].join(" "))) return false;
    const group = groupOf(item);
    counts.all++;
    counts[group]++;
    return !filters.group || group === filters.group;
  });
  return { filtered, counts };
}
