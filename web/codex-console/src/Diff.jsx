import React, { useMemo, useState } from "react";
import { ChevronRight, FileMinus, FilePlus, FileText, FileSymlink } from "lucide-react";
import { highlight } from "./Markdown.jsx";
import { langOf } from "./format.js";

export function DiffStat({ add, del }) {
  return (
    <span className="diffstat">
      {add > 0 && <b className="add">+{add}</b>}
      {del > 0 && <b className="del">−{del}</b>}
      {!add && !del && <b className="mute">0</b>}
    </span>
  );
}

const icons = { added: FilePlus, deleted: FileMinus, renamed: FileSymlink };
const statusText = { added: "추가", deleted: "삭제", renamed: "이동", modified: "수정" };

function numbered(lines) {
  let a = 0,
    b = 0;
  return lines.map((l) => {
    if (l.t === "hunk") {
      const m = l.s.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)/);
      if (m) {
        a = +m[1];
        b = +m[2];
      }
      return { ...l };
    }
    if (l.t === "add") return { ...l, b: b++ };
    if (l.t === "del") return { ...l, a: a++ };
    if (l.t === "ctx") return { ...l, a: a++, b: b++ };
    return { ...l };
  });
}

export function DiffBody({ file, limit = 1500 }) {
  const lang = langOf(file.path);
  const rows = useMemo(() => numbered(file.lines.slice(0, limit)), [file, limit]);
  const highlightOn = lang && rows.length < 1200;
  if (file.binary) return <div className="diff-empty">바이너리 파일</div>;
  if (!rows.length) return <div className="diff-empty">내용 변경 없음</div>;
  return (
    <div className="diff-scroll">
      <table className="diff">
        <tbody>
          {rows.map((l, i) =>
            l.t === "hunk" ? (
              <tr key={i} className="hunk">
                <td colSpan={3}>{l.s}</td>
              </tr>
            ) : (
              <tr key={i} className={l.t}>
                <td className="ln">{l.a ?? ""}</td>
                <td className="ln">{l.b ?? ""}</td>
                <td className="src">
                  <span className="sign">{l.t === "add" ? "+" : l.t === "del" ? "−" : " "}</span>
                  {highlightOn && l.t !== "meta" ? <span dangerouslySetInnerHTML={{ __html: highlight(l.s, lang) || " " }} /> : <span>{l.s || " "}</span>}
                </td>
              </tr>
            ),
          )}
          {file.lines.length > limit && (
            <tr className="meta">
              <td colSpan={3}>… {file.lines.length - limit}줄 더 있음</td>
            </tr>
          )}
        </tbody>
      </table>
    </div>
  );
}

export function DiffFile({ file, defaultOpen = false }) {
  const [open, setOpen] = useState(defaultOpen);
  const Icon = icons[file.status] || FileText;
  const parts = file.path.split("/");
  const name = parts.pop();
  return (
    <div className={`diff-file ${open ? "open" : ""}`}>
      <button type="button" className="diff-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <ChevronRight className="chev" size={14} />
        <Icon size={14} className={`fs-${file.status}`} />
        <span className="path" title={file.path}>
          {parts.length > 0 && <span className="dir">{parts.join("/")}/</span>}
          <span className="name">{name}</span>
        </span>
        {file.status !== "modified" && <span className={`tag fs-${file.status}`}>{statusText[file.status]}</span>}
        <DiffStat add={file.add} del={file.del} />
      </button>
      {open && (
        <>
          {file.status !== "deleted" && (
            <button className="file-ref" data-open-file={file.path}>
              파일 열기
            </button>
          )}
          <DiffBody file={file} />
        </>
      )}
    </div>
  );
}

export function DiffList({ files, openFirst = false }) {
  return (
    <div className="diff-list">
      {files.map((f, i) => (
        <DiffFile key={f.path + i} file={f} defaultOpen={openFirst && i === 0 && files.length < 4} />
      ))}
    </div>
  );
}
