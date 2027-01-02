import { useCallback, useEffect, useId, useRef, useState } from "react";
import { Link, useLocation, useParams } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { isApiError, request, type Installation } from "@miy/sdk";
import { ReviewHeading, useReviewListFocus, useReviewTitle } from "./review-focus";
import { LoadError } from "../components/LoadState";
import { useAdminAppRead } from "../data/admin-apps";
import { useManagedInstallations } from "../data/installations";
import { formatDateTime } from "../platform/time/time-utils";
import { Button, Loading, Notice, useConfirm } from "../ui";
import { ConnectionImpact, PromotionRequest, RequestSummary, useRejection, type OnRejection } from "./PromotionRequest";
import { DatabaseImpact, MigrationFiles, PermissionName } from "./ReleaseImpact";
import { installationKey, instancePath, running } from "./releases";
import { verifyPlan, type Plan } from "./review";
import { useReviewFeedback } from "./useReviewFeedback";
import { useDecision, useReceipt } from "./usePromotion";
import "./deployments.css";

const inbox = "/api/v1/runtime/production-reviews";
const platformLabels = {
  approved: "approved", pending: "pendingReview", excluded: "permissionsState.excluded", new: "permissionsState.added",
} as const;
type PlatformState = keyof typeof platformLabels;
type Pending = {
  id: string; appInstanceId: string; appId: string; name: string; releaseId: string;
  version: string; sourceCommit: string; imageId: string; submittedAt: string; summary: string;
  productionReleaseId: string | null; productionPlatformPermissions: Record<string, PlatformState>;
  requestedPermissions: string[]; passed: number; notRun: number; status: "pending";
};

function validProductionPermissions(item: Pending) {
  const states = item.productionPlatformPermissions;
  const permissions = item.requestedPermissions.filter(name => name.startsWith("platform:"));
  return (item.productionReleaseId === null || (typeof item.productionReleaseId === "string" && !!item.productionReleaseId)) &&
    states && typeof states === "object" && !Array.isArray(states) &&
    Object.keys(states).length === permissions.length && new Set(permissions).size === permissions.length &&
    permissions.every(name => Object.hasOwn(states, name) && typeof states[name] === "string" &&
      Object.hasOwn(platformLabels, states[name]) && (item.productionReleaseId !== null || states[name] === "new"));
}

async function readInbox(path: string, signal: AbortSignal) {
  const page = await request<{ requests: Pending[] }>(path, undefined, { signal });
  if (!Array.isArray(page.requests) || !page.requests.every(item =>
    item?.status === "pending" && [item.id, item.appInstanceId, item.appId, item.name, item.releaseId,
      item.version, item.sourceCommit, item.imageId, item.submittedAt, item.summary]
      .every(value => typeof value === "string" && value.length > 0) &&
    Array.isArray(item.requestedPermissions) && item.requestedPermissions.every(v => typeof v === "string") &&
    validProductionPermissions(item) && [item.passed, item.notRun].every(n => Number.isSafeInteger(n) && n >= 0)
  ) || new Set(page.requests.map(item => item.appInstanceId)).size !== page.requests.length ||
      new Set(page.requests.map(item => item.id)).size !== page.requests.length) throw new Error("invalid_plan");
  return page.requests;
}

// A pending request can precede the first production installation. Never
// infer review access from the user's ability to open or test a dev app.
export function AssignedReviews() {
  const { t } = useTranslation("deployments");
  const read = useAdminAppRead(inbox, 10000, readInbox);
  const list = useReviewListFocus(!!read.data || !!read.error);
  if (read.error) return <LoadError message={t("assigned.loadFailed")} onRetry={read.refresh} />;
  if (!read.data?.length) return null;
  return <section ref={list} tabIndex={-1} className="assigned-reviews" aria-labelledby="assigned-title">
    <h2 id="assigned-title">{t("assigned.title")}</h2>
    {read.data.map(item => <Link key={item.id} data-review-id={item.appInstanceId} to="/admin/deployments/$appId"
      params={{ appId: item.appInstanceId }} search={{ release: item.releaseId }}>
      <strong>{item.name} · {item.version}</strong>
      <span>{formatDateTime(item.submittedAt, { dateStyle: "short", timeStyle: "short" })} · {t("review")}</span>
    </Link>)}
  </section>;
}

export function AssignedReview({ csrf }: { csrf: string }) {
  const { t } = useTranslation("deployments");
  const { appId } = useParams({ strict: false });
  const { release } = useLocation({ select: location => location.search as Record<string, unknown> });
  const read = useAdminAppRead(inbox, 5000, readInbox);
  const managed = useManagedInstallations();
  const row = read.data?.find(item => item.appInstanceId === appId && item.releaseId === release);
  useReviewTitle(row && !read.error ? [t("review"), row.name, row.version].join(" · ") : t("review"));
  const target = JSON.stringify([appId, release]);
  const rejection = useRejection(target, row?.id);
  const lastRequest = useRef<{ target: string; notice: HTMLElement | null } | null>(null);
  const outcomeId = useId();
  const outcome = { id: outcomeId, tabIndex: -1 };
  useEffect(() => {
    // The inbox can clear before the installation list or job receipt is
    // ready. Wait for the outcome and respect focus on any other control.
    const previous = lastRequest.current;
    const notice = document.getElementById(outcomeId);
    const sameReview = previous?.target === target;
    if (sameReview && notice && notice !== previous.notice && document.activeElement === document.body) notice.focus();
    // A late error can replace an already focused outcome until the next poll.
    const waiting = sameReview && document.activeElement === (notice ?? document.body);
    lastRequest.current = row || waiting ? { target, notice } : null;
  });
  const prod = managed.items?.find(item => item.appInstanceId === appId && item.environment === "prod");
  const refresh = useCallback(async () => {
    await Promise.all([read.refresh(), managed.refresh()]);
  }, [read.refresh, managed.refresh]);
  const tracker = useReceipt({ appInstanceId: appId, appId: row?.appId ?? prod?.appId }, refresh);
  const job = tracker.job?.releaseId === release ? tracker.job : undefined;
  const current = prod && prod.releaseId === release && running(prod) && prod.health?.status === "healthy";
  const stale = !!read.error || managed.status === "error";
  // Keep unsent text through a temporary server error. A denied, malformed
  // or empty inbox removes the decision and all server-provided details.
  const retain = !read.error || (isApiError(read.error) &&
    (read.error.kind === "network" || (read.error.status ?? 0) >= 500));
  const feedback = useReviewFeedback(appId ?? "", typeof release === "string" ? release : undefined, row, retain);
  return <div className="release-detail assigned-review" id={feedback.region} tabIndex={-1}>
    {feedback.waiting}
    {feedback.recovery}
    <Link to="/environments/$environment" params={{ environment: "prod" }}>{t("assigned.back")}</Link>
    {stale && <LoadError message={t("assigned.loadFailed")} onRetry={refresh} />}
    {rejection.phase === "unknown" && <Notice role="alert" tone="warning">{t("assigned.unknownRejection")}</Notice>}
    {rejection.phase === "rejected" ?
      <Notice {...outcome} data-review-result role="status" tone="success">{t("assigned.rejected")}</Notice> :
    rejection.phase && (!row || !retain) ?
      (rejection.phase === "sending" ? <p data-review-result tabIndex={-1} role="status">{t("assigned.rejecting")}</p> : null) :
    tracker.error ? <>
      <Notice {...outcome} role="alert" tone="warning">{t("issues.unverified_job")}</Notice>
      <Button onClick={tracker.check}>{t("checkJob")}</Button>
    </> : tracker.receipt || (tracker.posting && (!row || !retain)) ? <p role="status">{t("checkingInstall")}</p> :
      row && retain && managed.status !== "loading" ?
        <Decision key={feedback.form} item={row} prod={prod} csrf={csrf} refresh={refresh} tracker={tracker} stale={stale || !!feedback.waiting}
          previousDraft={!!feedback.recovery} onEdit={feedback.onEdit}
          onRejection={(id, phase) => { feedback.onResult(id, phase); rejection.update(id, phase); }} /> :
      stale ? null : !read.data || managed.status !== "ready" ? <Loading /> :
      job?.status === "failed" ? <Notice {...outcome} role="alert" tone="warning">{t("issues.runtime_operation_failed")}</Notice> :
      <>
        <Notice {...outcome} role="status" tone={!current && job?.status === "succeeded" ? "warning" : "info"}>
          {current ? t(job?.status === "succeeded" ? "deployed" : "assigned.running", { version: prod.version }) :
            t(job?.status === "succeeded" ? "assigned.checkHealth" : "assigned.gone")}
        </Notice>
        {current && <p className="release-muted">{t("assigned.checkPermissions")}</p>}
      </>}
  </div>;
}

function Decision({ item, prod, csrf, refresh, tracker, stale, previousDraft, onEdit, onRejection }: {
  previousDraft: boolean;
  onEdit: (text: string | null) => void;
  item: Pending; prod?: Installation; csrf: string; refresh: () => Promise<void>;
  tracker: ReturnType<typeof useReceipt>; stale: boolean; onRejection: OnRejection;
}) {
  const { t } = useTranslation("deployments");
  const { confirm, cancel, dialog } = useConfirm();
  const [editing, edit] = useState(false);
  const [accessLost, setAccessLost] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const openedFor = useRef("");
  const returnAfterUpdate = useRef(false);
  const changedId = useId();
  const errorId = useId();
  const reloadId = useId();
  const [changed, setChanged] = useState(false);
  const dev = { ...item, canPromote: true, promotionRequest: item };
  const key = JSON.stringify([item, installationKey(prod)]);
  const { review, ready, promote, sending, error, reload } = useDecision({
    dev, key, csrf, refresh, cancel, tracker, stale, revision: 0,
    read: async (signal, recheck) => {
      if (recheck || accessLost) {
        const latest = (await readInbox(inbox, signal)).find(request => request.id === item.id);
        if (!latest || JSON.stringify(latest) !== JSON.stringify(item)) throw new Error("state_changed");
      }
      const plan = await request<Plan>(instancePath(item.appInstanceId) + "/runtime/preflight", csrf, {
        method: "POST", signal, body: JSON.stringify({
          target: { appId: item.appId, environment: "prod" }, action: "promote", releaseId: item.releaseId,
        }),
      });
      verifyPlan(plan, { dev, prod });
      // The inbox and managed installations refresh independently. Only pair
      // a permission snapshot with the exact release reviewed by preflight.
      if (item.productionReleaseId !== (prod?.releaseId ?? null)) throw new Error("state_changed");
      const blocked = !plan.canSubmit ? plan.checks.find(c => c.status === "failed")?.code ?? "preflight_failed" : undefined;
      return { plan, blocked, signature: JSON.stringify([key, plan.expectedState, plan.releaseImpact, plan.changes, plan.checks]) };
    },
  });
  // useDecision cancels an open confirmation when the reviewed snapshot
  // changes. Native focus restoration can run before the new preflight ends.
  useEffect(() => {
    if (dialog && openedFor.current !== key) {
      returnAfterUpdate.current = true;
      setChanged(true);
    }
  }, [dialog, key]);
  useEffect(() => {
    if (dialog || !returnAfterUpdate.current || !ready || editing) return;
    returnAfterUpdate.current = false;
    if (document.activeElement === document.body) trigger.current?.focus();
  }, [dialog, ready, editing]);
  const reason = error || review?.blocked;
  useEffect(() => {
    // Refresh is safe to activate even if the user repeats Enter. Some
    // desktop browsers skip buttons in their default Tab order.
    if (!dialog && !sending && reason && trigger.current &&
      (document.activeElement === document.body || document.activeElement === trigger.current))
      document.getElementById(reloadId)?.focus();
  }, [dialog, sending, reason, reloadId]);
  const denied = reason === "forbidden";
  // A retry clears the previous error before either read completes. Keep
  // cached request details hidden until both checks authorize this request.
  useEffect(() => {
    if (denied) {
      edit(false);
      onEdit(null);
      setAccessLost(true);
    } else if (review && !error) setAccessLost(false);
  }, [denied, review, error, onEdit]);
  // Keep the same focused control when a retry restores permission.
  const refreshButton = <Button id={reloadId} variant="secondary" disabled={sending} onClick={reload}
    aria-describedby={reason || accessLost ? errorId : undefined}>{t("refresh")}</Button>;
  if (denied || accessLost) return <>
    <Notice id={errorId} role="alert" tone="warning">{t(error && !denied ? "assigned.loadFailed" : "assigned.denied")}</Notice>
    <div key="actions" className="release-line">{refreshButton}</div>
  </>;
  const impact = review?.plan.releaseImpact;
  const notNewer = prod && item.releaseId !== prod.releaseId &&
    item.version.localeCompare(prod.version, "en", { numeric: true }) <= 0;
  const platform = Object.entries(item.productionPlatformPermissions);
  const other = item.requestedPermissions.filter(name => !name.startsWith("platform:"));
  const change = <div className="release-confirm">
    {review ? <strong>{prod?.version ?? t("first")} → {item.version}</strong> :
      <strong>{t("assigned.candidate", { version: item.version })}</strong>}
    <p>{t("assigned.evidence", { passed: item.passed, skipped: item.notRun })}</p>
    {review && <p><DatabaseImpact installed={!!prod} value={impact?.pendingMigrations} /></p>}
    {(other.length > 0 || !platform.length) && <p>{t("assigned.permissions")} {other.join(", ") || t("assigned.none")}</p>}
    {platform.length > 0 && <>
      {review && <>
        <strong>{t("assigned.currentPermissions")}</strong>
        <ul aria-label={t("assigned.currentPermissions")}>
          {platform.map(([name, status]) => <li key={name}>
            <PermissionName name={name} /> <span>{t(platformLabels[status])}</span>
          </li>)}
        </ul>
      </>}
      <p className="release-caution">{t("assigned.platformReview")}</p>
    </>}
    {item.requestedPermissions.some(name => name.startsWith("app:")) &&
      <p className="release-caution">{t("assigned.providerReview")}</p>}
    {notNewer && <p>{t("notNewer")}</p>}
    {impact && prod && <MigrationFiles value={impact.pendingMigrations} />}
    {impact?.sharedApi && <p>{t("assigned.sharedApi", {
      added: impact.sharedApi.added.length, changed: impact.sharedApi.changed.length, removed: impact.sharedApi.removed.length,
    })}</p>}
  </div>;
  return <>
    {dialog}
    <ReviewHeading name={t("reviewTitle", { name: item.name, version: item.version })} />
    <RequestSummary item={item} releaseId={item.releaseId} update={!!prod} />
    <PromotionRequest dev={dev} csrf={csrf} refresh={refresh} previousDraft={previousDraft} disabled={stale || sending} onEdit={value => { edit(value !== null); onEdit(value); }} onRejection={onRejection} />
    <section className="release-panel release-impact">
      <h2>{t("effect.title")}</h2>
      {change}
      <details className="release-identifiers">
        <summary>{t("assigned.identifiers")}</summary>
        <code>{item.appInstanceId}</code><code>{item.releaseId}</code>
        <code>{item.sourceCommit}</code><code>{item.imageId}</code>
      </details>
    </section>
    {impact && <ConnectionImpact value={impact} />}
    {reason && <Notice id={errorId} role="alert" tone="warning">{t("issues." + reason, { defaultValue: t("issues.unknown") })}</Notice>}
    {changed && <Notice id={changedId} role="status" tone="warning">{t("assigned.reviewChanged")}</Notice>}
    <div key="actions" className="release-line">
      {refreshButton}
      <Button variant="primary" disabled={!ready || editing} aria-describedby={changed ? changedId : undefined}
        onClick={event => {
          setChanged(false);
          openedFor.current = key;
          trigger.current = event.currentTarget;
          void promote(() => confirm({
            title: t("confirmTitle", { name: item.name }), body: change,
            confirmLabel: t("start"), returnFocus: trigger.current,
          }));
        }}>{t(sending ? "confirming" : "reviewFinal")}</Button>
    </div>
  </>;
}
