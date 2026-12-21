import { expect, test, type Page } from "@playwright/test";
import type { Installation } from "@miy/sdk";
import { browserUser, defaultPreferences, mockSurface } from "./browser-surface";
import { mockFrames } from "./frame-mock";

const app: Installation = {
  id: "a1201111-2939-49df-9452-000000000001", appInstanceId: "a1201111-2939-49df-9452-000000000002",
  appId: "ledger", name: "지출 관리", environment: "prod", version: "1.1.2", releaseId: "a1201111-2939-49df-9452-000000000003",
  dbStatus: "ready", runtimeStatus: "running", desiredState: "running", kind: "docker_app",
  canOpen: true, canInspect: true, inspectionOnly: true, canManage: false,
  ui: { entry: "/unused-manifest.json", export: "./AppRoot", contractVersion: "miy.ui/v1alpha1" },
};
const row = (i: number) => ({
  row: String(i), clipped: [7], values: [String(i), "업무 자료 " + i, "검토 완료", "2026-12-16", "1,240,000",
    "경영 지원팀", "샘플 텍스트", "메모와 부가 정보", '{"text":"<img src=x>"}'],
});
const columns = ["id", "title", "state", "created_at", "cost", "department", "note", "description", "data"]
  .map((name, i) => ({ name, number: i + 1, kind: i === 8 ? "json" : "text", primary: i === 0,
    label: ["번호", "제목", "진행 상태", "접수일", "신청 금액", "신청 부서", "비고", "내용", "상세 정보"][i] }));

async function start(page: Page, ordinary = false) {
  await mockSurface(page);
  const state = { allowed: true, views: [] as string[], ordinary, error: false, empty: false, stopped: false, canInspect: true };
  const apps = (): Installation[] => state.allowed ? [{
    ...app, inspectionOnly: !state.ordinary, canInspect: state.canInspect,
    runtimeStatus: state.stopped ? "stopped" : "running",
  }] : [];
  await page.route("**/api/**", async route => {
    const req = route.request(), { pathname } = new URL(req.url());
    if (pathname === "/api/v1/me") return route.fulfill({ json: browserUser(route, {
      id: "viewer", admin: false, name: "관리자", csrf: "fixture", preferences: { ...defaultPreferences, pinnedApps: ["ledger"] },
    }) });
    if (pathname === "/api/v1/installations") return route.fulfill({ json: apps() });
    if (pathname === "/api/v1/launcher/categories") return route.fulfill({ json: { categories: [] } });
    if (pathname === "/api/v1/me/inspections/" + app.id + "/" + app.releaseId) {
      expect(req.method()).toBe("POST");
      expect(req.headers()["x-miy-csrf"]).toBe("fixture");
      const body = req.postDataJSON();
      state.views.push(body.view);
      if (state.error) return route.fulfill({ status: 503, json: { error: { code: "inspection_busy" } } });
      if (body.view === "overview") return route.fulfill({ json: {
        tables: [
          { id: 10, label: "지출 신청서", name: "expense_requests", estimate: 100 },
          { id: 11, label: "결재 이력", name: "approval_history", estimate: 50 },
          { id: 12, label: "정산 내역", name: "settlements", estimate: 20 },
          { id: 13, label: null, name: "long_table_name_that_should_not_overflow_the_screen", estimate: 0 },
        ], fileCount: 1,
      } });
      if (body.view === "files") return route.fulfill({ json: { items: [{
        id: "file", name: "자료.xlsx", size: 4000, mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        createdAt: "2026-11-01T01:10:11Z", attached: true, corrupt: false,
      }], more: false } });
      if (body.view === "field") {
        expect(body.column).toBe(8);
        return route.fulfill({ json: { content: body.part ? "두 번째 구간" : "첫 번째 구간", more: !body.part } });
      }
      if (body.view === "record") return route.fulfill({ json: { columns, items: [row(Number(body.row))] } });
      if (body.view === "rows") return route.fulfill({ json: { columns, hidden: 1,
        items: state.empty ? [] : body.query ? [row(30)] : body.page ? [row(26)] : Array.from({ length: 25 }, (_, i) => row(i + 1)),
        more: !body.page && !body.query && !state.empty,
      } });
    }
    return route.fulfill({ status: 404, json: { error: { code: "not_found" } } });
  });
  const frames = await mockFrames(page, apps, () => ({ json: { title: "저장된 제목" } }));
  return { state, frames };
}

async function capture(page: Page, label: string) {
  if (process.env.MIY_INSPECTION_SNAPSHOTS)
    await page.screenshot({ path: process.env.MIY_INSPECTION_SNAPSHOTS + "/" + label + ".png" });
}

test("read-only entry, browsing, pagination, details and attachments never start an app", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { state, frames } = await start(page);
  await page.goto("/environments/prod/library");
  const tile = page.locator(".library-results .shortcut-tile").first();
  await expect(tile).toContainText("관리자 조회 전용");
  await expect(tile.locator("a.shortcut-tile-name")).toHaveCount(0);
  await tile.getByRole("link", { name: "지출 관리 관리자 조회" }).click();
  await expect(page.getByRole("heading", { name: "지출 신청서" })).toBeVisible();
  await expect(page.locator(".inspect-records tbody tr")).toHaveCount(25);
  await capture(page, "reader");
  expect(state.views).toEqual(["overview", "rows"]);
  await page.getByRole("button", { name: "1번째 자료 상세 보기", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByText("업무 자료 1", { exact: true })).toBeVisible();
  await expect(dialog.locator("img")).toHaveCount(0);
  await dialog.getByRole("button", { name: "다음 자료" }).press("Enter");
  await expect(dialog.getByText("업무 자료 2", { exact: true })).toBeVisible();
  await capture(page, "detail");
  await dialog.getByRole("button", { name: "나눠 보기" }).click();
  await expect(dialog.locator("pre")).toHaveText("첫 번째 구간");
  await dialog.getByRole("button", { name: "다음", exact: true }).click();
  await expect(dialog.locator("pre")).toHaveText("두 번째 구간");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "다음", exact: true }).click();
  await expect(page.getByText("업무 자료 26", { exact: true })).toBeVisible();
  const filter = page.getByPlaceholder("이 표의 텍스트·숫자 검색");
  await filter.fill("sensitive-fixture");
  await filter.press("Enter");
  await expect(page.getByText("업무 자료 30", { exact: true })).toBeVisible();
  expect(page.url()).not.toContain("sensitive-fixture");
  await page.getByRole("button", { name: /파일 1/ }).click();
  await expect(page.getByRole("link", { name: "자료.xlsx 다운로드" })).toHaveAttribute("href", /\/files\/file$/);
  await capture(page, "files");
  expect(frames.launches).toBe(0);
});

test("direct link, error recovery, empty records, losing admin and no stale data", async ({ page }) => {
  const { state, frames } = await start(page);
  state.error = true;
  await page.goto("/a/" + app.appInstanceId);
  const inspect = page.getByRole("link", { name: "지출 관리 관리자 조회" });
  await expect(inspect).toBeVisible();
  await expect(page).toHaveURL(new RegExp("/a/" + app.appInstanceId + "$"));
  expect(state.views).toEqual([]);
  await inspect.click();
  await expect(page.getByText(/자료를 불러오지 못했습니다/)).toBeVisible();
  state.error = false;
  state.empty = true;
  await page.getByRole("button", { name: "새로 고침" }).click();
  await expect(page.getByText(/표에 표시할 자료가 없습니다/)).toBeVisible();
  state.empty = false;
  await page.getByRole("button", { name: "결재 이력" }).click();
  await expect(page.locator(".inspect-records tbody tr")).toHaveCount(25);
  for (const width of [1024, 1280, 1920]) {
    await page.setViewportSize({ width, height: 768 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    expect(await page.locator(".inspect-grid").evaluate(el => el.clientHeight > 280)).toBe(true);
  }
  state.allowed = false;
  await expect(page.getByText(/이 앱의 조회 권한/)).toBeVisible();
  await expect(page.locator(".inspection")).toHaveCount(0);
  expect(frames.launches).toBe(0);
});

test("an administrator opens the app by name and explicitly switches to inspection without losing the editor", async ({ page }) => {
  const { state, frames } = await start(page, true);
  await page.goto("/environments/prod/library");
  const tile = page.locator(".library-results .shortcut-tile").first();
  await expect(tile.getByRole("link", { name: "지출 관리 관리자 조회" })).toHaveAttribute("href", "/inspect/" + app.id);
  await tile.locator("a.shortcut-tile-name").click();
  await expect(page).toHaveURL(new RegExp("/a/" + app.appInstanceId + "$"));
  expect(state.views).toEqual([]);
  await expect(page.frameLocator("iframe.app-frame").getByLabel("문서 제목")).toHaveValue("저장된 제목");
  await expect.poll(() => frames.launches).toBe(1);
  await page.locator(".inspection-entry").click();
  await expect(page.locator(".inspect-records")).toBeVisible();
  await expect(page.locator("iframe").first()).toBeHidden();
  await page.getByRole("link", { name: "업무 화면으로" }).click();
  await expect(page.frameLocator("iframe.app-frame").getByLabel("문서 제목")).toHaveValue("저장된 제목");
  expect(frames.launches).toBe(1);
});

test("deployment managers and owners can launch directly without administrator inspection", async ({ page }) => {
  const { state, frames } = await start(page, true);
  state.canInspect = false;
  await page.goto("/environments/prod/library");
  const tile = page.locator(".library-results .shortcut-tile").first();
  await expect(tile.locator("a.shortcut-tile-name")).toBeVisible();
  await expect(tile.locator('a[href^="/inspect/"]')).toHaveCount(0);
  await tile.locator("a.shortcut-tile-name").click();
  await expect(page.frameLocator("iframe.app-frame").getByLabel("문서 제목")).toHaveValue("저장된 제목");
  await expect(page.locator(".inspection-entry")).toHaveCount(0);
  expect(frames.launches).toBe(1);
  expect(state.views).toEqual([]);
});

test("a stopped app never redirects a bookmarked app URL to the record viewer", async ({ page }) => {
  const { state, frames } = await start(page, true);
  state.stopped = true;
  await page.goto("/a/" + app.appInstanceId);
  await expect(page.getByText("앱이 실행 중이 아닙니다")).toBeVisible();
  await expect(page).toHaveURL(new RegExp("/a/" + app.appInstanceId + "$"));
  expect(state.views).toEqual([]);
  expect(frames.launches).toBe(0);
  await page.getByRole("link", { name: "지출 관리 관리자 조회" }).click();
  await expect(page.locator(".inspect-records")).toBeVisible();
  expect(frames.launches).toBe(0);
});
