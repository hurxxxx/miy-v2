import { useCallback, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, ChevronRight, Copy } from "lucide-react";
import { request } from "@miy/sdk";
import { formatDateTime } from "../platform/time/time-utils";
import { Badge, Button, type Tone } from "../ui";

type DevJob = {
  id: string;
  appId: string;
  name: string;
  kind: "build" | "deployment";
  status: string;
  step: string;
  canCancel: boolean;
  createdAt: string;
  finishedAt: string | null;
  errorCode: string | null;
  version: string | null;
};

const ACTIVE = ["queued", "running", "receiving"];
const RECENT_FAILURE_MS = 7 * 24 * 60 * 60 * 1000;
const TONES: Record<string, Tone> = { queued: "info", receiving: "info", running: "info", succeeded: "success", failed: "danger" };

const cancelled = (job: DevJob) => job.step === "cancelled";
const state = (job: DevJob) => cancelled(job) ? "cancelled" : job.status;
const endedAt = (job: DevJob) => job.finishedAt ?? job.createdAt;

// The page opens on work that may still need the developer: jobs in flight, and
// a failure from the last week that no later build or deployment of that app replaced.
function needsAttention(jobs: DevJob[]) {
  const latest = new Map<string, DevJob>();
  for (const job of jobs) {
    if (cancelled(job)) continue;
    const key = `${job.appId}:${job.kind}`;
    const seen = latest.get(key);
    if (!seen || Date.parse(job.createdAt) > Date.parse(seen.createdAt)) latest.set(key, job);
  }
  const since = Date.now() - RECENT_FAILURE_MS;
  return new Set(jobs.filter(job => ACTIVE.includes(job.status)
    || (job.status === "failed" && latest.get(`${job.appId}:${job.kind}`) === job && Date.parse(endedAt(job)) > since)));
}

export function DevJobs({ csrf }: { csrf: string }) {
  const { t } = useTranslation("portal");
  const [jobs, setJobs] = useState<DevJob[]>();
  const [busy, setBusy] = useState("");
  const [message, setMessage] = useState("");
  const [failed, setFailed] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const historyId = useId();
  const version = useRef(0);
  const refresh = useCallback(async () => {
    const read = ++version.current;
    try {
      const result = await request<{ jobs: DevJob[] }>("/api/v1/dev/jobs");
      if (!Array.isArray(result.jobs)) throw new Error("invalid_dev_jobs");
      if (read === version.current) {
        setJobs(result.jobs);
        setFailed(false);
      }
    } catch {
      if (read === version.current) setFailed(true);
    }
  }, []);
  useEffect(() => {
    void refresh();
    return () => { version.current++; };
  }, [refresh]);
  const pending = jobs?.some(job => ACTIVE.includes(job.status));
  useEffect(() => {
    if (!pending) return;
    const timer = window.setInterval(() => void refresh(), 5000);
    return () => window.clearInterval(timer);
  }, [pending, refresh]);
  async function cancel(job: DevJob) {
    setBusy(job.id);
    setMessage("");
    try {
      await request(`/api/v1/dev/jobs/${job.id}/cancel`, csrf, { method: "POST" });
      setMessage(t("devJobs.cancelled", { name: job.name }));
    } catch (error) {
      setMessage(t(error instanceof Error && error.message === "job_not_cancellable" ? "devJobs.claimed" : "devJobs.cancelFailed"));
    } finally {
      await refresh();
      setBusy("");
    }
  }
  async function copyId(job: DevJob) {
    try {
      await navigator.clipboard.writeText(job.id);
      setMessage(t("devJobs.idCopied", { id: job.id }));
    } catch {
      setMessage(t("devJobs.idCopyFailed", { id: job.id }));
    }
  }
  const row = (job: DevJob) => {
    // A step or error code only helps while the job is unfinished or after it failed.
    const detail = job.status !== "succeeded" && !cancelled(job);
    return <li key={job.id} className="dev-job">
      <Badge tone={TONES[state(job)] ?? "neutral"}>{t(`devJobs.states.${state(job)}`, { defaultValue: job.status })}</Badge>
      <span className="dev-job-title">
        <strong>{job.name} · {t(`devJobs.${job.kind}`)}</strong>
        {detail && job.step !== job.status && <span>{t("devJobs.step")} <code>{job.step}</code></span>}
        {detail && job.errorCode && <span>{t("devJobs.error")} <code>{job.errorCode}</code></span>}
      </span>
      <span className="dev-job-meta">
        {job.version && <span className="dev-job-version">v{job.version}</span>}
        <time dateTime={endedAt(job)}>{formatDateTime(endedAt(job), { dateStyle: "short", timeStyle: "short" })}</time>
        <Button size="sm" variant="ghost" className="dev-job-id" title={job.id} aria-label={t("devJobs.copyId", { id: job.id.slice(0, 8) })} onClick={() => void copyId(job)}>
          <Copy size={14} aria-hidden="true" /><code>{job.id.slice(0, 8)}</code>
        </Button>
        {job.canCancel && <Button size="sm" className="dev-job-cancel" disabled={!!busy} onClick={() => void cancel(job)}>{t("devJobs.cancel")}</Button>}
      </span>
    </li>;
  };
  const attention = needsAttention(jobs ?? []);
  const current = (jobs ?? []).filter(job => attention.has(job));
  const history = (jobs ?? []).filter(job => !attention.has(job));
  return <section className="managed-apps-section" aria-labelledby="dev-jobs-title">
    <div className="dev-jobs-heading">
      <h2 id="dev-jobs-title">{t("devJobs.title")}</h2>
      <Button size="sm" onClick={() => void refresh()}>{t("devJobs.refresh")}</Button>
    </div>
    {message && <p role="status" className="dev-jobs-message">{message}</p>}
    {failed ? <p role="alert">{t("devJobs.loadFailed")}</p> :
      !jobs ? <p role="status">{t("managedApps.loading")}</p> : <>
        {current.length > 0 && <ul className="dev-jobs-list" aria-label={t("devJobs.current")}>{current.map(row)}</ul>}
        <div className="dev-jobs-summary">
          {current.length === 0 && <span>{t(jobs.length ? "devJobs.idle" : "devJobs.empty")}</span>}
          {history.length > 0 && <Button size="sm" variant="ghost" aria-expanded={historyOpen} aria-controls={historyId} onClick={() => setHistoryOpen(open => !open)}>
            {historyOpen ? <ChevronDown size={14} aria-hidden="true" /> : <ChevronRight size={14} aria-hidden="true" />}
            {t(historyOpen ? "devJobs.hideHistory" : "devJobs.showHistory", { total: history.length })}
          </Button>}
        </div>
        {historyOpen && history.length > 0 && <ul id={historyId} className="dev-jobs-list" aria-label={t("devJobs.history")}>{history.map(row)}</ul>}
      </>}
  </section>;
}
