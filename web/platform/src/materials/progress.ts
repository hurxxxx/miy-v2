import { useCallback, useRef, useState } from "react";
import { useUser } from "../data/session";
import type { Guide } from "./model";

// Keep only positions in this tab. No material titles, paths, or rendered
// contents are persisted. A new ordering invalidates the old positions.
type Position = { done: number[]; last?: number };
type SavedProgress = { revision: number; current?: number; positions: Position[] };

function restore(key: string, guide: Guide): SavedProgress {
  const empty: SavedProgress = { revision: guide.revision, positions: guide.courses.map(() => ({ done: [] })) };
  try {
    const saved: SavedProgress | null = JSON.parse(sessionStorage.getItem(key) || "null");
    if (!saved || saved.revision !== guide.revision || !Array.isArray(saved.positions)) return empty;
    const valid = (index: number | undefined, length: number) =>
      index !== undefined && Number.isInteger(index) && index >= 0 && index < length;
    const positions = guide.courses.map((course, i) => {
      const pos = saved.positions[i];
      const size = course.lessons.length;
      const done = Array.isArray(pos?.done) ? pos.done.filter(step => valid(step, size)) : [];
      return { done: [...new Set(done)], last: valid(pos?.last, size) ? pos.last : undefined };
    });
    return { ...empty, positions, current: valid(saved.current, positions.length) ? saved.current : undefined };
  } catch {
    return empty;
  }
}

export function useLessonProgress(guide?: Guide) {
  const key = "miy.materials.progress." + useUser().id;
  const [record, setRecord] = useState(() => guide ? restore(key, guide) : undefined);
  const latest = useRef(record);
  const save = useCallback((current: number, step?: number, complete = false) => {
    const record = latest.current;
    if (!record) return;
    const positions = record.positions.slice();
    const prev = positions[current];
    if (step !== undefined && !complete && current === record.current && prev.last === step) return;
    const done = step === undefined ? [] : complete ? [...new Set([...prev.done, step])] : prev.done;
    positions[current] = { done, last: complete ? undefined : step };
    const updated = { ...record, current, positions };
    latest.current = updated;
    setRecord(updated);
    try {
      sessionStorage.setItem(key, JSON.stringify(updated));
    } catch { /* Keep navigation available when browser storage is disabled. */ }
  }, [key]);
  return { positions: record?.positions || [], current: record?.current, save };
}

export type Progress = ReturnType<typeof useLessonProgress>;
