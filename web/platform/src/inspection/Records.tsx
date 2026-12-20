import { useState } from "react";
import { ArrowUpRight, ChevronLeft, ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Dialog } from "@miy/ui";
import { resources } from "../platform/i18n/resources";
import { Button, Loading, Notice } from "../ui";
import { bytes, title, useRead, type Column, type RecordRow, type Rows, type Table } from "./read";

// Existing applications predate the optional PostgreSQL labels.
function useColumnLabel() {
  const { t } = useTranslation("portal");
  const known = resources["ko-KR"].portal.inspection.fields;
  return (column: Column) => {
    if (column.label) return column.label;
    const key = column.name.replace(/([a-z])([A-Z])/g, "$1_$2").toLowerCase();
    return Object.prototype.hasOwnProperty.call(known, key)
      ? t(`inspection.fields.${key as keyof typeof known}`)
      : title(column.name, null);
  };
}

// Bring human-readable labels to the front of wide tables. Keep every column,
// including technical keys for troubleshooting, available in the detail view.
function priority(col: Column) {
  if (col.label || /^(title|name|subject|summary|display_name|label)$/i.test(col.name)) return 0;
  if (col.kind === "date") return 2;
  if (col.primary || /(^|_)id$/i.test(col.name)) return 3;
  if (col.kind === "json" || col.kind === "binary") return 4;
  return 1;
}

function Cell({ col, index, item, full = false }: { col: Column; index: number; item: RecordRow; full?: boolean }) {
  const { t } = useTranslation("portal");
  const value = item.values[index];
  const clipped = item.clipped.includes(index);
  if (value === null || value === undefined) return <span className="inspect-null">—</span>;
  if (col.kind === "binary") return <span>{bytes(Number(value))} · {t("inspection.binary")}</span>;
  if (!value && clipped) return <span className="inspect-null">{t("inspection.limited")}</span>;
  if (col.kind === "boolean") return <span>{t(value === "true" ? "inspection.yes" : "inspection.no")}</span>;
  return <><bdi className={col.kind === "json" ? "inspect-json" : undefined}>{value || t("inspection.blank")}</bdi>
    {clipped && (full ? <small>{t("inspection.partial")}</small> : "…")}</>;
}

export function Records({ path, source, data }: { path: string; source: Table; data: Rows }) {
  const { t } = useTranslation("portal");
  const [current, select] = useState<number>();
  const label = useColumnLabel();
  const ordered = data.columns.map((col, index) => ({ col, index }))
    .sort((a, b) => priority(a.col) - priority(b.col));
  return <>
    <table className="inspect-records">
      <thead><tr><th scope="col">{t("inspection.details")}</th>
        {ordered.map(({ col }) => <th key={col.name} title={col.name} scope="col">{label(col)}</th>)}
      </tr></thead>
      <tbody>
        {data.items.map((item, rowIndex) => <tr key={item.row} onClick={e => {
          if (!window.getSelection()?.toString() && !(e.target as HTMLElement).closest("button")) select(rowIndex);
        }}>
          <td><button type="button" aria-label={t("inspection.showRecord", { index: rowIndex + 1 })}
            onClick={() => select(rowIndex)}>{t("inspection.view")}<ArrowUpRight size={14} aria-hidden /></button>
          </td>
          {ordered.map(({ col, index }) => <td key={col.name}>
            <Cell item={item} col={col} index={index} />
          </td>)}
        </tr>)}
      </tbody>
    </table>
    {current !== undefined && data.items[current] &&
      <Dialog open onOpenChange={open => { if (!open) select(undefined); }} title={title(source.name, source.label)}
        maxWidth="max-w-4xl" closeLabel={t("inspection.close")}
        description={t("inspection.position", { index: current + 1, total: data.items.length })}
        actions={<>
          <Button disabled={current === 0} onClick={() => select(current - 1)}>
            <ChevronLeft size={16} aria-hidden />{t("inspection.previousRecord")}</Button>
          <Button disabled={current === data.items.length - 1} onClick={() => select(current + 1)}>
            {t("inspection.nextRecord")}<ChevronRight size={16} aria-hidden /></Button>
          <Button variant="primary" onClick={() => select(undefined)}>{t("inspection.close")}</Button>
        </>}>
        <Detail key={current} path={path} table={source.id} row={data.items[current].row} />
      </Dialog>}
  </>;
}

function Detail({ path, table, row }: { path: string; table: number; row: string }) {
  const { t } = useTranslation("portal");
  const { data, error } = useRead<Rows>(path, { view: "record", table, row });
  if (error) return <Notice role="alert" tone="warning">{t(`inspection.${error}`)}</Notice>;
  const item = data?.items[0];
  const label = useColumnLabel();
  if (!data || !item) return <Loading />;
  return <dl className="inspect-detail">
    {data.columns.map((col, index) => (
      <div key={col.name}>
        <dt>{label(col)}{label(col) !== col.name && <small>{col.name}</small>}</dt>
        <dd>
          <Cell col={col} item={item} index={index} full />
          {(item.clipped.includes(index) || (col.kind === "binary" && !!Number(item.values[index]))) &&
            <ExpandedField path={path} table={table} row={row} col={col} />}
        </dd>
      </div>
    ))}
  </dl>;
}

function ExpandedField({ path, table, row, col }: { path: string; table: number; row: string; col: Column }) {
  const { t } = useTranslation("portal");
  const [expanded, setExpanded] = useState(false);
  return <div className="inspect-expand">
    <Button size="sm" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
      {t(expanded ? "inspection.collapse" : col.kind === "binary" ? "inspection.hex" : "inspection.expand")}
    </Button>
    {expanded && <FieldPages path={path} table={table} row={row} col={col} />}
  </div>;
}

function FieldPages({ path, table, row, col }: { path: string; table: number; row: string; col: Column }) {
  const { t } = useTranslation("portal");
  const [part, show] = useState(0);
  const { data, error } = useRead<{ content: string | null; more: boolean }>(path,
    { view: "field", table, row, column: col.number, part });
  if (error) return <Notice role="alert" tone="warning">{t(`inspection.${error}`)}</Notice>;
  if (!data) return <Loading />;
  if (data.content === null) return <p>{t("inspection.restricted")}</p>;
  const text = col.kind === "binary"
    ? data.content.match(/.{1,32}/g)?.map((line, i) =>
      (part * 1024 + i * 16).toString(16).padStart(8, "0") + "  " + line.match(/../g)?.join(" ")).join("\n")
    : data.content;
  return <div>
    <pre tabIndex={0}>{text}</pre>
    {(part > 0 || data.more) && <div className="inspect-parts">
      <Button size="sm" disabled={!part} onClick={() => show(part - 1)}>{t("inspection.previous")}</Button>
      <span>{t("inspection.part", { index: part + 1 })}</span>
      <Button size="sm" disabled={!data.more} onClick={() => show(part + 1)}>{t("inspection.next")}</Button>
    </div>}
  </div>;
}
