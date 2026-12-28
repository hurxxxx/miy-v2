import { isApiError, request, type AppDetail, type Installation, type LastOperation } from "@miy/sdk";

export function personLabel(id: string, name?: string | null) {
  return name && name !== id ? `${name} (${id})` : id;
}

export const filters = ["all", "submitted", "ready", "untested", "busy", "attention", "current"] as const;
export type Filter = (typeof filters)[number];
export type ReleaseStatus = Exclude<Filter, "all" | "submitted">;
export type Pair = { dev: Installation; prod?: Installation };
export const instancePath = (uuid: string) => "/api/v1/app-instances/" + encodeURIComponent(uuid);
const busy = (job?: LastOperation | null) => job?.status === "queued" || job?.status === "running";
export const running = (row: Installation) =>
  row.desiredState === "running" && row.runtimeStatus === "running" && row.dbStatus === "ready";

export function closedRequest(dev: Installation) {
  const item = dev.closedPromotionRequest;
  if (dev.environment === "dev" && dev.canManage && !dev.promotionRequest &&
    item?.releaseId === dev.releaseId && (item.decision === "rejected" || item.decision === "withdrawn")) return item;
}

export function testable(dev: Installation) {
  return dev.environment === "dev" && dev.kind === "docker_app" && dev.distribution === "organization" &&
    !!dev.appInstanceId && dev.canManage && running(dev) && !busy(dev.lastOperation) && !dev.appDisabled;
}

export function isLive({ dev, prod }: Pair) {
  return !!prod && !prod.appDisabled && !dev.appDisabled && prod.releaseId === dev.releaseId &&
    !!dev.imageId && prod.imageId === dev.imageId && running(prod) && prod.health?.status === "healthy";
}

export function releaseStatus({ dev, prod }: Pair): ReleaseStatus {
  if (busy(dev.lastOperation) || busy(prod?.lastOperation)) return "busy";
  if (dev.appDisabled || prod?.appDisabled) return "attention";
  if (isLive({ dev, prod })) return "current";
  if (!testable(dev) || dev.health?.status !== "healthy" || !dev.canPromote ||
    (prod && (!prod.canPromote || !prod.canManage))) return "attention";
  if (!dev.acceptance) return "untested";
  if (prod && (!running(prod) || prod.health?.status !== "healthy" || (prod.lastOperation?.action === "promote" &&
    prod.lastOperation.status === "failed" && prod.lastOperation.releaseId === dev.releaseId))) return "attention";
  return "ready";
}

export const hasDevelopmentInstall = (dev: Installation) =>
  dev.environment === "dev" && dev.kind === "docker_app" && dev.distribution === "organization" &&
  !!dev.appInstanceId && dev.canManage && dev.runtimeStatus !== "removed";

export function releasePairs(items: Installation[]) {
  const production = new Map(items.filter(i => i.environment === "prod").map(i => [i.appInstanceId, i]));
  const priority = { busy: 0, ready: 1, untested: 2, attention: 3, current: 4 };
  return items.filter(hasDevelopmentInstall)
    .map(dev => ({ dev, prod: production.get(dev.appInstanceId) }))
    .sort((a, b) => Number(!!b.dev.promotionRequest) - Number(!!a.dev.promotionRequest) || priority[releaseStatus(a)] - priority[releaseStatus(b)] ||
      (b.dev.acceptance?.checkedAt ?? "").localeCompare(a.dev.acceptance?.checkedAt ?? "") ||
      a.dev.name.localeCompare(b.dev.name));
}

// The display key can be reused by different owners. All reads and writes use the
// immutable instance UUID. The runtime API also checks the internal app id.
export function readPair(detail: AppDetail, uuid: string): Pair | undefined {
  if (detail?.app?.appInstanceId !== uuid || detail.app.distribution !== "organization" ||
    !Array.isArray(detail.installations) || detail.installations.some(item =>
      item.appId !== detail.app.id || item.appInstanceId !== uuid || item.kind !== "docker_app" ||
      item.distribution !== "organization" ||
      item.appDisabled !== detail.app.disabled || !item.canManage)) return;
  const dev = detail.installations.find(item => item.environment === "dev");
  const prod = detail.installations.find(item => item.environment === "prod");
  if (dev && hasDevelopmentInstall(dev) && detail.installations.length === (prod ? 2 : 1)) return { dev, prod };
}

export async function currentPair(uuid: string, signal?: AbortSignal) {
  const detail = await request<AppDetail>(instancePath(uuid), undefined, { signal });
  const pair = readPair(detail, uuid);
  if (!pair) throw new Error("state_changed");
  return pair;
}

// Do not invalidate open dialogs on each heartbeat. Bind a decision to the
// release, its evidence, operational state, permissions and control generation.
export function installationKey(row?: Installation) {
  return row && JSON.stringify([row.appInstanceId, row.appId, row.id, row.name, row.releaseId,
    row.imageId, row.sourceCommit, row.version, row.generation, row.runtimeStatus, row.dbStatus,
    row.desiredState, row.appDisabled, row.canManage, row.canPromote, row.health?.status,
    row.environment === "dev" ? [row.acceptance, row.promotionRequest, closedRequest(row), row.promotionRejection] : null, row.lastOperation?.id, row.lastOperation?.status]);
}

export function issue(error: unknown) {
  if (isApiError(error)) {
    if (error.status === 403 && error.code === "reauthentication_required") return error.code;
    if (error.status === 403 || error.status === 401) return "forbidden";
    return error.code;
  }
  return error instanceof Error && ["state_changed", "invalid_plan", "unverified_job"].includes(error.message)
    ? error.message : "unknown";
}
