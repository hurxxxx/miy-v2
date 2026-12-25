import { useState } from "react";
import { Link } from "@tanstack/react-router";
import { Cable, Inbox } from "lucide-react";
import { useTranslation } from "react-i18next";
import { request, type Installation } from "@miy/sdk";
import { formatDateTime } from "../platform/time/time-utils";
import { Badge, Button, Notice, useConfirm } from "../ui";
import { instancePath } from "./releases";
import type { DataImpact } from "./review";

export function PromotionRequest({ dev, csrf, refresh, disabled, onEdit }: {
  dev: Installation; csrf: string; refresh: () => void; disabled: boolean; onEdit: (editing: boolean) => void;
}) {
  const { t } = useTranslation("deployments");
  const [reason, setReason] = useState("");
  const [rejecting, edit] = useState(false);
  const [busy, wait] = useState(false);
  const [failed, fail] = useState(false);
  const { confirm, dialog } = useConfirm();
  const item = dev.promotionRequest;
  if (!item) return null;
  const start = (value: boolean) => { edit(value); onEdit(value); };
  const reject = async () => {
    if (busy || disabled || !reason.trim() || !dev.appInstanceId) return;
    if (!await confirm({ title: t("submission.rejectTitle"), body: reason.trim(), confirmLabel: t("submission.reject"), tone: "danger" })) return;
    wait(true);
    fail(false);
    try {
      const result = await request<{ id: string; status: string }>(
        instancePath(dev.appInstanceId) + "/promotion-requests/" + item.id + "/resolve", csrf,
        { method: "POST", body: JSON.stringify({ decision: "rejected", reason: reason.trim() }) },
      );
      if (result.id !== item.id || result.status !== "rejected") throw new Error("state_changed");
      refresh();
    } catch {
      fail(true);
    } finally { wait(false); }
  };
  return <section className="release-panel release-submission">
    {dialog}
    <div className="release-line">
      <h2><Inbox size={18} />{t("submission.title")}</h2>
      {!rejecting && <Button size="sm" disabled={disabled || !dev.canPromote} onClick={() => start(true)}>{t("submission.revise")}</Button>}
    </div>
    <p className="release-muted">{item.actor} · {formatDateTime(item.submittedAt, { dateStyle: "short", timeStyle: "short" })}</p>
    <p className="release-note">{item.summary}</p>
    {item.releaseId !== dev.releaseId && <Notice tone="warning">{t("submission.stale")} <code>{item.releaseId}</code></Notice>}
    {rejecting && <form onSubmit={e => { e.preventDefault(); void reject(); }}>
      <label>{t("submission.reason")}
        <textarea rows={3} required maxLength={1000} value={reason} onChange={e => setReason(e.target.value)} />
      </label>
      {failed && <Notice role="alert" tone="warning">{t("submission.failed")}</Notice>}
      <div className="release-line">
        <Button type="button" disabled={busy} onClick={() => start(false)}>{t("submission.cancel")}</Button>
        <Button type="submit" variant="primary" disabled={!reason.trim() || busy || disabled}>{t("submission.reject")}</Button>
      </div>
    </form>}
  </section>;
}

export function ConnectionImpact({ value }: { value: DataImpact }) {
  const { t } = useTranslation("deployments");
  if (!value.dependencies.length && !value.resources.length && !value.blocked) return null;
  return <section className="release-panel release-data">
    <h2><Cable size={18} />{t("data.title")}</h2>
    <p className="release-muted">{t("data.intro")}</p>
    {value.blocked && <Notice tone="warning">{t("data." + value.nextAction, { defaultValue: t("issues.release_impact_blocked") })}</Notice>}
    {value.connectionsAffected > 0 && <strong>{t("data.affected", { count: value.connectionsAffected })}</strong>}
    {value.dependencies.map(dep => <div key={dep.alias} className="release-data-change">
      <div className="release-line"><strong>{dep.alias} · {dep.resource}</strong>
        <Badge tone={dep.state === "ready" ? "success" : "warning"}>{t("data." + dep.state, { defaultValue: dep.state })}</Badge>
      </div>
      <p>{t("data.provider")} <code>{dep.provider}</code></p>
      <p>{t("data.actions")} · {dep.operations.join(", ")}</p>
      {dep.needsApproval.length > 0 && <p>{t("data.approval")} · {dep.needsApproval.join(", ")}</p>}
      {dep.cycle && <p className="release-muted">{t("data.cycle")}</p>}
    </div>)}
    {value.resources.map(r => <div className="release-data-change" key={r.resource}>
      <div className="release-line"><strong>{r.resource}</strong>
        <Badge tone={r.activeConnectionsAffected ? "warning" : "neutral"}>{t("data." + r.change)}</Badge>
      </div>
      {(["added", "removed", "modified"] as const).map(k => r[k].length > 0 &&
        <p key={k}>{t("data." + k)} · {r[k].join(", ")}</p>)}
    </div>)}
    <Link className="release-data-link" to="/admin/business">{t("data.open")}</Link>
  </section>;
}
