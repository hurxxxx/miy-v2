import React from "react";
import { undo, redo, isolateHistory } from "@codemirror/commands";
import { Bold, Heading2, Italic, Link2, List, ListChecks, ListOrdered, MessageSquarePlus, Redo2, Undo2 } from "lucide-react";

const inline =
  (before, after = before) =>
  (text, empty) => ({
    text: before + (text || "내용") + after,
    select: empty ? [before.length, before.length + 2] : null,
  });
const prefix = (mark) => (text) => ({
  text: text
    .split("\n")
    .map((line, i) => mark(i) + line)
    .join("\n"),
});
const formats = [
  ["굵게", Bold, inline("**")],
  ["기울임", Italic, inline("*")],
  ["제목", Heading2, prefix(() => "## "), true],
  ["링크", Link2, inline("[", "](https://)")],
  ["글머리 기호", List, prefix(() => "- "), true],
  ["번호 목록", ListOrdered, prefix((i) => i + 1 + ". "), true],
  ["할 일 목록", ListChecks, prefix(() => "- [ ] "), true],
];

export default function EditorActions({ viewRef, writing, onRequest }) {
  const act = (command) => {
    const view = viewRef.current;
    if (!view) return;
    command(view);
    view.focus();
  };
  const apply = (format, lines) =>
    act((view) => {
      const { doc, selection } = view.state;
      const range = selection.main;
      const from = lines ? doc.lineAt(range.from).from : range.from;
      const to = lines ? doc.lineAt(Math.max(range.from, range.to - 1)).to : range.to;
      const formatted = format(doc.sliceString(from, to), from === to);
      const [a, b] = formatted.select || [formatted.text.length, formatted.text.length];
      view.dispatch({
        changes: { from, to, insert: formatted.text },
        selection: { anchor: from + a, head: from + b },
        annotations: isolateHistory.of("full"),
        scrollIntoView: true,
      });
    });
  return (
    <div className="editor-actions review-bar" role="group" aria-label="편집 도구">
      <button title="실행 취소" aria-label="실행 취소" onClick={() => act(undo)}>
        <Undo2 size={14} />
      </button>
      <button title="다시 실행" aria-label="다시 실행" onClick={() => act(redo)}>
        <Redo2 size={14} />
      </button>
      {writing &&
        formats.map(([title, Icon, format, lines]) => (
          <button key={title} title={title} aria-label={title} onClick={() => apply(format, lines)}>
            <Icon size={15} />
          </button>
        ))}
      <button
        onClick={() => {
          const state = viewRef.current?.state;
          if (!state) return;
          const { from, to } = state.selection.main;
          const start = state.doc.lineAt(from);
          const end = state.doc.lineAt(Math.max(from, to - 1));
          const lines = start.number + (start.number === end.number ? "" : "–" + end.number) + "행";
          const quote = from === to ? start.text : state.sliceDoc(from, to);
          onRequest(lines + (quote ? " · " + quote.slice(0, 300) + (quote.length > 300 ? "…" : "") : ""));
        }}
      >
        <MessageSquarePlus size={14} />
        수정 요청
      </button>
    </div>
  );
}
