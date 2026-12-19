import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronLeft, ChevronRight, Search } from "lucide-react";
import DOMPurify from "dompurify";
import { marked, Renderer } from "marked";
import Papa from "papaparse";
import { appMatcher } from "../lib/app-search";
import type { Material } from "./model";

// Reports are purely textual. Do not import linked media or create external
// navigations, forms, inline styles or elements with user-controlled IDs.
function renderReport(text: string) {
  const renderer = new Renderer();
  renderer.html = () => "";
  renderer.image = ({ text }) => text;
  const html = marked.parse(text, { async: false, renderer });
  return DOMPurify.sanitize(html, {
    ALLOWED_TAGS: ["h1", "h2", "h3", "h4", "h5", "h6", "p", "strong", "em", "del", "ul", "ol", "li",
      "table", "thead", "tbody", "tr", "th", "td", "pre", "code", "blockquote", "br", "hr"],
    ALLOWED_ATTR: [], ALLOW_ARIA_ATTR: false, ALLOW_DATA_ATTR: false,
  });
}

const perPage = 75;
function DataTable({ content, title }: { content: string; title: string }) {
  const { t } = useTranslation("portal");
  const [q, setQ] = useState("");
  const [page, setPage] = useState(1);
  const records = useMemo(() => Papa.parse(content, { delimiter: ",", skipEmptyLines: true }).data, [content]);
  const rows = useMemo(() => {
    const matches = appMatcher(q);
    return records.slice(1).filter(row => !q || row.some(matches));
  }, [records, q]);
  const pages = Math.ceil(rows.length / perPage);
  return <>
    <div className="materials-page-tools">
      <label className="materials-search">
        <Search size={16} aria-hidden />
        <input value={q} placeholder={t("materials.findRow")} aria-label={t("materials.findRow")}
          onChange={e => { setQ(e.target.value); setPage(1); }} />
      </label>
      <span role="status">{t("materials.rows", { total: rows.length.toLocaleString() })}</span>
      {pages > 1 && <div className="materials-paging">
        <button type="button" aria-label={t("materials.previousPage")} disabled={page === 1}
          onClick={() => setPage(page - 1)}><ChevronLeft size={17} aria-hidden /></button>
        {t("materials.pageOf", { page, total: pages })}
        <button type="button" aria-label={t("materials.nextPage")} disabled={page === pages}
          onClick={() => setPage(page + 1)}><ChevronRight size={17} aria-hidden /></button>
      </div>}
    </div>
    <div className="materials-table" key={page + q} tabIndex={0}>
      <table aria-label={title}>
        <thead><tr>{records[0]?.map((cell, i) => <th scope="col" key={i}>{cell}</th>)}</tr></thead>
        <tbody>{rows.slice((page - 1) * perPage, page * perPage).map((row, i) =>
          <tr key={i}>{row.map((cell, j) => <td key={j}>{cell}</td>)}</tr>)}</tbody>
      </table>
      {rows.length === 0 && <p className="materials-empty">{t("materials.noRows")}</p>}
    </div>
  </>;
}

export function DocumentView({ item, content }: { item: Material; content: string }) {
  const { t } = useTranslation("portal");
  const text = useMemo(() => {
    try {
      if (item.kind === "json") return JSON.stringify(JSON.parse(content), null, 2);
      if (item.kind === "markdown") return renderReport(content);
      return content;
    } catch {
      return null;
    }
  }, [item.kind, content]);
  if (text === null) return <div className="materials-empty" role="alert">{t("materials.unsupported")}</div>;
  if (item.kind === "csv") return <DataTable content={content} title={item.title} />;
  return <div className="materials-reading" tabIndex={0}>
    {item.kind === "markdown"
      ? <article dangerouslySetInnerHTML={{ __html: text }} />
      : <pre>{text}</pre>}
  </div>;
}
