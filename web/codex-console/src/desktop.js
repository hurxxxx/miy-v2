import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { autoPreview, targetForPath } from "./outputs.js";

const defaults = {
  collapsed: false,
  auto: false,
  alerts: "never",
  completed: true,
  approval: true,
  question: true,
  pins: [],
};
function readSettings(key) {
  try {
    const prefs = JSON.parse(localStorage.getItem(key));
    if (prefs && Array.isArray(prefs.pins)) return { ...defaults, ...prefs };
  } catch {}
  return defaults;
}

export function useDesktop(viewer) {
  const key = "miy-desktop/" + viewer;
  const [record, setRecord] = useState(null);
  const prefs = useMemo(() => (record?.key === key ? record.value : readSettings(key)), [key, record]);
  const update = useCallback(
    (patch) => {
      const value = { ...prefs, ...patch };
      try {
        localStorage.setItem(key, JSON.stringify(value));
      } catch {
        /* Tab only. */
      }
      setRecord({ key, value });
    },
    [key, prefs],
  );
  return [prefs, update];
}

// Use only the room list already supplied by the gateway. Never subscribe
// to another conversation in the background or persist its title or body.
export function useActivity(home, selected, viewing, status, latest) {
  const key = "miy-read/" + home?.viewer;
  const [foreground, setForeground] = useState(document.visibilityState !== "hidden");
  const [cache, setCache] = useState(null);
  const seen = useMemo(() => {
    if (cache?.key === key) return cache.data;
    try {
      const data = JSON.parse(localStorage.getItem(key));
      if (data && typeof data === "object" && !Array.isArray(data)) return data;
    } catch {}
    return {};
  }, [cache, key]);
  const save = useCallback(
    (data) => {
      try {
        localStorage.setItem(key, JSON.stringify(data));
      } catch {}
      setCache({ key, data });
    },
    [key],
  );
  useEffect(() => {
    const onChange = () => setForeground(!document.hidden);
    document.addEventListener("visibilitychange", onChange);
    return () => document.removeEventListener("visibilitychange", onChange);
  }, []);
  const chats = useMemo(() => {
    const all = [];
    for (const room of home?.rooms || []) {
      const list = [...(room.chats || [])];
      if (room.thread && !list.some((c) => c.thread === room.thread)) list.push({ thread: room.thread });
      for (const chat of list) {
        const id = room.id + "/" + chat.thread;
        const open = room.id === selected && chat.thread === viewing;
        const updated = Math.max(chat.updated || 0, open ? latest || 0 : 0);
        const state = room.thread === chat.thread ? (open ? status : room.status) : "";
        const waiting = state === "waiting";
        const running = state === "running" || state === "starting";
        const unread = updated > (seen[id] ?? updated) && !(open && foreground);
        all.push({ id, room, chat, updated, waiting, running, unread, open });
      }
    }
    return all;
  }, [home?.rooms, selected, viewing, status, latest, foreground, seen]);
  useEffect(() => {
    if (!chats.length) return;
    const next = {};
    let dirty = false;
    for (const item of chats) {
      const previous = seen[item.id];
      next[item.id] = previous == null || (foreground && item.open) ? Math.max(previous || 0, item.updated) : previous;
      if (next[item.id] !== previous) dirty = true;
    }
    if (dirty) save(next);
  }, [chats, foreground, seen, save]);
  const items = chats
    .filter((c) => c.unread || c.waiting || c.running)
    .sort((a, b) => Number(b.waiting) - Number(a.waiting) || Number(b.unread) - Number(a.unread) || b.updated - a.updated);
  const clear = () => save(Object.fromEntries(chats.map((c) => [c.id, Math.max(seen[c.id] || 0, c.updated)])));
  return { items, clear };
}

export function useShortcuts({ active, toggle, show, pin, files, clear }) {
  useEffect(() => {
    if (!active) return;
    const run = (e) => {
      if (e.defaultPrevented || e.repeat || e.isComposing) return;
      if (document.querySelector("dialog[open], .document-reader.presenting") || e.target.closest?.(".cm-editor")) return;
      const key = e.key.toLowerCase();
      if (e.shiftKey && key === "escape" && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.preventDefault();
        clear();
        return;
      }
      if (!(e.metaKey || e.ctrlKey)) return;
      if (e.altKey) {
        if (e.shiftKey || e.getModifierState("AltGraph")) return;
        if (e.code === "KeyU") {
          e.preventDefault();
          show("activity");
        }
        if (e.code === "KeyP" && pin) {
          e.preventDefault();
          pin();
        }
        return;
      }
      if (e.shiftKey) {
        if (key === "p") {
          e.preventDefault();
          show("palette");
        }
        if (key === "e" && files) {
          e.preventDefault();
          files();
        }
        return;
      }
      if (key === "b") {
        if (e.target.closest?.("textarea,input,[contenteditable=true]")) return;
        e.preventDefault();
        toggle();
        return;
      }
      if (key === "f" && e.target.closest?.(".drawer")) return;
      const dest = { k: "palette", f: "find", ",": "settings", "/": "shortcuts" }[key];
      if (dest) {
        e.preventDefault();
        show(dest);
      }
    };
    window.addEventListener("keydown", run);
    return () => window.removeEventListener("keydown", run);
  }, [active, toggle, show, pin, files, clear]);
}

function alertUser(prefs, action, room) {
  if (
    !prefs[action] ||
    prefs.alerts === "never" ||
    typeof Notification === "undefined" ||
    Notification.permission !== "granted"
  )
    return;
  if (prefs.alerts === "background" && document.visibilityState === "visible" && document.hasFocus()) return;
  const body = {
    completed: "작업을 완료했습니다.",
    approval: "승인 요청을 확인해 주세요.",
    question: "Codex가 답변을 기다리고 있습니다.",
  }[action];
  try {
    const alert = new Notification("Codex 개발 콘솔", { tag: "miy-" + room + "-" + action, body });
    alert.onclick = () => {
      window.focus();
      alert.close();
    };
    setTimeout(() => alert.close(), 15000);
  } catch {
    /* Browser notification support varies. */
  }
}

// Snapshot the completed initial feed on every conversation switch. Reopening
// a chat or changing a setting must not cause a preview or notification.
export function useTurnActions({ active, feed, key, prefs, block, panel, plan, outputs, preview }) {
  const last = useRef(null);
  useEffect(() => {
    if (!active || !feed.loaded || !key) {
      last.current = null;
      return;
    }
    if (feed.info.more) return;
    const approval = feed.info.approval?.key;
    const question = feed.info.questions?.find((q) => q.blocking)?.key;
    const previous = last.current;
    const cursor = feed.events.at(-1)?.id || 0;
    last.current = { key, cursor, approval, question };
    if (!previous || previous.key !== key) return;
    if (question && previous.question !== question) alertUser(prefs, "question", feed.room);
    if (approval && previous.approval !== approval) alertUser(prefs, "approval", feed.room);
    if (!block?.done || block.done.id <= previous.cursor || block.done.body.status !== "completed") return;
    alertUser(prefs, "completed", feed.room);
    if (!prefs.auto || panel || plan || question || approval || feed.live) return;
    const file = autoPreview(block);
    if (file) preview({ ...targetForPath(file.path, file.source, outputs.turns.get(block.turn)), turn: block.turn });
  }, [active, feed, key, prefs, block, panel, plan, outputs, preview]);
}

function tableText(table) {
  return Array.from(table.rows, (row) =>
    Array.from(row.cells, (cell) => '"' + cell.textContent.replaceAll('"', '""') + '"').join(","),
  ).join("\r\n");
}

export function previewAction(button, outputs, events, current) {
  const data = button.dataset;
  const turn = button.closest("[data-turn]")?.dataset.turn ?? current?.turn;
  const captured = outputs.turns.get(turn) ?? {};
  const message = button.closest(".answer[data-event]");
  const blockId =
    message &&
    "snippet-" +
      message.dataset.event +
      "-" +
      Array.from(message.querySelectorAll("[data-open-table],[data-html-preview],[data-code-source]")).indexOf(button);
  if (data.resourceEvent)
    return { turn, resource: { event: Number(data.resourceEvent), index: Number(data.resourceIndex) } };
  if (data.openFile) return { ...targetForPath(data.openFile, data.fileSource, captured), turn };
  if (data.openAnswer) {
    const answer = events.find((e) => String(e.id) === data.openAnswer && e.kind === "assistant");
    if (!answer) return;
    return {
      turn,
      captured,
      blockId: "answer-" + answer.id,
      inline: typeof answer.body === "string" ? answer.body : answer.body.text,
      language: "md",
      title: "Codex 답변",
    };
  }
  if (data.openTable !== undefined) {
    const table = button.closest(".answer-table")?.querySelector("table");
    if (table) return { turn, blockId, inline: tableText(table), language: "csv", title: "답변 표" };
    return;
  }
  const code = button.closest(".code")?.querySelector("pre code");
  if (code)
    return {
      turn,
      captured,
      blockId,
      inline: code.textContent,
      language: data.htmlPreview || data.codeSource || "text",
      title: "코드 블록",
    };
}
