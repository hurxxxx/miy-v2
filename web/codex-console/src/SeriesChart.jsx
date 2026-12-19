import React, { useEffect, useRef, useState } from "react";
import { Download } from "lucide-react";

const colors = [
  "#087b5b",
  "#3277cc",
  "#bc6326",
  "#7659c9",
  "#1c95ac",
  "#c44268",
  "#7d9937",
  "#b78026",
  "#7d899f",
  "#b748ce",
];
const short = new Intl.NumberFormat("ko", { notation: "compact", maximumSignificantDigits: 4 });
const percent = new Intl.NumberFormat("ko", { style: "percent", maximumFractionDigits: 1 });
const types = { bar: "막대", line: "꺾은선", pie: "원형", scatter: "산점도" };

function axis(values, zero) {
  const first = Math.min(...values),
    last = Math.max(...values);
  const low = zero ? Math.min(0, first) : first;
  let high = zero ? Math.max(0, last) : last;
  if (high === low) high = low + (Math.abs(low) * 0.1 || 1);
  const unit = (high - low) / 4;
  const magnitude = 10 ** Math.floor(Math.log10(unit));
  const step = ([1, 2, 2.5, 5, 10].find((k) => k * magnitude >= unit) || 10) * magnitude;
  const start = Math.floor(low / step) * step;
  const end = Math.ceil(high / step) * step;
  if (!Number.isFinite(end - start) || end <= start) return null;
  const ticks = Array.from({ length: Math.min(9, Math.round((end - start) / step) + 1) }, (_, i) => {
    const n = start + i * step;
    return Math.abs(n) < step * 1e-7 ? 0 : n;
  });
  return { ticks, position: (n) => (n - start) / (end - start) };
}

function Pie({ points, total, propsFor }) {
  let offset = 0;
  const point = (ratio) => 138 + 103 * Math.sin(2 * Math.PI * ratio) + "," + (128 - 103 * Math.cos(2 * Math.PI * ratio));
  return points.map((p, i) => {
    const size = p.n / total;
    const path = "M138,128 L" + point(offset) + " A103,103 0 " + (size > 0.5 ? 1 : 0) + ",1 " + point(offset + size) + " Z";
    offset += size;
    const y = 128 - (points.length - 1) * 11 + 22 * i;
    return (
      <g key={p.row.number} {...propsFor(p)}>
        {size === 1 ? (
          <circle cx="138" cy="128" r="103" fill={colors[i]} />
        ) : (
          <path fill={colors[i]} stroke="var(--panel)" strokeWidth="1.5" d={path} />
        )}
        <circle cx="283" cy={y} r="5" fill={colors[i]} />
        <text x="299" y={y + 4}>
          {p.label.slice(0, 16)}
        </text>
        <text x="533" y={y + 4} textAnchor="end">
          {short.format(p.n)} · {percent.format(size)}
        </text>
      </g>
    );
  });
}

function Plot({ points, style, propsFor, horizontal, vertical }) {
  const y = (v) => 214 - 183 * vertical.position(v);
  const unit = 456 / points.length;
  const at = (i) => 70 + (horizontal ? 456 * horizontal.position(points[i].horizontal) : (i + 0.5) * unit);
  return (
    <>
      {vertical.ticks.map((n, i) => (
        <g key={i}>
          <line x1="70" y1={y(n)} x2="526" y2={y(n)} stroke="var(--line-strong)" />
          <text x="60" y={y(n) + 4} textAnchor="end">
            {short.format(n)}
          </text>
        </g>
      ))}
      {horizontal &&
        horizontal.ticks.map((n, i) => (
          <text key={i} x={70 + 456 * horizontal.position(n)} y="237" textAnchor="middle">
            {short.format(n)}
          </text>
        ))}
      {style === "line" && (
        <polyline
          points={points.map((p, i) => at(i) + "," + y(p.n)).join(" ")}
          fill="none"
          stroke="var(--accent)"
          strokeWidth="2.5"
        />
      )}
      {points.map((p, i) => (
        <g key={p.row.number} {...propsFor(p)}>
          {style === "bar" ? (
            <rect
              x={at(i) - unit * 0.32}
              y={Math.min(y(0), y(p.n))}
              width={unit * 0.64}
              height={Math.max(1, Math.abs(y(p.n) - y(0)))}
              rx={Math.min(5, unit / 3)}
            />
          ) : (
            <circle cx={at(i)} cy={y(p.n)} r="4.5" />
          )}
          {!horizontal && i % Math.ceil(points.length / 6) === 0 && (
            <text x={at(i)} y="237" textAnchor="middle">
              {p.label.slice(0, 8)}
            </text>
          )}
        </g>
      ))}
    </>
  );
}

// Export only the chart we built from text and numbers, never an SVG supplied
// by a conversation. Resolve theme colors before leaving the app's stylesheet.
async function chartImage(svg) {
  const copy = svg.cloneNode(true);
  const nodes = [svg, ...svg.querySelectorAll("*")];
  const styles = ["font-family", "font-size", "fill", "stroke", "stroke-width"];
  [copy, ...copy.querySelectorAll("*")].forEach((node, i) => {
    const css = getComputedStyle(nodes[i]);
    for (const key of styles) node.style.setProperty(key, css.getPropertyValue(key));
  });
  copy.setAttribute("width", "1100");
  copy.setAttribute("height", "520");
  const blob = new Blob([new XMLSerializer().serializeToString(copy)], { type: "image/svg+xml" });
  const src = URL.createObjectURL(blob);
  try {
    const image = new Image();
    image.src = src;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = 1100;
    canvas.height = 520;
    const ctx = canvas.getContext("2d");
    ctx.fillStyle = getComputedStyle(document.documentElement).getPropertyValue("--panel").trim();
    ctx.fillRect(0, 0, 1100, 520);
    ctx.drawImage(image, 0, 0);
    return canvas.toDataURL("image/png");
  } finally {
    URL.revokeObjectURL(src);
  }
}

export default function Chart({ rows, name, labels, choose, numeric, columnName }) {
  const [style, setStyle] = useState("bar");
  const [x, setX] = useState(0);
  const [value, setValue] = useState(() => {
    const i = labels.findIndex((_, j) => j > 0 && rows.some((r) => numeric(r.cells[j]) !== null));
    return i < 0 ? 0 : i;
  });
  const [hover, setHover] = useState("");
  const [image, setImage] = useState("");
  const [error, setError] = useState("");
  const svg = useRef(null);
  const pie = style === "pie",
    scatter = style === "scatter";
  const series = rows
    .map((row) => ({
      row,
      label: row.cells[x] || String(row.number),
      n: numeric(row.cells[value]),
      horizontal: numeric(row.cells[x]),
    }))
    .filter((p) => p.n != null && (!scatter || p.horizontal != null));
  const points = series.slice(0, pie ? 10 : 80);
  const total = points.reduce((sum, p) => sum + p.n, 0);
  const vertical = axis(
    points.map((p) => p.n),
    !scatter,
  );
  const horizontal = scatter
    ? axis(
        points.map((p) => p.horizontal),
        false,
      )
    : null;
  const title = labels[x] + "별 " + labels[value];
  const options = labels.map((label, i) => (
    <option value={i} key={i}>
      {columnName(i)} · {label}
    </option>
  ));
  const propsFor = (p) => {
    const label = p.label + " · " + p.row.cells[value];
    return {
      tabIndex: 0,
      role: "button",
      "aria-label": label,
      onMouseEnter: () => setHover(label),
      onMouseLeave: () => setHover(""),
      onFocus: () => setHover(label),
      onBlur: () => setHover(""),
      onClick: () => choose(p.row, value),
      onKeyDown: (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          choose(p.row, value);
        }
      },
    };
  };
  useEffect(() => {
    setImage("");
    setHover("");
    setError("");
  }, [style, x, value, rows]);
  async function exportImage(download) {
    try {
      const target = svg.current;
      const result = image || (await chartImage(target));
      if (target !== svg.current) return;
      if (download) {
        const link = document.createElement("a");
        link.href = result;
        link.download = name.replace(/\.(csv|tsv)$/i, "") + "-" + types[style] + ".png";
        link.click();
      } else setImage(result);
    } catch {
      setError("이미지를 만들 수 없습니다.");
    }
  }
  const problem =
    !points.length || !vertical || (scatter && !horizontal)
      ? scatter
        ? "두 개의 숫자 열을 선택하세요."
        : "값에 숫자가 있는 열을 선택하세요."
      : pie && (points.some((p) => p.n < 0) || !(total > 0) || !Number.isFinite(total) || series.length > 10)
        ? "원형 차트는 합계가 양수인 0 이상의 값 10개까지 표시합니다. 행 필터로 범위를 좁히세요."
        : "";
  return (
    <div className="data-chart">
      <div className="artifact-tools">
        <select
          aria-label="차트 종류"
          value={style}
          onChange={(e) => {
            setStyle(e.target.value);
            if (e.target.value === "scatter") {
              const col = labels.findIndex((_, i) => i !== value && rows.some((r) => numeric(r.cells[i]) != null));
              if (col >= 0) setX(col);
            }
          }}
        >
          {Object.entries(types).map(([type, label]) => (
            <option value={type} key={type}>
              {label}
            </option>
          ))}
        </select>
        <label>
          {scatter ? "X축" : "항목"}{" "}
          <select value={x} onChange={(e) => setX(+e.target.value)}>
            {options}
          </select>
        </label>
        <label>
          {scatter ? "Y축" : "값"}{" "}
          <select value={value} onChange={(e) => setValue(+e.target.value)}>
            {options}
          </select>
        </label>
      </div>
      {problem ? (
        <p role="status">{problem}</p>
      ) : (
        <>
          <div className="chart-heading">
            <strong>{title}</strong>
            <div className="artifact-tools">
              <button onClick={() => (image ? setImage("") : exportImage(false))}>
                {image ? "대화형 차트" : "이미지 보기"}
              </button>
              <button onClick={() => exportImage(true)}>
                <Download size={14} />
                PNG
              </button>
            </div>
          </div>
          {image ? (
            <img src={image} alt={title} />
          ) : (
            <svg viewBox="0 0 550 260" role="group" aria-label={title} ref={svg}>
              {pie ? (
                <Pie points={points} total={total} propsFor={propsFor} />
              ) : (
                <Plot points={points} style={style} propsFor={propsFor} horizontal={horizontal} vertical={vertical} />
              )}
            </svg>
          )}
          <p role="status">
            {error ||
              hover ||
              series.length +
                "개 중 " +
                points.length +
                "개 표시" +
                (image ? " · 정적 이미지" : " · 항목을 선택하면 셀 값이 표시됩니다.")}
          </p>
        </>
      )}
    </div>
  );
}
