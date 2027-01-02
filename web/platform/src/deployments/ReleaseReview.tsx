import { useLayoutEffect, useRef, useState } from "react";
import { Link } from "@tanstack/react-router";
import { CheckCircle2, ChevronLeft, RefreshCw, TriangleAlert } from "lucide-react";
import { useTranslation } from "react-i18next";
import { isApiError, type AppDetail, type Installation } from "@miy/sdk";
import { LoadError, StaleNotice } from "../components/LoadState";
import { MigrationDiagnostic } from "../components/RuntimeHealth";
import { PortalAppLinks } from "../components/PortalAppLinks";
import { changesSharedApi } from "../components/SharedApiChanges";
import { useReviewFeedback } from "./useReviewFeedback";
import { useAdminAppRead } from "../data/admin-apps";
import { useUser } from "../data/session";
import { formatDateTime } from "../platform/time/time-utils";
import type { DirectoryOption } from "@miy/ui";
import { AppMark, Button, EmptyState, Loading, Notice, useConfirm } from "../ui";
import { PendingContext, PromotionHistory } from "./PromotionHistory";
import { ReviewHeading, useReviewTitle } from "./review-focus";
import { ReviewLink } from "./ReviewLink";
import { RecordAcceptance } from "./Acceptance";
import { ReleaseAudience, useAudience, useAudienceLabel } from "./ReleaseAudience";
import { DatabaseImpact, ReleaseImpact, PlanChecks, ProductionReadiness } from "./ReleaseImpact";
import { closedRequest, personLabel, instancePath, isLive, readPair, running, testable, type Pair } from "./releases";
import { usePromotion } from "./usePromotion";
import { ConnectionImpact, PromotionRequest, RequestSummary, useRejection } from "./PromotionRequest";
import { decidedRequest } from "./review";

export function ReleaseReview({ uuid, csrf, back, requested }: {
  uuid: string; csrf: string; requested: unknown; back: { q?: string; view?: string };
}) {
  const { t } = useTranslation("deployments");
  const read = useAdminAppRead<AppDetail>(instancePath(uuid), 5000);
  const denied = isApiError(read.error) && [401, 403, 404].includes(read.error.status ?? 0);
  const pair = !denied && read.data && readPair(read.data, uuid);
  useReviewTitle(pair ? [t("review"), pair.dev.name, pair.dev.version].join(" · ") : t("review"));
  const [revision, setRevision] = useState(0);
  const expired = !!pair && requested !== undefined && requested !== pair.dev.releaseId;
  const current = pair && !expired ? pair.dev : undefined;
  // A reviewer can open the latest release while a decision is in flight.
  // Report the outcome against the release that was actually submitted.
  const target = JSON.stringify([useUser().id, uuid, !!pair && pair.dev.canPromote]);
  const rejection = useRejection(target, current?.promotionRequest?.id, pair ? pair.dev.releaseId : undefined);
  const feedback = useReviewFeedback(uuid, pair ? pair.dev.releaseId : undefined,
    current?.promotionRequest, !!pair && pair.dev.canPromote);
  return <section className="release-detail" id={feedback.region} tabIndex={-1}>
    <div className="release-detail-nav">
      <Link to="/admin/deployments" search={back}><ChevronLeft size={16} />{t("back")}</Link>
      <div>
        {pair && !expired && <>
          {pair.dev.canManage && <PromotionHistory key={uuid} uuid={uuid} name={pair.dev.name} stale={!!read.error} />}
          <ReviewLink key={pair.dev.releaseId} uuid={uuid} releaseId={pair.dev.releaseId} />
        </>}
        <Button size="sm" variant="ghost" onClick={() => { setRevision(n => n + 1); void read.refresh(); }}><RefreshCw size={14} />{t("refresh")}</Button>
      </div>
    </div>
    {read.error && (pair ? <StaleNotice updatedAt={read.updatedAt} onRetry={read.refresh} /> :
      <LoadError message={t("loadFailed")} onRetry={read.refresh} />)}
    {rejection.previousPhase === "sending" &&
      <p data-review-result tabIndex={-1} role="status">{t("closed.waitingPrevious")}</p>}
    {rejection.previousPhase === "rejected" &&
      <Notice data-review-result tabIndex={-1} role="status" tone="success">{t("closed.rejectedPrevious")}</Notice>}
    {rejection.previousPhase === "unknown" && !feedback.recovery &&
      <Notice role="alert" tone="warning">{t("closed.unknownPrevious")}</Notice>}
    {expired && feedback.recovery}
    {pair && expired ?
      <Notice role="alert" tone="warning" actions={<Link className="ui-button ui-button-sm ui-button-secondary"
        to="/admin/deployments/$appId" params={{ appId: uuid }}
        search={{ ...back, release: pair.dev.releaseId }}>{t("latest")}</Link>}>
        <strong>{t("expiredLink")}</strong>
        <p>{t("currentDev", { name: pair.dev.name, version: pair.dev.version })} <code>{pair.dev.releaseId}</code></p>
      </Notice> :
      pair ? <ReviewPage key={pair.dev.id} rejection={rejection} feedback={feedback} pair={pair} csrf={csrf} revision={revision} stale={!!read.error} refresh={read.refresh} /> :
      !read.error && (read.data ? <EmptyState title={t("missing")} /> : <Loading />)}
  </section>;
}

function Evidence({ dev, csrf, refresh, disabled, allowRecord }: {
  dev: Installation; csrf: string; refresh: () => void; disabled: boolean; allowRecord: boolean;
}) {
  const { t } = useTranslation("deployments");
  const entry = dev.acceptance;
  const passed = entry?.structured ? entry.checks.filter(check => check.result === "passed") : [];
  const missing = entry?.structured ? entry.checks.filter(check => check.result !== "passed") : [];
  const list = (checks: typeof passed) => <ul className="release-evidence">
    {checks.map((check, index) => <li key={index}>
      <strong>{check.scope}</strong> <span className="release-muted">· {check.actor}</span>
      <p>{check.evidence}</p>
    </li>)}
  </ul>;
  return <section className="release-panel">
    <div className="release-line">
      <h2>{t("evidence")}</h2>
      {allowRecord && testable(dev) &&
        <RecordAcceptance dev={dev} csrf={csrf} refresh={refresh} disabled={disabled} />}
    </div>
    {!entry ? <p className="release-muted">{t("noRecord")}</p> : <>
      {missing.length > 0 && <details className="release-missing">
        <summary>
          <TriangleAlert size={18} aria-hidden="true" />
          <span><b>{t("checksMissing", { total: missing.length })}</b><span>{missing.map(check => check.scope).join(", ")}</span></span>
        </summary>
        {list(missing)}
      </details>}
      {!entry.structured && <Notice tone="warning">{t("noteOnly")}</Notice>}
      {entry.structured ? <details>
        <summary>{t("checksPassed", { total: passed.length })}</summary>
        {list(passed)}
        <p className="release-note">{entry.note}</p>
        <p className="release-muted">{personLabel(entry.recordedBy, entry.recordedByName)} · {formatDateTime(entry.checkedAt, { dateStyle: "short", timeStyle: "short" })}</p>
      </details> : <p className="release-note">{entry.note}</p>}
    </>}
  </section>;
}

function LastDecision({ dev, live = false }: { dev: Installation; live?: boolean }) {
  const { t } = useTranslation("deployments");
  const item = closedRequest(dev);
  if (!item) return null;
  return <Notice data-last-decision tabIndex={-1} tone={live ? "info" : "warning"} role="status">
    <strong>{t((live ? "closed.previous." : "closed.") + item.decision)}</strong>
    {!live && <p>{t(item.decision === "rejected" ? "closed.declined" : "closed.cancelled")}</p>}
    {item.decision === "rejected" && dev.promotionRejection &&
      <p className="release-note">{t("history.reason")} · {dev.promotionRejection}</p>}
  </Notice>;
}

function ReviewPage({ pair, csrf, stale, refresh, revision, feedback, rejection }: {
  feedback: ReturnType<typeof useReviewFeedback>;
  rejection: ReturnType<typeof useRejection>;
  pair: Pair; csrf: string; stale: boolean; revision: number; refresh: () => Promise<void>;
}) {
  const { dev, prod } = pair;
  const { t } = useTranslation("deployments");
  const { confirm, cancel, dialog } = useConfirm();
  const trigger = useRef<HTMLButtonElement>(null);
  const { review, tracker, sending, error, ready, reload, stopped, promote } = usePromotion(pair, csrf, stale, refresh, cancel, revision);
  const uuid = dev.appInstanceId!;
  const reason = error || stopped || review?.blocked;
  const [added, setAdded] = useState<DirectoryOption[]>([]);
  const audience = useAudience(review, added);
  const { label: people, name: onlyGroup } = useAudienceLabel(audience);
  const canView = !stale && !tracker.receipt;
  const retest = !dev.acceptance || !dev.acceptance.structured || review?.blocked === "release_not_accepted" ||
    dev.acceptance.checks.some(check => check.result === "not_run");
  const untested = dev.acceptance?.checks?.filter(check => check.result !== "passed").length ?? 0;
  const extra = !dev.acceptance?.structured || untested > 0;
  // Deploying without every check is a choice about this exact record.
  const record = JSON.stringify([dev.releaseId, dev.acceptance]);
  const [accepted, accept] = useState("");
  const requested = review?.permissions.filter(item => item.status === "added").length ?? 0;
  const restore = prod && !running(prod);
  const notNewer = prod && dev.version.localeCompare(prod.version, "en", { numeric: true }) <= 0 && dev.releaseId !== prod.releaseId;
  const healthy = isLive(pair);
  const operation = prod?.lastOperation;
  const liveJob = operation?.action === "promote" ? operation : undefined;
  const activeJob = tracker.receipt ? tracker.job :
    liveJob?.status === "running" || liveJob?.status === "queued" ? liveJob :
    tracker.job?.releaseId === dev.releaseId ? tracker.job : liveJob;
  const completed = activeJob?.status === "succeeded" && activeJob.releaseId === dev.releaseId && healthy;
  const failed = activeJob?.status === "failed" && activeJob.releaseId === dev.releaseId;
  const pending = !!tracker.receipt || activeJob?.status === "queued" || activeJob?.status === "running";
  const waiting = !pending && !healthy && tracker.job?.status === "succeeded" &&
    tracker.job.releaseId === dev.releaseId && !dev.appDisabled;
  const closed = closedRequest(dev);
  const item = dev.promotionRequest;
  const formId = item?.id;
  const openedFor = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (dialog) {
      openedFor.current ??= feedback.form;
      return;
    }
    const changed = openedFor.current && openedFor.current !== feedback.form;
    openedFor.current = null;
    if (!changed) return;
    // A withdrawn request invalidates the dialog and removes its opener.
    // An Enter key intended for that dialog must not start a direct deployment.
    const root = document.getElementById(feedback.region);
    const active = document.activeElement;
    if (active === document.body || active === root || active === trigger.current) {
      const status = root?.querySelector<HTMLElement>("[data-last-decision]");
      (status ?? root?.querySelector<HTMLElement>(".release-detail-head") ?? root)?.focus();
    }
  }, [dialog, feedback.form, feedback.region]);
  const clear = !!review && !reason && !failed;
  const blocked = (extra && accepted !== record) || stale || pending || waiting || rejection.phase === "sending" || !ready ||
    feedback.editing || !!feedback.waiting || (!!feedback.recovery && !formId);
  const settings = <div className="release-config">
    <Link to="/admin/apps/$appId/$tab" params={{ appId: uuid, tab: "access" }} search={{ environment: "prod" }}>{t("access")}</Link>
    {prod && <Link to="/admin/apps/$appId/$tab" params={{ appId: uuid, tab: "installations" }} search={{ environment: "prod" }}>{t("approvals")}</Link>}
    <Link to="/admin/apps/$appId/$tab" params={{ appId: uuid, tab: "runtime" }}
      search={{ environment: prod && running(dev) && dev.health?.status === "healthy" ? "prod" : "dev" }}>
      {t("runtimePage")}
    </Link>
  </div>;

  const cancelledFor = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (!cancelledFor.current || sending || dialog) return;
    const same = cancelledFor.current === feedback.form;
    cancelledFor.current = null;
    // The dialog's normal focus restoration can run while the button is
    // disabled. Retry after the operation settles, only for the same review.
    const active = document.activeElement;
    if (same && (active === document.body || active === document.getElementById(feedback.region)))
      trigger.current?.focus();
  }, [dialog, sending, feedback.form, feedback.region]);

  async function ask() {
    const decided = review && decidedRequest(review.plan, dev);
    const api = review?.plan.releaseImpact.sharedApi;
    const approved = await confirm({
      title: t(restore ? "confirmRestore" : "confirmTitle", { name: dev.name }),
      body: <div className="release-confirm">
        <dl className="release-facts">
          <dt>{t("confirm.version")}</dt>
          <dd>{prod ? prod.version + " → " + dev.version : dev.version}</dd>
          <dt>{t("confirm.owner")}</dt>
          <dd>{dev.ownerName ?? dev.ownerSubject ?? dev.appKey ?? dev.appId}</dd>
          <dt>{t("confirm.people")}</dt><dd>{people}</dd>
          <dt>{t("effect.data")}</dt>
          <dd><DatabaseImpact installed={!!prod} value={review?.plan.releaseImpact.pendingMigrations} /></dd>
        </dl>
        {!decided && <>
          <LastDecision dev={dev} />
          <p className="release-caution">{t(dev.promotionRequest ? "closed.otherRequest" : "closed.directNotice")}</p>
        </>}
        {failed && <p className="release-caution">{t("repeatFailure")}</p>}
        {requested > 0 && <p>{t("additional", { count: requested })}</p>}
        {api && changesSharedApi(api) && <p>{t("sharedApi.summary", {
          added: api.added.length, changed: api.changed.length, removed: api.removed.length,
        })}</p>}
        {extra && <p>{t(dev.acceptance?.structured ? "skipped" : "noteOnly", { count: untested })}</p>}
        {notNewer && <p>{t("notNewer")}</p>}
        {restore && <p>{t("restore")}</p>}
      </div>,
      confirmLabel: t(restore ? "startRestore" : "start"), returnFocus: trigger.current,
    });
    if (!approved) cancelledFor.current = feedback.form;
    return approved;
  }

  return <>
    <header tabIndex={-1} className="release-detail-head">
      <AppMark iconKey={dev.iconKey} mark={Array.from(dev.name)[0] ?? "?"} size="lg" colorKey={dev.appId} />
      <div>
        <ReviewHeading name={t("reviewTitle", { name: dev.name, version: dev.version })} />
        <p>{[
          item ? item.actorName ?? item.actor : dev.ownerName ?? dev.ownerSubject,
          item && formatDateTime(item.submittedAt, { dateStyle: "medium", timeStyle: "short" }),
          prod ? t("fromVersion", { version: prod.version }) : t("first"),
        ].filter(Boolean).join(", ")}</p>
      </div>
      <div className="release-apps">
        <PortalAppLinks release app={dev} ready={running(dev)} label={t("openDev")} primaryClass="ui-button ui-button-secondary" />
        {prod && <PortalAppLinks release app={prod} ready={running(prod)} label={t("openProd")} primaryClass="ui-button ui-button-secondary" />}
      </div>
    </header>
    <div className="release-columns">
      <div className="release-column">
        {rejection.phase === "unknown" && <Notice role="alert" tone="warning">{t("assigned.unknownRejection")}</Notice>}
        {rejection.phase === "rejected" && <Notice data-review-result tabIndex={-1} role="status" tone="success">{t("assigned.rejected")}</Notice>}
        {rejection.phase === "sending" && !dev.promotionRequest && <p data-review-result tabIndex={-1} role="status">{t("assigned.rejecting")}</p>}
        {closed && <LastDecision dev={dev} live={healthy} />}
        {dev.canManage && canView && dev.promotionRequest && rejection.phase !== "rejected" &&
          <PendingContext key={"context-" + dev.promotionRequest.id} uuid={uuid} requestId={dev.promotionRequest.id} refresh={refresh} />}
        {!rejection.previousPhase && feedback.waiting}
        {feedback.recovery}
        {item && rejection.phase !== "rejected" && <RequestSummary item={item} releaseId={dev.releaseId} update={!!prod} />}
        {review && !waiting && <ConnectionImpact value={review.plan.releaseImpact} />}
        <Evidence dev={dev} csrf={csrf} refresh={refresh} disabled={!canView || sending} allowRecord={retest && !healthy} />
        {review && !waiting && <ReleaseImpact review={review} prod={prod} />}
        {healthy && !stale && !pending && <ProductionReadiness pair={pair} revision={revision} />}
        <details className="release-panel release-identifiers">
          <summary>{t("sources")}</summary>
          <dl>
            <dt>{t("instance")}</dt><dd><code>{uuid}</code></dd>
            <dt>{t("appKey")}</dt><dd><code>{dev.appKey ?? dev.appId}</code></dd>
            {dev.ownerSubject && <><dt>{t("confirm.owner")}</dt><dd><code>{dev.ownerSubject}</code></dd></>}
            <dt>{t("release")}</dt><dd><code>{dev.releaseId}</code></dd>
            <dt>{t("candidateCommit")}</dt><dd><code>{dev.sourceCommit || "—"}</code></dd>
            <dt>{t("candidateImage")}</dt><dd><code>{dev.imageId || "—"}</code></dd>
            {prod && <><dt>{t("liveCommit")}</dt><dd><code>{prod.sourceCommit || "—"}</code></dd>
              <dt>{t("liveImage")}</dt><dd><code>{prod.imageId || "—"}</code></dd></>}
            {activeJob && <><dt>{t("jobId")}</dt><dd><code>{activeJob.id}</code></dd></>}
          </dl>
          {review && <PlanChecks review={review} />}
        </details>
      </div>
      <aside className="release-panel release-action" aria-label={t("review")}>
        <h2>{t(clear && !tracker.error && !waiting && !pending && !healthy ? "who.title" : "review")}</h2>
        {stale ? <Notice tone="warning">{t("issues.state_changed")}</Notice> :
          tracker.error ? <>
            <Notice role="alert" tone="warning">{t("issues.unverified_job")}</Notice>
            <Button onClick={tracker.check}>{t("checkJob")}</Button>
            {tracker.receipt && <p>{t("requestId")} <code>{tracker.receipt.requestId}</code></p>}
          </> : waiting ? <Notice role="status" tone="warning">
            <strong>{t("checkingInstall")}</strong>
            <p>{t("checkActual")}</p>
          </Notice> : pending ? <div role="status" className="release-progress">
            <span className="ui-spinner" /><strong>{t("inProgress")}</strong>
            <p>{t("steps." + (activeJob?.step ?? "queued"), { defaultValue: t("steps.working") })}</p>
          </div> : completed || healthy ?
            <div role="status" className="release-complete">
              <CheckCircle2 size={23} />
              <strong>{t(completed ? "deployed" : "current", { version: dev.version })}</strong>
            </div> :
            <>
              {failed && <Notice role="alert" tone="danger">
                <strong>{t("failed")}</strong>
                <p>{t("issues." + activeJob.errorCode, { defaultValue: t("issues.unknown") })}</p>
                <code>{activeJob.errorCode}</code>
                <MigrationDiagnostic failure={activeJob.migrationFailure} />
              </Notice>}
              {reason && <Notice role="alert" tone={reason === "untested" ? "info" : "warning"}>
                {t("issues." + reason, { defaultValue: t("issues.unknown") })}
              </Notice>}
              {!reason && !review && <Loading>{t("checking")}</Loading>}
              {review && !reason && <>
                <ReleaseAudience uuid={uuid} choice={audience} disabled={stale || sending} onChange={setAdded} />
                {restore && <Notice tone="warning">{t("restore")}</Notice>}
                {notNewer && <Notice tone="warning">{t("notNewer")}</Notice>}
                {!formId && feedback.recovery && dev.canPromote && <p className="release-caution">{t("closed.discardFirst")}</p>}
                {extra && <label className="release-accept">
                  <input type="checkbox" checked={accepted === record} disabled={sending} onChange={event => accept(event.target.checked ? record : "")} />
                  {t(dev.acceptance?.structured ? "acceptMissing" : "acceptNote", { total: untested })}
                </label>}
                <Button variant="primary" disabled={blocked} onClick={event => {
                  trigger.current = event.currentTarget;
                  void promote(ask, audience.everyone ? [] : audience.added.map(group => group.id));
                }}>{t(sending ? "confirming" : restore ? "reviewRestore" : closed ? "closed.direct" : onlyGroup ? "deployTo" : "reviewFinal", { name: onlyGroup })}</Button>
              </>}
              {(error || review?.blocked) && <Button onClick={reload} disabled={sending}>{t("recheck")}</Button>}
            </>}
        {formId && rejection.phase !== "rejected" && <PromotionRequest key={feedback.form} dev={dev} csrf={csrf} refresh={refresh}
          disabled={stale || sending || pending || waiting || !!feedback.waiting}
          previousDraft={!!feedback.recovery} onEdit={feedback.onEdit}
          onRejection={(id, phase) => { feedback.onResult(id, phase); rejection.update(id, phase); }} />}
        {(!clear || pending || waiting || healthy) && settings}
      </aside>
    </div>
    {dialog}
  </>;
}
