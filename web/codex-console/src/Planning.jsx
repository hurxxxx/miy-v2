import React, { createContext, useContext, useEffect, useRef, useState } from "react";
import { Download, Paperclip, Trash2, Upload, X } from "lucide-react";
import { api } from "./api.js";
import { Markdown } from "./Markdown.jsx";
import { planExecutionLabel, tone } from "./format.js";

export const ReferenceContext = createContext({ room: "", files: [] });

export function ReferenceLinks({ ids = [] }) {
  const { room, files } = useContext(ReferenceContext);
  if (!ids.length) return null;
  return (
    <div className="ref-chips">
      {ids.map((id) => {
        const f = files.find((x) => x.id === id);
        return !f || f.deleted ? (
          <span key={id}>{f?.name || "참조 파일"} · 삭제됨</span>
        ) : (
          <a key={id} href={referenceUrl(room, id)} download>
            <Paperclip size={12} />
            {f.name}
          </a>
        );
      })}
    </div>
  );
}

function referenceUrl(room, id) {
  return "/files/" + encodeURIComponent(room) + "?path=" + encodeURIComponent("reference:" + id);
}

export async function uploadFile(room, file, id) {
  if (file.size > 50 * 1024 * 1024) throw new Error("파일당 한도는 50 MiB입니다.");
  const response = await fetch("/api/references/" + room + "/" + id + "?name=" + encodeURIComponent(file.name), {
    method: "PUT",
    body: file,
    headers: { "Content-Type": "application/octet-stream" },
  });
  if (!response.ok) {
    const data = await response.json().catch(() => ({}));
    throw new Error(data.error || "업로드에 실패했습니다. 다시 시도해 주세요.");
  }
  return response.json();
}

export function ReferencePanel({ room, files, selected, select, upload, remove, close, choose, busy, uploading }) {
  const [restore, setRestore] = useState(null);
  const input = useRef(null);
  const pick = (id) => {
    setRestore(id);
    input.current.click();
  };
  return (
    <aside className="drawer" aria-label="참조 파일">
      <header className="drawer-head">
        <h2>참조 파일</h2>
        <span className="spacer" />
        <button className="icon-btn" aria-label="닫기" onClick={close}>
          <X size={16} />
        </button>
      </header>
      <div className="drawer-body plan-body">
        <button type="button" className="btn" disabled={uploading} onClick={() => pick(null)}>
          <Upload size={15} />
          {uploading ? "업로드 중…" : choose ? "업로드하고 첨부" : "파일 업로드"}
        </button>
        <input
          type="file"
          hidden
          ref={input}
          multiple={!restore}
          onChange={(e) => {
            const list = Array.from(e.target.files);
            e.target.value = "";
            upload(list, choose && !restore, restore);
          }}
        />
        {files.length === 0 && <p className="mute">이 작업공간에 올린 참조 파일이 없습니다.</p>}
        {files.map((f) => (
          <div className="reference-row" key={f.id}>
            {choose && !f.deleted && <input aria-label={f.name + " 첨부"} type="checkbox" checked={selected.includes(f.id)} onChange={() => select(f.id)} />}
            <div>
              <strong>{f.name}</strong>
              <small>{f.deleted ? "삭제됨" : Math.ceil(f.size / 1024) + " KiB"}</small>
            </div>
            {f.deleted ? (
              <button className="btn ghost" disabled={uploading} onClick={() => pick(f.id)}>
                원본 복구
              </button>
            ) : (
              <>
                <a className="icon-btn" aria-label={f.name + " 다운로드"} href={referenceUrl(room, f.id)} download>
                  <Download size={15} />
                </a>
                <button
                  className="icon-btn"
                  disabled={busy}
                  aria-label={f.name + " 삭제"}
                  onClick={() => {
                    if (window.confirm(f.name + " 원본을 삭제할까요?")) remove(f.id);
                  }}
                >
                  <Trash2 size={15} />
                </button>
              </>
            )}
          </div>
        ))}
        {choose && (
          <button className="btn primary" onClick={close}>
            선택 완료
          </button>
        )}
      </div>
    </aside>
  );
}

export function PlansPanel({ room, thread, plans, selected, select, files, execute, revise, disabled, waitingLabel, close, manage }) {
  const [plan, setPlan] = useState(null);
  const [error, setError] = useState("");
  const revision = plans.find((p) => p.id === selected) || plans[0];
  const id = revision?.id;
  const state = revision?.execution?.status;
  const retry = state === "failed" || state === "interrupted";
  useEffect(() => {
    if (!id) return;
    const ac = new AbortController();
    setError("");
    api("planRevision", { room, thread, id }, ac.signal)
      .then((v) => {
        if (!ac.signal.aborted) setPlan(v);
      })
      .catch((e) => {
        if (!ac.signal.aborted) setError(e.message);
      });
    return () => ac.abort();
  }, [room, thread, id]);
  const missing = plan?.refs.some((key) => !files.some((f) => f.id === key && !f.deleted));
  return (
    <aside className="drawer" aria-label="계획">
      <header className="drawer-head">
        <h2>계획</h2>
        <span className="spacer" />
        <button className="icon-btn" aria-label="닫기" onClick={close}>
          <X size={16} />
        </button>
      </header>
      {id && (
        <div className="plan-version">
          <label>
            검토할 버전{" "}
            <select value={id} onChange={(e) => select(Number(e.target.value))}>
              {plans.map((p) => (
                <option key={p.id} value={p.id}>
                  v{p.version}
                </option>
              ))}
            </select>
          </label>
          {revision.execution && (
            <span className={`status-pill ${tone(state)}`} role="status">
              <span className="dot" />{planExecutionLabel(revision, waitingLabel)}
            </span>
          )}
        </div>
      )}
      <div className="drawer-body plan-body">
        {!id && <p className="mute">계획 모드에서 작성한 최종 계획이 여기에 표시됩니다.</p>}
        {error && <p role="alert">{error}</p>}
        {plan && plan.id === id && (
          <>
            <Markdown text={plan.body} />
            <ReferenceContext.Provider value={{ room, files }}>
              <ReferenceLinks ids={plan.refs} />
            </ReferenceContext.Provider>
            {missing && (
              <button className="btn" onClick={manage}>
                삭제된 참조 파일 복구
              </button>
            )}
          </>
        )}
      </div>
      {plan && plan.id === id && (!revision.execution || retry || state === "completed" || state === "unknown") && (
        <footer className="plan-actions">
          <fieldset className="plan-decision">
            {!revision.execution && <legend>이 계획을 구현할까요, 계속 수정할까요?</legend>}
            {(!revision.execution || retry) && (
              <button className="btn primary" disabled={disabled || missing} onClick={() => execute(plan)}>
                {retry ? "구현 다시 시도" : "이 계획으로 실행"} · v{plan.version}
              </button>
            )}
            <button className="btn" disabled={disabled} onClick={() => revise(plan)}>계획 계속 수정</button>
          </fieldset>
        </footer>
      )}
    </aside>
  );
}

export function QuestionCard({ request, reply, pending }) {
  const [answers, setAnswers] = useState({});
  return (
    <form
      className="plan-question"
      onSubmit={(e) => {
        e.preventDefault();
        reply(answers);
      }}
    >
      {request.questions.map((q) => (
        <fieldset key={q.id}>
          <legend>{q.question}</legend>
          <div className="ref-chips">
            {q.options?.map((o) => (
              <button
                type="button"
                className="btn ghost"
                key={o.label}
                aria-pressed={answers[q.id] === o.label}
                title={o.description}
                onClick={() => setAnswers({ ...answers, [q.id]: o.label })}
              >
                {o.label}
              </button>
            ))}
          </div>
          <input
            aria-label={q.header || q.question}
            placeholder="직접 답변"
            type={q.isSecret ? "password" : "text"}
            maxLength={4000}
            value={answers[q.id] || ""}
            onChange={(e) => setAnswers({ ...answers, [q.id]: e.target.value })}
          />
        </fieldset>
      ))}
      <button className="btn primary" disabled={pending || request.questions.some((q) => !answers[q.id]?.trim())}>
        답변 보내기
      </button>
    </form>
  );
}
