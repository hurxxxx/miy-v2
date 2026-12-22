import React, { useMemo, useState } from "react";
import {
  Bell,
  Pin,
  PinOff,
  Settings2,
  LogOut,
  MessageSquare,
  Moon,
  Plus,
  Search,
  Sun,
  Link2,
  Server,
  MessageSquarePlus,
} from "lucide-react";
import { ago, statusLabel, tone } from "./format.js";
import { CodexBrand, useSiteName } from "./site-brand.jsx";

export function Logo() {
  return (
    <span className="logo" aria-hidden="true">
      <svg viewBox="0 0 24 24" width="22" height="22">
        <rect x="1.5" y="1.5" width="21" height="21" rx="6" className="logo-bg" />
        <path
          d="M6.5 16V9.2c0-.7.6-1.2 1.3-1.2h.1c.5 0 .9.3 1.1.7l2.4 4.6c.3.6 1.1.6 1.4 0l2.4-4.6c.2-.4.6-.7 1.1-.7h.1c.7 0 1.3.5 1.3 1.2V16"
          className="logo-fg"
        />
      </svg>
    </span>
  );
}

export function chatsOf(room) {
  const list = [...(room.chats || [])];
  if (room.thread && !list.some((c) => c.thread === room.thread)) {
    list.unshift({ thread: room.thread, title: "", updated: null, messages: 0 });
  }
  return list;
}

export function Sidebar({
  home,
  roomId,
  viewing,
  onSelectRoom,
  onSelectChat,
  onNewWorkspace,
  onNewChat,
  onConnectMiy,
  onDemo,
  onLogout,
  theme,
  onTheme,
  canNewChat,
  prefs,
  togglePin,
  settings,
  activity,
  showActivity,
}) {
  const siteName = useSiteName();
  const isPinned = (room, chat) => prefs.pins.includes(room.id + "/" + chat.thread);
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  const rooms = useMemo(
    () =>
      home.rooms.filter(
        (r) =>
          !q ||
          r.name.toLowerCase().includes(q) ||
          r.app.includes(q) ||
          (r.chats || []).some((c) => c.title.toLowerCase().includes(q)),
      ),
    [home.rooms, q],
  );
  return (
    <aside className="sidebar">
      <div className="side-top">
        <div className="brand">
          <CodexBrand compact fallback={<Logo />} />
          <span className="brand-name">Codex</span>
          <span className="brand-sub" title={siteName}>
            {siteName} 개발 콘솔
          </span>
        </div>
        <button
          type="button"
          className="icon-btn activity-bell"
          onClick={showActivity}
          title="대화 활동"
          aria-label="대화 활동"
        >
          <Bell size={15} />
          {activity.length > 0 && <span>{activity.length}</span>}
        </button>
        <button
          type="button"
          className="icon-btn"
          onClick={onTheme}
          title={theme === "dark" ? "밝은 테마" : "어두운 테마"}
          aria-label="테마 전환"
        >
          {theme === "dark" ? <Sun size={15} /> : <Moon size={15} />}
        </button>
      </div>
      <button type="button" className="new-ws" onClick={onNewWorkspace}>
        <Plus size={15} /> 새 작업공간
      </button>
      {home.rooms.length > 3 && (
        <label className="side-search">
          <Search size={14} />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="작업공간·대화 검색"
            aria-label="작업공간과 대화 검색"
          />
        </label>
      )}
      <div className="side-label">작업공간</div>
      <nav className="ws-list">
        {rooms.length === 0 && <p className="side-empty">{q ? "검색 결과가 없습니다." : "아직 작업공간이 없습니다."}</p>}
        {rooms.map((r) => {
          const selected = r.id === roomId;
          const chats = chatsOf(r).filter(
            (c) => !q || !c.title || c.title.toLowerCase().includes(q) || r.name.toLowerCase().includes(q),
          );
          chats.sort((a, b) => Number(isPinned(r, b)) - Number(isPinned(r, a)));
          return (
            <div key={r.id} className={`ws ${selected ? "selected" : ""}`}>
              <button
                type="button"
                className="ws-head"
                onClick={() => onSelectRoom(r.id)}
                aria-current={selected ? "true" : undefined}
              >
                <span className={`dot ${tone(r.status)} ${r.busy ? "run" : ""}`} title={statusLabel[r.status] || r.status} />
                <span className="ws-text">
                  <span className="ws-name">{r.name}</span>
                  <span className="ws-app">{r.app}</span>
                </span>
                <time>{ago(r.updated || r.created)}</time>
              </button>
              {selected && (
                <div className="chats">
                  {chats.map((c) => {
                    const current = c.thread === r.thread;
                    const active = (viewing || r.thread) === c.thread;
                    return (
                      <div className="chat-row" key={c.thread}>
                        <button
                          type="button"
                          className={`chat ${active ? "active" : ""}`}
                          onClick={() => onSelectChat(r, c.thread)}
                          title={c.title || "새 대화"}
                        >
                          <MessageSquare size={13} />
                          <span className="chat-title">{c.title || "새 대화"}</span>
                          {current ? <span className="badge">현재</span> : <time>{ago(c.updated)}</time>}
                        </button>
                        <button
                          className={"pin-chat" + (isPinned(r, c) ? " pinned" : "")}
                          title={isPinned(r, c) ? "대화 고정 해제" : "대화 고정"}
                          aria-label={(c.title || "새 대화") + (isPinned(r, c) ? " 고정 해제" : " 고정")}
                          aria-pressed={isPinned(r, c)}
                          onClick={() => togglePin(r.id + "/" + c.thread)}
                        >
                          {isPinned(r, c) ? <PinOff size={13} /> : <Pin size={13} />}
                        </button>
                      </div>
                    );
                  })}
                  <button
                    type="button"
                    className="chat new-chat"
                    onClick={onNewChat}
                    disabled={!canNewChat}
                    title={
                      canNewChat ? "같은 작업공간에서 새 대화 시작" : "CLI·MCP 확인 후, 실행 중이 아닐 때 시작할 수 있습니다"
                    }
                  >
                    <MessageSquarePlus size={13} />
                    <span className="chat-title">새 대화</span>
                  </button>
                </div>
              )}
            </div>
          );
        })}
      </nav>
      <div className="side-foot">
        <button type="button" className="conn" onClick={settings}>
          <Settings2 size={15} /> 콘솔 설정
        </button>
        {home.viewerName && (
          <span className="small mute">
            {siteName} · {home.viewerName}
          </span>
        )}
        {(home.localOwner || home.demoEligible) && (
          <button className="conn" type="button" onClick={onDemo}>
            Codex 데모 세션
          </button>
        )}
        <button
          type="button"
          className={`conn ${home.miyConnected ? "ok" : "warn"}`}
          onClick={onConnectMiy}
          title={home.miyConnected ? "MIY CLI 다시 연결" : "MIY CLI 연결"}
        >
          <Link2 size={14} />
          <span>
            {home.miyPending
              ? `${siteName} 승인 대기 중`
              : {
                  connected: `${siteName} 개발 권한 연결됨`,
                  reauth: `${siteName} 권한 재승인 필요`,
                  unavailable: `${siteName} 연결 확인 지연`,
                }[home.miyState] || `${siteName} 개발 권한 승인`}
          </span>
          <i className="dot-mini" />
        </button>
        {home.localEmail && (
          <div className="conn static" title="지정된 서버 Codex 계정">
            <Server size={14} />
            <span>{home.localEmail}</span>
          </div>
        )}
        <button type="button" className="conn" onClick={onLogout}>
          <LogOut size={14} />
          <span>로그아웃</span>
        </button>
      </div>
    </aside>
  );
}
