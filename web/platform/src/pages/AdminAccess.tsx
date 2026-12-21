import { useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { request, type Environment, type Group } from "@miy/sdk";
import { useFeedback, type DirectoryProvider } from "@miy/ui";
import { AdminDirectoryPicker } from "../components/AdminDirectoryPicker";
import { X } from "lucide-react";
import { matchesQuery } from "../components/ConsoleList";
import { LoadError } from "../components/LoadState";
import { useAdminAppRead } from "../data/admin-apps";
import { Badge, Button, Field, Loading, Panel, useConfirm } from "../ui";
import "../styles/app-access.css";

export type DirectoryUser = { id: string; name: string };
type Account = DirectoryUser & { enabled: boolean };
type GroupGrant = {
  groupId: string;
  environment: Environment;
  permission: "use" | "develop";
};
type UserGrant = {
  userId: string;
  environment: Environment;
  permission: "use" | "develop" | "deploy";
};
type Access = {
  appId: string;
  disabled: boolean;
  admission: Record<Environment, "selected" | "all">;
  userGrants: UserGrant[];
  groupGrants: GroupGrant[];
};

type AdminAccessProps = {
  csrf: string;
  report: (message: string) => void;
};

const environments = ["dev", "prod"] as const;
const groupPermissions = ["use", "develop"] as const;
const individualPermissions = [...groupPermissions, "deploy"] as const;

function userLabel(user: DirectoryUser) {
  return `${user.name} (${user.id})`;
}

function GrantScope({ individual = false, environment }: { individual?: boolean; environment?: Environment }) {
  const { t } = useTranslation("console");
  const [selected, setSelected] = useState<Environment>("dev");
  const scope = environment ?? selected;
  return (
    <>
      <Field label={t("admin.environment")}>
        <select name="environment" value={scope} onChange={event => setSelected(event.target.value as Environment)}>
          {(environment ? [environment] : environments).map((environment) => (
            <option value={environment} key={environment}>{t(`environments.${environment}`)}</option>
          ))}
        </select>
      </Field>
      <Field label={t("admin.permission")}>
        <select name="permission" key={scope}>
          {(individual && scope === "prod" ? individualPermissions : groupPermissions).map((permission) => (
            <option value={permission} key={permission}>
              {t(`${individual ? "admin" : "access"}.permissions.${permission}`)}
            </option>
          ))}
        </select>
      </Field>
    </>
  );
}

function GrantRecipient({ kind, entries, value, onSelect, busy }: {
  kind: "user" | "group"; entries?: (DirectoryUser & { enabled?: boolean; active?: boolean })[];
  value: string; onSelect: (id: string) => void; busy: boolean;
}) {
  const { t, i18n } = useTranslation("console");
  const host = useRef<HTMLDivElement>(null);
  const label = t(kind === "user" ? "admin.user" : "access.group");
  const options = useMemo(() => (entries ?? []).filter(row => row.active !== false).map(row => ({
    kind, id: row.id, name: userLabel(row), description: row.enabled === false ? t("access.userDisabled") : undefined,
  })).sort((a, b) => a.name.localeCompare(b.name, i18n.language)), [entries, kind, t, i18n.language]);
  const provider = useMemo<DirectoryProvider>(() => ({
    async load({ query, limit, cursor }) {
      const matches = matchesQuery(query);
      const results = options.filter(option => matches(option.name));
      const start = Number(cursor ?? 0);
      const end = start + limit;
      return { items: results.slice(start, end), nextCursor: end < results.length ? String(end) : null };
    },
  }), [options]);
  const selected = options.find(option => option.id === value);
  function change(id: string) {
    onSelect(id);
    requestAnimationFrame(() => host.current?.querySelector<HTMLElement>(id ? "button" : "input")?.focus());
  }
  // Open toward the larger free space when the field is near the bottom of the viewport.
  function placeResults() {
    if (!host.current) return;
    const field = host.current.getBoundingClientRect();
    const header = document.querySelector(".shell-header")?.getBoundingClientRect().bottom ?? 0;
    const above = field.top - header - 10;
    const below = window.innerHeight - field.bottom - 10;
    const upward = below < 240 && above > below;
    host.current.toggleAttribute("data-above", upward);
    host.current.style.setProperty("--grant-room", Math.max(0, upward ? above : below) + "px");
  }
  return <div ref={host} className="grant-recipient" onFocusCapture={placeResults} onInput={placeResults}>
    {selected ? <div className="ui-field">
      <span className="ui-field-label">{label}</span>
      <button type="button" className="grant-chosen" disabled={busy} aria-label={t("access.changeRecipient", { name: selected.name })}
        onClick={() => change("")}>
        <span>{selected.name}{selected.description && " · " + selected.description}</span><X size={16} aria-hidden />
      </button>
    </div> : <AdminDirectoryPicker label={label} value={[]} onChange={picks => change(picks[0]?.id ?? "")}
      provider={provider} kinds={[kind]} disabled={busy || !options.length}
      labels={{
        searchPlaceholder: t("access.recipientSearch"), noMatches: t("common:empty.noResults"),
        loading: t("groups.loadingUsers"), unavailable: t(kind === "user" ? "access.usersLoadFailed" : "access.groupsLoadFailed"),
        retry: t("common:actions.retry"), loadMore: t("access.selectMore"),
      }} />}
  </div>;
}

function useGrantReview() {
  const { t } = useTranslation("console");
  const { confirm, dialog } = useConfirm();
  async function review(app: string, recipient: string, environment: Environment,
    permission: UserGrant["permission"], enabled: boolean) {
    if (environment !== "prod" && permission !== "deploy") return true;
    return confirm({
      title: t(enabled ? "access.grantReview" : "access.revokeReview", {
        environment: t(`environments.${environment}`), permission: t(`access.permissions.${permission}`),
      }),
      body: <>
        <p><strong>{app}</strong></p>
        <p>{recipient}</p>
        {environment === "prod" && permission === "deploy" &&
          <p>{t(enabled ? "access.deployImpact" : "access.revokeDeployImpact")}</p>}
      </>,
      confirmLabel: t(enabled ? "access.confirmGrant" : "access.confirmRevoke"),
      tone: enabled ? "primary" : "danger",
    });
  }
  return { confirm, dialog, review };
}

export function PreRegistrationGrant({ csrf, report }: AdminAccessProps) {
  const { t } = useTranslation("console");
  const accounts = useAdminAppRead<Account[]>("/api/v1/users");
  const [saving, setSaving] = useState(false);
  const [recipient, setRecipient] = useState("");
  const { review, dialog } = useGrantReview();
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (saving) return;
    const form = new FormData(event.currentTarget);
    const account = accounts.data?.find(row => row.id === recipient);
    if (!account || !await review(String(form.get("app")), userLabel(account), form.get("environment") as Environment,
      form.get("permission") as UserGrant["permission"], form.get("enabled") === "true")) return;
    setSaving(true);
    try {
      await request("/api/v1/grants", csrf, {
        method: "PUT",
        body: JSON.stringify({
          userId: account.id,
          appId: form.get("app"),
          environment: form.get("environment"),
          permission: form.get("permission"),
          enabled: form.get("enabled") === "true",
        }),
      });
      report(t("admin.grantChanged"));
    } catch (error) {
      report(String(error));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="access-detail">
      {dialog}
      <p className="access-hint">{t("access.preRegistrationHint")}</p>
      {accounts.error && <LoadError message={t("access.usersLoadFailed")} onRetry={accounts.refresh} />}
      {!accounts.data && !accounts.error && <Loading />}
      {accounts.data && (
        <form className="access-toolbar" onSubmit={submit}>
          <Field label={t("admin.appId")}>
            <input name="app" required maxLength={48} pattern="[a-z](?:[a-z0-9]|-)*" autoComplete="off" />
          </Field>
          <GrantRecipient kind="user" entries={accounts.data} value={recipient} onSelect={setRecipient} busy={saving} />
          <GrantScope individual />
          <Field label={t("admin.grantOrRevoke")}>
            <select name="enabled">
              <option value="true">{t("admin.grant")}</option>
              <option value="false">{t("admin.revoke")}</option>
            </select>
          </Field>
          <Button type="submit" disabled={!!accounts.error || !recipient || saving}>{t("admin.applyGrant")}</Button>
        </form>
      )}
    </div>
  );
}

export function AppAccessAdmin({
  appId,
  appName,
  csrf,
  refreshApp,
  environment,
}: { appId: string; appName: string; csrf: string; refreshApp: () => Promise<void>; environment?: Environment }) {
  const { t } = useTranslation("console");
  const feedback = useFeedback();
  const base = `/api/v1/apps/${encodeURIComponent(appId)}`;
  const { data, error, refresh } = useAdminAppRead<Access>(`${base}/access`);
  const users = useAdminAppRead<Account[]>("/api/v1/users");
  const groups = useAdminAppRead<Group[]>("/api/v1/groups");
  const access = data?.appId === appId ? data : undefined;
  const activeGroups = groups.data?.filter((group) => group.active) ?? [];
  const [saving, setSaving] = useState(false);
  const mounted = useRef(false);
  const { confirm, dialog, review } = useGrantReview();
  const [userId, setUserId] = useState("");
  const [groupId, setGroupId] = useState("");
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  async function apply(path: string, body: unknown, done: string, changesApp = false) {
    if (saving) return;
    setSaving(true);
    try {
      await request(path, csrf, { method: "PUT", body: JSON.stringify(body) });
      feedback.success(t("access.appChangeResult", { app: appName, result: done }));
    } catch (failure) {
      feedback.error(t("access.appChangeFailed", { app: appName, error: String(failure) }));
    } finally {
      if (mounted.current) {
        await refresh();
        if (changesApp) await refreshApp();
        if (mounted.current) setSaving(false);
      }
    }
  }

  async function toggleCompanySwitch() {
    if (!access) return;
    if (!await confirm({
      title: t(access.disabled ? "access.controlOn" : "access.disableAppTitle"),
      body: <><strong>{appName} · {appId}</strong><p>{t(access.disabled ? "access.controlOnBody" : "access.disableAppBody")}</p></>,
      confirmLabel: t(access.disabled ? "access.enableApp" : "access.disableApp"),
      tone: access.disabled ? "primary" : "danger",
    })) return;
    await apply(`${base}/control`, { disabled: !access.disabled }, t(access.disabled ? "access.appEnabled" : "access.appDisabled"), true);
  }

  async function changeAdmission(scope: Environment, mode: string) {
    if (!access || saving || mode === access.admission[scope] || (mode !== "all" && mode !== "selected")) return;
    const label = t(`environments.${scope}`);
    const audience = (value: string) => t(value === "all" ? "access.admissionAll" : "access.admissionSelected");
    if (!await confirm({
      title: t("access.admissionReview", { environment: label }),
      body: <>
        <p><strong>{appName} · {appId}</strong></p>
        <p>{t("access.before")} · {audience(access.admission[scope])}</p>
        <p><strong>{t("access.after")} · {audience(mode)}</strong></p>
        <p>{t("access.admissionNote")}</p>
      </>,
      confirmLabel: t("access.admissionApply"), tone: "primary",
    })) return;
    await apply(`${base}/admission`, { environment: scope, mode }, t("access.admissionChanged", { environment: label }));
  }

  async function changeGrant(grant: GroupGrant | UserGrant, enabled: boolean) {
    const group = "groupId" in grant;
    const id = group ? grant.groupId : grant.userId;
    const subject = group ? groups.data?.find(row => row.id === id && row.active) : users.data?.find(row => row.id === id);
    if (saving || (enabled && !subject) || (environment && grant.environment !== environment)) return;
    if (!await review(appName + " · " + appId, subject ? userLabel(subject) : id, grant.environment, grant.permission, enabled)) return;
    const result = group ? t(enabled ? "access.groupGranted" : "access.groupRevoked") : t(enabled ? "admin.grantChanged" : "access.userRevoked");
    await apply(group ? "/api/v1/group-grants" : "/api/v1/grants", { ...grant, appId, enabled }, result);
  }

  function addGroupGrant(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    void changeGrant({ groupId, environment: form.get("environment") as Environment,
      permission: form.get("permission") as GroupGrant["permission"] }, true);
  }

  function addUserGrant(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    void changeGrant({ userId, environment: form.get("environment") as Environment,
      permission: form.get("permission") as UserGrant["permission"] }, true);
  }

  if (error || (data && !access)) return <LoadError message={t("access.appAccessLoadFailed")} onRetry={refresh} />;
  if (!access) return <Loading />;
  const groupGrants = access.groupGrants.filter(grant => !environment || grant.environment === environment);
  const userGrants = access.userGrants.filter(grant => !environment || grant.environment === environment);

  return (
    <Panel title={t("access.appAccess")} className="app-access-panel">
      {dialog}
      <div className="app-access-policy">
        <div className="ui-field">
          <span className="ui-field-label">{t("access.companyUse")}</span>
          <div className="app-access-status">
            {access.disabled ? <Badge tone="danger">{t("access.stopped")}</Badge> : <Badge tone="success">{t("access.inUse")}</Badge>}
            {!environment && <Button size="sm" variant={access.disabled ? "primary" : "secondary"} disabled={saving} onClick={() => void toggleCompanySwitch()}>
              {t(access.disabled ? "access.enableApp" : "access.disableApp")}
            </Button>}
          </div>
          {environment && <span className="ui-empty-inline">{t("apps.sharedPolicy")}</span>}
        </div>
        {(environment ? [environment] : environments).map((environment) => (
          <Field key={environment} label={t("access.admission", { environment: t(`environments.${environment}`) })}>
            <select
              value={access.admission[environment]}
              disabled={saving}
              onChange={event => void changeAdmission(environment, event.target.value)}
            >
              <option value="selected">{t("access.admissionSelected")}</option>
              <option value="all">{t("access.admissionAll")}</option>
            </select>
          </Field>
        ))}
      </div>
      <p className="app-access-grant-note">{t("access.admissionNote")}</p>
      <section className="app-access-section">
        <h3>{t("access.groupGrants")}</h3>
        {groups.error && <LoadError message={t("access.groupsLoadFailed")} onRetry={groups.refresh} />}
        {!groups.data && !groups.error && <Loading />}
        <form className="app-access-grant-form" onSubmit={addGroupGrant}>
          <GrantRecipient kind="group" entries={groups.data} value={groupId} onSelect={setGroupId} busy={saving} />
          <GrantScope environment={environment} />
          <Button type="submit" disabled={!!groups.error || !activeGroups.some(group => group.id === groupId) || saving}>{t("admin.grant")}</Button>
        </form>
        <p className="app-access-grant-note">{t("access.deployPerPerson")}</p>
        {groupGrants.length === 0 ? (
          <p className="ui-empty-inline">{t("access.noGroupGrants")}</p>
        ) : (
          <ul className="access-members">
            {groupGrants.map((grant) => (
              <li key={`${grant.groupId}-${grant.environment}-${grant.permission}`}>
                <span>
                  {groups.data?.find((group) => group.id === grant.groupId)?.name ?? grant.groupId} · {t(`environments.${grant.environment}`)} · {t(`access.permissions.${grant.permission}`)}
                </span>
                <Button
                  size="sm"
                  disabled={saving}
                  onClick={() => void changeGrant(grant, false)}
                >
                  {t("admin.revoke")}
                </Button>
              </li>
            ))}
          </ul>
        )}
      </section>
      <section className="app-access-section">
        <h3>{t("access.userGrants")}</h3>
        {users.error && <LoadError message={t("access.usersLoadFailed")} onRetry={users.refresh} />}
        {!users.data && !users.error && <Loading />}
        <form className="app-access-grant-form" onSubmit={addUserGrant}>
          <GrantRecipient kind="user" entries={users.data} value={userId} onSelect={setUserId} busy={saving} />
          <GrantScope individual environment={environment} />
          <Button type="submit" disabled={!!users.error || !users.data?.some(user => user.id === userId) || saving}>{t("admin.grant")}</Button>
        </form>
        {userGrants.length === 0 ? (
          <p className="ui-empty-inline">{t("access.noUserGrants")}</p>
        ) : (
          <ul className="access-members">
            {userGrants.map((grant) => {
              const user = users.data?.find((account) => account.id === grant.userId);
              return (
                <li key={`${grant.userId}-${grant.environment}-${grant.permission}`}>
                  <span>
                    {user ? userLabel(user) : grant.userId} · {t(`environments.${grant.environment}`)} · {t(`access.permissions.${grant.permission}`)}
                  </span>
                  <Button
                    size="sm"
                    disabled={saving}
                    onClick={() => void changeGrant(grant, false)}
                  >
                    {t("admin.revoke")}
                  </Button>
                </li>
              );
            })}
          </ul>
        )}
      </section>
    </Panel>
  );
}
