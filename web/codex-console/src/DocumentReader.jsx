import React, { useEffect, useRef, useState } from "react";
import { ChevronLeft, ChevronRight, Columns2, Maximize, Presentation, Search, X, ZoomIn, ZoomOut } from "lucide-react";
import Annotation from "./Annotation.jsx";
import * as pdf from "pdfjs-dist";
import worker from "pdfjs-dist/build/pdf.worker.min.mjs?url";

pdf.GlobalWorkerOptions.workerSrc = worker;
const assets = "/assets/pdf-" + pdf.version + "/";
const pageName = (slide, n) => (slide ? "슬라이드 " + n : n + "쪽");

function Page({ doc, number, small = false, onError }) {
  const canvas = useRef(null);
  const [ready, setReady] = useState(false);
  useEffect(() => {
    let stopped = false,
      drawing;
    setReady(false);
    (async () => {
      const page = await doc.getPage(number);
      if (stopped) return;
      const size = page.getViewport({ scale: 1 });
      const viewport = page.getViewport({ scale: Math.min(4, (small ? 216 : 2400) / Math.max(size.width, size.height, 1)) });
      const el = canvas.current;
      el.width = Math.ceil(viewport.width);
      el.height = Math.ceil(viewport.height);
      drawing = page.render({ canvas: el, viewport });
      await drawing.promise;
      if (!stopped) setReady(true);
    })().catch(() => {
      if (!stopped && !small) onError("페이지를 표시하지 못했습니다. 원본을 다운로드하세요.");
    });
    return () => {
      stopped = true;
      drawing?.cancel();
    };
  }, [doc, number, small]);
  return (
    <canvas
      ref={canvas}
      aria-label={small ? undefined : "문서 페이지"}
      aria-hidden={small || undefined}
      aria-busy={!ready}
    />
  );
}

function SearchPages({ doc, slide, select }) {
  const [text, setText] = useState("");
  const [matches, setMatches] = useState([]);
  const [status, setStatus] = useState("");
  useEffect(() => {
    let stopped = false;
    setMatches([]);
    setStatus("");
    const query = text.trim().toLocaleLowerCase();
    if (!query) return;
    const task = setTimeout(async () => {
      try {
        const hits = [];
        const limit = Math.min(300, doc.numPages);
        setStatus("검색 중…");
        for (let n = 1; n <= limit && !stopped; n++) {
          const p = await doc.getPage(n);
          const content = await p.getTextContent();
          if (
            content.items
              .map((item) => item.str || "")
              .join(" ")
              .toLocaleLowerCase()
              .includes(query)
          )
            hits.push(n);
        }
        if (stopped) return;
        setMatches(hits);
        setStatus((doc.numPages > limit ? "처음 300쪽에서 " : "") + hits.length + "개 찾음");
      } catch {
        if (!stopped) setStatus("문서의 텍스트를 검색할 수 없습니다.");
      }
    }, 300);
    return () => {
      stopped = true;
      clearTimeout(task);
    };
  }, [text, doc]);
  return (
    <div className="pdf-search artifact-tools">
      <input
        type="search"
        autoFocus
        aria-label="문서에서 검색"
        placeholder="문서에서 검색"
        value={text}
        onChange={(e) => setText(e.target.value)}
      />
      <span role="status">{status}</span>
      {matches.map((n) => (
        <button key={n} onClick={() => select(n)}>
          {pageName(slide, n)}
        </button>
      ))}
    </div>
  );
}

export default function DocumentReader({ blob, slide, notes, number, onPage, mark, onSelection, onError }) {
  const [doc, setDoc] = useState(null);
  const [zoom, setZoom] = useState(100);
  const [thumbs, setThumbs] = useState(slide);
  const [present, setPresent] = useState(false);
  const [search, setSearch] = useState(false);
  const [notesOpen, setNotesOpen] = useState(false);
  const [input, setInput] = useState(null);
  const reader = useRef(null),
    show = useRef(null);
  useEffect(() => {
    let stopped = false,
      task;
    (async () => {
      const data = await blob.arrayBuffer();
      if (stopped) return;
      task = pdf.getDocument({
        data,
        isEvalSupported: false,
        useSystemFonts: true,
        cMapUrl: assets + "cmaps/",
        cMapPacked: true,
        standardFontDataUrl: assets + "standard_fonts/",
        wasmUrl: assets + "wasm/",
      });
      const loaded = await task.promise;
      if (!stopped) setDoc(loaded);
    })().catch(() => {
      if (!stopped) onError("문서를 열 수 없습니다. 암호와 원본 파일을 확인하세요.");
    });
    return () => {
      stopped = true;
      task?.destroy();
    };
  }, [blob]);
  const count = doc?.numPages || 0;
  const select = (n) => {
    setInput(null);
    if (n >= 1 && n <= count && Number.isInteger(n)) onPage(n);
  };
  useEffect(() => {
    if (!present) return;
    const root = reader.current;
    root.focus();
    // Confine keyboard focus to the presentation while the chat is covered.
    const previous = [];
    for (let el = root; el && el !== document.body; el = el.parentElement) {
      for (const sibling of el.parentElement.children) {
        if (sibling !== el && !sibling.inert) {
          sibling.inert = true;
          previous.push(sibling);
        }
      }
    }
    return () => {
      for (const element of previous) element.inert = false;
      show.current?.focus();
    };
  }, [present]);
  const handleKey = (e) => {
    if (e.key === "Escape" && present) {
      e.preventDefault();
      setPresent(false);
      return;
    }
    if (e.target.closest("input,select,textarea") || e.altKey || e.ctrlKey || e.metaKey) return;
    const n = {
      ArrowLeft: number - 1,
      PageUp: number - 1,
      ArrowRight: number + 1,
      PageDown: number + 1,
      Home: 1,
      End: count,
    }[e.key];
    if (n !== undefined) {
      e.preventDefault();
      select(n);
    }
  };
  if (!doc) return <p role="status">문서 불러오는 중…</p>;
  const first = Math.max(1, Math.min(number - 3, count - 6));
  const title = pageName(slide, number);
  return (
    <section
      ref={reader}
      tabIndex={0}
      className={"document-reader" + (present ? " presenting" : "")}
      role={present ? "dialog" : "region"}
      aria-modal={present || undefined}
      aria-label={slide ? "발표 자료" : "문서 미리보기"}
      onKeyDown={handleKey}
    >
      <div className="artifact-tools document-controls">
        {!present && (
          <button aria-label="미리보기 목록" title="미리보기 목록" aria-pressed={thumbs} onClick={() => setThumbs(!thumbs)}>
            <Columns2 size={15} />
          </button>
        )}
        <button aria-label="이전" title="이전" disabled={number <= 1} onClick={() => select(number - 1)}>
          <ChevronLeft size={16} />
        </button>
        <input
          aria-label={slide ? "슬라이드 번호" : "페이지 번호"}
          value={input ?? String(number)}
          inputMode="numeric"
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.currentTarget.blur();
              reader.current.focus();
            }
          }}
          onBlur={() => {
            if (input !== null) select(Number(input));
          }}
        />
        <span aria-live="polite">
          / {count}
          {slide ? "장" : "쪽"}
        </span>
        <button aria-label="다음" title="다음" disabled={number >= count} onClick={() => select(number + 1)}>
          <ChevronRight size={16} />
        </button>
        {!present && (
          <>
            <button
              aria-label="문서에서 찾기"
              aria-pressed={search}
              title="문서에서 찾기"
              onClick={() => setSearch(!search)}
            >
              <Search size={15} />
            </button>
            <button aria-label="축소" disabled={zoom <= 50} onClick={() => setZoom(zoom - 25)}>
              <ZoomOut size={15} />
            </button>
            <button title="너비 맞춤" onClick={() => setZoom(100)}>
              {zoom}%
            </button>
            <button aria-label="확대" disabled={zoom >= 300} onClick={() => setZoom(zoom + 25)}>
              <ZoomIn size={15} />
            </button>
          </>
        )}
        <button className="present-toggle" ref={show} onClick={() => setPresent(!present)}>
          {present ? <X size={15} /> : slide ? <Presentation size={15} /> : <Maximize size={15} />}
          {present ? "전체 보기 종료" : slide ? "발표 모드" : "전체 보기"}
        </button>
      </div>
      {!present && search && <SearchPages doc={doc} slide={slide} select={select} />}
      {!present && thumbs && (
        <div className="page-strip" role="group" aria-label="페이지 목록">
          {Array.from({ length: Math.min(7, count) }, (_, i) => first + i).map((n) => (
            <button
              key={n}
              aria-label={pageName(slide, n)}
              aria-current={number === n ? "page" : undefined}
              onClick={() => select(n)}
            >
              <Page doc={doc} number={n} small />
              <span>{n}</span>
            </button>
          ))}
        </div>
      )}
      <div className="document-scroll">
        <div className="document-paper" style={present ? undefined : { width: zoom + "%" }}>
          <Page doc={doc} number={number} onError={onError} />
          {mark && !present && <Annotation key={number} prefix={title + " · "} onPick={onSelection} />}
        </div>
      </div>
      {!present && slide && notes?.length === count && notes[number - 1] && (
        <details className="slide-notes" open={notesOpen} onToggle={(e) => setNotesOpen(e.currentTarget.open)}>
          <summary>발표자 노트</summary>
          <p>{notes[number - 1]}</p>
        </details>
      )}
    </section>
  );
}
