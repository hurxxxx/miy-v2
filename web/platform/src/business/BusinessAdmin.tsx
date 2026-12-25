import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowRight, Cable, Check, FileSearch, LockKeyhole, Search } from "lucide-react";
import { Button } from "@miy/ui";
import { OperationInventory } from "./OperationInventory";
import { formatDateTime } from "../platform/time/time-utils";
import { useConfirm } from "../ui";
import {
  Activity, emptyScope, Env, scopeComplete, ScopePicker, Summary, useConnections,
  type Access, type Channel, type Environment, type Field, type Save, type Scope,
} from "./Shared";

type Resource = {
  name: string; title: string; description: string; read: "workspace" | "owner"; write: "workspace" | "owner";
  readOnly?: boolean; hash: string; fields: Field[]; operations: Array<{name: string; summary: string; effect: string}>;
};
type App = {
  name: string; environment: Environment; provider: string; installationId: string; releaseId: string;
  version: string; running: boolean; indexed: boolean; indexFailed: boolean; resources: Resource[];
  imports: Record<string, { provider: string; resource: string; operations: string[] }>;
  operationCount: number; managedCount: number; undocumented: number;
};
type Connection = Scope & {
  id: string; installationId: string; channel: Channel; client: string; label: string; environment: Environment;
  resource: string; changed: boolean; expired: boolean; expiresAt?: string; events: boolean; recordCount: number; delayedEvents: number; nextAttemptAt?: string;
};
type Consumer = { provider: string; name: string; appKey: string };
type Overview = { apps: App[]; connections: Connection[]; consumers: Consumer[]; recentAccess: Access[] };
const path = "/api/v1/business-admin";
const channels: Channel[] = ["workspace", "app", "agent", "local", "service"];
const panes = ["catalog", "connections", "activity"] as const;

export function BusinessAdmin({ csrf }: { csrf: string }) {
  const { t } = useTranslation("business");
  const { data, pending, reload, busy, save, revoke, dialog } = useConnections<Overview>(path, csrf);
  const [pane, view] = useState<typeof panes[number]>("catalog");
  const [term, filter] = useState("");
  const [env, selectEnv] = useState("all");
  const [selected, select] = useState("");
  if (!data) return pending;
  const names = new Map(data.apps.map(a => [a.installationId, a.name]));
  const matches = (environment: string, words: string) =>
    (env === "all" || env === environment) && words.toLowerCase().includes(term.toLowerCase().trim());
  const apps = data.apps.filter(a => matches(a.environment,
    [a.name, a.provider, ...a.resources.flatMap(r => [r.name, r.title, r.description])].join(" ")));
  const connections = data.connections.filter(c => matches(c.environment,
    [c.label, c.client, c.resource, names.get(c.installationId), t("channel." + c.channel)].join(" ")));
  const current = apps.find(a => a.installationId === selected) ?? apps[0];
  const activeCount = data.connections.filter(c => !c.expired && !c.changed).length;
  const total = data.apps.reduce((sum, a) => sum + a.resources.length, 0);
  const open = (next: typeof panes[number]) => { view(next); filter(""); selectEnv("all"); };

  return <section className="biz" aria-busy={busy}>
    {dialog}
    <div className="biz-between"><p>{t("intro")}</p>{reload}</div>
    <div className="biz-tabs">
      {panes.map(name => <button key={name} type="button" aria-pressed={pane === name} onClick={() => open(name)}>
        {t(name)}{name !== "activity" && <span>{name === "catalog" ? total : activeCount}</span>}
      </button>)}
    </div>
    {pane !== "activity" && <div className="biz-filters">
      <label className="biz-search"><Search size={16} aria-hidden />
        <input type="search" aria-label={t("find")} value={term} placeholder={t("find")} onChange={e => filter(e.target.value)} />
      </label>
      <select aria-label={t("environment")} value={env} onChange={e => selectEnv(e.target.value)}>
        {["all", "dev", "prod"].map(key => <option key={key} value={key}>{t("env." + key)}</option>)}
      </select>
    </div>}
    {pane === "catalog" && (current ? <div className="biz-split">
      <div className="biz-menu">
        <div className="biz-count">{t("appCount", { count: apps.length })}</div>
        {apps.map(a => <button key={a.installationId} type="button" aria-pressed={current === a}
          onClick={() => select(a.installationId)}>
          <span><Env value={a.environment} />{a.name}</span>
          <small>{a.resources.length ? t("resourceCount", { count: a.resources.length }) : t(a.indexed ? "inventory" : a.indexFailed ? "failed" : "indexing")}</small>
        </button>)}
      </div>
      <div className="biz-details" key={current.releaseId + current.installationId}>
        <div className="biz-row"><Env value={current.environment} /><h2>{current.name}</h2><code>{current.version}</code>
          {!current.running && <span className="biz-badge write">{t("stopped")}</span>}</div>
        <p>{t("coverage", { count: current.operationCount, managed: current.managedCount, missing: current.undocumented })}</p>
        {current.indexed && current.operationCount > 0 && <OperationInventory
          installationId={current.installationId} releaseId={current.releaseId} />}
        {current.resources.length ? current.resources.map(resource =>
          <ResourceAccess key={resource.name} resource={resource} app={current} consumers={data.consumers}
            busy={busy} save={save} onApproved={() => open("connections")} />
        ) : <div className="biz-blank"><FileSearch size={24} aria-hidden />
          <strong>{t(current.indexed ? "inventory" : current.indexFailed ? "failed" : "indexing")}</strong>
          <span>{t(current.indexed ? "inventoryHint" : "indexHint")}</span>
          {current.indexed && <code>miy app data-plan</code>}
        </div>}
        {Object.keys(current.imports ?? {}).length > 0 && <section className="biz-card">
          <h3>{t("dependencies")}</h3>
          {Object.entries(current.imports).map(([name, dep]) => <div key={name} className="biz-row">
            <code>{name}</code><ArrowRight size={14} aria-hidden />
            {data.consumers.find(c => c.provider === dep.provider)?.name ?? dep.provider} · {dep.resource}
            <small>{dep.operations.join(", ")}</small>
          </div>)}
        </section>}
      </div>
    </div> : <p className="biz-blank">{t("noMatches")}</p>)}
    {pane === "connections" && (connections.length ? connections.map(c => <article className="biz-card" key={c.id}>
      <div className="biz-between">
        <div className="biz-row"><Env value={c.environment} /><strong>{names.get(c.installationId)} · {c.resource}</strong>
          <ArrowRight size={15} aria-hidden />{c.label}<span className="biz-badge">{t("channel." + c.channel)}</span></div>
        <Button disabled={busy} onClick={() => void revoke(path + "/connections/" + c.id, c.label, true)}>{t("revoke")}</Button>
      </div>
      {(c.changed || c.expired) && <p className="biz-warning">{t(c.changed ? "changed" : "expired")}</p>}
      {c.events && !c.changed && !c.expired && c.delayedEvents > 0 && c.nextAttemptAt &&
        <p className="biz-warning">{t("retryEvents", { count: c.delayedEvents, date: formatDateTime(c.nextAttemptAt) })}</p>}
      <p>{t("client")} · {c.client} · {c.expiresAt ? t("until", { date: formatDateTime(c.expiresAt) }) : t("noExpiry")}</p>
      <p>{t("operations")} · {c.operations.join(", ")}{c.events && " · " + t("subscribe")}</p>
      <p>{t("fields")} · {c.fields.join(", ")} · {c.recordCount ? t("records", { count: c.recordCount }) : t("visibleRecords")}</p>
    </article>) : <p className="biz-blank">{t(term || env !== "all" ? "noMatches" : "noConnections")}</p>)}
    {pane === "activity" && <Activity items={data.recentAccess} names={names} />}
  </section>;
}

function ResourceAccess({ resource, app, consumers, busy, save, onApproved }: {
  resource: Resource; app: App; consumers: Consumer[]; busy: boolean; save: Save; onApproved: () => void;
}) {
  const { t } = useTranslation("business");
  const [open, setOpen] = useState(false);
  const [channel, setChannel] = useState<Channel>("app");
  return <article className="biz-card">
    <div className="biz-between">
      <div className="biz-row"><h3>{resource.title}</h3><code>{resource.name}</code></div>
      <Button disabled={busy} onClick={() => setOpen(!open)} aria-expanded={open}>
        <Cable size={15} aria-hidden />{t(open ? "close" : "newGrant")}
      </Button>
    </div>
    <p>{resource.description}</p>
    <div className="biz-row"><LockKeyhole size={14} aria-hidden />
      {t("read")} · {t("rule." + resource.read)} <span>{resource.readOnly ? t("readOnly") : t("write") + " · " + t("rule." + resource.write)}</span>
    </div>
    {open && <div className="biz-grant">
      <label>{t("who")}
        <select value={channel} onChange={e => setChannel(e.target.value as Channel)} disabled={busy}>
          {channels.map(c => <option value={c} key={c}>{t("channel." + c)}</option>)}
        </select>
      </label>
      <p>{t("explain." + channel)}</p>
      <ApprovalForm key={channel} {...{channel, resource, app, consumers, busy, save, onApproved}} />
    </div>}
  </article>;
}

function ApprovalForm({ channel, resource, app, consumers, busy, save, onApproved }: {
  channel: Channel; resource: Resource; app: App; consumers: Consumer[];
  busy: boolean; save: Save; onApproved: () => void;
}) {
  const { t } = useTranslation("business");
  const { confirm, dialog } = useConfirm();
  const [client, setClient] = useState(channel === "workspace" ? "*" : channel === "local" ? "miy-cli" : "");
  const [subject, setSubject] = useState("");
  const [label, setLabel] = useState("");
  const [expiry, setExpiry] = useState("");
  const [events, setEvents] = useState(false);
  const [ids, setIds] = useState("");
  const [scope, setScope] = useState(emptyScope);
  const personal = channel === "agent" || channel === "local";
  const external = personal || channel === "service";
  const fields = resource.fields.filter(f => !external || f.external);
  const operations = resource.operations.filter(op => channel !== "workspace" || op.effect === "read").map(op => ({
    ...op, write: op.effect === "write", bytes: ["attach", "download"].includes(op.name),
  }));
  const target = consumers.find(c => c.provider === client);
  const channelName = t("channel." + channel);
  const destination = channel === "app" ? target?.name : ["agent","service"].includes(channel) ? client : channelName;
  const recordIds = [...new Set(ids.trim().split(/[\s,]+/).filter(Boolean))];
  const limited = recordIds.length > 0;
  const invalidIds = recordIds.length > 500 || recordIds.some(v => !/^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/i.test(v));
  const date = expiry ? new Date(expiry) : null;
  const validExpiry = date ? date.getTime() > Date.now() : channel !== "service";
  const allowEvents = channel === "app" && resource.read === "workspace" && scope.operations.includes("get");
  const requiresReview = app.environment === "prod" || operations.some(op => (op.write || op.bytes) && scope.operations.includes(op.name));
  const missing = !scopeComplete(scope, fields) || !client.trim() ||
    (channel === "service" && !subject.trim()) || invalidIds || (limited && scope.operations.includes("create")) || !validExpiry;
  const submit = async () => {
    if (!destination || missing || busy) return;
    const impact = [
      limited ? t("records", { count: recordIds.length }) : t("visibleRecords"),
      date ? t("until", { date: formatDateTime(date) }) : t("noExpiry"),
      allowEvents && events && t("subscribe"),
    ].filter(Boolean).join(" · ");
    if (!await confirm({
      title: t("approveTitle"), confirmLabel: t("approve"), tone: requiresReview ? "danger" : "primary",
      body: <Summary env={app.environment} name={app.name + " · " + resource.title} target={destination + " (" + client + ")"} scope={scope} extra={impact} />,
    })) return;
    if (await save(path + "/connections", {
      installationId: app.installationId, releaseId: app.releaseId, resource: resource.name, contractHash: resource.hash,
      channel, client: client.trim(), serviceSubject: channel === "service" ? subject.trim() : null,
      label: label.trim() || destination, fields: scope.fields, operations: scope.operations, recordIds,
      expiresAt: date?.toISOString() ?? null, events: allowEvents && events,
    }, t("approved"))) onApproved();
  };
  return <>
    {dialog}
    <form onSubmit={e => { e.preventDefault(); void submit(); }}>
      {channel === "app" && <label>{t("consumer")}
        <select value={client} onChange={e => setClient(e.target.value)}>
          <option value="">{t("chooseApp")}</option>
          {consumers.filter(c => c.provider !== app.provider).map(c =>
            <option key={c.provider} value={c.provider}>{c.name} · {c.appKey} · {c.provider.slice(0, 8)}</option>)}
        </select>
      </label>}
      {(channel === "agent" || channel === "service") && <label>{t("clientId")}
        <input value={client} autoComplete="off" maxLength={120} pattern="[a-zA-Z0-9._\-]+" onChange={e => setClient(e.target.value)} />
      </label>}
      {channel === "service" && <label>{t("serviceSubject")}
        <input value={subject} autoComplete="off" maxLength={120} onChange={e => setSubject(e.target.value)} />
      </label>}
      <div className="biz-columns">
        <label>{t("label")}<input maxLength={120} placeholder={destination} value={label} onChange={e => setLabel(e.target.value)} /></label>
        <label>{t(channel === "service" ? "expiryRequired" : "expiry")}
          <input type="datetime-local" value={expiry} onChange={e => setExpiry(e.target.value)} />
        </label>
      </div>
      {!validExpiry && <p className="biz-warning">{t("expiryHint")}</p>}
      <ScopePicker fields={fields} operations={operations} value={scope} onChange={setScope} />
      {allowEvents && <label className="biz-row">
        <input type="checkbox" checked={events} onChange={e => setEvents(e.target.checked)} />{t("subscribe")}
      </label>}
      <details><summary>{t("restrictRows")}</summary>
        <label>{t("restrictHint")}<textarea rows={3} value={ids} onChange={e => setIds(e.target.value)} /></label>
      </details>
      {invalidIds && <p className="biz-warning">{t("invalidIds")}</p>}
      {limited && scope.operations.includes("create") && <p className="biz-warning">{t("noCreate")}</p>}
      <div className="biz-between">
        <small>{personal ? t("personalRequired") : t("reviewHint")}</small>
        <Button variant="primary" type="submit" disabled={missing || busy}><Check size={15} aria-hidden />{t("review")}</Button>
      </div>
    </form>
  </>;
}
