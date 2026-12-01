import React, { useEffect, useMemo, useRef, useState } from "react";
import { ArrowLeft, Check, ChevronRight, RotateCcw, Search } from "lucide-react";
import { ago, clock } from "./format.js";

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const JAMO = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";

const fold = (s) => String(s || "").toLowerCase().replace(/\s+/g, "");
const initials = (s) =>
  Array.from(String(s || ""))
    .map((ch) => {
      const c = ch.charCodeAt(0) - 0xac00;
      return c >= 0 && c < 11172 ? JAMO[Math.floor(c / 588)] : ch;
    })
    .join("")
    .replace(/\s+/g, "");

/** Substring match ignoring case and spaces; a query of only initial consonants matches 초성. */
export function matches(query, ...fields) {
  const q = fold(query);
  if (!q) return true;
  const jamo = /^[ㄱ-ㅎ]+$/.test(q);
  return fields.some((f) => fold(f).includes(q) || (jamo && initials(f).includes(q)));
}

function Mark({ text, q }) {
  const t = String(text || "");
  const i = q ? t.toLowerCase().indexOf(q.trim().toLowerCase()) : -1;
  if (!q?.trim() || i < 0) return t;
  const n = q.trim().length;
  return (
    <>
      {t.slice(0, i)}
      <mark>{t.slice(i, i + n)}</mark>
      {t.slice(i + n)}
    </>
  );
}

function SearchBox({ value, onChange, placeholder, onEnter, count, inputRef }) {
  return (
    <div className="pick-search">
      <Search size={15} />
      <input
        ref={inputRef}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        spellCheck={false}
        autoComplete="off"
        aria-label={placeholder}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.nativeEvent.isComposing) {
            e.preventDefault();
            onEnter?.();
          } else if (e.key === "ArrowDown") {
            e.preventDefault();
            e.currentTarget.closest(".picker")?.querySelector(".pick-row:not(:disabled)")?.focus();
          }
        }}
      />
      {count != null && <span className="pick-count">{count}</span>}
    </div>
  );
}

/** Arrow keys move between rows; ArrowUp on the first row returns to the search box. */
function moveFocus(e) {
  if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
  const rows = [...e.currentTarget.querySelectorAll(".pick-row:not(:disabled)")];
  const i = rows.indexOf(document.activeElement);
  if (i < 0) return;
  e.preventDefault();
  if (e.key === "ArrowUp" && i === 0) e.currentTarget.closest(".picker")?.querySelector(".pick-search input")?.focus();
  else rows[Math.max(0, Math.min(rows.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)))]?.focus();
}

function Glyph({ name }) {
  return <span className="app-glyph">{Array.from(String(name || "?").trim())[0]?.toUpperCase()}</span>;
}

function Skeleton({ rows = 4 }) {
  return Array.from({ length: rows }, (_, i) => <div key={i} className="pick-skel" />);
}

function AppList({ apps, error, onRetry, onPick }) {
  const [q, setQ] = useState("");
  const ref = useRef(null);
  useEffect(() => ref.current?.focus(), []);
  const shown = useMemo(() => (apps || []).filter((a) => matches(q, a.name, a.appKey || a.id, a.ownerSubject)), [apps, q]);
  const usable = shown.filter((a) => a.canDevelop);
  return (
    <div className="picker">
      <SearchBox
        inputRef={ref}
        value={q}
        onChange={setQ}
        placeholder="앱 이름 또는 ID 검색 (초성 가능)"
        count={apps ? `${usable.length}개` : null}
        onEnter={() => usable[0] && onPick(usable[0])}
      />
      <div className="pick-list" role="listbox" aria-label="복원할 앱" onKeyDown={moveFocus}>
        {error ? (
          <div className="pick-empty">
            <p>{error}</p>
            <button type="button" className="btn" onClick={onRetry}>
              <RotateCcw size={14} /> 다시 불러오기
            </button>
          </div>
        ) : !apps ? (
          <Skeleton />
        ) : shown.length === 0 ? (
          <div className="pick-empty">
            <p>{q ? `"${q}"와 맞는 앱이 없습니다.` : "볼 수 있는 앱이 없습니다."}</p>
          </div>
        ) : (
          shown.map((a) => (
            <button
              type="button"
              role="option"
              aria-selected={false}
              key={a.id}
              className="pick-row"
              disabled={!a.canDevelop}
              title={a.canDevelop ? undefined : "이 앱의 dev 개발 권한이 없어 소스를 받을 수 없습니다."}
              onClick={() => onPick(a)}
            >
              <Glyph name={a.name} />
              <span className="pick-main">
                <b>
                  <Mark text={a.name} q={q} />
                </b>
                <code>
                  <Mark text={a.appKey || a.id} q={q} />{a.ownerSubject && <> · <Mark text={a.ownerSubject} q={q} /></>}
                </code>
              </span>
              <span className="pick-tags">
                {a.official && <span className="pill">공식</span>}
                {a.disabled && <span className="pill warn">사용 중지</span>}
                {!a.canDevelop && <span className="pill">개발 권한 없음</span>}
              </span>
              {a.canDevelop && <ChevronRight size={15} className="pick-go" />}
            </button>
          ))
        )}
      </div>
    </div>
  );
}

const envName = { dev: "dev", prod: "prod" };

function releaseLabel(r) {
  if (r.status === "failed") return { tone: "bad", text: "마지막 배포 실패" };
  if (["queued", "running"].includes(r.status)) return { tone: "warn", text: "배포 진행 중" };
  return null;
}

function ReleaseRow({ r, on, q, onPick }) {
  const state = releaseLabel(r);
  const what = r.action === "promote" ? "prod 승격" : r.action === "deploy" ? "dev 배포" : null;
  const meta = [
    r.at ? `${what || "배포"} ${ago(r.at)}` : null,
    r.deployments > 1 ? `배포 ${r.deployments}회` : null,
    r.sourceCommit ? `커밋 ${r.sourceCommit.slice(0, 7)}` : null,
  ].filter(Boolean);
  return (
    <button
      type="button"
      role="option"
      aria-selected={on}
      className={`pick-row rel ${on ? "on" : ""}`}
      title={r.at ? `${clock(r.at)} ${what || "배포"} · ${r.releaseId}` : r.releaseId}
      onClick={() => onPick(r.releaseId)}
    >
      <span className="pick-radio">{on && <Check size={12} strokeWidth={3} />}</span>
      <span className="pick-main">
        <span className="rel-title">
          <b>{r.version ? <Mark text={`v${r.version}`} q={q} /> : <span className="mute">이전 릴리스</span>}</b>
          {r.installed.map((e) => (
            <span key={e} className={`pill run ${e}`}>
              <span className="dot" /> {envName[e] || e} 실행 중
            </span>
          ))}
          {state && <span className={`pill ${state.tone}`}>{state.text}</span>}
        </span>
        <small>{meta.length ? meta.join(" · ") : "배포 기록 없음"}</small>
      </span>
      <code className="rel-id" title={r.releaseId}>
        <Mark text={r.releaseId.slice(0, 8)} q={q} />
      </code>
    </button>
  );
}

function Chosen({ row, id }) {
  const where = row?.installed.length ? `${row.installed.join("·")} 실행 중` : row?.at ? `${ago(row.at)} 배포` : "직접 입력";
  return (
    <p className="pick-chosen" aria-live="polite">
      <Check size={13} strokeWidth={3} />
      <span>
        복원할 릴리스 <b>{row?.version ? `v${row.version}` : "이전 릴리스"}</b> · {where}
      </span>
      <code>{id.slice(0, 8)}</code>
    </p>
  );
}

function ReleaseList({ app, lookup, release, onRelease, onBack, onName }) {
  const [data, setData] = useState(null);
  const [error, setError] = useState("");
  const [q, setQ] = useState("");
  const [nonce, setNonce] = useState(0);
  const ref = useRef(null);
  useEffect(() => {
    let live = true;
    setData(null);
    setError("");
    lookup(app.id)
      .then((r) => {
        if (!live) return;
        setData(r);
        onName?.(r.name);
        const first = r.releases.find((x) => x.installed.length) || r.releases.find((x) => x.status === "succeeded") || r.releases[0];
        onRelease(first ? first.releaseId : "");
        setTimeout(() => ref.current?.focus(), 0);
      })
      .catch((e) => live && setError(e.message));
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [app.id, nonce]);
  const rows = data?.releases || [];
  const shown = rows.filter((r) =>
    matches(q, r.version, r.version && `v${r.version}`, r.releaseId, r.sourceCommit, ...r.installed, r.at && clock(r.at), r.status === "failed" && "실패"),
  );
  const typed = q.trim();
  const listed = (id) => rows.some((r) => r.releaseId === id);
  // A pasted ID stays visible while it is the selection, even after the search is cleared.
  const manual = UUID.test(typed) && !listed(typed.toLowerCase()) ? typed.toLowerCase() : release && data && !listed(release) ? release : null;
  return (
    <div className="picker">
      <div className="pick-app">
        <button type="button" className="icon-btn" onClick={onBack} aria-label="다른 앱 선택" title="다른 앱 선택">
          <ArrowLeft size={16} />
        </button>
        <Glyph name={app.name} />
        <span className="pick-main">
          <b>{app.name}</b>
          <code>{app.appKey || app.id}{app.ownerSubject && <> · {app.ownerSubject}</>}</code>
        </span>
        {data && <span className="pick-count">릴리스 {rows.length}개</span>}
      </div>
      <SearchBox
        inputRef={ref}
        value={q}
        onChange={setQ}
        placeholder="버전·릴리스 ID·커밋·날짜 검색 또는 ID 붙여넣기"
        onEnter={() => (manual ? onRelease(manual) : shown[0] && onRelease(shown[0].releaseId))}
      />
      <div className="pick-list" role="listbox" aria-label="복원할 릴리스" onKeyDown={moveFocus}>
        {error ? (
          <div className="pick-empty">
            <p>{error}</p>
            <button type="button" className="btn" onClick={() => setNonce(nonce + 1)}>
              <RotateCcw size={14} /> 다시 불러오기
            </button>
          </div>
        ) : !data ? (
          <Skeleton rows={3} />
        ) : (
          <>
            {manual && (
              <button type="button" role="option" aria-selected={release === manual} className={`pick-row rel ${release === manual ? "on" : ""}`} onClick={() => onRelease(manual)}>
                <span className="pick-radio">{release === manual && <Check size={12} strokeWidth={3} />}</span>
                <span className="pick-main">
                  <b>입력한 릴리스 ID 사용</b>
                  <small>목록에 없는 릴리스입니다. 내 권한으로 소스를 받을 수 있을 때만 복원됩니다.</small>
                </span>
                <code className="rel-id">{manual.slice(0, 8)}</code>
              </button>
            )}
            {shown.map((r) => (
              <ReleaseRow key={r.releaseId} r={r} q={q} on={release === r.releaseId} onPick={onRelease} />
            ))}
            {!manual && shown.length === 0 && (
              <div className="pick-empty">
                <p>{rows.length ? `"${q}"와 맞는 릴리스가 없습니다.` : "이 앱에는 설치나 배포 기록이 있는 릴리스가 없습니다."}</p>
                {!rows.length && <small>서버 빌드를 dev에 배포한 적이 있는 앱만 복원할 수 있습니다. 보관한 릴리스 ID가 있으면 위에 붙여넣으세요.</small>}
              </div>
            )}
          </>
        )}
      </div>
      {data && release && <Chosen row={rows.find((r) => r.releaseId === release)} id={release} />}
      {data && !data.history && <p className="small mute">이 앱의 배포 기록을 읽을 권한이 없어 현재 설치된 릴리스만 표시합니다.</p>}
      {data && data.history && !data.complete && <p className="small mute">배포 기록이 많아 일부만 표시합니다. 찾는 릴리스가 없으면 ID를 붙여넣으세요.</p>}
    </div>
  );
}

/** Choose an app the account may develop, then one of its installed or deployed releases. */
export function SourcePicker({ listApps, lookup, enabled, app, onApp, release, onRelease, onName }) {
  const [apps, setApps] = useState(null);
  const [error, setError] = useState("");
  const [nonce, setNonce] = useState(0);
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    setError("");
    setApps(null);
    listApps()
      .then((r) => live && setApps(r.apps))
      .catch((e) => live && setError(e.message));
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [enabled, nonce]);
  if (!enabled) return <div className="pick-empty boxed">MIY CLI를 연결하면 내가 개발할 수 있는 앱과 릴리스 목록이 표시됩니다.</div>;
  if (!app) return <AppList apps={apps} error={error} onRetry={() => setNonce(nonce + 1)} onPick={onApp} />;
  return (
    <ReleaseList
      key={app.id}
      app={app}
      lookup={lookup}
      release={release}
      onRelease={onRelease}
      onName={onName}
      onBack={() => {
        onRelease("");
        onApp(null);
      }}
    />
  );
}
