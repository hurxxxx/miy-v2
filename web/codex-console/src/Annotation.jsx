import React, { useRef, useState } from "react";

function point(e) {
  const box = e.currentTarget.getBoundingClientRect();
  const unit = (v) => Math.min(1, Math.max(0, v));
  return { x: unit((e.clientX - box.left) / box.width), y: unit((e.clientY - box.top) / box.height) };
}
const percent = (n) => Math.round(n * 100) + "%";

export default function Annotation({ onPick, prefix = "", port }) {
  const start = useRef(null);
  const [rect, setRect] = useState(null);
  function update(a, b, end) {
    const x = Math.min(a.x, b.x),
      y = Math.min(a.y, b.y);
    const w = Math.abs(a.x - b.x),
      h = Math.abs(a.y - b.y);
    const area = w > 0.012 && h > 0.012;
    setRect({ left: percent(x), top: percent(y), width: area ? percent(w) : "8px", height: area ? percent(h) : "8px" });
    if (!end) return;
    const where =
      prefix +
      "가로 " +
      percent(x) +
      ", 세로 " +
      percent(y) +
      (area ? " · 너비 " + percent(w) + ", 높이 " + percent(h) : "");
    onPick(where);
    const channel = port?.current;
    if (channel) {
      channel.onmessage = ({ data }) => {
        if (typeof data?.label === "string") onPick(where + " · " + data.label.slice(0, 240));
      };
      channel.postMessage({ x: x + w / 2, y: y + h / 2 });
    }
  }
  return (
    <button
      type="button"
      className="annotation-overlay"
      aria-label="주석 위치 선택"
      title="클릭하거나 드래그해 영역을 지정하세요"
      onPointerDown={(e) => {
        if (!e.isPrimary || e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        start.current = point(e);
        setRect(null);
      }}
      onPointerMove={(e) => {
        if (e.isPrimary && start.current) update(start.current, point(e), false);
      }}
      onPointerUp={(e) => {
        if (!e.isPrimary || !start.current) return;
        update(start.current, point(e), true);
        start.current = null;
      }}
      onPointerCancel={() => {
        start.current = null;
        setRect(null);
      }}
      onClick={(e) => {
        if (e.detail === 0) update({ x: 0.5, y: 0.5 }, { x: 0.5, y: 0.5 }, true);
      }}
    >
      {rect && <span style={rect} />}
    </button>
  );
}
