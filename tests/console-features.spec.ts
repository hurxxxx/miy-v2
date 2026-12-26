import { browserUser, defaultPreferences, mockSurface } from "./browser-surface";
import { test, expect, type Page } from "@playwright/test";
import { readFile } from "node:fs/promises";
import { mockAdminUserPage } from "./admin-users-fixture";

// Console additions of the common features work (P1): user search, filter and
// CSV export, release permission approval, and the console in English. The
// requests are mocked; Core authorization is covered by its own regression.
const accounts = [
  { id: "admin", name: "관리자", admin: true, canDevelop: false, enabled: true, primaryGroupId: "division" },
  { id: "alice", name: "앨리스", admin: false, canDevelop: true, enabled: true, primaryGroupId: "team" },
  { id: "bob", name: "=SUM(1)", admin: false, canDevelop: false, enabled: false, primaryGroupId: null },
];
const organizations = [
  { id: "division", name: "본부", source: "hr" as const, parentId: null, active: true, members: 1 },
  { id: "team", name: "개발팀", source: "hr" as const, parentId: "division", active: true, members: 1 },
];
const installation = {
  id: "ledger-dev",
  appId: "ledger",
  name: "장부",
  environment: "dev",
  releaseId: "50000000-0000-4000-8000-000000000031",
  version: "1.2.0",
  dbStatus: "ready",
  runtimeStatus: "running",
  desiredState: "running",
  kind: "docker_app",
  canManage: false,
  canOpen: true,
  ui: { entry: "/unused-manifest.json", export: "./AppRoot", contractVersion: "miy.ui/v1alpha1" },
};

const connectionApps = [
  { appKey: "inventory", name: "재고", ownerName: "앨리스", ownerSubject: "alice", appInstanceId: "4fc1ca18-c3d3-438c-b155-4b34d10df750" },
  { appKey: "inventory", name: "재고", ownerName: "민수", ownerSubject: "minsu", appInstanceId: "41b5a74e-a096-4407-8df2-77de5a99aa19" },
];

async function open(page: Page, options: { devices?: boolean; connection?: boolean; stewards?: boolean; locale?: string; conflict?: boolean; inherited?: boolean; path?: string; extraUsers?: number; pagedOverview?: boolean } = {}) {
  await mockSurface(page, "console");
  const puts: unknown[] = [];
  const switches: { user: string; body: unknown; csrf: string | null }[] = [];
  const quotas: { method: string; body: unknown; csrf: string | null }[] = [];
  const directoryQueries: URLSearchParams[] = [];
  const rows = accounts.concat(Array.from({ length: options.extraUsers ?? 0 }, (_, index) => ({
    id: `employee-${index}`, name: `직원 ${index}`, admin: false, canDevelop: false, enabled: true, primaryGroupId: null,
  })));
  let quota = { installationId: installation.id, custom: false, maxBytes: 21474836480, maxFiles: 100000, usedBytes: 1073741824, usedFiles: 12 };
  let approval = {
    installationId: installation.id,
    releaseId: installation.releaseId,
    requestedPermissions: ["database", "platform:directory:read", "platform:files:read"],
    automaticPermissions: options.devices ? ["frame:microphone", "frame:camera"] : [],
    approvedPermissions: options.inherited ? ["platform:directory:read"] : [],
    unreviewedPermissions: options.inherited ? ["platform:files:read"] : ["platform:directory:read", "platform:files:read"],
    revision: options.inherited ? 1 : 0,
    approvedAt: null as string | null,
    connectionTargets: {} as Record<string, string>,
    connectionCandidates: options.connection ? connectionApps : [],
  };
  const nominations: unknown[] = [];
  let assignment: { id: string; subjectName: string; subjectId: string; status: string; enabled: boolean; reason: string | null } | null = null;
  approval.requestedPermissions.push(...approval.automaticPermissions);
  if (options.connection) approval.requestedPermissions.push("app:inventory:read");
  if (options.stewards) {
    approval.requestedPermissions.push("platform:stewards:claim");
    approval.approvedPermissions.push("platform:stewards:claim");
  }
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname;
    if (path === "/api/v1/me")
      return route.fulfill({
        json: browserUser(route, {
          id: "admin", name: "관리자", admin: true, csrf: "console-csrf",
          preferences: { ...defaultPreferences, locale: options.locale ?? "ko-KR" },
        }),
      });
    if (options.stewards && path === `/api/v1/installations/${installation.id}/steward-assignment`) {
      if (request.method() === "PUT") {
        const body = request.postDataJSON();
        nominations.push(body);
        assignment = { id: "first", subjectName: "앨리스", subjectId: body.subjectId, enabled: true, status: "pending", reason: body.reason };
        return route.fulfill({ json: { id: "first" } });
      }
      return route.fulfill({ json: { approved: true, assignment } });
    }
    if (path === `/api/v1/installations/${installation.id}/permissions`) {
      if (request.method() === "PUT") {
        const body = request.postDataJSON() as { permissions: string[]; expectedRevision: number; connectionTargets?: Record<string, string> };
        puts.push({ body, csrf: request.headers()["x-miy-csrf"] });
        if (options.conflict && puts.length === 1) {
          // Another admin saved a partial approval while this page was open.
          approval = { ...approval, revision: 3, approvedPermissions: ["platform:directory:read"],
            unreviewedPermissions: [], approvedAt: new Date().toISOString() };
          return route.fulfill({ status: 409, json: { error: { code: "permission_revision_changed" } } });
        }
        approval = { ...approval, automaticPermissions: [], connectionTargets: body.connectionTargets ?? {}, approvedPermissions: body.permissions, unreviewedPermissions: [], revision: body.expectedRevision + 1, approvedAt: new Date().toISOString() };
      }
      return route.fulfill({ json: approval });
    }
    if (path === "/api/v1/admin/overview" && options.pagedOverview) {
      const items = Array.from({ length: 6 }, (_, index) => ({
        appId: `task-${index + 1}`, name: `업무 ${index + 1}`, environment: "dev",
      }));
      const approvalsAfter = url.searchParams.get("approvalCursor") === "approvals-after-five";
      const runtimeAfter = url.searchParams.get("runtimeCursor") === "runtime-after-five";
      return route.fulfill({ json: {
        pendingRegistrations: 0, pendingApprovals: 6, runtimeIssues: 6,
        approvalExamples: approvalsAfter ? items.slice(5) : items.slice(0, 5),
        runtimeExamples: (runtimeAfter ? items.slice(5) : items.slice(0, 5)).map((item) => ({ ...item, issue: "failed" })),
        approvalNextCursor: approvalsAfter ? null : "approvals-after-five",
        runtimeNextCursor: runtimeAfter ? null : "runtime-after-five",
      } });
    }
    const reply: Record<string, unknown> = {
      "/api/v1/installations": [],
      "/api/v1/runtime/installations": [installation],
      "/api/v1/app-registrations": [],
      "/api/v1/account-links": { available: true, links: [] },
      "/api/v1/users": accounts,
      "/api/v1/groups": organizations,
      "/api/v1/apps": { apps: [], nextCursor: null },
      "/api/v1/apps/ledger": { app: { id: "ledger", name: "장부", distribution: "organization", disabled: false }, installations: [installation] },
      "/api/v1/admin/overview": {
        pendingRegistrations: 0, pendingApprovals: approval.revision ? 0 : 1, runtimeIssues: 0,
        approvalExamples: approval.revision ? [] : [{ appId: "ledger", name: "장부", environment: "dev" }],
        runtimeExamples: [], approvalNextCursor: null, runtimeNextCursor: null,
      },
      "/api/v1/audit": { entries: [], nextCursor: null },
      "/api/v1/support/reports": { entries: [], nextCursor: null },
    };
    if (path === "/api/v1/users/directory") {
      directoryQueries.push(url.searchParams);
      return route.fulfill({ json: mockAdminUserPage(rows, organizations, url.searchParams) });
    }
    if (path === `/api/v1/installations/${installation.id}/file-quota`) {
      if (request.method() === "PUT") {
        const body = request.postDataJSON() as { maxBytes: number; maxFiles: number };
        quotas.push({ method: "PUT", body, csrf: request.headers()["x-miy-csrf"] ?? null });
        quota = { ...quota, custom: true, ...body };
      } else if (request.method() === "DELETE") {
        quotas.push({ method: "DELETE", body: null, csrf: request.headers()["x-miy-csrf"] ?? null });
        quota = { ...quota, custom: false, maxBytes: 21474836480, maxFiles: 100000 };
      }
      return route.fulfill({ json: quota });
    }
    const switchStart = path.match(/^\/api\/v1\/users\/([^/]+)\/sign-in-as$/);
    if (switchStart && request.method() === "POST") {
      switches.push({ user: decodeURIComponent(switchStart[1]!), body: request.postDataJSON(), csrf: request.headers()["x-miy-csrf"] ?? null });
      const portal = (request.postDataJSON() as { environment: string }).environment === "dev" ? "https://dev.example.test" : "https://portal.example.test";
      return route.fulfill({ json: { url: `${portal}/switch-user#one-time-code`, expiresAt: new Date(Date.now() + 60000).toISOString() } });
    }
    if (path in reply) return route.fulfill({ json: reply[path] });
    await route.fulfill({ status: 404, json: { error: { code: "not_found" } } });
  });
  await page.goto(options.path ?? "/admin");
  return { puts, switches, quotas, directoryQueries, nominations };
}
const usersPanel = (page: Page) =>
  page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "사용자 계정", exact: true }) });

test("user search and filter narrow the account list", async ({ page }) => {
  const { directoryQueries } = await open(page, { path: "/admin/users" });
  const panel = usersPanel(page);
  await expect(panel.locator(".user-account")).toHaveCount(3);
  await panel.getByLabel("사용자 검색").fill("앨리");
  await panel.getByRole("button", { name: "검색", exact: true }).click();
  await expect(panel.locator(".user-account")).toHaveCount(1);
  await expect(panel.getByText("1페이지 · 1명")).toBeVisible();
  expect(directoryQueries.at(-1)?.get("q")).toBe("앨리");
  expect(new URL(page.url()).searchParams.get("q")).toBe("앨리");
  await panel.getByLabel("사용자 검색").fill("");
  await panel.getByRole("button", { name: "검색", exact: true }).click();
  await panel.getByLabel("계정 상태").selectOption("disabled");
  await expect(panel.locator(".user-account")).toHaveCount(1);
  await expect(panel.locator(".user-account strong")).toHaveText("=SUM(1)");
  await panel.getByLabel("계정 상태").selectOption("");
  await panel.getByLabel("사용자 역할").selectOption("admin");
  await expect(panel.locator(".user-account strong")).toHaveText("관리자");
  expect(directoryQueries.at(-1)?.get("role")).toBe("admin");
});

test("CSV export writes the shown accounts, quoted and safe for spreadsheets", async ({ page }) => {
  await open(page, { path: "/admin/users" });
  const panel = usersPanel(page);
  const [download] = await Promise.all([page.waitForEvent("download"), panel.getByRole("button", { name: "검색 결과 CSV" }).click()]);
  expect(download.suggestedFilename()).toBe("miy-사용자.csv");
  const text = await readFile((await download.path())!, "utf8");
  expect(text).toBe(
    "﻿" +
      ['"id","name","admin","canDevelop","enabled","primaryGroupId","primaryGroupName"', '"admin","관리자","true","false","true","division","본부"', '"alice","앨리스","false","true","true","team","개발팀"', `"bob","'=SUM(1)","false","false","false","",""`].join("\r\n") +
      "\r\n",
  );
});

test("user directory pages on the server and shares organization filters in its URL", async ({ page }) => {
  const { directoryQueries } = await open(page, { path: "/admin/users", extraUsers: 24 });
  const panel = usersPanel(page);
  await expect(panel.locator(".user-account")).toHaveCount(25);
  await panel.getByRole("button", { name: "다음 페이지" }).click();
  await expect(panel.locator(".user-account")).toHaveCount(2);
  expect(directoryQueries.at(-1)?.get("cursor")).toBe("25");
  await panel.getByRole("button", { name: "이전 페이지" }).click();
  await expect(panel.locator(".user-account")).toHaveCount(25);

  await page.getByRole("button", { name: "본부", exact: true }).click();
  await expect(panel.locator(".user-account strong")).toHaveText("관리자");
  await page.getByLabel("하위 조직의 사용자도 표시").check();
  await expect(panel.locator(".user-account strong")).toHaveText(["관리자", "앨리스"]);
  expect(directoryQueries.at(-1)?.get("descendants")).toBe("true");
  await page.reload();
  await expect(panel.locator(".user-account strong")).toHaveText(["관리자", "앨리스"]);
  await expect(page.getByLabel("하위 조직의 사용자도 표시")).toBeChecked();
  await page.getByRole("button", { name: "미소속", exact: true }).click();
  await expect(panel.locator(".user-account")).toHaveCount(25);
  expect(directoryQueries.at(-1)?.get("organization")).toBe("unassigned");
  expect(directoryQueries.at(-1)?.get("descendants")).toBeNull();
  await page.goBack();
  await expect(panel.locator(".user-account strong")).toHaveText(["관리자", "앨리스"]);
});

test("CSV export walks all server pages for the active filters", async ({ page }) => {
  const { directoryQueries } = await open(page, { path: "/admin/users?q=직원", extraUsers: 203 });
  const panel = usersPanel(page);
  await expect(panel.locator(".user-account")).toHaveCount(25);
  const [download] = await Promise.all([page.waitForEvent("download"), panel.getByRole("button", { name: "검색 결과 CSV" }).click()]);
  const csv = await readFile((await download.path())!, "utf8");
  expect(csv.trimEnd().split("\r\n")).toHaveLength(204);
  expect(csv).toContain('"employee-202","직원 202"');
  expect(csv).not.toContain('"alice"');
  const exportQueries = directoryQueries.filter((query) => query.get("limit") === "200");
  expect(exportQueries.map((query) => [query.get("q"), query.get("cursor")])).toEqual([["직원", null], ["직원", "200"]]);
});

test("an installation steward is nominated by name with the policy and recovery reason visible", async ({ page }) => {
  const { nominations } = await open(page, { stewards: true, path: "/admin/apps/ledger/installations" });
  await expect(page.getByText(/지정된 사람이 자기 계정으로/)).toBeVisible();
  await page.getByRole("combobox", { name: "지정할 사용자" }).fill("앨리");
  await page.getByRole("option", { name: /앨리스/ }).click();
  await page.getByRole("button", { name: "최초 책임자 지정" }).click();
  await expect(page.getByText("앨리스 님의 수락을 기다리고 있습니다.")).toBeVisible();
  expect(nominations).toEqual([{ subjectId: "alice", expectedAssignmentId: null, reason: null }]);
  await expect(page.getByLabel("복구·정정 사유")).toBeVisible();
  await expect(page.getByRole("button", { name: "책임자 재지정 요청" })).toBeDisabled();
});

test("an unpublished official app explains why it cannot be installed", async ({ page }) => {
  await open(page);
  await page.route("**/api/v1/apps/board", (route) => route.fulfill({ json: {
    app: { id: "board", name: "게시판", distribution: "optional_official" }, installations: [],
  } }));
  await page.route("**/api/v1/admin/apps/board/official-release", (route) => route.fulfill({ json: {
    version: null, imageId: null, canDeploy: true, canPromote: true,
  } }));
  await page.goto("/admin/apps/board/installations");
  await expect(page.getByText("아직 게시된 버전이 없습니다.")).toBeVisible();
  await expect(page.getByRole("button", { name: /테스트 환경에 .* 설치/ })).toHaveCount(0);
});

for (const previous of [null, "0.1.0"]) {
  test(`an official ${previous ? "update" : "install"} submits the pinned build to test`, async ({ page }) => {
    await open(page);
    const imageId = "sha256:" + "a".repeat(64);
    await page.route("**/api/v1/apps/board", (route) => route.fulfill({ json: {
      app: { id: "board", name: "게시판", distribution: "optional_official" },
      installations: previous ? [{ ...installation, appId: "board", version: previous }] : [],
    } }));
    await page.route("**/api/v1/admin/apps/board/official-release", (route) => route.fulfill({ json: {
      version: "0.1.1", imageId, canDeploy: true, canPromote: true,
    } }));
    const expectedState = { generation: 9 };
    const submissions: unknown[] = [];
    await page.route("**/api/v1/apps/board/runtime/preflight", (route) => {
      expect(route.request().postDataJSON()).toEqual({ target: { appId: "board", environment: "dev" }, action: "deploy", imageId });
      return route.fulfill({ json: { canSubmit: true, expectedState } });
    });
    await page.route("**/api/v1/apps/board/runtime", (route) => {
      submissions.push(route.request().postDataJSON());
      return route.fulfill({ json: { id: "deployment" } });
    });
    await page.route("**/api/v1/runtime/jobs/deployment", (route) => route.fulfill({ json: { status: "succeeded" } }));
    await page.goto("/admin/apps/board/installations?environment=dev");
    await page.getByRole("button", { name: previous ? "테스트 환경을 0.1.1으로 업데이트" : "테스트 환경에 0.1.1 설치" }).click();
    await expect.poll(() => submissions).toEqual([expect.objectContaining({ action: "deploy", environment: "dev", imageId, expectedState })]);
  });
}

test("an official app installed only in dev shows promotion in prod and preserves the selected tab environment", async ({ page }) => {
  await open(page);
  const id = "85e6260d-5371-4fc3-a3a6-76cae5af6299";
  const app = { id: "board", appKey: "board", appInstanceId: id, name: "게시판", distribution: "default_official", disabled: false };
  const dev = { ...installation, appId: "board", environment: "dev", runtimeStatus: "running" };
  await page.route(`**/api/v1/app-instances/${id}`, (route) =>
    route.fulfill({ json: { app, installations: [dev] } }));
  await page.route("**/api/v1/admin/apps/board/official-release", (route) => route.fulfill({ json: {
    version: dev.version, imageId: "sha256:" + "1".repeat(64), canDeploy: true, canPromote: true,
  } }));
  await page.goto(`/admin/apps/${id}/installations?environment=prod`);
  await expect(page.getByRole("heading", { name: "운영 환경 공식 릴리스" })).toBeVisible();
  await expect(page.getByText(/검증 결과를 기록하면/)).toBeVisible();
  await expect(page.getByRole("button", { name: /운영에 반영/ })).toHaveCount(0);
  await expect(page.getByRole("link", { name: "실행 및 저장소", exact: true })).toHaveAttribute("href", /environment=prod$/);
  await page.getByRole("link", { name: "테스트 환경 설치 및 릴리스 보기" }).click();
  await expect(page).toHaveURL(/environment=dev$/);
  await expect(page.getByText(dev.releaseId, { exact: true })).toBeVisible();
});

test("promoting an official release confirms the accepted dev UUID before submission", async ({ page }) => {
  await open(page);
  const dev = { ...installation, appId: "board", acceptance: { structured: true } };
  await page.route("**/api/v1/apps/board", (route) => route.fulfill({ json: {
    app: { id: "board", name: "게시판", distribution: "optional_official" }, installations: [dev],
  } }));
  await page.route("**/api/v1/admin/apps/board/official-release", (route) => route.fulfill({ json: {
    version: dev.version, imageId: "sha256:" + "1".repeat(64), canDeploy: true, canPromote: true,
  } }));
  const expectedState = { generation: 11 };
  await page.route("**/api/v1/apps/board/runtime/preflight", (route) => {
    expect(route.request().postDataJSON()).toEqual({ target: { appId: "board", environment: "prod" }, action: "promote", releaseId: dev.releaseId });
    return route.fulfill({ json: { canSubmit: true, expectedState } });
  });
  const operations: unknown[] = [];
  await page.route("**/api/v1/apps/board/runtime", (route) => {
    operations.push(route.request().postDataJSON());
    return route.fulfill({ json: { id: "promotion" } });
  });
  await page.route("**/api/v1/runtime/jobs/promotion", (route) => route.fulfill({ json: { status: "succeeded" } }));
  await page.goto("/admin/apps/board/installations?environment=prod");
  const actionName = "검증한 1.2.0 운영에 반영";
  await page.getByRole("button", { name: actionName }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeVisible();
  expect(operations).toEqual([]);
  await dialog.getByRole("button", { name: actionName }).click();
  await expect.poll(() => operations).toEqual([expect.objectContaining({
    action: "promote", environment: "prod", releaseId: dev.releaseId, confirmed: true, expectedState,
  })]);
});

test("an official update that changes shared APIs is confirmed in test as well", async ({ page }) => {
  await open(page);
  const imageId = "sha256:" + "a".repeat(64);
  await page.route("**/api/v1/apps/board", (route) => route.fulfill({ json: {
    app: { id: "board", name: "게시판", distribution: "optional_official" }, installations: [{ ...installation, appId: "board" }],
  } }));
  await page.route("**/api/v1/admin/apps/board/official-release", (route) => route.fulfill({ json: {
    version: "1.3.0", imageId, canDeploy: true, canPromote: true,
  } }));
  const sharedApi = { added: [], changed: [], removed: [{ method: "GET", path: "/shared/v1/posts", operation: "listPosts", summary: "글 목록" }],
    approvals: { apps: 0, readApps: 0, writeApps: 0, agent: true, agentWrite: false }, removalMayAffectCallers: true };
  await page.route("**/api/v1/apps/board/runtime/preflight", (route) =>
    route.fulfill({ json: { canSubmit: true, expectedState: {}, releaseImpact: { sharedApi } } }));
  const submissions: unknown[] = [];
  await page.route("**/api/v1/apps/board/runtime", (route) => {
    submissions.push(route.request().postDataJSON());
    return route.fulfill({ json: { id: "deployment" } });
  });
  await page.route("**/api/v1/runtime/jobs/deployment", (route) => route.fulfill({ json: { status: "succeeded" } }));
  await page.goto("/admin/apps/board/installations?environment=dev");
  const update = page.getByRole("button", { name: "테스트 환경을 1.3.0으로 업데이트" });
  const dialog = page.getByRole("dialog");
  await update.click();
  await expect(dialog.getByRole("listitem")).toHaveText(/GET \/shared\/v1\/posts 글 목록\s*삭제/);
  await expect(dialog).toContainText("삭제되는 API를 호출하던 앱과 에이전트는 배포 후 오류를 받습니다");
  await dialog.getByRole("button", { name: "취소" }).click();
  await expect(update).toBeFocused();
  expect(submissions).toEqual([]);
  // A new approval can leave the installation revision unchanged while the dialog is open.
  sharedApi.approvals.agent = false;
  sharedApi.removalMayAffectCallers = false;
  await update.click();
  await expect(dialog).toContainText("승인한 앱이나 개인 업무 에이전트가 없습니다");
  sharedApi.approvals.readApps = sharedApi.approvals.apps = 1;
  sharedApi.removalMayAffectCallers = true;
  await dialog.getByRole("button", { name: "테스트 환경을 1.3.0으로 업데이트" }).click();
  await expect(update).toBeEnabled();
  await expect(page.locator(".runtime-controls [role=alert]")).toContainText("공유 API나 승인 범위가 바뀌었습니다");
  expect(submissions).toEqual([]);
  await update.click();
  await expect(dialog).toContainText("오류를 받습니다");
  await dialog.getByRole("button", { name: "테스트 환경을 1.3.0으로 업데이트" }).click();
  await expect.poll(() => submissions).toEqual([expect.objectContaining({ action: "deploy", environment: "dev", imageId, confirmed: false })]);
});

test("a removed official runtime retains its release and shows redeployment guidance", async ({ page }) => {
  await open(page);
  await page.route("**/api/v1/apps/board", (route) => route.fulfill({ json: {
    app: { id: "board", name: "게시판", distribution: "default_official", disabled: false },
    installations: [{ ...installation, appId: "board", environment: "dev", runtimeStatus: "removed" }],
  } }));
  await page.goto("/admin/apps/board/installations?environment=dev");
  await expect(page.getByText(/런타임은 제거됐고 DB는 보존/)).toBeVisible();
  await expect(page.getByText(installation.releaseId, { exact: true })).toBeVisible();
  await expect(page.getByText(/official-apps.py install/)).toHaveCount(0);
});

test("declared devices start available and remain separately revocable", async ({ page }) => {
  const { puts } = await open(page, { path: "/admin/apps/ledger/installations", devices: true });
  const group = page.locator(".permission-approval");
  const mic = group.getByRole("checkbox", { name: /마이크로 녹음/ });
  const camera = group.getByRole("checkbox", { name: /카메라로 촬영/ });
  await expect(group.getByText("승인 대기 2개")).toBeVisible();
  await expect(group.getByText("자동 허용", { exact: true })).toHaveCount(2);
  await expect(mic).toBeChecked();
  await expect(camera).toBeChecked();
  await expect(group.getByRole("checkbox", { name: /플랫폼 파일 읽기/ })).not.toBeChecked();
  await mic.uncheck();
  await group.getByRole("button", { name: "선택한 대로 저장" }).click();
  await expect(group.getByText("자동 허용", { exact: true })).toHaveCount(0);
  await expect(mic).not.toBeChecked();
  await expect(camera).toBeChecked();
  expect(puts).toEqual([{ body: { releaseId: installation.releaseId, expectedRevision: 0, permissions: ["frame:camera"] }, csrf: "console-csrf" }]);
});

test("a new release lists only added permissions as awaiting review", async ({ page }) => {
  await open(page, { path: "/admin/apps/ledger/installations", inherited: true });
  await expect(page.getByText("승인 대기 1개")).toBeVisible();
  await expect(page.getByRole("checkbox", { name: /사용자·그룹 디렉터리 읽기/ })).toBeChecked();
  await expect(page.getByRole("button", { name: "선택한 대로 저장" })).toBeEnabled();
});

test("old app key permissions cannot be reapproved as a data connection", async ({ page }) => {
  const { puts } = await open(page, { path: "/admin/apps/ledger/installations", connection: true });
  await expect(page.getByLabel("연결할 앱")).toHaveCount(0);
  await expect(page.getByText("app:inventory:read", { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "모두 승인" }).first().click();
  await expect.poll(() => puts.length).toBe(1);
  expect(puts[0].body).toEqual({
    releaseId: installation.releaseId, expectedRevision: 0, permissions: ["platform:directory:read","platform:files:read"],
  });
});

test("an administrator approves a release's requested platform permissions in place", async ({ page }) => {
  const { puts } = await open(page, { path: "/admin/apps/ledger/installations" });
  const card = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "테스트", exact: true }) });
  await expect(card.getByText("승인 대기 2개")).toBeVisible();
  // The app's own database is not a platform permission and is not offered.
  await expect(card.getByText("database", { exact: true })).toHaveCount(0);
  await card.getByRole("button", { name: "요청한 권한 모두 승인" }).click();
  await expect(card.getByText("승인됨")).toBeVisible();
  await page.getByRole("link", { name: "개요", exact: true }).click();
  await expect(page.getByRole("heading", { name: "릴리스 권한 승인 대기" })).toBeVisible();
  await expect(page.getByRole("link", { name: "장부", exact: true })).toHaveCount(0);
  expect(puts).toEqual([
    {
      body: { releaseId: installation.releaseId, expectedRevision: 0, permissions: ["platform:directory:read", "platform:files:read"] },
      csrf: "console-csrf",
    },
  ]);
});

test("after a conflict the admin sees the other decision and can amend its revision", async ({ page }) => {
  const { puts } = await open(page, { conflict: true, path: "/admin/apps/ledger/installations" });
  const card = page.locator(".permission-approval");
  const directory = card.getByRole("checkbox", { name: /platform:directory:read/ });
  const files = card.getByRole("checkbox", { name: /platform:files:read/ });
  await card.getByRole("button", { name: "요청한 권한 모두 승인" }).click();
  await expect(card.getByRole("alert")).toContainText("다른 관리자가");
  await expect(directory).toBeChecked();
  await expect(files).not.toBeChecked();
  const save = card.getByRole("button", { name: "선택한 대로 저장" });
  await expect(save).toBeDisabled();
  expect(puts).toHaveLength(1);
  await files.check();
  await save.click();
  await expect(card.getByRole("alert")).toHaveCount(0);
  await expect(save).toBeDisabled();
  expect(puts).toEqual([0, 3].map(expectedRevision => ({
    body: { releaseId: installation.releaseId, expectedRevision,
      permissions: ["platform:directory:read", "platform:files:read"] },
    csrf: "console-csrf",
  })));
});

test("an administrator can record an explicit empty permission decision", async ({ page }) => {
  const { puts } = await open(page, { path: "/admin/apps/ledger/installations" });
  const card = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "테스트", exact: true }) });
  await card.getByRole("button", { name: "선택한 대로 저장" }).click();
  await expect(card.getByText("검토 완료 · 미승인 2개")).toBeVisible();
  expect(puts).toEqual([{ body: { releaseId: installation.releaseId, expectedRevision: 0, permissions: [] }, csrf: "console-csrf" }]);
  await page.getByRole("link", { name: "개요", exact: true }).click();
  await expect(page.getByRole("heading", { name: "릴리스 권한 승인 대기" })).toBeVisible();
  await expect(page.getByRole("link", { name: "장부", exact: true })).toHaveCount(0);
});

test("the overview can open the sixth approval and page runtime issues independently", async ({ page }) => {
  await open(page, { pagedOverview: true });
  const card = (name: string) => page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name, exact: true }) });
  const approvals = card("릴리스 권한 승인 대기");
  const runtime = card("실행 이상 설치");
  await expect(approvals.getByRole("link", { name: "업무 6" })).toHaveCount(0);
  await approvals.getByRole("button", { name: "다음 페이지" }).click();
  await expect(approvals.getByRole("link", { name: "업무 6" })).toHaveAttribute("href", "/admin/apps/task-6/installations?environment=dev");
  await expect(runtime.getByRole("link", { name: "업무 1" })).toBeVisible();
  await runtime.getByRole("button", { name: "다음 페이지" }).click();
  await expect(runtime.getByRole("link", { name: "업무 6" })).toHaveAttribute("href", "/admin/apps/task-6/runtime?environment=dev");
  await approvals.getByRole("button", { name: "이전 페이지" }).click();
  await expect(approvals.getByRole("link", { name: "업무 1" })).toBeVisible();
  await expect(runtime.getByRole("link", { name: "업무 6" })).toBeVisible();
});

test("the console speaks English when the saved language is English", async ({ page }) => {
  await open(page, { locale: "en-US", path: "/admin" });
  await expect(page.getByRole("heading", { name: "Platform administration" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Users", exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Installations awaiting release permissions" })).toBeVisible();
  await page.getByRole("link", { name: "장부", exact: true }).click();
  await expect(page).toHaveURL(/\/admin\/apps\/ledger\/installations\?environment=dev$/);
  await expect(page.getByText("2 awaiting approval")).toBeVisible();
});

test("sign in as a user opens the chosen portal in a new tab with a one-time link", async ({ page, context }) => {
  const { switches } = await open(page, { path: "/admin/users" });
  const panel = usersPanel(page);
  const rows = panel.locator(".user-account");
  // Check each expanded account. Hidden actions alone do not prove a restriction.
  await rows.filter({ hasText: "관리자" }).getByRole("button", { name: /계정 관리/ }).click();
  await expect(rows.filter({ hasText: "관리자" }).getByRole("button", { name: "이 사용자로 로그인" })).toHaveCount(0);
  await rows.filter({ hasText: "=SUM(1)" }).getByRole("button", { name: /계정 관리/ }).click();
  await expect(rows.filter({ hasText: "=SUM(1)" }).getByRole("button", { name: "이 사용자로 로그인" })).toHaveCount(0);
  await context.route("https://dev.example.test/**", (route) => route.fulfill({ contentType: "text/html", body: "<p>dev portal</p>" }));
  await rows.filter({ hasText: "앨리스" }).getByRole("button", { name: /계정 관리/ }).click();
  await rows.filter({ hasText: "앨리스" }).getByRole("button", { name: "이 사용자로 로그인" }).click();
  const dialog = page.getByRole("dialog", { name: "앨리스(으)로 로그인" });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel("dev 포털").check();
  const [tab] = await Promise.all([context.waitForEvent("page"), dialog.getByRole("button", { name: "로그인", exact: true }).click()]);
  await tab.waitForURL("https://dev.example.test/switch-user#one-time-code");
  expect(switches).toEqual([{ user: "alice", body: { environment: "dev" }, csrf: "console-csrf" }]);
  expect(await tab.evaluate(() => window.opener)).toBeNull();
  await expect(page.getByText("새 탭에서 앨리스(으)로 로그인합니다.")).toBeVisible();
});

test("an administrator sets and resets an installation's file storage limits", async ({ page }) => {
  const { quotas } = await open(page, { path: "/admin/apps/ledger/runtime" });
  const card = page.locator(".ui-panel").filter({ has: page.getByRole("heading", { name: "테스트", exact: true }) });
  await card.getByText("파일 저장소 한도").click();
  await expect(card.getByText("사용 1GiB / 20GiB, 파일 12 / 100000개")).toBeVisible();
  await card.getByLabel("최대 용량(GiB)").fill("5");
  await card.getByLabel("최대 파일 수").fill("500");
  await card.getByRole("button", { name: "한도 저장" }).click();
  await expect(card.getByText("사용 1GiB / 5GiB, 파일 12 / 500개")).toBeVisible();
  await card.getByRole("button", { name: "기본값으로" }).click();
  await expect(card.getByText("(기본값)")).toBeVisible();
  expect(quotas).toEqual([
    { method: "PUT", body: { maxBytes: 5 * 1024 * 1024 * 1024, maxFiles: 500 }, csrf: "console-csrf" },
    { method: "DELETE", body: null, csrf: "console-csrf" },
  ]);
});
