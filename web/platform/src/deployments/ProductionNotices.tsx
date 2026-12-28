import { useEffect, useRef, useState } from "react";
import { Link } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { Dialog } from "@miy/ui";
import { useAdminAppRead } from "../data/admin-apps";
import { formatDateTime } from "../platform/time/time-utils";
import { Badge, Button, Loading, Notice } from "../ui";
import { HistoryDialog } from "./PromotionHistory";

type Update = { name: string; appInstanceId: string; releaseVersion: string; status: string; updatedAt: string };
type Notices = { pending: number; submissions: Update[] };

// Production review activity belongs to the console, separate from the
// environment-specific app inbox. Badges count open reviews, not unread mail.
export function ProductionNotices({ admin }: { admin: boolean }) {
  const { t } = useTranslation("deployments");
  const [open, setOpen] = useState(false);
  const [checking, setChecking] = useState(false);
  const [selected, setSelected] = useState<{ id: string; name: string }>();
  const list = useRef<HTMLDivElement | null>(null);
  const [visible, setVisible] = useState(!document.hidden);
  const trigger = useRef<HTMLButtonElement | null>(null);
  const read = useAdminAppRead<Notices>("/api/v1/runtime/production-notices", visible ? 30_000 : undefined);
  const data = !read.error && Array.isArray(read.data?.submissions) ? read.data : undefined;
  const latest = data?.submissions[0];
  useEffect(() => {
    const changed = () => setVisible(!document.hidden);
    document.addEventListener("visibilitychange", changed);
    return () => document.removeEventListener("visibilitychange", changed);
  }, []);
  function closeHistory() {
    setSelected(undefined);
    requestAnimationFrame(() => {
      if (document.activeElement !== document.body) return;
      const button = selected && list.current?.querySelector<HTMLButtonElement>(
        `button[data-history-id="${CSS.escape(selected.id)}"]`,
      );
      (button ?? list.current?.querySelector("button"))?.focus();
    });
  }
  function close() {
    setSelected(undefined);
    setOpen(false);
    requestAnimationFrame(() => {
      if (trigger.current?.isConnected && document.activeElement === document.body) trigger.current.focus();
    });
  }
  return <>
    <Button size="sm" aria-haspopup="dialog" aria-expanded={open} onClick={event => {
      trigger.current = event.currentTarget;
      setChecking(true);
      setOpen(true);
      void read.refresh().finally(() => setChecking(false));
    }}>
      {t("notices.title")}
      {!!data?.pending && <Badge tone="warning">{t("notices.waiting", { count: data.pending })}</Badge>}
      {latest && !data?.pending && <Badge>{t("history.states." + latest.status, {
        defaultValue: t("history.states.unknown"),
      })}</Badge>}
    </Button>
    <Dialog open={open} onOpenChange={next => { if (!next) close(); }} title={t("notices.title")}
      description={t("notices.scope")} closeLabel={t("common:actions.close")} maxWidth="max-w-3xl">
      <div ref={list} className="promotion-history">
        <div className="promotion-history-controls">
          <Button size="sm" onClick={() => void read.refresh()}>{t("notices.refresh")}</Button>
          {data && !checking && admin && data.pending === 0 &&
            <Link to="/admin/deployments" onClick={close}>{t("back")}</Link>}
          {data && !checking && data.pending > 0 && (admin
            ? <Link to="/admin/deployments" search={{ view: "submitted" }} onClick={close}>
              {t("notices.review", { count: data.pending })}</Link>
            : <Link to="/environments/$environment" params={{ environment: "prod" }} onClick={close}>
              {t("notices.review", { count: data.pending })}</Link>)}
        </div>
        {checking ? <Loading>{t("history.loading")}</Loading>
          : !data ? <Notice tone="warning" role="alert">{t("notices.failed")}</Notice>
          : <>
            <h3>{t("notices.mine")}</h3>
            {!data.submissions.length ? <p>{t("notices.empty")}</p> : <ol>
              {data.submissions.map(row => <li key={row.appInstanceId}>
                <strong>{row.name} · {row.releaseVersion} · {t("history.states." + row.status, {
                  defaultValue: t("history.states.unknown"),
                })}</strong>
                <p>{formatDateTime(row.updatedAt, { dateStyle: "medium", timeStyle: "short" })}</p>
                <Button size="sm" data-history-id={row.appInstanceId}
                  onClick={() => setSelected({ id: row.appInstanceId, name: row.name })}>
                  {t("history.open")}<span className="sr-only"> {row.name}</span>
                </Button>
              </li>)}
            </ol>}
          </>}
      </div>
      {/* A temporary error or a changed ordering in this list must not
          dismiss an independent history read or reset its page cursor. */}
      {selected && <HistoryDialog key={selected.id} uuid={selected.id} close={closeHistory}
        name={data?.submissions.find(row => row.appInstanceId === selected.id)?.name ?? selected.name} />}
    </Dialog>
  </>;
}
