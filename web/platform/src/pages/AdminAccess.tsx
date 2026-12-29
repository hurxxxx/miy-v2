import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { isApiError, request, type Environment, type Group } from "@miy/sdk";
import { fetchAdminUsers, type AdminUser } from "./admin-users-directory";
import { useFeedback, type DirectoryProvider } from "@miy/ui";
import { AccessSources } from "./AccountAccess";
import { AdminDirectoryPicker } from "../components/AdminDirectoryPicker";
import { X } from "lucide-react";
import { matchesQuery } from "../components/ConsoleList";
import { LoadError } from "../components/LoadState";
import { useAdminAppRead } from "../data/admin-apps";
import { useSession, useUser, type User } from "../data/session";
import { Badge, Button, Field, Loading, Panel, useConfirm } from "../ui";
import "../styles/app-access.css";

export type DirectoryUser = { id: string; name: string };
// The grant forms support local initial-consonant search and must detect
// namesakes even when they fall on different directory pages.
async function grantAccounts(_path: string, signal: AbortSignal) {
  const users = new Map<string, AdminUser>();
  const seen = new Set<string>();
  let cursor: string | null = null;
  do {
    const page = await fetchAdminUsers({}, { limit: 200, cursor, signal });
    for (const user of page.items) users.set(user.id, user);
    cursor = page.nextCursor;
    if (cursor && seen.has(cursor)) throw new Error("invalid_directory_cursor");
    if (cursor) seen.add(cursor);
  } while (cursor && !signal.aborted);
  return Array.from(users.values());
}

const VerifyGrantAccess = createContext<((signal: AbortSignal) => Promise<void>) | null>(null);
const GrantPaused = createContext(false);

// The console session already checks for role changes on focus and every
// 15 seconds. Recheck the same administrator before local searches and writes.
// Directory outages must not block revoking an existing grant by account ID.
export function GrantBoundary({ children }: { children: ReactNode }) {
  const { t } = useTranslation("console");
  const { state, verifySession } = useSession();
  const { id, csrf } = useUser();
  const [failure, setFailure] = useState<"denied" | "unavailable">();
  const verify = useCallback(async (signal: AbortSignal) => {
    try {
      const me = await request<Pick<User, "admin" | "browserPurpose" | "id" | "csrf">>("/api/v1/me", undefined, { signal });
      if (!signal.aborted && (me.admin !== true || me.browserPurpose !== "console" || me.id !== id || me.csrf !== csrf)) {
        setFailure("denied");
        verifySession(csrf);
        throw new Error("admin_required");
      }
    } catch (error) {
      if (!signal.aborted) {
        const denied = isApiError(error) && (error.status === 401 || error.status === 403);
        setFailure(previous => denied || previous === "denied" ? "denied" : "unavailable");
      }
      throw error;
    }
  }, [id, csrf, verifySession]);
  const retry = () => {
    if (state.status === "ready") verifySession(state.user.csrf);
    if (failure) void verify(new AbortController().signal).then(() => setFailure(undefined), () => {});
  };
  if (failure === "denied") return <LoadError message={t("paths.denied")} onRetry={retry} />;
  const paused = !!failure || (state.status === "ready" && !!state.verificationUnavailable);
  return <VerifyGrantAccess.Provider value={verify}>
    {paused && <LoadError message={t("paths.paused")} onRetry={retry} />}
    <GrantPaused.Provider value={paused}>
      <div inert={paused} style={{ display: paused ? "none" : "contents" }}>{children}</div>
    </GrantPaused.Provider>
  </VerifyGrantAccess.Provider>;
}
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

function reviewLabel(user: DirectoryUser & { primaryGroupName?: string | null }) {
  return [userLabel(user), user.primaryGroupName].filter(Boolean).join(" · ");
}

function GrantScope({ individual = false, environment, disabled }: { individual?: boolean; environment?: Environment; disabled?: boolean }) {
  const { t } = useTranslation("console");
  const [selected, setSelected] = useState<Environment>("dev");
  const scope = environment ?? selected;
  return (
    <>
      <Field label={t("admin.environment")}>
        <select name="environment" disabled={disabled} value={scope} onChange={event => setSelected(event.target.value as Environment)}>
          {(environment ? [environment] : environments).map((environment) => (
            <option value={environment} key={environment}>{t(`environments.${environment}`)}</option>
          ))}
        </select>
      </Field>
      <Field label={t("admin.permission")}>
        <select name="permission" disabled={disabled} key={scope}>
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
  kind: "user" | "group"; entries?: (DirectoryUser & { enabled?: boolean; active?: boolean; primaryGroupName?: string | null })[];
  value: string; onSelect: (id: string) => void; busy: boolean;
}) {
  const { t, i18n } = useTranslation("console");
  const host = useRef<HTMLDivElement>(null);
  const verify = useContext(VerifyGrantAccess);
  const label = t(kind === "user" ? "admin.user" : "access.group");
  const options = useMemo(() => (entries ?? []).filter(row => row.active !== false).map(row => ({
    kind, id: row.id, name: userLabel(row),
    description: [row.primaryGroupName, row.enabled === false && t("access.userDisabled")].filter(Boolean).join(" · ") || undefined,
  })).sort((a, b) => a.name.localeCompare(b.name, i18n.language)), [entries, kind, t, i18n.language]);
  const provider = useMemo<DirectoryProvider>(() => ({
    async load({ query, limit, cursor, signal }) {
      if (!verify) throw new Error("missing_grant_boundary");
      await verify(signal);
      const matches = matchesQuery(query);
      const results = options.filter(option => matches(option.name));
      const start = Number(cursor ?? 0);
      const end = start + limit;
      return { items: results.slice(start, end), nextCursor: end < results.length ? String(end) : null };
    },
  }), [options, verify]);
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
  const { confirm: show, dialog, cancel } = useConfirm();
  const verify = useContext(VerifyGrantAccess);
  const paused = useContext(GrantPaused);
  const pending = useRef<AbortController | null>(null);
  const [checking, setChecking] = useState(false);
  useLayoutEffect(() => {
    if (paused) cancel();
    return () => pending.current?.abort();
  }, [paused, cancel]);

  // Role revocation can race a selection or an already open dialog. Verify
  // on both sides of the prompt and never replay an interrupted submission.
  async function confirm(options?: Parameters<typeof show>[0]) {
    if (!verify || paused || pending.current) return false;
    const check = new AbortController();
    pending.current = check;
    setChecking(true);
    try {
      await verify(check.signal);
      if (check.signal.aborted) return false;
      if (options) {
        if (!await show(options) || check.signal.aborted) return false;
        await verify(check.signal);
      }
      return !check.signal.aborted;
    } catch {
      return false;
    } finally {
      pending.current = null;
      setChecking(false);
    }
  }
  async function review(app: string, recipient: string, environment: Environment,
    permission: UserGrant["permission"], enabled: boolean, reason?: "duplicate" | "id") {
    if (!reason && environment !== "prod" && permission !== "deploy") return confirm();
    return confirm({
      title: t(enabled ? "access.grantReview" : "access.revokeReview", {
        environment: t(`environments.${environment}`), permission: t(`access.permissions.${permission}`),
      }),
      body: <>
        <p><strong>{app}</strong></p>
        <p>{recipient}</p>
        {reason === "duplicate" && <p>{t("paths.duplicate")}</p>}
        {reason === "id" && <p>{t("access.checkId")}</p>}
        {!enabled && <p>{t("paths.revokeNote")}</p>}
        {environment === "prod" && permission === "deploy" &&
          <p>{t(enabled ? "access.deployImpact" : "access.revokeDeployImpact")}</p>}
      </>,
      confirmLabel: t(enabled ? "access.confirmGrant" : "access.confirmRevoke"),
      tone: enabled ? "primary" : "danger",
    });
  }
  return { confirm, dialog: paused ? null : dialog, review, checking };
}

function accessDenial(t: TFunction<"console">, error: unknown) {
  if (!isApiError(error) || error.status !== 403) return;
  if (error.code === "reauthentication_required") return t("access.signInAgain");
  if (error.code === "forbidden") return t("access.grantDenied");
}

// A directory outage must not require a blind write. Match an existing
// personal grant in the chosen scope, then recheck the administrator and
// confirm its exact identifiers. This path can only revoke.
function RevokeById({ csrf, report }: AdminAccessProps) {
  const { t } = useTranslation("console");
  const { confirm, review, dialog } = useGrantReview();
  const paused = useContext(GrantPaused);
  const lookup = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  useLayoutEffect(() => () => lookup.current?.abort(), [paused]);

  async function revoke(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (paused || lookup.current) return;
    const data = new FormData(event.currentTarget);
    const appId = String(data.get("app")).trim();
    const userId = String(data.get("user")).trim();
    const environment = data.get("environment") as Environment;
    const permission = data.get("permission") as UserGrant["permission"];
    if (!appId || !userId) return;
    const check = new AbortController();
    lookup.current = check;
    setBusy(true);
    try {
      if (!await confirm() || check.signal.aborted) return;
      const query = new URLSearchParams({ appId, environment, limit: "200" });
      const seen = new Set<string>();
      for (;;) {
        const page = await request<{ grants: (UserGrant & { appId: string })[]; nextCursor: string | null }>(
          "/api/v1/grants?" + query, undefined, { signal: check.signal });
        if (check.signal.aborted) return;
        if (page.grants.some(g => g.appId === appId && g.environment === environment &&
            g.userId === userId && g.permission === permission)) break;
        if (!page.nextCursor) return report(t("access.noExactGrant"));
        if (seen.has(page.nextCursor)) throw new Error("invalid_grants_cursor");
        seen.add(page.nextCursor);
        query.set("cursor", page.nextCursor);
      }
      if (!await review(appId, userId, environment, permission, false, "id") || check.signal.aborted) return;
      const result = await request<{ changed: boolean }>("/api/v1/grants", csrf, {
        method: "PUT", body: JSON.stringify({ appId, userId, environment, permission, enabled: false }),
      });
      report(t(result.changed === false ? "admin.grantUnchanged" : "access.userRevoked"));
    } catch (error) {
      if (!check.signal.aborted) report(accessDenial(t, error) ?? String(error));
    } finally {
      lookup.current = null;
      setBusy(false);
    }
  }

  return <>
    {dialog}
    <p className="access-hint">{t("access.checkId")}</p>
    <form className="access-toolbar" onSubmit={revoke}>
      <Field label={t("admin.appId")}>
        <input name="app" required maxLength={48} pattern="[a-z](?:[a-z0-9]|-)*" autoComplete="off" readOnly={busy} />
      </Field>
      <Field label={t("access.accountId")}><input name="user" required autoComplete="off" readOnly={busy} /></Field>
      <GrantScope individual disabled={busy} />
      <Button type="submit" disabled={busy}>{t("admin.revoke")}</Button>
    </form>
  </>;
}

export function PreRegistrationGrant({ csrf, report }: AdminAccessProps) {
  const { t } = useTranslation("console");
  const accounts = useAdminAppRead("/api/v1/users/directory", undefined, grantAccounts);
  const outage = isApiError(accounts.error) && (accounts.error.kind === "network" || (accounts.error.status ?? 0) >= 500);
  const [writing, setSaving] = useState(false);
  const [recipient, setRecipient] = useState("");
  const { review, dialog, checking } = useGrantReview();
  const saving = writing || checking;
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (saving) return;
    const form = new FormData(event.currentTarget);
    const account = accounts.data?.find(row => row.id === recipient);
    if (!account || !await review(String(form.get("app")), reviewLabel(account), form.get("environment") as Environment,
      form.get("permission") as UserGrant["permission"], form.get("enabled") === "true",
      accounts.data?.some(other => other.id !== account.id && other.name === account.name) ? "duplicate" : undefined)) return;
    setSaving(true);
    try {
      const result = await request<{ changed: boolean }>("/api/v1/grants", csrf, {
        method: "PUT",
        body: JSON.stringify({
          userId: account.id,
          appId: form.get("app"),
          environment: form.get("environment"),
          permission: form.get("permission"),
          enabled: form.get("enabled") === "true",
        }),
      });
      report(t(result.changed === false ? "admin.grantUnchanged" : "admin.grantChanged"));
    } catch (error) {
      report(accessDenial(t, error) ?? String(error));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="access-detail">
      {dialog}
      <p className="access-hint">{t("access.preRegistrationHint")}</p>
      <p className="access-hint">{t("paths.immediate")}</p>
      {accounts.error && <LoadError message={t(isApiError(accounts.error) && accounts.error.status === 403 ? "paths.denied" : "access.usersLoadFailed")} onRetry={accounts.refresh} />}
      {!accounts.data && !accounts.error && <Loading />}
      {outage && <RevokeById csrf={csrf} report={report} />}
      {accounts.data && !accounts.error && (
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
  const users = useAdminAppRead("/api/v1/users/directory", undefined, grantAccounts);
  const groups = useAdminAppRead<Group[]>("/api/v1/groups");
  const access = data?.appId === appId ? data : undefined;
  const activeGroups = groups.data?.filter((group) => group.active) ?? [];
  const [writing, setSaving] = useState(false);
  const mounted = useRef(false);
  const { confirm, dialog, review, checking } = useGrantReview();
  const saving = writing || checking;
  const [userId, setUserId] = useState("");
  const [groupId, setGroupId] = useState("");
  const [revoked, setRevoked] = useState<{ id: string; app: string; name: string; environment: Environment; permission: UserGrant["permission"] }>();
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  async function apply(path: string, body: unknown, done: string, changesApp = false) {
    if (saving) return;
    setSaving(true);
    setRevoked(undefined);
    try {
      const receipt = await request<{ changed?: boolean }>(path, csrf, { method: "PUT", body: JSON.stringify(body) });
      const unchanged = path === "/api/v1/grants" && receipt.changed === false;
      const result = unchanged ? t("admin.grantUnchanged") : done;
      feedback.success(t("access.appChangeResult", { app: appName, result }));
      return !unchanged;
    } catch (failure) {
      feedback.error(accessDenial(t, failure) ??
        t("access.appChangeFailed", { app: appName, error: String(failure) }));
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
    const subject = group ? groups.data?.find(row => row.id === id && (!enabled || row.active)) : users.data?.find(row => row.id === id);
    if (saving || (enabled && !subject) || (environment && grant.environment !== environment)) return;
    const duplicate = !group && users.data?.some(other => other.id !== id && other.name === subject?.name);
    if (!await review(appName + " · " + appId, subject ? reviewLabel(subject) : id, grant.environment, grant.permission, enabled, !subject ? "id" : duplicate ? "duplicate" : undefined)) return;
    const result = group ? t(enabled ? "access.groupGranted" : "access.groupRevoked") : t(enabled ? "admin.grantChanged" : "access.userRevoked");
    const saved = await apply(group ? "/api/v1/group-grants" : "/api/v1/grants", { ...grant, appId, enabled }, result);
    if (saved && !group && !enabled && mounted.current) {
      setRevoked({ id, name: subject ? userLabel(subject) : id, app: appId, environment: grant.environment, permission: grant.permission });
    }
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

  if ([error, users.error, groups.error].some(reason => isApiError(reason) && (reason.status === 401 || reason.status === 403)))
    return <LoadError message={t("paths.denied")} onRetry={() => void Promise.all([refresh(), users.refresh(), groups.refresh()])} />;
  if (error || (data && !access)) return <LoadError message={t("access.appAccessLoadFailed")} onRetry={refresh} />;
  if (!access) return <Loading />;
  const groupGrants = access.groupGrants.filter(grant => !environment || grant.environment === environment);
  const userGrants = access.userGrants.filter(grant => !environment || grant.environment === environment);

  return (
    <Panel title={t("access.appAccess")} className="app-access-panel">
      {dialog}
      {environment !== "prod" && <p className="access-hint">{t("paths.immediate")}</p>}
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
                  {groups.data?.some(g => g.id === grant.groupId && !g.active) &&
                    <> <Badge tone="warning">{t("paths.inactiveGrant")}</Badge></>}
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
        {revoked && revoked.app === appId && (!environment || environment === revoked.environment) &&
          <div className="account-access">
            <strong>{revoked.name} · {t(`access.permissions.${revoked.permission}`)}</strong>
            <AccessSources userId={revoked.id} app={appId} environment={revoked.environment} revoked={revoked.permission} />
          </div>}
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
