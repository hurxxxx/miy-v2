import { useState } from "react";
import { ChevronLeft, ChevronRight, Download, FileText, FolderOpen, Search } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useUser } from "../data/session";
import { Button, Loading, Notice } from "../ui";
import { Records } from "./Records";
import { bytes, title, useRead, type Files, type Rows, type Table } from "./read";

export function DataBrowser({ path, source }: { path: string; source?: Table }) {
  const { t } = useTranslation("portal");
  const [draft, setDraft] = useState("");
  const [query, search] = useState("");
  const [page, go] = useState(0);
  const [attempt, retry] = useState(0);
  const view = source ? { view: "rows" as const, table: source.id, page, query } : { view: "files" as const, page, query };
  const { data, error } = useRead<Rows | Files>(path, view, attempt);
  const name = source ? title(source.name, source.label) : t("inspection.files");
  const placeholder = t(source ? "inspection.findRecord" : "inspection.findFile");
  function submit(value: string) {
    go(0);
    search(value.trim());
  }
  return (
    <section className="inspect-table" aria-label={name}>
      <div className="inspect-toolbar">
        <div className="inspect-table-title"><h2>{name}</h2>
          {source && <small>{source.name}</small>}
        </div>
        <form role="search" className="inspect-search" onSubmit={e => { e.preventDefault(); submit(draft); }}>
          <label className="inspect-input">
            <Search size={16} aria-hidden />
            <input type="search" maxLength={120} value={draft} aria-label={placeholder} placeholder={placeholder}
              onChange={e => { setDraft(e.target.value); if (!e.target.value) submit(""); }} />
          </label>
          <Button size="sm" type="submit">{t("inspection.search")}</Button>
          {query && <Button size="sm" variant="ghost" onClick={() => { setDraft(""); submit(""); }}>{t("inspection.clear")}</Button>}
        </form>
      </div>
      {error ? <Notice role="alert" tone="warning">{t(`inspection.${error}`)}
        <Button size="sm" onClick={() => retry(n => n + 1)}>{t("common:actions.retry")}</Button>
      </Notice> : !data ? <Loading /> : !data.items.length ?
        <div className="inspect-empty" role="status"><FolderOpen size={30} aria-hidden />
          <p>{t(query ? "inspection.noResults" : source ? "inspection.empty" : "inspection.noFiles")}</p>
        </div> :
        <div className="inspect-grid" key={page + "/" + query} tabIndex={0} aria-label={name} role="region">
          {"columns" in data && source ? <Records path={path} source={source} data={data} /> :
            !("columns" in data) && <Attachments path={path} data={data} />}
        </div>}
      <footer className="inspect-footer">
        <div>
          {data && <span role="status">{t("inspection.pageCount", { page: page + 1, total: data.items.length })}</span>}
          {data && "columns" in data && data.hidden > 0 &&
            <span>{t("inspection.protected", { total: data.hidden })}</span>}
        </div>
        <Button size="sm" disabled={!page || !data} onClick={() => go(n => n - 1)}>
          <ChevronLeft size={14} aria-hidden />{t("inspection.previous")}
        </Button>
        <Button size="sm" disabled={!data?.more} onClick={() => go(n => n + 1)}>
          {t("inspection.next")}<ChevronRight size={14} aria-hidden />
        </Button>
      </footer>
    </section>
  );
}

function Attachments({ data, path }: { data: Files; path: string }) {
  const { t, i18n } = useTranslation("portal");
  const { preferences } = useUser();
  const format = new Intl.DateTimeFormat(i18n.language, {
    dateStyle: "medium", timeStyle: "short", timeZone: preferences.timeZone,
  });
  return <table className="inspect-files">
    <thead><tr>
      <th>{t("inspection.file")}</th><th>{t("inspection.size")}</th><th>{t("inspection.uploadDate")}</th>
      <th>{t("inspection.state")}</th><th>{t("inspection.download")}</th>
    </tr></thead>
    <tbody>{data.items.map(file => <tr key={file.id}>
      <td><div><FileText size={16} aria-hidden /><bdi>{file.name}</bdi></div><small>{file.mime}</small></td>
      <td>{bytes(file.size)}</td>
      <td><time dateTime={file.createdAt}>{format.format(new Date(file.createdAt))}</time></td>
      <td>{t(file.corrupt ? "inspection.corrupt" : file.attached ? "inspection.attached" : "inspection.ready")}</td>
      <td>{!file.corrupt && <a href={path + "/files/" + file.id} download
        aria-label={t("inspection.downloadFile", { name: file.name })}>
        <Download size={15} aria-hidden /> {t("inspection.download")}
      </a>}</td>
    </tr>)}</tbody>
  </table>;
}
