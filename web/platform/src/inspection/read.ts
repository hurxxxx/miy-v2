import { useEffect, useState } from "react";
import { ApiError, request } from "@miy/sdk";
import { useUser } from "../data/session";

export type Table = { id: number; label: string | null; name: string; estimate: number | null };
export type Catalog = { tables: Table[] | null; fileCount: number };
export type Column = {
  number: number; name: string; label: string | null; kind: "date" | "text" | "json" | "binary" | "number" | "boolean"; primary: boolean;
};
export type RecordRow = { row: string; values: (string | null)[]; clipped: number[] };
export type Rows = { columns: Column[]; hidden: number; items: RecordRow[]; more: boolean };
export type Attachment = {
  id: string; name: string; size: number; mime: string; createdAt: string; attached: boolean; corrupt: boolean;
};
export type Files = { items: Attachment[]; more: boolean };
type View =
  | { view: "overview" }
  | { view: "rows"; table: number; page: number; query: string }
  | { view: "record"; table: number; row: string }
  | { view: "field"; table: number; row: string; column: number; part: number }
  | { view: "files"; page: number; query: string };
type Result<T> = { data?: T; error?: "denied" | "failed" | "changed" };

// No global cache, query string, local storage, or retry on an audited read.
// Never keep a previous app/record on screen when the key or session changes.
export function useRead<T>(path: string, view: View, attempt = 0): Result<T> {
  const { csrf } = useUser();
  const body = JSON.stringify(view);
  const [result, setResult] = useState<Result<T> & { key: string; body: string; attempt: number; session: string }>();
  useEffect(() => {
    const controller = new AbortController();
    const key = { key: path, body, attempt, session: csrf };
    setResult(undefined);
    request<T>(path, csrf, { method: "POST", cache: "no-store", body, signal: controller.signal })
      .then(data => {
        if (!controller.signal.aborted) setResult({ ...key, data });
      }).catch(error => {
        if (controller.signal.aborted) return;
        const status = error instanceof ApiError ? error.status : null;
        setResult({ ...key, error: status === 403 || status === 401 ? "denied" : status === 404 ? "changed" : "failed" });
      });
    return () => controller.abort();
  }, [path, csrf, body, attempt]);
  return result && result.key === path && result.session === csrf && result.body === body && result.attempt === attempt
    ? result : {};
}

export function title(name: string, label: string | null) {
  if (label) return label;
  const words = name.replace(/([a-z])([A-Z])/g, "$1 $2").replace(/[_-]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1) || name;
}

export function bytes(value: number) {
  const unit = Math.min(4, Math.max(0, Math.floor(Math.log(value || 1) / Math.log(1024))));
  return (value / 1024 ** unit).toFixed(unit > 0 ? 1 : 0) + " " + ["B", "KB", "MB", "GB", "TB"][unit];
}
