import { request, type Installation } from "@miy/sdk";
import { isBrowserPermission, validAutomaticPermissions } from "../app/browser-permissions";
import type { SharedApi } from "../components/SharedApiChanges";
import { instancePath, releaseStatus, type Pair } from "./releases";

type Snapshot = {
  installationId: string;
  releaseId: string;
  generation: number;
  desiredState: string;
  runtimeStatus: string;
  dbStatus: string;
  imageId: string | null;
};
type Database = {
  databaseId: string;
  status: string;
  schemaGeneration: number;
  schemaFingerprint: string | null;
};
type Target = { appId: string; environment: string };
type Check = { name: string; status: "passed" | "failed" | "not_checked"; code: string | null };
export type DataImpact = {
  environment: "prod"; blocked: boolean; copiesData: false; nextAction: string; requestId?: string;
  /** Production already ran this release, and its schema has not changed since. */
  ranInProduction: boolean;
  pendingMigrations?: { count: number; files: { version: string; fileName: string | null }[] };
  /** Absent when neither the installed nor the new release shares an API. */
  sharedApi?: SharedApi;
};
export type Plan = {
  releaseImpact: DataImpact;
  input: { target: Target; action: string; releaseId: string; imageId?: string | null };
  expectedState: { target: Target; installation: Snapshot | null; database: Database | null; officialAppDisabled?: boolean;
    review: {digest: string; promotionRequestId: string | null} };
  canSubmit: boolean;
  requiresConfirmation: boolean;
  preservesDatabase: boolean;
  desiredState: string;
  changes: string[];
  checks: Check[];
};
type PermissionReview = {
  installationId: string;
  releaseId: string;
  requestedPermissions: string[];
  approvedPermissions: string[];
  automaticPermissions?: string[];
  unreviewedPermissions?: string[];
  revision: number;
};
type DevContext = {
  target: Target & { appInstanceId: string };
  installation: Snapshot;
  database: Database;
  preview: { status: string };
  permissionReview: Omit<PermissionReview, "approvedPermissions">;
};
type Access = {
  appId: string;
  disabled: boolean;
  admission: { prod: "all" | "selected" };
  userGrants: { environment: string; permission: string; userId: string }[];
  groupGrants: { environment: string; permission: string; groupId: string }[];
};
export type Audience = { mode: "all" | "selected" | "none"; users: number; groups: number };

export type Review = {
  plan: Plan;
  schema: "new" | "different" | "same" | "unknown";
  audience: Audience;
  permissions: { name: string; status: "automatic" | "added" | "kept" | "excluded" | "removed" }[];
  /** Who already has production use, by id. */
  users: string[];
  groups: string[];
  blocked?: string;
  signature: string;
  /** Everything in the signature except the groups, which one decision may add to. */
  core: string;
};

function matches(item: Snapshot | null, row?: Installation) {
  if (!row) return item === null;
  return item && item.installationId === row.id && item.releaseId === row.releaseId &&
    item.generation === row.generation && Number.isSafeInteger(item.generation) &&
    item.desiredState === row.desiredState && item.runtimeStatus === row.runtimeStatus &&
    item.dbStatus === row.dbStatus && item.imageId === row.imageId;
}

const required = ["target", "authorization", "pendingOperation", "releaseAcceptance", "currentState", "input", "releaseImpact"];
type Candidate = Pick<Installation, "appId" | "releaseId"> & {
  promotionRequest?: { id: string; releaseId: string } | null;
};
const validTarget = (target: Target, dev: Candidate) =>
  target?.appId === dev.appId && target.environment === "prod";

/** The request that deploying this plan approves. When production goes back to
 *  a release that it already ran, a request for another one simply stays open. */
export function decidedRequest<T extends { id: string; releaseId: string }>(
  plan: Plan, dev: { releaseId: string; promotionRequest?: T | null },
) {
  const open = dev.promotionRequest;
  return open && (open.releaseId === dev.releaseId || !plan.releaseImpact.ranInProduction) ? open : undefined;
}

export function verifyPlan(plan: Plan, { dev, prod }: { dev: Candidate; prod?: Installation }) {
  if (!validTarget(plan.input?.target, dev) || !validTarget(plan.expectedState?.target, dev) ||
      plan.input.action !== "promote" || plan.input.releaseId !== dev.releaseId ||
      plan.input.imageId != null || plan.requiresConfirmation !== true || plan.preservesDatabase !== true ||
      plan.desiredState !== "running" || plan.expectedState.officialAppDisabled != null ||
      !Array.isArray(plan.changes) || !Array.isArray(plan.checks) || typeof plan.canSubmit !== "boolean" ||
      !plan.changes.includes("apply_migrations") || !plan.changes.includes("start_runtime") ||
      !plan.changes.includes("replace_release") || !plan.changes.includes(prod ? "stop_runtime" : "create_installation") ||
      (plan.canSubmit && (!required.every(name => plan.checks.some(c => c.name === name && c.status === "passed")) ||
        plan.checks.some(c => c.status !== "passed" && c.status !== "not_checked")))) {
    throw new Error("invalid_plan");
  }
  const pin = plan.expectedState.review;
  const data = plan.releaseImpact;
  const api = data?.sharedApi;
  const changes = data?.pendingMigrations;
  if (changes !== undefined && (!changes || !Number.isSafeInteger(changes.count) || changes.count < 0 ||
    !Array.isArray(changes.files) || changes.files.length !== Math.min(50, changes.count) ||
    changes.files.some(file => !file || typeof file.version !== "string" || !/^[1-9][0-9]*$/.test(file.version) ||
      (file.fileName !== null && (typeof file.fileName !== "string" || !/^[a-zA-Z0-9_.-]{1,92}\.sql$/.test(file.fileName)))))) {
    throw new Error("invalid_plan");
  }
  if (!pin || !/^[0-9a-f]{64}$/.test(pin.digest) || data?.environment !== "prod" ||
      data.copiesData !== false ||
      (api && (![api.added, api.changed, api.removed].every(Array.isArray) || !api.approvals)) ||
      (plan.canSubmit && data.blocked !== false)) throw new Error("invalid_plan");
  const decided = decidedRequest(plan, dev);
  if (!matches(plan.expectedState.installation, prod) || pin.promotionRequestId !== (decided?.id ?? null) ||
      (data.requestId ?? null) !== pin.promotionRequestId ||
      (plan.canSubmit && decided && decided.releaseId !== dev.releaseId)) throw new Error("state_changed");
}

const strings = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every(name => typeof name === "string");

function verifies(review: Pick<PermissionReview, "installationId" | "releaseId" | "requestedPermissions" | "revision">, item: Installation) {
  return review?.installationId === item.id && review.releaseId === item.releaseId &&
    Number.isSafeInteger(review.revision) && strings(review.requestedPermissions);
}

export function blocker(pair: Pair) {
  const { dev, prod } = pair;
  if (dev.appDisabled || prod?.appDisabled) return "disabled";
  if (!dev.canPromote || (prod && !prod.canPromote)) return "forbidden";
  const state = releaseStatus(pair);
  if (state === "busy") return "operation_in_progress";
  if (state === "current") return "current";
  if (dev.runtimeStatus !== "running" || dev.desiredState !== "running" || dev.dbStatus !== "ready") return "dev_stopped";
  if (dev.health?.status !== "healthy") return "dev_health";
  if (!dev.acceptance) return "untested";
  if (!dev.imageId || !dev.releaseId || !dev.appInstanceId) return "invalid_plan";
  if (prod && prod.releaseId === dev.releaseId && prod.imageId === dev.imageId &&
    prod.runtimeStatus === "running") return "prod_health";
}

/** Read the actual prod policy both before and after a deployment. */
export async function productionPolicy({ dev, prod }: Pair, signal?: AbortSignal) {
  const [access, approval] = await Promise.all([
    request<Access>(instancePath(dev.appInstanceId!) + "/access", undefined, { signal }),
    prod ? request<PermissionReview>("/api/v1/installations/" + encodeURIComponent(prod.id) +
      "/permissions?releaseId=" + encodeURIComponent(prod.releaseId), undefined, { signal }) : undefined,
  ]);
  if (access.appId !== dev.appId || access.disabled !== false || !["all", "selected"].includes(access.admission?.prod) ||
      !Array.isArray(access.userGrants) || !Array.isArray(access.groupGrants) ||
      (prod && (!approval || !verifies(approval, prod) || !strings(approval.approvedPermissions) ||
        !validAutomaticPermissions(approval.automaticPermissions, approval.requestedPermissions) ||
        (approval.unreviewedPermissions !== undefined && !strings(approval.unreviewedPermissions))))) {
    throw new Error("state_changed");
  }
  const users = access.userGrants.filter(g => g.environment === "prod" && g.permission === "use").map(g => g.userId).sort();
  const groups = access.groupGrants.filter(g => g.environment === "prod" && g.permission === "use").map(g => g.groupId).sort();
  if (!strings(users) || !strings(groups)) throw new Error("state_changed");
  const audience: Audience = {
    mode: access.admission.prod === "all" ? "all" : users.length || groups.length ? "selected" : "none",
    users: users.length, groups: groups.length,
  };
  return { audience, users, groups, approval };
}

/** Give groups use of the production app. The server requires an administrator. */
export async function allowGroups(appId: string, groups: string[], csrf: string, signal: AbortSignal) {
  for (const groupId of groups) await request("/api/v1/group-grants", csrf, {
    method: "PUT", signal, body: JSON.stringify({ appId, groupId, environment: "prod", permission: "use", enabled: true }),
  });
}

export async function readReview(pair: Pair, csrf: string, signal?: AbortSignal): Promise<Review> {
  const { dev, prod } = pair;
  const uuid = dev.appInstanceId!;
  const root = instancePath(uuid);
  const [plan, context, { approval, audience, users, groups }] = await Promise.all([
    request<Plan>(root + "/runtime/preflight", csrf, { method: "POST", signal, body: JSON.stringify({
      target: { appId: dev.appId, environment: "prod" }, action: "promote", releaseId: dev.releaseId,
    }) }),
    request<DevContext>(root + "/development-context", undefined, { signal }),
    productionPolicy(pair, signal),
  ]);
  verifyPlan(plan, pair);
  const testDb = context.database;
  const liveDb = plan.expectedState.database;
  if (context.target?.appInstanceId !== uuid || context.target.appId !== dev.appId ||
    context.target.environment !== "dev" || !matches(context.installation, dev) ||
    !verifies(context.permissionReview, dev) || !testDb?.databaseId || testDb.status !== "ready" ||
    (liveDb !== null && (!liveDb?.databaseId || liveDb.databaseId === testDb.databaseId ||
      !Number.isSafeInteger(liveDb.schemaGeneration))) || (prod?.dbStatus === "ready" && !liveDb)) {
    throw new Error("state_changed");
  }
  const schema = !liveDb ? "new" : !liveDb.schemaFingerprint || !testDb.schemaFingerprint ? "unknown" :
    liveDb.schemaFingerprint === testDb.schemaFingerprint ? "same" : "different";
  const previously = approval?.requestedPermissions ?? [];
  const requested = context.permissionReview.requestedPermissions;
  const permissions: Review["permissions"] = [...new Set([...requested, ...previously])]
    .filter(name => name !== "database").map(name => ({
      name, status: !requested.includes(name) ? "removed" :
        (approval?.automaticPermissions?.includes(name) || (!previously.includes(name) && isBrowserPermission(name))) ?
          "automatic" : !previously.includes(name) ? "added" :
            approval?.approvedPermissions.includes(name) ? "kept" : "excluded",
    }));
  const blocked = ["busy", "owned"].includes(context.preview?.status) ? "active_dev_session" :
    context.preview?.status !== "available" ? "database_not_ready" :
    !plan.canSubmit ? plan.checks.find(c => c.status === "failed")?.code ?? "preflight_failed" : undefined;
  // Compare only fields shown in the review or used in the decision. Never send
  // the dev approval, audience, secrets or a client-constructed snapshot to prod.
  // The server's digest also covers the groups, so the core leaves it out. Its
  // other inputs are read here or compared with the pair before submission.
  const { review: pin, ...target } = plan.expectedState;
  const core = JSON.stringify([target, pin.promotionRequestId, plan.releaseImpact, plan.changes, plan.checks, testDb,
    permissions, approval?.revision, users, audience.mode === "all"]);
  const signature = JSON.stringify([core, pin, groups]);
  return { plan, schema, permissions, audience, users, groups, blocked, signature, core };
}
