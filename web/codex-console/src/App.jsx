import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  PanelLeftClose,
  PanelLeftOpen,
  Search,
  ArrowDown,
  CheckCircle2,
  ChevronDown,
  GitCompare,
  ListChecks,
  FolderOpen,
  History,
  Loader2,
  Menu as MenuIcon,
  MoreHorizontal,
  Monitor,
  Plug,
  Rocket,
  RotateCcw,
  Send,
  ShieldAlert,
  Sparkles,
  Terminal,
  FilePen,
  WifiOff,
  Wrench,
  X,
  MessageSquarePlus,
  KeyRound,
} from "lucide-react";
import { PlansPanel, QuestionCard, ReferenceContext, ReferencePanel, uploadFile } from "./Planning.jsx";
import { api, authErrors, sleep } from "./api.js";
import DesktopDialog, { QuoteSelection } from "./DesktopDialog.jsx";
import { previewAction, useActivity, useDesktop, useShortcuts, useTurnActions } from "./desktop.js";
import { collectOutputs } from "./outputs.js";
import { WorkspaceRoom } from "./FileCard.jsx";
import { Thread, buildBlocks } from "./Thread.jsx";
import { Composer, Menu } from "./Composer.jsx";
import { ChangesPanel, PublishPanel, PreviewPanel } from "./Panels.jsx";
import { Modal, DemoDialog, DeviceDialog, NewWorkspaceDialog, Readiness } from "./Setup.jsx";
import { Logo, Sidebar, chatsOf } from "./Sidebar.jsx";
import { CodexBrand, SiteWelcome, useSiteName } from "./site-brand.jsx";
import { DiffList } from "./Diff.jsx";
import { changeDiff, planExecutionLabel, statusLabel, tone } from "./format.js";

const ArtifactViewer = React.lazy(() => import("./ArtifactViewer.jsx"));

function WorkspaceStatus({ status, info, block, waitingLabel }) {
  const [expanded, setExpanded] = useState(false);
  const busy = ["starting", "running", "waiting"].includes(status);
  const turn = busy ? info.activeTurn : !info.more && block?.turn;
  const plan = info.plans?.find(
    (p) =>
      p.execution &&
      (turn
        ? p.execution.turn === turn && (busy || (status === "idle" && block.done) || p.execution.status === status)
        : status === "starting" && p.execution.status === "starting"),
  );
  let label = statusLabel[status] || status;
  if (info.progress) label = "준비 중";
  else if (plan) label = planExecutionLabel(plan, waitingLabel);
  else if (status === "waiting") label = waitingLabel;
  else if (busy && info.mode === "plan") label = "계획 작성 중";

  let summary = info.progress?.label;
  if (status === "waiting") {
    summary = info.questions?.find((q) => q.blocking)?.questions?.[0]?.question || info.approval?.reason;
  } else if (busy && turn && block?.turn === turn) {
    const step = block.live?.plan?.steps?.find((s) => s.status === "inProgress");
    const update = block.items.findLast(
      (i) => i.kind === "assistant" && i.body.phase === "commentary" && i.body.text?.trim(),
    );
    const activity = block.items.findLast(
      (i) =>
        i.liveItem &&
        (!i.body.status || i.body.status === "inProgress") &&
        ["command", "fileChange", "tool", "webSearch"].includes(i.kind),
    );
    const activityLabel = {
      command: "명령 실행 중",
      fileChange: "파일 수정 중",
      tool: "도구 호출 중",
      webSearch: "웹 검색 중",
    };
    summary = step?.step || update?.body.text || activityLabel[activity?.kind] || summary;
  }
  return (
    <div className="workspace-status" aria-label="작업공간 상태">
      <span className={`status-pill ${info.progress ? "run" : tone(status)}`} role="status">
        <span className="dot" />
        {label}
      </span>
      {summary && (
        <button
          type="button"
          className="progress-summary"
          aria-expanded={expanded}
          aria-label={`최근 진행 내용: ${summary}`}
          onClick={() => setExpanded(!expanded)}
        >
          <span>{summary}</span>
          <ChevronDown size={13} aria-hidden="true" />
        </button>
      )}
    </div>
  );
}

const store = {
  get(key, fallback = "") {
    try {
      return localStorage.getItem(key) ?? fallback;
    } catch {
      return fallback;
    }
  },
  set(key, value) {
    try {
      if (value) localStorage.setItem(key, value);
      else localStorage.removeItem(key);
    } catch {
      /* per-viewer convenience only */
    }
  },
};

function mergeLive(prev, next) {
  if (!next) return null;
  const same = prev && prev.turn === next.turn;
  const changed = Object.fromEntries(next.items.map((i) => [i.id, i]));
  const items = {};
  for (const id of next.ids) items[id] = changed[id] || (same ? prev.items[id] : undefined);
  return {
    turn: next.turn,
    startedAt: next.startedAt,
    rev: next.rev,
    order: next.ids,
    items,
    plan: "plan" in next ? next.plan : same ? prev.plan : null,
    diff: "diff" in next ? next.diff : same ? prev.diff : "",
    retry: next.retry,
  };
}

const emptyFeed = { events: [], live: null, info: {}, loaded: false, offline: false };

/** Long-polls the workspace feed: stored events after a cursor plus the in-progress turn. */
function useFeed(room, thread, onAuth) {
  const [feed, setFeed] = useState(emptyFeed);
  useEffect(() => {
    const initial = { ...emptyFeed, room, thread };
    setFeed(initial);
    if (!room) return;
    const ctrl = new AbortController();
    let cursor = 0,
      version = null,
      live = null,
      immediate = true,
      failures = 0,
      active;
    (async () => {
      while (!ctrl.signal.aborted) {
        try {
          const d = await api(
            "events",
            {
              room,
              ...(thread ? { thread } : {}),
              after: cursor,
              wait: !immediate,
              version,
              seen: live?.rev ?? null,
              liveTurn: live?.turn ?? null,
            },
            ctrl.signal,
          );
          if (ctrl.signal.aborted) return;
          failures = 0;
          let reset = false;
          if (!thread && active !== undefined && d.thread !== active) {
            // Another tab opened a different conversation: reload it from the start.
            reset = true;
            cursor = 0;
            live = null;
          }
          active = d.thread;
          if (reset) {
            setFeed(initial);
            immediate = true;
            version = null;
            continue;
          }
          live = mergeLive(live, d.live);
          if (d.events.length) cursor = d.events.at(-1).id;
          version = d.version;
          immediate = d.more;
          const { events, ...info } = d;
          setFeed((s) => ({
            room,
            thread,
            events: events.length ? [...s.events, ...events] : s.events,
            live,
            info,
            loaded: !d.more || s.loaded,
            offline: false,
          }));
        } catch (e) {
          if (ctrl.signal.aborted) return;
          if (authErrors.includes(e.message)) return onAuth(e);
          failures++;
          if (failures > 1) setFeed((s) => ({ ...s, offline: true }));
          if (e.status === 404) return setFeed((s) => ({ ...s, missing: true }));
          await sleep(Math.min(8000, 800 * 2 ** failures), ctrl.signal);
          immediate = true;
        }
      }
    })();
    return () => ctrl.abort();
  }, [room, thread]);
  // Effects reset after render. Never pair the previous conversation's data
  // with a new room's account request, approval buttons or draft storage key.
  return feed.room === room && feed.thread === thread ? feed : emptyFeed;
}

function useTheme() {
  const [theme, setTheme] = useState(
    () => store.get("miy-codex-theme") || (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light"),
  );
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    document.querySelector('meta[name="theme-color"]')?.setAttribute("content", theme === "dark" ? "#0f1211" : "#f6f7f5");
  }, [theme]);
  return [
    theme,
    () => {
      const next = theme === "dark" ? "light" : "dark";
      store.set("miy-codex-theme", next);
      setTheme(next);
    },
  ];
}

function Toasts({ toasts, dismiss }) {
  return (
    <div className="toasts" role="status" aria-live="polite">
      {toasts.map((t) => (
        <div key={t.id} className={`toast ${t.tone}`}>
          {t.tone === "bad" ? <AlertTriangle size={15} /> : <CheckCircle2 size={15} />}
          <span>{t.text}</span>
          <button type="button" className="icon-btn" onClick={() => dismiss(t.id)} aria-label="닫기">
            <X size={14} />
          </button>
        </div>
      ))}
    </div>
  );
}

const decisionLabels = {
  accept: "승인",
  acceptForSession: "이 세션 동안 허용",
  decline: "거절",
  cancel: "거절하고 중단",
};

function ApprovalCard({ approval, live, onDecide, pending }) {
  const item = approval.itemId && live?.items?.[approval.itemId];
  const files = item?.kind === "fileChange" ? (item.body.changes || []).map(changeDiff) : [];
  const order = ["accept", "acceptForSession", "decline", "cancel"].filter((d) => approval.decisions.includes(d));
  return (
    <div className="approval" role="alertdialog" aria-label="승인 요청">
      <div className="approval-head">
        <ShieldAlert size={16} />
        <b>
          {approval.network
            ? "네트워크 접근 승인 요청"
            : approval.kind === "command"
              ? "명령 실행 승인 요청"
              : "파일 변경 승인 요청"}
        </b>
      </div>
      {approval.reason && <p className="approval-reason">{approval.reason}</p>}
      {approval.network && (
        <div className="term-cmd">
          <span className="prompt">↗</span>
          <code>
            {approval.network.protocol}://{approval.network.host}
          </code>
        </div>
      )}
      {approval.command && (
        <div className="term-cmd">
          <Terminal size={13} className="prompt" />
          <code>{approval.command}</code>
        </div>
      )}
      {approval.cwd && <div className="small mute mono">{approval.cwd}</div>}
      {approval.grantRoot && (
        <div className="small mute">
          쓰기 권한 요청 경로: <span className="mono">{approval.grantRoot}</span>
        </div>
      )}
      {files.length > 0 && (
        <div className="approval-files">
          <div className="label">
            <FilePen size={13} /> 변경 예정 파일 {files.length}개
          </div>
          <DiffList files={files} openFirst />
        </div>
      )}
      <div className="approval-actions">
        {order.map((d) => (
          <button
            type="button"
            key={d}
            className={`btn ${d === "accept" ? "primary" : d === "cancel" ? "danger" : d === "decline" ? "" : "ghost"}`}
            disabled={!!pending}
            onClick={() => onDecide(d)}
          >
            {pending === d && <Loader2 size={14} className="spin" />}
            {decisionLabels[d]}
          </button>
        ))}
      </div>
    </div>
  );
}

function AccountChip({ codex, subscriptionActive, onConnect }) {
  if (codex === undefined)
    return (
      <span className="acct mute">
        <Loader2 size={13} className="spin" /> Codex 확인 중
      </span>
    );
  if (!codex) return null;
  if (!codex.connected)
    return (
      <button type="button" className="acct warn" title={codex.error} onClick={onConnect}>
        <KeyRound size={13} /> {subscriptionActive ? "서버 Codex 다시 확인" : "데모 세션 연결"}
      </button>
    );
  const p = codex.limits?.primary;
  const s = codex.limits?.secondary;
  const title = [
    codex.email || "서버 Codex 구독",
    codex.plan && `플랜 ${codex.plan}`,
    p && `${p.windowMins ? Math.round(p.windowMins / 60) + "시간" : "단기"} 한도 ${Math.round(p.usedPercent)}% 사용`,
    s && `${s.windowMins ? Math.round(s.windowMins / 1440) + "일" : "장기"} 한도 ${Math.round(s.usedPercent)}% 사용`,
  ]
    .filter(Boolean)
    .join("\n");
  return (
    <span className="acct" title={title}>
      <span className="dot ok" />
      <span className="acct-name">{codex.email || "서버 Codex 구독"}</span>
      {p && (
        <span className="meter" aria-label={`사용량 ${Math.round(p.usedPercent)}%`}>
          <i style={{ width: `${Math.min(100, p.usedPercent)}%` }} />
        </span>
      )}
    </span>
  );
}

const checkHints = {
  retry: "자동으로 한 번 다시 시도했지만 해결되지 않았습니다. 잠시 후 다시 확인해 주세요.",
  approve: "개발 권한을 다시 승인하면 검사를 이어서 실행합니다.",
  demo: "데모 세션을 연결한 뒤 다시 확인해 주세요.",
  repair: "프로젝트 안에서 고칠 수 있는 문제입니다. Codex가 수정을 마치면 자동으로 다시 검사합니다.",
  operator: "서버 설치의 문제라 운영자 조치가 필요합니다.",
  report: "자동으로 해결할 수 없는 오류입니다. 진단 내용을 신고로 보낼 수 있습니다.",
};

/** Actions for a failed readiness check, chosen by the server's classification. */
function CheckActions({ result, busy, canRepair, onPrepare, onApprove, onDemo, onRepair, onReport }) {
  const remedy = result?.remedy;
  if (!remedy) return null;
  const report = remedy === "report" || remedy === "operator" || (remedy === "repair" && result.cyclesLeft === 0);
  return (
    <div className="check-actions">
      <p className="small">{checkHints[remedy]}</p>
      {report && !result.reportId && (
        <p className="small">
          오류 신고를 보내면 이 사이트의 지원 담당자가 프로젝트 진단을 받습니다. 오류 메시지와 로그에 비공개 파일명, 소스
          일부, 사용자 식별자가 포함될 수 있습니다.
        </p>
      )}
      <div className="check-buttons">
        {remedy === "repair" && (
          <button type="button" className="btn primary" disabled={busy || !canRepair} onClick={onRepair}>
            <Wrench size={13} /> Codex에게 수정 요청
          </button>
        )}
        {remedy === "approve" && (
          <button type="button" className="btn primary" disabled={busy} onClick={onApprove}>
            <KeyRound size={13} /> 개발 권한 다시 승인
          </button>
        )}
        {remedy === "demo" && (
          <button type="button" className="btn primary" disabled={busy} onClick={onDemo}>
            <KeyRound size={13} /> 데모 세션 연결
          </button>
        )}
        {remedy !== "approve" && (
          <button type="button" className="btn" disabled={busy} onClick={onPrepare}>
            <RotateCcw size={13} /> 다시 확인
          </button>
        )}
        {report &&
          (result.reportId ? (
            <span className="small mute">신고 접수됨 · {result.reportId.slice(0, 8)}</span>
          ) : (
            <button type="button" className="btn" disabled={busy} onClick={onReport}>
              <Send size={13} /> 오류 신고 보내기
            </button>
          ))}
      </div>
    </div>
  );
}

const suggestions = [
  { icon: Sparkles, text: "이 앱의 구조와 주요 화면을 설명해줘" },
  { icon: FilePen, text: "목록 화면에 검색과 필터를 추가해줘" },
  { icon: Terminal, text: "하네스 검사를 실행하고 실패하는 항목을 고쳐줘" },
  { icon: Rocket, text: "변경을 커밋하고 서버 빌드까지 진행해줘" },
];

export function App() {
  const siteName = useSiteName();
  const [{ home, access }, setSession] = useState({ home: null, access: "" });
  const [roomId, setRoomId] = useState(() => store.get("miy-codex-room"));
  const [viewThread, setViewThread] = useState(null);
  const [codex, setCodex] = useState(null);
  const [accountRetry, setAccountRetry] = useState(0);
  const [models, setModels] = useState({ list: [], model: null, effort: null });
  const [panel, setRawPanel] = useState(null);
  const fileGuard = useRef(null);
  const mayLeave = useCallback(() => !fileGuard.current || fileGuard.current(), []);
  const setPanel = useCallback(
    (next) => {
      if (mayLeave()) setRawPanel(next);
    },
    [mayLeave],
  );
  const [desktop, showDesktop] = useState(null);
  const [prefs, updatePrefs] = useDesktop(home?.viewer);
  const toggleSidebar = () => updatePrefs({ collapsed: !prefs.collapsed });
  const togglePin = (id) => {
    const pins = prefs.pins.includes(id) ? prefs.pins.filter((pin) => pin !== id) : [id, ...prefs.pins];
    updatePrefs({ pins });
  };
  const [selectedPlan, setSelectedPlan] = useState(null);
  const openPlan = useCallback((id) => {
    setSelectedPlan(id);
    setPanel("plans");
  }, []);
  const [fileTarget, setFileTarget] = useState(null);
  const [device, setDevice] = useState(null);
  const [dialog, setDialog] = useState(null);
  const [toasts, setToasts] = useState([]);
  const [draft, setDraft] = useState({ key: "", text: "" });
  const [pending, setPending] = useState("");
  const [sideOpen, setSideOpen] = useState(false);
  const [atBottom, setAtBottom] = useState(true);
  const [theme, toggleTheme] = useTheme();
  const scroller = useRef(null);
  const textarea = useRef(null);
  const submission = useRef(null);
  const [composeOptions, setComposeOptions] = useState({ key: "", mode: "execute", ids: [] });
  const [uploading, setUploading] = useState(false);
  const uploadLock = useRef(false);
  const uploadIds = useRef(new Map());
  const currentDraft = useRef("");
  const resumed = useRef(new Set());

  const notify = useCallback((text, tone = "bad") => {
    const id = Math.random();
    setToasts((t) => [...t.slice(-3), { id, text, tone }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), tone === "bad" ? 7000 : 3500);
  }, []);
  const setAccess = useCallback((access) => setSession({ home: null, access }), []);
  const onAuth = useCallback((e) => setAccess(e.message), [setAccess]);
  const signedIn = Boolean(home);
  useEffect(() => {
    if (!signedIn) return;
    let last = 0;
    const activity = (event) => {
      if (!event.isTrusted || document.hidden || Date.now() - last < 45000) return;
      last = Date.now();
      void fetch("/auth/activity", { method: "POST", credentials: "same-origin" })
        .then((r) => {
          if (r.status === 401) setAccess("login_required");
          if (r.status === 403) setAccess("access_denied");
        })
        .catch(() => undefined);
    };
    const events = ["pointerdown", "keydown", "wheel"];
    events.forEach((type) => window.addEventListener(type, activity, { passive: true }));
    return () => events.forEach((type) => window.removeEventListener(type, activity));
  }, [signedIn, setAccess]);
  const fail = useCallback(
    (e) => {
      if (authErrors.includes(e.message)) onAuth(e);
      else notify(e.message);
    },
    [notify, onAuth],
  );

  const refresh = useCallback(async () => {
    const h = await api("home");
    // Only a fresh navigation through sign-in can reopen a closed session.
    // A home poll started before revocation may still return a successful response.
    setSession((current) => current.access ? current : { home: h, access: "" });
    return h;
  }, []);

  useEffect(() => {
    // Only the initial home read can start a top-level SSO check. Background
    // requests must never navigate away from drafts, approvals or a live run.
    const url = new URL(window.location.href);
    const result = url.searchParams.get("login");
    if (result !== null) {
      url.searchParams.delete("login");
      history.replaceState(history.state, "", url);
    }
    refresh()
      .then((h) => {
        if (!h.rooms.some((r) => r.id === roomId)) setRoomId(h.rooms[0]?.id || "");
      })
      .catch((e) => {
        if (e.status === 401 && e.message === "login_required") {
          if (result === null && window.top === window.self) {
            window.location.replace("/auth/login?prompt=none");
            return;
          }
          if (result === "denied") return setAccess("access_denied");
          if (result === "failed") return setAccess("error:로그인 상태를 확인하지 못했습니다. 직접 로그인해 주세요.");
        }
        if (authErrors.includes(e.message)) onAuth(e);
        else setAccess("error:" + e.message);
      });
  }, []);
  useEffect(() => {
    if (!home) return;
    const t = setInterval(
      () =>
        refresh().catch((e) => {
          if (authErrors.includes(e.message)) onAuth(e);
        }),
      15000,
    );
    return () => clearInterval(t);
  }, [!!home]);

  useEffect(() => store.set("miy-codex-room", roomId), [roomId]);

  const room = home?.rooms.find((r) => r.id === roomId);
  const feed = useFeed(room?.id || "", viewThread, onAuth);
  const info = feed.info;
  const status = info.status || room?.status;
  const readonly = !!info.readonly;
  const waitingLabel = info.questions?.some((q) => q.blocking) ? "답변 대기" : "승인 대기";
  const blocks = useMemo(() => buildBlocks(feed.events, readonly ? null : feed.live), [feed.events, feed.live, readonly]);
  const activity = useActivity(home, roomId, info.viewing, status, feed.events.at(-1)?.at);
  const lastPrompt = useMemo(() => {
    const prior = feed.events.findLast((e) => e.kind === "user" && (typeof e.body === "string" || e.body?.text));
    return (typeof prior?.body === "string" ? prior.body : prior?.body.text) || "";
  }, [feed.events]);
  const outputs = useMemo(() => collectOutputs(blocks), [blocks]);
  const lastBlock = blocks.at(-1);
  const latestPlan = info.plans?.[0];
  const viewingActive = home?.viewer && feed.room === roomId && !readonly && (!viewThread || viewThread === info.viewing);
  const completedPlan =
    viewingActive &&
    feed.loaded &&
    !info.more &&
    status === "idle" &&
    lastBlock?.done?.body.status === "completed" &&
    latestPlan?.turn === lastBlock.turn
      ? latestPlan?.id
      : null;
  const openedPlans = useRef(new Set());
  useEffect(() => {
    if (!completedPlan || panel === "files") return;
    const key = ["miy-plan-reviewed", home.viewer, roomId, info.viewing, completedPlan].join("/");
    if (openedPlans.current.has(key)) return;
    openedPlans.current.add(key);
    try {
      if (sessionStorage.getItem(key)) return;
      sessionStorage.setItem(key, "1");
    } catch {}
    openPlan(completedPlan);
  }, [completedPlan, home?.viewer, roomId, info.viewing, openPlan]);

  // Room-scoped state resets.
  useEffect(() => {
    setRawPanel(null);
    setFileTarget(null);
    setCodex(null);
    setModels({ list: [], model: null, effort: null });

    submission.current = null;
    setSideOpen(false);
  }, [roomId]);
  const draftKey = home?.viewer && room && info.viewing ? ["miy-draft", home.viewer, room.id, info.viewing].join("/") : "";
  currentDraft.current = draftKey;
  const showFile = useCallback(
    (target) => {
      if (!mayLeave()) return;
      setFileTarget(target);
      setRawPanel("files");
    },
    [mayLeave],
  );

  useTurnActions({
    active: viewingActive,
    feed,
    key: draftKey,
    prefs,
    block: lastBlock,
    panel: panel || desktop || dialog || device,
    plan: completedPlan,
    outputs,
    preview: showFile,
  });
  useEffect(() => {
    setFileTarget(null);
    setRawPanel((p) => (p === "files" ? null : p));
    showDesktop(null);
  }, [draftKey]);
  const selectChat = (r, thread) => {
    if (!mayLeave()) return;
    setRawPanel(null);
    setFileTarget(null);
    setRoomId(r.id);
    setViewThread(thread === r.thread ? null : thread);
    setSideOpen(false);
  };
  const options = composeOptions.key === draftKey ? composeOptions : { key: draftKey, mode: "execute", ids: [] };
  const references = info.references || [];
  const updateOptions = (change) =>
    setComposeOptions((prior) => {
      const base = prior.key === draftKey ? prior : { key: draftKey, mode: "execute", ids: [] };
      const next = { ...base, ...change(base) };
      if (draftKey) {
        try {
          sessionStorage.setItem(draftKey + "/options", JSON.stringify(next));
        } catch {}
      }
      return next;
    });
  const text = draft.key === draftKey ? draft.text : "";
  useEffect(() => {
    let value = "";
    try {
      if (draftKey) value = sessionStorage.getItem(draftKey) || "";
      if (draftKey && roomId && info.thread === info.viewing) {
        const old = "miy-codex-draft:" + roomId;
        if (!value) value = localStorage.getItem(old) || "";
        if (value) sessionStorage.setItem(draftKey, value);
        localStorage.removeItem(old);
      }
    } catch {
      /* Browser storage may be disabled. */
    }
    let restored;
    try {
      restored = JSON.parse(sessionStorage.getItem(draftKey + "/options"));
    } catch {}
    setComposeOptions(
      restored?.key === draftKey && Array.isArray(restored.ids)
        ? restored
        : { key: draftKey, mode: info.mode || "execute", ids: [] },
    );
    setDraft({ key: draftKey, text: value });
    submission.current = null;
  }, [draftKey]);
  const setText = (value) => {
    if (!draftKey) return;
    setDraft({ key: draftKey, text: value });
    try {
      if (value) sessionStorage.setItem(draftKey, value);
      else sessionStorage.removeItem(draftKey);
    } catch {
      /* Keep the draft in this tab. */
    }
  };

  // Codex account and models once the workspace has a project.
  const sourceReady = status && !["new", "setup_failed"].includes(status);
  const progress = info.progress;
  useEffect(() => {
    if (!home || !roomId || !feed.loaded || !sourceReady || progress) return;
    let closed = false;
    setCodex(undefined);
    api("codexStatus", { room: roomId })
      .then(async (account) => {
        if (closed) return;
        setCodex(account);
        if (account.connected) {
          const m = await api("models", { room: roomId });
          if (!closed) setModels({ list: m.models, model: m.model, effort: m.effort });
        }
      })
      .catch((e) => {
        if (closed) return;
        setCodex((current) => (current?.connected ? current : { connected: false, error: e.message }));
        if (authErrors.includes(e.message)) onAuth(e);
      });
    return () => {
      closed = true;
    };
  }, [!!home, home?.subscriptionActive, roomId, feed.loaded, sourceReady, !!progress, accountRetry]);

  // Reload the controller once for a conversation interrupted by a restart.
  useEffect(() => {
    if (status === "interrupted" && info.thread && !readonly && !resumed.current.has(roomId)) {
      resumed.current.add(roomId);
      api("resume", { room: roomId }).catch(() => {});
    }
  }, [status, info.thread, readonly, roomId]);

  // Sidebar state follows the end of a turn or a workspace task.
  const prevStatus = useRef(null);
  useEffect(() => {
    const prior = prevStatus.current;
    prevStatus.current = { roomId, status, progress: !!progress };
    if (prior?.roomId === roomId && prior.status && (prior.status !== status || (prior.progress && !progress))) {
      refresh().catch((e) => {
        if (authErrors.includes(e.message)) onAuth(e);
      });
    }
  }, [roomId, status, !!progress]);

  // Scroll management: stick to the bottom while the user is there.
  useEffect(() => {
    const el = scroller.current;
    if (el && atBottom) el.scrollTop = el.scrollHeight;
  }, [feed.events, feed.live, info.approval, atBottom]);
  useEffect(() => setAtBottom(true), [roomId, viewThread]);
  const onScroll = () => {
    const el = scroller.current;
    if (el) setAtBottom(el.scrollHeight - el.scrollTop - el.clientHeight < 80);
  };

  const run = useCallback(
    (action, input = {}) => {
      const target = ["send", "interrupt", "approve", "answerQuestion"].includes(action)
        ? { expectedThread: info.viewing || info.thread, expectedTurn: info.activeTurn || null }
        : {};
      return api(action, { room: roomId, ...target, ...input });
    },
    [roomId, info.viewing, info.thread, info.activeTurn],
  );
  const act = async (label, fn) => {
    if (pending) return;
    setPending(label);
    try {
      return await fn();
    } catch (e) {
      fail(e);
    } finally {
      setPending("");
    }
  };

  const connectMiy = () =>
    act("miy", async () => {
      const flow = await api("miyLogin");
      setDevice(flow);
    });
  const toggleFiles = () => (panel === "files" ? setPanel(null) : showFile(null));
  useShortcuts({
    active: !!home && !dialog && !device,
    toggle: toggleSidebar,
    show: showDesktop,
    files: room && sourceReady ? toggleFiles : null,
    clear: activity.clear,
    pin: info.viewing ? () => togglePin(roomId + "/" + info.viewing) : null,
  });
  const connectCodex = () => setDialog({ type: "demo" });
  const currentModel =
    models.list.find((m) => m.id === models.model) || models.list.find((m) => m.default) || models.list[0];
  const currentEffort = currentModel?.efforts.some((e) => e.id === models.effort)
    ? models.effort
    : currentModel?.defaultEffort;
  const runningTurn = ["running", "waiting", "starting"].includes(status);
  const effectiveMode = runningTurn ? info.mode || "execute" : options.mode;
  const revisionBase = options.mode === "plan" && info.plans?.find((p) => p.id === options.baseId);
  const inheritedIds = !runningTurn && effectiveMode === "plan" && !revisionBase ? info.planRefs || [] : [];
  const selectedIds = [...new Set([...inheritedIds, ...options.ids])].filter((id) => !options.excluded?.includes(id));
  const selectReference = (id) => {
    if (selectedIds.includes(id)) {
      updateOptions((o) => ({ ids: o.ids.filter((k) => k !== id), excluded: [...new Set([...(o.excluded || []), id])] }));
    } else if (selectedIds.length < 20) {
      updateOptions((o) => ({ ids: [...new Set([...o.ids, id])], excluded: (o.excluded || []).filter((k) => k !== id) }));
    } else fail(new Error("메시지당 참조 파일은 20개까지입니다."));
  };
  const upload = async (files, attach, restoreId = null) => {
    if (uploadLock.current) return;
    uploadLock.current = true;
    setUploading(true);
    try {
      if (attach && files.length + selectedIds.length > 20) throw new Error("메시지당 참조 파일은 20개까지입니다.");
      for (const file of files) {
        const retryKey =
          "miy-draft/" +
          home.viewer +
          "/" +
          roomId +
          "/upload/" +
          JSON.stringify([file.name, file.size, file.lastModified, restoreId]);
        let retryId = uploadIds.current.get(retryKey);
        try {
          retryId ||= sessionStorage.getItem(retryKey);
        } catch {}
        const id = restoreId || retryId || crypto.randomUUID();
        try {
          sessionStorage.setItem(retryKey, id);
        } catch {}
        uploadIds.current.set(retryKey, id);
        await uploadFile(roomId, file, id);
        uploadIds.current.delete(retryKey);
        try {
          sessionStorage.removeItem(retryKey);
        } catch {}
        if (currentDraft.current !== draftKey) return;
        if (attach) updateOptions((o) => ({ ids: [...new Set([...o.ids, id])] }));
      }
      return true;
    } catch (e) {
      fail(e);
    } finally {
      uploadLock.current = false;
      setUploading(false);
    }
  };

  const send = (revision = null) =>
    act("send", async () => {
      const value = revision ? "" : text.trim();
      if (!value && !selectedIds.length && !revision) return;
      const payload = {
        text: value,
        mode: revision ? "execute" : effectiveMode,
        attachmentIds: revision ? [] : selectedIds,
      };
      if (revision) payload.planRevisionId = revision.id;
      else if (revisionBase) payload.planRevisionId = revisionBase.id;
      if (currentModel) {
        payload.model = currentModel.id;
        if (currentEffort) payload.effort = currentEffort;
      }
      const signature = JSON.stringify([info.viewing, payload]);
      const pendingKey = draftKey + "/submission";
      if (!submission.current) {
        try {
          submission.current = JSON.parse(sessionStorage.getItem(pendingKey));
        } catch {}
      }
      if (submission.current?.signature !== signature) {
        submission.current = { signature, nonce: crypto.randomUUID(), expectedTurn: info.activeTurn || null };
        try {
          sessionStorage.setItem(pendingKey, JSON.stringify(submission.current));
        } catch {}
      }
      await run("send", { ...payload, nonce: submission.current.nonce, expectedTurn: submission.current.expectedTurn });
      try {
        sessionStorage.removeItem(pendingKey);
      } catch {}
      if (currentDraft.current === draftKey) {
        submission.current = null;
        if (revision) setPanel(null);
        else setText("");
        updateOptions((o) => ({ ids: revision ? o.ids : [], mode: payload.mode, baseId: null, excluded: [] }));
        setAtBottom(true);
      }
    });

  // The server writes the instruction from its own record of the failed check.
  const repair = () =>
    act("repair", async () => {
      const payload = {
        text: "준비 검사 오류를 수정해 주세요.",
        mode: "execute",
        attachmentIds: [],
        repair: true,
        nonce: crypto.randomUUID(),
      };
      if (currentModel) {
        payload.model = currentModel.id;
        if (currentEffort) payload.effort = currentEffort;
      }
      await run("send", payload);
      setAtBottom(true);
    });
  const reportCheck = () =>
    act("report", async () => {
      const receipt = await run("reportCheck");
      notify(`오류 신고를 접수했습니다 (${receipt.id.slice(0, 8)}).`, "ok");
    });

  const revisePlan = (plan) => {
    updateOptions(() => ({ mode: "plan", baseId: plan.id, ids: plan.refs, excluded: [] }));
    setPanel(null);
    textarea.current?.focus();
  };

  const newChat = () =>
    mayLeave() &&
    act("newChat", async () => {
      await run("newChat");
      setViewThread(null);
      await refresh();
      textarea.current?.focus();
    });
  const openChat = (thread) =>
    mayLeave() &&
    act("openChat", async () => {
      await run("openChat", { thread });
      setViewThread(null);
      await refresh();
    });

  const addToDraft = (note) => {
    setText((text ? text + "\n\n" : "") + note);
    textarea.current?.focus();
  };

  if (!home) return <Login access={access} />;

  const prepared =
    sourceReady && !!info.thread && !["configured", "registration_pending", "registration_rejected"].includes(status);
  const ready = prepared && codex?.connected;
  // A check that failed inside the project keeps the conversation open for its repair.
  const repairable = sourceReady && status === "configured" && info.setupResult?.remedy === "repair";
  const busyRun = ["running", "starting", "waiting"].includes(status);
  const hasUser = feed.events.some((e) => e.kind === "user");
  const disabledReason = !room
    ? "작업공간을 선택하세요"
    : progress
      ? `${progress.label} 진행 중…`
      : !sourceReady
        ? "작업공간 준비가 끝나면 대화할 수 있습니다"
        : codex && !codex.connected
          ? "Codex 계정을 연결해 주세요"
          : !prepared && !repairable
            ? "프로젝트 CLI·MCP 확인을 먼저 실행해 주세요"
            : "";
  const chat = room && chatsOf(room).find((c) => c.thread === (viewThread || room.thread));
  const selectModel = (id) => {
    const m = models.list.find((x) => x.id === id);
    const effort = m?.efforts.some((e) => e.id === models.effort) ? models.effort : m?.defaultEffort || null;
    setModels({ ...models, model: id, effort });
  };

  return (
    <div
      className={["app", panel && "with-panel", sideOpen && "side-open", prefs.collapsed && "compact-nav"]
        .filter(Boolean)
        .join(" ")}
      onClick={(e) => {
        if (!room || e.defaultPrevented) return;
        const button = e.target.closest(
          "[data-open-file],[data-html-preview],[data-code-source],[data-open-table],[data-resource-event],[data-open-answer]",
        );
        if (!button) return;
        const target = previewAction(button, outputs, feed.events, fileTarget);
        if (target) showFile(target);
      }}
    >
      <Sidebar
        home={home}
        roomId={roomId}
        viewing={viewThread}
        theme={theme}
        onTheme={toggleTheme}
        prefs={prefs}
        activity={activity.items}
        showActivity={() => showDesktop("activity")}
        togglePin={togglePin}
        settings={() => showDesktop("settings")}
        onSelectRoom={(id) =>
          selectChat(
            home.rooms.find((r) => r.id === id),
            null,
          )
        }
        onSelectChat={selectChat}
        onNewWorkspace={() => {
          setSideOpen(false);
          setDialog({ type: "new" });
        }}
        onNewChat={newChat}
        canNewChat={!!room && !busyRun && prepared && !progress && !pending}
        onConnectMiy={() => setDialog({ type: "miy" })}
        onDemo={connectCodex}
        onLogout={() =>
          act("logout", async () => {
            const r = await fetch("/auth/logout", { method: "POST" });
            if (!r.ok) throw new Error("로그아웃에 실패했습니다. 다시 시도해 주세요.");
            try {
              for (const key of Object.keys(sessionStorage)) {
                if (key.startsWith("miy-draft/") || key.startsWith("miy-file-draft/")) sessionStorage.removeItem(key);
              }
              for (const key of Object.keys(localStorage)) {
                if (key.startsWith("miy-codex-draft:") || key === "miy-codex-room") localStorage.removeItem(key);
              }
            } catch {
              /* The server session is already closed. */
            }
            location.replace("/?login=signed-out");
          })
        }
      />
      <div className="scrim" onClick={() => setSideOpen(false)} />
      <main className="main">
        <header className="top">
          <div className="workspace-tools">
            <button
              type="button"
              className="icon-btn side-toggle"
              title={prefs.collapsed ? "사이드바 펼치기" : "사이드바 접기"}
              aria-label={prefs.collapsed ? "사이드바 펼치기" : "사이드바 접기"}
              onClick={toggleSidebar}
            >
              {prefs.collapsed ? <PanelLeftOpen size={17} /> : <PanelLeftClose size={17} />}
            </button>
            <button
              type="button"
              className="icon-btn"
              title="대화와 명령 검색 (Ctrl / ⌘ K)"
              aria-label="대화와 명령 검색"
              onClick={() => showDesktop("palette")}
            >
              <Search size={17} />
            </button>
          </div>
          <button type="button" className="icon-btn mobile-only" onClick={() => setSideOpen(true)} aria-label="메뉴">
            <MenuIcon size={18} />
          </button>
          {room ? (
            <div className="title">
              <h1>{room.name}</h1>
              <div className="sub">
                <code>{room.app}</code>
                <span className="sep">/</span>
                <span className="chat-name">{chat?.title || "새 대화"}</span>
                {readonly && <span className="pill">지난 대화</span>}
              </div>
            </div>
          ) : (
            <div className="title">
              <h1>Codex 개발 콘솔</h1>
            </div>
          )}
          <span className="spacer" />
          {room && sourceReady && (
            <AccountChip
              codex={codex}
              subscriptionActive={home.subscriptionActive}
              onConnect={home.subscriptionActive ? () => setAccountRetry((n) => n + 1) : connectCodex}
            />
          )}
          {room && sourceReady && (
            <>
              <button className={`tool-btn ${panel === "files" ? "on" : ""}`} title="작업공간 파일" onClick={toggleFiles}>
                <FolderOpen size={15} />
                <span>파일</span>
              </button>
              <button
                type="button"
                className={`tool-btn ${panel === "plans" ? "on" : ""}`}
                title="대화 계획"
                onClick={() => (panel === "plans" ? setPanel(null) : openPlan(null))}
              >
                <ListChecks size={15} />
                <span>계획</span>
              </button>
              <button
                type="button"
                className={`tool-btn ${panel === "changes" ? "on" : ""}`}
                onClick={() => setPanel(panel === "changes" ? null : "changes")}
                title="변경사항"
              >
                <GitCompare size={15} />
                <span>변경사항</span>
              </button>
              <button
                type="button"
                className={`tool-btn ${panel === "publish" ? "on" : ""}`}
                onClick={() => setPanel(panel === "publish" ? null : "publish")}
                title="dev 게시"
              >
                <Rocket size={15} />
                <span>게시</span>
              </button>
            </>
          )}
          {room && (
            <Menu
              icon={MoreHorizontal}
              label=""
              title="작업공간 메뉴"
              align="right"
              value={null}
              items={[
                { id: "preview", label: "개발 프리뷰", icon: Monitor, disabled: !prepared },
                { id: "newChat", label: "새 대화", icon: MessageSquarePlus, disabled: busyRun || !prepared || !!progress },
                {
                  id: "prepare",
                  label: "CLI·MCP 다시 확인",
                  description: "dev 위임을 다시 발급하고 프로젝트 도구를 확인합니다",
                  icon: Plug,
                  disabled: busyRun || !sourceReady || status === "registration_rejected" || !!progress,
                },
                ...(status === "setup_failed" || status === "new"
                  ? [{ id: "retry", label: "작업공간 준비 다시 시도", icon: RotateCcw, disabled: !!progress }]
                  : []),
              ]}
              onChange={(id) => {
                if (id === "preview") setPanel("preview");
                if (id === "newChat") newChat();
                if (id === "prepare") act("prepare", () => run("prepare"));
                if (id === "retry") act("retry", () => run("retrySetup"));
              }}
            />
          )}
        </header>
        {room && viewingActive && (
          <WorkspaceStatus
            key={roomId + "/" + info.viewing + "/" + (info.activeTurn || "")}
            status={status}
            info={info}
            block={lastBlock}
            waitingLabel={waitingLabel}
          />
        )}
        {feed.offline && (
          <div className="banner warn">
            <WifiOff size={14} /> 서버와 연결이 불안정합니다. 다시 연결하는 중…
          </div>
        )}
        {home.host?.issues?.length > 0 && (
          <div className={`banner ${home.host.state === "fail" ? "warn" : "info"}`} role="status">
            <AlertTriangle size={14} />
            <span>
              {home.host.state === "fail" ? "운영자 조치 필요" : "운영 알림"}:{" "}
              {home.host.issues.map((issue) => issue.text).join(" ")}
            </span>
          </div>
        )}
        <div className="scroller" ref={scroller} onScroll={onScroll}>
          <div className="column">
            {!room ? (
              <Welcome home={home} onNew={() => setDialog({ type: "new" })} onConnectMiy={connectMiy} />
            ) : !feed.loaded ? (
              <div className="loading-thread">
                <Loader2 size={18} className="spin" />
              </div>
            ) : (
              <>
                {readonly && (
                  <div className="banner info inline">
                    <History size={14} /> 지난 대화를 보고 있습니다. 이어서 작업하려면 아래에서 이 대화로 전환하세요.
                  </div>
                )}
                {!readonly && !hasUser && (
                  <div className="hero">
                    <div className="hero-mark">
                      <Logo />
                    </div>
                    <h2>{ready ? `${room.name}에서 무엇을 만들까요?` : `${room.name} 작업공간`}</h2>
                    <p className="mute">
                      Codex가 이 앱의 지침·프로젝트 CLI·MCP로 코드를 수정하고 검사·커밋·서버 빌드까지 진행합니다. 게시는 직접
                      검토한 뒤에 합니다.
                    </p>
                  </div>
                )}
                {!readonly && !progress && (info.setupError || info.setupResult?.level === "success") && (
                  <div
                    className={`banner ${info.setupError ? "warn" : "info"} inline`}
                    role={info.setupError ? "alert" : "status"}
                  >
                    {info.setupError ? <AlertTriangle size={14} /> : <CheckCircle2 size={14} />}
                    <div className="banner-body">
                      <span>
                        {info.setupError || "프로젝트 CLI·MCP 연결 확인 완료"}
                        {info.setupResult?.at && (
                          <>
                            {" "}
                            · 마지막 확인{" "}
                            <time dateTime={new Date(info.setupResult.at).toISOString()}>
                              {new Date(info.setupResult.at).toLocaleString("ko-KR")}
                            </time>
                          </>
                        )}
                      </span>
                      {info.setupError && (
                        <CheckActions
                          result={info.setupResult}
                          busy={!!pending || busyRun}
                          canRepair={!!codex?.connected && home.miyConnected}
                          onPrepare={() => act("prepare", () => run("prepare"))}
                          onApprove={connectMiy}
                          onDemo={connectCodex}
                          onRepair={repair}
                          onReport={reportCheck}
                        />
                      )}
                    </div>
                  </div>
                )}
                {!readonly && !ready && (
                  <Readiness
                    room={room}
                    info={info}
                    home={home}
                    codex={codex}
                    prepared={prepared}
                    onConnectMiy={connectMiy}
                    onConnectCodex={connectCodex}
                    onRetrySetup={(previous) =>
                      act("retry", () => run("retrySetup", previous ? { previousAppInstanceId: previous } : {}))
                    }
                    onPrepare={() => act("prepare", () => run("prepare"))}
                  />
                )}
                {!readonly && ready && !hasUser && (
                  <div className="suggestions">
                    {suggestions.map((s) => (
                      <button
                        type="button"
                        key={s.text}
                        className="suggestion"
                        onClick={() => {
                          setText(s.text);
                          textarea.current?.focus();
                        }}
                      >
                        <s.icon size={15} />
                        <span>{s.text}</span>
                      </button>
                    ))}
                  </div>
                )}
                <WorkspaceRoom.Provider value={room.id}>
                  <ReferenceContext.Provider value={{ room: roomId, files: references }}>
                    <Thread
                      blocks={blocks}
                      status={status}
                      waitingLabel={waitingLabel}
                      plans={info.plans}
                      openPlan={openPlan}
                    />
                  </ReferenceContext.Provider>
                </WorkspaceRoom.Provider>
              </>
            )}
          </div>
        </div>
        {room && (
          <div className="dock">
            <div className="column">
              {!atBottom && (
                <button type="button" className="jump" onClick={() => setAtBottom(true)} aria-label="최신 메시지로 이동">
                  <ArrowDown size={15} />
                </button>
              )}
              {!readonly &&
                info.questions?.map((q) => (
                  <QuestionCard
                    key={q.key}
                    request={q}
                    pending={!!pending}
                    reply={(answers) => act("answerQuestion", () => run("answerQuestion", { key: q.key, answers }))}
                  />
                ))}
              {!readonly && info.approval && (
                <ApprovalCard
                  approval={info.approval}
                  live={feed.live}
                  pending={pending.startsWith("approve:") ? pending.slice(8) : ""}
                  onDecide={(decision) =>
                    act("approve:" + decision, () => run("approve", { key: info.approval.key, decision }))
                  }
                />
              )}
              {readonly ? (
                <div className="readonly-bar">
                  <History size={15} />
                  <span>지난 대화 · 읽기 전용</span>
                  <span className="spacer" />
                  <button type="button" className="btn ghost" onClick={() => setViewThread(null)}>
                    현재 대화로
                  </button>
                  <button
                    type="button"
                    className="btn primary"
                    disabled={busyRun || !!pending || !!progress}
                    onClick={() => openChat(viewThread)}
                  >
                    {pending === "openChat" && <Loader2 size={14} className="spin" />}이 대화 이어가기
                  </button>
                </div>
              ) : (
                <Composer
                  lastPrompt={lastPrompt}
                  value={text}
                  onChange={setText}
                  onSubmit={() => send()}
                  mode={effectiveMode}
                  revisionVersion={revisionBase?.version}
                  onMode={(mode) => updateOptions(() => ({ mode, baseId: null }))}
                  selected={selectedIds.map((id) => ({
                    id,
                    name: references.find((f) => f.id === id)?.name || "참조 파일",
                  }))}
                  onRemove={selectReference}
                  onAttach={() => setPanel("attach")}
                  onDropFiles={(files) => upload(files, true)}
                  onInterrupt={() => act("interrupt", () => run("interrupt"))}
                  status={status}
                  disabledReason={
                    revisionBase && runningTurn ? "현재 작업이 끝나면 계획을 수정할 수 있습니다" : disabledReason
                  }
                  models={models.list}
                  current={currentModel}
                  effort={currentEffort}
                  onModel={selectModel}
                  onEffort={(effort) => setModels({ ...models, effort })}
                  usage={info.usage}
                  sending={pending === "send" || uploading}
                  textareaRef={textarea}
                />
              )}
            </div>
          </div>
        )}
      </main>
      {desktop && (
        <DesktopDialog
          activity={activity}
          kind={desktop}
          go={showDesktop}
          close={() => showDesktop(null)}
          home={home}
          prefs={prefs}
          update={updatePrefs}
          select={selectChat}
          current={info.viewing}
          theme={toggleTheme}
          toggle={toggleSidebar}
          files={room && sourceReady ? () => showFile(null) : null}
          plans={() => openPlan(null)}
        />
      )}
      {draftKey && !readonly && home.subscriptionActive && <QuoteSelection key={draftKey} add={addToDraft} />}
      {panel === "files" && room && (
        <React.Suspense fallback={<aside className="drawer">파일 열기…</aside>}>
          <ArtifactViewer
            key={draftKey || roomId}
            outputs={outputs.files}
            guard={fileGuard}
            room={roomId}
            onReferences={() => setPanel("references")}
            appId={room.app}
            viewer={home.viewer}
            target={fileTarget}
            onTarget={setFileTarget}
            close={() => setRawPanel(null)}
            thread={info.viewing || info.thread}
            writable={!readonly && home.subscriptionActive && !!info.thread}
            annotate={addToDraft}
            attaching={uploading || pending === "send"}
            attachDraft={async (file) => {
              if (!(await upload([file], true))) return false;
              notify("편집본을 첨부했습니다. 입력 내용을 확인한 후 전송하세요.", "ok");
              textarea.current?.focus();
              return true;
            }}
          />
        </React.Suspense>
      )}
      {["references", "attach"].includes(panel) && room && (
        <ReferencePanel
          room={roomId}
          files={references}
          selected={selectedIds}
          select={selectReference}
          choose={panel === "attach" && !readonly}
          upload={upload}
          uploading={uploading}
          busy={busyRun || !!pending}
          remove={(id) =>
            act("removeReference", async () => {
              await run("removeReference", { id });
              updateOptions((o) => ({ ids: o.ids.filter((k) => k !== id) }));
            })
          }
          close={() => setPanel(null)}
        />
      )}
      {panel === "plans" && room && (
        <PlansPanel
          key={roomId + "/" + info.viewing}
          room={roomId}
          thread={info.viewing}
          plans={info.plans || []}
          selected={selectedPlan}
          select={setSelectedPlan}
          files={references}
          execute={send}
          revise={revisePlan}
          waitingLabel={readonly ? undefined : waitingLabel}
          disabled={busyRun || !!pending || readonly || !ready || !!progress}
          manage={() => setPanel("references")}
          close={() => setPanel(null)}
        />
      )}
      {panel === "changes" && room && <ChangesPanel key={roomId} run={run} onClose={() => setPanel(null)} onError={fail} />}
      {panel === "preview" && room && (
        <PreviewPanel key={roomId} run={run} preview={info.preview} onClose={() => setPanel(null)} onError={fail} />
      )}
      {panel === "publish" && room && (
        <PublishPanel key={roomId} run={run} hasJob={!!info.job} onClose={() => setPanel(null)} onError={fail} />
      )}
      {dialog?.type === "new" && (
        <NewWorkspaceDialog
          hidden={!!device}
          miyConnected={home.miyConnected}
          onConnectMiy={connectMiy}
          onClose={() => setDialog(null)}
          lookup={(app) => api("sources", { app })}
          listApps={() => api("sourceApps", {})}
          onCreate={async (data) => {
            const r = await api("create", data);
            await refresh();
            setDialog(null);
            setViewThread(null);
            setRoomId(r.id);
            notify("작업공간을 준비하고 있습니다.", "ok");
          }}
        />
      )}
      {dialog?.type === "miy" && !device && (
        <Modal title={`${siteName} 앱 개발 권한`} onClose={() => setDialog(null)}>
          <p>{home.viewerName} 계정으로 앱 소스와 빌드에 접근합니다.</p>
          <button className="btn primary" disabled={!!pending} onClick={connectMiy}>
            {home.miyConnected ? "다시 승인" : "개발 권한 승인"}
          </button>
          {(home.miyState !== "unlinked" || home.miyPending) && (
            <button
              className="btn"
              disabled={!!pending}
              onClick={() =>
                act("unlink", async () => {
                  await api("miyDisconnect");
                  await refresh();
                  setDialog(null);
                })
              }
            >
              MIY CLI 연결 해제
            </button>
          )}
        </Modal>
      )}
      {device && (
        <DeviceDialog
          flow={device}
          onClose={() => setDevice(null)}
          poll={() => api("miyPoll", { login: device.loginId })}
          onDone={() => {
            setDevice(null);
            if (dialog?.type === "miy") setDialog(null);
            const recheck = room && !readonly && !progress && info.setupResult?.remedy === "approve";
            refresh()
              .then(() => recheck && run("prepare"))
              .catch(fail);
            notify(`${siteName} 앱 개발 권한을 연결했습니다.`, "ok");
          }}
        />
      )}
      {dialog?.type === "demo" && <DemoDialog home={home} request={api} refresh={refresh} onClose={() => setDialog(null)} />}
    </div>
  );
}

function Welcome({ home, onNew, onConnectMiy }) {
  const siteName = useSiteName();
  return (
    <div className="welcome">
      <div className="hero">
        <div className="hero-mark">
          <Logo />
        </div>
        <h2>Codex로 업무 앱을 만들어 보세요</h2>
        <p className="mute">
          작업공간마다 격리된 프로젝트와 Codex 세션이 준비됩니다. 대화는 서버에 저장되어 언제든 이어갈 수 있습니다.
        </p>
      </div>
      <ol className="welcome-steps">
        <li className={home.miyConnected ? "done" : ""}>
          <span className="step-no">{home.miyConnected ? <CheckCircle2 size={16} /> : 1}</span>
          <div>
            <b>{siteName} 앱 개발 권한 승인</b>
            <p className="small mute">웹에 로그인한 {siteName} 계정으로 CLI를 승인합니다.</p>
          </div>
          {!home.miyConnected && (
            <button type="button" className="btn" onClick={onConnectMiy}>
              연결
            </button>
          )}
        </li>
        <li>
          <span className="step-no">2</span>
          <div>
            <b>작업공간 만들기</b>
            <p className="small mute">새 업무 앱을 시작하거나 설치된 릴리스 소스를 복원합니다.</p>
          </div>
          <button type="button" className="btn primary" onClick={onNew} disabled={!home.miyConnected}>
            새 작업공간
          </button>
        </li>
        <li>
          <span className="step-no">3</span>
          <div>
            <b>Codex와 개발하고 dev에 게시</b>
            <p className="small mute">변경을 검토한 뒤 직접 dev에 게시합니다.</p>
          </div>
        </li>
      </ol>
    </div>
  );
}

function Login({ access }) {
  const siteName = useSiteName();
  if (!access) {
    return (
      <main className="login">
        <p className="mute" role="status">
          <Loader2 size={16} className="spin" aria-hidden /> {siteName} 로그인 확인 중
        </p>
      </main>
    );
  }
  const denied = access === "access_denied";
  const error = access.startsWith("error:") ? access.slice(6) : "";
  return (
    <main className="login">
      <div className="login-card">
        <CodexBrand fallback={<Logo />} />
        <h1>Codex 개발 콘솔</h1>
        {!denied && !error && <SiteWelcome />}
        <p className="mute">
          {denied
            ? "이 계정에는 콘솔 사용 권한이 없습니다. 관리자에게 허용을 요청하세요."
            : error || `${siteName} 계정으로 로그인해 내 업무 앱 개발을 이어가세요.`}
        </p>
        <a className="btn primary lg" href="/auth/login">
          {siteName} 계정으로 로그인
        </a>
        <ul className="login-points">
          <li>
            <Sparkles size={14} /> 실시간 추론·명령·파일 변경 스트리밍
          </li>
          <li>
            <History size={14} /> 작업공간별 대화 기록과 이어가기
          </li>
          <li>
            <Rocket size={14} /> 검토 후 dev 게시
          </li>
        </ul>
      </div>
    </main>
  );
}

export { ChevronDown };
