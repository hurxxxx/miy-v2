import { expect, test, type Page } from "@playwright/test";
import { browserUser, defaultPreferences, mockSurface } from "./browser-surface";
import type { Installation, RuntimeJob } from "@miy/sdk";
import type { SharedApi } from "../web/platform/src/components/SharedApiChanges";

const id = (n: number) => "ab020a10-6082-46b5-9213-" + n.toString().padStart(12, "0");
const detail = "/admin/deployments/" + id(1);
const list = "/admin/deployments";
const checks = [
  { scope: "신청서 작성과 회수", result: "passed", actor: "신청자", evidence: "작성한 신청서를 회수하고 임시 저장 목록에서 다시 열었습니다." },
  { scope: "부서별 열람 권한", result: "passed", actor: "결재자", evidence: "다른 부서 신청서의 상세 조회가 거부되는 것을 확인했습니다." },
];

function row(n = 1, prod = false): Installation {
  return {
    id: id(n + (prod ? 2000 : 1000)), appId: "app-" + n, appInstanceId: id(n),
    appKey: "purchase", ownerSubject: "minji", name: "구매 신청", manifestName: "구매 신청",
    environment: prod ? "prod" : "dev", appDisabled: false,
    dbStatus: "ready", desiredState: "running", runtimeStatus: "running", kind: "docker_app", generation: 12,
    distribution: "organization", iconKey: "briefcase", canManage: true, canPromote: true, canOpen: !prod,
    releaseId: id(n + (prod ? 4000 : 3000)), version: prod ? "1.2.0" : "1.3.0",
    sourceCommit: (prod ? "b" : "c").repeat(40), imageId: "sha256:" + (prod ? "b" : "c").repeat(64),
    health: { status: "healthy", consecutiveFailures: 0, checkedAt: new Date().toISOString(), errorCode: null },
    lastOperation: null, acceptance: {
      checkedAt: "2026-12-18T05:30:00Z", recordedBy: "minji", structured: true,
      note: "구매 요청과 승인 권한 변경을 두 계정으로 확인했습니다.", checks: structuredClone(checks),
    }, panels: [], ui: { entry: "/unused", export: "./AppRoot", contractVersion: "miy.ui/v1alpha1" },
  };
}

function snapshot(item: Installation) {
  const { id: installationId, generation, releaseId, imageId, desiredState, dbStatus, runtimeStatus } = item;
  return { installationId, generation, releaseId, imageId, desiredState, dbStatus, runtimeStatus };
}

function examples() {
  const names = ["회의실 예약", "출장 정산", "비품 대여", "근태 관리", "교육 이력", "입사 지원", "재고 현황"];
  return names.flatMap((name, index) => {
    const n = index + 2;
    const dev = { ...row(n), name, iconKey: ["calendar", "clipboard-list", "package", "users", "book-open", "user", "layers"][index],
      appKey: ["rooms", "expenses", "purchase", "attendance", "courses", "recruit", "stock"][index],
      ownerSubject: ["yuna", "jimin", "soojin", "jiho", "minji", "seojun", "jun"][index],
      version: ["1.0.0", "2.2.1", "1.1.0", "3.0.2", "1.0.0", "1.2.0", "1.8.0"][index] };
    dev.acceptance!.recordedBy = dev.ownerSubject;
    dev.acceptance!.checkedAt = new Date(Date.parse(dev.acceptance!.checkedAt) - (index + 1) * 4500000).toISOString();
    if ([1, 2].includes(index)) dev.acceptance = null;
    if ([0, 2].includes(index)) return [dev];
    const prod = { ...dev, ...row(n, true), name, version: ["", "2.2.0", "", "3.0.1", "0.9.0"][index] ?? dev.version };
    if (index === 3) dev.health.status = "degraded";
    if (index >= 4) Object.assign(prod, { releaseId: dev.releaseId, imageId: dev.imageId, version: dev.version });
    return [dev, prod];
  });
}

async function mock(page: Page, options: { admin?: boolean; english?: boolean; first?: boolean; reviewer?: boolean } = {}) {
  await mockSurface(page, "console");
  const dev = row();
  const root = "/api/v1/app-instances/" + id(1);
  const state = {
    dev, prod: options.first ? undefined : row(1, true), extra: [] as Installation[],
    platformState: options.first ? "new" : "approved", wrongPermissionRelease: false,
    reviewerId: "admin", requireSignIn: false, resolutions: [] as unknown[], blocked: false, digest: "a".repeat(64),
    ranInProduction: false, resubmit: false, sharedApi: undefined as SharedApi | undefined,
    accepted: [] as unknown[], plans: [] as unknown[], writes: [] as Record<string, unknown>[],
    migration: "pending" as "pending" | "none" | "unknown" | "invalid",
    corrupt: false, fail: "", preview: "available", revision: 2, schema: 3, loseReply: false,
    holdReply: undefined as Promise<void> | undefined, refuseReply: false,
    job: undefined as RuntimeJob | undefined, missingJob: false, devOffline: false, audience: "selected", groupId: "staff",
    groups: [] as { id: string; name: string; active: boolean }[], grants: [] as unknown[], granted: [] as string[],
    refuseGrant: false, afterGrant: undefined as (() => void) | undefined,
  };
  const installations = () => [dev, ...(state.prod ? [state.prod] : [])];
  const app = () => ({ id: dev.appId, name: dev.name, disabled: dev.appDisabled, appKey: dev.appKey,
    appInstanceId: dev.appInstanceId, distribution: dev.distribution, ownerSubject: dev.ownerSubject });
  // The server leaves a request for another release alone when production goes back.
  const decided = () => dev.promotionRequest && (!state.ranInProduction || dev.promotionRequest.releaseId === dev.releaseId) ?
    dev.promotionRequest.id : undefined;
  const expected = () => ({
    target: { appId: dev.appId, environment: "prod" },
    review: { digest: state.digest, promotionRequestId: decided() ?? null },
    installation: state.prod ? snapshot(state.prod) : null,
    database: state.prod ? { databaseId: id(5000), status: "ready", schemaGeneration: state.schema, schemaFingerprint: "c".repeat(64) } : null,
  });
  await page.route("**/api/**", async route => {
    const req = route.request();
    const url = new URL(req.url());
    const path = url.pathname;
    const reply = (json: unknown, status = 200) => route.fulfill({ json, status });
    const prod = state.prod;
    if (path === "/api/v1/me") return reply(browserUser(route, {
      id: state.reviewerId, name: "관리자", csrf: "fixture", admin: options.admin ?? true,
      preferences: { ...defaultPreferences, locale: options.english ? "en-US" : "ko-KR" },
    }));
    if (path === root + "/promotion-requests") return reply({ requests: [] });
    if (path === "/api/v1/runtime/production-reviews") {
      const item = state.dev.promotionRequest;
      const { appId, appInstanceId, name, version, sourceCommit, imageId } = dev;
      return reply({ requests: !options.reviewer || !item ? [] : [{
        id: item.id, releaseId: item.releaseId, summary: item.summary, submittedAt: item.submittedAt,
        appId, appInstanceId, name, version, sourceCommit, imageId, status: "pending",
        requestedPermissions: ["platform:files:write"], passed: 2, notRun: 1,
        productionReleaseId: state.wrongPermissionRelease ? id(890) : prod?.releaseId ?? null,
        productionPlatformPermissions: { "platform:files:write": state.platformState },
      }] });
    }
    if (path === "/api/v1/runtime/installations") return reply([
      ...installations().filter(item => !options.reviewer || item.environment === "prod"), ...state.extra,
    ]);
    if (path === "/api/v1/dev/jobs") return reply({ jobs: [] });
    if (path === "/api/v1/app-registrations") return reply([]);
    if (path === "/api/v1/apps") return reply({ apps: [app()], nextCursor: null });
    if (path === root) return state.devOffline ? reply({error:{code:"forbidden"}},403) : reply({ app: app(), installations: installations() });
    if (path === root + "/development-context") return reply({
      target: { appId: dev.appId, appInstanceId: dev.appInstanceId, environment: "dev" },
      database: { databaseId: id(5001), schemaGeneration: 4, schemaFingerprint: "e".repeat(64), status: "ready" },
      preview: { status: state.preview }, installation: snapshot(dev),
      permissionReview: { installationId: dev.id, releaseId: dev.releaseId, revision: 3,
        requestedPermissions: ["platform:directory:read", "platform:files:write", "platform:files:read", "frame:microphone"] },
    });
    if (path === "/api/v1/users") return reply([]);
    if (path === "/api/v1/groups") return reply(state.groups);
    if (path === "/api/v1/group-grants") {
      expect(req.method()).toBe("PUT");
      expect(req.headers()["x-miy-csrf"]).toBe("fixture");
      const grant = req.postDataJSON();
      state.grants.push(grant);
      if (state.refuseGrant) return reply({ error: { code: "forbidden" } }, 403);
      state.granted.push(grant.groupId);
      // The server's digest covers who may use production.
      state.digest = "d".repeat(64);
      state.afterGrant?.();
      return reply({ updated: true });
    }
    if (path === root + "/access" || path === "/api/v1/apps/" + dev.appId + "/access") return reply({
      appId: dev.appId, disabled: false, admission: { prod: state.audience, dev: "selected" },
      userGrants: [], groupGrants: [...(options.first ? [] : [state.groupId]), ...state.granted]
        .map(groupId => ({ groupId, environment: "prod", permission: "use" })) });
    if (prod && path === "/api/v1/installations/" + prod.id + "/permissions") {
      expect(url.searchParams.get("releaseId")).toBe(prod.releaseId);
      if (prod.releaseId === dev.releaseId) return reply({ installationId: prod.id,
        releaseId: prod.releaseId, revision: 3, requestedPermissions: [
          "platform:directory:read", "platform:files:write", "platform:files:read", "frame:microphone",
        ], automaticPermissions: ["frame:microphone"], approvedPermissions: ["platform:directory:read"], unreviewedPermissions: ["platform:files:write"],
      });
      return reply({ installationId: prod.id, releaseId: prod.releaseId, revision: state.revision,
        requestedPermissions: ["platform:directory:read", "platform:files:read", "frame:clipboard-write"],
        approvedPermissions: ["platform:directory:read"] });
    }
    if (req.method() !== "GET") {
      expect(req.headers()["x-miy-csrf"]).toBe("fixture");
      expect(req.method()).toBe("POST");
    }
    if (state.requireSignIn && req.method() === "POST" && (path.endsWith("/resolve") || path === root + "/runtime"))
      return reply({ error: { code: "reauthentication_required" } }, 403);
    if (dev.promotionRequest && path === root + "/promotion-requests/" + dev.promotionRequest.id + "/resolve") {
      state.resolutions.push(req.postDataJSON());
      const id = dev.promotionRequest.id;
      dev.promotionRequest = null;
      if (state.holdReply) await state.holdReply;
      if (state.refuseReply) return reply({ error: { code: "state_changed" } }, 409);
      if (state.loseReply) return route.abort("connectionreset");
      return reply({ status: "rejected", id });
    }
    if (path === "/api/v1/me/activity") return route.fulfill({ status: 204, body: "" });
    if (path === root + "/test-acceptance") {
      const data = req.postDataJSON();
      state.accepted.push(data);
      dev.acceptance = { ...data, checkedAt: new Date().toISOString(), recordedBy: "admin", structured: true };
      return reply({ ...dev.acceptance, tested: true, releaseId: dev.releaseId });
    }
    if (path === root + "/runtime/preflight") {
      const input = req.postDataJSON();
      state.plans.push(input);
      if (state.fail === "forbidden") return reply({ error: { code: state.fail } }, 403);
      const changes = [prod ? "stop_runtime" : "create_installation", "replace_release", "apply_migrations", "start_runtime"];
      return reply({
        input: { ...input, imageId: null, releaseId: state.corrupt ? id(667) : input.releaseId },
        expectedState: expected(), canSubmit: !state.fail && !state.blocked, changes,
        releaseImpact: { environment: "prod", blocked: state.blocked, copiesData: false,
          pendingMigrations: state.migration === "invalid" ? null : state.migration === "unknown" ? undefined :
            state.migration === "none" ? { count: 0, files: [] } : { count: 1, files: [{version: "4", fileName: "0004_capacity.sql"}] },
          requestId: decided(), ranInProduction: state.ranInProduction, sharedApi: state.sharedApi,
          nextAction: state.resubmit ? "resubmit_evidence" : state.blocked ? "verify_development" : "continue" },
        desiredState: "running", requiresConfirmation: true, preservesDatabase: true, fullyChecked: false,
        checks: [
          { name: "releaseImpact", status: state.blocked ? "failed" : "passed", code: state.blocked ? "release_impact_blocked" : null },
          ...["target","authorization","pendingOperation","currentState","input","releaseAcceptance"].map(name =>
            name === "releaseAcceptance" && state.fail ? { name, status: "failed", code: state.fail } : { name, status: "passed" }),
          ...["image","imagePlatform","migrationCompatibility","containerOwnership"].map(name => ({name, status: "not_checked"})),
        ],
      });
    }
    if (path === root + "/runtime") {
      const data = req.postDataJSON();
      state.writes.push(data);
      state.job = { ...data, id: id(901), requestId: data.idempotencyKey, appId: dev.appId, status: "running",
        step: "preparing_database", imageId: dev.imageId, installationId: prod?.id ?? null };
      if (state.holdReply) await state.holdReply;
      if (state.loseReply) return route.abort();
      return reply(state.job);
    }
    if (path === "/api/v1/runtime/jobs") {
      expect(url.searchParams.get("requestId")).toBe(state.job?.requestId);
      expect(url.searchParams.get("appId")).toBe(dev.appId);
      expect(url.searchParams.get("environment")).toBe("prod");
      return reply({ jobs: state.missingJob ? [] : [state.job], nextCursor: null });
    }
    if (path === "/api/v1/runtime/jobs/" + id(901)) return reply(state.job);
    if (req.method() !== "GET") throw new Error("Unexpected write " + path);
    return reply({}, 404);
  });
  return { state, expected, finish: () => {
    state.prod = { ...row(1, true), releaseId: dev.releaseId, version: dev.version, imageId: dev.imageId, lastOperation: state.job! };
    Object.assign(state.job!, { status: "succeeded", step: "succeeded", installationId: state.prod.id });
  }};
}

const snap = async (page: Page, name: string) => {
  if (process.env.MIY_RELEASE_SCREENSHOTS)
    await page.screenshot({ path: process.env.MIY_RELEASE_SCREENSHOTS + "/" + name + ".png", fullPage: true, animations: "disabled" });
};

const review = (page: Page) => page.getByRole("button", { name: /^(배포|.+에 배포)$/ });
const commit = (page: Page) => page.getByRole("dialog").getByRole("button", { name: "운영 배포 시작" });

test("a downgrade warning remains visible in the final production confirmation", async ({ page }) => {
  const { state } = await mock(page);
  state.dev.version = "0.1.0";
  state.prod!.version = "1.10.0";
  await page.goto(detail);
  await review(page).click();
  await expect(page.getByRole("dialog")).toContainText("버전 번호가 운영과 같거나 낮습니다");
  await page.keyboard.press("Escape");
  expect(state.writes).toHaveLength(0);
});

test("a narrow production list exposes the review link without horizontal scrolling", async ({ page }) => {
  await mock(page);
  await page.goto(list);
  const link = page.locator(".release-table .release-row-link").first();
  await expect(link).toBeVisible();
  for (const width of [768, 540, 390, 320]) {
    await page.setViewportSize({ width, height: 844 });
    await expect.poll(() => link.evaluate((node) => {
      const frame = node.closest(".release-table-wrap")!;
      const { left, right } = node.getBoundingClientRect();
      return frame.scrollWidth <= frame.clientWidth + 1 && left >= 0 && right <= window.innerWidth;
    })).toBe(true);
  }
  await link.focus();
  await page.keyboard.press("Enter");
  await expect(review(page)).toBeVisible();
});

test("an administrator can find the exact app, compare versions, cancel or promote, and verify production", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 960 });
  const { state, expected, finish } = await mock(page);
  state.extra = examples();
  await page.goto("/environments/dev");
  await page.getByRole("link", { name: "운영 배포", exact: true }).click();
  await expect(page.locator(".release-table tbody tr")).toHaveCount(8);
  await page.evaluate(() => document.fonts.ready);
  await snap(page, "list");
  await page.getByRole("searchbox", { name: /앱 이름/ }).fill("ㄱㅁㅅㅊ minji");
  await expect(page.locator(".release-table tbody tr")).toHaveCount(1);
  await page.getByRole("link", { name: /구매 신청.*배포 검토/ }).click();
  await expect(review(page)).toBeEnabled();
  const impact = page.locator(".release-impact");
  await expect(impact.locator(".release-permission")).toHaveText(["플랫폼 파일 올리기"]);
  await impact.getByText("전체 권한 5건", { exact: true }).click();
  await expect(page.locator(".console-breadcrumb .console-scope.is-prod")).toHaveText("운영 영역");
  await expect(page.locator(".console-breadcrumb .is-dev")).toHaveCount(0);
  await expect(page.getByText("새 요청", { exact: true })).toHaveCount(1);
  await expect(page.getByText("승인 유지", { exact: true })).toHaveCount(1);
  await expect(page.getByText("자동 허용", { exact: true })).toHaveCount(1);
  await expect(page.getByText("마이크로 녹음", { exact: true })).toBeVisible();
  await expect(page.getByText("미승인", { exact: true })).toHaveCount(1);
  await expect(page.getByText("요청 종료", { exact: true })).toHaveCount(1);
  await expect(impact).toContainText("운영 데이터 유지, DB 변경 1건");
  await impact.getByText("적용할 DB 변경 파일 1개", { exact: true }).click();
  await expect(page.getByText("0004_capacity.sql")).toBeVisible();
  await snap(page, "review");
  await page.getByRole("link", { name: "운영 배포 목록" }).click();
  await expect(page.getByRole("searchbox", { name: /앱 이름/ })).toHaveValue("ㄱㅁㅅㅊ minji");
  await page.getByRole("link", { name: /구매 신청.*배포 검토/ }).click();
  await review(page).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("1.2.0 → 1.3.0");
  await expect(dialog).toContainText("minji");
  await expect(dialog.getByRole("button", { name: "취소" })).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(commit(page)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(dialog.getByRole("button", { name: "취소" })).toBeFocused();
  await page.keyboard.press("Control+k");
  await expect(dialog).toHaveCount(1);
  await expect(page.locator(".shell-dialog-actions button").first()).toBeFocused();
  await snap(page, "confirm");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect(state.writes).toEqual([]);
  await review(page).click();
  await commit(page).click();
  await expect(page.getByText("운영 DB 준비 및 변경 적용 중")).toBeVisible();
  await snap(page, "progress");
  expect(state.plans.at(-1)).toEqual({ target: { appId: state.dev.appId, environment: "prod" },
    action: "promote", releaseId: state.dev.releaseId });
  expect(state.writes).toEqual([{ idempotencyKey: expect.any(String), action: "promote", environment: "prod",
    confirmed: true, releaseId: state.dev.releaseId, expectedState: expected() }]);
  finish();
  await expect(page.getByText("1.3.0 운영 배포 완료")).toBeVisible();
  await expect(page.getByRole("link", { name: "운영 앱", exact: true })).toHaveCount(0);
  await expect(review(page)).toHaveCount(0);
  await expect(page.getByRole("link", {name:"운영 권한 승인"})).toHaveAttribute("href", /installations.*environment=prod/);
  await expect(page.getByText(/검토가 필요한 권한이 1건/)).toBeVisible();
  await expect(page.getByText("자동 허용", { exact: true })).toHaveCount(1);
  await expect(page.getByText("검토 필요", { exact: true })).toHaveCount(1);
  await expect(page.getByText("미승인", { exact: true })).toHaveCount(1);
  await expect(page.getByRole("link", { name: "실행 상태 확인" })).toHaveAttribute("href", /runtime.*environment=prod/);
  await expect(page.getByText(/배포 관리자, 이 앱의 소유자는 따로 지정하지 않아도/)).toBeVisible();
  await snap(page, "done");
});

test("the review shows what changes for the apps and agents that use the shared API", async ({ page }) => {
  const { state } = await mock(page);
  const api = (method: string, path: string, summary: string | null = null) => ({ method, path, operation: path, summary });
  state.sharedApi = {
    removed: [api("GET", "/common/v1/codes", "품목 코드")], changed: [api("PATCH", "/shared/v1/orders/{id}")],
    added: [api("GET", "/shared/v2/orders", "월별 발주")], approvals: { apps: 2, readApps: 2, writeApps: 1, agent: false, agentWrite: false }, removalMayAffectCallers: true,
  };
  await page.goto(detail);
  const panel = page.locator(".release-impact");
  await expect(panel.locator("dt")).toHaveText(["데이터", "사용 중단", "추가 권한", "공유 API"]);
  await expect(panel.locator(".shared-api-changes li")).toHaveText([
    /GET \/common\/v1\/codes 품목 코드\s*삭제/, /PATCH \/shared\/v1\/orders\/\{id\}\s*변경/, /GET \/shared\/v2\/orders 월별 발주\s*추가/,
  ]);
  await expect(panel).toContainText("승인된 앱은 2개입니다(조회 2개, 변경 1개). 개인 업무 에이전트는 허용되지 않습니다");
  await expect(panel).toContainText("추가된 API에도 적용됩니다");
  await expect(panel).toContainText("삭제되는 API를 호출하던 앱과 에이전트는 배포 후 오류를 받습니다");
  await snap(page, "shared-api");
  await review(page).click();
  await expect(page.getByRole("dialog")).toContainText("추가 1개, 변경 1개, 삭제 1개이며 기존 승인은 유지됩니다");
  // An approval given meanwhile changes who is affected, so it is reviewed again.
  state.sharedApi = { ...state.sharedApi, approvals: { ...state.sharedApi.approvals, writeApps: 2 } };
  await commit(page).click();
  await expect(page.locator(".release-action").getByRole("alert")).toContainText("바뀌었습니다");
  expect(state.writes).toHaveLength(0);
  // Nobody is approved, so nothing can break.
  state.sharedApi = { ...state.sharedApi, approvals: { apps: 0, readApps: 0, writeApps: 0, agent: false, agentWrite: false }, removalMayAffectCallers: false };
  await page.getByRole("button", { name: "다시 점검" }).click();
  await expect(panel).toContainText("승인한 앱이나 개인 업무 에이전트가 없습니다");
  await expect(panel).not.toContainText("오류를 받습니다");
  state.sharedApi = { added: [], changed: [], removed: [], approvals: { apps: 3, readApps: 3, writeApps: 1, agent: true, agentWrite: true }, removalMayAffectCallers: false };
  await page.getByRole("button", { name: "새로고침" }).click();
  await expect(panel).toContainText("제공하는 API는 바뀌지 않습니다");
  await expect(panel).toContainText("승인된 앱은 3개입니다");
  await review(page).click();
  await expect(page.getByRole("dialog")).not.toContainText("공유 API");
});

test("read permissions do not imply that a removed change operation had callers", async ({ page }) => {
  const { state } = await mock(page);
  state.sharedApi = {
    added: [], changed: [],
    removed: [{ method: "PATCH", path: "/shared/v1/orders/{id}", operation: "changeOrder", summary: null }],
    approvals: { apps: 1, readApps: 1, writeApps: 0, agent: true, agentWrite: false },
    removalMayAffectCallers: false,
  };
  await page.goto(detail);
  const panel = page.locator(".shared-api-changes");
  await expect(panel).toContainText("PATCH /shared/v1/orders/{id}");
  await expect(panel).not.toContainText("오류를 받습니다");
  await expect(panel).toContainText("조회 1개, 변경 0개");
  await expect(panel).toContainText("개인 업무 에이전트는 조회만");
  await expect(review(page)).toBeEnabled();
});

test("a non-text summary cannot hide the release or its removed API", async ({ page }) => {
  const { state } = await mock(page);
  // Simulate a published app whose OpenAPI file used localized summary objects.
  state.sharedApi = {
    added: [], changed: [],
    removed: [{ method: "GET", path: "/common/v1/codes", operation: "listCodes", summary: { ko: "품목 코드" } }],
    approvals: { apps: 0, readApps: 0, writeApps: 0, agent: false, agentWrite: false },
    removalMayAffectCallers: false,
  } as unknown as SharedApi;
  await page.goto(detail);
  await expect(page.locator(".shared-api-changes li")).toHaveText(/GET \/common\/v1\/codes\s*삭제/);
  await expect(review(page)).toBeEnabled();
});

test("records real checks for a first release without auto-deploying or granting access", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1000 });
  const { state } = await mock(page, { first: true });
  state.dev.acceptance = null;
  await page.goto(detail);
  await expect(page.getByText(/, 첫 배포$/)).toBeVisible();
  await expect(page.getByRole("link", { name: "테스트 앱" })).toHaveAttribute("href", "https://dev-portal.example.test/a/" + id(1));
  await page.getByRole("button", { name: "검증 기록하기" }).click();
  const dialog = page.getByRole("dialog");
  const save = dialog.getByRole("button", {name: "검증 기록 저장"});
  await expect(save).toBeDisabled();
  await dialog.getByLabel("검증 요약").fill("구매 신청 저장과 회수를 확인했습니다.");
  await dialog.getByLabel("검사 항목").fill("신청서 저장");
  await dialog.getByLabel("테스트한 사용자 역할").fill("직원");
  await dialog.getByRole("combobox", { name: "결과" }).selectOption("not_run");
  await dialog.getByLabel("실행하지 못한 이유").fill("준비 중");
  await expect(save).toBeDisabled();
  await dialog.getByRole("combobox", { name: "결과" }).selectOption("passed");
  await dialog.getByLabel("검사 방법과 실제 결과").fill("신청서를 작성하고 임시 저장 목록에서 다시 열었습니다.");
  await dialog.getByRole("button", { name: "검사 추가" }).click();
  const next = dialog.getByRole("group", {name: "검사 2"});
  await next.getByLabel("검사 항목").fill("타 부서 승인");
  await next.getByLabel("테스트한 사용자 역할").fill("부서장");
  await next.getByRole("combobox", { name: "결과" }).selectOption("not_run");
  await next.getByLabel("실행하지 못한 이유").fill("결재자 테스트 계정 준비 중");
  await expect(save).toBeEnabled();
  await snap(page, "record");
  await save.click();
  const accept = page.getByRole("checkbox", { name: "미확인 1건이 있어도 배포" });
  await expect(accept).not.toBeChecked();
  await expect(review(page)).toBeDisabled();
  await accept.check();
  await expect(review(page)).toBeEnabled();
  expect(state.accepted).toEqual([{ releaseId: state.dev.releaseId, note: "구매 신청 저장과 회수를 확인했습니다.",
    checks: [{ scope: "신청서 저장", actor: "직원", result: "passed", evidence: "신청서를 작성하고 임시 저장 목록에서 다시 열었습니다." },
      { scope: "타 부서 승인", actor: "부서장", result: "not_run", evidence: "결재자 테스트 계정 준비 중" }] }]);
  expect(state.writes).toHaveLength(0);
  await expect(page.locator(".release-impact")).toContainText("빈 상태로 시작, 테스트 자료는 옮기지 않음");
  await expect(page.getByText("미확인 1건", { exact: true })).toBeVisible();
  await review(page).click();
  await expect(page.getByRole("dialog")).toContainText("확인하지 않은 항목이 1건 있습니다");
  await expect(page.getByRole("dialog")).toContainText("아직 없음");
  await commit(page).click();
  await expect(page.getByText("운영 DB 준비 및 변경 적용 중")).toBeVisible();
  expect(state.writes[0].expectedState).toEqual({ target: { appId: state.dev.appId, environment: "prod" }, installation: null, database: null, review: {digest: state.digest, promotionRequestId: null} });
});

async function assigned(page: Page, first = true, migration: "pending" | "none" | "unknown" | "invalid" = "pending") {
  const fixture = await mock(page, { admin: false, first, reviewer: true });
  fixture.state.migration = migration;
  const { dev } = fixture.state;
  dev.promotionRequest = { id: id(850), releaseId: dev.releaseId, actor: "writer", actorName: "작성자",
    submittedAt: new Date().toISOString(), summary: "소모품 지급 요청 추가" };
  const reads: string[] = [];
  page.on("request", request => {
    const path = new URL(request.url()).pathname;
    if (path.includes("/development-context") || path.endsWith("/access") || path.endsWith("/permissions")) reads.push(path);
  });
  await page.goto("/environments/prod");
  const link = page.locator(".assigned-reviews a");
  await expect(link).toHaveAttribute("href", detail + "?release=" + dev.releaseId);
  await link.click();
  if (migration === "invalid") return fixture;
  await expect(review(page)).toBeEnabled();
  await expect(page.getByText(dev.promotionRequest.summary)).toBeVisible();
  await expect(page.getByText("검사 2건 통과, 1건 미확인")).toBeVisible();
  if (migration === "pending" && !first) await expect(page.getByText("적용할 DB 변경 파일 1개")).toBeVisible();
  await expect(page.getByText(/작성자|구매 요청과 승인 권한/)).toHaveCount(0);
  expect(reads).toEqual([]);
  return fixture;
}

for (const migration of ["pending", "none", "unknown"] as const) {
  test("assigned production update distinguishes migration evidence · " + migration, async ({ page }) => {
    await page.setViewportSize({ width: migration === "none" ? 1280 : 1440, height: 900 });
    const { state } = await assigned(page, false, migration);
    const notice = migration === "pending" ? "운영 데이터 유지, DB 변경 1건" :
      migration === "none" ? "운영 데이터 그대로" : "DB 변경을 확인하지 못함";
    const impact = page.locator(".release-detail").getByText(notice);
    await expect(impact).toBeVisible();
    await expect.poll(async () => (await impact.boundingBox())?.width ?? 0).toBeGreaterThan(160);
    await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(1);
    await review(page).click();
    await expect(page.getByRole("dialog").getByText(notice)).toBeVisible();
    expect(state.writes).toEqual([]);
  });
}

test("lost access to an existing production installation never suggests a first deployment", async ({ page }) => {
  const { state } = await assigned(page, false);
  await expect(page.getByText("1.2.0 → 1.3.0")).toBeVisible();
  state.fail = "forbidden";
  // Installation polling may finish before the previously authorized inbox refresh.
  await page.route("**/api/v1/runtime/installations", route => route.fulfill({ json: [] }));
  await page.waitForResponse(r => r.url().endsWith("/runtime/installations"));
  await expect(page.getByText(/이 신청을 검토할 권한이 없습니다/)).toBeVisible();
  await expect(page.getByText(/첫 배포|소모품 지급 요청 추가/)).toHaveCount(0);
  await expect(review(page)).toHaveCount(0);
  expect(state.writes).toEqual([]);
});

test("assigned confirmation explains an automatic close and restores keyboard focus", async ({ page }) => {
  const { state } = await assigned(page, false);
  const message = page.getByText(/검토 정보가 변경되어 확인창을 닫았습니다/);
  await review(page).focus();
  await page.keyboard.press("Enter");
  await expect(commit(page)).toBeVisible();
  state.platformState = "excluded";
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(message).toBeVisible();
  await expect(review(page)).toBeFocused();
  await expect(review(page)).toHaveAccessibleDescription(/검토 정보가 변경되어/);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog").getByRole("list", { name: "현재 운영 권한" })).toContainText("미승인");
  await page.keyboard.press("Escape");
  await expect(message).toHaveCount(0);
  await expect(review(page)).toBeFocused();
  expect(state.writes).toHaveLength(0);
});

test("assigned reviewer sees only requested production permission states and must reconfirm changes", async ({ page }) => {
  const { state } = await assigned(page, false);
  const statuses = page.getByRole("list", { name: "현재 운영 권한" });
  await expect(statuses).toContainText("승인됨");
  await review(page).click();
  await expect(page.getByRole("dialog").getByRole("list", { name: "현재 운영 권한" })).toContainText("승인됨");
  state.platformState = "excluded";
  await commit(page).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(statuses).toContainText("미승인");
  await expect(statuses).not.toContainText("승인됨");
  expect(state.writes).toHaveLength(0);
  await expect(review(page)).toBeDisabled();
  await page.getByRole("button", { name: "새로고침", exact: true }).click();
  await review(page).click();
  await expect(page.getByRole("dialog").getByRole("list", { name: "현재 운영 권한" })).toContainText("미승인");
  await page.keyboard.press("Escape");
  state.platformState = "pending";
  await page.reload();
  await expect(statuses).toContainText("검토 필요");
  await expect(page.getByRole("link", { name: "운영 권한 승인" })).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("assigned reviewer does not pair an old permission snapshot with a new production release", async ({ page }) => {
  const { state } = await assigned(page, false);
  state.wrongPermissionRelease = true;
  await page.reload();
  await expect(page.getByText(/검토한 앱 또는 운영 상태가 바뀌었습니다/)).toBeVisible();
  await expect(page.getByRole("list", { name: "현재 운영 권한" })).toHaveCount(0);
  await expect(review(page)).toBeDisabled();
  expect(state.writes).toHaveLength(0);
});

test("assigned decision rechecks preflight on submit and keyboard focus reaches refresh", async ({ page }) => {
  const { state } = await assigned(page, false);
  await review(page).click();
  await expect(commit(page)).toBeVisible();
  state.digest = "b".repeat(64);
  await commit(page).click();
  const warning = page.getByRole("alert").filter({ hasText: "검토한 앱 또는 운영 상태가 바뀌었습니다" });
  await expect(warning).toBeVisible();
  await expect(review(page)).toBeDisabled();
  const reload = page.getByRole("button", { name: "새로고침", exact: true });
  await expect(reload).toBeFocused();
  await expect(reload).toHaveAccessibleDescription(/검토한 앱 또는 운영 상태가 바뀌었습니다/);
  await page.keyboard.press("Enter");
  await expect(review(page)).toBeEnabled();
  await expect(warning).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("assigned review withdrawn during confirmation focuses the explanation and clears the request", async ({ page }) => {
  const { state } = await assigned(page, false);
  await review(page).focus();
  await page.keyboard.press("Enter");
  await expect(commit(page)).toBeVisible();
  state.dev.promotionRequest = null;
  await commit(page).click();
  const ended = page.getByRole("status").filter({ hasText: "대기 신청이 없거나" });
  await expect(ended).toBeFocused();
  await expect(review(page)).toHaveCount(0);
  await expect(page.getByText("소모품 지급 요청 추가")).toHaveCount(0);
  await page.keyboard.press("Enter");
  expect(state.writes).toHaveLength(0);
});

test("assigned review waits for installation recovery before focusing a withdrawn request", async ({ page }) => {
  const { state } = await assigned(page, false);
  await review(page).click();
  await expect(commit(page)).toBeVisible();
  await page.route("**/api/v1/runtime/installations", route => route.fulfill({
    status: 503, json: { error: { code: "unavailable" } },
  }), { times: 1 });
  state.dev.promotionRequest = null;
  await commit(page).click();
  await expect(page.getByText(/담당 앱의 운영 배포 신청을 불러오지 못했습니다/)).toBeVisible();
  await expect(page.getByRole("status").filter({ hasText: "대기 신청이 없거나" })).toBeFocused();
  expect(state.writes).toHaveLength(0);
});

test("assigned review notices another approval without repeating the deployment", async ({ page }) => {
  const { state } = await assigned(page, false);
  await review(page).click();
  await expect(commit(page)).toBeVisible();
  Object.assign(state.prod!, { releaseId: state.dev.releaseId, imageId: state.dev.imageId, version: state.dev.version });
  state.dev.promotionRequest = null;
  await commit(page).click();
  await expect(page.getByRole("status").filter({ hasText: "현재 운영 환경에서 실행 중입니다" })).toBeFocused();
  await expect(review(page)).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("assigned review denied during preflight offers refresh without resubmitting", async ({ page }) => {
  const { state } = await assigned(page, false);
  await review(page).click();
  await expect(commit(page)).toBeVisible();
  state.fail = "forbidden";
  await commit(page).click();
  const reload = page.getByRole("button", { name: "새로고침", exact: true });
  await expect(reload).toBeFocused();
  await expect(reload).toHaveAccessibleDescription(/검토할 권한이 없습니다/);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toContainText("검토할 권한이 없습니다");
  await expect(page.getByText("소모품 지급 요청 추가")).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("assigned review keeps the user's focus on a different link after withdrawal", async ({ page }) => {
  const { state } = await assigned(page, false);
  const back = page.getByRole("link", { name: "운영 환경으로 돌아가기" });
  await back.focus();
  state.dev.promotionRequest = null;
  await expect(page.getByText(/대기 신청이 없거나/)).toBeVisible();
  await expect(back).toBeFocused();
  expect(state.writes).toHaveLength(0);
});

test("assigned review waits for renewed permission before showing the summary again", async ({ page }) => {
  const { state } = await assigned(page, false);
  await review(page).click();
  state.fail = "forbidden";
  await commit(page).click();
  const denied = page.getByRole("alert").filter({ hasText: "검토할 권한이 없습니다" });
  await expect(denied).toBeVisible();
  const reload = page.getByRole("button", { name: "새로고침", exact: true });
  let release!: () => void;
  const delay = new Promise<void>(resolve => { release = resolve; });
  await page.route("**/runtime/preflight", async route => {
    await delay;
    await route.fallback();
  }, { times: 1 });
  try {
    const call = page.waitForRequest("**/runtime/preflight");
    await reload.focus();
    await page.keyboard.press("Enter");
    await call;
    await expect(page.getByText("소모품 지급 요청 추가")).toHaveCount(0, { timeout: 1100 });
    await expect(review(page)).toHaveCount(0);
    state.fail = "";
  } finally { release(); }
  await expect(review(page)).toBeEnabled();
  await expect(page.getByText("소모품 지급 요청 추가")).toBeVisible();
  await expect(reload).toBeFocused();
  expect(state.writes).toHaveLength(0);
});

test("assigned reviewer cannot approve an unknown production permission state", async ({ page }) => {
  const { state } = await assigned(page, false);
  state.platformState = "unknown";
  await page.reload();
  await expect(page.getByText(/담당 앱의 운영 배포 신청을 불러오지 못했습니다/)).toBeVisible();
  await expect(review(page)).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("an assigned reviewer must confirm the exact pending request even for the same release", async ({ page }) => {
  const { state } = await assigned(page);
  await expect(page.getByRole("list", { name: "현재 운영 권한" })).toContainText("새 요청");
  const separate = "추가 권한은 배포한 뒤 관리자가 승인해야 쓸 수 있습니다.";
  await expect(page.getByText(separate)).toBeVisible();
  await review(page).click();
  await expect(page.getByRole("dialog").getByText(separate)).toBeVisible();
  state.dev.promotionRequest = { ...state.dev.promotionRequest!, id: id(851) };
  const refreshed = page.waitForResponse(r => r.url().endsWith("/runtime/preflight"));
  await commit(page).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect((await (await refreshed).json()).expectedState.review.promotionRequestId).toBe(id(851));
  expect(state.writes).toEqual([]);
  await review(page).click();
  await expect(commit(page)).toBeVisible();
  await page.keyboard.press("Escape");
  state.dev.promotionRequest = null;
  await page.reload();
  await expect(page.getByText(/대기 신청이 없거나/)).toBeVisible();
  await expect(review(page)).toHaveCount(0);
  expect(state.writes).toEqual([]);
});

test("malformed migration evidence cannot enable production approval", async ({ page }) => {
  const { state } = await assigned(page, false, "invalid");
  await expect(page.getByRole("alert")).toContainText("배포 계획과 선택한 앱이 일치하지 않습니다");
  await expect(review(page)).toBeDisabled();
  expect(state.writes).toHaveLength(0);
});

for (const lost of [true, false]) {
  test("reject after queue removal · " + (lost ? "response lost" : "late acknowledgement"), async ({ page }) => {
    const { state } = await assigned(page);
    let resume!: () => void;
    state.loseReply = lost;
    state.holdReply = new Promise<void>(resolve => { resume = resolve; });
    try {
      await page.getByRole("button", { name: "수정 요청", exact: true }).click();
      await page.getByLabel("신청자에게 전달할 수정 사항").fill("검증 항목 보완");
      await page.getByRole("button", { name: "사유와 함께 반려" }).click();
      await page.getByRole("dialog").getByRole("button", { name: "사유와 함께 반려" }).click();
      await expect.poll(() => state.resolutions.length).toBe(1);
      await expect(page.getByText("반려 결과를 기다리고 있습니다.")).toBeVisible({ timeout: 10000 });
      await expect(page.getByText(/대기 신청이 없거나/)).toHaveCount(0);
    } finally { resume(); }
    const acknowledged = page.getByText(/운영 배포 신청을 반려했습니다/);
    if (lost) {
      await expect(page.getByText(/반려 결과를 확인하지 못했습니다/)).toBeVisible();
      await expect(acknowledged).toHaveCount(0);
    } else await expect(page.getByRole("status").filter({ hasText: "운영 배포 신청을 반려했습니다" })).toBeFocused();
    await expect(page.getByText(/대기 신청이 없거나/)).toHaveCount(0);
    await expect(page.getByRole("button", { name: "수정 요청" })).toHaveCount(0);
    expect(state.resolutions).toHaveLength(1);
    expect(state.writes).toHaveLength(0);
  });
}

test("assigned reviewers can reject with a reason and cannot see resolved requests", async ({ page }) => {
  const { state } = await assigned(page);
  await page.getByRole("button", { name: "수정 요청", exact: true }).click();
  await page.getByLabel("신청자에게 전달할 수정 사항").fill("미실행 항목 확인");
  await page.getByRole("button", { name: "사유와 함께 반려" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "사유와 함께 반려" }).click();
  await expect(page.getByRole("status").filter({ hasText: "운영 배포 신청을 반려했습니다" })).toBeFocused();
  await expect(page.getByText(/대기 신청이 없거나|미실행 항목 확인/)).toHaveCount(0);
  await page.reload();
  await expect(page.getByText(/운영 배포 담당자의 검토용/)).toBeVisible();
  await expect(page.getByText(/운영 배포 신청을 반려했습니다|미실행 항목 확인/)).toHaveCount(0);
  expect(state.resolutions).toEqual([{ decision: "rejected", reason: "미실행 항목 확인" }]);
  expect(state.writes).toEqual([]);
});

for (const result of ["succeeded", "failed"] as const) {
  test("assigned first deployment follows a lost response after leaving the queue · " + result, async ({ page }) => {
    const { state, finish, expected } = await assigned(page);
    const pin = expected();
    state.loseReply = true;
    await review(page).click();
    await commit(page).click();
    await expect.poll(() => state.writes.length).toBe(1);
    expect(state.writes[0]).toMatchObject({ expectedState: pin, releaseId: state.dev.releaseId, confirmed: true });
    state.dev.promotionRequest = null;
    await page.reload();
    await expect(page.getByRole("status").filter({ hasText: "운영 릴리스와 상태 확인 중" })).toBeVisible();
    if (result === "failed") {
      Object.assign(state.job!, { status: "failed", step: "failed" });
      await expect(page.getByText(/배포 작업을 마치지 못했습니다/)).toBeVisible();
      await expect(page.getByText(/운영 배포 완료/)).toHaveCount(0);
    } else {
      finish();
      await expect(page.getByText("1.3.0 운영 배포 완료")).toBeVisible();
      await expect(page.getByText(/운영 배포 후에는 관리자에게 사용 대상과 미승인 권한/)).toBeVisible();
    }
    await expect(review(page)).toHaveCount(0);
    expect(state.writes).toHaveLength(1);
  });
}

for (const read of ["empty", "busy"]) {
  test("assigned deployment waits for a delayed response after a queue refresh · " + read, async ({ page }) => {
    const { state, finish } = await assigned(page);
    let resume!: () => void;
    state.holdReply = new Promise<void>(resolve => { resume = resolve; });
    try {
      await review(page).click();
      await commit(page).click();
      await expect.poll(() => state.writes.length).toBe(1);
      state.dev.promotionRequest = null;
      if (read === "busy") {
        await page.route("**/api/v1/runtime/production-reviews", route => route.fulfill({
          status: 503, json: { error: { code: "unavailable" } },
        }), { times: 1 });
      }
      await page.waitForResponse(r => r.url().endsWith("/runtime/production-reviews"));
      await expect(page.getByText(/대기 신청이 없거나/)).toHaveCount(0);
      if (read === "busy") {
        await expect(page.getByText(/담당 앱의 운영 배포 신청을 불러오지 못했습니다/)).toBeVisible();
        await expect(page.getByRole("button", { name: "배포 대상 확인 중" })).toBeDisabled();
        await expect(page.getByRole("button", { name: "수정 요청", exact: true })).toBeDisabled();
      } else {
        await expect(page.getByText("운영 릴리스와 상태 확인 중")).toBeVisible();
      }
    } finally { resume(); }
    await expect(page.getByText("운영 릴리스와 상태 확인 중")).toBeVisible();
    finish();
    if (read === "busy") {
      state.prod!.health.status = "degraded";
      await expect(page.getByText(/정상 실행은 아직 확인되지 않았습니다/)).toBeVisible();
      await expect(page.getByText(/운영 배포 완료/)).toHaveCount(0);
      state.prod!.health.status = "healthy";
    }
    await expect(page.getByText("1.3.0 운영 배포 완료")).toBeVisible();
    expect(state.writes).toHaveLength(1);
  });
}

for (const cause of ["unavailable", "offline", "forbidden"]) test("assigned review draft and authority after " + cause, async ({ page }) => {
  const { state } = await assigned(page);
  await page.getByRole("button", { name: "수정 요청", exact: true }).click();
  const reason = page.getByLabel("신청자에게 전달할 수정 사항");
  await reason.fill("권한 확인 후 재신청");
  await page.route("**/api/v1/runtime/production-reviews", route => cause === "offline" ? route.abort() : route.fulfill({
    status: cause === "forbidden" ? 403 : 503, json: { error: { code: cause } },
  }), { times: 1 });
  await expect(page.getByText(/담당 앱의 운영 배포 신청을 불러오지 못했습니다/)).toBeVisible();
  if (cause === "forbidden") {
    await expect(reason).toHaveCount(0);
    await expect(page.getByText("소모품 지급 요청 추가")).toHaveCount(0);
    expect(state.resolutions).toEqual([]);
    return;
  }
  await expect(page.getByRole("button", { name: "사유와 함께 반려" })).toBeDisabled();
  await expect(reason).toHaveValue("권한 확인 후 재신청");
  await expect(page.getByRole("button", { name: "사유와 함께 반려" })).toBeEnabled();
  await expect(reason).toHaveValue("권한 확인 후 재신청");
  expect(state.resolutions).toEqual([]);
});

test("the developer can record tests from managed apps and never sees an admin deploy action", async ({ page }) => {
  const { state } = await mock(page, {admin: false, first: true});
  state.dev.canPromote = false;
  state.dev.acceptance = null;
  await page.goto("/environments/dev");
  await page.getByRole("button", { name: "검증 기록하기" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText(state.dev.releaseId);
  await dialog.getByLabel("검증 요약").fill("구매 신청 저장을 확인했습니다.");
  await dialog.getByLabel("검사 항목").fill("신청서 저장");
  await dialog.getByLabel("테스트한 사용자 역할").fill("직원");
  await dialog.getByRole("combobox", { name: "결과" }).selectOption("passed");
  await dialog.getByLabel("검사 방법과 실제 결과").fill("저장 후 다시 열림");
  await dialog.getByRole("button", { name: "검증 기록 저장" }).click();
  await expect(page.getByRole("button", { name: "링크 복사" })).toBeVisible();
  expect(state.accepted).toHaveLength(1);
  await expect(page.getByRole("link", {name:/운영 배포|배포 검토/})).toHaveCount(0);
  await page.goto(detail);
  await expect(page.getByText(/대기 신청이 없거나 검토 권한이 없습니다/)).toBeVisible();
  await expect(review(page)).toHaveCount(0);
  expect(state.plans).toHaveLength(0);
  expect(state.writes).toHaveLength(0);
});

test("a changed release cannot take the tests recorded for a previous one", async ({ page }) => {
  const { state } = await mock(page);
  state.dev.acceptance = null;
  await page.goto(detail);
  await page.getByRole("button", { name: "검증 기록하기" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("검증 요약").fill("실제 확인 결과");
  await dialog.getByLabel("검사 항목").fill("파일");
  await dialog.getByLabel("테스트한 사용자 역할").fill("직원");
  await dialog.getByRole("combobox", { name: "결과" }).selectOption("passed");
  await dialog.getByLabel("검사 방법과 실제 결과").fill("업로드 후 열림");
  state.dev.releaseId = id(678);
  await dialog.getByRole("button", { name: "검증 기록 저장" }).click();
  await expect(dialog.getByRole("alert")).toContainText("바뀌었습니다");
  expect(state.accepted).toHaveLength(0);
});

for (const change of ["dev", "prod", "schema", "evidence", "permissions", "audience", "group", "role", "disabled"] as const) {
  test("changing " + change + " during confirmation requires another review", async ({page}) => {
    const { state } = await mock(page);
    await page.goto(detail);
    await review(page).click();
    await expect(commit(page)).toBeVisible();
    if (change === "dev") state.dev.releaseId = id(79);
    if (change === "prod") state.prod!.generation++;
    if (change === "schema") state.schema++;
    if (change === "evidence") state.dev.acceptance!.note = "재검증";
    if (change === "permissions") state.revision++;
    if (change === "audience") state.audience = "all";
    if (change === "group") state.groupId = "another";
    if (change === "role") state.fail = "forbidden";
    if (change === "disabled") state.prod!.appDisabled = state.dev.appDisabled = true;
    await commit(page).click();
    await expect(page.locator(".release-action").getByRole("alert")).toBeVisible();
    expect(state.writes).toHaveLength(0);
  });
}

test("ignores official, removed and unmanaged apps, and filters a hundred duplicate keys by owner", async ({ page }) => {
  const { state } = await mock(page);
  state.extra = [
    { ...row(2), distribution: "optional_official" }, { ...row(3), distribution: "default_official" },
    { ...row(4), runtimeStatus: "removed" }, { ...row(5), canManage: false },
    ...Array.from({ length: 99 }, (_, i) => ({ ...row(i + 6), ownerSubject: "dept" + i, acceptance: null })),
  ];
  await page.goto(list);
  await expect(page.locator("tbody tr")).toHaveCount(100);
  await page.getByRole("button", {name:/검증 필요/}).click();
  await expect(page.locator("tbody tr")).toHaveCount(99);
  await page.getByRole("searchbox", { name: /앱 이름/ }).fill("dept98");
  await expect(page.locator("tbody tr")).toHaveCount(1);
  await expect(page.locator("tbody tr a")).toHaveAttribute("href", new RegExp(id(104)));
  await page.getByRole("button", { name: /검토 가능/ }).click();
  await page.getByRole("button", { name: "검색과 필터 초기화" }).click();
  await expect(page.locator("tbody tr")).toHaveCount(100);
});


test("blocked preflight, stale test records and preview use are explained without enabling deployment", async ({ page }) => {
  const { state } = await mock(page);
  state.preview = "busy";
  await page.goto(detail);
  await expect(page.getByRole("alert")).toContainText("로컬 개발 세션");
  state.preview = "available";
  state.fail = "release_not_accepted";
  await page.getByRole("button", {name:"다시 점검"}).click();
  await expect(page.getByRole("alert")).toContainText("다시 검증");
  await expect(page.getByRole("button", {name:"재검증 기록"})).toBeVisible();
  state.fail = "";
  state.corrupt = true;
  await page.getByRole("button", {name:"다시 점검"}).click();
  await expect(page.getByRole("alert")).toContainText("일치하지 않습니다");
  await expect(review(page)).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("a lost response is resolved with reads only and the same job survives reload", async ({ page }) => {
  const { state, finish } = await mock(page, { first: true });
  state.loseReply = true;
  state.missingJob = true;
  await page.goto(detail);
  await review(page).click();
  await commit(page).click();
  await expect(page.getByRole("alert")).toContainText("중복 배포");
  await expect(review(page)).toHaveCount(0);
  state.missingJob = false;
  await page.getByRole("button", { name: "접수 상태 다시 확인" }).click();
  await expect(page.getByText("운영 DB 준비 및 변경 적용 중")).toBeVisible();
  await page.reload();
  await expect(page.getByText("운영 DB 준비 및 변경 적용 중")).toBeVisible();
  finish();
  await expect(page.getByText("1.3.0 운영 배포 완료")).toBeVisible();
  expect(state.writes).toHaveLength(1);
});

test("a failed migration and recovery require a fresh review, never run an automatic retry", async ({ page }) => {
  const { state } = await mock(page);
  await page.goto(detail);
  await review(page).click();
  await commit(page).click();
  await expect(page.getByText("운영 DB 준비 및 변경 적용 중")).toBeVisible();
  Object.assign(state.job!, { status: "failed", errorCode: "migration_failed",
    migrationFailure: { version: 4, fileName: "0004_capacity.sql", sqlState: "23514", rolledBack: true } });
  Object.assign(state.prod!, { desiredState:"stopped", runtimeStatus:"recovery_required", lastOperation: state.job! });
  await expect(page.getByText("최근 운영 배포 실패")).toBeVisible();
  await expect(page.getByText(/DB 변경을 적용하지 못했습니다/)).toBeVisible();
  await expect(page.getByText("23514")).toBeVisible();
  await expect(page.getByText(/기존 데이터가 새 검사 조건/)).toBeVisible();
  await snap(page, "recovery");
  await page.getByRole("button", { name: "배포하고 다시 실행" }).click();
  await expect(page.getByRole("dialog")).toContainText("다시 실행");
  await page.keyboard.press("Escape");
  expect(state.writes).toHaveLength(1);
});

test("a job success alone is not a verified release, and a changed job identity cannot be trusted", async ({ page }) => {
  const { state } = await mock(page);
  await page.goto(detail);
  await review(page).click();
  await commit(page).click();
  await expect(page.getByText("운영 DB 준비 및 변경 적용 중")).toBeVisible();
  Object.assign(state.job!, { status: "succeeded", releaseId: id(919) });
  await expect(page.getByRole("alert")).toContainText("중복 배포");
  Object.assign(state.job!, { releaseId: state.dev.releaseId });
  await page.getByRole("button", { name: "접수 상태 다시 확인" }).click();
  await expect(page.getByText("운영 릴리스와 상태 확인 중")).toBeVisible();
  await expect(page.getByText(/운영 배포 완료/)).toHaveCount(0);
  await expect(review(page)).toHaveCount(0);
  expect(state.writes).toHaveLength(1);
});

test("English review respects locale and desktop widths", async ({ page }) => {
  const { state } = await mock(page, { english: true });
  state.dev.name = "Procurement";
  state.dev.version = state.prod!.version;
  state.dev.acceptance!.checks = [];
  state.dev.acceptance!.structured = false;
  await page.goto(detail);
  await expect(page.getByText("No individual checks were recorded.")).toHaveCount(1);
  await page.getByRole("checkbox", { name: "Deploy without individual checks" }).check();
  await expect(page.getByText(/version is the same as or lower/)).toBeVisible();
  for (const width of [1024, 1280, 1440, 1920]) {
    await page.setViewportSize({ width, height: 810 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth &&
      Array.from(document.querySelectorAll(".release-detail, .release-panel"))
        .every(node => node.scrollWidth <= node.clientWidth + 1))).toBe(true);
  }
  await page.getByRole("button", {name:"Deploy", exact: true}).click();
  await expect(page.getByRole("dialog")).toContainText("Deploy to production");
  await page.keyboard.press("Escape");
  expect(state.writes).toHaveLength(0);
});


test("developers can hand off a pinned review link with or without clipboard permissions", async ({ page }) => {
  const { state } = await mock(page, { admin: false, first: true });
  state.dev.canPromote = false;
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: {
      writeText: async (url: string) => { document.documentElement.dataset.copied = url; },
    } });
  });
  await page.goto("/environments/dev");
  const share = page.getByRole("button", { name: "링크 복사" });
  await share.click();
  const expected = new URL(detail + "?release=" + state.dev.releaseId, page.url()).href;
  await expect(page.locator("html")).toHaveAttribute("data-copied", expected);
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { value: undefined }) && undefined);
  await page.getByRole("button", { name: "링크 복사됨" }).click();
  await expect(page.getByRole("textbox", { name: "링크 복사" })).toHaveValue(expected);
  await page.goto(expected);
  await expect(page.getByText(/대기 신청이 없거나 검토 권한이 없습니다/)).toBeVisible();
  await expect(review(page)).toHaveCount(0);
  expect(state.plans).toHaveLength(0);
  expect(state.writes).toHaveLength(0);
});

test("an old handoff link never silently switches the reviewed release", async ({ page }) => {
  const { state } = await mock(page);
  await page.goto(detail + "?release=" + id(5555));
  await expect(page.getByRole("alert")).toContainText("현재 개발 버전이 다릅니다");
  await expect(page.getByRole("alert")).toContainText(state.dev.releaseId);
  await expect(review(page)).toHaveCount(0);
  expect(state.plans).toHaveLength(0);
  await snap(page, "outdated");
  await page.getByRole("link", { name: "새 버전 검토" }).click();
  await expect(review(page)).toBeEnabled();
  expect(new URL(page.url()).searchParams.get("release")).toBe(state.dev.releaseId);
  expect(state.writes).toHaveLength(0);
});

test("a new development deployment closes an open confirmation and requires a new review", async ({ page }) => {
  const { state } = await mock(page);
  await page.goto(detail + "?release=" + state.dev.releaseId);
  await review(page).click();
  await expect(commit(page)).toBeVisible();
  state.dev.releaseId = id(3333);
  await expect(page.getByRole("alert")).toContainText("현재 개발 버전이 다릅니다", { timeout: 8500 });
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("production audience links select production for both individual and group grants", async ({ page }) => {
  const { state } = await mock(page);
  await page.goto(detail);
  await page.getByRole("link", { name: "사용자 설정" }).click();
  const scopes = page.locator('.app-access-grant-form select[name="environment"]');
  await expect(scopes).toHaveCount(2);
  await expect(scopes.first()).toHaveValue("prod");
  await expect(scopes.last()).toHaveValue("prod");
  await page.locator(".app-detail-title").getByRole("link", { name: "운영 배포" }).click();
  await expect(review(page)).toBeEnabled();
  expect(new URL(page.url()).searchParams.get("release")).toBe(state.dev.releaseId);
  expect(state.writes).toHaveLength(0);
});

test("an all-user deployment shows the audience in both review and confirmation", async ({ page }) => {
  const { state } = await mock(page);
  state.audience = "all";
  await page.goto(detail);
  await expect(page.locator(".release-audience")).toContainText("모든 사용자");
  await expect(page.getByRole("combobox", { name: "그룹 추가" })).toHaveCount(0);
  await review(page).click();
  await expect(page.getByRole("dialog")).toContainText("모든 사용자");
  await page.keyboard.press("Escape");
  expect(state.writes).toHaveLength(0);
});

const teams = [{ id: "staff", name: "구매팀", active: true }, { id: "sales", name: "영업팀", active: true }, { id: "old", name: "폐지팀", active: false }];
async function pick(page: Page, name: string) {
  await page.getByRole("combobox", { name: "그룹 추가" }).click();
  await expect(page.getByRole("option", { name: "폐지팀" })).toHaveCount(0);
  await page.getByRole("option", { name }).click();
  await page.keyboard.press("Escape");
}

test("groups chosen with a deployment get use only after confirmation and before it starts", async ({ page }) => {
  const { state, expected } = await mock(page, { first: true });
  state.groups = teams;
  await page.goto(detail);
  await expect(page.getByRole("button", { name: "배포", exact: true })).toBeEnabled();
  await pick(page, "영업팀");
  const deploy = page.getByRole("button", { name: "영업팀에 배포" });
  await deploy.click();
  await expect(page.getByRole("dialog")).toContainText("영업팀");
  expect(state.grants).toEqual([]);
  await page.keyboard.press("Escape");
  expect(state.grants).toEqual([]);
  // Taking the group back leaves nobody.
  await page.getByRole("button", { name: "영업팀 빼기" }).click();
  await expect(page.getByRole("button", { name: "배포", exact: true })).toBeEnabled();
  await pick(page, "영업팀");
  await deploy.click();
  const old = state.digest;
  await commit(page).click();
  await expect.poll(() => state.writes.length).toBe(1);
  expect(state.grants).toEqual([{ appId: state.dev.appId, groupId: "sales", environment: "prod", permission: "use", enabled: true }]);
  // The deployment pins the state that already contains the new group.
  expect(state.digest).not.toBe(old);
  expect(state.writes[0]).toMatchObject({ expectedState: expected() });
});

test("an existing group stays and is removed only in the access settings", async ({ page }) => {
  const { state } = await mock(page);
  state.groups = teams;
  await page.goto(detail);
  await expect(page.getByRole("button", { name: "구매팀에 배포" })).toBeEnabled();
  await expect(page.getByRole("button", { name: "구매팀 빼기" })).toHaveCount(0);
  await pick(page, "영업팀");
  await review(page).click();
  await expect(page.getByRole("dialog")).toContainText("구매팀, 영업팀");
  await commit(page).click();
  await expect.poll(() => state.writes.length).toBe(1);
  expect(state.grants).toHaveLength(1);
});

for (const change of ["refused", "another group", "permissions", "prod"] as const) {
  test("adding a group never deploys over a change · " + change, async ({ page }) => {
    const { state } = await mock(page);
    state.groups = teams;
    state.refuseGrant = change === "refused";
    state.afterGrant = () => {
      if (change === "another group") state.granted.push("old");
      if (change === "permissions") state.revision++;
      if (change === "prod") state.prod!.generation++;
    };
    await page.goto(detail);
    await pick(page, "영업팀");
    await review(page).click();
    await commit(page).click();
    await expect(page.locator(".release-action").getByRole("alert")).toBeVisible();
    expect(state.grants).toHaveLength(1);
    expect(state.writes).toEqual([]);
  });
}

test("accepting unchecked items ends when the record changes", async ({ page }) => {
  const { state } = await mock(page);
  state.dev.acceptance!.checks[1].result = "not_run";
  await page.goto(detail);
  const accept = page.getByRole("checkbox", { name: "미확인 1건이 있어도 배포" });
  await accept.check();
  await expect(review(page)).toBeEnabled();
  await page.getByText("부서별 열람 권한", { exact: true }).first().click();
  await expect(page.locator(".release-missing")).toContainText("다른 부서 신청서의 상세 조회");
  state.dev.acceptance!.checks[1].evidence = "계정을 아직 받지 못했습니다.";
  await expect(page.locator(".release-missing")).toContainText("계정을 아직 받지 못했습니다.");
  await expect(accept).not.toBeChecked();
  await expect(review(page)).toBeDisabled();
});

test("retesting keeps the scope and role but requires new results and evidence", async ({ page }) => {
  const { state } = await mock(page);
  state.dev.acceptance!.checks[1].result = "not_run";
  await page.goto(detail);
  await page.getByRole("button", { name: "재검증 기록" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByLabel("검사 항목").first()).toHaveValue(checks[0].scope);
  await expect(dialog.getByLabel("테스트한 사용자 역할").last()).toHaveValue(checks[1].actor);
  await expect(dialog.getByRole("combobox", { name: "결과" }).first()).toHaveValue("");
  await expect(dialog.getByLabel("검사 방법과 실제 결과").first()).toHaveValue("");
  await expect(dialog.getByRole("button", { name: "검증 기록 저장" })).toBeDisabled();
  await page.keyboard.press("Escape");
  expect(state.accepted).toHaveLength(0);
});

test("lost access to an open review clears sensitive results and disables confirmation", async ({ page }) => {
  const { state } = await mock(page);
  await page.goto(detail);
  await expect(review(page)).toBeEnabled();
  state.devOffline = true;
  await page.locator(".release-detail-nav").getByRole("button", { name: "새로고침" }).click();
  await expect(page.getByText("배포 정보를 불러오지 못했습니다.")).toBeVisible();
  await expect(page.locator(".release-evidence")).toHaveCount(0);
  await expect(review(page)).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("release review separates launch and administrator inspection for both environments", async ({ page }) => {
  const { state } = await mock(page);
  for (const row of [state.dev, state.prod!]) Object.assign(row, { canOpen: true, canInspect: true, inspectionOnly: false });
  await page.goto(detail);
  for (const [env, origin, row] of [["운영", "portal", state.prod!], ["개발", "dev-portal", state.dev]] as const) {
    const base = "https://" + origin + ".example.test";
    await expect(page.getByRole("link", { name: env === "운영" ? "운영 앱" : "테스트 앱", exact: true })).toHaveAttribute("href", base + "/a/" + row.appInstanceId);
    await expect(page.getByRole("link", { name: env + " 자료 조회" })).toHaveAttribute("href", base + "/inspect/" + row.id);
  }
  expect(state.writes).toHaveLength(0);
});

test("an inspection-only installation never offers a launch action", async ({ page }) => {
  const { state } = await mock(page);
  Object.assign(state.prod!, { canOpen: true, canInspect: true, inspectionOnly: true });
  await page.goto(detail);
  const link = page.getByRole("link", { name: "운영 자료 조회" });
  await expect(link.first()).toHaveAttribute("href", "https://portal.example.test/inspect/" + state.prod!.id);
  await expect(page.getByRole("link", { name: "운영 앱", exact: true })).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("the production environment gives keyboard focus to its heading from the console home", async ({ page, browserName }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  await page.goto("/");
  await page.locator('.console-sections a[href="/environments/prod"]').first().press("Enter");
  await expect(page.locator("main .page-header h1")).toBeFocused();
  // On macOS, Option-Tab includes links even before the search field loads.
  await page.keyboard.press(browserName === "webkit" && process.platform === "darwin" ? "Alt+Tab" : "Tab");
  expect(await page.evaluate(() => !!document.activeElement?.closest("main"))).toBe(true);
  expect(state.writes).toHaveLength(0);
});

for (const decision of ["rejected", "withdrawn"] as const) {
  test(`a closed request is visible before a direct production confirmation: ${decision}`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const { state } = await mock(page);
    state.dev.closedPromotionRequest = { id: id(849), releaseId: state.dev.releaseId, decision };
    const label = decision === "rejected" ? "신청 반려" : "신청 철회";
    if (decision === "rejected") state.dev.promotionRejection = "재고 원장 대조 필요";
    await page.goto(list);
    const row = page.locator(".release-table tbody tr");
    await expect(row).toContainText(label);
    await expect(row).not.toContainText("검토 대기");
    await expect(page.locator(".release-filters")).not.toContainText("검토 대기");
    await row.getByRole("link").click();
    await expect(page.getByRole("status").filter({ hasText: label })).toBeVisible();
    const direct = page.getByRole("button", { name: "신청 없이 배포", exact: true });
    await direct.click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toContainText(label);
    await expect(dialog).toContainText("배포 신청 없이 직접 배포합니다");
    if (decision === "rejected") await expect(dialog).toContainText(state.dev.promotionRejection!);
    await page.keyboard.press("Escape");
    await expect(direct).toBeFocused();
    state.prod = { ...state.prod!, releaseId: state.dev.releaseId, imageId: state.dev.imageId, version: state.dev.version };
    await page.goto(list);
    const previous = decision === "rejected" ? "마지막 신청은 반려됨" : "마지막 신청은 철회됨";
    await expect(row).toContainText(previous);
    await row.getByRole("link").click();
    await expect(page.getByRole("status").filter({ hasText: previous })).toBeVisible();
    await expect(page.getByText(/사유와 수정 내용을 확인하세요/)).toHaveCount(0);
    await expect(direct).toHaveCount(0);
    expect(state.writes).toHaveLength(0);
    expect(state.resolutions).toHaveLength(0);
  });
}

test("an assigned reviewer waits for a late refusal before opening another request", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await assigned(page);
  const item = state.dev.promotionRequest!;
  state.refuseReply = true;
  let resume!: () => void;
  state.holdReply = new Promise<void>(resolve => { resume = resolve; });
  const revise = page.getByRole("button", { name: "수정 요청", exact: true });
  const text = page.getByLabel("신청자에게 전달할 수정 사항");
  try {
    await revise.press("Enter");
    await text.fill("기존 요청에서 수량 확인");
    await page.getByRole("button", { name: "사유와 함께 반려" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "사유와 함께 반려" }).click();
    await expect.poll(() => state.resolutions.length).toBe(1);
    state.dev.promotionRequest = { ...item, id: id(855), summary: "수량 수정 후 신청" };
    await expect(page.getByText("수량 수정 후 신청", { exact: true })).toBeVisible({ timeout: 12000 });
    await expect(page.getByText(/이전 신청의 반려 결과를 기다리고 있습니다/)).toBeVisible();
    await expect(revise).toBeDisabled();
    await expect(text).toHaveCount(0);
  } finally { resume(); }
  const kept = page.getByLabel("보내지 않은 수정 사항");
  await expect(kept).toHaveValue("기존 요청에서 수량 확인");
  await expect(revise).toBeEnabled();
  await revise.press("Enter");
  await expect(page.getByRole("dialog")).toContainText("이전 신청의 글을 지울까요?");
  await page.keyboard.press("Escape");
  await expect(kept).toHaveValue("기존 요청에서 수량 확인");
  await expect(text).toHaveCount(0);
  expect(state.resolutions).toHaveLength(1);
  expect(state.writes).toHaveLength(0);
});

test("review feedback still warns when a sign-in handoff does not navigate away", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  state.dev.promotionRequest = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "근태 변경 절차" };
  const prompts: string[] = [];
  page.on("dialog", async dialog => {
    prompts.push(dialog.type());
    await dialog.dismiss();
  });
  await page.goto(detail);
  await page.getByRole("button", { name: "수정 요청", exact: true }).press("Enter");
  const reason = page.getByLabel("신청자에게 전달할 수정 사항");
  await reason.fill("대체 근무일 확인");
  await page.evaluate(() => window.dispatchEvent(new Event("miy:before-reauthenticate")));
  await page.locator(".header-account .portal-menu-button").click();
  await page.getByRole("button", { name: "로그아웃", exact: true }).press("Enter");
  await expect.poll(() => prompts).toEqual(["confirm"]);
  await expect(page.locator(".header-account .portal-menu-button")).toBeFocused();
  await expect(reason).toHaveValue("대체 근무일 확인");
  await reason.click();
  await reason.fill("대체 근무일과 일정 확인");
  await page.reload({ waitUntil: "commit", timeout: 4000 }).catch(() => {});
  expect(prompts).toEqual(["confirm", "beforeunload"]);
  await expect(reason).toHaveValue("대체 근무일과 일정 확인");
  expect(state.resolutions).toHaveLength(0);
  expect(state.writes).toHaveLength(0);
});

test("review feedback checks a cancelled sign-out and a failed sign-out without losing text", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  state.dev.promotionRequest = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "발주 일정 확인" };
  let logouts = 0;
  await page.route("**/auth/logout", route => {
    logouts++;
    return route.fulfill({ status: 503, json: { error: { code: "unavailable" } } });
  });
  await page.goto(detail);
  await page.getByRole("button", { name: "수정 요청", exact: true }).press("Enter");
  const reason = page.getByLabel("신청자에게 전달할 수정 사항");
  await reason.fill("승인일을 확인할 예정입니다");
  const prompts: string[] = [];
  page.on("dialog", async dialog => {
    prompts.push(dialog.type());
    if (prompts.length === 2) await dialog.accept();
    else await dialog.dismiss();
  });
  const logout = page.getByRole("button", { name: "로그아웃", exact: true });
  for (const count of [0, 1]) {
    if (!await logout.isVisible()) await page.locator(".header-account .portal-menu-button").click();
    await logout.click();
    await expect.poll(() => prompts.length).toBe(count + 1);
    await expect(page.locator(".header-account .portal-menu-button")).toBeFocused();
    if (count) await expect(page.getByRole("alert").filter({ hasText: "로그아웃 완료 여부" })).toBeVisible();
    expect(logouts).toBe(count);
    await expect(reason).toHaveValue("승인일을 확인할 예정입니다");
  }
  await page.getByRole("link", { name: "운영 배포 목록", exact: true }).click();
  await expect.poll(() => prompts).toEqual(["confirm", "confirm", "confirm"]);
  await expect(reason).toHaveValue("승인일을 확인할 예정입니다");
  expect(state.resolutions).toHaveLength(0);
  expect(state.writes).toHaveLength(0);
});

test("an open deployment confirmation returns focus to the withdrawal without deploying", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  const item = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "반납일 변경 신청" };
  state.dev.promotionRequest = item;
  await page.goto(detail);
  await expect(review(page)).toBeEnabled();
  await review(page).press("Enter");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeVisible();
  state.dev.promotionRequest = null;
  state.dev.closedPromotionRequest = { id: item.id, releaseId: item.releaseId, decision: "withdrawn" };
  await expect(dialog).toHaveCount(0, { timeout: 12000 });
  await expect(page.getByRole("status").filter({ hasText: "신청자가 철회했습니다" })).toBeFocused();
  await expect(page.getByRole("button", { name: "신청 없이 배포" })).toBeEnabled();
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

for (const who of ["administrator", "assigned reviewer"] as const) {
  test("review feedback warns before leaving the page for the " + who, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const admin = who === "administrator";
    const { state } = admin ? await mock(page) : await assigned(page);
    if (admin) {
      state.dev.promotionRequest = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
        releaseId: state.dev.releaseId, summary: "반납일 변경 신청" };
      await page.goto(detail);
    }
    const draft = "회수일 조정 사유 확인 중";
    const input = page.getByLabel("신청자에게 전달할 수정 사항");
    const link = page.getByRole("link", { name: admin ? "운영 배포 목록" : "운영 환경으로 돌아가기", exact: true });
    await page.getByRole("button", { name: "수정 요청", exact: true }).press("Enter");
    await input.click();
    await input.fill(draft);
    const prompts: string[] = [];
    page.on("dialog", async dialog => {
      prompts.push(dialog.type());
      await dialog.dismiss();
    });
    await page.reload({ waitUntil: "commit", timeout: 4000 }).catch(() => {});
    expect(prompts).toEqual(["beforeunload"]);
    await expect(input).toHaveValue(draft);
    await link.click();
    await expect.poll(() => prompts).toEqual(["beforeunload", "confirm"]);
    await expect(input).toHaveValue(draft);
    state.dev.promotionRequest = null;
    const kept = page.getByLabel("보내지 않은 수정 사항");
    await expect(kept).toHaveValue(draft, { timeout: 12000 });
    await link.click();
    await expect.poll(() => prompts).toEqual(["beforeunload", "confirm", "confirm"]);
    await expect(kept).toHaveValue(draft);
    await page.reload({ waitUntil: "commit", timeout: 4000 }).catch(() => {});
    expect(prompts).toEqual(["beforeunload", "confirm", "confirm", "beforeunload"]);
    await expect(kept).toHaveValue(draft);
    await page.getByRole("button", { name: "작성 내용 지우기" }).click();
    await link.click();
    await expect(link).toHaveCount(0);
    expect(prompts).toHaveLength(4);
    expect(state.writes).toHaveLength(0);
    expect(state.resolutions).toHaveLength(0);
  });
}

test("a withdrawn request explains and retains an unsent reason only on this review", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  const item = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "반납일 변경 신청" };
  state.dev.promotionRequest = item;
  await page.goto(detail);
  const revise = page.getByRole("button", { name: "수정 요청", exact: true });
  const reason = page.getByLabel("신청자에게 전달할 수정 사항");
  await revise.press("Enter");
  await expect(reason).toBeFocused();
  await page.getByRole("button", { name: "취소", exact: true }).click();
  await expect(revise).toBeFocused();
  await revise.press("Enter");
  await reason.fill("작성 도중 철회된 의견");
  state.dev.promotionRequest = null;
  state.dev.closedPromotionRequest = { id: item.id, releaseId: item.releaseId, decision: "withdrawn" };
  const kept = page.getByLabel("보내지 않은 수정 사항");
  await expect(kept).toHaveValue("작성 도중 철회된 의견", { timeout: 12000 });
  await expect(kept).not.toBeEditable();
  await expect(kept).toBeFocused();
  await expect(page.getByText(/신청자가 철회했습니다/)).toBeVisible();
  await expect(page.getByRole("button", { name: "사유와 함께 반려" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "신청 없이 배포" })).toBeDisabled();
  state.dev.closedPromotionRequest = null;
  state.dev.promotionRequest = { ...item, id: id(850), summary: "재신청한 변경" };
  await expect(revise).toBeVisible({ timeout: 12000 });
  await expect(kept).toHaveValue("작성 도중 철회된 의견");
  await revise.press("Enter");
  const discard = page.getByRole("dialog");
  await expect(discard).toContainText("이전 신청의 글을 지울까요?");
  await page.keyboard.press("Escape");
  await expect(kept).toHaveValue("작성 도중 철회된 의견");
  await expect(reason).toHaveCount(0);
  await revise.press("Enter");
  await discard.getByRole("button", { name: "지우고 새로 작성" }).click();
  await expect(kept).toHaveCount(0);
  await expect(reason).toHaveValue("");
  expect(state.writes).toHaveLength(0);
  expect(state.resolutions).toHaveLength(0);
});

for (const entry of ["pinned", "latest", "follow"] as const) for (const lost of [false, true]) {
  test(`a closed request changes release before ${lost ? "a missing reply" : "a late reply"} · ${entry}`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const { state } = await mock(page);
    state.dev.promotionRequest = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
      releaseId: state.dev.releaseId, summary: "휴가 일수 정정" };
    const original = state.dev.promotionRequest;
    state.loseReply = lost;
    let resume!: () => void;
    state.holdReply = new Promise<void>(resolve => { resume = resolve; });
    await page.goto(entry === "latest" ? detail : detail + "?release=" + state.dev.releaseId);
    try {
      await page.getByRole("button", { name: "수정 요청", exact: true }).press("Enter");
      await page.getByLabel("신청자에게 전달할 수정 사항").fill("휴가 일수를 확인하세요");
      await page.getByRole("button", { name: "사유와 함께 반려" }).click();
      await page.getByRole("dialog").getByRole("button", { name: "사유와 함께 반려" }).click();
      await expect.poll(() => state.resolutions.length).toBe(1);
      state.dev.releaseId = id(889);
      state.dev.version = "1.4.0";
      // A read replica or a poll ahead of the write can still show the old request.
      if (entry === "follow") state.dev.promotionRequest = original;
      await page.locator(".release-detail-nav").getByRole("button", { name: "새로고침" }).click();
      await expect(page.getByText("이전 개발판의 반려 결과를 기다리고 있습니다.")).toBeVisible();
      if (entry === "follow") {
        await page.getByRole("link", { name: "새 버전 검토" }).click();
        await expect(page.getByRole("link", { name: "새 버전 검토" })).toHaveCount(0);
        await expect(page.getByText("이전 개발판의 반려 결과를 기다리고 있습니다.")).toBeVisible();
      }
      await expect(page.getByLabel("보내지 않은 수정 사항")).toHaveCount(0);
      if (entry === "follow") await expect(page.getByRole("button", { name: "수정 요청", exact: true })).toBeDisabled();
    } finally {
      state.dev.promotionRequest = null;
      resume();
    }
    const done = page.getByText("이전 개발판의 운영 배포 신청을 반려했습니다.");
    const copy = page.getByLabel("전송 결과를 확인할 수정 사항");
    if (lost) {
      await expect(copy).toHaveValue("휴가 일수를 확인하세요");
      await expect(done).toHaveCount(0);
    } else {
      await expect(done).toBeVisible();
      await expect(copy).toHaveCount(0);
    }
    await expect(page.getByLabel("보내지 않은 수정 사항")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "사유와 함께 반려" })).toHaveCount(0);
    expect(state.resolutions).toHaveLength(1);
    expect(state.writes).toHaveLength(0);
  });
}

test("a closed request does not label submitted feedback as unsent while the reply is late", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  const item = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "반납일 변경 신청" };
  state.dev.promotionRequest = item;
  let resume!: () => void;
  state.holdReply = new Promise<void>(resolve => { resume = resolve; });
  try {
    await page.goto(detail);
    await page.getByRole("button", { name: "수정 요청", exact: true }).press("Enter");
    await page.getByLabel("신청자에게 전달할 수정 사항").fill("배포 대상 확인 필요");
    await page.getByRole("button", { name: "사유와 함께 반려" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "사유와 함께 반려" }).click();
    await expect.poll(() => state.resolutions.length).toBe(1);
    state.dev.closedPromotionRequest = { id: item.id, releaseId: item.releaseId, decision: "rejected" };
    state.dev.promotionRejection = "배포 대상 확인 필요";
    await expect(page.getByText("반려 결과를 기다리고 있습니다.")).toBeVisible({ timeout: 12000 });
    await expect(page.getByLabel("보내지 않은 수정 사항")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "신청 없이 배포" })).toBeDisabled();
  } finally { resume(); }
  await expect(page.getByRole("status").filter({ hasText: "운영 배포 신청을 반려했습니다" })).toBeFocused();
  await expect(page.getByLabel("보내지 않은 수정 사항")).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("a closed request with an unconfirmed response never offers to resend the feedback", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  state.dev.promotionRequest = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "예약 가능일 변경" };
  state.loseReply = true;
  await page.goto(detail);
  await page.getByRole("button", { name: "수정 요청", exact: true }).press("Enter");
  await page.getByLabel("신청자에게 전달할 수정 사항").fill("휴일 기준을 확인하세요");
  await page.getByRole("button", { name: "사유와 함께 반려" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "사유와 함께 반려" }).click();
  const retained = page.getByLabel("전송 결과를 확인할 수정 사항");
  await expect(retained).toHaveValue("휴일 기준을 확인하세요");
  await expect(retained).not.toBeEditable();
  await expect(page.getByLabel("보내지 않은 수정 사항")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "사유와 함께 반려" })).toHaveCount(0);
  await expect(page.getByText(/신청 없이 배포하려면/)).toBeVisible();
  expect(state.resolutions).toHaveLength(1);
  expect(state.writes).toHaveLength(0);
});

test("a closed request with no draft does not block a direct review", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  const item = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "거래처 검토" };
  state.dev.promotionRequest = item;
  await page.goto(detail);
  await page.getByRole("button", { name: "수정 요청", exact: true }).press("Enter");
  state.dev.promotionRequest = null;
  state.dev.closedPromotionRequest = { id: item.id, releaseId: item.releaseId, decision: "withdrawn" };
  await expect(page.getByRole("button", { name: "신청 없이 배포" })).toBeEnabled({ timeout: 12000 });
  await expect(page.getByLabel("보내지 않은 수정 사항")).toHaveCount(0);
  await expect(page.locator(".release-detail-head")).toBeFocused();
  expect(state.writes).toHaveLength(0);
});

for (const replacement of ["new submission", "another approval"] as const) {
  test("a review keeps previous feedback separate after " + replacement, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const { state } = await mock(page);
    const item = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
      releaseId: state.dev.releaseId, summary: "거래처 검토" };
    state.dev.promotionRequest = item;
    await page.goto(detail);
    await page.getByRole("button", { name: "수정 요청", exact: true }).press("Enter");
    await page.getByLabel("신청자에게 전달할 수정 사항").fill("이전 신청 검토 중");
    if (replacement === "new submission") {
      state.dev.promotionRequest = { ...item, id: id(850), summary: "계약 내용 보완" };
    } else {
      state.dev.promotionRequest = null;
      state.prod = { ...state.prod!, releaseId: item.releaseId, imageId: state.dev.imageId, version: state.dev.version };
    }
    const kept = page.getByLabel("보내지 않은 수정 사항");
    await expect(kept).toHaveValue("이전 신청 검토 중", { timeout: 12000 });
    await expect(kept).not.toBeEditable();
    await expect(page.getByText(/신청 없이 배포하려면/)).toHaveCount(0);
    await page.getByRole("button", { name: "작성 내용 지우기" }).click();
    await expect(kept).toHaveCount(0);
    await expect(page.locator(".release-detail-head")).toBeFocused();
    expect(state.resolutions).toHaveLength(0);
    expect(state.writes).toHaveLength(0);
  });
}

test("leaving review and returning does not reopen a stale edit or keep a hidden block", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  state.dev.promotionRequest = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "부서 이동 신청" };
  await page.goto(detail);
  const revise = page.getByRole("button", { name: "수정 요청", exact: true });
  await revise.press("Enter");
  const text = page.getByLabel("신청자에게 전달할 수정 사항");
  await text.fill("임시 의견");
  state.dev.canPromote = false;
  await page.locator(".release-detail-nav").getByRole("button", { name: "새로고침" }).click();
  await expect(text).toHaveCount(0);
  await expect(revise).toBeDisabled();
  state.dev.canPromote = true;
  await page.locator(".release-detail-nav").getByRole("button", { name: "새로고침" }).click();
  await expect(review(page)).toBeEnabled();
  await revise.press("Enter");
  await expect(text).toHaveValue("");
  await expect(review(page)).toBeDisabled();
  expect(state.resolutions).toHaveLength(0);
  expect(state.writes).toHaveLength(0);
});

for (const reply of ["success", "state changed", "unconfirmed"] as const) {
  test("a late acknowledgement never erases feedback on a replacement request · " + reply, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const { state } = await mock(page);
    const item = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
      releaseId: state.dev.releaseId, summary: "출고 요청" };
    state.dev.promotionRequest = item;
    state.loseReply = reply === "unconfirmed";
    state.refuseReply = reply === "state changed";
    let resume!: () => void;
    state.holdReply = new Promise<void>(resolve => { resume = resolve; });
    await page.goto(detail);
    const revise = page.getByRole("button", { name: "수정 요청", exact: true });
    const text = page.getByLabel("신청자에게 전달할 수정 사항");
    const waiting = page.getByText(/이전 신청의 반려 결과를 기다리고 있습니다/);
    try {
      await revise.press("Enter");
      await text.fill("재고 수량 조정을 확인하세요");
      await page.getByRole("button", { name: "사유와 함께 반려" }).click();
      await page.getByRole("dialog").getByRole("button", { name: "사유와 함께 반려" }).click();
      await expect.poll(() => state.resolutions.length).toBe(1);
      state.dev.promotionRequest = { ...item, id: id(850), summary: "출고 수량 보완" };
      await page.locator(".release-detail-nav").getByRole("button", { name: "새로고침" }).click();
      await expect(page.getByText("출고 수량 보완", { exact: true })).toBeVisible();
      await expect(revise).toBeDisabled();
      await expect(waiting).toBeVisible();
      await expect(text).toHaveCount(0);
    } finally { resume(); }
    await expect(waiting).toHaveCount(0);
    await expect(revise).toBeEnabled();
    if (reply !== "success") {
      const kept = page.getByLabel(reply === "unconfirmed" ? "전송 결과를 확인할 수정 사항" : "보내지 않은 수정 사항");
      await expect(kept).toHaveValue("재고 수량 조정을 확인하세요");
      await revise.press("Enter");
      const dialog = page.getByRole("dialog");
      await expect(dialog).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(kept).toHaveValue("재고 수량 조정을 확인하세요");
      await page.getByRole("button", { name: "작성 내용 지우기" }).click();
    }
    await revise.press("Enter");
    await expect(text).toHaveValue("");
    await text.fill("다른 수량 확인");
    await page.locator(".release-detail-nav").getByRole("button", { name: "새로고침" }).click();
    await expect(text).toHaveValue("다른 수량 확인");
    await expect(review(page)).toBeDisabled();
    await expect(page.getByText(/운영 배포 신청을 반려했습니다/)).toHaveCount(0);
    state.dev.promotionRequest = null;
    await page.locator(".release-detail-nav").getByRole("button", { name: "새로고침" }).click();
    await expect(page.getByLabel("보내지 않은 수정 사항")).toHaveValue("다른 수량 확인");
    expect(state.resolutions).toEqual([{ decision: "rejected", reason: "재고 수량 조정을 확인하세요" }]);
    expect(state.writes).toHaveLength(0);
  });
}

test("a failed rejection followed by a withdrawal keeps the unsent text", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  const item = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "반납일 변경 신청" };
  state.dev.promotionRequest = item;
  await page.route("**/promotion-requests/*/resolve", route => route.fulfill({
    status: 409, json: { error: { code: "state_changed" } },
  }));
  await page.goto(detail);
  await page.getByRole("button", { name: "수정 요청", exact: true }).press("Enter");
  await page.getByLabel("신청자에게 전달할 수정 사항").fill("보완할 검수 내용");
  await page.getByRole("button", { name: "사유와 함께 반려" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "사유와 함께 반려" }).click();
  await expect(page.locator(".release-submission [role=alert]")).toBeVisible();
  state.dev.promotionRequest = null;
  state.dev.closedPromotionRequest = { id: item.id, releaseId: item.releaseId, decision: "withdrawn" };
  await page.locator(".release-detail-nav").getByRole("button", { name: "새로고침" }).click();
  await expect(page.getByLabel("보내지 않은 수정 사항")).toHaveValue("보완할 검수 내용");
  expect(state.writes).toHaveLength(0);
});

test("a release change keeps the old opinion out of the current review", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  state.dev.promotionRequest = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "배송지 변경 신청" };
  await page.goto(detail + "?release=" + state.dev.releaseId);
  await page.getByRole("button", { name: "수정 요청", exact: true }).press("Enter");
  await page.getByLabel("신청자에게 전달할 수정 사항").fill("이전 버전에 대한 의견");
  state.dev.releaseId = id(889);
  state.dev.version = "1.4.0";
  await expect(page.getByLabel("보내지 않은 수정 사항")).toHaveValue("이전 버전에 대한 의견", { timeout: 12000 });
  await expect(page.getByLabel("보내지 않은 수정 사항")).toBeFocused();
  await expect(page.getByText(/신청 없이 배포하려면/)).toHaveCount(0);
  await expect(page.getByLabel("신청자에게 전달할 수정 사항")).toHaveCount(0);
  expect(state.resolutions).toHaveLength(0);
  expect(state.writes).toHaveLength(0);
});

test("an assigned reviewer can copy only their unsent text when a request disappears", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await assigned(page);
  const summary = state.dev.promotionRequest!.summary;
  await page.getByRole("button", { name: "수정 요청", exact: true }).press("Enter");
  await page.getByLabel("신청자에게 전달할 수정 사항").fill("검수 내용 확인 중");
  state.dev.promotionRequest = null;
  const retained = page.getByLabel("보내지 않은 수정 사항");
  await expect(retained).toHaveValue("검수 내용 확인 중", { timeout: 12000 });
  await expect(retained).not.toBeEditable();
  await expect(page.getByText(/신청 없이 배포하려면/)).toHaveCount(0);
  await expect(page.getByText(summary, { exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "사유와 함께 반려" })).toHaveCount(0);
  expect(state.resolutions).toHaveLength(0);
  expect(state.writes).toHaveLength(0);
});

test("the first console screen gives keyboard focus to the deployment list", async ({ page, browserName }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  await page.route("**/api/v1/runtime/production-notices", route => route.fulfill({
    json: { pending: 0, submissions: [] },
  }));
  for (const source of ["news", "menu"]) {
    await page.goto("/");
    if (source === "news") {
      await page.getByRole("button", { name: "배포 소식" }).press("Enter");
      await page.getByRole("dialog", { name: "배포 소식" }).getByRole("link", { name: "운영 배포 목록" }).press("Enter");
    } else {
      await page.locator(".console-sections").getByRole("link", { name: "운영 배포", exact: true }).press("Enter");
    }
    await expect(page.locator(".release-table")).toBeVisible();
    await expect(page.locator(".release-list")).toBeFocused();
    // With macOS keyboard navigation off, WebKit tabs directly to the search
    // box. Option-Tab includes buttons when Tab only visits form fields.
    await page.keyboard.press("Tab");
    if (browserName === "webkit" && process.platform === "darwin"
      && await page.evaluate(() => document.activeElement?.matches('.release-search input[type="search"]'))) {
      await page.locator(".release-list").focus();
      await page.keyboard.press("Alt+Tab");
    }
    await expect(page.locator(".release-list-head button")).toBeFocused();
  }
  expect(state.writes).toHaveLength(0);
});

test("deployment review focuses the detail and returns to the same filtered row", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  state.extra = examples();
  await page.goto(list);
  const search = page.getByRole("searchbox", { name: /앱 이름/ });
  await search.fill("ㄱㅁㅅㅊ minji");
  const row = page.getByRole("link", { name: /구매 신청.*배포 검토/ });
  await expect(page.locator(".release-table tbody tr")).toHaveCount(1);
  const title = await page.title();
  for (const back of ["history", "link"]) {
    await row.focus();
    await page.keyboard.press("Enter");
    await expect(page.locator(".release-detail h1")).toBeFocused();
    await expect(page).toHaveTitle(/배포 검토 · 구매 신청 · 1\.3\.0$/);
    if (back === "history") await page.goBack();
    else await page.getByRole("link", { name: "운영 배포 목록" }).press("Enter");
    await expect(row).toBeFocused();
    await expect(search).toHaveValue("ㄱㅁㅅㅊ minji");
    await expect(page).toHaveTitle(title);
  }
  await search.focus();
  await page.getByRole("button", { name: "새로고침", exact: true }).first().click();
  await expect(row).not.toBeFocused();

  // A processed request may disappear from the submitted filter.
  state.dev.promotionRequest = { id: id(844), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "이번 신청" };
  await page.goto(list + "?view=submitted");
  await row.press("Enter");
  await expect(page.locator(".release-detail h1")).toBeFocused();
  state.dev.promotionRequest = null;
  await page.goBack();
  await expect(page.locator(".release-list")).toBeFocused();
  await expect(row).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("assigned deployment review returns keyboard focus to its invitation", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await assigned(page);
  await expect(page.locator(".release-detail h1")).toBeFocused();
  await expect(page).toHaveTitle(/배포 검토 · 구매 신청 · 1\.3\.0$/);
  await page.goBack();
  await expect(page.locator(".assigned-reviews a")).toBeFocused();
});

test("production updates separate open reviews from the author's current result and its history", async ({ page }) => {
  await page.setViewportSize({ width: 1366, height: 900 });
  const { state } = await mock(page);
  await page.clock.install();
  let pending = 1, failed = false;
  const latest = { name: state.dev.name, appInstanceId: id(1), releaseVersion: "1.3.0", status: "rejected",
    updatedAt: "2026-12-19T03:00:00Z" };
  await page.route("**/api/v1/runtime/production-notices", route => failed
    ? route.fulfill({ status: 503, json: { error: { code: "unavailable" } } })
    : route.fulfill({ json: { pending, submissions: [latest] } }));
  await page.route("**/app-instances/*/promotion-requests", route => route.fulfill({ json: { requests: [{
    ...latest, id: id(844), releaseId: state.dev.releaseId, submittedAt: latest.updatedAt, actor: "writer",
    summary: "수정한 버전", reason: "수정한 항목의 근거를 추가해 주세요.",
  }] } }));
  await page.goto(detail);
  const news = page.getByRole("button", { name: /배포 소식.*대기 1건/ });
  await expect(news).toBeVisible();
  await news.click();
  const dialog = page.getByRole("dialog", { name: "배포 소식" });
  await expect(dialog.getByRole("link", { name: "검토 대기 1건 열기" })).toHaveAttribute("href", /deployments.*submitted/);
  await expect(dialog).toContainText("1.3.0 · 반려");
  await expect(dialog).not.toContainText("근거를 추가");
  const history = dialog.getByRole("button", { name: /운영 신청 이력/ });
  await history.click();
  await expect(page.getByRole("dialog", { name: /운영 신청 이력/ })).toContainText("근거를 추가");
  await page.keyboard.press("Escape");
  await expect(history).toBeFocused();
  await history.click();
  const nested = page.getByRole("dialog", { name: /운영 신청 이력/ });
  await expect(nested).toContainText("근거를 추가");
  failed = true;
  const refresh = dialog.getByRole("button", { name: "배포 소식 새로고침" });
  const update = page.waitForResponse(r => r.url().endsWith("/production-notices") && r.status() === 503);
  await page.clock.fastForward(31_000);
  await update;
  await expect(page.getByText("배포 소식을 확인하지 못했습니다", { exact: false })).toBeAttached();
  await expect(nested).toContainText("근거를 추가");
  await expect(nested).toHaveAccessibleName(new RegExp(state.dev.name));
  await page.keyboard.press("Escape");
  await expect(refresh).toBeFocused();
  await expect(dialog).toContainText("배포 소식을 확인하지 못했습니다");
  await expect(dialog).not.toContainText("1.3.0");
  pending = 0;
  failed = false;
  latest.status = "succeeded";
  await refresh.click();
  await expect(dialog).toContainText("1.3.0 · 배포 완료");
  await expect(dialog.getByRole("link", { name: /검토 대기/ })).toHaveCount(0);
  await expect(dialog.getByRole("link", { name: "운영 배포 목록" })).toHaveAttribute("href", list);
  await history.click();
  await expect(nested).toContainText("1.3.0 · 배포 완료");
  await expect(nested).not.toContainText("근거를 추가");
  failed = true;
  await page.clock.fastForward(31_000);
  await expect(page.getByText("배포 소식을 확인하지 못했습니다", { exact: false })).toBeAttached();
  failed = false;
  await page.clock.fastForward(31_000);
  await expect(page.getByText("배포 소식을 확인하지 못했습니다", { exact: false })).toHaveCount(0);
  await expect(nested).toContainText("1.3.0 · 배포 완료");
  await page.keyboard.press("Escape");
  await expect(history).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: /배포 소식.*배포 완료/ })).toBeFocused();
  expect(state.writes).toHaveLength(0);
});

test("a development manager can compare an earlier rejection and spot a disabled submitter", async ({ page }) => {
  const { state } = await mock(page);
  const item = { id: id(844), actor: "writer", actorName: "신청 직원", submittedAt: "2026-12-20T06:30:00Z",
    releaseId: state.dev.releaseId, summary: "비품 신청에 반납일을 표시" };
  state.dev.promotionRequest = item;
  const current = { ...item, releaseVersion: "1.3.0", status: "pending", actorEnabled: false, followsRejection: true };
  const first = { ...item, id: id(829), releaseVersion: "1.2.0", releaseId: id(3344), status: "rejected",
    decidedAt: "2026-12-19T06:30:00Z", submittedAt: "2026-12-18T06:30:00Z", decidedBy: "reviewer",
    reason: "반납일이 지난 물품도 확인해 주세요.", summary: "이전 신청의 요약" };
  let offline = false;
  await page.route("**/app-instances/*/promotion-requests*", route => {
    expect(route.request().method()).toBe("GET");
    const before = new URL(route.request().url()).searchParams.get("before");
    if (offline) return route.fulfill({ status: 503, json: { error: { code: "unavailable" } } });
    if (before) expect(before).toBe(current.id);
    return route.fulfill({ json: before ? { requests: [first] } : { requests: [current], nextBefore: current.id } });
  });
  offline = true;
  await page.goto(detail);
  await expect(page.getByText(/신청자 상태와 직전 신청/)).toBeVisible();
  offline = false;
  await page.getByRole("button", { name: "신청 정보 다시 확인" }).click();
  await expect(page.getByText(/신청자 계정이 사용 중지/)).toBeVisible();
  await expect(page.getByText(/직전 신청이 반려/)).toBeVisible();
  const button = page.getByRole("button", { name: /운영 신청 이력/ });
  await button.click();
  const dialog = page.getByRole("dialog", { name: /운영 신청 이력/ });
  await expect(dialog).toContainText("1.3.0");
  await expect(dialog).not.toContainText(first.reason);
  const older = dialog.getByRole("button", { name: "더 이전 신청" });
  const newer = dialog.getByRole("button", { name: "더 최근 신청" });
  await older.press("Enter");
  await expect(dialog).toContainText(first.reason);
  await expect(older).toBeFocused();
  await older.press("Enter");
  await expect(dialog).toContainText("reviewer");
  await expect(dialog).toContainText("1.2.0");
  await expect(dialog.getByRole("button", { name: "더 이전 신청" })).toBeDisabled();
  await newer.press("Enter");
  await expect(dialog).toContainText(current.summary);
  await expect(newer).toBeFocused();
  await expect(newer).toBeDisabled();
  await dialog.getByRole("button", { name: "더 이전 신청" }).click();
  await expect(dialog).toContainText(first.reason);
  offline = true;
  await dialog.getByRole("button", { name: "이력 새로고침" }).click();
  await expect(dialog).toContainText("이력을 불러오지 못했습니다");
  await expect(dialog).not.toContainText(first.reason);
  offline = false;
  await page.keyboard.press("Escape");
  await expect(button).toBeFocused();
  await button.click();
  await expect(dialog).toContainText(current.summary);
  await expect(dialog).not.toContainText(first.reason);
  expect(state.writes).toHaveLength(0);
});

test("a changed request can refresh the review without an account flag", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state } = await mock(page);
  const item = { id: id(849), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "반납일 변경 신청" };
  state.dev.promotionRequest = item;
  let decided = false;
  await page.route("**/app-instances/*/promotion-requests", route => route.fulfill({
    json: { requests: [{ ...item, status: decided ? "withdrawn" : "pending", followsRejection: true }] },
  }));
  await page.goto(detail);
  await expect(page.getByText(/이 앱의 직전 신청이 반려/)).toBeVisible();
  await expect(page.getByText(/신청자 계정이 사용 중지|신청자 상태와 직전 신청/)).toHaveCount(0);
  decided = true;
  await page.reload();
  await expect(page.getByText(/신청 상태가 변경됐습니다/)).toBeVisible();
  state.dev.promotionRequest = null;
  await page.getByRole("button", { name: "신청 정보 다시 확인" }).click();
  await expect(page.getByText(/신청 상태가 변경됐습니다/)).toHaveCount(0);
  await expect(page.getByText(item.summary, { exact: true })).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("a fresh sign-in restores only the same rejection draft and never resubmits", async ({ page }) => {
  const { state } = await mock(page);
  state.dev.promotionRequest = { id: id(844), actor: "writer", actorName: "신청 직원", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "입출고 내역 동기화 추가" };
  state.requireSignIn = true;
  await page.goto(detail);
  await page.getByRole("button", { name: "수정 요청", exact: true }).click();
  const reason = page.getByLabel("신청자에게 전달할 수정 사항");
  await reason.fill("공급사별 수정 요청");
  await page.getByRole("button", { name: "사유와 함께 반려" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "사유와 함께 반려" }).click();
  await expect(dialog.getByText("다시 로그인해 주세요")).toBeVisible();
  await expect(page.getByText(/신청 상태가 바뀌었을 수 있습니다/)).toHaveCount(0);
  await page.route("**/auth/login?prompt=login", route => route.fulfill({ contentType: "text/html", body: "Login" }));
  await dialog.getByRole("button", { name: "다시 로그인", exact: true }).click();
  await expect(page.getByText("Login")).toBeVisible();
  state.requireSignIn = false;
  await page.goto(detail);
  await expect(reason).toHaveValue("공급사별 수정 요청");
  await expect(review(page)).toBeDisabled();
  expect(state.resolutions).toHaveLength(0);
  expect(state.writes).toHaveLength(0);
  await page.evaluate(() => window.dispatchEvent(new Event("miy:before-reauthenticate")));
  state.dev.promotionRequest = { ...state.dev.promotionRequest, id: id(845) };
  await page.reload();
  await page.getByRole("button", { name: "수정 요청", exact: true }).click();
  await expect(reason).toHaveValue("");
});

test("a new submission replaces an open rejection form on the next console refresh", async ({ page }) => {
  const { state } = await mock(page);
  state.dev.promotionRequest = { id: id(847), actor: "writer", actorName: "신청 직원", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "최초 신청 요약" };
  await page.goto(detail);
  const reject = page.getByRole("button", { name: "수정 요청", exact: true });
  const reason = page.getByLabel("신청자에게 전달할 수정 사항");
  await reject.click();
  await reason.fill("앞선 신청에 대한 의견");
  await expect(review(page)).toBeDisabled();
  state.dev.promotionRequest = { ...state.dev.promotionRequest, id: id(848), summary: "재검증한 새 신청" };
  await expect(page.getByText("재검증한 새 신청", { exact: true })).toBeVisible({ timeout: 12000 });
  await expect(page.getByLabel("보내지 않은 수정 사항")).toHaveValue("앞선 신청에 대한 의견");
  await expect(page.getByText(/신청 없이 배포하려면/)).toHaveCount(0);
  await expect(reason).toHaveCount(0);
  await expect(review(page)).toBeEnabled();
  await reject.click();
  await page.getByRole("dialog").getByRole("button", { name: "지우고 새로 작성" }).click();
  await expect(reason).toHaveValue("");
  expect(state.resolutions).toHaveLength(0);
  expect(state.writes).toHaveLength(0);
});

for (const boundary of ["a different reviewer", "ten elapsed minutes"] as const) {
  test(`a rejection draft cannot be restored after ${boundary}`, async ({ page }) => {
    const { state } = await mock(page);
    state.dev.promotionRequest = { id: id(846), actor: "writer", actorName: "신청 직원", submittedAt: new Date().toISOString(),
      releaseId: state.dev.releaseId, summary: "새 품목" };
    const now = Date.now();
    await page.clock.setFixedTime(now);
    await page.goto(detail);
    const reject = page.getByRole("button", { name: "수정 요청", exact: true });
    const reason = page.getByLabel("신청자에게 전달할 수정 사항");
    await reject.click();
    await reason.fill("이전 검토자의 작성 중인 사유");
    await page.evaluate(() => window.dispatchEvent(new Event("miy:before-reauthenticate")));
    if (boundary === "a different reviewer") state.reviewerId = "second-reviewer";
    else await page.clock.setFixedTime(now + 600_000);
    await page.reload();
    await reject.click();
    await expect(reason).toHaveValue("");
    expect(state.resolutions).toHaveLength(0);
    expect(state.writes).toHaveLength(0);
  });
}

test("a different console account clears the draft without access to the review form", async ({ page }) => {
  const { state } = await mock(page);
  const item = { id: id(849), actor: "writer", actorName: "신청 직원", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "등록 확인" };
  state.dev.promotionRequest = item;
  await page.goto(detail);
  const reject = page.getByRole("button", { name: "수정 요청", exact: true });
  const reason = page.getByLabel("신청자에게 전달할 수정 사항");
  await reject.click();
  await reason.fill("공용 PC에서 쓰던 사유");
  const saved = () => page.evaluate(() => sessionStorage.getItem("miy.review.return") !== null);
  await page.evaluate(() => window.dispatchEvent(new Event("miy:before-reauthenticate")));
  expect(await saved()).toBe(true);
  state.reviewerId = "second-reviewer";
  state.dev.promotionRequest = null;
  await page.reload();
  await expect.poll(saved).toBe(false);
  await expect(reason).toHaveCount(0);
  state.reviewerId = "admin";
  state.dev.promotionRequest = item;
  await page.reload();
  await reject.click();
  await expect(reason).toHaveValue("");
  expect(state.resolutions).toHaveLength(0);
});

test("an expired approval requires reauthentication, never a permission change or automatic retry", async ({ page }) => {
  const { state } = await mock(page);
  state.requireSignIn = true;
  await page.goto(detail);
  await review(page).click();
  await commit(page).click();
  await expect(page.getByRole("dialog").getByText("다시 로그인해 주세요")).toBeVisible();
  await expect(page.getByText(/계정 또는 배포 권한/)).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByText(/다시 로그인한 뒤 요청 내용/)).toBeVisible();
  expect(state.writes).toHaveLength(0);
});

test("a submitted request shows the missing acceptance and can be returned for changes", async ({ page }) => {
  const { state } = await mock(page);
  state.dev.promotionRequest = {id: id(844), actor: "writer", actorName: "신청 직원", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "입출고 내역 동기화 추가"};
  state.blocked = true;
  await page.goto(list);
  await page.getByRole("button", { name: "배포 신청 1" }).click();
  await expect(page.getByText("신청자 신청 직원 (writer)")).toBeVisible();
  await page.goto(detail);
  await expect(page.getByText(/^신청 직원, /)).toBeVisible();
  await expect(page.getByText("입출고 내역 동기화 추가")).toBeVisible();
  await expect(page.getByText("현재 개발판의 실행 상태와 검증 근거를 확인하세요.", { exact: true })).toBeVisible();
  await expect(review(page)).toHaveCount(0);
  await page.getByRole("button", { name: "수정 요청", exact: true }).click();
  const reject = page.getByRole("button", {name: "사유와 함께 반려"});
  await expect(reject).toBeDisabled();
  await page.getByLabel("신청자에게 전달할 수정 사항").fill("조회 범위 조정");
  await reject.click();
  await page.getByRole("dialog").getByRole("button",{name:"사유와 함께 반려"}).click();
  await expect(page.getByText("입출고 내역 동기화 추가")).toHaveCount(0);
  expect(state.resolutions).toEqual([{decision:"rejected",reason:"조회 범위 조정"}]);
  expect(state.writes).toHaveLength(0);
});

test("a previous production run cannot approve a new request after its evidence changed", async ({ page }) => {
  const { state } = await mock(page);
  state.dev.promotionRequest = { id: id(846), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "검증한 버전으로 복귀" };
  state.ranInProduction = state.resubmit = state.blocked = true;
  await page.goto(detail);
  await expect(page.getByText(/신청 이후 버전이나 검증 근거가 바뀌었습니다/)).toBeVisible();
  await expect(page.getByRole("button", { name: "수정 요청", exact: true })).toBeEnabled();
  await expect(review(page)).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("production can take back an earlier release while the request for the next one stays open", async ({ page }) => {
  const { state } = await mock(page);
  state.dev.promotionRequest = {id: id(845), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: id(777), summary: "다음 버전 신청"};
  await page.goto(detail);
  await expect(page.getByText("지금 테스트 버전과 다른 버전의 신청입니다.")).toBeVisible();
  // A release that production never ran still needs its own request.
  await expect(page.getByText(/검토한 앱 또는 운영 상태가 바뀌었습니다/)).toBeVisible();
  await expect(review(page)).toHaveCount(0);

  state.ranInProduction = true;
  await page.getByRole("button", { name: "다시 점검" }).click();
  await review(page).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page.getByRole("dialog").getByText("다음 버전 신청")).toHaveCount(0);
  await commit(page).click();
  await expect.poll(() => state.writes.length).toBe(1);
  expect(state.writes[0]).toMatchObject({ action: "promote", releaseId: state.dev.releaseId,
    expectedState: { review: { digest: state.digest, promotionRequestId: null } } });
  expect(state.resolutions).toHaveLength(0);
});

test("a changed approval invalidates an in-progress production decision", async ({ page }) => {
  const { state } = await mock(page);
  await page.goto(detail);
  await review(page).click();
  state.digest = "b".repeat(64);
  await commit(page).click();
  await expect(page.getByText(/검토한 앱 또는 운영 상태가 바뀌었습니다/)).toBeVisible();
  expect(state.writes).toHaveLength(0);
});

test("the review names the owner once and keeps both app links together", async ({ page }) => {
  const { state } = await mock(page);
  const account = "a7c33b51-05bc-4932-ba93-75863963914f";
  Object.assign(state.dev, { ownerSubject: account, ownerName: "김하늘", promotionRequest: null });
  for (const row of [state.dev, state.prod!]) Object.assign(row, { canOpen: true, canInspect: true, inspectionOnly: false });
  await page.setViewportSize({ width: 1141, height: 960 });
  await page.goto(detail);
  const head = page.locator(".release-detail-head");
  await expect(head).toContainText("김하늘");
  await expect(head).not.toContainText(account);
  const [dev, live] = await Promise.all(["테스트 앱", "운영 앱"].map(name => head.getByRole("link", { name }).boundingBox()));
  expect(live!.y).toBe(dev!.y);
  await page.getByRole("button", { name: /배포$/ }).last().click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByText("김하늘", { exact: true })).toBeVisible();
  await expect(dialog).not.toContainText(account);
  await dialog.getByRole("button", { name: "취소" }).click();
  await page.getByText("기술 정보").click();
  await expect(page.locator(".release-identifiers")).toContainText(account);
});
