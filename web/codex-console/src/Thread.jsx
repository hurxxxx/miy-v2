import React, { memo, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Brain,
  PanelsTopLeft,
  Check,
  ChevronRight,
  CircleDashed,
  Copy,
  FilePen,
  Globe,
  Image as ImageIcon,
  Layers,
  ListChecks,
  Loader2,
  Plug,
  ScanEye,
  Terminal,
  X,
  CheckCircle2,
  Circle,
  CornerDownRight,
} from "lucide-react";
import { ReferenceLinks } from "./Planning.jsx";
import AnswerLinks from "./AnswerLinks.jsx";
import { filesForTurn } from "./outputs.js";
import { FileCard } from "./FileCard.jsx";
import { Markdown } from "./Markdown.jsx";
import { DiffList, DiffStat } from "./Diff.jsx";
import {
  changeDiff,
  clock,
  commandLabel,
  diffStats,
  duration,
  parseDiff,
  reasoningTitle,
  shellCommand,
  stripAnsi,
  tokens,
} from "./format.js";

const WORK = new Set([
  "reasoning",
  "command",
  "fileChange",
  "tool",
  "webSearch",
  "plan",
  "image",
  "compaction",
  "review",
  "activity",
  "generation",
]);

/** Group conversation events and live items into user messages and Codex turns. */
export function buildBlocks(events, live) {
  const blocks = [];
  const turns = new Map();
  let group = null;
  const open = (turn) => {
    group = { type: "turn", key: "turn-" + (turn || blocks.length), turn, items: [], answers: [], done: null };
    if (turn) turns.set(turn, group);
    blocks.push(group);
    return group;
  };
  for (const e of events) {
    if (e.kind === "status") continue;
    const body = typeof e.body === "string" ? { text: e.body } : e.body || {};
    const entry = { ...e, body };
    if (e.kind === "user" && !body.steer) {
      group = null;
      blocks.push({ type: "user", key: "e" + e.id, event: entry });
    } else if (e.kind === "questionAnswer") {
      const g = turns.get(e.turn) || open(e.turn);
      g.answers.push(entry);
    } else if (e.kind === "turn") {
      const g = group && (!group.turn || group.turn === e.turn) ? group : open(e.turn);
      g.turn = e.turn;
      turns.set(e.turn, g);
      g.done = entry;
      group = null;
    } else {
      const g = group && (!e.turn || !group.turn || group.turn === e.turn) ? group : open(e.turn);
      if (e.turn) {
        g.turn = e.turn;
        turns.set(e.turn, g);
      }
      g.items.push(entry);
    }
  }
  if (live) {
    const g = group && (!group.turn || group.turn === live.turn) && !group.done ? group : open(live.turn);
    g.turn = live.turn;
    g.live = live;
    for (const id of live.order) {
      const item = live.items[id];
      if (item) g.items.push({ ...item, liveItem: true, key: "live-" + id });
    }
  }
  return blocks;
}

function finalIndex(items, finished) {
  for (let i = items.length - 1; i >= 0; i--) {
    const it = items[i];
    if (it.kind !== "assistant") continue;
    if (it.body.phase === "final_answer") return i;
    if (it.body.phase === "commentary") continue;
    if (finished || it.liveItem) return i;
  }
  return -1;
}

function Spin({ size = 14 }) {
  return <Loader2 size={size} className="spin" />;
}

function Row({ icon: Icon, verb, detail, state, meta, children, defaultOpen = false, mono = false, live = false }) {
  const [open, setOpen] = useState(defaultOpen);
  const expandable = !!children;
  return (
    <div className={`row ${open ? "open" : ""} ${state || ""}`}>
      <button
        type="button"
        className="row-head"
        onClick={() => expandable && setOpen(!open)}
        aria-expanded={expandable ? open : undefined}
        disabled={!expandable}
      >
        <span className="row-icon">{live ? <Spin /> : <Icon size={14} />}</span>
        <span className={`row-verb ${live ? "shimmer" : ""}`}>{verb}</span>
        {detail && <span className={`row-detail ${mono ? "mono" : ""}`}>{detail}</span>}
        <span className="row-meta">{meta}</span>
        {expandable && <ChevronRight size={14} className="chev" />}
      </button>
      {open && expandable && <div className="row-body">{children}</div>}
    </div>
  );
}

function Reasoning({ item, running }) {
  const b = item.body;
  const live = item.liveItem && running;
  const title = reasoningTitle(b);
  const parts = (b.summary || []).filter((s) => s.trim());
  // The heading is already in the row; keep only the explanation below it.
  const text = (parts.length ? parts : b.content || [])
    .map((s) => (title ? s.replace(`**${title}**`, "").trim() : s))
    .filter(Boolean)
    .join("\n\n");
  const took = b.completedAtMs && b.startedAtMs ? duration(b.completedAtMs - b.startedAtMs) : "";
  return (
    <Row
      icon={Brain}
      verb={live ? "생각 중" : took ? `${took} 동안 생각` : "생각"}
      detail={title}
      live={live}
      defaultOpen={live}
      state="reasoning"
    >
      {text ? (
        <Markdown className="thought" text={text} streaming={live} />
      ) : (
        <p className="mute small">요약이 제공되지 않았습니다.</p>
      )}
    </Row>
  );
}

function Status({ status, exitCode }) {
  if (status === "inProgress") return <Spin size={13} />;
  if (status === "declined") return <span className="pill warn">거절됨</span>;
  if (status === "failed" || (exitCode != null && exitCode !== 0))
    return <span className="pill bad">{exitCode != null ? `종료 ${exitCode}` : "실패"}</span>;
  return <Check size={13} className="ok-icon" />;
}

function Command({ item, running }) {
  const b = item.body;
  const { verb, detail } = commandLabel(b);
  const live = item.liveItem && running && (b.status === "inProgress" || b.status == null);
  const output = stripAnsi(b.output || "");
  return (
    <Row
      icon={Terminal}
      verb={verb}
      detail={detail}
      mono={verb === "실행"}
      live={live}
      defaultOpen={live}
      state={b.status === "failed" || (b.exitCode != null && b.exitCode !== 0) ? "failed" : ""}
      meta={
        <>
          {b.durationMs != null && <span>{duration(b.durationMs)}</span>}
          {!live && <Status status={b.status} exitCode={b.exitCode} />}
        </>
      }
    >
      <div className="term">
        <div className="term-cmd">
          <span className="prompt">$</span>
          <code>{shellCommand(b.command)}</code>
          <CopyButton text={shellCommand(b.command)} />
        </div>
        {output ? (
          <pre className="term-out">{output}</pre>
        ) : (
          <div className="term-out mute">{live ? "출력을 기다리는 중…" : "출력 없음"}</div>
        )}
      </div>
    </Row>
  );
}

function FileChange({ item, running }) {
  const b = item.body;
  const files = useMemo(() => (b.changes || []).map(changeDiff), [b.changes]);
  const stat = diffStats(files);
  const live = item.liveItem && running && b.status === "inProgress";
  const names = files.map((f) => f.path.split("/").pop());
  return (
    <Row
      icon={FilePen}
      verb={b.status === "declined" ? "파일 변경 거절됨" : live ? "파일 수정 중" : `파일 ${files.length}개 수정`}
      detail={names.slice(0, 3).join(", ") + (names.length > 3 ? ` 외 ${names.length - 3}개` : "")}
      live={live}
      state={b.status === "failed" ? "failed" : b.status === "declined" ? "declined" : ""}
      meta={<DiffStat {...stat} />}
    >
      <DiffList files={files} openFirst />
    </Row>
  );
}

function pretty(json) {
  try {
    return JSON.stringify(JSON.parse(json), null, 2);
  } catch {
    return json;
  }
}

function Tool({ item, running }) {
  const b = item.body;
  const live = item.liveItem && running && (b.status === "inProgress" || b.status == null);
  return (
    <Row
      icon={Plug}
      verb={b.tool || "도구"}
      detail={b.progress || b.server}
      live={live}
      state={b.status === "failed" || b.error ? "failed" : ""}
      meta={
        <>
          {b.durationMs != null && <span>{duration(b.durationMs)}</span>}
          {!live && <Status status={b.error ? "failed" : b.status} />}
        </>
      }
    >
      {b.arguments && b.arguments !== "null" && (
        <>
          <div className="label">입력</div>
          <pre className="json">{pretty(b.arguments)}</pre>
        </>
      )}
      {b.error ? (
        <>
          <div className="label bad">오류</div>
          <pre className="json">{b.error}</pre>
        </>
      ) : (
        b.result && (
          <>
            <div className="label">결과</div>
            <pre className="json">{pretty(b.result)}</pre>
          </>
        )
      )}
    </Row>
  );
}

function PlanSteps({ plan }) {
  if (!plan?.steps?.length) return null;
  return (
    <ol className="plan-steps">
      {plan.steps.map((s, i) => (
        <li key={i} className={s.status}>
          {s.status === "completed" ? (
            <CheckCircle2 size={15} />
          ) : s.status === "inProgress" ? (
            <CircleDashed size={15} className="spin-slow" />
          ) : (
            <Circle size={15} />
          )}
          <span>{s.step}</span>
        </li>
      ))}
    </ol>
  );
}

export function planProgress(plan) {
  const steps = plan?.steps || [];
  return { done: steps.filter((s) => s.status === "completed").length, total: steps.length };
}

function WorkItem({ item, running }) {
  const b = item.body;
  switch (item.kind) {
    case "reasoning":
      return <Reasoning item={item} running={running} />;
    case "command":
      return <Command item={item} running={running} />;
    case "fileChange":
      return <FileChange item={item} running={running} />;
    case "tool":
      return <Tool item={item} running={running} />;
    case "webSearch":
      return (
        <Row
          icon={Globe}
          verb={
            ["open_page", "openPage"].includes(b.action)
              ? "페이지 열기"
              : ["find_in_page", "findInPage"].includes(b.action)
                ? "페이지에서 찾기"
                : "웹 검색"
          }
          detail={b.query || b.url}
          live={item.liveItem && running}
        />
      );
    case "plan":
      return (
        <Row icon={ListChecks} verb="계획 제안" detail={reasoningTitle({ summary: [b.text] })} defaultOpen>
          <Markdown text={b.text} />
        </Row>
      );
    case "image":
      return (
        <button className="file-ref" data-open-file={b.path}>
          <ImageIcon size={14} /> {b.path}
        </button>
      );
    case "generation":
      return (
        <Row icon={ImageIcon} verb="이미지 생성" detail={b.status} defaultOpen>
          <p>
            {b.failure || b.text || (b.fileId && !b.files?.length ? "원본 바이트가 제공되지 않았습니다. " + b.fileId : "")}
          </p>
        </Row>
      );
    case "activity":
      return (
        <Row
          icon={Terminal}
          verb={
            b.name ||
            {
              functionCallOutput: "함수 결과",
              hookPrompt: "훅",
              collabAgentToolCall: "에이전트 작업",
              subAgentActivity: "하위 에이전트",
              sleep: "대기",
            }[b.type]
          }
          detail=""
        >
          <pre className="json">{b.text}</pre>
        </Row>
      );
    case "compaction":
      return <Row icon={Layers} verb="대화 맥락을 압축했습니다" />;
    case "review":
      return (
        <Row icon={ScanEye} verb={b.entered ? "코드 리뷰 시작" : "코드 리뷰 결과"} defaultOpen={!b.entered}>
          <Markdown text={b.text} />
        </Row>
      );
    case "assistant":
      return (
        <div className="commentary">
          <Markdown text={b.text} streaming={item.liveItem && running} />
        </div>
      );
    case "user":
      return (
        <div className="steer">
          <CornerDownRight size={14} />
          <span>{b.text}</span>
          <ReferenceLinks ids={b.refs} />
        </div>
      );
    default:
      return null;
  }
}

export function CopyButton({ text, label }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      className="icon-btn copy"
      title="복사"
      onClick={(e) => {
        e.stopPropagation();
        navigator.clipboard?.writeText(text).then(() => {
          setDone(true);
          setTimeout(() => setDone(false), 1300);
        });
      }}
    >
      {done ? <Check size={13} /> : <Copy size={13} />}
      {label && <span>{done ? "복사됨" : label}</span>}
    </button>
  );
}

function Elapsed({ since }) {
  const [, tick] = useState(0);
  useEffect(() => {
    const t = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(t);
  }, []);
  return <span>{duration(Date.now() - since)}</span>;
}

function summarize(items) {
  const n = (k) => items.filter((i) => i.kind === k).length;
  const files = new Set(
    items.filter((i) => i.kind === "fileChange").flatMap((i) => (i.body.changes || []).map((c) => c.path)),
  );
  return [
    n("command") && `명령 ${n("command")}`,
    files.size && `파일 ${files.size}`,
    n("tool") && `도구 ${n("tool")}`,
    n("webSearch") && `검색 ${n("webSearch")}`,
  ]
    .filter(Boolean)
    .join(" · ");
}

function currentActivity(items) {
  const live = items.filter((it) => it.liveItem);
  const busy = [...live]
    .reverse()
    .find(
      (it) =>
        ["command", "tool", "fileChange", "webSearch"].includes(it.kind) &&
        (it.body.status === "inProgress" || it.body.status == null),
    );
  if (busy?.kind === "command") {
    const l = commandLabel(busy.body);
    return `${l.verb} · ${l.detail}`;
  }
  if (busy?.kind === "tool") return `${busy.body.tool} 호출 중`;
  if (busy?.kind === "fileChange") return "파일 수정 중";
  if (busy?.kind === "webSearch") return "웹 검색 중";
  const last = live.at(-1);
  if (last?.kind === "assistant") return "답변 작성 중";
  const thought = [...live].reverse().find((it) => it.kind === "reasoning");
  if (thought) return reasoningTitle(thought.body) || "생각 중";
  return "작업 중";
}

function TurnDiff({ diff }) {
  const files = useMemo(() => parseDiff(diff), [diff]);
  const [open, setOpen] = useState(false);
  if (!files.length) return null;
  const stat = diffStats(files);
  return (
    <div className={`changes-card ${open ? "open" : ""}`}>
      <button type="button" className="changes-head" onClick={() => setOpen(!open)}>
        <FilePen size={15} />
        <span>변경된 파일 {files.length}개</span>
        <DiffStat {...stat} />
        <ChevronRight size={14} className="chev" />
      </button>
      {!open && (
        <div className="changes-files">
          {files.slice(0, 6).map((f) => (
            <span key={f.path} className="file-chip" title={f.path}>
              {f.path.split("/").pop()}
              <DiffStat add={f.add} del={f.del} />
            </span>
          ))}
          {files.length > 6 && <span className="file-chip mute">+{files.length - 6}</span>}
        </div>
      )}
      {open && <DiffList files={files} />}
    </div>
  );
}

function errorText(err) {
  return err?.hint || err?.message || "작업이 실패했습니다.";
}

const Turn = memo(function Turn({ block, status, waitingLabel, revisions, openPlan }) {
  const running = !!block.live && !block.done;
  const finished = !!block.done || !running;
  const fi = finalIndex(block.items, finished);
  const completedPlans = block.done?.body.status === "completed" ? revisions : [];
  const work = block.items.filter(
    (it, i) =>
      i !== fi &&
      !(it.kind === "plan" && completedPlans.some((p) => p.item === it.native_id)) &&
      (WORK.has(it.kind) || it.kind === "assistant" || it.kind === "user"),
  );
  const answer = fi >= 0 ? block.items[fi] : null;
  const [manual, setManual] = useState(null);
  const open = manual ?? running;
  const done = block.done?.body;
  const plan = running ? block.live.plan : done?.plan;
  const pp = planProgress(plan);
  const meta = summarize(block.items);
  const ms = done?.durationMs;
  const waiting = running && status === "waiting";
  const files = filesForTurn(block);
  return (
    <section data-turn={block.turn} className={`turn ${running ? "running" : ""}`}>
      {(work.length > 0 || running || plan) && (
        <div className={`worklog ${open ? "open" : ""}`}>
          <button type="button" className="worklog-head" onClick={() => setManual(!open)} aria-expanded={open}>
            {running ? <span className="pulse-dot" /> : <ChevronRight size={14} className="chev" />}
            <span className={`worklog-title ${running ? "shimmer" : ""}`}>
              {waiting
                ? waitingLabel
                : running
                  ? currentActivity(block.items)
                  : ms != null
                    ? `${duration(ms)} 동안 작업`
                    : "작업 내역"}
            </span>
            {running && block.live.startedAt && (
              <span className="worklog-meta">
                <Elapsed since={block.live.startedAt} />
              </span>
            )}
            {meta && <span className="worklog-meta">{meta}</span>}
            {pp.total > 0 && (
              <span className="worklog-meta">
                계획 {pp.done}/{pp.total}
              </span>
            )}
            {running && <ChevronRight size={14} className="chev" />}
          </button>
          {open && (
            <div className="worklog-body">
              {plan?.steps?.length > 0 && (
                <div className="plan-card">
                  <div className="label">
                    <ListChecks size={13} /> 계획
                  </div>
                  {plan.explanation && <p className="small mute">{plan.explanation}</p>}
                  <PlanSteps plan={plan} />
                </div>
              )}
              {work.map((it) => (
                <WorkItem key={it.key || it.id} item={it} running={running} />
              ))}
              {running && block.live.retry && (
                <div className="row-note warn">
                  <AlertTriangle size={14} /> 연결 재시도 중 · {errorText(block.live.retry)}
                </div>
              )}
            </div>
          )}
        </div>
      )}
      {block.answers.map((event) => (
        <section key={event.id} className="question-reply" aria-label="Codex 질문과 내 답변">
          <div className="label">내 답변</div>
          <dl>
            {event.body.replies.map((reply, i) => (
              <React.Fragment key={i}>
                <dt>{reply.question}</dt>
                <dd>{reply.answer ?? "비공개 답변을 보냈습니다."}</dd>
              </React.Fragment>
            ))}
          </dl>
        </section>
      ))}
      {completedPlans.map((p) => {
        const item = block.items.find((it) => it.kind === "plan" && it.native_id === p.item);
        return (
          <section className="plan-card" key={p.id} aria-label={`계획 v${p.version} 작성 완료`}>
            <div className="label">
              <CheckCircle2 size={15} />
              계획 v{p.version} 작성 완료
            </div>
            {item && <Markdown text={item.body.text} />}
            <button type="button" className="btn" onClick={() => openPlan(p.id)}>
              계획 v{p.version} 검토
            </button>
          </section>
        );
      })}
      {answer && (
        <div className="answer" data-event={answer.id}>
          <Markdown text={answer.body.text} files={answer.body.files} streaming={answer.liveItem && running} />
        </div>
      )}
      {(files.length > 0 || block.items.some((i) => i.body.attachmentError)) && (
        <div className="artifact-cards">
          {files.map((f) => (
            <FileCard file={f} key={f.path} />
          ))}
          {block.items
            .filter((i) => i.body.attachmentError)
            .map((i) => (
              <span key={i.key || i.id}>{i.body.attachmentError}</span>
            ))}
        </div>
      )}
      {done && <AnswerLinks items={block.items} text={answer?.body.text} />}
      {block.items
        .filter((i) => i.body.resources?.length && !i.liveItem)
        .map((i) => (
          <div className="artifact-cards" key={i.key || i.id}>
            {i.body.resources.map((r, n) => (
              <button key={n} className="btn" data-resource-event={i.id} data-resource-index={n}>
                {r.name}
              </button>
            ))}
          </div>
        ))}
      {running && !answer && block.items.length === 0 && (
        <div className="thinking-placeholder">
          <span className="dots">
            <i />
            <i />
            <i />
          </span>
        </div>
      )}
      {done && (
        <>
          {done.error && done.status !== "completed" && (
            <div className="callout bad">
              <AlertTriangle size={16} />
              <div>
                <b>{done.status === "interrupted" ? "작업이 중단됐습니다" : "작업이 실패했습니다"}</b>
                <p>{errorText(done.error)}</p>
                {done.error.hint && done.error.message && <p className="small mute">{done.error.message}</p>}
              </div>
            </div>
          )}
          {!done.error && done.status === "interrupted" && (
            <div className="turn-note">
              <X size={13} /> 사용자가 작업을 중단했습니다
            </div>
          )}
          {done.diff && <TurnDiff diff={done.diff} />}
          <div className="turn-foot">
            {answer && <CopyButton text={answer.body.text} label="답변 복사" />}
            {answer?.body.text && (
              <button type="button" className="answer-open" data-open-answer={answer.id}>
                <PanelsTopLeft size={14} />
                답변 캔버스
              </button>
            )}
            {ms != null && <span>{duration(ms)}</span>}
            {done.usage?.totalTokens > 0 && <span title="이 턴의 토큰">{tokens(done.usage.totalTokens)} 토큰</span>}
            <span>{clock(block.done.at)}</span>
          </div>
        </>
      )}
      {running && block.live.diff && (
        <div className="live-diff">
          <TurnDiff diff={block.live.diff} />
        </div>
      )}
    </section>
  );
});

function UserMessage({ event }) {
  return (
    <div className="user-msg" data-event={event.id}>
      {event.body.text && <div className="bubble">{event.body.text}</div>}
      <ReferenceLinks ids={event.body.refs} />
      <div className="user-foot">
        <CopyButton text={event.body.text} />
        <time>{clock(event.at)}</time>
      </div>
    </div>
  );
}

const NO_REVISIONS = [];

export function Thread({ blocks, status, waitingLabel, plans, openPlan }) {
  const plansByTurn = useMemo(() => {
    const byTurn = new Map();
    for (const plan of (plans || []).toReversed()) {
      if (!byTurn.has(plan.turn)) byTurn.set(plan.turn, []);
      byTurn.get(plan.turn).push(plan);
    }
    return byTurn;
  }, [plans]);
  return (
    <div className="thread">
      {blocks.map((b) =>
        b.type === "user" ? (
          <UserMessage key={b.key} event={b.event} />
        ) : (
          <Turn
            key={b.key}
            block={b}
            status={status}
            waitingLabel={waitingLabel}
            revisions={plansByTurn.get(b.turn) || NO_REVISIONS}
            openPlan={openPlan}
          />
        ),
      )}
    </div>
  );
}

export { PlanSteps };
