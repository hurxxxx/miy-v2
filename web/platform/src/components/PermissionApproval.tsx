import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ApiError, request } from "@miy/sdk";
import {
  availablePermissions, browserPermissionLabels, isBrowserPermission, validAutomaticPermissions,
} from "../app/browser-permissions";
import { ProviderSharing, type Sharing } from "./ProviderSharing";
import { StewardAssignment } from "./StewardAssignment";
import { Badge, Button, useConfirm } from "../ui";

/** GET /api/v1/installations/{id}/permissions for the current release. */
type Approval = {
  installationId: string;
  releaseId: string;
  requestedPermissions: string[];
  approvedPermissions: string[];
  automaticPermissions?: string[];
  unreviewedPermissions?: string[];
  revision: number;
  approvedAt: string | null;
  sharing?: Sharing | null;
};

// The database is the app's own; only platform permissions need approval
// (crates/miy/src/permissions.rs `external`).
const external = (permission: string) => permission !== "database" && !permission.startsWith("app:");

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
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const { confirm, dialog } = useConfirm();
  const adopt = useCallback(
    (next: Approval) => {
      setApproval(next);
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
  const sharing = showStewards && approval.sharing
    ? <ProviderSharing key={releaseId} data={approval.sharing} installationId={installationId}
        releaseId={releaseId} csrf={csrf} refresh={load} />
    : null;
  const outbound = approval.requestedPermissions.filter(p => p.startsWith("app:"));
  const connections = outbound.length > 0 && <p className="app-card-meta">
    {t("sharing.outbound")} {outbound.map(p => <code key={p}>{p}{approval.approvedPermissions.includes(p) ? " ✓ " : " "}</code>)}
  </p>;
  if (requested.length === 0)
    return <>{!outbound.length && !sharing && <p className="ui-empty-inline">{t("permissionApproval.none")}</p>}{connections}{sharing}</>;
  const available = availablePermissions(approval).filter(external);
  const pending = pendingPermissions(approval);
  const unreviewedCount = approval.unreviewedPermissions?.filter(external).length ?? (approval.revision === 0 ? pending.length : 0);
  const unreviewed = unreviewedCount > 0;
  const changed =
    selected.length !== available.length ||
    selected.some((permission) =>
      !available.includes(permission),
    );
  async function save(permissions: string[]) {
    if (!approval || saving) return;
    if (productionApp !== undefined && !await confirm({
      title: t("permissionApproval.productionTitle"),
      body: <>
        <p>{t("permissionApproval.productionBody", { name: productionApp })}</p>
        <p className="installation-release"><code>{releaseId}</code></p>
        {permissions.length ? <ul className="approval-summary">{permissions.map(permission => {
          return <li key={permission}>
            {permissionLabels[permission] ? t(`permissionApproval.labels.${permissionLabels[permission]}`) : permission}
          </li>;
        })}</ul> : <p>{t("permissionApproval.noSelection")}</p>}
      </>,
      confirmLabel: t("permissionApproval.productionConfirm"),
      tone: "primary",
    })) return;
    setSaved(false);
    setSaving(true);
    try {
      adopt(
        checked(
          await request<unknown>(`/api/v1/installations/${installationId}/permissions`, csrf, {
            method: "PUT",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ releaseId, expectedRevision: approval.revision, permissions }),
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
          : caught instanceof ApiError && caught.code === "installation_release_changed"
          ? t("permissionApproval.releaseChanged")
          : t("permissionApproval.saveFailed"),
      );
      if (caught instanceof ApiError && caught.code === "permission_revision_changed") void load(true);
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
          <Button size="sm" variant="primary" disabled={saving} onClick={() => void save(requested)}>
            {t("permissionApproval.approveAll")}
          </Button>
        )}
        <Button size="sm" disabled={saving || (!unreviewed && !changed)} onClick={() => void save(selected)}>
          {t("permissionApproval.save")}
        </Button>
      </div>
    </fieldset>
    {connections}
    {sharing}
    {showStewards && approval.approvedPermissions.includes("platform:stewards:claim") && (
      <StewardAssignment installationId={installationId} csrf={csrf} />
    )}
    </>
  );
}
