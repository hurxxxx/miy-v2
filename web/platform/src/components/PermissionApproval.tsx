import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ApiError, request } from "@miy/sdk";
import {
  availablePermissions, browserPermissionLabels, isBrowserPermission, validAutomaticPermissions,
} from "../app/browser-permissions";
import { StewardAssignment } from "./StewardAssignment";
import { Badge, Button, useConfirm } from "../ui";

/** GET /api/v1/installations/{id}/permissions for the current release. */
type Approval = {
  installationId: string;
  releaseId: string;
  requestedPermissions: string[];
  connectionTargets?: Record<string, string>;
  connectionCandidates?: { appKey: string; appInstanceId: string; ownerSubject: string | null; ownerName?: string | null; name: string }[];
  approvedPermissions: string[];
  automaticPermissions?: string[];
  unreviewedPermissions?: string[];
  revision: number;
  approvedAt: string | null;
};

// The database is the app's own; only platform permissions need approval
// (crates/miy/src/permissions.rs `external`).
const external = (permission: string) => permission !== "database";

export const permissionLabels: Record<string, string> = {
  "platform:directory:read": "directoryRead",
  "platform:files:read": "filesRead",
  "platform:files:write": "filesWrite",
  "platform:stewards:claim": "stewardsClaim",
  "platform:notifications:write": "notificationsWrite",
  ...browserPermissionLabels,
};

const strings = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every((item) => typeof item === "string");

/** An answer of another shape (an older server, a proxy page) is a load failure, never a crash. */
function checked(value: unknown, installationId: string, releaseId: string): Approval {
  const approval = value as Partial<Approval> | null;
  if (
    !approval || approval.installationId !== installationId || approval.releaseId !== releaseId ||
    (approval.connectionCandidates !== undefined && (!Array.isArray(approval.connectionCandidates) ||
      approval.connectionCandidates.some(item => !item || !item.appInstanceId || !item.appKey))) ||
    !strings(approval.requestedPermissions) ||
    !strings(approval.approvedPermissions) ||
    !validAutomaticPermissions(approval.automaticPermissions, approval.requestedPermissions) ||
    (approval.unreviewedPermissions !== undefined && !strings(approval.unreviewedPermissions)) ||
    typeof approval.revision !== "number" || !Number.isSafeInteger(approval.revision) || approval.revision < 0
  )
    throw new Error("invalid_permission_approval");
  return approval as Approval;
}

/** Requested platform permissions not yet approved for the installation's release. */
export function pendingPermissions(approval: Approval) {
  const available = availablePermissions(approval);
  return approval.requestedPermissions.filter(
    (permission) => external(permission) && !available.includes(permission),
  );
}

/**
 * The release's requested platform permissions against what an administrator
 * approved, with approval in place. The server decides who may approve
 * (an undelegated administrator) and rejects a stale revision.
 */
export function PermissionApproval({
  installationId,
  releaseId,
  csrf,
  onChange,
  showStewards = false,
  productionApp,
}: {
  installationId: string;
  releaseId: string;
  csrf: string;
  showStewards?: boolean;
  productionApp?: string;
  onChange?: (pending: number) => void;
}) {
  const { t } = useTranslation("console");
  const [approval, setApproval] = useState<Approval | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [targets, setTargets] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const { confirm, dialog } = useConfirm();
  const adopt = useCallback(
    (next: Approval) => {
      setApproval(next);
      setTargets(next.connectionTargets ?? {});
      setSelected(availablePermissions(next).filter(external));
      onChange?.(pendingPermissions(next).length);
    },
    [onChange],
  );
  // After a refused save the reload keeps the reason on screen.
  const load = useCallback(async (keepError = false) => {
    try {
      adopt(
        checked(
          await request<unknown>(
            `/api/v1/installations/${installationId}/permissions?releaseId=${encodeURIComponent(releaseId)}`,
          ),
          installationId, releaseId,
        ),
      );
      if (!keepError) setError(null);
    } catch {
      setApproval(null);
      setError(t("permissionApproval.loadFailed"));
    }
  }, [adopt, installationId, releaseId, t]);
  useEffect(() => {
    void load();
  }, [load]);

  if (!approval) return error ? <p className="ui-empty-inline">{error}</p> : null;
  const requested = approval.requestedPermissions.filter(external);
  if (requested.length === 0)
    return <p className="ui-empty-inline">{t("permissionApproval.none")}</p>;
  const available = availablePermissions(approval).filter(external);
  const pending = pendingPermissions(approval);
  const unreviewedCount = approval.unreviewedPermissions?.length ?? (approval.revision === 0 ? pending.length : 0);
  const unreviewed = unreviewedCount > 0;
  const changed =
    selected.length !== available.length ||
    selected.some((permission) =>
      !available.includes(permission) || targets[permission] !== approval.connectionTargets?.[permission],
    );
  const candidatesFor = (permission: string) =>
    approval.connectionCandidates?.filter((app) => app.appKey === permission.split(":")[1]) ?? [];
  const missingTarget = (permissions: string[]) =>
    permissions.some((permission) => permission.startsWith("app:") &&
      !candidatesFor(permission).some((app) => app.appInstanceId === targets[permission]),
    );

  async function save(permissions: string[]) {
    if (!approval || saving || missingTarget(permissions)) return;
    if (productionApp !== undefined && !await confirm({
      title: t("permissionApproval.productionTitle"),
      body: <>
        <p>{t("permissionApproval.productionBody", { name: productionApp })}</p>
        <p className="installation-release"><code>{releaseId}</code></p>
        {permissions.length ? <ul className="approval-summary">{permissions.map(permission => {
          const target = candidatesFor(permission).find(app => app.appInstanceId === targets[permission]);
          return <li key={permission}>
            {permissionLabels[permission] ? t(`permissionApproval.labels.${permissionLabels[permission]}`) : permission}
            {target && <span> · {target.name} · {target.ownerName ?? target.ownerSubject ?? t("permissionApproval.platformOwner")} · {target.appInstanceId}</span>}
          </li>;
        })}</ul> : <p>{t("permissionApproval.noSelection")}</p>}
      </>,
      confirmLabel: t("permissionApproval.productionConfirm"),
      tone: "primary",
    })) return;
    setSaved(false);
    const connectionTargets = Object.fromEntries(
      permissions.filter((permission) => permission.startsWith("app:"))
        .map((permission) => [permission, targets[permission]]),
    );
    setSaving(true);
    try {
      adopt(
        checked(
          await request<unknown>(`/api/v1/installations/${installationId}/permissions`, csrf, {
            method: "PUT",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ releaseId, expectedRevision: approval.revision, permissions, ...(Object.keys(connectionTargets).length ? { connectionTargets } : {}) }),
          }),
          installationId, releaseId,
        ),
      );
      setError(null);
      setSaved(true);
    } catch (caught) {
      setError(
        caught instanceof ApiError && caught.code === "permission_revision_changed"
          ? t("permissionApproval.changedElsewhere")
          : caught instanceof ApiError && caught.code === "connection_target_required"
          ? t("permissionApproval.targetChanged")
          : caught instanceof ApiError && caught.code === "installation_release_changed"
          ? t("permissionApproval.releaseChanged")
          : t("permissionApproval.saveFailed"),
      );
      if (caught instanceof ApiError && ["permission_revision_changed", "connection_target_required"].includes(caught.code)) void load(true);
    } finally {
      setSaving(false);
    }
  }

  return (
    <>
    {dialog}
    <fieldset className="permission-approval" onChange={() => setSaved(false)}>
      <legend>
        {t("permissionApproval.title")}{" "}
        {pending.length > 0 ? (
          <Badge tone={unreviewed ? "warning" : "neutral"}>
            {t(unreviewed ? "permissionApproval.pending" : "permissionApproval.reviewedWithExcluded", { count: unreviewed ? unreviewedCount : pending.length })}
          </Badge>
        ) : (
          <Badge tone="success">
            {t(approval.automaticPermissions?.length ? "permissionApproval.available" : "permissionApproval.approved")}
          </Badge>
        )}
      </legend>
      <p className="app-card-meta">{t("permissionApproval.scope")}</p>
      {requested.some(isBrowserPermission) && <p className="app-card-meta">{t("permissionApproval.devices")}</p>}
      {requested.map((permission) => (
        <div key={permission}>
          <label className="permission-approval-row">
            <input
              type="checkbox"
              checked={selected.includes(permission)}
              disabled={saving}
              onChange={(event) =>
                setSelected((current) =>
                  event.target.checked ? [...current, permission] : current.filter((value) => value !== permission),
                )
              }
            />
            <span>
              {permissionLabels[permission] ? t(`permissionApproval.labels.${permissionLabels[permission]}`) : permission}
              <code>{permission}</code>
              {approval.automaticPermissions?.includes(permission) &&
                <Badge tone="success">{t("permissionApproval.automatic")}</Badge>}
            </span>
          </label>
          {permission.startsWith("app:") && (
            <label className="permission-approval-target">
              {t("permissionApproval.target")}
              <select disabled={saving} value={targets[permission] ?? ""} onChange={(e) => setTargets({ ...targets, [permission]: e.target.value })}>
                <option value="">{t("permissionApproval.chooseTarget")}</option>
                {candidatesFor(permission).map((app) => (
                  <option key={app.appInstanceId} value={app.appInstanceId}>
                    {app.name} · {app.ownerName ?? app.ownerSubject ?? t("permissionApproval.platformOwner")} · {app.appInstanceId}
                  </option>
                ))}
              </select>
            </label>
          )}
        </div>
      ))}
      {saved && !error && <p role="status">{t("permissionApproval.saved")}</p>}
      {error && (
        <p role="alert" className="ui-empty-inline">
          {error}
        </p>
      )}
      <div className="permission-approval-actions">
        {pending.length > 0 && (
          <Button size="sm" variant="primary" disabled={saving || missingTarget(requested)} onClick={() => void save(requested)}>
            {t("permissionApproval.approveAll")}
          </Button>
        )}
        <Button size="sm" disabled={saving || missingTarget(selected) || (!unreviewed && !changed)} onClick={() => void save(selected)}>
          {t("permissionApproval.save")}
        </Button>
      </div>
    </fieldset>
    {showStewards && approval.approvedPermissions.includes("platform:stewards:claim") && (
      <StewardAssignment installationId={installationId} csrf={csrf} />
    )}
    </>
  );
}
