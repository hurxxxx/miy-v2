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

async function mock(page: Page, options: { admin?: boolean; english?: boolean; first?: boolean } = {}) {
  await mockSurface(page, "console");
  const dev = row();
  const root = "/api/v1/app-instances/" + id(1);
  const state = {
    dev, prod: options.first ? undefined : row(1, true), extra: [] as Installation[],
    resolutions: [] as unknown[], blocked: false, digest: "a".repeat(64),
    ranInProduction: false, resubmit: false, sharedApi: undefined as SharedApi | undefined,
    accepted: [] as unknown[], plans: [] as unknown[], writes: [] as Record<string, unknown>[],
    corrupt: false, fail: "", preview: "available", revision: 2, schema: 3, loseReply: false,
    job: undefined as RuntimeJob | undefined, missingJob: false, devOffline: false, audience: "selected", groupId: "staff",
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
      id: "admin", name: "관리자", csrf: "fixture", admin: options.admin ?? true,
      preferences: { ...defaultPreferences, locale: options.english ? "en-US" : "ko-KR" },
    }));
    if (path === "/api/v1/runtime/installations") return reply([...installations(), ...state.extra]);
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
    if (path === "/api/v1/users" || path === "/api/v1/groups") return reply([]);
    if (path === root + "/access" || path === "/api/v1/apps/" + dev.appId + "/access") return reply({
      appId: dev.appId, disabled: false, admission: { prod: state.audience, dev: "selected" },
      userGrants: [], groupGrants: options.first ? [] : [{ groupId: state.groupId, environment: "prod", permission: "use" }] });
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
    if (dev.promotionRequest && path === root + "/promotion-requests/" + dev.promotionRequest.id + "/resolve") {
      state.resolutions.push(req.postDataJSON());
      const id = dev.promotionRequest.id;
      dev.promotionRequest = null;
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

const review = (page: Page) => page.getByRole("button", { name: "운영 배포 확인" });
const commit = (page: Page) => page.getByRole("dialog").getByRole("button", { name: "운영 배포 시작" });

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
  await expect(page.getByText("플랫폼 파일 올리기", { exact: true })).toBeVisible();
  await expect(page.locator(".console-breadcrumb .console-scope.is-prod")).toHaveText("운영 영역");
  await expect(page.locator(".console-breadcrumb .is-dev")).toHaveCount(0);
  await expect(page.getByText("새 요청", { exact: true })).toHaveCount(1);
  await expect(page.getByText("승인 유지", { exact: true })).toHaveCount(1);
  await expect(page.getByText("자동 허용", { exact: true })).toHaveCount(1);
  await expect(page.getByText("마이크로 녹음", { exact: true })).toBeVisible();
  await expect(page.getByText("미승인", { exact: true })).toHaveCount(1);
  await expect(page.getByText("요청 종료", { exact: true })).toHaveCount(1);
  await expect(page.getByText(/DB 변경 이력이 다릅니다/)).toBeVisible();
  await snap(page, "review");
  await page.getByRole("link", { name: "운영 배포 목록" }).click();
  await expect(page.getByRole("searchbox", { name: /앱 이름/ })).toHaveValue("ㄱㅁㅅㅊ minji");
  await page.getByRole("link", { name: /구매 신청.*배포 검토/ }).click();
  await review(page).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText(state.dev.releaseId);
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
  await expect(page.getByRole("link", { name: "운영 앱 열기" })).toHaveCount(0);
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
  await expect(panel.getByRole("heading")).toHaveText(["운영 변경 사항", "데이터베이스와 파일", "운영 앱 사용 대상", "플랫폼 권한", "공유 API"]);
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
  await expect(page.getByText("최초 배포", { exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: /개발 앱 열기/ })).toHaveAttribute("href", "https://dev-portal.example.test/a/" + id(1));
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
  await expect(review(page)).toBeEnabled();
  expect(state.accepted).toEqual([{ releaseId: state.dev.releaseId, note: "구매 신청 저장과 회수를 확인했습니다.",
    checks: [{ scope: "신청서 저장", actor: "직원", result: "passed", evidence: "신청서를 작성하고 임시 저장 목록에서 다시 열었습니다." },
      { scope: "타 부서 승인", actor: "부서장", result: "not_run", evidence: "결재자 테스트 계정 준비 중" }] }]);
  expect(state.writes).toHaveLength(0);
  await expect(page.getByText(/별도로 지정한 운영 사용자나 그룹이 없습니다/)).toBeVisible();
  await expect(page.getByText(/새 운영 DB에 앱의 마이그레이션/)).toBeVisible();
  await expect(page.getByText(/미실행 검사가 1건/)).toBeVisible();
  await review(page).click();
  await expect(page.getByRole("dialog")).toContainText("미실행 검사가 1건");
  await commit(page).click();
  await expect(page.getByText("운영 DB 준비 및 변경 적용 중")).toBeVisible();
  expect(state.writes[0].expectedState).toEqual({ target: { appId: state.dev.appId, environment: "prod" }, installation: null, database: null, review: {digest: state.digest, promotionRequestId: null} });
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
  await expect(page.getByRole("button", { name: "검토 링크 복사" })).toBeVisible();
  expect(state.accepted).toHaveLength(1);
  await expect(page.getByRole("link", {name:/운영 배포|배포 검토/})).toHaveCount(0);
  await page.goto(detail);
  await expect(page.getByText("관리자 권한이 필요합니다")).toBeVisible();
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
  await page.getByRole("button", { name: /검토 대기/ }).click();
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
  Object.assign(state.job!, { status: "failed", errorCode: "migration_failed" });
  Object.assign(state.prod!, { desiredState:"stopped", runtimeStatus:"recovery_required", lastOperation: state.job! });
  await expect(page.getByText("최근 운영 배포 실패")).toBeVisible();
  await expect(page.getByText(/DB 변경을 적용하지 못했습니다/)).toBeVisible();
  await snap(page, "recovery");
  await page.getByRole("button", { name: "배포 및 재가동 확인" }).click();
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
  await expect(page.getByText(/Only a summary/)).toHaveCount(2);
  await expect(page.getByText(/version is the same or lower/)).toBeVisible();
  for (const width of [1024, 1280, 1440, 1920]) {
    await page.setViewportSize({ width, height: 810 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth &&
      Array.from(document.querySelectorAll(".release-detail, .release-panel, .release-compare"))
        .every(node => node.scrollWidth <= node.clientWidth + 1))).toBe(true);
  }
  await page.getByRole("button", {name:"Confirm deployment"}).click();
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
  const share = page.getByRole("button", { name: "검토 링크 복사" });
  await share.click();
  const expected = new URL(detail + "?release=" + state.dev.releaseId, page.url()).href;
  await expect(page.locator("html")).toHaveAttribute("data-copied", expected);
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { value: undefined }) && undefined);
  await page.getByRole("button", { name: "링크 복사됨" }).click();
  await expect(page.getByRole("textbox", { name: "검토 링크 복사" })).toHaveValue(expected);
  await page.goto(expected);
  await expect(page.getByText("관리자 권한이 필요합니다")).toBeVisible();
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
  await page.getByRole("link", { name: "운영 사용자 설정" }).click();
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
  await expect(page.getByText(/활성 사용자 모두/)).toBeVisible();
  await review(page).click();
  await expect(page.getByRole("dialog")).toContainText("활성 사용자 모두");
  await page.keyboard.press("Escape");
  expect(state.writes).toHaveLength(0);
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
    await expect(page.getByRole("link", { name: env + " 앱 열기" })).toHaveAttribute("href", base + "/a/" + row.appInstanceId);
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
  await expect(page.getByRole("link", { name: "운영 앱 열기" })).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
});

test("a submitted request shows the missing acceptance and can be returned for changes", async ({ page }) => {
  const { state } = await mock(page);
  state.dev.promotionRequest = {id: id(844), actor: "writer", submittedAt: new Date().toISOString(),
    releaseId: state.dev.releaseId, summary: "입출고 내역 동기화 추가"};
  state.blocked = true;
  await page.goto(list);
  await page.getByRole("button", { name: "배포 신청 1" }).click();
  await expect(page.getByText("신청자 writer")).toBeVisible();
  await page.goto(detail);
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
  await expect(page.getByText(/현재 개발판과 다른 버전의 신청입니다/)).toBeVisible();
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
