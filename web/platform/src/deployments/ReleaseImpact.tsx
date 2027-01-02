import { useEffect, useState } from "react";
import { Check, KeyRound, UsersRound } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { Installation } from "@miy/sdk";
import { availablePermissions } from "../app/browser-permissions";
import { permissionLabels } from "../components/PermissionApproval";
import { SharedApiChanges } from "../components/SharedApiChanges";
import { Badge, Loading, Notice, type Tone } from "../ui";
import { productionPolicy, type Audience, type Review } from "./review";
import { running, type Pair } from "./releases";

const tones: Record<Review["permissions"][number]["status"], Tone> = {
  automatic: "success", added: "warning", kept: "success", excluded: "neutral", removed: "neutral",
};

export function AudienceSummary({ audience }: { audience: Audience }) {
  const { t } = useTranslation("deployments");
  const scope = audience.mode !== "selected" ? audience.mode :
    !audience.users ? "groups" : !audience.groups ? "users" : "selected";
  return <>
    <p>{t("audiences." + scope, { users: audience.users, groups: audience.groups })}</p>
    {audience.mode !== "all" && <p>{t("roleAccess")}</p>}
  </>;
}

type Policy = Awaited<ReturnType<typeof productionPolicy>>;

export function ProductionReadiness({ pair, revision }: { pair: Pair; revision: number }) {
  const { t } = useTranslation("deployments");
  const [current, setCurrent] = useState<Policy | null>();
  useEffect(() => {
    const controller = new AbortController();
    setCurrent(undefined);
    void productionPolicy(pair, controller.signal).then(value => {
      if (!controller.signal.aborted) setCurrent(value);
    }).catch(() => {
      if (!controller.signal.aborted) setCurrent(null);
    });
    return () => controller.abort();
  }, [pair.dev.appInstanceId, pair.prod?.id, pair.prod?.releaseId, pair.prod?.generation, revision]);
  if (current === undefined) return <Loading />;
  if (!current?.approval) return <Notice tone="warning">{t("policyUnavailable")}</Notice>;
  const { approval, audience } = current;
  const permissions = approval.requestedPermissions.filter(name => name !== "database");
  const available = availablePermissions(approval);
  const approved = permissions.filter(name => available.includes(name));
  const pending = permissions.filter(name => !approved.includes(name) &&
    (approval.unreviewedPermissions?.includes(name) ?? approval.revision === 0));
  return <section className="release-panel release-impact">
    <h2>{t("afterDeploy")}</h2>
    <div>
      <UsersRound size={17} aria-hidden="true" />
      <div>
        <h3>{t("audience")}</h3>
        <AudienceSummary audience={audience} />
      </div>
    </div>
    <div>
      <KeyRound size={17} aria-hidden="true" />
      <div>
        <h3>{t("permissions")}</h3>
        <p>{permissions.length ? t("approvedCount", { total: permissions.length, approved: approved.length }) : t("noPermissions")}</p>
        {pending.length > 0 && <strong className="release-caution">{t("awaitApproval", { count: pending.length })}</strong>}
        {!!permissions.length && <ul>
          {permissions.map(name => <li key={name}>
            <PermissionName name={name} />
            {approval.automaticPermissions?.includes(name) ? <Badge tone="success">{t("permissionsState.automatic")}</Badge> :
              approved.includes(name) ? <Badge tone="success">{t("approved")}</Badge> :
              pending.includes(name) ? <Badge tone="warning">{t("pendingReview")}</Badge> :
                <Badge tone="neutral">{t("permissionsState.excluded")}</Badge>}
          </li>)}
        </ul>}
      </div>
    </div>
  </section>;
}

export function PermissionName({ name }: { name: string }) {
  const { t } = useTranslation("deployments");
  return <span title={name}>{Object.hasOwn(permissionLabels, name)
    ? t(`console:permissionApproval.labels.${permissionLabels[name]}`) : name}</span>;
}

export function DatabaseImpact({ installed, value }: {
  installed: boolean; value: Review["plan"]["releaseImpact"]["pendingMigrations"];
}) {
  const { t } = useTranslation("deployments");
  return <>{!installed ? t("effect.dataNew") : value == null ? t("effect.dataUnknown") :
    value.count === 0 ? t("effect.dataKept") : t("effect.dataChanged", { total: value.count })}</>;
}

export function MigrationFiles({ value }: { value: Review["plan"]["releaseImpact"]["pendingMigrations"] }) {
  const { t } = useTranslation("deployments");
  if (!value?.count) return null;
  return <details className="release-migrations">
    <summary>{t("migration.files", { total: value.count })}</summary>
    <ol>{value.files.map(file => (
      <li key={file.version}><code>{file.fileName || t("migration.version", { version: file.version })}</code></li>
    ))}</ol>
    {value.count > value.files.length && <p>{t("migration.truncated")}</p>}
    <p>{t("migration.review")}</p>
  </details>;
}

/** What changes for the people who use the app, one line each. */
export function ReleaseImpact({ review, prod }: { review: Review; prod?: Installation }) {
  const { t } = useTranslation("deployments");
  const { sharedApi, pendingMigrations } = review.plan.releaseImpact;
  const added = review.permissions.filter(item => item.status === "added");
  // A difference is expected while changes wait; otherwise it needs a look.
  const unsure = prod && (review.schema === "unknown" || (review.schema === "different" && !pendingMigrations?.count));
  return <section className="release-panel release-impact">
    <h2>{t("effect.title")}</h2>
    <dl className="release-facts">
      <dt>{t("effect.data")}</dt>
      <dd>
        <DatabaseImpact installed={!!prod} value={pendingMigrations} />
        {unsure && <p className="release-caution">{t("schema." + review.schema)}</p>}
        {prod && <MigrationFiles value={pendingMigrations} />}
      </dd>
      <dt>{t("effect.stop")}</dt>
      <dd>{t(!prod ? "effect.none" : running(prod) ? "effect.stopShort" : "effect.restart")}</dd>
      <dt>{t("effect.permissions")}</dt>
      <dd>
        {added.length ? <>
          {added.map(({ name }) => <span key={name} className="release-permission"><PermissionName name={name} /></span>)}
          <p className="release-caution">{t("effect.approveAfter")}</p>
        </> : t("effect.none")}
        {review.permissions.length > added.length && <details>
          <summary>{t("effect.allPermissions", { total: review.permissions.length })}</summary>
          <ul>
            {review.permissions.map(({ name, status }) => <li key={name}>
              <PermissionName name={name} />
              <Badge tone={tones[status]}>{t("permissionsState." + status)}</Badge>
            </li>)}
          </ul>
        </details>}
      </dd>
      {sharedApi && <>
        <dt>{t("sharedApi.title")}</dt>
        <dd><SharedApiChanges value={sharedApi} /></dd>
      </>}
    </dl>
  </section>;
}

export function PlanChecks({ review }: { review: Review }) {
  const { t } = useTranslation("deployments");
  const { plan } = review;
  const deferred = plan.checks.filter(check => check.status === "not_checked");
  return <>
    <ul className="release-checks">
      {["authorization", "releaseAcceptance", "pendingOperation", "currentState"].filter(name =>
        plan.checks.some(check => check.name === name && check.status === "passed"),
      ).map(name => <li key={name}>
        <Check size={16} aria-hidden="true" />{t("checks." + name)}
      </li>)}
    </ul>
    <details>
      <summary>{t("sequence")}</summary>
      <ol>
        {plan.changes.map(change => <li key={change}>{t("changes." + change, { defaultValue: change })}</li>)}
      </ol>
    </details>
    {deferred.length > 0 && <p className="release-muted">{t("deferred", {
      checks: deferred.map(check => t("checks." + check.name, { defaultValue: check.name })).join(", "),
    })}</p>}
  </>;
}
