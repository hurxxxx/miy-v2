import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Dialog } from "@miy/ui";
import { useAdminAppRead } from "../data/admin-apps";
import { formatDateTime } from "../platform/time/time-utils";
import { Button, Loading, Notice } from "../ui";
import { instancePath, personLabel } from "./releases";
import "./promotion-history.css";

type Entry = {
  id: string;
  releaseId: string;
  releaseVersion: string;
  submittedAt: string;
  actor: string;
  actorName?: string | null;
  actorEnabled?: boolean;
  summary: string;
  status: string;
  followsRejection: boolean;
  decidedAt?: string | null;
  decidedBy?: string | null;
  decidedByName?: string | null;
  reason?: string | null;
};

type History = { requests: Entry[]; nextBefore?: string };
const historyPath = (id: string) => instancePath(id) + "/promotion-requests";
const timestamp = (at: string) => formatDateTime(at, { dateStyle: "medium", timeStyle: "short" });

// Only the development management view may enrich a review. A pending-only
// reviewer can read a summary but never receives actor or history fields.
export function PendingContext({ uuid, requestId, refresh }: {
  uuid: string; requestId: string; refresh: () => Promise<void>;
}) {
  const { t } = useTranslation("deployments");
  const read = useAdminAppRead<History>(historyPath(uuid), 15_000);
  const row = read.data?.requests?.find(r => r.id === requestId && r.status === "pending");
  if (!read.data && !read.error) return <p role="status">{t("history.loading")}</p>;
  if (!read.error && read.data && !row) return (
    <Notice role="status" tone="warning" actions={
      <Button size="sm" onClick={() => { void refresh(); void read.refresh(); }}>{t("history.refreshContext")}</Button>
    }>{t("history.requestChanged")}</Notice>
  );
  if (read.error || !row?.actor) return (
    <Notice role="status" tone="warning" actions={
      <Button size="sm" onClick={() => void read.refresh()}>{t("history.refreshContext")}</Button>
    }>{t("history.contextFailed")}</Notice>
  );
  if (!row.followsRejection && row.actorEnabled !== false) return null;
  return <Notice role="status" tone="warning">
    {row.followsRejection && <p>{t("history.followUp")}</p>}
    {row.actorEnabled === false && <p>{t("history.disabled")}</p>}
  </Notice>;
}

export function PromotionHistory({ uuid, name, stale = false }: { uuid: string; name: string; stale?: boolean }) {
  const { t } = useTranslation("deployments");
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement | null>(null);
  function close() {
    setOpen(false);
    requestAnimationFrame(() => {
      if (trigger.current?.isConnected && document.activeElement === document.body) trigger.current.focus();
    });
  }
  return <>
    <Button size="sm" variant="secondary" aria-disabled={stale} onClick={event => {
      if (stale) return;
      trigger.current = event.currentTarget;
      setOpen(true);
    }}>
      {t("history.open")}<span className="sr-only"> {name}</span>
    </Button>
    {open && <HistoryDialog uuid={uuid} name={name} stale={stale} close={close} />}
  </>;
}

export function HistoryDialog({ uuid, name, stale, close }: {
  uuid: string; name?: string; stale?: boolean; close: () => void;
}) {
  const { t } = useTranslation("deployments");
  const [cursors, setCursors] = useState<string[]>([]);
  return <Dialog open onOpenChange={next => { if (!next) close(); }} closeLabel={t("common:actions.close")}
    title={name ? t("history.title", { name }) : t("history.open")} description={t("history.scope")} maxWidth="max-w-3xl">
    {stale ? <Notice role="alert" tone="warning">{t("history.stale")}</Notice>
      : <HistoryPages key={uuid} uuid={uuid} cursors={cursors} setCursors={setCursors} />}
  </Dialog>;
}

function HistoryPages({ uuid, cursors, setCursors }: {
  uuid: string; cursors: string[]; setCursors: (cursors: string[]) => void;
}) {
  const { t } = useTranslation("deployments");
  const before = cursors.at(-1);
  const path = historyPath(uuid) + (before ? "?before=" + encodeURIComponent(before) : "");
  const { data, error, refresh } = useAdminAppRead<History>(path, 15_000);
  // A refresh may return only a production review summary after a role change.
  // In either that case or a failed read, immediately hide the previous page.
  const unavailable = error || (data && (!Array.isArray(data.requests) || data.requests.some(row => !row.actor)));
  const next = !unavailable && data?.nextBefore;
  return <div className="promotion-history">
    <div className="promotion-history-controls">
      <Button size="sm" variant="secondary" onClick={() => void refresh()}>{t("history.refresh")}</Button>
      <Button size="sm" variant="secondary" aria-disabled={!before}
        onClick={() => before && setCursors(cursors.slice(0, -1))}>{t("history.newer")}</Button>
      <span role="status">{t("history.page", { page: cursors.length + 1 })}</span>
      <Button size="sm" variant="secondary" aria-disabled={!next}
        onClick={() => next && setCursors([...cursors, next])}>{t("history.older")}</Button>
    </div>
    {unavailable ? <Notice role="alert" tone="warning">{t("history.failed")}</Notice>
      : !data ? <Loading>{t("history.loading")}</Loading>
      : !data.requests.length ? <p>{t("history.empty")}</p>
      : <ol>
        {data.requests.map(row => <li key={row.id}>
          <strong>{row.releaseVersion} · {t("history.states." + row.status, { defaultValue: t("history.states.unknown") })}</strong>
          <p>{t("history.submitted", { person: personLabel(row.actor, row.actorName), at: timestamp(row.submittedAt) })}</p>
          {row.followsRejection && <p>{t("history.followUp")}</p>}
          {row.actorEnabled === false && <p>{t("history.disabled")}</p>}
          <p className="promotion-history-text">{row.summary}</p>
          {row.decidedBy && row.decidedAt && <p>{t("history.decided", {
            person: personLabel(row.decidedBy, row.decidedByName), at: timestamp(row.decidedAt),
          })}</p>}
          {row.status === "rejected" && row.reason && <p className="promotion-history-text">
            <strong>{t("history.reason")}</strong> {row.reason}
          </p>}
          <small>{t("history.release")} <code>{row.releaseId}</code></small>
        </li>)}
      </ol>}
  </div>;
}
