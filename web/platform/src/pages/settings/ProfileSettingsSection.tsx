import type { Dispatch, FormEvent } from 'react';
import { Button, FormMessage } from '@miy/ui';

import { useAdminAppRead } from '../../data/admin-apps';
import type { User } from '../../data/session';
import { SettingsFieldRow } from './SettingsFieldRow';
import { SettingsSectionHeader } from './SettingsSectionHeader';
import {
  fieldClassName,
  getUserInitials,
  type ProfilePageAction,
  type ProfilePageState,
  type SettingsTranslator,
} from './settings-page-model';

function MyMemberships({ t }: { t: SettingsTranslator }) {
  const { data, error, refresh } = useAdminAppRead<{ primary: string | null; manual: string[] }>(
    '/api/v1/me/memberships',
  );
  const invalid = data && (!Array.isArray(data.manual) || !(data.primary === null || typeof data.primary === 'string'));
  return (
    <SettingsFieldRow label={t('auth:settings.memberships')} description={t('auth:settings.membershipsHint')}>
      <div className="app-text-body min-w-0 space-y-2 break-words text-app-ink">
        {error || invalid ? (
          <p role="alert">{t('auth:settings.membershipsFailed')}</p>
        ) : data ? (
          <dl className="space-y-2">
            <div>
              <dt className="font-medium">{t('auth:settings.primaryGroup')}</dt>
              <dd>{data.primary ?? t('auth:settings.noMembership')}</dd>
            </div>
            <div>
              <dt className="font-medium">{t('auth:settings.manualGroups')}</dt>
              <dd>{data.manual.length > 0 ? (
                <ul>{data.manual.map((name, index) => <li key={index}>{name}</li>)}</ul>
              ) : t('auth:settings.noMembership')}</dd>
            </div>
          </dl>
        ) : <p role="status">{t('auth:settings.membershipsLoading')}</p>}
        <Button type="button" variant="secondary" onClick={() => void refresh()}>
          {t('auth:settings.refreshMemberships')}
        </Button>
      </div>
    </SettingsFieldRow>
  );
}

export function ProfileSettingsSection({
  dispatch,
  onSubmit,
  roles,
  state,
  t,
  user,
}: {
  dispatch: Dispatch<ProfilePageAction>;
  onSubmit: (event: FormEvent<HTMLFormElement>) => void;
  roles: string[];
  state: ProfilePageState;
  t: SettingsTranslator;
  user: User;
}) {
  return (
    <div>
      <SettingsSectionHeader
        title={t('auth:settings.profile')}
        description={t('auth:settings.manageProfile')}
      />

      <form onSubmit={onSubmit}>
        <div className="border-t border-app-border">
          <SettingsFieldRow label={t('auth:settings.avatar')}>
            <div className="flex items-center gap-4">
              <div aria-hidden="true" className="app-text-title-md flex size-12 items-center justify-center rounded-full bg-app-accent font-bold text-app-accent-fg">
                {getUserInitials(user.name)}
              </div>
              <div className="app-text-body">
                <p className="font-medium text-app-ink">{user.name}</p>
                {user.preferences.jobTitle ? (
                  <p className="app-text-caption text-app-ink-muted">
                    {user.preferences.jobTitle}
                  </p>
                ) : null}
              </div>
            </div>
          </SettingsFieldRow>

          <SettingsFieldRow label={t('auth:settings.displayName')}>
            {(field) => (
              <input
                {...field}
                className={fieldClassName}
                maxLength={120}
                onChange={(event) =>
                  dispatch({
                    type: 'patch',
                    patch: { displayName: event.target.value },
                  })
                }
                required
                value={state.displayName}
              />
            )}
          </SettingsFieldRow>

          <SettingsFieldRow label={t('auth:settings.jobTitle')}>
            {(field) => (
              <input
                {...field}
                className={fieldClassName}
                maxLength={120}
                onChange={(event) =>
                  dispatch({
                    type: 'patch',
                    patch: { jobTitle: event.target.value },
                  })
                }
                placeholder={t('auth:settings.jobTitlePlaceholder')}
                value={state.jobTitle}
              />
            )}
          </SettingsFieldRow>

          <MyMemberships key={user.id} t={t} />
          <SettingsFieldRow label={t('auth:settings.role')}>
            <span className="app-text-body text-app-ink">
              {roles.join(', ')}
            </span>
          </SettingsFieldRow>
        </div>

        <div className="flex justify-end gap-3 pt-6">
          <FormMessage
            id="profile-settings-form-error"
            message={state.formError}
            tone="error"
            variant="form"
          />
          <Button
            variant="ghost"
            type="button"
            onClick={() => dispatch({ type: 'resetProfile', user })}
          >
            {t('common:actions.reset')}
          </Button>
          <Button variant="primary" type="submit" disabled={state.submitting}>
            {state.submitting
              ? t('common:actions.saving')
              : t('common:actions.saveChanges')}
          </Button>
        </div>
      </form>
    </div>
  );
}
