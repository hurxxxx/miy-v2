import { useEffect, useRef, useState, type FormEvent } from "react";
import { ApiError, request } from "@miy/sdk";
import { useTranslation } from "react-i18next";
import { Dialog } from "@miy/ui";
import { Button, Field, Loading, Notice } from "../ui";
export type Job = {
  operation: Operation; target: string; id: string; state: string; error?: string;
  previousAppInstanceId?: string; updatedAt?: string;
};

export type Operation = "archive" | "verify" | "restore" | "purge" | "delete_app";
export type Resource = {
  kind: "database" | "app" | "job"; id: string; name: string; status?: string; appId?: string;
  owner?: string; appKey?: string; environment?: string; verifiedAt?: string; runtimeStatus?: string; archiveSha256?: string; job?: Job;
};
type Review = {
  target: string; operation: Operation; snapshot: string; canSubmit: boolean; blocker?: string;
  details: { appId?: string; appKey?: string; owner?: string; databaseId?: string; environment?: string;
    status?: string; runtimeStatus?: string; archiveSha256?: string };
};
const base = "/api/v1/admin/databases";

export function DatabaseReview({ resource, action, csrf, stale, close, onSubmitted }: {
  resource: Resource; action: Operation; csrf: string; stale: boolean;
  close: () => void; onSubmitted: (id: string) => void;
}) {
  const { t } = useTranslation("console");
  const [plan, setPlan] = useState<Review>();
  const [error, setError] = useState("");
  const [reason, setReason] = useState("");
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  const [requestId] = useState(() => crypto.randomUUID());
  const submitting = useRef(false);
  const irreversible = action === "purge" || action === "delete_app";
  const target = resource.id;
  const actionName = t(`databases.values.${action}`);
  const changed = t("databases.recheck");
  // A lost or changed inventory invalidates this review even if a later poll recovers.
  useEffect(() => {
    if (stale) setError(changed);
  }, [changed, stale]);

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    void request<Review>(base + "/preflight", csrf, {
      method: "POST", signal, body: JSON.stringify({ operation: action, target }),
    }).then(result => {
      if (signal.aborted) return;
      const details = result.details;
      if (!details || result.target !== target || result.operation !== action || typeof result.snapshot !== "string" || result.snapshot.length !== 64 ||
        (action === "delete_app" ? details.appId !== target : details.databaseId !== target) ||
        (details.environment ?? null) !== (resource.environment ?? null) ||
        (details.appKey ?? null) !== (resource.appKey ?? null) ||
        (details.appId ?? null) !== (resource.appId ?? null) ||
        (details.status ?? null) !== (resource.status ?? null) ||
        (details.runtimeStatus ?? null) !== (resource.runtimeStatus ?? null) ||
        (details.archiveSha256 ?? null) !== (resource.archiveSha256 ?? null) ||
        (action === "delete_app" && resource.owner !== details.owner)) {
        setError(changed);
        return;
      }
      setPlan(result);
    }).catch(() => { if (!signal.aborted) setError(changed); });
    return () => controller.abort();
  }, [action, target, csrf, resource, changed]);

  const ready = !!plan?.canSubmit && !stale && !error && !!reason.trim() && (!irreversible || typed === target);
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!ready || !plan || submitting.current) return;
    setBusy(true);
    submitting.current = true;
    try {
      const job = await request<{ id: string }>(base + "/jobs", csrf, { method: "POST",
        body: JSON.stringify({ operation: action, target, snapshot: plan.snapshot, requestId, confirmed: true, reason: reason.trim() }),
      });
      if (!job.id) throw new Error();
      onSubmitted(job.id);
    } catch (cause) {
      setError(cause instanceof ApiError ? t(`databases.values.${cause.code}`, { defaultValue: changed }) : t("databases.checkJobs"));
      setBusy(false);
    }
  }
  return <Dialog open title={t("databases.reviewTitle", { action: actionName })}
    description={resource.name + (resource.environment === "prod" || resource.environment === "dev"
      ? " · " + t(`environments.${resource.environment}`) : "")}
    closeLabel={t("databases.close")} dismissOnInteractOutside={false} onOpenChange={open => { if (!open && !busy) close(); }}>
    <form onSubmit={submit} className="db-review">
      <p>{t("databases.target")} <code>{target}</code></p>
      {resource.owner && <p>{t("databases.owner")} · {resource.owner}</p>}
      {stale || error ? <Notice role="alert" tone="danger">{stale ? t("databases.refreshFailed") : error}</Notice>
        : !plan ? <Loading>{t("databases.lookup")}</Loading>
        : !plan.canSubmit ? <Notice role="status" tone="warning">
          {plan.blocker ? t(`databases.values.${plan.blocker}`, { defaultValue: plan.blocker }) : changed}
        </Notice>
        : <>
          <Notice tone={irreversible ? "warning" : "info"}>{t(`databases.effect.${action}`)}</Notice>
          <Field label={t("databases.reason")}>
            <input required disabled={busy} maxLength={300} value={reason} onChange={e => setReason(e.target.value)} />
          </Field>
          {irreversible && <Field label={t("databases.typeId")}>
            <input required disabled={busy} autoComplete="off" value={typed} onChange={e => setTyped(e.target.value)} />
          </Field>}
        </>}
      <div className="db-actions">
        <Button disabled={busy} onClick={close}>{t("common:actions.cancel")}</Button>
        {plan?.canSubmit && !error && !stale && <Button type="submit" variant={irreversible ? "danger" : "primary"} disabled={!ready || busy}>
          {t("databases.request", { action: actionName })}
        </Button>}
      </div>
    </form>
  </Dialog>;
}
