import { Button } from '@miy/ui';
import { formatDateTime } from '../../platform/time/time-utils';

import type { BrowserSession, SettingsTranslator } from './settings-page-model';

export function SessionCard({
  session,
  timeZone,
  locale,
  onRevoke,
  t,
}: {
  session: BrowserSession;
  timeZone: string;
  locale: string;
  onRevoke: (sessionId: string) => Promise<void>;
  t: SettingsTranslator;
}) {
  return (
    <div className="flex min-w-0 items-start justify-between gap-4 rounded-md border border-app-border bg-app-bg px-4 py-3">
      <div className="app-text-body grid min-w-0 grid-cols-1 gap-1">
        <span className="font-medium text-app-ink">
          {session.current
            ? t('auth:settings.sessionCurrent')
            : t('auth:settings.sessionStored')}
          {' · '}
          {t(`portal:surfaces.${session.surface}`)}
        </span>
        {session.activeFrameCount > 0 && (
          <>
            <strong className="app-text-caption text-app-ink">
              {t('auth:settings.sessionApps', { count: session.activeFrameCount })}
            </strong>
            {session.current && (
              <span className="app-text-caption text-app-ink/75">
                {t('auth:settings.sessionReleaseCurrent')}
              </span>
            )}
          </>
        )}
        <span className="app-text-caption text-app-ink-muted">
          {t('auth:settings.sessionCreated')}:{' '}
          {formatDateTime(session.createdAt, {
            dateStyle: 'medium',
            fallback: t('common:empty.none'),
            locale,
            timeStyle: 'short',
            timeZone,
          })}
        </span>
        <span className="app-text-caption text-app-ink-muted">
          {t('auth:settings.sessionExpires')}:{' '}
          {formatDateTime(session.expiresAt, {
            dateStyle: 'medium',
            fallback: t('common:empty.none'),
            locale,
            timeStyle: 'short',
            timeZone,
          })}
        </span>
        <span className="app-text-caption text-app-ink-muted">
          {t('auth:settings.sessionLastSeen')}:{' '}
          {formatDateTime(session.lastSeenAt, {
            dateStyle: 'medium',
            fallback: t('common:empty.none'),
            locale,
            timeStyle: 'short',
            timeZone,
          })}
        </span>
        <span className="app-text-caption max-w-[360px] truncate text-app-ink-muted">
          {session.userAgent ?? t('common:feedback.unknown')}
        </span>
      </div>
      {!session.current ? (
        <Button
          onClick={() => {
            void onRevoke(session.id);
          }}
          size="dense"
          variant="secondary"
        >
          {t('auth:settings.sessionRevoke')}
        </Button>
      ) : null}
    </div>
  );
}
