import { useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useRouter } from "@tanstack/react-router";
import { createNavigationGuards } from "@miy/sdk";
import { reviewDraftKey, saveReviewDraft } from "../data/review-draft";
import { useUser } from "../data/session";
import { activeGuards } from "../lib/navigation-guards";
import { Button } from "../ui";
import type { OnRejection } from "./PromotionRequest";

type Path = { pathname: string };

type Draft = {
  owner: string;
  form: string;
  text: string;
  phase?: "sending" | "unknown";
};

// Keep only the reviewer's own input, in memory. The page owns this state
// because a refresh can remove the entire form, including its release link.
// Never use saved feedback to populate a different request or release.
export function useReviewFeedback(
  app: string, release: string | undefined, request: { id: string; releaseId: string } | null | undefined, visible: boolean,
) {
  const { t } = useTranslation("deployments");
  const reviewer = useUser().id;
  const owner = JSON.stringify([reviewer, app]);
  const requestId = request?.id;
  const form = JSON.stringify([owner, release, requestId, visible]);
  const [value, setValue] = useState<Draft>();
  const draft = visible && value?.owner === owner ? value : undefined;
  const editing = !!draft && draft.form === form;
  const detached = draft && !editing;
  // Only one draft is held at a time. A replacement request can arrive while
  // the previous write is outstanding, even on the same development release.
  const waiting = detached && draft.phase === "sending" && requestId ?
    <p data-review-result tabIndex={-1} role="status">{t("closed.waitingRequest")}</p> : null;
  const kept = detached && draft.text.trim() && draft.phase !== "sending" ? draft : undefined;
  const field = useRef<HTMLTextAreaElement>(null);
  const region = useId();
  const focusResult = useCallback(() => {
    const root = document.getElementById(region);
    const notice = root?.querySelector<HTMLElement>("[data-review-result]");
    (notice ?? root?.querySelector<HTMLElement>(".release-detail-head") ?? root)?.focus();
  }, [region]);

  const onEdit = useCallback((text: string | null) => {
    if (text === null) setValue(old => old?.form === form ? undefined : old);
    else setValue({ owner, form, text });
  }, [owner, form]);

  // A late reply belongs to the request that was actually submitted.
  // A known refusal leaves the original text available for copying.
  const onResult: OnRejection = (id, phase) => {
    if (id !== requestId) return;
    setValue(old => old?.form !== form ? old :
      phase === "rejected" ? undefined : { ...old, phase });
  };

  const previous = useRef<Draft | undefined>(undefined);
  useLayoutEffect(() => {
    const closed = previous.current && !draft;
    previous.current = draft;
    if (value && !draft) setValue(undefined);
    // WebKit can restore focus to the review container after a modal closes.
    // Only move it from that fallback or the body, never from another control.
    const active = document.activeElement;
    if ((!detached && !closed) || (active !== document.body && active !== document.getElementById(region))) return;
    if (field.current) field.current.focus();
    else focusResult();
  }, [value, draft, detached, focusResult, region]);

  // Use the shell's existing leave check for links, browser navigation,
  // reload and sign-out. A change of release on this same page keeps the text.
  const router = useRouter();
  const dirty = !!draft?.text.trim();
  const key = reviewDraftKey(app, release, request);
  useLayoutEffect(() => {
    if (!dirty) return;
    const guards = createNavigationGuards();
    guards.register(() => t("closed.leave"));
    let handedOff: Draft | undefined;
    const needsPrompt = () => previous.current !== handedOff && !!guards.message();
    activeGuards.set(guards, needsPrompt);
    const unblock = router.history.block({
      blockerFn: ({ currentLocation, nextLocation }: { currentLocation: Path; nextLocation: Path }) =>
        currentLocation.pathname !== nextLocation.pathname && !guards.confirmNavigation(),
      enableBeforeUnload: needsPrompt,
    });
    const handoff = () => {
      const latest = previous.current;
      if (!latest || latest.form !== form || latest.phase || !requestId) return;
      // Only a successful handoff from the still-open form can skip the
      // browser prompt. A detached draft is never stored for another review.
      if (saveReviewDraft(reviewer, key, latest.text)) handedOff = latest;
    };
    window.addEventListener("miy:before-reauthenticate", handoff);
    return () => {
      window.removeEventListener("miy:before-reauthenticate", handoff);
      activeGuards.delete(guards);
      unblock();
    };
  }, [dirty, form, key, requestId, reviewer, router, t]);

  const recovery = kept && <section className="release-panel release-submission">
    <p role="status">{t(kept.phase === "unknown" ? "closed.unconfirmed" : "closed.unsent")}</p>
    <label>{t(kept.phase === "unknown" ? "closed.unconfirmedLabel" : "closed.draft")}
      <textarea ref={field} readOnly rows={3} value={kept.text} />
    </label>
    <Button size="sm" onClick={() => { setValue(undefined); focusResult(); }}>{t("closed.discard")}</Button>
  </section>;
  return { region, form, editing, recovery, waiting, onEdit, onResult };
}
