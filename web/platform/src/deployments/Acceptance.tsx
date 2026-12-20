import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { request, type Installation, type RecordedCheck } from "@miy/sdk";
import { ClipboardCheck, Plus, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button, Field, Notice } from "../ui";
import { currentPair, installationKey, instancePath, issue, testable } from "./releases";
import "./acceptance.css";

export function RecordAcceptance({ dev, csrf, refresh, disabled }: {
  dev: Installation; csrf: string; refresh: () => void; disabled?: boolean;
}) {
  const { t } = useTranslation("deployments");
  const [draft, setDraft] = useState<Installation>();
  const trigger = useRef<HTMLButtonElement>(null);
  return <>
    <Button size="sm" variant={dev.acceptance ? "secondary" : "primary"}
      disabled={disabled || !testable(dev)}
      onClick={event => { trigger.current = event.currentTarget; setDraft(dev); }}>
      <ClipboardCheck size={15} aria-hidden="true" />{t(dev.acceptance ? "retest" : "record")}
    </Button>
    {draft && <AcceptanceDialog dev={draft} csrf={csrf}
      stale={!!disabled || installationKey(dev) !== installationKey(draft)}
      close={saved => {
        setDraft(undefined);
        if (saved) refresh();
        requestAnimationFrame(() => trigger.current?.focus());
      }} />}
  </>;
}

function AcceptanceDialog({ dev, csrf, stale, close }: {
  dev: Installation; csrf: string; stale: boolean; close: (saved: boolean) => void;
}) {
  const { t } = useTranslation("deployments");
  const titleId = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const [note, setNote] = useState("");
  const [checks, setChecks] = useState<RecordedCheck[]>(() =>
    dev.acceptance?.checks?.length ? dev.acceptance.checks.map(({ scope, actor }) => ({ ...blankCheck(), scope, actor })) :
      [blankCheck()]);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    const node = dialog.current!;
    node.showModal();
    return () => node.close();
  }, []);
  const valid = note.trim() && checks.some(check => check.result === "passed") &&
    checks.every(c => c.scope.trim() && c.actor.trim() && c.result && c.evidence.trim());
  function change(index: number, field: keyof RecordedCheck, value: string) {
    setChecks(current => current.map((check, n) => n === index ? { ...check, [field]: value } : check));
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!valid || stale || saving || !dev.appInstanceId) return;
    setSaving(true);
    setError("");
    try {
      const latest = await currentPair(dev.appInstanceId);
      if (!dialog.current?.open) return;
      if (installationKey(latest.dev) !== installationKey(dev) || !testable(latest.dev)) throw new Error("state_changed");
      const record = await request<{ releaseId: string; tested: boolean; structured: boolean }>(
        instancePath(dev.appInstanceId) + "/test-acceptance", csrf, {
          method: "POST", body: JSON.stringify({ releaseId: dev.releaseId, note: note.trim(), checks }),
        });
      if (record?.releaseId !== dev.releaseId || !record.tested || !record.structured) throw new Error("state_changed");
      if (dialog.current?.open) close(true);
    } catch (caught) {
      const reason = issue(caught);
      setError(reason === "unknown" ? "save_unconfirmed" : reason);
      setSaving(false);
    }
  }
  return <dialog ref={dialog} className="shell-dialog acceptance-dialog" aria-labelledby={titleId}
    onCancel={event => { event.preventDefault(); if (!saving) close(false); }}>
    <form onSubmit={submit}>
      <header>
        <h2 id={titleId}>{t("form.title")}</h2>
        <p><strong>{dev.name} · {dev.version}</strong> <code>{dev.releaseId}</code></p>
      </header>
      <div className="acceptance-scroll">
        <p>{t(dev.acceptance ? "form.replace" : "form.hint")}</p>
        <Field label={t("form.summary")}>
          <input value={note} maxLength={2000} required disabled={saving}
            onChange={e => setNote(e.target.value)} placeholder={t("form.summaryHint")} />
        </Field>
        {checks.map((check, i) => (
          <fieldset key={i} disabled={saving}>
            <legend>{t("form.check", { number: i + 1 })}</legend>
            <div className="acceptance-grid">
              <Field label={t("form.scope")}><input required value={check.scope} maxLength={120}
                onChange={e => change(i, "scope", e.target.value)} placeholder={t("form.scopeHint")} /></Field>
              <Field label={t("form.actor")}><input required value={check.actor} maxLength={120}
                onChange={e => change(i, "actor", e.target.value)} placeholder={t("form.actorHint")} /></Field>
              <Field label={t("form.result")}><select required value={check.result}
                onChange={e => change(i, "result", e.target.value)}>
                <option value="">{t("form.choose")}</option>
                <option value="passed">{t("passed")}</option>
                <option value="not_run">{t("notRun")}</option>
              </select></Field>
              {checks.length > 1 && <Button variant="ghost" size="sm" aria-label={t("form.remove", { number: i + 1 })}
                onClick={() => setChecks(current => current.filter((_, n) => n !== i))}><Trash2 size={16} /></Button>}
            </div>
            <Field label={t(check.result === "not_run" ? "form.reason" : "form.evidence")}>
              <textarea rows={2} required maxLength={2000} value={check.evidence} onChange={e => change(i, "evidence", e.target.value)} />
            </Field>
          </fieldset>
        ))}
        <Button size="sm" onClick={() => setChecks([...checks, blankCheck()])} disabled={saving || checks.length >= 64}>
          <Plus size={15} />{t("form.add")}
        </Button>
      </div>
      <footer>
        {stale || error ? <Notice role="alert" tone="warning">
          {t("issues." + (stale ? "state_changed" : error), { defaultValue: t("form.failed") })}
        </Notice> : <p>{t("form.rules")}</p>}
        <div className="shell-dialog-actions">
          <Button disabled={saving} onClick={() => close(false)}>{t("common:actions.cancel")}</Button>
          <Button type="submit" variant="primary" disabled={!valid || saving || stale || error === "state_changed"}>
            {t(saving ? "form.saving" : "form.save")}
          </Button>
        </div>
      </footer>
    </form>
  </dialog>;
}

const blankCheck = (): RecordedCheck => ({ scope: "", actor: "", result: "", evidence: "" });
