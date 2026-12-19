import { useCallback, useEffect, useState } from "react";
import { Link, useLocation } from "@tanstack/react-router";
import { LockKeyhole, FolderOpen } from "lucide-react";
import { useTranslation } from "react-i18next";
import { isApiError, request } from "@miy/sdk";
import { useSession, useUser } from "../data/session";
import { Loading } from "../ui";
import { Browse } from "./Browse";
import { Viewer } from "./Viewer";
import { endpoint, filterMaterials, readFilters, type Material } from "./model";
import "./materials.css";

type Snapshot = { items: Material[] } | "denied" | "error" | null;

function useCatalog() {
  const { csrf } = useUser();
  const { retry } = useSession();
  const [snapshot, setSnapshot] = useState<Snapshot>(null);
  const [attempt, setAttempt] = useState(0);
  const reload = useCallback(() => setAttempt(n => n + 1), []);
  const denied = useCallback((status: number) => {
    setSnapshot("denied");
    if (status === 401) retry();
  }, [retry]);
  useEffect(() => {
    setSnapshot(null);
    let current: AbortController | undefined;
    const refresh = async () => {
      if (document.visibilityState === "hidden") return;
      current?.abort();
      const controller = current = new AbortController();
      const { signal } = controller;
      try {
        const result = await request<{ items: Material[] }>(endpoint, undefined, { cache: "no-store", signal });
        if (!signal.aborted) setSnapshot(result);
      } catch (error) {
        if (signal.aborted) return;
        if (isApiError(error) && (error.status === 401 || error.status === 403)) denied(error.status);
        else setSnapshot("error");
      }
    };
    void refresh();
    const timer = window.setInterval(refresh, 60_000);
    document.addEventListener("visibilitychange", refresh);
    window.addEventListener("pageshow", refresh);
    return () => {
      current?.abort();
      window.clearInterval(timer);
      window.removeEventListener("pageshow", refresh);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [attempt, csrf, denied]);
  return { snapshot, reload, denied };
}

export default function Materials() {
  const { t } = useTranslation("portal");
  const { pathname, searchStr } = useLocation();
  const { snapshot, reload, denied } = useCatalog();
  if (!snapshot) return <Loading />;
  if (snapshot === "denied" || snapshot === "error") return (
    <div className="materials materials-empty" role="alert">
      <LockKeyhole aria-hidden size={26} />
      <h1>{t(snapshot === "denied" ? "materials.denied" : "materials.failedList")}</h1>
      <button type="button" onClick={reload}>{t("materials.retry")}</button>
      <Link to="/">{t("materials.home")}</Link>
    </div>
  );
  const filters = readFilters(searchStr, snapshot.items.length);
  const { filtered, counts } = filterMaterials(snapshot.items, filters, t);
  const id = pathname.split("/")[2];
  if (!id) return <Browse items={snapshot.items} filtered={filtered} counts={counts} filters={filters} />;
  const item = snapshot.items.find(entry => entry.id === id);
  if (!item) return (
    <div className="materials materials-empty" role="status">
      <FolderOpen aria-hidden size={26} /><h1>{t("materials.missing")}</h1>
      <Link to="/materials">{t("materials.back")}</Link>
    </div>
  );
  const index = filtered.indexOf(item);
  return <Viewer item={item} filters={filters} previous={filtered[index - 1]}
    next={index < 0 ? undefined : filtered[index + 1]} onDenied={denied} />;
}
