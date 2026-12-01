import { useState, type FormEvent } from "react";
import { request } from "@miy/sdk";
import { useTranslation } from "react-i18next";
import { LoadError } from "../components/LoadState";
import { useAdminAppRead } from "../data/admin-apps";
import { Button, Field, Loading, Panel } from "../ui";

type Operation = "archive" | "verify" | "restore" | "purge" | "delete_app";
type Target = { operation: Operation; target: string };
type Database = {
  id: string;
  appId?: string;
  appKey?: string;
  environment?: string;
  status: string;
  verifiedAt?: string;
};
type App = { id: string; key: string; owner: string };
type Job = Target & {
  id: string;
  state: string;
  error?: string;
  previousAppInstanceId?: string;
};
type Inventory = {
  unclassifiedPhysicalOids: number[];
  databases: Database[];
  apps: App[];
  jobs: Job[];
};
type Review = Target & {
  snapshot: string;
  canSubmit: boolean;
  blocker?: string;
  details: {
    appKey?: string;
    owner?: string;
    environment?: string;
    appId?: string;
  };
};
const base = "/api/v1/admin/databases";
const operations = ["archive", "verify", "restore", "purge"] as const;

export function AdminDatabases({ csrf }: { csrf: string }) {
  const { t, i18n } = useTranslation("console");
  const inventory = useAdminAppRead<Inventory>(base, 5000);
  const [review, setReview] = useState<Review>();
  const [requestId, setRequestId] = useState("");
  const [reason, setReason] = useState("");
  const [typed, setTyped] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [submitted, setSubmitted] = useState("");
  const label = (code: string) =>
    t(`databases.values.${code}`, { defaultValue: code });

  async function preview(operation: Operation, target: string) {
    setError("");
    setSubmitted("");
    setReview(undefined);
    setPending(true);
    try {
      const result = await request<Review>(`${base}/preflight`, csrf, {
        method: "POST",
        body: JSON.stringify({ operation, target }),
      });
      setReview(result);
      setReason("");
      setTyped("");
      setRequestId(crypto.randomUUID());
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setPending(false);
    }
  }

  const irreversible =
    review?.operation === "purge" || review?.operation === "delete_app";
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (
      !review?.canSubmit ||
      pending ||
      !reason.trim() ||
      (irreversible && typed !== review.target)
    )
      return;
    setPending(true);
    setError("");
    try {
      const job = await request<{ id: string }>(`${base}/jobs`, csrf, {
        method: "POST",
        body: JSON.stringify({
          operation: review.operation,
          target: review.target,
          snapshot: review.snapshot,
          requestId,
          confirmed: true,
          reason: reason.trim(),
        }),
      });
      setSubmitted(job.id);
      setReview(undefined);
      await inventory.refresh();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setPending(false);
    }
  }

  return (
    <>
      {inventory.error && (
        <LoadError
          message={inventory.error.message}
          onRetry={inventory.refresh}
        />
      )}
      {!inventory.data && !inventory.error && <Loading />}
      {error && <p role="alert">{error}</p>}
      {submitted && (
        <p role="status">{t("databases.submitted", { id: submitted })}</p>
      )}
      {review && (
        <Panel title={t("databases.review")}>
          <form onSubmit={submit}>
            <p>
              <strong>{label(review.operation)}</strong> ·{" "}
              {review.details.appKey} {review.details.environment}{" "}
              {review.details.owner}
            </p>
            <p>
              <code>{review.target}</code>
            </p>
            {review.blocker && <p role="status">{label(review.blocker)}</p>}
            {review.canSubmit && (
              <>
                <p>{t(`databases.effect.${review.operation}`)}</p>
                <Field label={t("databases.reason")}>
                  <input
                    required
                    maxLength={300}
                    value={reason}
                    onChange={(e) => setReason(e.target.value)}
                  />
                </Field>
                {irreversible && (
                  <Field label={t("databases.typeId")}>
                    <input
                      required
                      autoComplete="off"
                      value={typed}
                      onChange={(e) => setTyped(e.target.value)}
                    />
                  </Field>
                )}
                <Button
                  type="submit"
                  variant={irreversible ? "danger" : "primary"}
                  disabled={
                    pending ||
                    !reason.trim() ||
                    (irreversible && typed !== review.target)
                  }
                >
                  {t("databases.confirm")}
                </Button>
              </>
            )}
            <Button disabled={pending} onClick={() => setReview(undefined)}>
              {t("common:actions.cancel")}
            </Button>
          </form>
        </Panel>
      )}
      {inventory.data && (
        <>
          <Panel title={t("databases.inventory")}>
            <table className="access-table">
              <thead>
                <tr>
                  <th>{t("databases.database")}</th>
                  <th>{t("databases.state")}</th>
                  <th>{t("databases.verified")}</th>
                  <th>{t("databases.review")}</th>
                </tr>
              </thead>
              <tbody>
                {inventory.data.databases.map((db) => (
                  <tr key={db.id}>
                    <td>
                      <strong>{db.appKey || t("databases.noOwner")}</strong>{" "}
                      {db.environment}
                      <br />
                      <code>{db.id}</code>
                      {db.appId && (
                        <>
                          <br />
                          {t("databases.appId")} <code>{db.appId}</code>
                        </>
                      )}
                    </td>
                    <td>{label(db.status)}</td>
                    <td>
                      {db.verifiedAt
                        ? new Date(db.verifiedAt).toLocaleString(i18n.language)
                        : "—"}
                    </td>
                    <td>
                      {operations.map((op) => (
                        <Button
                          key={op}
                          size="sm"
                          disabled={pending}
                          onClick={() => void preview(op, db.id)}
                        >
                          {label(op)}
                        </Button>
                      ))}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            {inventory.data.unclassifiedPhysicalOids.length > 0 && (
              <p>
                {t("databases.unclassified", {
                  ids: inventory.data.unclassifiedPhysicalOids.join(", "),
                })}
              </p>
            )}
            {!inventory.data.databases.length && <p>{t("databases.empty")}</p>}
          </Panel>
          <Panel title={t("databases.appRegistrations")}>
            {inventory.data.apps.map((app) => (
              <p key={app.id}>
                <strong>{app.key}</strong> · {app.owner} · <code>{app.id}</code>{" "}
                <Button
                  size="sm"
                  disabled={pending}
                  onClick={() => void preview("delete_app", app.id)}
                >
                  {label("delete_app")}
                </Button>
              </p>
            ))}
            {!inventory.data.apps.length && <p>{t("databases.empty")}</p>}
          </Panel>
          <Panel title={t("databases.jobs")}>
            {inventory.data.jobs.map((job) => (
              <p key={job.id}>
                <strong>{label(job.operation)}</strong> · {label(job.state)} ·{" "}
                <code>{job.id}</code>
                {job.error && <> · {label(job.error)}</>}
                {job.previousAppInstanceId && (
                  <>
                    <br />
                    {t("databases.previous")}{" "}
                    <code>{job.previousAppInstanceId}</code>
                  </>
                )}
              </p>
            ))}
            {!inventory.data.jobs.length && <p>{t("databases.empty")}</p>}
          </Panel>
        </>
      )}
    </>
  );
}
