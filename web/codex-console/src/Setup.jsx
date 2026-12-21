import React, { useEffect, useRef, useState } from "react";
import { CheckCircle2, Circle, ExternalLink, Link2, Loader2, PackageOpen, Plug, RotateCcw, Sparkles, X, AlertTriangle } from "lucide-react";
import { CopyButton } from "./Thread.jsx";
import { SourcePicker } from "./SourcePicker.jsx";
import { useSiteName } from "./site-brand.jsx";

export function Modal({ title, onClose, children, wide = false, hidden = false }) {
  const ref = useRef(null);
  useEffect(() => {
    if (hidden) return;
    const esc = (e) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", esc);

    return () => document.removeEventListener("keydown", esc);
  }, [onClose, hidden]);
  useEffect(() => {
    if (!hidden)
      Array.from(ref.current?.querySelectorAll("input,button.primary,select,summary") || [])
        .find((el) => el.getClientRects().length && !el.closest("details:not([open]) form") && !el.disabled)
        ?.focus();
  }, [hidden]);
  if (hidden) return null;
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

export function DeviceDialog({ flow, onClose, poll, onDone }) {
  const siteName = useSiteName();
  const [error, setError] = useState("");
  const callbacks = useRef({ poll, onDone });
  callbacks.current = { poll, onDone };
  useEffect(() => {
    let closed = false,
      timer;
    const tick = async () => {
      try {
        const result = await callbacks.current.poll();
        if (closed) return;
        if (result.connected) return callbacks.current.onDone();
      } catch (e) {
        if (closed) return;
        setError(e.message);
        if (e.status === 409 || e.status === 401 || e.status === 403) return;
      }
      if (Date.now() >= flow.expiresAt * 1000) {
        setError("승인 시간이 만료되었습니다. 창을 닫고 다시 시작하세요.");
      } else if (!closed) timer = setTimeout(tick, 2000);
    };
    tick();
    return () => {
      closed = true;
      clearTimeout(timer);
    };
  }, [flow.loginId]);
  return (
    <Modal title={`${siteName} 앱 개발 권한 승인`} onClose={onClose}>
      <p>현재 로그인한 {siteName} 계정으로 승인 페이지에 다음 코드를 입력하세요.</p>
      <div className="user-code">
        <code>{flow.userCode}</code>
        <CopyButton text={flow.userCode} label="복사" />
      </div>
      <a className="btn primary" href={flow.verificationUrl} target="_blank" rel="noreferrer">
        승인 페이지 열기 <ExternalLink size={14} />
      </a>
      <p role="status">{error || "승인하면 이 화면에서 자동으로 이어집니다."}</p>
    </Modal>
  );
}

export function DemoDialog({ home, request, onClose, refresh }) {
  const siteName = useSiteName();
  const [target, setTarget] = useState(Object.keys(home.demoTargets || {})[0] || "");
  const [code, setCode] = useState("");
  const [subject, setSubject] = useState("");
  const [alias, setAlias] = useState("testadmin1");
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const perform = async (action, input) => {
    setBusy(true);
    try {
      const result = await request(action, input);
      setCode(result.code || "");
      if (result.registered) {
        setTarget(subject);
        setSubject("");
      }
      setMessage(
        result.registered
          ? `${siteName} 계정을 등록했습니다.`
          : action === "demoEnd"
            ? "데모 연결을 종료했습니다."
            : result.code
              ? "5분 안에 admin 창에서 이 코드를 승인하세요."
              : "선택한 브라우저를 연결했습니다.",
      );
      await refresh();
    } catch (e) {
      setMessage(e.message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal title="Codex 데모 세션" onClose={onClose}>
      {home.localOwner && Object.keys(home.demoTargets || {}).length < 2 && (
        <details>
          <summary>데모용 {siteName} 계정 등록</summary>
          <form
            className="form"
            onSubmit={(e) => {
              e.preventDefault();
              perform("demoEnroll", { name: alias, subject: subject.trim() });
            }}
          >
            <label>
              계정 이름
              <select aria-label="계정 이름" value={alias} onChange={(e) => setAlias(e.target.value)}>
                {["testadmin1", "testadmin2"].map((name) => (
                  <option key={name}>{name}</option>
                ))}
              </select>
            </label>
            <label>
              관리 화면에서 복사한 {siteName} 사용자 ID
              <input required value={subject} onChange={(e) => setSubject(e.target.value)} placeholder="UUID" />
            </label>
            <button className="btn" disabled={busy}>
              계정 등록
            </button>
          </form>
        </details>
      )}
      {home.localOwner ? (
        <form
          className="form"
          onSubmit={(e) => {
            e.preventDefault();
            perform("demoApprove", { target, code });
          }}
        >
          <label>
            {siteName} 계정
            <select aria-label={`${siteName} 계정`} value={target} onChange={(e) => setTarget(e.target.value)}>
              {Object.entries(home.demoTargets || {}).map(([id, name]) => (
                <option key={id} value={id}>
                  {name}
                </option>
              ))}
            </select>
          </label>
          <label>
            대상 브라우저에 표시된 코드
            <input required value={code} maxLength={16} autoComplete="off" onChange={(e) => setCode(e.target.value)} />
          </label>
          <button className="btn primary" disabled={busy || !target || code.length !== 16}>
            이 브라우저 연결
          </button>
        </form>
      ) : (
        !home.subscriptionActive && (
          <>
            <p>이 브라우저를 서버 구독에 연결하려면 코드를 발급한 뒤 admin 창에서 승인하세요.</p>
            {code && (
              <div className="user-code">
                <code>{code}</code>
                <CopyButton text={code} label="복사" />
              </div>
            )}
            <button className="btn" disabled={busy} onClick={() => perform("demoRequest", {})}>
              브라우저 연결 코드 발급
            </button>
          </>
        )
      )}
      {(home.localOwner || home.subscriptionActive) && (
        <button className="btn" disabled={busy} onClick={() => perform("demoEnd", {})}>
          {home.localOwner ? "내가 연결한 데모 모두 종료" : "이 브라우저의 데모 종료"}
        </button>
      )}
      <p role="status">{message}</p>
    </Modal>
  );
}

export function NewWorkspaceDialog({ onClose, onCreate, lookup, listApps, miyConnected, onConnectMiy, hidden }) {
  const siteName = useSiteName();
  const [mode, setMode] = useState("new");
  const [visibility, setVisibility] = useState("");
  const [app, setApp] = useState("");
  const [picked, setPicked] = useState(null);
  const [name, setName] = useState("");
  const [named, setNamed] = useState(false);
  const [release, setRelease] = useState("");
  const [pending, setPending] = useState("");
  const [hint, setHint] = useState("");
  const restoring = mode === "release";
  const validApp = /^[a-z][a-z0-9-]{0,47}$/.test(app);
  const appRule = "영문 소문자로 시작하고 영문 소문자, 숫자, 대시(-)만 사용하세요. 최대 48자입니다.";
  const ready = restoring ? !!(picked && release && name.trim()) : validApp && !!name.trim() && !!visibility;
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
  const suggest = (value) => !named && setName(value || "");
  return (
    <Modal title="새 작업공간" onClose={onClose} wide hidden={hidden}>
      {!miyConnected && (
        <div className="callout warn">
          <Link2 size={16} />
          <div>
            <b>{siteName} 앱 개발 권한 승인이 필요합니다</b>
            <p>작업공간은 내 {siteName} 권한으로 앱을 만들거나 릴리스를 복원합니다.</p>
            <button type="button" className="btn" onClick={onConnectMiy}>
              {siteName} 앱 개발 권한 승인
            </button>
          </div>
        </div>
      )}
      <form
        className="form"
        onSubmit={(e) => {
          e.preventDefault();
          if (!ready) return;
          run("create", () => onCreate(restoring ? { app: picked.appKey || picked.id,
            appInstanceId: picked.appInstanceId, name: name.trim(), release } : { app, name: name.trim(), devVisibility: visibility }));
        }}
      >
        <div className="segmented" role="radiogroup" aria-label="소스">
          <button type="button" role="radio" aria-checked={!restoring} className={!restoring ? "on" : ""} onClick={() => setMode("new")}>
            <Sparkles size={15} />
            <span>
              <b>새 업무 앱</b>
              <small>템플릿으로 시작</small>
            </span>
          </button>
          <button type="button" role="radio" aria-checked={restoring} className={restoring ? "on" : ""} onClick={() => setMode("release")}>
            <PackageOpen size={15} />
            <span>
              <b>기존 앱 이어서 개발</b>
              <small>배포했던 릴리스의 소스로 시작</small>
            </span>
          </button>
        </div>
        {!restoring && (
          <fieldset className="dev-visibility">
            <legend>누가 개발 앱을 테스트하나요?</legend>
            <label><span><input type="radio" name="devVisibility" value="private" required
              checked={visibility === "private"} onChange={() => setVisibility("private")} /> 개인용</span>
              <small>나와 기존 권한자, 시스템 관리자와 배포 관리자가 개발 포털에서 사용할 수 있습니다.</small>
            </label>
            <label><span><input type="radio" name="devVisibility" value="shared"
              checked={visibility === "shared"} onChange={() => setVisibility("shared")} /> 공용</span>
              <small>dev에 게시하면 로그인한 모든 사내 사용자가 테스트할 수 있습니다.</small>
            </label>
          </fieldset>
        )}
        {restoring ? (
          <>
            <SourcePicker
              enabled={miyConnected}
              listApps={listApps}
              lookup={lookup}
              app={picked}
              onApp={(a) => {
                setPicked(a);
                setHint("");
                if (a) suggest(a.name);
              }}
              release={release}
              onRelease={setRelease}
              onName={suggest}
            />
            {picked && (
              <label>
                작업공간 이름
                <input
                  required
                  name="name"
                  value={name}
                  onChange={(e) => {
                    setName(e.target.value);
                    setNamed(true);
                  }}
                  maxLength={120}
                />
              </label>
            )}
          </>
        ) : (
          <div className="grid2">
            <label>
              앱 ID
              <input
                required
                name="app"
                value={app}
                onChange={(e) => setApp(e.target.value)}
                maxLength={48}
                pattern="[a-z][a-z0-9\-]{0,47}"
                aria-invalid={!!app && !validApp}
                aria-describedby="workspace-app-rule"
                autoCapitalize="none"
                placeholder="inventory"
                autoComplete="off"
                spellCheck={false}
              />
              <span id="workspace-app-rule" className={app && !validApp ? "small bad" : "small mute"} aria-live="polite">
                {app.includes("_") ? "밑줄(_)은 사용할 수 없습니다. 대시(-)를 사용해 주세요." : appRule}
              </span>
            </label>
            <label>
              표시 이름
              <input
                required
                name="name"
                value={name}
                onChange={(e) => {
                  setName(e.target.value);
                  setNamed(true);
                }}
                maxLength={120}
                placeholder="재고 관리"
              />
            </label>
          </div>
        )}
        {hint && <p className="small bad">{hint}</p>}
        <p className="small mute">
          {restoring
            ? "선택한 릴리스를 서버가 빌드한 그대로의 소스로 받아 새 작업공간을 만듭니다. Git 이력과 앱 데이터는 포함되지 않으며, 게시하면 같은 앱의 dev에 배포됩니다."
            : "새 앱을 등록하면 내 계정에 이 앱의 dev 개발 권한이 생깁니다. 이 작업공간에서 바로 개발하고 테스트할 수 있습니다."}
        </p>
        <div className="form-actions">
          <button type="button" className="btn ghost" onClick={onClose}>
            취소
          </button>
          <button className="btn primary" disabled={!!pending || !miyConnected || !ready}>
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

export function Readiness({ room, info, home, codex, prepared, onConnectMiy, onConnectCodex, onRetrySetup, onPrepare }) {
  const siteName = useSiteName();
  const status = info.status || room.status;
  const progress = info.progress;
  const sourceReady = !["new", "setup_failed"].includes(status);
  const registrationPending = status === "registration_pending";
  const rejected = status === "registration_rejected";
  const preparing = progress && sourceReady;
  return (
    <div className="readiness">
      <h3>개발을 시작하기 전에</h3>
      <ol className="checks">
        <Check
          done={home.miyConnected}
          title={`${siteName} 앱 개발 권한 승인`}
          action={
            !home.miyConnected && (
              <button type="button" className="btn" onClick={onConnectMiy}>
                연결
              </button>
            )
          }
        >
          내 {siteName} 권한으로 앱 소스·빌드·게시를 처리합니다.
        </Check>
        <Check
          done={codex?.connected}
          active={codex === undefined && sourceReady}
          title="Codex 실행 계정"
          action={
            !home.subscriptionActive &&
            home.demoEligible && (
              <button type="button" className="btn" onClick={onConnectCodex}>
                데모 세션 연결
              </button>
            )
          }
        >
          {home.localEmail || "데모 연결 후 서버 구독으로 실행합니다."}
        </Check>
        <Check
          done={sourceReady}
          active={!sourceReady && !!progress}
          failed={status === "setup_failed" && !progress}
          title="작업공간 소스 준비"
          action={
            !sourceReady &&
            !progress && (
              <button type="button" className="btn" onClick={() => onRetrySetup(info.registrationPrevious)}>
                <RotateCcw size={13} /> {info.registrationPrevious ? "이 앱 키로 다시 등록" : "다시 시도"}
              </button>
            )
          }
        >
          {!sourceReady && progress ? progress.label + "…" : "소스 복원·프로젝트 설정 후 기준 커밋을 저장합니다."}
        </Check>
        <Check
          done={prepared && !preparing}
          active={preparing}
          failed={rejected}
          title="프로젝트 CLI·MCP 확인"
          action={
            sourceReady &&
            !preparing &&
            !rejected &&
            !prepared && (
              <button type="button" className="btn primary" onClick={onPrepare} disabled={!home.miyConnected || !codex?.connected}>
                <Plug size={13} /> {registrationPending ? "등록하고 계속" : "확인 실행"}
              </button>
            )
          }
        >
          {preparing ? (
            <span className="progress-line">
              {progress.step && (
                <span className="pill">
                  {progress.step}/{progress.total}
                </span>
              )}{" "}
              {progress.label}…
            </span>
          ) : registrationPending ? (
            <><code>{room.app}</code>의 이전 등록 신청을 이 작업공간에서 완료할 수 있습니다.</>
          ) : rejected ? (
            <><code>{room.app}</code> 앱 등록 요청이 거절됐습니다. 관리자에게 문의해 주세요.</>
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
