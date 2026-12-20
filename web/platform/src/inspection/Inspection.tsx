import { useState } from "react";
import { Link, useParams } from "@tanstack/react-router";
import { ArrowLeft, Files, LayoutGrid, RefreshCw, Search, ShieldCheck, Table2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { UI_CONTRACT, type Installation } from "@miy/sdk";
import { useTabPath } from "../app/tab-paths";
import { runtimeAvailable, useInstallations } from "../data/installations";
import { libraryPath } from "../lib/paths";
import { Badge, Button, Loading, Panel } from "../ui";
import { DataBrowser } from "./DataBrowser";
import { title, useRead, type Catalog, type Table } from "./read";

export default function Inspection() {
  const { installationId } = useParams({ strict: false });
  const { t } = useTranslation("portal");
  const { items, status, refresh } = useInstallations();
  if (status === "loading") return <Loading />;
  if (status === "error") return <Panel title={t("inspection.failed")}>
    <Button onClick={() => void refresh()}>{t("common:actions.retry")}</Button>
  </Panel>;
  const app = items?.find(i => i.id === installationId && i.canInspect && i.runtimeStatus !== "removed");
  if (!app) return <Panel title={t("inspection.denied")}>
    <Link to="/">{t("shell.home")}</Link>
  </Panel>;
  return <Viewer app={app} key={app.id + "/" + app.releaseId} />;
}

function Viewer({ app }: { app: Installation }) {
  const { t } = useTranslation("portal");
  const [attempt, refresh] = useState(0);
  const [chosen, choose] = useState<number | "files">();
  const path = "/api/v1/me/inspections/" + app.id + "/" + app.releaseId;
  const { data, error } = useRead<Catalog>(path, { view: "overview" }, attempt);
  const ordinary = useTabPath(app.environment, app);
  const canUse = !app.inspectionOnly && runtimeAvailable(app) && app.ui.contractVersion === UI_CONTRACT;
  return (
    <section className="inspection" aria-label={t("inspection.openFor", { name: app.name })}>
      <header className="inspect-heading">
        <div className="inspect-identity">
          <div className="inspect-emblem"><ShieldCheck size={23} aria-hidden /></div>
          <div>
            <div className="inspect-name"><h1>{app.name}</h1>
              <Badge tone="info">{t("inspection.title")}</Badge>
              <span>{t(app.environment === "prod" ? "shell.environmentBadges.prod" : "shell.environmentBadges.dev")} · v{app.version}</span>
            </div>
            <p>{t("inspection.audit")}</p>
          </div>
        </div>
        <Button size="sm" onClick={() => refresh(value => value + 1)} disabled={!data && !error}>
          <RefreshCw size={14} aria-hidden />{t("inspection.refresh")}
        </Button>
        <Link className="ui-button ui-button-sm ui-button-secondary" to={(canUse ? ordinary : libraryPath(app.environment)) as "/"}>
          {canUse ? <ArrowLeft size={15} aria-hidden /> : <LayoutGrid size={15} aria-hidden />}
          {t(canUse ? "inspection.ordinary" : "desktop.library")}
        </Link>
      </header>
      {error ? <Panel title={t(`inspection.${error}`)} /> : !data ? <Loading /> :
        <Workspace chosen={chosen} choose={choose} catalog={data} path={path} />}
    </section>
  );
}

// Prefer labeled tables and useful records over empty infrastructure. These
// statistics only order the list. They never stand in for real row counts.
function order(table: Table) {
  return (table.label ? 4 : 0) + (table.estimate === 0 ? 0 : 1);
}

function Workspace({ catalog, path, chosen, choose }: {
  catalog: Catalog; path: string; chosen?: number | "files"; choose: (id: number | "files") => void;
}) {
  const { t } = useTranslation("portal");
  const [filter, setFilter] = useState("");
  const tables = [...(catalog.tables ?? [])].sort((a, b) => order(b) - order(a));
  const selected = chosen === "files" ? undefined : tables.find(t => t.id === chosen) ?? tables[0];
  const matches = tables.filter(t => [t.name, title(t.name, t.label)].some(value =>
    value.toLocaleLowerCase().includes(filter.trim().toLocaleLowerCase())));
  return <div className="inspect-workspace">
    <nav className="inspect-sources" aria-label={t("inspection.sources")}>
      <button type="button" className="inspect-source inspect-source-files" aria-pressed={!selected} onClick={() => choose("files")}>
        <Files size={17} aria-hidden /><span>{t("inspection.files")}</span><small>{catalog.fileCount.toLocaleString()}</small>
      </button>
      <h2>{t("inspection.sources")} <span>{tables.length}</span></h2>
      {tables.length > 0 && <label className="inspect-input">
        <Search size={15} aria-hidden />
        <input type="search" placeholder={t("inspection.findSource")} aria-label={t("inspection.findSource")}
          value={filter} onChange={e => setFilter(e.target.value)} />
      </label>}
      <div className="inspect-source-list">
        {!matches.length && <p className="inspect-hint">{t(catalog.tables === null ? "inspection.noDb"
          : !tables.length ? "inspection.noSources" : "inspection.noResults")}</p>}
        {matches.map(table => <button type="button" key={table.id} className="inspect-source"
          aria-pressed={selected?.id === table.id} title={table.name} onClick={() => choose(table.id)}>
          <Table2 size={15} aria-hidden /><span>{title(table.name, table.label)}</span>
        </button>)}
      </div>
    </nav>
    <DataBrowser key={selected?.id ?? "files"} source={selected} path={path} />
  </div>;
}
