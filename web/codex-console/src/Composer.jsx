import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ListChecks, Paperclip, ArrowUp, Check, ChevronDown, Cpu, Gauge, Square, CornerDownRight } from "lucide-react";
import { tokens } from "./format.js";

export function Menu({ label, icon: Icon, items, value, onChange, disabled, title, align = "left" }) {
  const [open, setOpen] = useState(false);
  const ref = useRef(null);
  useEffect(() => {
    if (!open) return;
    const close = (e) => !ref.current?.contains(e.target) && setOpen(false);
    const esc = (e) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", esc);
    };
  }, [open]);
  return (
    <div className="menu" ref={ref}>
      <button
        type="button"
        className="chip-btn"
        disabled={disabled}
        onClick={() => setOpen(!open)}
        title={title}
        aria-haspopup="listbox"
        aria-expanded={open}
      >
        {Icon && <Icon size={13} />}
        <span>{label}</span>
        <ChevronDown size={12} />
      </button>
      {open && (
        <div className={`menu-pop ${align}`} role="listbox">
          {items.map((it) =>
            it.heading ? (
              <div key={it.heading} className="menu-heading">
                {it.heading}
              </div>
            ) : (
              <button
                type="button"
                role="option"
                aria-selected={it.id === value}
                key={it.id}
                className={`menu-item ${it.id === value ? "on" : ""} ${it.danger ? "danger" : ""}`}
                disabled={it.disabled}
                onClick={() => {
                  setOpen(false);
                  onChange(it.id);
                }}
              >
                {it.icon && <it.icon size={14} />}
                <span className="menu-text">
                  <span>{it.label}</span>
                  {it.description && <small>{it.description}</small>}
                </span>
                {it.id === value && <Check size={14} />}
              </button>
            ),
          )}
        </div>
      )}
    </div>
  );
}

const effortNames = { minimal: "최소", low: "낮음", medium: "보통", high: "높음", xhigh: "매우 높음", none: "없음" };

function ContextMeter({ usage }) {
  const window = usage?.window;
  const used = usage?.last?.totalTokens || 0;
  if (!window || !used) return null;
  const pct = Math.min(100, Math.round((used / window) * 100));
  const r = 7,
    c = 2 * Math.PI * r;
  return (
    <span
      className={`ctx-meter ${pct > 85 ? "hot" : pct > 65 ? "warm" : ""}`}
      title={`컨텍스트 ${tokens(used)} / ${tokens(window)} 사용 (${pct}%)\n누적 ${tokens(usage.total?.totalTokens)} 토큰`}
    >
      <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true">
        <circle cx="9" cy="9" r={r} className="ctx-track" />
        <circle
          cx="9"
          cy="9"
          r={r}
          className="ctx-fill"
          strokeDasharray={`${(pct / 100) * c} ${c}`}
          transform="rotate(-90 9 9)"
        />
      </svg>
      <span>컨텍스트 {100 - pct}% 남음</span>
    </span>
  );
}

export function Composer({
  value,
  onChange,
  onSubmit,
  onInterrupt,
  status,
  disabledReason,
  models,
  current,
  effort,
  onModel,
  onEffort,
  usage,
  sending,
  textareaRef,
  mode,
  revisionVersion,
  lastPrompt,
  onMode,
  selected,
  onRemove,
  onAttach,
  onDropFiles,
}) {
  const running = ["running", "starting", "waiting"].includes(status);
  const canSteer = status === "running";
  const own = useRef(null);
  const ref = textareaRef || own;
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, window.innerHeight * 0.4) + "px";
  }, [value, ref]);
  const efforts = current?.efforts || [];
  const blocked = !!disabledReason;
  const hasText = value.trim().length > 0 || (!revisionVersion && selected.length > 0);
  const submit = () => {
    if (blocked || sending || !hasText) return;
    if (running && !canSteer) return;
    onSubmit();
  };
  return (
    <form
      className={`composer ${running ? "is-running" : ""} ${blocked ? "is-blocked" : ""}`}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes("Files")) e.preventDefault();
      }}
      onDrop={(e) => {
        if (e.dataTransfer.files.length) {
          e.preventDefault();
          if (!blocked && !sending) onDropFiles(Array.from(e.dataTransfer.files));
        }
      }}
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      {running && canSteer && hasText && (
        <div className="composer-hint">
          <CornerDownRight size={12} /> 진행 중인 작업에 바로 지시를 추가합니다
        </div>
      )}
      {revisionVersion && <div className="composer-hint">계획 v{revisionVersion} 수정</div>}
      {selected.length > 0 && (
        <div className="ref-chips">
          {selected.map((f) => (
            <button type="button" key={f.id} title="첨부 해제" onClick={() => onRemove(f.id)}>
              {f.name} ×
            </button>
          ))}
        </div>
      )}
      <textarea
        ref={ref}
        rows={1}
        onPaste={(e) => {
          const files = Array.from(e.clipboardData.files);
          if (!files.length || e.clipboardData.getData("text/plain")) return;
          e.preventDefault();
          if (!blocked && !sending) onDropFiles(files);
        }}
        aria-label="Codex에게 보낼 메시지"
        placeholder={
          blocked
            ? disabledReason
            : running
              ? canSteer
                ? "작업 중에 추가로 지시하기…"
                : "승인 응답 후 계속됩니다"
              : revisionVersion
                ? "이 계획에서 바꾸고 싶은 내용을 입력하세요"
                : "무엇을 만들거나 고칠까요?  Enter 전송 · Shift+Enter 줄바꿈"
        }
        value={value}
        disabled={blocked}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (
            e.key === "ArrowUp" &&
            !value &&
            lastPrompt &&
            !e.shiftKey &&
            !e.ctrlKey &&
            !e.altKey &&
            !e.metaKey &&
            !revisionVersion
          ) {
            e.preventDefault();
            onChange(lastPrompt);
          } else if (e.key === "Enter" && !e.shiftKey) {
            e.preventDefault();
            submit();
          } else if (e.key === "Escape" && running) {
            e.preventDefault();
            onInterrupt();
          }
        }}
      />
      <div className="composer-bar">
        <button type="button" className="icon-btn" aria-label="파일 첨부" disabled={blocked || sending} onClick={onAttach}>
          <Paperclip size={15} />
        </button>
        <Menu
          title="작업 모드"
          icon={ListChecks}
          label={mode === "plan" ? "계획" : "실행"}
          value={mode}
          disabled={running || sending}
          items={[
            { id: "execute", label: "실행" },
            { id: "plan", label: "계획" },
          ]}
          onChange={onMode}
        />
        {models.length > 0 && (
          <Menu
            icon={Cpu}
            label={current?.name || "모델"}
            title="모델"
            value={current?.id}
            disabled={running}
            items={models.map((m) => ({ id: m.id, label: m.name, description: m.description }))}
            onChange={onModel}
          />
        )}
        {efforts.length > 0 && (
          <Menu
            icon={Gauge}
            label={effortNames[effort] || effort || "추론"}
            title="추론 강도"
            value={effort}
            disabled={running}
            items={efforts.map((e) => ({ id: e.id, label: effortNames[e.id] || e.id, description: e.description }))}
            onChange={onEffort}
          />
        )}
        <span className="spacer" />
        <ContextMeter usage={usage} />
        {running && (!hasText || !canSteer) ? (
          <button type="button" className="send stop" onClick={onInterrupt} title="중단 (Esc)" aria-label="중단">
            <Square size={13} fill="currentColor" />
          </button>
        ) : (
          <button
            type="submit"
            className="send"
            disabled={blocked || sending || !hasText}
            title={running ? "지시 추가" : "보내기 (Enter)"}
            aria-label={running ? "지시 추가" : "보내기"}
          >
            <ArrowUp size={17} />
          </button>
        )}
      </div>
    </form>
  );
}
