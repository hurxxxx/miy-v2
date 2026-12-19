import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Bell,
  Check,
  Command,
  FileSearch,
  Folder,
  FolderOpen,
  Keyboard,
  ListChecks,
  MessageSquare,
  Moon,
  PanelLeft,
  Pin,
  Search,
  Settings2,
  TextQuote,
  X,
} from "lucide-react";
import { chatsOf } from "./Sidebar.jsx";

const mod = /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl";
const keys = [
  ["대화와 명령 검색", "K"],
  ["현재 대화에서 찾기", "F"],
  ["사이드바 접기 또는 펼치기", "B"],
  ["대화 활동", "Alt U"],
  ["현재 대화 고정 또는 해제", "Alt P"],
  ["작업공간 파일 열기 또는 닫기", "Shift E"],
  ["콘솔 설정", ","],
  ["키보드 단축키", "/"],
  ["편집 중인 파일 저장", "S"],
];
const names = {
  activity: "대화 활동",
  palette: "대화와 명령 검색",
  find: "대화에서 찾기",
  settings: "콘솔 설정",
  shortcuts: "키보드 단축키",
};

function Activity({ activity, select, close }) {
  const { items, clear } = activity;
  return (
    <div className="activity-list">
      {items.length === 0 && <p>읽지 않은 대화나 진행 중인 작업이 없습니다.</p>}
      {items.some((c) => c.unread) && (
        <button className="btn" onClick={clear}>
          모두 읽음으로 표시
        </button>
      )}
      {items.map(({ id, room, chat, waiting, running, unread }) => (
        <button
          className="activity-item"
          key={id}
          onClick={() => {
            close();
            select(room, chat.thread);
          }}
        >
          <span className={"activity-icon " + (waiting ? "wait" : "")}>
            {waiting ? <Bell size={16} /> : <MessageSquare size={16} />}
          </span>
          <span>
            {chat.title || "새 대화"}
            <small>{room.name}</small>
          </span>
          <span>
            {waiting ? "응답 대기" : running ? "작업 중" : "읽지 않음"}
            {(running || waiting) && unread ? " · 새 소식" : ""}
          </span>
        </button>
      ))}
    </div>
  );
}

function Preferences({ prefs, update }) {
  const [permission, setPermission] = useState(() => window.Notification?.permission);
  const [warning, setWarning] = useState("");
  const choose = async (e) => {
    const alerts = e.target.value;
    setWarning("");
    if (alerts !== "never") {
      let allowed;
      try {
        allowed = await Notification.requestPermission();
      } catch {}
      setPermission(window.Notification?.permission);
      if (allowed !== "granted") {
        setWarning("브라우저에서 이 사이트의 알림을 허용해 주세요.");
        return;
      }
    }
    update({ alerts });
  };
  const toggle = (id, title) => (
    <label className="pref-row">
      {title}
      <input type="checkbox" checked={prefs[id]} onChange={() => update({ [id]: !prefs[id] })} />
    </label>
  );
  const enabled = permission === "granted";
  return (
    <div className="pref-body">
      <h3>
        <FolderOpen size={15} />
        파일
      </h3>
      {toggle("auto", "작업 완료 시 결과 파일 자동으로 열기")}
      <p>새로 완료한 작업의 문서, 표, 이미지 한 개를 엽니다. 다른 패널을 보고 있으면 열지 않습니다.</p>
      <h3>
        <Bell size={15} />
        브라우저 알림
      </h3>
      <label className="pref-row">
        알림을 받을 때
        <select
          aria-label="알림을 받을 때"
          value={enabled ? prefs.alerts : "never"}
          disabled={!permission}
          onChange={choose}
        >
          <option value="never">받지 않음</option>
          <option value="background">다른 창을 볼 때</option>
          <option value="always">항상</option>
        </select>
      </label>
      {!permission && <p>이 브라우저에서는 알림을 지원하지 않습니다.</p>}
      {(warning || permission === "denied") && <p role="status">{warning || "사이트 알림 권한이 꺼져 있습니다."}</p>}
      {enabled && prefs.alerts !== "never" && (
        <div className="alert-types">
          {toggle("completed", "작업 완료")}
          {toggle("approval", "승인 요청")}
          {toggle("question", "답변 요청")}
        </div>
      )}
      <p>이 탭에서 열어 둔 현재 대화에 적용합니다. 메시지 본문은 알림에 표시하지 않습니다.</p>
      <p>이 설정과 고정한 대화는 이 브라우저에 계정별로 저장됩니다.</p>
    </div>
  );
}

function collectMessages(query) {
  const hits = [];
  if (!query) return hits;
  for (const element of document.querySelectorAll(".thread [data-event]")) {
    const node = element.querySelector(".bubble,.md-content");
    const text = node?.innerText.replace(/\s+/g, " ").trim();
    if (!text) continue;
    const index = text.toLowerCase().indexOf(query);
    if (index < 0) continue;
    const title = (index > 26 ? "…" : "") + text.slice(Math.max(0, index - 26), index + query.length + 50);
    hits.push({ title, element, note: element.matches(".answer") ? "Codex" : "나", icon: MessageSquare });
  }
  return hits.reverse();
}

function jump(element) {
  element.scrollIntoView({ block: "center" });
  element.classList.add("found-message");
  window.setTimeout(() => element.classList.remove("found-message"), 3200);
}

function Lookup({ find, go, close, home, prefs, select, toggle, theme, files, plans, current }) {
  const [query, setQuery] = useState(""),
    [index, setIndex] = useState(0);
  const q = query.trim().toLowerCase();
  const results = useMemo(() => {
    if (find) return collectMessages(q);
    const commands = [
      { title: names.find, icon: FileSearch, key: "F", go: () => go("find") },
      ...(files
        ? [
            { title: "작업공간 파일", icon: FolderOpen, run: files },
            { title: "대화 계획", icon: ListChecks, run: plans },
          ]
        : []),
      { title: prefs.collapsed ? "사이드바 펼치기" : "사이드바 접기", icon: PanelLeft, key: "B", run: toggle },
      { title: "밝은 테마와 어두운 테마 전환", icon: Moon, run: theme },
      { title: names.activity, icon: Bell, key: "Alt U", go: () => go("activity") },
      { title: names.settings, icon: Settings2, key: ",", go: () => go("settings") },
      { title: names.shortcuts, icon: Keyboard, key: "/", go: () => go("shortcuts") },
    ];
    const rooms = [];
    for (const room of home.rooms) {
      rooms.push({ title: room.name, note: room.app, icon: Folder, run: () => select(room, room.thread) });
      for (const c of chatsOf(room)) {
        const pinned = prefs.pins.includes(room.id + "/" + c.thread);
        rooms.push({
          title: c.title || "새 대화",
          note: room.name + (current === c.thread ? " · 지금 보는 대화" : ""),
          icon: pinned ? Pin : MessageSquare,
          pinned,
          run: () => select(room, c.thread),
        });
      }
    }
    rooms.sort((a, b) => Number(!!b.pinned) - Number(!!a.pinned));
    return [...commands, ...rooms].filter((item) => !q || (item.title + " " + (item.note || "")).toLowerCase().includes(q));
  }, [q, find, prefs, home, current, select, theme, toggle, files, plans, go]);
  const active = Math.min(Math.max(0, results.length - 1), index);
  const list = useRef(null);
  useEffect(() => {
    list.current.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [active]);
  const pick = (item) => {
    if (!item) return;
    if (item.go) return item.go();
    close();
    if (item.element) requestAnimationFrame(() => jump(item.element));
    else item.run();
  };
  return (
    <>
      <div className="lookup">
        <Search size={17} />
        <input
          type="search"
          aria-label={names[find ? "find" : "palette"]}
          placeholder={find ? "메시지 내용 검색" : "작업공간, 대화 제목 또는 명령 검색"}
          autoComplete="off"
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setIndex(0);
          }}
          role="combobox"
          aria-controls="desktop-results"
          aria-expanded="true"
          aria-activedescendant={results.length ? "hit-" + active : undefined}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || !results.length) return;
            if (e.key === "Enter") {
              e.preventDefault();
              pick(results[active]);
            }
            if (["ArrowUp", "ArrowDown"].includes(e.key)) {
              e.preventDefault();
              setIndex((active + (e.key === "ArrowDown" ? 1 : -1) + results.length) % results.length);
            }
          }}
        />
      </div>
      <div className="desktop-options" id="desktop-results" ref={list} role="listbox" aria-label="검색 결과">
        {results.map(({ title, note, icon: Icon, key }, i) => (
          <button
            type="button"
            key={i}
            id={"hit-" + i}
            role="option"
            aria-selected={active === i}
            onClick={() => pick(results[i])}
            tabIndex={-1}
          >
            <Icon size={16} />
            <span>
              {title}
              {note && <small>{note}</small>}
            </span>
            {key && (
              <kbd>
                {mod} {key}
              </kbd>
            )}
          </button>
        ))}
      </div>
      <div className="desktop-status" role="status">
        {!q && find
          ? "현재 대화의 질문과 답변에서 찾습니다."
          : results.length
            ? results.length + "개 · ↑↓ 이동　Enter 선택"
            : "검색 결과가 없습니다."}
      </div>
    </>
  );
}

export default function DesktopDialog({ kind, ...props }) {
  const dialog = useRef(null);
  useEffect(() => {
    const el = dialog.current;
    el.showModal();
    el.querySelector('input[type="search"]')?.focus();
    return () => el.close();
  }, [kind]);
  return (
    <dialog
      ref={dialog}
      className="desktop-dialog"
      aria-labelledby="dialog-title"
      onCancel={props.close}
      onClick={(e) => {
        if (e.target === e.currentTarget) props.close();
      }}
    >
      <div>
        <header>
          <Command size={16} />
          <h2 id="dialog-title">{names[kind]}</h2>
          <button type="button" className="icon-btn" aria-label="닫기" onClick={props.close}>
            <X size={16} />
          </button>
        </header>
        {kind === "activity" ? (
          <Activity {...props} />
        ) : kind === "settings" ? (
          <Preferences {...props} />
        ) : kind === "shortcuts" ? (
          <div className="pref-body">
            {keys.map(([name, key]) => (
              <div key={key} className="pref-row">
                {name}
                <kbd>
                  {mod} {key}
                </kbd>
              </div>
            ))}
            <div className="pref-row">
              빈 입력창에 직전 질문 불러오기<kbd>↑</kbd>
            </div>
            <div className="pref-row">
              활동 모두 읽음으로 표시<kbd>Shift Esc</kbd>
            </div>
            <div className="pref-row">
              발표 중 이동<kbd>←　→</kbd>
            </div>
            <div className="pref-row">
              발표 또는 창 닫기<kbd>Esc</kbd>
            </div>
            <p>입력창과 코드 편집기에서는 편집 단축키가 우선합니다.</p>
          </div>
        ) : (
          <Lookup key={kind} find={kind === "find"} {...props} />
        )}
      </div>
    </dialog>
  );
}

export function QuoteSelection({ add }) {
  const [quote, setQuote] = useState(null);
  useEffect(() => {
    function update() {
      const s = window.getSelection();
      if (!s?.rangeCount || s.isCollapsed) return setQuote(null);
      const range = s.getRangeAt(0);
      const root = range.commonAncestorContainer;
      const article = (root.nodeType === Node.ELEMENT_NODE ? root : root.parentElement)?.closest(
        ".thread .answer,.thread .bubble",
      );
      if (!article) return setQuote(null);
      const text = s.toString().trim();
      if (!text) return setQuote(null);
      const rect = range.getBoundingClientRect();
      setQuote({
        text,
        left: Math.min(innerWidth - 160, Math.max(10, rect.left)),
        top: rect.top >= 54 ? rect.top - 44 : rect.bottom + 7,
      });
    }
    const hide = () => setQuote(null);
    const escape = (e) => {
      if (e.key === "Escape") hide();
    };
    document.addEventListener("selectionchange", update);
    document.addEventListener("scroll", hide, true);
    window.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("selectionchange", update);
      document.removeEventListener("scroll", hide, true);
      window.removeEventListener("keydown", escape);
    };
  }, []);
  return (
    quote && (
      <button
        type="button"
        className="quote-selection"
        style={{ top: quote.top, left: quote.left }}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => {
          add(
            quote.text
              .split("\n")
              .map((line) => "> " + line)
              .join("\n") + "\n\n",
          );
          window.getSelection().removeAllRanges();
          setQuote(null);
        }}
      >
        <TextQuote size={15} />
        대화에 인용
      </button>
    )
  );
}
