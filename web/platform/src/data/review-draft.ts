// Per-tab handoff during explicit console reauthentication. A different user
// may never visit the review page, so also discard on session transitions.
const storageKey = "miy.review.return";
const lifetime = 10 * 60_000;

export function clearReviewDraft() {
  try { sessionStorage.removeItem(storageKey); } catch { /* Storage is optional. */ }
}

export function reviewDraftKey(app: string | null | undefined, release: string | null | undefined,
  request?: { id: string; releaseId: string } | null) {
  return JSON.stringify([app, release, request?.id, request?.releaseId]);
}

export function saveReviewDraft(reviewer: string, key: string, reason: string) {
  clearReviewDraft();
  try {
    sessionStorage.setItem(storageKey, JSON.stringify({ reviewer, key, reason, at: Date.now() }));
    return true;
  } catch { return false; }
}

export function checkReviewDraft(reviewer?: string) {
  try {
    const stored = sessionStorage.getItem(storageKey);
    if (!stored) return;
    const draft = JSON.parse(stored);
    const age = Date.now() - draft.at;
    if (reviewer && draft.reviewer === reviewer && Number.isFinite(draft.at) && age >= 0 && age < lifetime &&
        typeof draft.key === "string" && typeof draft.reason === "string" && draft.reason.length <= 1000) {
      return { key: draft.key as string, reason: draft.reason as string };
    }
  } catch { /* Ignore unavailable storage and discard malformed drafts. */ }
  clearReviewDraft();
}

export function takeReviewDraft(reviewer: string, key: string) {
  const draft = checkReviewDraft(reviewer);
  clearReviewDraft();
  return draft?.key === key ? draft.reason : undefined;
}
