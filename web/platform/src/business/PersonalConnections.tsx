import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowRight, Bot, Check, Copy, Link2, Terminal } from "lucide-react";
import { Button } from "@miy/ui";
import { formatDateTime } from "../platform/time/time-utils";
import { useConfirm } from "../ui";
import { useSurface } from "../data/session";
import { Activity, emptyScope, Env, scopeComplete, ScopePicker, Summary, useConnections,
  type Access, type Environment, type Field, type Operation, type Save, type Scope } from "./Shared";

type Session = { id: string; name: string; createdAt: string; expiresAt: string };
type Offer = {
  id: string; label: string; client: string; channel: "local" | "agent"; environment: Environment;
  app: string; resource: string; title: string; fields: Field[]; operations: Operation[]; expiresAt?: string; recordCount: number;
};
type Link = Scope & { id: string; label: string; connectionId: string; sessionId: string | null; linkedAt: string };
type Personal = { offers: Offer[]; links: Link[]; sessions: Session[]; recentAccess: Access[] };
const path = "/api/v1/me/business";

export function PersonalConnections({ csrf }: { csrf: string }) {
  const { t } = useTranslation("business");
  const { data, pending, reload, busy, save, revoke, dialog } = useConnections<Personal>(path, csrf);
  const [expanded, expand] = useState("");
  if (!data) return pending;
  return <section className="biz biz-personal" aria-busy={busy}>
    {dialog}
    <div className="biz-between"><h2>{t("settingsTitle")}</h2>{reload}</div>
    <p>{t("personalIntro")}</p>
    <h3>{t("linked")} <small>{data.links.length}</small></h3>
    {data.links.length === 0 && <p className="biz-blank">{t("noLinks")}</p>}
    {data.links.map(link => {
      const offer = data.offers.find(o => o.id === link.connectionId);
      const name = data.sessions.find(s => s.id === link.sessionId)?.name;
      return <article className="biz-card" key={link.id}>
        <div className="biz-between">
          <div className="biz-row">
            {offer && <Env value={offer.environment} />}<strong>{link.label}</strong>
            {name && <small>{name} · {link.sessionId?.slice(0, 8)}</small>}
          </div>
          <Button disabled={busy} onClick={() => void revoke(path + "/" + link.id, link.label, false)}>{t("revoke")}</Button>
        </div>
        <p>{offer ? offer.app + " · " + offer.title : t("noAccess")} · {formatDateTime(link.linkedAt)}</p>
        <p>{t("operations")} · {link.operations.join(", ")}</p>
        <p>{t("fields")} · {link.fields.join(", ")}</p>
        {offer && <details><summary>{t("setup")}</summary>
          <ClientSetup local={offer.channel === "local"} />
        </details>}
      </article>;
    })}
    <h3>{t("available")} <small>{data.offers.length}</small></h3>
    {!data.offers.length && <p className="biz-blank">{t("noOffers")}</p>}
    {data.offers.map(offer => {
      const open = expanded === offer.id;
      return <article className="biz-card" key={offer.id}>
        <div className="biz-between"><div className="biz-row">
          <Env value={offer.environment} /> <strong>{offer.app} · {offer.title}</strong>
          <ArrowRight size={14} aria-hidden />
          {offer.channel === "local" ? <Terminal size={16} aria-hidden /> : <Bot size={16} aria-hidden />}
          {offer.label}
        </div>
        <Button aria-expanded={open} disabled={busy} onClick={() => expand(open ? "" : offer.id)}>
          {t(open ? "close" : "chooseScope")}
        </Button></div>
        {open && <div className="biz-grant">
          <p>{t("client")} · {offer.client} · {offer.expiresAt ? t("until", { date: formatDateTime(offer.expiresAt) }) : t("noExpiry")}</p>
          <ClientSetup local={offer.channel === "local"} />
          <ChooseScope offer={offer} links={data.links} sessions={data.sessions} busy={busy} save={save} done={() => expand("")} />
        </div>}
      </article>;
    })}
    <details><summary>{t("activity")}</summary><Activity items={data.recentAccess} /></details>
  </section>;
}

function ClientSetup({ local }: { local: boolean }) {
  const { t } = useTranslation("business");
  const { portalOrigin } = useSurface();
  const [result, setResult] = useState<"copied" | "manual">();
  const value = local ? "miy business setup miy-work" : portalOrigin + "/mcp/business";
  async function copy() {
    try {
      await navigator.clipboard.writeText(value);
      setResult("copied");
    } catch { setResult("manual"); }
  }
  return <div className="biz-setup">
    <p>{t(local ? "localInstruction" : "agentInstruction")}</p>
    <div className="biz-between">
      <code>{value}</code>
      <Button aria-label={t(local ? "copyCommand" : "copyAddress")} onClick={() => void copy()}>
        {result === "copied" ? <Check size={15} aria-hidden /> : <Copy size={15} aria-hidden />}
        <span aria-live="polite">{t(result === "copied" ? "copied" : local ? "copyCommand" : "copyAddress")}</span>
      </Button>
    </div>
    {result === "manual" && <p role="status">{t("manualCopy")}</p>}
    {local && <p>{t("openWorkspace")}</p>}
  </div>;
}

function ChooseScope({ offer, links, sessions, busy, save, done }: {
  offer: Offer; links: Link[]; sessions: Session[]; busy: boolean; save: Save; done: () => void;
}) {
  const { t } = useTranslation("business");
  const [session, pick] = useState("");
  const { dialog, confirm } = useConfirm();
  const [scope, setScope] = useState(emptyScope);
  const local = offer.channel === "local";
  const current = links.find(link => link.connectionId === offer.id && link.sessionId === (session || null));
  const missing = !scopeComplete(scope, offer.fields) || (local && !session);
  const submit = async () => {
    if (missing || busy) return;
    const wording = t(current ? "replace" : "connect");
    const target = local ? sessions.find(s => s.id === session)?.name + " · " + session.slice(0, 8) : offer.client;
    if (!await confirm({
      title: wording, confirmLabel: wording, tone: "primary",
      body: <Summary env={offer.environment} name={offer.app + " · " + offer.title} target={target}
        scope={scope} extra={offer.recordCount ? t("records", { count: offer.recordCount }) : t("visibleRecords")} />,
    })) return;
    if (await save(path, { connectionId: offer.id, sessionId: session || null, ...scope }, t("connected"))) done();
  };
  if (local && !sessions.length) return <p className="biz-warning">{t("loginFirst")}</p>;
  return <form onSubmit={e => { e.preventDefault(); void submit(); }}>
    {dialog}
    {local && <label>{t("terminal")}<select value={session} onChange={e => { pick(e.target.value); setScope(emptyScope()); }}>
      <option value="">{t("chooseSession")}</option>
      {sessions.map(item => <option value={item.id} key={item.id}>
        {item.name} · {item.id.slice(0, 8)} · {formatDateTime(item.createdAt)}
      </option>)}
    </select></label>}
    {current && <p className="biz-warning">{t("replaceHint")}</p>}
    <ScopePicker fields={offer.fields} operations={offer.operations} value={scope} onChange={setScope} />
    <Button type="submit" variant="primary" disabled={busy || missing}>
      <Link2 size={14} aria-hidden />{t(current ? "replace" : "connect")}
    </Button>
  </form>;
}
