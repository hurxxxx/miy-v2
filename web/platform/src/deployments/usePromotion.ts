import { useCallback, useEffect, useRef, useState } from "react";
import { isApiError, request, type RuntimeJob, type RuntimeJobPage } from "@miy/sdk";
import { useUser } from "../data/session";
import { requestId } from "../lib/paths";
import { currentPair, installationKey, instancePath, issue, type Pair } from "./releases";
import { blocker, readReview, type Review } from "./review";

type Receipt = { requestId: string; releaseId: string; jobId?: string };

function recall(key: string): Receipt | undefined {
  try {
    const value = JSON.parse(sessionStorage.getItem(key) || "null");
    if (typeof value?.requestId === "string" && typeof value.releaseId === "string" &&
      (value.jobId === undefined || typeof value.jobId === "string")) return value;
  } catch { /* Browser storage may be disabled. */ }
}
function remember(key: string, receipt?: Receipt) {
  try {
    if (receipt) sessionStorage.setItem(key, JSON.stringify(receipt));
    else sessionStorage.removeItem(key);
  } catch { /* Remain usable in memory. */ }
}

function checkJob(job: RuntimeJob, app: string, receipt: Receipt) {
  if (!job?.id || job.appId !== app || job.environment !== "prod" || job.action !== "promote" ||
    job.releaseId !== receipt.releaseId || job.requestId !== receipt.requestId ||
    (receipt.jobId && receipt.jobId !== job.id) || !["queued", "running", "succeeded", "failed"].includes(job.status)) {
    throw new Error("unverified_job");
  }
  return job;
}

// A lost POST response can mean the worker is already running. Only repeat a
// scoped GET, even after reloading the tab. Never reissue the deployment here.
async function lookup(app: string, receipt: Receipt, signal: AbortSignal) {
  if (receipt.jobId) return request<RuntimeJob>("/api/v1/runtime/jobs/" + encodeURIComponent(receipt.jobId), undefined, { signal });
  const query = new URLSearchParams({ appId: app, environment: "prod", requestId: receipt.requestId });
  const page = await request<RuntimeJobPage>("/api/v1/runtime/jobs?" + query, undefined, { signal });
  if (page.jobs?.length !== 1) throw new Error("unverified_job");
  return page.jobs[0];
}

function useReceipt(pair: Pair, refresh: () => Promise<void>) {
  const { dev } = pair;
  const user = useUser();
  const key = "miy.promotion:" + user.id + ":" + dev.appInstanceId;
  const [receipt, setReceipt] = useState(() => recall(key));
  const [job, setJob] = useState<RuntimeJob>();
  const [error, setError] = useState("");
  const [retry, setRetry] = useState(0);
  const save = useCallback((next?: Receipt) => {
    remember(key, next);
    setReceipt(next);
    setError("");
    if (!next) setJob(undefined);
  }, [key]);

  useEffect(() => {
    if (!receipt) return;
    const read = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    async function watch(target: Receipt) {
      try {
        const next = checkJob(await lookup(dev.appId, target, read.signal), dev.appId, target);
        if (read.signal.aborted) return;
        setJob(next);
        if (next.status === "succeeded" || next.status === "failed") {
          await refresh();
          if (read.signal.aborted) return;
          remember(key);
          setReceipt(undefined);
        } else {
          const known = { ...target, jobId: next.id };
          remember(key, known);
          timer = setTimeout(() => void watch(known), 1200);
        }
      } catch (caught) {
        if (!read.signal.aborted) setError(issue(caught));
      }
    }
    void watch(receipt);
    return () => { clearTimeout(timer); read.abort(); };
  }, [key, receipt, retry, dev.appId, refresh]);

  return { receipt, job, error, save, key, check: () => { setError(""); setRetry(n => n + 1); } };
}

const pairKey = ({ dev, prod }: Pair) => JSON.stringify([installationKey(dev), installationKey(prod)]);

export function usePromotion(pair: Pair, csrf: string, stale: boolean, refresh: () => Promise<void>, cancel: () => void, revision: number) {
  const { dev } = pair;
  const tracker = useReceipt(pair, refresh);
  const key = pairKey(pair);
  const stopped = blocker(pair);
  const [read, setRead] = useState<{ key: string; plan?: Review; error?: string }>();
  const [reading, setReading] = useState(0);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState("");
  const active = useRef<AbortController | null>(null);
  const eligible = !stale && !stopped && !tracker.receipt;
  useEffect(() => setError(""), [revision]);
  useEffect(() => {
    const run = new AbortController();
    active.current = run;
    if (eligible) {
      setRead(undefined);
      void readReview(pair, csrf, run.signal).then(plan => {
        if (!run.signal.aborted) setRead({ key, plan });
      }).catch(caught => {
        if (!run.signal.aborted) setRead({ key, error: issue(caught) });
      });
    }
    return () => { run.abort(); cancel(); };
  }, [key, eligible, csrf, cancel, reading, revision]);

  const review = eligible && read?.key === key ? read.plan : undefined;
  const failure = eligible && read?.key === key ? read.error : undefined;
  const ready = !!review?.plan.canSubmit && !review.blocked && !sending && !error;
  function reload() {
    setError("");
    setRead(undefined);
    setReading(n => n + 1);
    refresh();
  }

  async function promote(confirm: () => Promise<boolean>) {
    const run = active.current;
    if (!run || run.signal.aborted || !review || !ready || !dev.appInstanceId) return;
    setSending(true);
    let submitted: Receipt | undefined;
    try {
      if (!await confirm() || run.signal.aborted) return;
      // The server checks expectedState for prod. Additionally re-read the dev
      // release, test evidence, permissions and audience the person reviewed.
      const latest = await currentPair(dev.appInstanceId, run.signal);
      if (pairKey(latest) !== key || blocker(latest)) throw new Error("state_changed");
      const checked = await readReview(latest, csrf, run.signal);
      if (!checked.plan.canSubmit || checked.blocked || checked.signature !== review.signature)
        throw new Error(checked.blocked ?? "state_changed");
      if (run.signal.aborted) return;
      submitted = { requestId: requestId(), releaseId: dev.releaseId };
      remember(tracker.key, submitted);
      const result = checkJob(await request<RuntimeJob>(instancePath(dev.appInstanceId) + "/runtime", csrf, {
        method: "POST", body: JSON.stringify({
          action: "promote", environment: "prod", releaseId: dev.releaseId, confirmed: true,
          idempotencyKey: submitted.requestId, expectedState: review.plan.expectedState,
        }),
      }), dev.appId, submitted);
      tracker.save({ ...submitted, jobId: result.id });
    } catch (caught) {
      if (submitted && !(isApiError(caught) && caught.status && caught.status < 500 && caught.status !== 408)) {
        tracker.save(submitted);
      } else if (submitted || !run.signal.aborted) {
        if (submitted) remember(tracker.key);
        setError(issue(caught));
        refresh();
      }
    } finally {
      setSending(false);
    }
  }
  return { review, tracker, promote, sending, error: error || failure, ready, reload, stopped };
}
