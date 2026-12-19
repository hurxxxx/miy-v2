import React, { useMemo, useState } from "react";
import Papa from "papaparse";
import Chart from "./SeriesChart.jsx";
import { ArrowUpDown, ChartColumn, Download, Table2 } from "lucide-react";

const pageSize = 60;
const collator = new Intl.Collator("ko-KR", { numeric: true, sensitivity: "base" });
export function columnName(index) {
  let result = "";
  for (let n = index + 1; n; n = Math.floor((n - 1) / 26)) result = String.fromCharCode(65 + ((n - 1) % 26)) + result;
  return result;
}
function parse(text, name) {
  if (text.length > 4 * 1024 * 1024) return null;
  const result = Papa.parse(text, {
    delimiter: /\.tsv$/i.test(name) ? "\t" : "",
    delimitersToGuess: [",", "\t", ";", "|"],
    preview: 20002,
  });
  if (result.errors.some((e) => e.type === "Quotes")) return null;
  const data = result.data;
  if (data.at(-1)?.length === 1 && !data.at(-1)[0]) data.pop();
  const width = data.reduce((n, r) => Math.max(n, r.length), 0);
  if (width > 256 || data.length > 20000 || width * data.length > 500000) return null;
  return [{ name, width, rows: data.map((cells, i) => ({ cells, number: i + 1 })) }];
}

function numeric(value) {
  const raw = String(value ?? "")
    .trim()
    .replace(/%$/, "");
  const n = Number(raw.replaceAll(",", ""));
  return raw && /^[-+]?(?:\d+|\d{1,3}(?:,\d{3})+)(?:\.\d+)?(?:[Ee][+-]?\d+)?$/.test(raw) && Number.isFinite(n) ? n : null;
}
function compare(a, b) {
  const left = numeric(a),
    right = numeric(b);
  return left !== null && right !== null ? left - right : collator.compare(a || "", b || "");
}
function exportCsv(name, header, rows) {
  const csv = Papa.unparse([...(header ? [header.cells] : []), ...rows.map((r) => r.cells)], {
    escapeFormulae: /^(?:[\t\r\n]|\s*[=+\-@])/,
  });
  const url = URL.createObjectURL(new Blob(["\uFEFF", csv], { type: "text/csv;charset=utf-8" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name.replace(/\.(csv|tsv)$/i, "") + "-선택.csv";
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 30000);
}

function Grid({ sheet, onSelection }) {
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);
  const [head, setHead] = useState(true);
  const [sort, setSort] = useState(null);
  const [chart, setChart] = useState(false);
  const [focus, setFocus] = useState(null);
  const header = head ? sheet.rows[0] : null;
  const labels = Array.from({ length: sheet.width }, (_, i) => header?.cells[i] || columnName(i));
  const rows = useMemo(() => {
    const needle = query.trim().toLocaleLowerCase();
    const list = sheet.rows
      .slice(head ? 1 : 0)
      .filter((r) => !needle || r.cells.some((v) => v.toLocaleLowerCase().includes(needle)));
    if (sort) list.sort((a, b) => sort.sign * compare(a.cells[sort.col], b.cells[sort.col]));
    return list;
  }, [query, sort, head, sheet]);
  const choose = (row, col) => {
    const address = columnName(col) + row.number;
    const content = [row.cells[col], row.formulas?.[col]].filter((v, i, arr) => v && arr.indexOf(v) === i).join(" · ");
    setFocus({ address, content });
    onSelection(sheet.name + "!" + address + " · " + content.slice(0, 300));
  };
  const clear = () => {
    setFocus(null);
    setPage(0);
    onSelection("");
  };
  if (!sheet.rows.length) return <p>표시할 데이터가 없습니다.</p>;
  return (
    <>
      <div className="artifact-tools grid-tools">
        <button aria-pressed={!chart} onClick={() => setChart(false)}>
          <Table2 size={14} />표
        </button>
        <button aria-pressed={chart} onClick={() => setChart(true)}>
          <ChartColumn size={14} />
          차트
        </button>
        <input
          aria-label="표에서 검색"
          type="search"
          placeholder="행 필터"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            clear();
          }}
        />
        <button disabled={!rows.length} onClick={() => exportCsv(sheet.name, header, rows)}>
          <Download size={14} />
          CSV
        </button>
      </div>
      <div className="grid-status">
        <label>
          <input
            type="checkbox"
            checked={head}
            onChange={(e) => {
              setHead(e.target.checked);
              clear();
            }}
          />{" "}
          첫 행 제목
        </label>
        <span>
          {rows.length.toLocaleString()}행 · {sheet.width}열
        </span>
      </div>
      <div className="cell-value" role="status">
        {focus ? (
          <>
            <strong>{focus.address}</strong> {focus.content}
          </>
        ) : (
          "셀을 선택해 값과 수식을 확인하세요."
        )}
      </div>
      {chart ? (
        <Chart rows={rows} labels={labels} choose={choose} name={sheet.name} numeric={numeric} columnName={columnName} />
      ) : (
        <div className="sheet-viewport" tabIndex={0} role="region" aria-label="시트 데이터">
          <table>
            <thead>
              <tr>
                <th scope="col">#</th>
                {labels.map((label, i) => (
                  <th
                    key={i}
                    scope="col"
                    aria-sort={sort?.col === i ? (sort.sign > 0 ? "ascending" : "descending") : "none"}
                  >
                    <button
                      title={label}
                      onClick={() => {
                        setSort(sort?.col !== i ? { col: i, sign: 1 } : sort.sign > 0 ? { col: i, sign: -1 } : null);
                        setPage(0);
                      }}
                    >
                      {label}
                      {sort?.col === i ? sort.sign > 0 ? " ↑" : " ↓" : <ArrowUpDown size={12} />}
                    </button>
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.slice(page * pageSize, page * pageSize + pageSize).map((row) => (
                <tr key={row.number}>
                  <th scope="row">{row.number}</th>
                  {labels.map((_, i) => {
                    const address = columnName(i) + row.number;
                    return (
                      <td key={i}>
                        <button
                          aria-label={address + " " + (row.cells[i] || "")}
                          title={row.cells[i]}
                          aria-pressed={focus?.address === address}
                          onClick={() => choose(row, i)}
                        >
                          {row.cells[i]}
                        </button>
                      </td>
                    );
                  })}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {!chart && rows.length > pageSize && (
        <div className="artifact-tools">
          <button disabled={!page} onClick={() => setPage(page - 1)}>
            이전 행
          </button>
          <span>
            {page + 1} / {Math.ceil(rows.length / pageSize)}
          </span>
          <button disabled={page + 1 >= Math.ceil(rows.length / pageSize)} onClick={() => setPage(page + 1)}>
            다음 행
          </button>
        </div>
      )}
    </>
  );
}

export default function DataTable({ name, text, sheets, onSelection }) {
  const [index, setIndex] = useState(0);
  const book = useMemo(() => sheets || parse(text, name), [sheets, text, name]);
  if (!book) return <p role="alert">표를 표시할 수 없습니다. 구분 기호와 파일 크기를 확인하거나 소스 보기를 이용하세요.</p>;
  const sheet = book[index] || book[0];
  return (
    <section className="sheet-view" aria-label="표 미리보기">
      {sheets && (
        <>
          <div className="sheet-tabs" role="group" aria-label="워크시트">
            {book.map((s, i) => (
              <button
                aria-pressed={index === i}
                key={i}
                onClick={() => {
                  setIndex(i);
                  onSelection("");
                }}
              >
                {s.name}
              </button>
            ))}
          </div>
          <p className="file-hint">저장된 셀 값을 표시합니다. 서식과 원본 차트는 인쇄 보기에서 확인하세요.</p>
        </>
      )}
      <Grid key={sheets ? index : text} sheet={sheet} onSelection={onSelection} />
    </section>
  );
}
