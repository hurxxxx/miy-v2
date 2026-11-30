import React, { useEffect, useRef, useState } from "react";
import {
  CheckCircle2,
  Circle,
  ExternalLink,
  KeyRound,
  Link2,
  Loader2,
  PackageOpen,
  Plug,
  RotateCcw,
  Sparkles,
  X,
  AlertTriangle,
  Search,
} from "lucide-react";
import { CopyButton } from "./Thread.jsx";

export function Modal({ title, onClose, children, wide = false }) {
  const ref = useRef(null);
  useEffect(() => {
    const esc = (e) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", esc);
    ref.current?.querySelector("input,button.primary,select")?.focus();
    return () => document.removeEventListener("keydown", esc);
  }, [onClose]);
  return (
    <div className="backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className={`modal ${wide ? "wide" : ""}`} role="dialog" aria-modal="true" aria-label={title} ref={ref}>
        <header>
          <h2>{title}</h2>
          <button type="button" className="icon-btn" onClick={onClose} aria-label="닫기">
            <X size={16} />
          </button>
        </header>
        {children}
      </div>
    </div>
  );
}

/** Device-code approval: MIY CLI waits on the server; ChatGPT is polled until connected. */
export function DeviceDialog({ flow, onClose, onDone, wait, onError }) {
  const [state, setState] = useState("waiting");
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    let timer;
    const tick = async () => {
      try {
        const ok = await wait();
        if (!alive.current) return;
        if (ok) {
          setState("done");
          setTimeout(onDone, 700);
          return;
        }
      } catch (e) {
        if (!alive.current) return;
        if (flow.kind === "miy") {
          setState("retry");
          onError(e);
          return;
        }
      }
      if (alive.current) timer = setTimeout(tick, 4000);
    };
    if (state === "waiting") tick();
    return () => {
      alive.current = false;
      clearTimeout(timer);
    };
  }, [state]);
  const miy = flow.kind === "miy";
  return (
    <Modal title={miy ? "MIY CLI 연결" : "ChatGPT 계정 연결"} onClose={onClose}>
      <ol className="device-steps">
        <li>
          <b>승인 페이지를 엽니다</b>
          <a className="btn" href={flow.verificationUrl} target="_blank" rel="noreferrer">
            승인 페이지 열기 <ExternalLink size={13} />
          </a>
        </li>
        <li>
          <b>{miy ? "웹에 로그인한 같은 MIY 계정으로 이 코드를 확인합니다" : "ChatGPT 계정으로 로그인하고 이 코드를 입력합니다"}</b>
          <div className="user-code">
            <code>{flow.userCode}</code>
            <CopyButton text={flow.userCode} label="복사" />
          </div>
        </li>
      </ol>
      <div className={`device-state ${state}`}>
        {state === "waiting" && (
          <>
            <Loader2 size={15} className="spin" /> 승인을 기다리는 중입니다. 승인하면 자동으로 이어집니다.
          </>
        )}
        {state === "done" && (
          <>
            <CheckCircle2 size={15} /> 연결됐습니다.
          </>
        )}
        {state === "retry" && (
          <>
            <AlertTriangle size={15} /> 승인을 확인하지 못했습니다.
            <button type="button" className="btn" onClick={() => setState("waiting")}>
              다시 확인
            </button>
          </>
        )}
      </div>
    </Modal>
  );
}

export function ApiKeyDialog({ onClose, onSubmit }) {
  const [pending, setPending] = useState(false);
  return (
    <Modal title="개인 OpenAI API 키 연결" onClose={onClose}>
      <form
        className="form"
        onSubmit={async (e) => {
          e.preventDefault();
          const input = e.currentTarget.elements.key;
          const key = input.value;
          input.value = "";
          setPending(true);
          try {
            await onSubmit(key);
          } finally {
            setPending(false);
          }
        }}
      >
        <label>
          API 키
          <input name="key" type="password" required autoComplete="off" maxLength={4096} placeholder="sk-…" />
        </label>
        <p className="small mute">키는 내 Codex 프로필에만 저장되며 다른 사용자와 공유되지 않습니다.</p>
        <div className="form-actions">
          <button type="button" className="btn ghost" onClick={onClose}>
            취소
          </button>
          <button className="btn primary" disabled={pending}>
            {pending && <Loader2 size={14} className="spin" />} 연결
          </button>
        </div>
      </form>
    </Modal>
  );
}

export function NewWorkspaceDialog({ onClose, onCreate, lookup, miyConnected, onConnectMiy }) {
  const [mode, setMode] = useState("new");
  const [app, setApp] = useState("");
  const [name, setName] = useState("");
  const [release, setRelease] = useState("");
  const [releases, setReleases] = useState(null);
  const [pending, setPending] = useState("");
  const [hint, setHint] = useState("");
  const run = async (label, fn) => {
    setPending(label);
    setHint("");
    try {
      await fn();
    } catch (e) {
      setHint(e.message);
    } finally {
      setPending("");
    }
  };
  return (
    <Modal title="새 작업공간" onClose={onClose} wide>
      {!miyConnected && (
        <div className="callout warn">
          <Link2 size={16} />
          <div>
            <b>MIY CLI 연결이 필요합니다</b>
            <p>작업공간은 내 MIY 권한으로 앱을 만들거나 릴리스를 복원합니다.</p>
            <button type="button" className="btn" onClick={onConnectMiy}>
              MIY CLI 연결
            </button>
          </div>
        </div>
      )}
      <form
        className="form"
        onSubmit={(e) => {
          e.preventDefault();
          run("create", () => onCreate({ app, name, ...(mode === "release" ? { release } : {}) }));
        }}
      >
        <div className="segmented" role="radiogroup" aria-label="소스">
          <button type="button" role="radio" aria-checked={mode === "new"} className={mode === "new" ? "on" : ""} onClick={() => setMode("new")}>
            <Sparkles size={15} />
            <span>
              <b>새 업무 앱</b>
              <small>템플릿으로 시작 · 등록 승인 필요</small>
            </span>
          </button>
          <button type="button" role="radio" aria-checked={mode === "release"} className={mode === "release" ? "on" : ""} onClick={() => setMode("release")}>
            <PackageOpen size={15} />
            <span>
              <b>기존 릴리스 복원</b>
              <small>설치된 릴리스 소스에서 이어서 개발</small>
            </span>
          </button>
        </div>
        <div className="grid2">
          <label>
            앱 ID
            <input
              required
              name="app"
              value={app}
              onChange={(e) => {
                setApp(e.target.value.toLowerCase());
                setReleases(null);
                setRelease("");
              }}
              maxLength={48}
              pattern="[a-z][a-z0-9\-]{0,47}"
              placeholder="inventory"
              autoComplete="off"
              spellCheck={false}
            />
          </label>
          <label>
            표시 이름
            <input required name="name" value={name} onChange={(e) => setName(e.target.value)} maxLength={120} placeholder="재고 관리" />
          </label>
        </div>
        {mode === "release" && (
          <div className="release-pick">
            <div className="release-row">
              <label>
                기준 릴리스 ID
                <input required name="release" value={release} onChange={(e) => setRelease(e.target.value)} placeholder="릴리스 UUID" spellCheck={false} autoComplete="off" />
              </label>
              <button
                type="button"
                className="btn"
                disabled={!app || !!pending}
                onClick={() =>
                  run("lookup", async () => {
                    const r = await lookup(app);
                    setReleases(r.releases);
                    if (!name) setName(r.name);
                    const preferred = r.releases.find((x) => x.environment === "dev") || r.releases[0];
                    if (preferred) setRelease(preferred.releaseId);
                    else setHint("조회 가능한 설치가 없습니다. 보관한 릴리스 ID를 입력할 수 있습니다.");
                  })
                }
              >
                {pending === "lookup" ? <Loader2 size={14} className="spin" /> : <Search size={14} />} 설치된 릴리스 조회
              </button>
            </div>
            {releases?.length > 0 && (
              <div className="release-list">
                {releases.map((r) => (
                  <button type="button" key={r.environment + r.releaseId} className={`release ${release === r.releaseId ? "on" : ""}`} onClick={() => setRelease(r.releaseId)}>
                    <span className="pill">{r.environment}</span>
                    <b>{r.version}</b>
                    <code>{r.releaseId.slice(0, 8)}</code>
                  </button>
                ))}
              </div>
            )}
          </div>
        )}
        {hint && <p className="small bad">{hint}</p>}
        <p className="small mute">
          {mode === "new"
            ? "새 앱은 플랫폼에 등록을 신청합니다. 관리 승인 후 서버 빌드와 게시를 할 수 있습니다."
            : "앱 SDK 버전에 맞는 CLI를 이 설치의 게시 패키지에서 선택하고 바이너리 해시를 검증합니다."}
        </p>
        <div className="form-actions">
          <button type="button" className="btn ghost" onClick={onClose}>
            취소
          </button>
          <button className="btn primary" disabled={!!pending || !miyConnected}>
            {pending === "create" && <Loader2 size={14} className="spin" />} 작업공간 만들기
          </button>
        </div>
      </form>
    </Modal>
  );
}

function Check({ done, active, failed, title, children, action }) {
  return (
    <li className={`check ${done ? "done" : ""} ${active ? "active" : ""} ${failed ? "failed" : ""}`}>
      <span className="check-mark">
        {done ? <CheckCircle2 size={18} /> : active ? <Loader2 size={18} className="spin" /> : failed ? <AlertTriangle size={18} /> : <Circle size={18} />}
      </span>
      <div className="check-body">
        <b>{title}</b>
        {children && <div className="small mute">{children}</div>}
      </div>
      {action && <div className="check-action">{action}</div>}
    </li>
  );
}

export function Readiness({ room, info, home, codex, onConnectMiy, onConnectCodex, onApiKey, onRetrySetup, onPrepare }) {
  const status = info.status || room.status;
  const progress = info.progress;
  const sourceReady = !["new", "setup_failed"].includes(status);
  const prepared = !!info.thread && status !== "configured";
  const preparing = progress && sourceReady;
  return (
    <div className="readiness">
      <h3>개발을 시작하기 전에</h3>
      <ol className="checks">
        <Check
          done={home.miyConnected}
          title="MIY CLI 연결"
          action={!home.miyConnected && <button type="button" className="btn" onClick={onConnectMiy}>연결</button>}
        >
          내 MIY 권한으로 앱 소스·빌드·게시를 처리합니다.
        </Check>
        <Check
          done={codex?.connected}
          active={codex === undefined && sourceReady}
          title={home.localOwner ? "서버 Codex 계정" : "Codex 계정"}
          action={
            sourceReady &&
            codex &&
            !codex.connected &&
            !home.localOwner && (
              <>
                <button type="button" className="btn" onClick={onConnectCodex}>
                  ChatGPT 연결
                </button>
                <button type="button" className="btn ghost" onClick={onApiKey}>
                  <KeyRound size={13} /> API 키
                </button>
              </>
            )
          }
        >
          {codex?.connected
            ? codex.email || "개인 API 키 연결됨"
            : home.localOwner
              ? "지정된 서버 구독 계정을 사용합니다."
              : "내 ChatGPT 구독으로 기기 승인하거나 개인 API 키를 연결합니다."}
        </Check>
        <Check
          done={sourceReady}
          active={!sourceReady && !!progress}
          failed={status === "setup_failed" && !progress}
          title="작업공간 소스 준비"
          action={!sourceReady && !progress && (
            <button type="button" className="btn" onClick={onRetrySetup}>
              <RotateCcw size={13} /> 다시 시도
            </button>
          )}
        >
          {!sourceReady && progress ? progress.label + "…" : "소스 복원·프로젝트 설정 후 기준 커밋을 저장합니다."}
        </Check>
        <Check
          done={prepared && !preparing}
          active={preparing}
          title="프로젝트 CLI·MCP 확인"
          action={
            sourceReady &&
            !preparing &&
            !prepared && (
              <button type="button" className="btn primary" onClick={onPrepare} disabled={!codex?.connected}>
                <Plug size={13} /> 확인 실행
              </button>
            )
          }
        >
          {preparing ? (
            <span className="progress-line">
              {progress.step && <span className="pill">{progress.step}/{progress.total}</span>} {progress.label}…
            </span>
          ) : (
            "dev 위임, 컴포넌트 동기화, 하네스 검사, 개발 환경 진단과 프로젝트 MCP를 확인합니다."
          )}
        </Check>
      </ol>
      {preparing && progress.total && (
        <div className="bar">
          <i style={{ width: `${Math.round(((progress.step - 1) / progress.total) * 100)}%` }} />
        </div>
      )}
    </div>
  );
}
