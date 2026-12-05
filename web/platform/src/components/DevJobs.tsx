import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { request } from "@miy/sdk";
import { Button } from "../ui";

type DevJob = {
  id: string;
  name: string;
  kind: "build" | "deployment";
  status: string;
  step: string;
  canCancel: boolean;
};

export function DevJobs({ csrf }: { csrf: string }) {
  const { t } = useTranslation("portal");
  const [jobs, setJobs] = useState<DevJob[]>();
  const [busy, setBusy] = useState("");
  const [message, setMessage] = useState("");
  const [failed, setFailed] = useState(false);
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
  const pending = jobs?.some(job => ["queued", "running", "receiving"].includes(job.status));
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
  return <section className="managed-apps-section" aria-labelledby="dev-jobs-title">
    <div className="managed-apps-section-heading">
      <h2 id="dev-jobs-title">{t("devJobs.title")}</h2>
      <Button onClick={() => void refresh()}>{t("devJobs.refresh")}</Button>
    </div>
    {message && <p role="status">{message}</p>}
    {failed ? <p role="alert">{t("devJobs.loadFailed")}</p> :
      !jobs ? <p role="status">{t("managedApps.loading")}</p> : jobs.length ? <ul className="managed-official-grid">
        {jobs.map(job => <li key={job.id} className="managed-official-app">
          <div className="managed-official-identity">
            <strong>{job.name} · {t(`devJobs.${job.kind}`)}</strong>
            <span>{t(`devJobs.states.${job.step === "cancelled" ? "cancelled" : job.status}`, { defaultValue: job.status })} · <code>{job.step}</code></span>
            <small><code>{job.id}</code></small>
          </div>
          {job.canCancel && <Button disabled={!!busy} onClick={() => void cancel(job)}>{t("devJobs.cancel")}</Button>}
        </li>)}
      </ul> : <p>{t("devJobs.empty")}</p>}
  </section>;
}
