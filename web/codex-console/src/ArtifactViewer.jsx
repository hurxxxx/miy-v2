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
import EditorActions from "./EditorActions.jsx";
import ReviewStage from "./ReviewStage.jsx";
import { Code2, Columns2, Copy, Eye, MessageSquarePlus, Paperclip, Printer, Table2 } from "lucide-react";
import { annotationTarget, loadPreview } from "./loadPreview.js";
import { fileType, sourcePath } from "./outputs.js";
import { langOf } from "./format.js";
import { downloadUrl } from "./filePreview.js";
import { api } from "./api.js";

function Code({ value, path, editable, writing, onChange, onSelection, onRequest, line }) {
  const viewRef = useRef(null);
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
              first +
                (first === last ? "행" : "–" + last + "행") +
                (r.empty ? "" : " · " + u.state.sliceDoc(r.from, r.to).slice(0, 300)),
            );
          }
        }),
      ],
    });
    viewRef.current = view;
    if (line && line <= view.state.doc.lines)
      view.dispatch({ selection: { anchor: view.state.doc.line(line).from }, scrollIntoView: true });
    return () => {
      viewRef.current = null;
      view.destroy();
    };
  }, [path, editable, line]);
  return (
    <>
      {editable && <EditorActions viewRef={viewRef} writing={writing} onRequest={onRequest} />}
      <div className="artifact-code" ref={container} />
    </>
  );
}

function workspacePath(appId, path) {
  if (path.startsWith("artifact:/")) return appId + " · 대화 첨부/" + path.split("/").pop();
  for (const [root, label] of [
    ["/work/app", appId],
    ["/mnt/data", appId + " · 생성 파일"],
  ]) {
    if (path === root || path.startsWith(root + "/")) return label + (path.slice(root.length) || "/");
  }
  return path;
}

export default function ArtifactViewer({
  onReferences,
  room,
  appId,
  viewer,
  target,
  onTarget,
  close,
  thread,
  writable,
  annotate,
  attaching,
  attachDraft,
  outputs = [],
  guard,
}) {
  const [folder, setFolder] = useState("/work/app");
  const [entries, setEntries] = useState([]),
    [more, setMore] = useState(false);
  const [refresh, setRefresh] = useState(0),
    [error, setError] = useState("");
  const [copyName, setCopyName] = useState(null);
  const [loaded, setFile] = useState(null),
    [busy, setBusy] = useState(false);
  const file = loaded?.target === target ? loaded : null;
  const [mode, setMode] = useState("preview"),
    [draft, setDraft] = useState(""),
    [original, setOriginal] = useState("");
  const [selection, setSelection] = useState(""),
    [mark, setMark] = useState(false),
    [comment, setComment] = useState("");
  const [page, setPage] = useState(1),
    [wide, setWide] = useState(false);
  const [print, setPrint] = useState(false);
  const [conversation, setConversation] = useState(false);
  const [query, setQuery] = useState("");
  const [copyLabel, setCopyLabel] = useState("복사");
  const ctrl = useRef(null);
  const noteField = useRef(null);
  const pickPort = useRef(null);
  const identity = target?.path || (target?.blockId ? "inline:" + target.blockId : null);
  const draftId = identity ? ["miy-file-draft", viewer, room, thread, identity].join("/") : "";
  const edit = (value) => {
    setDraft(value);
    setCopyLabel("복사");
    if (draftId)
      try {
        if (value === original) sessionStorage.removeItem(draftId);
        else sessionStorage.setItem(draftId, JSON.stringify({ version: file.draftVersion, text: value }));
      } catch {
        /* Storage is optional; the editor retains the working copy. */
      }
  };
  const changed = draft !== original;
  const confirmClose = () => {
    if (!changed) return true;
    let saved = false;
    try {
      saved = !!draftId && JSON.parse(sessionStorage.getItem(draftId))?.text === draft;
    } catch {}
    return window.confirm(saved ? "이 탭에 초안이 남습니다. 편집창을 닫을까요?" : "저장하지 않은 편집 내용을 닫을까요?");
  };
  useEffect(() => {
    guard.current = confirmClose;
    return () => {
      guard.current = null;
    };
  }, [changed, guard, draftId, draft]);
  const actions = useRef({});
  actions.current = { changed, onTarget, close };
  const safe = (fn) => {
    if (confirmClose()) fn();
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
    setPrint(false);
    setCopyLabel("복사");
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
      if (!target && conversation) return;
      if (!target) {
        const v = await api("fileList", { room, path: folder }, ac.signal);
        if (!ac.signal.aborted) {
          setEntries(v.entries);
          setMore(v.more);
        }
        return;
      }
      const meta = await loadPreview(room, target, ac.signal, (detail) => {
        if (!ac.signal.aborted) setFile({ ...detail, target });
      });
      if (ac.signal.aborted) return;
      const text = meta.text;
      if (meta.media) url = URL.createObjectURL(meta.media);
      let restored = null;
      if (meta.source && draftId && writable)
        try {
          const saved = JSON.parse(sessionStorage.getItem(draftId));
          if (typeof saved?.text === "string") restored = saved;
        } catch {
          /* No draft. */
        }
      if (restored && restored.version !== meta.version)
        setError("작성 중에 원본이 변경되었습니다. 편집 초안을 복사한 뒤 현재 버전을 확인하세요.");
      setDraft(restored?.text ?? text ?? "");
      setOriginal(text ?? "");
      setFile({
        ...meta,
        target,
        url,
        draftVersion: restored ? restored.version : meta.version,
        staleDraft: !!restored && restored.version !== meta.version,
      });
      let showSource = !!restored || meta.kind === "text" || meta.kind === "html" || (target.line && meta.source);
      if (meta.kind === "markdown")
        try {
          showSource ||= localStorage.getItem("miy-markdown/" + viewer) === "source";
        } catch {}
      setMode(showSource ? "source" : "preview");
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
  }, [room, target, folder, conversation, refresh]);
  const navigate = (entry) =>
    safe(() => {
      if (entry.directory) {
        setFolder(entry.path);
        setQuery("");
        onTarget(null);
      } else onTarget({ path: entry.path });
    });
  const save = async () => {
    const ac = ctrl.current;
    setBusy(true);
    setError("");
    try {
      const m = await api(
        "fileSave",
        { room, path: file.path, expectedThread: thread, version: file.version, text: draft },
        ac.signal,
      );
      if (!ac.signal.aborted) {
        setFile((f) => ({ ...f, ...m, draftVersion: m.version, kind: f.kind, source: f.source }));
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
      const saved = await api(
        "fileSave",
        { room, createCopy: true, name: copyName, text: draft, expectedThread: thread },
        ac.signal,
      );
      if (!ac.signal.aborted) {
        if (draftId)
          try {
            sessionStorage.removeItem(draftId);
          } catch {}
        onTarget({ path: saved.path });
      }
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
  const position =
    selection ||
    (file?.slide
      ? "슬라이드 " + page
      : (file?.kind === "office" && (!file.sheets || print)) || file?.kind === "pdf"
        ? page + "쪽"
        : "파일 전체");
  const canSource = file?.blob && file.source;
  const viewingSource = mode !== "preview" && canSource;
  const editable = writable && !!canSource && file.size <= 1024 * 1024;
  const switchView = (next) => {
    if (next === "split") setWide(true);
    if (file.kind === "markdown" && next !== "split") {
      try {
        localStorage.setItem("miy-markdown/" + viewer, next);
      } catch {}
    }
    setMode(next);
    setSelection("");
  };
  const openFile = (f) => safe(() => onTarget({ path: f.path, source: f.source, captured: f.captured, turn: f.turn }));
  const matches = (f) => !query.trim() || (f.name || f.path).toLocaleLowerCase().includes(query.trim().toLocaleLowerCase());
  const visible = (conversation ? outputs : entries).filter(matches);
  const versions = target?.source ? outputs.filter((f) => sourcePath(f.source) === sourcePath(target.source)) : undefined;
  const version = versions?.findIndex((f) => f.turn === target.turn && f.path === target.path);
  const downloadDraft = () => {
    const url = URL.createObjectURL(new Blob([draft], { type: "application/octet-stream" }));
    const link = document.createElement("a");
    link.href = url;
    link.download = file.name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 30000);
  };
  const revealChat = () => {
    if (mode === "split") setMode("source");
    setWide(false);
  };
  const attach = async () => {
    const control = ctrl.current;
    const snapshot = new window.File([draft], "편집본-" + file.name, { type: "text/plain" });
    if ((await attachDraft(snapshot)) && !control.signal.aborted) revealChat();
  };
  const copySource = async () => {
    try {
      await navigator.clipboard.writeText(draft);
      setCopyLabel("복사됨");
    } catch {
      setCopyLabel("직접 복사하세요");
    }
  };
  useEffect(() => {
    const key = (e) => {
      if ((e.metaKey || e.ctrlKey) && e.key === "s" && viewingSource) {
        e.preventDefault();
        if (busy || !editable) return;
        if (!file.editable) setCopyName(file.name);
        else if (changed && !file.staleDraft) save();
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  });
  return (
    <aside className={"drawer artifact-drawer" + (wide ? " expanded" : "")} aria-label="파일 작업공간">
      <header className="drawer-head">
        {target && (
          <button className="icon-btn" aria-label="파일 목록" onClick={() => safe(() => onTarget(null))}>
            <ArrowLeft size={16} />
          </button>
        )}
        <h2 title={name}>
          {name}
          {changed && (
            <span className="draft-dot" aria-label="저장되지 않음">
              {" "}
              ●
            </span>
          )}
        </h2>
        <span className="spacer" />
        <button className="icon-btn" aria-label="새로고침" onClick={() => safe(() => setRefresh((i) => i + 1))}>
          <RefreshCw size={15} />
        </button>
        <button
          className="icon-btn"
          aria-label={wide ? "분할 보기" : "넓게 보기"}
          onClick={() => {
            if (wide && mode === "split") setMode("preview");
            setWide(!wide);
          }}
        >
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
              <button
                onClick={() => {
                  setConversation(true);
                  setQuery("");
                }}
                aria-pressed={conversation}
              >
                대화 파일 {outputs.length}
              </button>
              {[
                ["/work/app", "프로젝트"],
                ["/mnt/data", "생성 파일"],
              ].map(([path, label]) => (
                <button
                  key={path}
                  onClick={() => {
                    setConversation(false);
                    setFolder(path);
                    setQuery("");
                  }}
                  aria-pressed={!conversation && folder.startsWith(path)}
                >
                  {label}
                </button>
              ))}
              <button onClick={onReferences}>참조 파일</button>
            </div>
            <div className="artifact-tools file-filter">
              <input
                type="search"
                placeholder={conversation ? "대화 파일에서 찾기" : "현재 폴더에서 찾기"}
                aria-label="파일 이름 필터"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
              <span>
                {visible.length}개{more && !conversation && " · 아래에 더 있음"}
              </span>
            </div>
            {!visible.length && query.trim() && !busy && <p role="status">일치하는 파일이 없습니다.</p>}
            {conversation ? (
              <ul className="artifact-list output-list">
                {!outputs.length && !query.trim() && <li>이 대화에 연결된 파일이 없습니다.</li>}
                {visible.map((f) => (
                  <li key={f.identity}>
                    <button onClick={() => openFile(f)}>
                      <File size={16} />
                      <span>
                        {f.name || f.path.split("/").pop()}
                        <small>
                          {fileType(f.name || f.path)}
                          {f.at && " · " + new Date(f.at).toLocaleString("ko-KR")}
                        </small>
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            ) : (
              <>
                <p className="mono" title={folder}>
                  {workspacePath(appId, folder)}
                </p>
                {!["/work/app", "/mnt/data"].includes(folder) && (
                  <button className="btn" onClick={() => setFolder(folder.slice(0, folder.lastIndexOf("/")))}>
                    상위 폴더
                  </button>
                )}
                <ul className="artifact-list">
                  {visible.map((e) => (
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
                {!entries.length && !busy && !error && !query.trim() && <p>이 폴더는 비어 있습니다.</p>}
              </>
            )}
          </>
        )}
        {busy && <p role="status">파일 처리 중…</p>}
        {target && file && (
          <>
            {target.inline === undefined && (
              <p className="mono" title={file.path}>
                {workspacePath(appId, file.path)}
              </p>
            )}
            <div className="artifact-tools file-actions">
              {editable && mode === "preview" && file.kind === "markdown" && (
                <button onClick={() => switchView("split")}>문서 편집</button>
              )}
              {canSource && file.kind !== "text" && (
                <>
                  <button onClick={() => switchView(mode === "source" ? "preview" : "source")}>
                    {mode === "source" ? (
                      <>
                        <Eye size={14} />
                        {file.kind === "html" ? "격리된 HTML 미리보기" : "미리보기"}
                      </>
                    ) : (
                      <>
                        <Code2 size={14} />
                        소스 보기
                      </>
                    )}
                  </button>
                  {file.kind !== "html" && (
                    <button
                      aria-pressed={mode === "split"}
                      title="소스와 미리보기 나란히"
                      onClick={() => switchView(mode === "split" ? "preview" : "split")}
                    >
                      <Columns2 size={14} />
                      나란히
                    </button>
                  )}
                </>
              )}
              {file.sheets && (
                <button
                  onClick={() => {
                    setPrint(!print);
                    setSelection("");
                    setPage(1);
                    setError("");
                  }}
                >
                  {print ? (
                    <>
                      <Table2 size={14} />
                      시트 보기
                    </>
                  ) : (
                    <>
                      <Printer size={14} />
                      인쇄 보기
                    </>
                  )}
                </button>
              )}
              {versions?.length > 1 && version >= 0 && (
                <select
                  aria-label="이 대화의 파일 버전"
                  value={version}
                  onChange={(e) => openFile(versions[Number(e.target.value)])}
                >
                  {versions.map((f, i) => (
                    <option key={f.identity} value={i}>
                      {i === 0 ? "최신 · " : ""}버전 {versions.length - i}
                    </option>
                  ))}
                </select>
              )}
              {changed && (
                <button onClick={downloadDraft}>
                  <Download size={14} />
                  편집본 다운로드
                </button>
              )}
              {changed && writable && (
                <button
                  onClick={attach}
                  disabled={!draft || attaching || busy}
                  title="현재 편집본을 작업공간의 참조 파일로 올려 입력창에 첨부합니다"
                >
                  <Paperclip size={14} />
                  편집본 첨부
                </button>
              )}
              {(file.staleDraft || changed) && (
                <button
                  onClick={() => {
                    if (window.confirm("초안을 버리고 최신 파일을 여시겠습니까?")) {
                      try {
                        sessionStorage.removeItem(draftId);
                      } catch {}
                      setRefresh((i) => i + 1);
                    }
                  }}
                >
                  {file.staleDraft ? "최신 파일 열기" : "초안 버리기"}
                </button>
              )}
              {viewingSource && (
                <button onClick={copySource}>
                  <Copy size={14} />
                  {copyLabel}
                </button>
              )}
              {editable && !file.editable && viewingSource && (
                <button onClick={() => setCopyName(file.name)}>사본으로 저장</button>
              )}
              {editable && file.editable && (viewingSource || changed) && (
                <button disabled={!changed || busy || file.staleDraft} onClick={save}>
                  저장
                </button>
              )}
              <span className="spacer" />
              {(target.inline === undefined || file.url) && (
                <a
                  href={target.inline !== undefined ? file.url : downloadUrl(room, file.path, file.version)}
                  download={file.name}
                >
                  <Download size={14} /> 원본 다운로드
                </a>
              )}
              {writable && !!file.blob && (
                <button aria-pressed={mark} onClick={() => setMark(!mark)}>
                  <MessageSquarePlus size={14} />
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
                <button type="button" onClick={() => setCopyName(null)}>
                  취소
                </button>
              </form>
            )}
            {file.note && <p>{file.note}</p>}
            {file.kind === "html" && canSource && (
              <p className="file-hint">
                {viewingSource
                  ? "미리보기를 선택하면 문서의 스크립트가 격리된 프레임에서 실행됩니다. 먼저 소스를 확인하세요."
                  : "격리된 미리보기입니다. 외부 API와 콘솔 접근은 제한됩니다."}
              </p>
            )}
            {viewingSource && !editable && writable && <small>1 MiB가 넘는 파일은 읽기 전용으로 표시됩니다.</small>}
            {file.blob && (
              <div className={"artifact-stage" + (mode === "split" ? " split" : "")}>
                {canSource && (viewingSource || changed) && (
                  <div className="source-wrap" hidden={!viewingSource}>
                    <Code
                      key={file.path + refresh}
                      value={draft}
                      path={file.path}
                      writing={file.kind === "markdown"}
                      editable={editable && !busy}
                      onChange={edit}
                      onRequest={(text) => {
                        setSelection(text);
                        setMark(true);
                        requestAnimationFrame(() => noteField.current?.focus());
                      }}
                      onSelection={setSelection}
                      line={target.line}
                    />
                  </div>
                )}
                {mode !== "source" && (
                  <ReviewStage
                    file={file}
                    target={target}
                    room={room}
                    draft={draft}
                    mark={mark}
                    print={print}
                    number={page}
                    onPage={(n) => {
                      setPage(n);
                      setSelection("");
                    }}
                    onSelection={setSelection}
                    pickPort={pickPort}
                    onError={setError}
                  />
                )}
              </div>
            )}
            {mark && (
              <form
                className="artifact-comment"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!comment.trim()) return;
                  annotate(annotationTarget(target, file) + " (" + position + ")\n" + comment.trim());
                  setMark(false);
                  revealChat();
                  setComment("");
                }}
              >
                <label>
                  주석 · {position}
                  <textarea
                    required
                    ref={noteField}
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
