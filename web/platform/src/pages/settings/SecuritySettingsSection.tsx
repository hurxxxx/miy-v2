import { useState } from 'react';
import { useConfirm } from '../../ui';
import { ExternalLink, KeyRound, Terminal } from 'lucide-react';
import { Button, StatusSlot } from '@miy/ui';

import { SettingsFieldRow } from './SettingsFieldRow';
import { SettingsSectionHeader } from './SettingsSectionHeader';
import { SessionCard } from './SessionCard';
import {
  selectVisibleAuthSessions,
  type SecurityState,
  type SettingsTranslator,
} from './settings-page-model';

export function SecuritySettingsSection({
  cliSessionsHref,
  onSignOut,
  emergencyAvailable,
  i18nLanguage,
  onChangePassword,
  onRevoke,
  passwordUrl,
  state,
  t,
  timeZone,
}: {
  cliSessionsHref: string;
  onSignOut: (scope: "browser" | "local" | "all") => Promise<void>;
  emergencyAvailable: boolean;
  i18nLanguage: string;
  onChangePassword: () => void;
  onRevoke: (sessionId: string) => Promise<void>;
  passwordUrl?: string;
  state: SecurityState;
  t: SettingsTranslator;
  timeZone: string;
}) {
  const { confirm, dialog } = useConfirm();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [sessionLimit, setSessionLimit] = useState(3);
  async function end(scope: "browser" | "local" | "all") {
    if (busy) return;
    if (scope === "all" && !await confirm({
      title: t("portal:settings.emergency"),
      body: t("portal:settings.revokeAllConfirm"),
      confirmLabel: t("portal:settings.revokeAll"),
      tone: "danger",
    })) return;
    setBusy(true);
    setError("");
    try { await onSignOut(scope); }
    catch { setError(t("portal:settings.signOutFailed")); }
    finally { setBusy(false); }
  }
  const { hiddenCount, shownSessions } = selectVisibleAuthSessions(
    state.sessions,
    sessionLimit,
  );

  async function revokeSession(id: string) {
    const session = state.sessions.find((item) => item.id === id);
    if (!session || session.current) return;
    if (session.activeFrameCount > 0 && !await confirm({
      title: t('auth:settings.endSessionTitle'),
      body: t('auth:settings.endSessionWarning', { count: session.activeFrameCount }),
      confirmLabel: t('auth:settings.sessionRevoke'),
      tone: 'danger',
    })) return;
    await onRevoke(id);
  }

  return (
    <div>
      {dialog}
      <SettingsSectionHeader
        title={t('auth:settings.security')}
        description={t(
          passwordUrl
            ? 'auth:settings.managePassword'
            : 'auth:settings.reviewSessions',
        )}
      />

      <div className="border-t border-app-border">
        <SettingsFieldRow label={t("portal:settings.thisBrowser")} description={t("portal:settings.signOutScope")}>
          <div className="flex flex-wrap gap-2">
            <Button disabled={busy} variant="secondary" onClick={() => void end("local")}>{t("portal:settings.signOutLocal")}</Button>
            <Button disabled={busy} variant="secondary" onClick={() => void end("browser")}>{t("portal:settings.signOutBrowser")}</Button>
          </div>
        </SettingsFieldRow>
        {emergencyAvailable ? (
          <SettingsFieldRow label={t("portal:settings.emergency")} description={t("portal:settings.revokeAllScope")}>
            <button disabled={busy} type="button" className="app-control text-app-danger-text" onClick={() => void end("all")}>{t("portal:settings.revokeAll")}</button>
          </SettingsFieldRow>
        ) : null}
        <StatusSlot message={error} tone="error" announce="assertive" size="regular" />
        {passwordUrl ? (
          <SettingsFieldRow
            label={t('auth:settings.updatePassword')}
            description={t('portal:settings.passwordOnIdentityProvider')}
          >
            <Button variant="secondary" onClick={onChangePassword}>
              <KeyRound size={15} />
              {t('auth:settings.updatePassword')}
            </Button>
          </SettingsFieldRow>
        ) : null}
        <SettingsFieldRow
          label={t('portal:settings.cliSessions')}
          description={t('portal:settings.cliSessionsDescription')}
        >
          <a
            className="app-control inline-flex"
            href={cliSessionsHref}
            rel="noopener"
            target="_blank"
          >
            <Terminal size={14} />
            {t('portal:settings.openCliSessions')}
            <ExternalLink size={12} />
          </a>
        </SettingsFieldRow>
      </div>

      <div className="mt-8">
        <h3 className="app-text-title-md mb-1 text-app-ink">
          {t('auth:settings.activeSessions')}
        </h3>
        <p className="app-text-caption mb-4 text-app-ink-muted">
          {t('auth:settings.reviewSessions')}
          {state.sessions.length > 0 && !state.sessionLoadError &&
            <> {t('auth:settings.sessionCount', { shown: shownSessions.length, total: state.sessions.length })}</>}
        </p>
        <StatusSlot
          message={state.sessionLoadError}
          tone="error"
          announce="assertive"
          size="regular"
        />
        {state.loadingSessions && state.sessions.length === 0 ? (
          <p className="app-text-body text-app-ink-muted">
            {t('common:feedback.loading')}
          </p>
        ) : state.sessionLoadError && state.sessions.length === 0 ? null : (
          <div className="grid gap-2">
            {shownSessions.map((session) => (
              <SessionCard
                key={session.id}
                onRevoke={revokeSession}
                session={session}
                locale={i18nLanguage}
                timeZone={timeZone}
                t={t}
              />
            ))}
            {hiddenCount > 0 ? (
              <Button variant="secondary" size="dense" onClick={() => setSessionLimit((count) => count + 10)}>
                {t('auth:settings.sessionsMore', {
                  count: Math.min(hiddenCount, 10),
                })}
              </Button>
            ) : null}
          </div>
        )}
      </div>
    </div>
  );
}
