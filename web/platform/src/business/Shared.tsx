import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AlertCircle, RotateCw } from "lucide-react";
import { ApiError, request, requestResponse } from "@miy/sdk";
import { Button, useFeedback } from "@miy/ui";
import { formatDateTime } from "../platform/time/time-utils";
import { useConfirm } from "../ui";
import "./business.css";

export type Environment = "dev" | "prod";
export type Channel = "workspace" | "app" | "agent" | "local" | "service";
export type Field = { name: string; title: string; required: boolean; external?: boolean };
export type Operation = { name: string; summary: string; write: boolean; bytes: boolean };
export type Scope = { operations: string[]; fields: string[] };
export type Access = {
  at: string; client: string; resource: string; operation: string; outcome: string;
  actor?: string; installationId?: string;
};
export type Save = (path: string, body: unknown, message: string) => Promise<boolean>;

export function useConnections<T>(path: string, csrf: string) {
  const { t } = useTranslation("business");
  const { confirm, dialog } = useConfirm();
  const feedback = useFeedback();
  const [data, setData] = useState<T>();
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const locked = useRef(false);
  const refresh = useCallback(() => setAttempt(v => v + 1), []);
  useEffect(() => {
    const abort = new AbortController();
    setLoading(true);
    setError(false);
    request<T>(path, undefined, { signal: abort.signal }).then(v => {
      if (!abort.signal.aborted) setData(v);
    }).catch(() => {
      if (!abort.signal.aborted) { setError(true); setData(undefined); }
    }).finally(() => { if (!abort.signal.aborted) setLoading(false); });
    return () => abort.abort();
  }, [attempt, path, csrf]);
  const save: Save = async (target, body, message) => {
    if (locked.current || loading) return false;
    locked.current = true;
    setSaving(true);
    try {
      await requestResponse(target, csrf, body === null ? { method: "DELETE" } : { method: "POST", body: JSON.stringify(body) });
      feedback.success(message);
      refresh();
      return true;
    } catch (e) {
      const code = e instanceof ApiError ? e.code : "";
      feedback.error(t("errors." + code, { defaultValue: t("saveFailed") }));
      if (code === "business_contract_changed" || code === "business_connection_exists") refresh();
      return false;
    } finally {
      setSaving(false);
      locked.current = false;
    }
  };
  const revoke = async (url: string, who: string, admin: boolean) => {
    if (await confirm({
      title: t("revokeTitle", { who }), body: t(admin ? "revokeAll" : "revokePersonal"),
      confirmLabel: t("revoke"), tone: "danger",
    })) await save(url, null, t("revoked"));
  };
  const reload = <Button disabled={loading || saving} onClick={refresh}>
    <RotateCw size={14} aria-hidden />{t("refresh")}
  </Button>;
  const pending = error ? <div role="alert" className="biz-notice">
    <AlertCircle size={16} aria-hidden />{t("loadFailed")}{reload}
  </div> : <p role="status">{t("loading")}</p>;
  return { data, busy: loading || saving, reload, pending, save, revoke, dialog, confirm };
}

export function Env({ value }: { value: Environment }) {
  const { t } = useTranslation("business");
  return <span className={"biz-badge " + value}>{t("env." + value)}</span>;
}

export function Activity({ items, names }: { items: Access[]; names?: Map<string, string> }) {
  const { t } = useTranslation("business");
  if (!items.length) return <p className="biz-blank">{t("noActivity")}</p>;
  return <div className="biz-table-wrap"><table>
    <caption>{t("activityHint")}</caption>
    <thead><tr>
      <th>{t("when")}</th>{names && <th>{t("actor")}</th>}
      <th>{t("client")}</th><th>{t("resource")}</th><th>{t("action")}</th><th>{t("outcome")}</th>
    </tr></thead>
    <tbody>{items.map((item, i) => <tr key={item.at + i}>
      <td>{formatDateTime(item.at)}</td>{names && <td>{item.actor}</td>}
      <td>{item.client}</td>
      <td>{item.installationId && names?.get(item.installationId)} <code>{item.resource}</code></td>
      <td><code>{item.operation}</code></td><td><span className={"biz-badge " + item.outcome}>
        {t("outcomes." + item.outcome, { defaultValue: item.outcome })}
      </span></td>
    </tr>)}</tbody>
  </table></div>;
}

export const emptyScope = (): Scope => ({ operations: [], fields: [] });
export function ScopePicker({ fields, operations, value, onChange }: {
  fields: Field[]; operations: Operation[]; value: Scope; onChange: (next: Scope) => void;
}) {
  const { t } = useTranslation("business");
  const toggle = (group: keyof Scope, key: string) => {
    const enabled = new Set(value[group]);
    if (enabled.has(key)) enabled.delete(key); else enabled.add(key);
    onChange({ ...value, [group]: [...enabled] });
  };
  return <>
    <fieldset><legend>{t("operations")} <small>{value.operations.length}/{operations.length}</small></legend>
      <div className="biz-checks">
        {operations.map(op => <label key={op.name}>
          <input type="checkbox" checked={value.operations.includes(op.name)} onChange={() => toggle("operations", op.name)} />
          <span>{op.summary} <code>{op.name}</code></span>
          {op.write && <span className="biz-badge write">{t("write")}</span>}
          {op.bytes && <span className="biz-badge bytes">{t("bytes")}</span>}
        </label>)}
      </div>
    </fieldset>
    <fieldset><legend>{t("fields")} <small>{value.fields.length}/{fields.length}</small></legend>
      <div className="biz-checks">
        {fields.map(f => <label key={f.name}>
          <input type="checkbox" checked={value.fields.includes(f.name)} onChange={() => toggle("fields", f.name)} />
          <span>{f.title} <code>{f.name}</code></span>
          {f.required && value.operations.includes("create") && <span className="biz-badge">{t("required")}</span>}
        </label>)}
      </div>
      {!fields.length && <p>{t("noFields")}</p>}
    </fieldset>
  </>;
}

export function scopeComplete(value: Scope, fields: Field[]) {
  if (!value.operations.length || !value.fields.length) return false;
  return !value.operations.includes("create") || fields.every(f => !f.required || value.fields.includes(f.name));
}

export function Summary({ env, name, target, scope, extra }: {
  env: Environment; name: string; target: string; scope: Scope; extra?: string;
}) {
  const { t } = useTranslation("business");
  return <span className="biz-summary">
    <span><Env value={env} /> <strong>{name}</strong> → {target}</span>
    <span>{t("operations")} · {scope.operations.join(", ")}</span>
    <span>{t("fields")} · {scope.fields.join(", ")}</span>
    {extra && <span>{extra}</span>}
    <span>{t("confirmHint")}</span>
  </span>;
}
