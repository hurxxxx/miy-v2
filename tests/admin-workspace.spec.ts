import { test, expect, type Page } from "@playwright/test";
import { browserUser, mockSurface } from "./browser-surface";

const application = { id: "ledger", appKey: "ledger", name: "회계 장부", distribution: "organization" };
const environments = ["dev", "prod"].map(environment => ({
  id: "install-" + environment, releaseId: "release-" + environment, name: application.name, appId: application.id,
  environment, version: "1.0.0", dbStatus: "ready", runtimeStatus: "running", desiredState: "running",
  kind: "docker_app", canManage: true, canOpen: true,
}));
const instance = "c33ef160-0ce4-4e23-8bdd-682a1b44bc34";
const consumerIds = ["6b9a77b1-77bf-459f-80ae-580745633112", "a2dfbf13-4959-4a79-b7a7-cf1069084454"];
const db = "cc8580d1-6590-414a-a2aa-a2e558c98352";
const job = "c531f739-2987-42a9-a568-8ef9e1fea58a";
const snapshot = "a".repeat(64);
const catalog = Array.from({ length: 100 }, (_, index) => ({
  id: "sample-" + index, name: "일반 샘플 " + index, ownerSubject: "owner", disabled: false, distribution: "organization",
}));
const second = { id: "invoice-archive", name: "세금계산서", appKey: "bills", ownerSubject: "jane", disabled: true, distribution: "organization" };

async function workspace(page: Page, admin = true) {
  await mockSurface(page, "console");
  const calls: { path: string; data: Record<string, unknown>; csrf?: string }[] = [];
  const reads: string[] = [];
  const state = {
    blocked: false, mismatch: false, failed: false, invalidPage: false, otherRelease: false, changed: false,
    sameName: false,
    connections: new Map<string, { revision: number; read: boolean; write: boolean }>(),
    agent: { revision: 0, read: false, write: false, canRead: true, canWrite: false },
    owner: "owner-1", status: "archived", job: false, staleSignIn: false,
  };
  await page.route("**/api/**", async route => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname.slice("/api/v1".length);
    const body = request.method() !== "GET" ? request.postDataJSON() : null;
    if (body) calls.push({ path, data: body, csrf: request.headers()["x-miy-csrf"] });
    else reads.push(path);
    const json = (json: unknown, status = 200) => route.fulfill({ status, json });
    if (path === "/me") return json(browserUser(route, { id: "fixture", name: "관리자", admin, csrf: "sample-csrf" }));
    // Core's answer to a console change more than ten minutes after sign-in.
    if (state.staleSignIn && request.method() === "PUT") return json({ error: { code: "reauthentication_required", message: "stale" } }, 403);
    if (path === "/admin/overview") return json({
      pendingRegistrations: 0, pendingApprovals: 1, runtimeIssues: 0,
      approvalExamples: [{ appId: application.id, environment: "prod", name: application.name }],
      runtimeExamples: [], approvalNextCursor: null, runtimeNextCursor: null,
    });
    if (path === "/audit") return json({ entries: [], nextCursor: null });
    if (path === "/runtime/installations") return json(environments);
    if (path === "/apps") {
      const cursor = url.searchParams.get("cursor");
      return cursor ? json({ apps: [catalog[0], second], nextCursor: state.invalidPage ? cursor : null })
        : json({ apps: catalog, nextCursor: "page + 2" });
    }
    if (path === "/app-registrations") return json([]);
    if (path === "/apps/sample-15") return json({ app: catalog[15], installations: [] });
    if (path === "/apps/ledger") return json({ app: application, installations: environments });
    if (path === "/installations/install-prod/agent-access") {
      state.agent = { ...state.agent, revision: state.agent.revision + 1, read: body.read, write: body.write };
      return json({ revision: state.agent.revision });
    }
    if (path === "/installations/install-prod/sharing") {
      const id = body.consumerInstallationId;
      state.connections.set(id, { revision: (state.connections.get(id)?.revision ?? 0) + 1, read: body.read, write: body.write });
      return json({ saved: true });
    }
    if (path.endsWith("/permissions")) {
      const target = environments.find(item => path.includes(item.id))!;
      return json({
        installationId: target.id, releaseId: state.otherRelease ? "old-release" : target.releaseId,
        sharing: target.environment === "prod" ? {
          environment: "prod", appKey: "ledger", appInstanceId: instance, operationCount: 2, agent: state.agent,
          consumers: consumerIds.slice(0, state.sameName ? 2 : 1).map((appInstanceId, index) => {
            const installationId = index ? "other-prod" : "consumer-prod";
            const connection = state.connections.get(installationId) ?? { revision: 0, read: false, write: false };
            return {
              name: "원가 관리", appKey: "cost", owner: "김지원", appInstanceId, installationId, releaseId: index ? "other-2" : "cost-2",
              ...connection, requestRead: true, requestWrite: true, pending: connection.revision === 0,
            };
          }),
        } : null,
        requestedPermissions: ["database", "platform:directory:read"], approvedPermissions: body?.permissions ?? [],
        unreviewedPermissions: body ? [] : ["platform:directory:read"], revision: body ? 2 : 1,
      });
    }
    if (path.endsWith("/file-quota")) return json({ installationId: "install-prod", maxBytes: 1024, usedBytes: 0, maxFiles: 100, usedFiles: 0 });
    const base = "/admin/databases";
    if (path === base) {
      if (state.failed) return json({}, 503);
      return json({
        unclassifiedPhysicalOids: [],
        apps: [{ id: instance, key: "ledger", name: "회계 장부", owner: state.owner }],
        databases: [
          { id: db, appId: instance, appKey: "ledger", environment: "prod", status: state.status },
          ...Array.from({ length: 30 }, (_, i) => ({ id: "other-db-" + i, appId: instance, appKey: "ledger", environment: "dev", status: "installed" })),
        ],
        jobs: state.job ? [{ operation: "purge", state: "succeeded", target: db, id: job }] : [],
      });
    }
    if (path === base + "/preflight") return json({
      ...body, snapshot, canSubmit: !state.blocked, blocker: state.blocked ? "database_in_use" : null,
      details: body.operation === "delete_app" ? { appId: instance, appKey: "ledger", owner: state.owner }
        : { databaseId: db, appId: instance, appKey: "ledger", environment: state.mismatch ? "dev" : "prod", status: state.status },
    });
    if (path === base + "/jobs") {
      if (state.changed) return json({ error: { code: "database_state_changed", message: "changed" } }, 409);
      state.job = true;
      return json({ id: job });
    }
    return json({}, 404);
  });
  return { state, calls, reads };
}

test("administrator starts with pending work and the production scope survives each step", async ({ page }) => {
  const { calls } = await workspace(page);
  await page.goto("/");
  await expect(page).toHaveTitle("MIY Console · 개요");
  const nav = page.locator(".console-sections");
  await expect(nav.getByRole("link", { name: "개요" })).toHaveAttribute("aria-current", "page");
  await expect(page.locator(".overview-queues > div").first()).toHaveClass(/queue-installations/);
  await expect(page.locator(".managed-controls")).toHaveCount(0);
  await page.locator(".overview-metrics button").nth(1).click();
  await expect(page.locator("#queue-installations")).toBeFocused();
  await page.getByRole("link", { name: application.name, exact: true }).click();
  await expect(page).toHaveURL(/\/installations\?environment=prod$/);
  await expect(page.locator(".console-breadcrumb .is-prod")).toHaveText("운영 영역");
  await expect(nav.locator('[aria-current="page"]')).toHaveText("앱·권한");
  await expect(page).toHaveTitle("MIY Console · 앱·권한");
  await expect(page.locator(".admin-installation")).toHaveCount(1);
  await expect(page.locator(".admin-installation")).toContainText("release-prod");
  const all = page.getByRole("button", { name: "모두 승인" });
  await all.click();
  const dialog = page.getByRole("dialog", { name: "운영 권한 변경 확인" });
  for (const detail of [application.name, "release-prod", "사용자·그룹 디렉터리 읽기"]) await expect(dialog).toContainText(detail);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(all).toBeFocused();
  expect(calls).toEqual([]);
  await all.click();
  await dialog.getByRole("button", { name: "운영 권한 저장" }).click();
  await expect.poll(() => calls.length).toBe(1);
  expect(calls[0]).toEqual({ path: "/installations/install-prod/permissions", csrf: "sample-csrf", data: {
    releaseId: "release-prod", expectedRevision: 1, permissions: ["platform:directory:read"],
  } });
  await page.locator(".app-detail-tabs a[href*='/runtime']").click();
  await expect(page).toHaveURL(/\/runtime\?environment=prod$/);
  await expect(page.locator(".admin-installation.is-dev")).toHaveCount(0);
  await page.locator(".app-scope-links .is-dev").click();
  await expect(page.locator(".console-breadcrumb .is-dev")).toBeVisible();
  await expect(page.locator(".admin-installation.is-prod")).toHaveCount(0);
});

test("platform permission controls stay visible and clickable in each environment", async ({ page }) => {
  await workspace(page);
  await page.goto("/admin/apps/ledger/installations");
  const selects = page.locator(".permission-approval-actions button.ui-button-primary");
  await expect(selects).toHaveCount(2);
  for (const width of [1024, 1280, 1366, 1440, 1536, 1920, 1024, 1440]) {
    await page.setViewportSize({ width, height: 800 });
    for (const control of await selects.all()) {
      await control.scrollIntoViewIfNeeded();
      const dimensions = await control.evaluate(el => {
        const bounds = el.getBoundingClientRect();
        const parent = el.closest(".ui-panel")!.getBoundingClientRect();
        const title = el.closest("fieldset")!.querySelector("legend")!.getBoundingClientRect();
        return {
          titleFits: title.left >= parent.left && title.right <= parent.right && title.width > 0,
          fits: bounds.left >= parent.left && bounds.right <= parent.right && bounds.width > 60,
          hits: document.elementFromPoint(bounds.right - 10, bounds.top + bounds.height / 2) === el,
          overflow: document.documentElement.scrollWidth > window.innerWidth,
        };
      });
      expect(dimensions, String(width)).toEqual({ titleFits: true, fits: true, hits: true, overflow: false });
    }
  }
});

test("wrong release never becomes a permission decision", async ({ page }) => {
  const { state, calls } = await workspace(page);
  state.otherRelease = true;
  await page.goto("/admin/apps/ledger/installations?environment=prod");
  await expect(page.locator(".admin-installation .ui-empty-inline")).toBeVisible();
  await expect(page.locator(".permission-approval")).toHaveCount(0);
  expect(calls).toHaveLength(0);
});

test("catalog searches a second cursor by initials, key and owner, deduplicates and resets pages", async ({ page }) => {
  const { reads } = await workspace(page);
  await page.goto("/admin/apps");
  const result = page.locator(".catalog-table tbody tr");
  await expect(result).toHaveCount(15);
  expect(reads.filter(path => path === "/apps")).toHaveLength(2);
  await page.getByRole("button", { name: "다음 페이지" }).click();
  await expect(result.first()).toContainText("샘플 15");
  await expect(page.locator("[data-page-start]")).toBeFocused();
  await result.first().getByRole("link", { name: "설치 및 릴리스" }).click();
  await page.locator(".app-scope-links .is-prod").click();
  await page.locator(".app-detail-back").click();
  await expect(result.first()).toContainText("샘플 15");
  await expect(page).toHaveURL(/appPage=2$/);
  const search = page.getByRole("searchbox");
  await search.fill("ㅅㄱㄱㅅㅅ bills JANE");
  await expect(result).toHaveCount(1);
  await expect(result.first()).toContainText(second.name);
  await page.reload();
  await expect(search).toHaveValue("ㅅㄱㄱㅅㅅ bills JANE");
  await expect(result.first()).toContainText(second.name);
  await expect(page.locator(".console-result-count")).toHaveText("1 / 101개");
  await page.getByLabel("회사 사용").selectOption("allowed");
  await expect(result).toHaveCount(0);
  await page.getByRole("button", { name: "조건 초기화" }).click();
  await expect(result.first()).toContainText("샘플 0");
  await expect(page.locator(".console-result-count")).toHaveText("101 / 101개");
});

test("a repeated catalog cursor cannot hang or be shown as complete", async ({ page }) => {
  const { state, reads } = await workspace(page);
  state.invalidPage = true;
  await page.goto("/admin/apps");
  await expect(page.getByText("앱 목록을 불러오지 못했습니다.")).toBeVisible();
  await expect(page.locator(".catalog-table")).toHaveCount(0);
  expect(reads.filter(path => path === "/apps")).toHaveLength(2);
});

test("regular users retain their workspace and never request administrator data", async ({ page }) => {
  const { reads, calls } = await workspace(page, false);
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "내가 관리하는 앱" })).toBeVisible();
  await expect(page.locator(".console-sections")).toHaveCount(0);
  await page.goto("/admin/databases");
  await expect(page.getByRole("heading", { name: "관리자 권한이 필요합니다" })).toBeVisible();
  await expect(page.locator(".db-view")).toHaveCount(0);
  expect(reads.filter(path => path.startsWith("/admin/") || path === "/audit")).toEqual([]);
  expect(calls).toEqual([]);
});

async function openDatabase(page: Page) {
  await page.goto("/admin/databases");
  const first = page.locator(".db-open").first();
  await first.click();
  await expect(page.locator(".db-close")).toBeFocused();
  return first;
}

test("database list exposes details only for the selection and clears details when paging or filtering", async ({ page }) => {
  const { calls } = await workspace(page);
  const first = await openDatabase(page);
  const details = page.locator("#db-inspector");
  await expect(details).toContainText(db);
  await page.keyboard.press("Escape");
  await expect(first).toBeFocused();
  await expect(details).toHaveCount(0);
  await first.click();
  await page.getByRole("button", { name: "다음 페이지" }).click();
  await expect(details).toHaveCount(0);
  await page.getByRole("button", { name: "이전 페이지" }).click();
  await expect(details).toHaveCount(0);
  await first.click();
  await page.locator(".db-view select").first().selectOption("prod");
  await expect(details).toHaveCount(0);
  await expect(page.locator(".db-open")).toHaveCount(1);
  await page.getByRole("searchbox").fill("ㅎㄱ owner-1");
  await expect(page.locator(".db-table")).toContainText("회계 장부");
  await expect(page.locator(".db-danger")).toHaveCount(0);
  expect(calls).toEqual([]);
});

test("database preview refuses blocked, wrong-environment, changed inventory and failed refresh", async ({ page }) => {
  const { state, calls } = await workspace(page);
  await openDatabase(page);
  const verify = page.getByRole("button", { name: "복원 검증", exact: true });
  const dialog = page.getByRole("dialog");
  state.blocked = true;
  await verify.click();
  await expect(dialog).toContainText("사용 중인 DB 연결이 있습니다.");
  await expect(dialog).toContainText("온라인 백업");
  await expect(dialog.locator('[type="submit"]')).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(verify).toBeFocused();
  state.blocked = false;
  state.mismatch = true;
  await verify.click();
  await expect(dialog).toContainText("작업 대상이 변경되었습니다.");
  await expect(dialog.locator('[type="submit"]')).toHaveCount(0);
  await page.keyboard.press("Escape");
  state.mismatch = false;
  await verify.click();
  await dialog.getByLabel("작업 사유").fill("보관본 점검");
  await expect(dialog.locator('[type="submit"]')).toBeEnabled();
  state.owner = "owner-2";
  await expect(dialog.locator('[type="submit"]')).toHaveCount(0);
  await page.keyboard.press("Escape");
  state.failed = true;
  await page.getByRole("button", { name: "새로고침" }).click();
  await expect(verify).toBeDisabled();
  expect(calls.map(c => c.path)).toEqual(Array(3).fill("/admin/databases/preflight"));
});

test("purge requires an exact ID and a nonblank reason, submits once and opens the job", async ({ page }) => {
  const { calls } = await workspace(page);
  await openDatabase(page);
  const trigger = page.getByRole("button", { name: "실물 DB 삭제", exact: true });
  await expect(trigger).toBeHidden();
  await page.locator(".db-danger summary").click();
  expect(calls).toEqual([]);
  await trigger.click();
  const dialog = page.getByRole("dialog");
  const action = dialog.getByRole("button", { name: "실물 DB 삭제 접수" });
  await expect(dialog).toContainText(db);
  await expect(dialog).toContainText("운영");
  await dialog.getByLabel(/대상 UUID/).fill(instance);
  await dialog.getByLabel("작업 사유").fill("확인");
  await expect(action).toBeDisabled();
  await dialog.getByLabel("작업 사유").fill("   ");
  await dialog.getByLabel(/대상 UUID/).fill(db);
  await expect(action).toBeDisabled();
  await dialog.getByLabel("작업 사유").fill("  보관 완료  ");
  expect(calls).toEqual([{ path: "/admin/databases/preflight", data: { target: db, operation: "purge" }, csrf: "sample-csrf" }]);
  await action.click();
  await expect(page.getByRole("button", { name: "작업 상태 보기" })).toBeVisible();
  expect(calls).toHaveLength(2);
  expect(calls[1]).toEqual({ path: "/admin/databases/jobs", csrf: "sample-csrf", data: {
    target: db, operation: "purge", snapshot, requestId: expect.stringMatching(/^[a-f0-9-]{36}$/), confirmed: true, reason: "보관 완료",
  } });
  await page.getByRole("button", { name: "작업 상태 보기" }).click();
  await page.locator(".db-open").click();
  await expect(page.locator("#db-inspector")).toContainText(job);
  await expect(page.locator("#db-inspector")).toContainText(db);
  await expect(page.locator(".db-danger")).toHaveCount(0);
});

test("app deletion has a separate owner and UUID confirmation, and refuses a stale server result", async ({ page }) => {
  const { calls, state } = await workspace(page);
  state.changed = true;
  await page.goto("/admin/databases");
  await page.getByRole("button", { name: /^등록된 앱/ }).click();
  await page.locator(".db-open").click();
  await page.locator(".db-danger summary").click();
  await page.getByRole("button", { name: "앱 완전 삭제", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("owner-1");
  const action = dialog.getByRole("button", { name: "앱 완전 삭제 접수" });
  await dialog.getByLabel("작업 사유").fill("삭제 검토");
  await dialog.getByLabel(/대상 UUID/).fill(instance);
  await action.click();
  await expect(dialog).toContainText("상태가 변경되었습니다.");
  await expect(action).toHaveCount(0);
  expect(calls.map(c => c.data.operation)).toEqual(["delete_app", "delete_app"]);
  expect(calls.map(c => c.data.target)).toEqual([instance, instance]);
});

test("the administrator can reach restore tools by keyboard without executing any action", async ({ page }) => {
  const { calls } = await workspace(page);
  await page.goto("/");
  await page.locator(".portal-search-trigger").focus();
  await page.keyboard.press("Control+k");
  const menu = page.getByRole("dialog");
  await menu.locator("input").fill("복원");
  await expect(menu.getByText("데이터베이스")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/admin\/databases$/);
  await expect(page).toHaveTitle("MIY Console · 데이터베이스");
  await expect(page.locator(".db-open").first()).toBeVisible();
  await expect(page.locator(".db-danger")).toHaveCount(0);
  expect(calls).toEqual([]);
});

test("audit dates reject a reversed interval and reset all search conditions", async ({ page }) => {
  const { reads } = await workspace(page);
  await page.route("**/api/v1/users", route => route.fulfill({ json: [] }));
  await page.goto("/admin/audit");
  const form = page.locator("main form");
  await expect.poll(() => reads.filter(p => p === "/audit").length).toBe(1);
  await form.locator('[name="action"]').selectOption("database.");
  await form.locator('[name="from"]').fill("2026-11-02");
  await form.locator('[name="to"]').fill("2026-11-01");
  await form.locator('[type="submit"]').click();
  await expect(page.getByRole("alert")).toContainText("날짜를 다시 선택");
  expect(reads.filter(p => p === "/audit")).toHaveLength(1);
  await form.getByRole("button", { name: "조건 초기화" }).click();
  await expect(form.locator('[name="action"]')).toHaveValue("");
  await expect(form.locator('[name="from"]')).toHaveValue("");
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect.poll(() => reads.filter(p => p === "/audit").length).toBe(2);
});

test("sharing distinguishes registrations with identical names, keys and owner names", async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 812 });
  const { calls, state } = await workspace(page);
  state.sameName = true;
  await page.goto("/admin/apps/ledger/installations?environment=prod");
  const rows = page.getByRole("group", { name: "원가 관리" });
  await expect(rows).toHaveCount(2);
  const selected = rows.filter({ hasText: consumerIds[1] });
  await expect(selected).toBeVisible();
  expect(await selected.evaluate(row => row.scrollWidth <= row.clientWidth)).toBe(true);
  await selected.getByLabel("조회").check();
  await selected.getByRole("button", { name: "적용" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText(instance);
  await expect(dialog).toContainText(consumerIds[1]);
  await expect(dialog).not.toContainText(consumerIds[0]);
  await dialog.getByRole("button", { name: "적용" }).click();
  await expect(selected).not.toContainText("검토 대기");
  await expect(rows.filter({ hasText: consumerIds[0] })).toContainText("검토 대기");
  expect(calls.map(call => call.data)).toEqual([{
    providerReleaseId: "release-prod", consumerInstallationId: "other-prod", consumerReleaseId: "other-2",
    expectedRevision: 0, read: true, write: false,
  }]);
});

test("the provider can decline, grant only reads and revoke in one environment", async ({ page }) => {
  const { calls } = await workspace(page);
  await page.goto("/");
  await page.getByRole("link", { name: application.name, exact: true }).click();
  const area = page.getByRole("group", { name: "이 앱의 데이터를 쓰는 곳" });
  const row = area.getByRole("group", { name: "원가 관리" });
  await expect(row).toContainText("김지원");
  await row.getByRole("button", { name: "거절" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("운영");
  await expect(dialog).toContainText("원가 관리");
  await page.keyboard.press("Escape");
  expect(calls).toEqual([]);
  await row.getByRole("button", { name: "거절" }).click();
  await dialog.getByRole("button", { name: "거절" }).click();
  await expect(row).not.toContainText("검토 대기");
  await row.getByLabel("조회").check();
  await row.getByRole("button", { name: "적용" }).click();
  await expect(dialog).toContainText("조회");
  await dialog.getByRole("button", { name: "적용" }).click();
  await expect(row.getByRole("button")).toBeDisabled();
  await expect(row.getByLabel("변경")).not.toBeChecked();
  await row.getByLabel("조회").uncheck();
  await row.getByRole("button", { name: "회수" }).click();
  await dialog.getByRole("button", { name: "회수" }).click();
  await expect.poll(() => calls.length).toBe(3);
  expect(calls).toEqual([false,true,false].map((read, expectedRevision) => ({
    path: "/installations/install-prod/sharing", csrf: "sample-csrf",
    data: { providerReleaseId: "release-prod", consumerInstallationId: "consumer-prod",
      consumerReleaseId: "cost-2", expectedRevision, read, write: false },
  })));
});

test("a change long after signing in offers to sign in again and returns to the same page", async ({ page }) => {
  const { state, calls } = await workspace(page);
  await page.route("**/auth/login?prompt=login", route => route.fulfill({ contentType: "text/html", body: "sign-in page" }));
  const path = "/admin/apps/ledger/installations?environment=prod";
  await page.goto(path);
  const row = page.getByRole("group", { name: "원가 관리" });
  const dialog = page.getByRole("dialog");
  state.staleSignIn = true;
  await row.getByLabel("조회").check();
  await row.getByRole("button", { name: "적용" }).click();
  await dialog.getByRole("button", { name: "적용" }).click();
  await expect(dialog).toContainText("다시 로그인해 주세요");
  await expect(dialog).toContainText("변경 내용은 저장되지 않았습니다");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(page).toHaveURL(path);
  // Platform permissions, users, groups and promotion share the same request.
  await page.getByRole("button", { name: "선택한 대로 저장" }).first().click();
  await dialog.getByRole("button", { name: "운영 권한 저장" }).click();
  await dialog.getByRole("button", { name: "다시 로그인" }).click();
  await expect(page).toHaveURL("/auth/login?prompt=login");
  expect(await page.evaluate(() => sessionStorage.getItem("miy.returnTo"))).toBe(path);
  // The identity provider returns through the console root. Neither failed save
  // may be replayed under the new session without another explicit action.
  state.staleSignIn = false;
  await page.goto("/");
  await expect(page).toHaveURL(path);
  await expect(row.getByLabel("조회")).not.toBeChecked();
  expect(await page.evaluate(() => sessionStorage.getItem("miy.returnTo"))).toBeNull();
  expect(calls.map(call => call.path)).toEqual(["/installations/install-prod/sharing", "/installations/install-prod/permissions"]);
});

test("approval screens say that decisions carry over to later releases", async ({ page }) => {
  await workspace(page);
  await page.goto("/admin/apps/ledger/installations?environment=prod");
  await expect(page.getByText("이 환경에서 계속 요청하는 권한은 다음 배포에도 적용됩니다.")).toBeVisible();
  await expect(page.getByRole("group", { name: "이 앱의 데이터를 쓰는 곳" }))
    .toContainText("다음 배포 후에도 유지되고 나중에 추가되는 API에도 적용됩니다.");
});

test("personal agent approval is independent of consuming applications", async ({ page }) => {
  const { calls } = await workspace(page);
  await page.goto("/admin/apps/ledger/installations?environment=prod");
  const row = page.getByRole("group", { name: "개인 업무 에이전트 및 API" });
  await expect(row).toBeVisible();
  await expect(row.getByLabel("변경")).toHaveCount(0);
  await row.getByLabel("조회").check();
  await row.getByRole("button", { name: "적용" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("운영");
  await expect(dialog).toContainText("ledger");
  await page.keyboard.press("Escape");
  expect(calls).toHaveLength(0);
  await row.getByRole("button", { name: "적용" }).click();
  await dialog.getByRole("button", { name: "적용" }).click();
  await expect(row.getByRole("button")).toBeDisabled();
  await expect(row.getByLabel("조회")).toBeChecked();
  await expect(page.getByRole("group", { name: "원가 관리" }).getByLabel("조회")).not.toBeChecked();
  await row.getByLabel("조회").uncheck();
  await row.getByRole("button", { name: "회수" }).click();
  await dialog.getByRole("button", { name: "회수" }).click();
  await expect.poll(() => calls.length).toBe(2);
  expect(calls.map(c => c.data)).toEqual([true, false].map((read, expectedRevision) => ({
    read, write: false, releaseId: "release-prod", expectedRevision,
  })));
  expect(calls.every(c => c.path === "/installations/install-prod/agent-access")).toBeTruthy();
});

test("remote changes require personal read access, explicit approval and a preview-capable release", async ({ page }) => {
  const { state, calls } = await workspace(page);
  state.agent.canWrite = true;
  await page.goto("/admin/apps/ledger/installations?environment=prod");
  const row = page.getByRole("group", { name: "개인 업무 에이전트 및 API" });
  const write = row.getByLabel("변경");
  const dialog = page.getByRole("dialog");
  await expect(write).toBeDisabled();
  await row.getByLabel("조회").check();
  await expect(write).not.toBeChecked();
  await write.check();
  await row.getByRole("button", { name: "적용" }).click();
  await expect(dialog).toContainText("조회 및 변경");
  await expect(dialog).toContainText("검증된 원격 MCP");
  await expect(dialog).toContainText("운영");
  await dialog.getByRole("button", { name: "적용" }).click();
  await expect(row.getByRole("button")).toBeDisabled();
  await expect(write).toBeChecked();
  await row.getByLabel("조회").uncheck();
  await expect(write).not.toBeChecked();
  await expect(write).toBeDisabled();
  await row.getByRole("button", { name: "회수" }).click();
  await dialog.getByRole("button", { name: "회수" }).click();
  await expect.poll(() => calls.length).toBe(2);
  expect(calls.map(c => c.data)).toEqual([true, false].map((read, expectedRevision) => ({
    read, write: read, releaseId: "release-prod", expectedRevision,
  })));
});
