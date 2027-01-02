import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { isApiError, request, type Installation } from "@miy/sdk";
import { Button, Notice, useConfirm } from "../ui";
import { useUser } from "../data/session";
import { instancePath, issue } from "./releases";
import type { DataImpact } from "./review";
import { reviewDraftKey, takeReviewDraft } from "../data/review-draft";

type Phase = "sending" | "rejected" | "unknown";
export type OnRejection = (requestId: string, phase?: Phase) => void;

// Polling can remove the row while the response to a rejection is in flight.
// Keep only its identity and result here, never the private rejection reason.
export function useRejection(target: string, requestId?: string, release?: string) {
  const [state, setState] = useState<{ target: string; id: string; release?: string; phase: Phase }>();
  const previousRelease = state?.target === target && state.release !== release;
  const same = state?.target === target && !previousRelease && (!requestId || requestId === state.id);
  useEffect(() => {
    if (!same && !previousRelease) setState(undefined);
  }, [same, previousRelease]);
  const update: OnRejection = (id, phase) => {
    if (phase === "sending") setState({ id, target, release, phase });
    else setState(previous => previous?.target === target && previous.release === release && previous.id === id
      ? (phase ? { ...previous, phase } : undefined) : previous);
  };
  return { phase: same ? state.phase : undefined, previousPhase: previousRelease ? state.phase : undefined, update };
}

export function PromotionRequest({ dev, csrf, refresh, disabled, previousDraft, onEdit, onRejection }: {
  dev: Pick<Installation, "appInstanceId" | "releaseId" | "canPromote"> & {
    promotionRequest?: Omit<NonNullable<Installation["promotionRequest"]>, "actor"> & { actor?: string } | null;
  };
  csrf: string; refresh: () => void; disabled: boolean; onEdit: (draft: string | null) => void;
  previousDraft: boolean; onRejection: OnRejection;
}) {
  const { t } = useTranslation("deployments");
  const [reason, setReason] = useState("");
  const [rejecting, edit] = useState(false);
  const [busy, wait] = useState(false);
  const [failed, fail] = useState("");
  const { id } = useUser();
  const { confirm, dialog, cancel } = useConfirm();
  const item = dev.promotionRequest;
  const pendingId = item?.id;
  const field = useRef<HTMLTextAreaElement>(null);
  const revise = useRef<HTMLButtonElement>(null);
  const wasEditing = useRef(false);
  useLayoutEffect(() => {
    if (rejecting) {
      // Never steal focus from a different control on a background refresh.
      if (!wasEditing.current || document.activeElement === document.body) field.current?.focus();
    } else if (wasEditing.current) {
      revise.current?.focus();
    }
    wasEditing.current = rejecting;
  }, [rejecting, item?.id]);
  useEffect(() => {
    if (!pendingId || disabled || !dev.canPromote) cancel();
  }, [pendingId, disabled, dev.canPromote, cancel]);
  const key = reviewDraftKey(dev.appInstanceId, dev.releaseId, item);
  useEffect(() => {
    if (!item || !dev.canPromote) return;
    const value = takeReviewDraft(id, key);
    if (value) {
      setReason(value);
      edit(true);
      onEdit(value);
    }
  }, [id, key, dev.canPromote]);
  if (!item) return null;
  const start = async (value: boolean) => {
    if (value && previousDraft && !await confirm({
      title: t("closed.replaceTitle"), body: t("closed.replaceBody"),
      confirmLabel: t("closed.replace"), tone: "danger", returnFocus: revise.current,
    })) return;
    edit(value);
    onEdit(value ? reason : null);
  };
  const reject = async () => {
    if (busy || disabled || !reason.trim() || !dev.appInstanceId) return;
    if (!await confirm({ title: t("submission.rejectTitle"), body: reason.trim(), confirmLabel: t("submission.reject"), tone: "danger" })) return;
    wait(true);
    onRejection(item.id, "sending");
    fail("");
    try {
      const result = await request<{ id: string; status: string }>(
        instancePath(dev.appInstanceId) + "/promotion-requests/" + item.id + "/resolve", csrf,
        { method: "POST", body: JSON.stringify({ decision: "rejected", reason: reason.trim() }) },
      );
      if (result.id !== item.id || result.status !== "rejected") throw new Error("state_changed");
      onRejection(item.id, "rejected");
      refresh();
    } catch (error) {
      const unknown = !isApiError(error) || error.kind === "network" || (error.status ?? 0) >= 500;
      onRejection(item.id, unknown ? "unknown" : undefined);
      if (unknown) refresh();
      else fail(issue(error) === "reauthentication_required" ? "issues.reauthentication_required" : "submission.failed");
    } finally { wait(false); }
  };
  return <div className="release-submission">
    {dialog}
    {!rejecting && <Button ref={revise} disabled={disabled || !dev.canPromote} onClick={() => start(true)}>{t("submission.revise")}</Button>}
    {rejecting && <form onSubmit={e => { e.preventDefault(); void reject(); }}>
      <label>{t("submission.reason")}
        <textarea ref={field} readOnly={busy} rows={3} required maxLength={1000} value={reason} onChange={e => {
          setReason(e.target.value);
          onEdit(e.target.value);
        }} />
      </label>
      {failed && <Notice role="alert" tone="warning">{t(failed)}</Notice>}
      <div className="release-line">
        <Button type="button" disabled={busy} onClick={() => start(false)}>{t("submission.cancel")}</Button>
        <Button type="submit" variant="primary" disabled={!reason.trim() || busy || disabled}>{t("submission.reject")}</Button>
      </div>
    </form>}
  </div>;
}

/** What the person who made the app asked to release. */
export function RequestSummary({ item, releaseId, update }: {
  item: { summary: string; releaseId: string }; releaseId: string; update: boolean;
}) {
  const { t } = useTranslation("deployments");
  const lines = item.summary.split(/\r?\n/).map(line => line.replace(/^\s*[-*•]\s+/, "").trim()).filter(Boolean);
  return <section className="release-panel release-request">
    <h2>{t(update ? "changesTitle" : "featuresTitle")}</h2>
    {lines.length > 1 ? <ul>{lines.map((line, n) => <li key={n}>{line}</li>)}</ul> : <p className="release-note">{item.summary}</p>}
    {item.releaseId !== releaseId && <Notice tone="warning">{t("submission.stale")}</Notice>}
  </section>;
}

export function ConnectionImpact({ value }: { value: DataImpact }) {
  const { t } = useTranslation("deployments");
  if (!value.blocked) return null;
  return <Notice tone="warning">{t("data." + value.nextAction, { defaultValue: t("issues.release_impact_blocked") })}</Notice>;
}
