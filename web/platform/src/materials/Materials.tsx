import { useCallback, useEffect, useState } from "react";
import { Link, useLocation } from "@tanstack/react-router";
import { LockKeyhole, FolderOpen } from "lucide-react";
import { useTranslation } from "react-i18next";
import { isApiError, request } from "@miy/sdk";
import { useSession, useUser } from "../data/session";
import { Loading } from "../ui";
import { Browse } from "./Browse";
import { Viewer } from "./Viewer";
import { endpoint, filterMaterials, readFilters, type Catalog } from "./model";
import { Tutorial } from "./tutorial/Tutorial";
import { PromptTutorial } from "./tutorial/PromptTutorial";
import "./materials.css";


type Snapshot = Catalog | "denied" | "error" | null;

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
        const result = await request<Catalog>(endpoint, undefined, { cache: "no-store", signal });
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
  const user = useUser();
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
  return <CatalogPage key={JSON.stringify([user.id, snapshot.guide?.revision])} catalog={snapshot} denied={denied} />;
}

function CatalogPage({ catalog, denied }: { catalog: Catalog; denied: (status: number) => void }) {
  const { t } = useTranslation("portal");
  const { pathname, searchStr } = useLocation();
  const { items } = catalog;
  const id = pathname.split("/")[2];
  const filters = readFilters(searchStr, catalog, id);
  if (!id && filters.mode !== "all") {
    return new URLSearchParams(searchStr).get("mode") === "manual"
      ? <Tutorial count={items.length} onDenied={denied} />
      : <PromptTutorial count={items.length} onDenied={denied} />;
  }
  const { filtered, counts } = filterMaterials(catalog, filters, t);
  if (!id) return <Browse items={items} guide={catalog.guide}
    filtered={filtered} counts={counts} filters={filters} />;
  const item = items.find(entry => entry.id === id);
  if (!item) return (
    <div className="materials materials-empty" role="status">
      <FolderOpen aria-hidden size={26} /><h1>{t("materials.missing")}</h1>
      <Link to="/materials" search={{ mode: "all" } as never}>{t("materials.back")}</Link>
    </div>
  );
  const index = filtered.indexOf(item);
  // Returning from a later item should also reveal its row on a paged list.
  const batch = filters.view === "list" ? 32 : 16;
  const context = index >= Math.max(filters.limit || 0, batch)
    ? { ...filters, limit: Math.ceil((index + 1) / batch) * batch } : filters;
  return <Viewer item={item} filters={context} previous={filtered[index - 1]}
    next={index < 0 ? undefined : filtered[index + 1]} onDenied={denied} />;
}
