import React, { useEffect, useRef, useState } from "react";
import { ArrowLeft, Download, File, Folder, Maximize2, Minimize2, RefreshCw, X } from "lucide-react";
import { EditorView, basicSetup } from "codemirror";
import { EditorState } from "@codemirror/state";
import { javascript } from "@codemirror/lang-javascript";
import { html } from "@codemirror/lang-html";
import { css } from "@codemirror/lang-css";
import { json } from "@codemirror/lang-json";
import { rust } from "@codemirror/lang-rust";
import { python } from "@codemirror/lang-python";
import { markdown } from "@codemirror/lang-markdown";
import { Markdown } from "./Markdown.jsx";
import { langOf } from "./format.js";
import { downloadUrl, prepareHtml, readFile, displayImage } from "./filePreview.js";
import { api } from "./api.js";

function Code({ value, path, editable, onChange, onSelection, line }) {
  const container = useRef(null);
  const callbacks = useRef({});
  callbacks.current = { onChange, onSelection };
  useEffect(() => {
    const language = {
      javascript: () => javascript({ jsx: true }),
      typescript: () => javascript({ jsx: true, typescript: true }),
      xml: html,
      css,
      json,
      rust,
      python,
      markdown,
    }[langOf(path)];
    const view = new EditorView({
      parent: container.current,
      doc: value,
      extensions: [
        basicSetup,
        ...(language ? [language()] : []),
        EditorState.readOnly.of(!editable),
        EditorView.contentAttributes.of({ "aria-label": "파일 소스", spellcheck: "false" }),
        EditorView.updateListener.of((u) => {
          if (u.docChanged) callbacks.current.onChange(u.state.doc.toString());
          if (u.selectionSet) {
            const r = u.state.selection.main;
            const first = u.state.doc.lineAt(r.from).number,
              last = u.state.doc.lineAt(r.to).number;
            callbacks.current.onSelection(
              first + (first === last ? "행" : "–" + last + "행") + (r.empty ? "" : " · " + u.state.sliceDoc(r.from, r.to).slice(0, 300)),
            );
          }
        }),
      ],
    });
    if (line && line <= view.state.doc.lines)
      view.dispatch({ selection: { anchor: view.state.doc.line(line).from }, scrollIntoView: true });
    return () => view.destroy();
  }, [path, editable, line]);
  return <div className="artifact-code" ref={container} />;
}

function Pdf({ blob, page, setPage, onError }) {
  const canvas = useRef(null);
  const [doc, setDoc] = useState(null);
  useEffect(() => {
    let stopped = false,
      task;
    (async () => {
      const pdf = await import("pdfjs-dist");
      const { default: worker } = await import("pdfjs-dist/build/pdf.worker.min.mjs?url");
      if (stopped) return;
      pdf.GlobalWorkerOptions.workerSrc = worker;
      const bytes = await blob.arrayBuffer();
      if (stopped) return;
      const assets = "/assets/pdf-" + pdf.version + "/";
      task = pdf.getDocument({
        data: bytes,
        isEvalSupported: false,
        useSystemFonts: true,
        cMapUrl: assets + "cmaps/",
        cMapPacked: true,
        standardFontDataUrl: assets + "standard_fonts/",
        wasmUrl: assets + "wasm/",
      });
      const loaded = await task.promise;
      if (!stopped) setDoc(loaded);
    })().catch((e) => {
      if (!stopped) onError(e.message);
    });
    return () => {
      stopped = true;
      task?.destroy();
    };
  }, [blob]);
  useEffect(() => {
    if (!doc) return;
    let stopped = false,
      drawing;
    (async () => {
      const p = await doc.getPage(page);
      if (stopped) return;
      const vp = p.getViewport({ scale: Math.min(1.6, 1600 / Math.max(p.view[2] - p.view[0], p.view[3] - p.view[1], 1)) });
      const el = canvas.current;
      el.width = Math.ceil(vp.width);
      el.height = Math.ceil(vp.height);
      drawing = p.render({ canvas: el, viewport: vp });
      await drawing.promise;
    })().catch((e) => {
      if (!stopped) onError(e.message);
    });
    return () => {
      stopped = true;
      drawing?.cancel();
    };
  }, [doc, page]);
  return (
    <>
      <div className="artifact-tools">
        <button disabled={page <= 1} onClick={() => setPage(page - 1)}>
          이전
        </button>
        <span>
          {page} / {doc?.numPages ?? "…"}쪽
        </span>
        <button disabled={!doc || page >= doc.numPages} onClick={() => setPage(page + 1)}>
          다음
        </button>
      </div>
      <canvas ref={canvas} aria-label="문서 페이지" />
    </>
  );
}

function Browser({ source, base, room, captured, pickPort, onError }) {
  const frame = useRef(null);
  const [prepared, setPrepared] = useState(null);
  useEffect(() => {
    const ctrl = new AbortController();
    setPrepared(null);
    prepareHtml(source, base, async (path) => {
      const meta = await api("fileInfo", { room, path: captured?.[path] || path }, ctrl.signal);
      return readFile(room, meta, ctrl.signal, 16 * 1024 * 1024);
    })
      .then((doc) => {
        if (!ctrl.signal.aborted) setPrepared(doc);
      })
      .catch((e) => {
        if (!ctrl.signal.aborted) onError(e.message);
      });
    return () => {
      ctrl.abort();
      pickPort.current?.close();
      pickPort.current = null;
    };
  }, [source, base, room, captured]);
  return prepared !== null ? (
    <iframe
      title="HTML 캔버스"
      ref={frame}
      sandbox="allow-scripts"
      referrerPolicy="no-referrer"
      src="/artifact-preview.html"
      onLoad={() => {
        // Deliver once to the trusted bootstrap, never after navigation by preview content.
        if (frame.current && !frame.current.dataset.delivered) {
          frame.current.dataset.delivered = "true";
          const channel = new MessageChannel();
          pickPort.current?.close();
          pickPort.current = channel.port1;
          frame.current.contentWindow.postMessage({ html: prepared }, "*", [channel.port2]);
        }
      }}
    />
  ) : (
    <p>페이지 준비 중…</p>
  );
}

const limit = 32 * 1024 * 1024;
function workspacePath(appId, path) {
  if (path.startsWith("artifact:/")) return appId + " · 대화 첨부/" + path.split("/").pop();
  for (const [root, label] of [["/work/app", appId], ["/mnt/data", appId + " · 생성 파일"]]) {
    if (path === root || path.startsWith(root + "/")) return label + (path.slice(root.length) || "/");
  }
  return path;
}

export default function ArtifactViewer({ onReferences, room, appId, viewer, target, onTarget, close, thread, writable, annotate }) {
  const [folder, setFolder] = useState("/work/app");
  const [entries, setEntries] = useState([]),
    [more, setMore] = useState(false);
  const [refresh, setRefresh] = useState(0),
    [error, setError] = useState("");
  const [copyName, setCopyName] = useState(null);
  const [file, setFile] = useState(null),
    [busy, setBusy] = useState(false);
  const [mode, setMode] = useState("preview"),
    [draft, setDraft] = useState(""),
    [original, setOriginal] = useState("");
  const [selection, setSelection] = useState(""),
    [mark, setMark] = useState(false),
    [comment, setComment] = useState("");
  const [page, setPage] = useState(1),
    [wide, setWide] = useState(false);
  const ctrl = useRef(null);
  const pickPort = useRef(null);
  const draftId = target?.path ? ["miy-file-draft", viewer, room, target.path].join("/") : "";
  const edit = (value) => {
    setDraft(value);
    if (draftId)
      try {
        if (value === original) sessionStorage.removeItem(draftId);
        else sessionStorage.setItem(draftId, JSON.stringify({ version: file.version, text: value }));
      } catch {
        /* Storage is optional; the editor retains the working copy. */
      }
  };
  const changed = draft !== original;
  const actions = useRef({});
  actions.current = { changed, onTarget, close };
  const safe = (fn) => {
    if (!changed || window.confirm("저장하지 않은 편집 내용을 닫을까요?")) fn();
  };
  useEffect(() => {
    const warn = (e) => {
      if (actions.current.changed) {
        e.preventDefault();
        e.returnValue = "";
      }
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, []);
  useEffect(() => {
    const ac = new AbortController();
    ctrl.current = ac;
    setFile(null);
    setCopyName(null);
    setError("");
    setMark(false);
    setSelection("");
    setComment("");
    setPage(1);
    setDraft("");
    setOriginal("");
    setEntries([]);
    setMore(false);
    setBusy(true);
    let url;
    (async () => {
      if (!target) {
        const v = await api("fileList", { room, path: folder }, ac.signal);
        if (!ac.signal.aborted) {
          setEntries(v.entries);
          setMore(v.more);
        }
        return;
      }
      const path = target.resource ? (await api("resourceFile", { room, ...target.resource }, ac.signal)).path : target.path;
      const meta =
        target.inline !== undefined
          ? {
              name: "미리보기.html",
              path: "/work/app/index.html",
              kind: "html",
              size: new Blob([target.inline]).size,
              editable: false,
              mime: "text/html",
            }
          : await api("fileInfo", { room, path }, ac.signal);
      if (!ac.signal.aborted) setFile({ ...meta, blob: null, url: null });
      let blob = null,
        text = null,
        note = "";
      if (meta.kind === "office") {
        const pdf = await api("documentPreview", { room, path: meta.path, version: meta.version }, ac.signal);
        const converted = await api("fileInfo", { room, path: pdf.path }, ac.signal);
        blob = await readFile(room, converted, ac.signal);
      } else if (meta.kind !== "binary" && meta.size <= limit) {
        blob =
          target.inline !== undefined ? new Blob([target.inline], { type: "text/html" }) : await readFile(room, meta, ac.signal, limit);
      } else note = meta.kind === "binary" ? "이 형식은 원본으로 열 수 있습니다." : "큰 파일은 원본을 다운로드해 열 수 있습니다.";
      if (blob && (["html", "markdown", "text"].includes(meta.kind) || meta.editable)) text = await blob.text();
      if (ac.signal.aborted) return;
      if (blob && (meta.kind === "image" || ["audio", "video"].includes(meta.kind) || target.inline !== undefined)) {
        const safeBlob =
          meta.kind === "image" ? await displayImage(blob) : target.inline !== undefined ? new Blob([blob], { type: "text/plain" }) : blob;
        if (ac.signal.aborted) return;
        url = URL.createObjectURL(safeBlob);
      }
      let restored = null;
      if (meta.editable && draftId)
        try {
          restored = JSON.parse(sessionStorage.getItem(draftId));
        } catch {
          /* No draft. */
        }
      if (restored && restored.version !== meta.version)
        setError("작성 중에 원본이 변경되었습니다. 편집 초안을 복사한 뒤 현재 버전을 확인하세요.");
      setDraft(restored?.text ?? text ?? "");
      setOriginal(text ?? "");
      setFile({ ...meta, blob, url, note, staleDraft: !!restored && restored.version !== meta.version });
      setMode(restored || meta.kind === "text" ? "source" : "preview");
      if (target.line) setSelection(target.line + "행");
    })()
      .catch((e) => {
        if (!ac.signal.aborted) setError(e.message);
      })
      .finally(() => {
        if (!ac.signal.aborted) setBusy(false);
      });
    return () => {
      ac.abort();
      if (url) URL.revokeObjectURL(url);
    };
  }, [room, target, folder, refresh]);
  const navigate = (entry) =>
    safe(() => {
      if (entry.directory) {
        setFolder(entry.path);
        onTarget(null);
      } else onTarget({ path: entry.path });
    });
  const save = async () => {
    const ac = ctrl.current;
    setBusy(true);
    setError("");
    try {
      const m = await api("fileSave", { room, path: file.path, expectedThread: thread, version: file.version, text: draft }, ac.signal);
      if (!ac.signal.aborted) {
        setFile((f) => ({ ...f, ...m }));
        setOriginal(draft);
        try {
          sessionStorage.removeItem(draftId);
        } catch {}
      }
    } catch (e) {
      if (!ac.signal.aborted) setError(e.message);
    } finally {
      if (!ac.signal.aborted) setBusy(false);
    }
  };
  const saveCopy = async (e) => {
    e.preventDefault();
    const ac = ctrl.current;
    setBusy(true);
    setError("");
    try {
      const saved = await api("fileSave", { room, createCopy: true, name: copyName, text: draft, expectedThread: thread }, ac.signal);
      if (!ac.signal.aborted) onTarget({ path: saved.path });
    } catch (e) {
      if (!ac.signal.aborted) setError(e.message);
    } finally {
      if (!ac.signal.aborted) setBusy(false);
    }
  };
  const loadMore = async () => {
    const ac = ctrl.current;
    setBusy(true);
    try {
      const x = await api("fileList", { room, path: folder, after: entries.at(-1)?.name }, ac.signal);
      if (!ac.signal.aborted) {
        setEntries((prev) => [...prev, ...x.entries]);
        setMore(x.more);
      }
    } catch (e) {
      if (!ac.signal.aborted) setError(e.message);
    } finally {
      if (!ac.signal.aborted) setBusy(false);
    }
  };
  const name = file?.name || target?.path?.split("/").pop() || "파일";
  const position = selection || (file?.kind === "office" || file?.kind === "pdf" ? page + "쪽" : "파일 전체");
  const canSource = file?.blob && (["html", "markdown", "text"].includes(file.kind) || file.editable);
  return (
    <aside className={"drawer artifact-drawer" + (wide ? " expanded" : "")} aria-label="파일 작업공간">
      <header className="drawer-head">
        {target && (
          <button className="icon-btn" aria-label="파일 목록" onClick={() => safe(() => onTarget(null))}>
            <ArrowLeft size={16} />
          </button>
        )}
        <h2>{name}</h2>
        <span className="spacer" />
        <button className="icon-btn" aria-label="새로고침" onClick={() => safe(() => setRefresh((i) => i + 1))}>
          <RefreshCw size={15} />
        </button>
        <button className="icon-btn" aria-label={wide ? "분할 보기" : "넓게 보기"} onClick={() => setWide(!wide)}>
          {wide ? <Minimize2 size={16} /> : <Maximize2 size={16} />}
        </button>
        <button className="icon-btn" aria-label="닫기" onClick={() => safe(close)}>
          <X size={16} />
        </button>
      </header>
      <div className="drawer-body artifact-body">
        {error && (
          <p role="alert" className="callout bad">
            {error}
          </p>
        )}
        {!target && (
          <>
            <div className="artifact-tools">
              <button onClick={onReferences}>참조 파일</button>
              {[
                ["/work/app", "프로젝트"],
                ["/mnt/data", "생성 파일"],
              ].map(([path, label]) => (
                <button key={path} onClick={() => setFolder(path)} aria-pressed={folder.startsWith(path)}>
                  {label}
                </button>
              ))}
            </div>
            <p className="mono" title={folder}>{workspacePath(appId, folder)}</p>
            {!["/work/app", "/mnt/data"].includes(folder) && (
              <button className="btn" onClick={() => setFolder(folder.slice(0, folder.lastIndexOf("/")))}>
                상위 폴더
              </button>
            )}
            <ul className="artifact-list">
              {entries.map((e) => (
                <li key={e.path}>
                  <button onClick={() => navigate(e)}>
                    {e.directory ? <Folder size={15} /> : <File size={15} />} {e.name}
                  </button>
                </li>
              ))}
            </ul>
            {more && (
              <button className="btn" onClick={loadMore} disabled={busy}>
                더 보기
              </button>
            )}
            {!entries.length && !busy && !error && <p>이 폴더는 비어 있습니다.</p>}
          </>
        )}
        {busy && <p role="status">파일 처리 중…</p>}
        {target && file && (
          <>
            {target.inline === undefined && <p className="mono" title={file.path}>{workspacePath(appId, file.path)}</p>}
            <div className="artifact-tools">
              {canSource && file.kind !== "text" && (
                <button onClick={() => setMode(mode === "source" ? "preview" : "source")}>
                  {mode === "source" ? "미리보기" : "소스 보기"}
                </button>
              )}
              {file.staleDraft && (
                <button
                  onClick={() => {
                    if (window.confirm("초안을 버리고 최신 파일을 여시겠습니까?")) {
                      sessionStorage.removeItem(draftId);
                      setRefresh((i) => i + 1);
                    }
                  }}
                >
                  최신 파일 열기
                </button>
              )}
              {canSource && writable && !file.editable && mode === "source" && (
                <button onClick={() => setCopyName(file.name)}>사본으로 저장</button>
              )}
              {file.editable && writable && mode === "source" && (
                <button disabled={!changed || busy || file.staleDraft} onClick={save}>
                  저장
                </button>
              )}
              <a href={target.inline !== undefined ? file.url : downloadUrl(room, file.path, file.version)} download={file.name}>
                <Download size={14} /> 원본 다운로드
              </a>
              {writable && (
                <button aria-pressed={mark} onClick={() => setMark(!mark)}>
                  주석
                </button>
              )}
            </div>
            {copyName !== null && (
              <form className="artifact-tools" onSubmit={saveCopy}>
                <label>
                  생성 파일 이름 <input required value={copyName} onChange={(e) => setCopyName(e.target.value)} />
                </label>
                <button disabled={busy}>사본 저장</button>
              </form>
            )}
            {file.note && <p>{file.note}</p>}
            <div className="artifact-stage">
              {mode === "source" && canSource ? (
                <Code
                  key={file.path + refresh}
                  value={draft}
                  path={file.path}
                  editable={writable && file.size <= 1024 * 1024 && !busy}
                  onChange={edit}
                  onSelection={setSelection}
                  line={target.line}
                />
              ) : file.kind === "html" && file.blob ? (
                <Browser
                  source={draft}
                  base={target.source || file.path}
                  room={room}
                  captured={target.captured}
                  pickPort={pickPort}
                  onError={setError}
                />
              ) : file.kind === "markdown" && file.blob ? (
                <Markdown text={draft} roomId={room} basePath={target.source || file.path} />
              ) : ["pdf", "office"].includes(file.kind) && file.blob ? (
                <Pdf
                  blob={file.blob}
                  page={page}
                  setPage={(p) => {
                    setPage(p);
                    setSelection("");
                  }}
                  onError={setError}
                />
              ) : file.kind === "image" && file.blob ? (
                <img alt={file.name} src={file.url} />
              ) : file.kind === "video" && file.blob ? (
                <video controls src={file.url} />
              ) : file.kind === "audio" && file.blob ? (
                <audio controls src={file.url} />
              ) : null}
              {mark && mode !== "source" && (
                <button
                  className="annotation-overlay"
                  aria-label="주석 위치 선택"
                  onClick={(e) => {
                    const r = e.currentTarget.getBoundingClientRect();
                    const x = (e.clientX - r.left) / r.width,
                      y = (e.clientY - r.top) / r.height;
                    const where =
                      (["office", "pdf"].includes(file.kind) ? page + "쪽 · " : "") +
                      "가로 " +
                      Math.round(x * 100) +
                      "%, 세로 " +
                      Math.round(y * 100) +
                      "%";
                    setSelection(where);
                    if (file.kind === "html" && pickPort.current) {
                      pickPort.current.onmessage = (reply) => {
                        if (typeof reply.data?.label === "string") setSelection(where + " · " + reply.data.label.slice(0, 240));
                      };
                      pickPort.current.postMessage({ x, y });
                    }
                  }}
                />
              )}
            </div>
            {mark && (
              <form
                className="artifact-comment"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!comment.trim()) return;
                  annotate((target.source || file.path) + " (" + position + ")\n" + comment.trim());
                  setMark(false);
                  setComment("");
                }}
              >
                <label>
                  주석 · {position}
                  <textarea
                    required
                    value={comment}
                    onChange={(e) => setComment(e.target.value)}
                    placeholder="이 위치에서 바꿀 내용을 적으세요."
                  />
                </label>
                <button className="btn">대화 입력에 추가</button>
              </form>
            )}
          </>
        )}
      </div>
    </aside>
  );
}
