import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { request } from "@miy/sdk";
import { useUser } from "../data/session";
import { formatDateTime } from "../platform/time/time-utils";
import { LoadError } from "../components/LoadState";
import { Button, Loading, Panel, useConfirm } from "../ui";

type Session = {
  id: string;
  createdAt: string;
  expiresAt: string;
  clientName?: string;
  lastUsedAt?: string;
  revokedAt?: string | null;
};
type SessionPage = { sessions: Session[]; nextCursor?: string | null };

async function readSessions(path: string) {
  const value = await request<SessionPage>(path);
  if (!Array.isArray(value.sessions)) throw new Error("invalid_session_list");
  return value;
}

const sessionTime = (value: string) => formatDateTime(value, { dateStyle: "medium", timeStyle: "medium" });

export function CliSessions() {
  const { t } = useTranslation("portal");
  return (
    <>
      <div className="page-header">
        <div>
          <h1>{t("cliSessions.title")}</h1>
          <p>
            {t("cliSessions.lead")}
          </p>
          <p>{t("cliSessions.identify")}</p>
        </div>
      </div>
      <SessionsList title={t("cliSessions.loginSessions")} path="/api/v1/cli/sessions" />
      <SessionsList
        title={t("cliSessions.legacySessions")}
        path="/api/v1/cli/legacy-sessions"
      />
    </>
  );
}

function SessionsList({ title, path }: { title: string; path: string }) {
  const { t } = useTranslation("portal");
  const user = useUser();
  const { confirm, dialog } = useConfirm();
  const [data, setData] = useState<SessionPage>();
  const [error, setError] = useState(false);
  const [busy, setBusy] = useState<string>();
  const [message, setMessage] = useState("");
  const result = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    // Closing the dialog can leave focus on the page, including when
    // the second click lands on the shell. Keep other controls focused.
    const active = document.activeElement;
    if (!busy && message && (active === document.body || active === result.current?.closest("main"))) {
      result.current?.focus();
    }
  }, [busy, message]);
  const load = useCallback(async () => {
    try {
      setData(await readSessions(path));
      setError(false);
    } catch {
      setError(true);
    }
  }, [path]);
  useEffect(() => {
    void load();
  }, [load]);
  async function more() {
    if (!data?.nextCursor) return;
    setBusy("more");
    try {
      const next = await readSessions(
        `${path}?cursor=${encodeURIComponent(data.nextCursor)}`,
      );
      setData({ ...next, sessions: [...data.sessions, ...next.sessions] });
      setError(false);
    } catch {
      setError(true);
    } finally {
      setBusy(undefined);
    }
  }
  async function revoke(session: Session) {
    const { id } = session;
    if (busy || !await confirm({
      title: t("cliSessions.confirmRevoke"),
      body: <>
        <p>{t("cliSessions.revokeImpact", { name: session.clientName || t("cliSessions.legacyClient") })}</p>
        <p>{t("cliSessions.connectionId")} <code>{id}</code></p>
      </>,
      confirmLabel: t("cliSessions.revoke"),
      tone: "danger",
    })) return;
    setBusy(id);
    setMessage("");
    try {
      await request(`${path}/${encodeURIComponent(id)}`, user.csrf, {
        method: "DELETE",
      });
      setMessage(t("cliSessions.revoked"));
      await load();
    } catch {
      setMessage(t("cliSessions.revokeFailed"));
    } finally {
      setBusy(undefined);
    }
  }
  return (
    <Panel title={title}>
      {error && (
        <LoadError
          message={t("cliSessions.loadFailed")}
          onRetry={() => void load()}
        />
      )}
      {!data && !error && <Loading />}
      {message && <p role="status" ref={result} tabIndex={-1}>{message}</p>}
      {data?.sessions.length === 0 && <p>{t("cliSessions.empty")}</p>}
      {data?.sessions.map((session) => (
        <div className="registration-row" key={session.id}>
          <div>
            <strong id={`cli-connection-${session.id}`}>
              {session.clientName || t("cliSessions.legacyClient")} · {session.id.slice(0, 8)}
            </strong>
            <p>
              {t("cliSessions.connectionId")} <code>{session.id}</code>
            </p>
            <p>
              {t("cliSessions.approvedExpires", { createdAt: sessionTime(session.createdAt), expiresAt: sessionTime(session.expiresAt) })}
            </p>
            {session.lastUsedAt && <p>{t("cliSessions.lastUsed", { lastUsedAt: sessionTime(session.lastUsedAt) })}</p>}
          </div>
          {session.revokedAt ? (
            <p>{t("cliSessions.revokedState")}</p>
          ) : new Date(session.expiresAt).getTime() <= Date.now() ? (
            <p>{t("cliSessions.expired")}</p>
          ) : (
            <Button aria-describedby={`cli-connection-${session.id}`} disabled={!!busy} onClick={() => void revoke(session)}>
              {t("cliSessions.revoke")}
            </Button>
          )}
        </div>
      ))}
      {data?.nextCursor && (
        <Button disabled={!!busy} onClick={() => void more()}>
          {t("cliSessions.more")}
        </Button>
      )}
      {dialog}
    </Panel>
  );
}
