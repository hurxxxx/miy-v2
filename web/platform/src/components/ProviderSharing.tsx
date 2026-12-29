import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ApiError, request } from "@miy/sdk";
import { Badge, Button, useConfirm } from "../ui";

type Consumer = {
  installationId: string;
  releaseId: string;
  appInstanceId: string;
  appKey: string;
  name: string;
  owner: string | null;
  revision: number;
  pending: boolean;
  requestRead: boolean;
  requestWrite: boolean;
  read: boolean;
  write: boolean;
  boundElsewhere: boolean;
};

export type Sharing = {
  environment: "dev" | "prod";
  appInstanceId: string;
  appKey: string;
  operationCount: number;
  agent: { read: boolean; write: boolean; canRead: boolean; canWrite: boolean; revision: number };
  consumers: Consumer[];
};

type Props = {
  data: Sharing;
  installationId: string;
  releaseId: string;
  csrf: string;
  refresh: () => Promise<void>;
};

function Registration({ label, id }: { label: string; id: string }) {
  return <div className="app-card-meta">{label} <code>{id}</code></div>;
}

export function ProviderSharing(props: Props) {
  const { t } = useTranslation("console");
  const { data } = props;
  const [status, setStatus] = useState<{ error: boolean; message: string } | null>(null);
  if (!data.operationCount && !data.consumers.length && !data.agent.read) return null;
  return (
    <fieldset className="permission-approval provider-sharing">
      <legend>{t("sharing.title")} <Badge>{t(`environments.${data.environment}`)}</Badge></legend>
      <Registration label={t("sharing.providerId")} id={data.appInstanceId} />
      <p className="app-card-meta">
        {data.operationCount
          ? t("sharing.description", { count: data.operationCount })
          : t("sharing.unpublished")}
      </p>
      {(data.agent.canRead || data.agent.read) &&
        <AgentAccess key={props.installationId + props.releaseId + data.agent.revision} {...props} notify={setStatus} />}
      {!data.consumers.length && <p className="ui-empty-inline">{t("sharing.empty")}</p>}
      {data.consumers.map(row => <ConsumerAccess
        key={row.installationId + row.releaseId + row.revision}
        {...props} row={row} notify={setStatus}
      />)}
      {status && <p role={status.error ? "alert" : "status"}>{status.message}</p>}
    </fieldset>
  );
}

function AgentAccess({ data, installationId, releaseId, csrf, refresh, notify }: Props & {
  notify: (status: { error: boolean; message: string } | null) => void;
}) {
  const { t } = useTranslation("console");
  const { confirm, dialog } = useConfirm();
  const [saving, setSaving] = useState(false);
  const current = data.agent;
  const [read, setRead] = useState(current.read);
  const [write, setWrite] = useState(current.write);
  const changed = read !== current.read || write !== current.write;
  const access = t(write ? "sharing.agentBoth" : read ? "sharing.read" : "sharing.none");
  const detail = t(current.canWrite || current.write ? "sharing.agentChanges" : "sharing.agentLimit");
  const label = t(read ? "sharing.save" : "sharing.revoke");
  const title = t("sharing.agent");
  async function save() {
    if (saving || !changed) return;
    if (!await confirm({
      title: t("sharing.confirmTitle", { environment: t(`environments.${data.environment}`) }),
      body: <><p>{t("sharing.agentConsent", { source: data.appKey, access })}</p>
        <Registration label={t("sharing.providerId")} id={data.appInstanceId} />
        <p className="app-card-meta">{detail}</p></>,
      confirmLabel: label, tone: "primary",
    })) return;
    setSaving(true);
    notify(null);
    try {
      await request(`/api/v1/installations/${installationId}/agent-access`, csrf, {
        method: "PUT", headers: { "content-type": "application/json" },
        body: JSON.stringify({ releaseId, expectedRevision: current.revision, read, write }),
      });
      notify({ error: false, message: t("sharing.saved", { name: title }) });
      await refresh();
    } catch (error) {
      const conflict = error instanceof ApiError && error.status === 409;
      notify({ error: true, message: t(conflict ? "sharing.stale" : "sharing.error") });
      if (conflict) await refresh();
    } finally {
      setSaving(false);
    }
  }
  return (
    <div className="provider-consumer agent-consumer" role="group" aria-label={title}>
      {dialog}
      <div>
        <strong>{title}</strong>
        <p className="app-card-meta">{detail}</p>
      </div>
      <label><input type="checkbox" checked={read}
        disabled={saving || (!current.canRead && !read)}
        onChange={e => {
          setRead(e.target.checked);
          if (!e.target.checked) setWrite(false);
          notify(null);
        }} />{t("sharing.read")}</label>
      {(current.canWrite || current.write) && <label><input type="checkbox" checked={write}
        disabled={saving || !read || (!current.canWrite && !write)}
        onChange={e => { setWrite(e.target.checked); notify(null); }} />{t("sharing.write")}</label>}
      <Button size="sm" variant={changed ? "primary" : "secondary"} disabled={saving || !changed}
        onClick={() => void save()}>{label}</Button>
    </div>
  );
}

function ConsumerAccess({ row, data, installationId, releaseId, csrf, refresh, notify }: Props & {
  row: Consumer;
  notify: (status: { error: boolean; message: string } | null) => void;
}) {
  const { t } = useTranslation("console");
  const { confirm, dialog } = useConfirm();
  const [read, setRead] = useState(row.read);
  const [write, setWrite] = useState(row.write);
  const [saving, setSaving] = useState(false);
  const changed = row.pending || row.read !== read || row.write !== write;
  const disabled = saving || row.boundElsewhere;
  const label = t(read || write ? "sharing.save" : row.pending && !row.read && !row.write ? "sharing.decline" : "sharing.revoke");
  async function save() {
    if (disabled || !changed) return;
    const next = [read && t("sharing.read"), write && t("sharing.write")].filter(Boolean).join(" · ");
    if (!await confirm({
      title: t("sharing.confirmTitle", { environment: t(`environments.${data.environment}`) }),
      body: <><p>{t("sharing.confirmBody", { source: data.appKey, name: row.name, access: next || t("sharing.none") })}</p>
        <Registration label={t("sharing.providerId")} id={data.appInstanceId} />
        <Registration label={t("sharing.consumerId")} id={row.appInstanceId} />
        <p className="app-card-meta">{t("sharing.boundary")}</p></>,
      confirmLabel: label, tone: "primary",
    })) return;
    setSaving(true);
    notify(null);
    try {
      await request(`/api/v1/installations/${installationId}/sharing`, csrf, {
        method: "PUT", headers: { "content-type": "application/json" },
        body: JSON.stringify({
          providerReleaseId: releaseId, consumerInstallationId: row.installationId,
          consumerReleaseId: row.releaseId, expectedRevision: row.revision, read, write,
        }),
      });
      notify({ error: false, message: t("sharing.saved", { name: row.name }) });
      await refresh();
    } catch (e) {
      const conflict = e instanceof ApiError && e.status === 409;
      notify({ error: true, message: t(conflict ? "sharing.stale" : "sharing.error") });
      if (conflict) await refresh();
    } finally {
      setSaving(false);
    }
  }
  return (
    <div className="provider-consumer" role="group" aria-label={row.name}>
      {dialog}
      <div>
        <strong>{row.name}</strong> {row.pending && <Badge>{t("sharing.pending")}</Badge>}
        <div className="app-card-meta"><code>{row.appKey}</code>{row.owner && " · " + row.owner}</div>
        <Registration label={t("sharing.consumerId")} id={row.appInstanceId} />
        {row.boundElsewhere && <p>{t("sharing.other")}</p>}
      </div>
      <label><input type="checkbox" checked={read}
        disabled={disabled || !row.requestRead || (!data.operationCount && !read)}
        onChange={e => { setRead(e.target.checked); notify(null); }} />{t("sharing.read")}</label>
      <label><input type="checkbox" checked={write}
        disabled={disabled || !row.requestWrite || (!data.operationCount && !write)}
        onChange={e => { setWrite(e.target.checked); notify(null); }} />{t("sharing.write")}</label>
      <Button size="sm" variant={changed ? "primary" : "secondary"} disabled={!changed || disabled}
        onClick={() => void save()}>{label}</Button>
    </div>
  );
}
