import React, { lazy, Suspense, useEffect, useMemo, useState } from "react";
import { Copy, ZoomIn, ZoomOut } from "lucide-react";
import { api } from "./api.js";
import { Markdown } from "./Markdown.jsx";
import { displayImage, prepareHtml, readFile } from "./filePreview.js";
import { convertedOffice } from "./loadPreview.js";
import SandboxFrame from "./SandboxFrame.jsx";
import Annotation from "./Annotation.jsx";

const DocumentReader = lazy(() => import("./DocumentReader.jsx"));
const DataTable = lazy(() => import("./DataTable.jsx"));

function Browser({ source, base, room, captured, pickPort }) {
  const [prepared, setPrepared] = useState(null);
  const [error, setError] = useState("");
  useEffect(() => {
    const ctrl = new AbortController();
    const signal = ctrl.signal;
    setPrepared(null);
    setError("");
    const build = prepareHtml(source, base, async (path) => {
      const meta = await api("fileInfo", { room, path: captured?.[path] || path }, signal);
      return readFile(room, meta, signal, 16 * 1024 * 1024);
    });
    build
      .then((doc) => {
        if (!signal.aborted) setPrepared(doc);
      })
      .catch((e) => {
        if (!signal.aborted) setError(e.message);
      });
    return () => {
      ctrl.abort();
      pickPort.current?.close();
      pickPort.current = null;
    };
  }, [source, base, room, captured]);
  if (error)
    return (
      <p role="alert" className="callout bad">
        미리보기를 준비하지 못했습니다. {error}
      </p>
    );
  return prepared !== null ? (
    <SandboxFrame key={prepared} title="HTML 캔버스" html={prepared} port={pickPort} />
  ) : (
    <p role="status">페이지 준비 중…</p>
  );
}

function ImageView({ file, source, mark, onSelection }) {
  const [zoom, setZoom] = useState(100),
    [url, setUrl] = useState(file.kind === "vector" ? null : file.url);
  const [status, setStatus] = useState("");
  useEffect(() => {
    if (file.kind !== "vector") return;
    let stopped = false,
      object;
    setUrl("");
    setStatus("");
    displayImage(new Blob([source], { type: "image/svg+xml" }))
      .then((blob) => {
        if (stopped) return;
        object = URL.createObjectURL(blob);
        setUrl(object);
      })
      .catch(() => {
        if (!stopped) setStatus("SVG를 읽지 못했습니다. 소스 보기에서 형식을 확인하세요.");
      });
    return () => {
      stopped = true;
      if (object) URL.revokeObjectURL(object);
    };
  }, [file, source]);
  const copy = async () => {
    try {
      const image = new Image();
      image.src = url;
      await image.decode();
      const scale = Math.min(1, 4096 / Math.max(image.naturalWidth, image.naturalHeight, 1));
      const surface = document.createElement("canvas");
      surface.width = Math.max(1, Math.round(image.naturalWidth * scale));
      surface.height = Math.max(1, Math.round(image.naturalHeight * scale));
      surface.getContext("2d").drawImage(image, 0, 0, surface.width, surface.height);
      const png = await new Promise((resolve) => surface.toBlob(resolve, "image/png"));
      await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
      setStatus("표시 이미지를 복사했습니다.");
    } catch {
      setStatus("이미지 복사 권한을 확인하거나 원본을 다운로드하세요.");
    }
  };
  return (
    <div className="image-view">
      <div className="review-bar">
        <button aria-label="축소" disabled={zoom <= 25} onClick={() => setZoom(zoom - 25)}>
          <ZoomOut size={15} />
        </button>
        <button title="너비 맞춤" onClick={() => setZoom(100)}>
          {zoom}%
        </button>
        <button aria-label="확대" disabled={zoom >= 400} onClick={() => setZoom(zoom + 25)}>
          <ZoomIn size={15} />
        </button>
        {navigator.clipboard?.write && window.ClipboardItem && (
          <button disabled={!url} onClick={copy}>
            <Copy size={14} />
            이미지 복사
          </button>
        )}
        {status && <span role="status">{status}</span>}
      </div>
      {url && (
        <div className="image-scroll">
          <div style={{ width: zoom + "%" }}>
            <img src={url} alt={file.name} />
            {mark && <Annotation onPick={onSelection} />}
          </div>
        </div>
      )}
    </div>
  );
}

function Office({ room, file, ...props }) {
  const [blob, setBlob] = useState(file.sheets ? null : file.blob);
  useEffect(() => {
    if (!file.sheets) return;
    const ctrl = new AbortController();
    convertedOffice(room, file, ctrl.signal)
      .then((b) => {
        if (!ctrl.signal.aborted) setBlob(b);
      })
      .catch((e) => {
        if (!ctrl.signal.aborted) props.onError(e.message);
      });
    return () => ctrl.abort();
  }, [room, file]);
  if (!blob) return <p role="status">인쇄 문서를 준비하는 중…</p>;
  return <DocumentReader blob={blob} slide={file.slide} notes={file.notes} {...props} />;
}

// A malformed attachment should never take the conversation down with it.
class SafePreview extends React.Component {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    return this.state.failed ? (
      <p className="callout bad" role="alert">
        파일을 표시할 수 없습니다. 원본을 다운로드하거나 새로고침해 주세요.
      </p>
    ) : (
      this.props.children
    );
  }
}

export default function ReviewStage({ file, target, room, draft, mark, onSelection, print, ...props }) {
  const [source, setSource] = useState(draft);
  useEffect(() => {
    const timer = setTimeout(() => setSource(draft), 400);
    return () => clearTimeout(timer);
  }, [draft]);
  const files = useMemo(
    () => Object.entries(target.captured || {}).map(([source, path]) => ({ source, path })),
    [target.captured],
  );
  const base = target.source || file.path;
  const isWeb = file.kind === "html";
  const quote = () => {
    const selection = window.getSelection();
    if (selection?.isCollapsed === false) onSelection("본문 · " + selection.toString().trim().slice(0, 320));
  };
  return (
    <div className="artifact-preview">
      <SafePreview>
        <Suspense fallback={<p role="status">미리보기 준비 중…</p>}>
          {isWeb ? (
            <div className="canvas-browser">
              <Browser source={source} base={base} room={room} captured={target.captured} pickPort={props.pickPort} />
              {mark && <Annotation onPick={onSelection} port={props.pickPort} />}
            </div>
          ) : file.kind === "markdown" ? (
            <div className="canvas-writing" onMouseUp={quote} onKeyUp={quote}>
              <Markdown text={source} roomId={room} basePath={base} files={files} />
            </div>
          ) : file.kind === "table" || (file.sheets && !print) ? (
            <DataTable name={file.name} text={source} sheets={file.sheets} onSelection={onSelection} />
          ) : ["pdf", "office"].includes(file.kind) ? (
            <Office room={room} file={file} mark={mark} onSelection={onSelection} {...props} />
          ) : ["image", "vector"].includes(file.kind) ? (
            <ImageView file={file} source={source} mark={mark} onSelection={onSelection} />
          ) : file.kind === "video" ? (
            <video controls src={file.url} />
          ) : file.kind === "audio" ? (
            <audio controls src={file.url} />
          ) : null}
        </Suspense>
      </SafePreview>
    </div>
  );
}
