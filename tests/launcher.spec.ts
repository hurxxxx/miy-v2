import { browserUser, defaultPreferences, mockSurface } from "./browser-surface";
import { test, expect, type Page } from "@playwright/test";
import { mockFrames } from "./frame-mock";
import type { Installation } from "../packages/sdk/src/index";

// The app launcher ported from the original app bar: the rail's pinned apps, the
// all-apps menu by category, the pin editor (PATCH /api/v1/me/preferences) and
// the console's category editor (/api/v1/launcher/categories). The requests are
// mocked; Core validation and authorization have their own regression.
const base: Installation = {
  id: "40000000-0000-4000-8000-000000000101",
  appId: "ledger",
  name: "장부",
  releaseId: "50000000-0000-4000-8000-000000000101",
  environment: "dev",
  version: "1.0.0",
  dbStatus: "ready",
  runtimeStatus: "running",
  desiredState: "running",
  kind: "docker_app",
  canManage: false,
  ui: { entry: "/unused-manifest.json", export: "./AppRoot", contractVersion: "miy.ui/v1alpha1" },
};
const installations: Installation[] = [
  base,
  { ...base, id: "40000000-0000-4000-8000-000000000102", appId: "docs", name: "문서 관리" },
  { ...base, id: "40000000-0000-4000-8000-000000000103", appId: "chat", name: "사내 메신저" },
  { ...base, id: "40000000-0000-4000-8000-000000000104", appId: "wiki", name: "위키" },
];
const updatedAt = "2026-11-22T00:00:00Z";
const categories = [
  // "ghost" is not installed here: the launcher shows only apps the person can open.
  { id: "c-work", title: "업무", iconKey: "briefcase", position: 0, appIds: ["ledger", "ghost", "docs"], updatedAt },
  { id: "c-talk", title: "소통", iconKey: "messages-square", position: 1, appIds: ["chat"], updatedAt },
];

type Sent = { method: string; path: string; body: unknown; csrf: string | null };

async function openPortal(page: Page, options: { pinnedApps?: string[]; locale?: string; apps?: Installation[]; developerSettingsApps?: string[]; catalogUnavailable?: boolean } = {}) {
  await mockSurface(page);
  const patches: Sent[] = [];
  let categoryReads = 0;
  let preferences = { ...defaultPreferences, locale: options.locale ?? "ko-KR", pinnedApps: options.pinnedApps ?? [] };
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/me")
      return route.fulfill({
        json: browserUser(route, { id: "launcher-user", name: "런처 사용자", admin: false, csrf: "launcher-csrf", developerSettingsApps: options.developerSettingsApps, preferences }),
      });
    if (path === "/api/v1/installations") return options.catalogUnavailable
      ? route.fulfill({ status: 503, json: {} })
      : route.fulfill({ json: options.apps ?? installations });
    if (path === "/api/v1/launcher/categories" && request.method() === "GET") {
      categoryReads += 1;
      return route.fulfill({ json: { categories } });
    }
    if (path === "/api/v1/me/preferences" && request.method() === "PATCH") {
      const body = request.postDataJSON();
      patches.push({ method: "PATCH", path, body, csrf: request.headers()["x-miy-csrf"] ?? null });
      const pin = body.appPin;
      // A reset answers with the server's defaults; here the default official app is "docs".
      preferences.pinnedApps = body.resetAppShortcuts
        ? ["docs"]
        : pin
          ? [...preferences.pinnedApps.filter((id) => id !== pin.id), ...(pin.pinned ? [pin.id] : [])]
          : body.pinnedApps;
      return route.fulfill({ json: { name: "런처 사용자", preferences } });
    }
    await route.fulfill({ status: 404, json: { error: { code: "not_found" } } });
  });
  await page.goto("/environments/dev");
  await expect(page.locator(".shell-header")).toBeVisible();
  return { patches, categoryReads: () => categoryReads };
}

/** Accessible names of the rail's app links, Home first. */
async function railApps(page: Page) {
  const rail = page.locator("#platform-navigation .rail-apps a.rail-item");
  await expect(rail.first()).toBeVisible();
  return rail.evaluateAll((links) => links.map((link) => link.getAttribute("aria-label")));
}

async function homeShortcuts(page: Page) {
  await expect(page.locator("#my-shortcuts")).toBeVisible();
  return page.locator("#my-shortcuts .shortcut-tile-name").allTextContents();
}

/** The portal's own pages name every destination; the launcher sits beside an open app. */
async function openLauncher(page: Page, app = "chat") {
  await page.goto("/environments/dev/apps/" + app);
  await page.getByRole("button", { name: "앱 런처" }).click();
}

/** Home and the library edit the shortcuts without the launcher. */
async function editShortcuts(page: Page) {
  await page.locator(".rail-main").getByRole("link", { name: "전체 앱", exact: true }).click();
  await page.getByRole("button", { name: "바로가기 편집", exact: true }).click();
}

async function goHome(page: Page) {
  await page.locator("#platform-navigation").getByRole("link", { name: "홈", exact: true }).click();
}

test("the narrow library keeps categories, search, sort and view controls usable", async ({ page }) => {
  await openPortal(page);
  await page.locator(".rail-main").getByRole("link", { name: "전체 앱", exact: true }).click();
  await expect(page.locator(".library-results .shortcut-tile")).toHaveCount(4);
  for (const width of [320, 390, 480]) {
    await page.setViewportSize({ width, height: 820 });
    const scope = page.locator(".directory-scope");
    await expect(scope).toBeVisible();
    await scope.selectOption("category:c-work");
    await expect(page.locator(".library-results .shortcut-tile")).toHaveCount(2);
    const search = page.locator(".directory-field input");
    expect((await search.boundingBox())?.width).toBeGreaterThan(100);
    await search.fill("장부");
    await expect(page.locator(".library-results .shortcut-tile-name")).toHaveText("장부");
    await search.press("Escape");
    await scope.selectOption("all");
    await page.locator(".directory-tools select").selectOption("name");
    for (const toggle of await page.locator(".directory-view button").all()) {
      await expect(toggle).toBeInViewport({ ratio: 1 });
      await toggle.click();
      await expect(toggle).toHaveAttribute("aria-pressed", "true");
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
  }
});

test("a hundred apps remain searchable and retain the list position across visits", async ({ page }) => {
  const apps = Array.from({ length: 100 }, (_, i) => ({
    ...base, id: "installation-" + i, appId: "work-" + i, name: "업무 도구 " + (100 - i),
  }));
  apps[0].name = "스프레드시트";
  apps[1].name = "화이트보드";
  apps[2].manifestName = "Legacy Reports";
  const { patches } = await openPortal(page, { apps, pinnedApps: ["work-1", "absent"] });
  await page.route("**/api/v1/launcher/categories", r => r.fulfill({ json: {
    categories: Array.from({ length: 10 }, (_, index) => ({
      id: "section-" + index, title: "부서 " + (index + 1), iconKey: "briefcase", position: index,
      appIds: [...apps.slice(index * 10, index * 10 + 10).map(a => a.appId), "absent"], updatedAt,
    })),
  } }));
  const library = page.locator(".rail-main").getByRole("link", { name: "전체 앱", exact: true });
  await library.click();
  await expect(page).toHaveURL(/\/environments\/dev\/library$/);
  await expect(page.locator(".directory-group")).toHaveCount(10);
  await expect(page.locator(".library-results .shortcut-tile")).toHaveCount(100);
  const filter = page.locator(".directory-filters");
  await filter.getByRole("button", { name: /부서 8 / }).click();
  await expect(page.locator(".library-results .shortcut-tile")).toHaveCount(10);
  const search = page.getByRole("searchbox", { name: "앱 찾기" });
  await search.fill("엑셀");
  await expect(page.locator(".library-results")).toHaveCount(0);
  await page.locator(".directory-reset").click();
  const soleResult = page.locator(".library-results .shortcut-tile-name");
  await expect(soleResult).toHaveText("스프레드시트");
  await search.fill(" ㅎㅇ ㅌㅂㄷ ");
  await expect(soleResult).toHaveText("화이트보드");
  await search.fill("legacyreports");
  await expect(soleResult).toHaveText("업무 도구 98");
  await page.locator(".library-results .shortcut-toggle").click();
  await expect(filter.getByRole("button", { name: /내 바로가기.*2/ })).toBeVisible();
  expect(patches).toMatchObject([{ csrf: "launcher-csrf", body: { appPin: { id: "work-2", pinned: true } } }]);
  await search.press("Escape");
  await page.getByRole("combobox", { name: "정렬 방식" }).selectOption("name");
  await page.getByRole("button", { name: "목록 보기" }).click();
  await expect(page.locator(".library-results.rows .shortcut-tile")).toHaveCount(100);
  await expect(page.locator(".shortcut-tile-name").filter({ hasText: "업무 도구" }).first()).toHaveText("업무 도구 1");
  const list = page.locator(".directory-scroll");
  await list.evaluate(node => { node.scrollTop = 1560; });
  await expect.poll(() => list.evaluate(node => node.scrollTop)).toBe(1560);
  await expect(search).toBeInViewport();
  await page.locator(".rail-main").getByRole("link", { name: "홈", exact: true }).click();
  await expect.poll(() => homeShortcuts(page)).toEqual(["화이트보드", "업무 도구 98"]);
  await library.click();
  await expect(page.locator(".library-results.rows")).toBeVisible();
  await expect.poll(() => list.evaluate(node => node.scrollTop)).toBe(1560);
  await page.keyboard.press("Control+k");
  const palette = page.getByRole("dialog");
  await palette.getByRole("combobox").fill("excel");
  await expect(palette.getByRole("option", { name: /스프레드시트/ })).toBeVisible();
  await palette.getByRole("combobox").press("Enter");
  await expect(page).toHaveURL(/\/environments\/dev\/apps\/work-0$/);
});

test("an empty development home does not pin visible test installations", async ({ page }) => {
  const { categoryReads } = await openPortal(page);
  await expect.poll(() => homeShortcuts(page)).toEqual([]);
  const main = page.locator("#platform-navigation .rail-main a");
  await expect(main).toHaveCount(4);
  expect(await main.evaluateAll(links => links.map(link => link.getAttribute("aria-label")))).toEqual(["홈", "전체 앱", "앱 만들기", "관리 콘솔"]);
  for (const link of await main.all()) await expect(link.locator(".rail-label")).toBeVisible();
  await expect(page.locator("#platform-navigation .rail-links a, .rail-launcher")).toHaveCount(0);
  await page.goto("/environments/dev/apps/chat");
  await expect(page.locator("#platform-navigation")).toHaveCSS("width", "48px");
  // Categories are read when the launcher opens, not on every page.
  expect(categoryReads()).toBe(0);
  const launcher = page.getByRole("button", { name: "앱 런처" });
  await expect(launcher).toHaveAttribute("aria-expanded", "false");
  await expect(launcher).toContainText("전체 앱");
});

test("pinned apps keep their order and pins of apps not open here are skipped", async ({ page }) => {
  await openPortal(page, { pinnedApps: ["wiki", "ghost", "ledger"] });
  await expect.poll(() => homeShortcuts(page)).toEqual(["위키", "장부"]);
  await page.getByRole("link", { name: "장부 열기", exact: true }).click();
  await expect.poll(() => railApps(page)).toEqual(["홈", "위키", "장부"]);
  await expect(page).toHaveURL(/\/environments\/dev\/apps\/ledger$/);
  await expect(page.locator("#platform-navigation").getByRole("link", { name: "장부", exact: true })).toHaveAttribute(
    "aria-current",
    "page",
  );
});

test("the launcher menu groups apps by category, keeps uncategorized apps, and closes on Escape or outside", async ({
  page,
}) => {
  const { categoryReads } = await openPortal(page, { pinnedApps: ["wiki"] });
  const launcher = page.getByRole("button", { name: "앱 런처" });
  await openLauncher(page);
  const menu = page.getByRole("dialog", { name: "앱 런처" });
  await expect(menu).toBeVisible();
  await expect(launcher).toHaveAttribute("aria-expanded", "true");
  await expect(launcher).toHaveAttribute("aria-haspopup", "dialog");
  await expect(menu).toContainText("테스트 영역");
  const names = (group: string) =>
    menu
      .getByRole("group", { name: group, exact: true })
      .getByRole("link")
      .evaluateAll((items) => items.map((item) => item.getAttribute("aria-label")));
  await expect.poll(() => names("업무")).toEqual(["장부 조직 제작 앱 열기", "문서 관리 조직 제작 앱 열기"]);
  await expect.poll(() => names("소통")).toEqual(["사내 메신저 조직 제작 앱 열기"]);
  await expect.poll(() => names("기타 앱")).toEqual(["위키 조직 제작 앱 열기"]);
  await expect(menu.getByRole("link")).toHaveCount(4);
  expect(categoryReads()).toBe(1);

  // Search narrows across categories.
  await menu.getByRole("searchbox", { name: "앱 검색" }).fill("메신저");
  await expect(menu.getByRole("link")).toHaveCount(1);
  await menu.getByRole("searchbox", { name: "앱 검색" }).fill("없는 앱");
  await expect(menu.getByText("검색 결과가 없습니다.")).toBeVisible();

  // Escape closes it and gives focus back to the launcher button.
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(launcher).toBeFocused();
  await expect(launcher).toHaveAttribute("aria-expanded", "false");

  // Keyboard: Enter opens, arrow keys move between the menu's controls.
  await page.keyboard.press("Enter");
  await expect(menu).toBeVisible();
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("searchbox", { name: "앱 검색" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("link", { name: "장부 조직 제작 앱 열기" })).toBeFocused();

  // A press outside closes it.
  await page.mouse.click(1200, 700);
  await expect(menu).toHaveCount(0);

  // Choosing an app opens it in this tab and closes the menu.
  await launcher.click();
  await menu.getByRole("link", { name: "사내 메신저 조직 제작 앱 열기" }).click();
  await expect(page).toHaveURL(/\/environments\/dev\/apps\/chat$/);
  await expect(menu).toHaveCount(0);
});

test("shortcuts cannot be overwritten while the installation list is unavailable", async ({ page }) => {
  const { patches } = await openPortal(page, { pinnedApps: ["ledger", "docs"], catalogUnavailable: true });
  await page.locator(".rail-main").getByRole("link", { name: "전체 앱", exact: true }).click();
  await expect(page.getByRole("alert")).toBeVisible();
  const edit = page.getByRole("button", { name: "바로가기 편집", exact: true });
  for (const button of await edit.all()) await expect(button).toBeDisabled();
  await page.evaluate(() => window.dispatchEvent(new Event("miy:edit-shortcuts")));
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(patches).toHaveLength(0);
});

test("reordering visible shortcuts preserves a saved app absent from the catalog", async ({ page }) => {
  const original = ["ledger", "ghost", "docs"];
  const { patches } = await openPortal(page, { pinnedApps: original });
  await editShortcuts(page);
  const editor = page.getByRole("dialog", { name: "내 바로가기 편집" });
  await expect(editor).toContainText("내 바로가기 2개");
  await editor.getByRole("button", { name: "문서 관리 위로 이동" }).click();
  await expect(editor.getByRole("button", { name: "문서 관리 위로 이동" })).toBeDisabled();
  await editor.getByRole("button", { name: "저장", exact: true }).click();
  await expect(editor).toHaveCount(0);
  expect(patches.map((patch) => patch.body)).toEqual([{ pinnedApps: ["docs", "ghost", "ledger"], expectedPinnedApps: original }]);
});

test("the editor pins, reorders and unpins, then saves the exact list with the CSRF header", async ({ page }) => {
  const { patches } = await openPortal(page, { pinnedApps: ["ledger", "docs"] });
  await expect.poll(() => homeShortcuts(page)).toEqual(["장부", "문서 관리"]);
  await openLauncher(page);
  await page.getByRole("dialog", { name: "앱 런처" }).getByRole("button", { name: "내 바로가기 편집" }).click();
  const editor = page.getByRole("dialog", { name: "내 바로가기 편집" });
  await expect(editor).toBeVisible();
  await expect(editor).toContainText("내 바로가기 2개");
  await editor.getByRole("checkbox", { name: "사내 메신저 내 바로가기에 추가" }).check();
  await expect(editor).toContainText("내 바로가기 3개");
  await editor.getByRole("button", { name: "사내 메신저 위로 이동" }).click();
  await editor.getByRole("checkbox", { name: "문서 관리 내 바로가기에 추가" }).first().uncheck();
  await expect(editor.getByRole("button", { name: "장부 위로 이동" })).toBeDisabled();
  await expect(editor.getByRole("button", { name: "사내 메신저 아래로 이동" })).toBeDisabled();
  await editor.getByRole("button", { name: "저장", exact: true }).click();
  await expect(editor).toHaveCount(0);
  expect(patches).toEqual([
    {
      method: "PATCH",
      path: "/api/v1/me/preferences",
      body: { pinnedApps: ["ledger", "chat"], expectedPinnedApps:["ledger","docs"] },
      csrf: "launcher-csrf",
    },
  ]);
  await expect(page.getByRole("button", { name: "앱 런처" })).toBeFocused();
  await goHome(page);
  await expect.poll(() => homeShortcuts(page)).toEqual(["장부", "사내 메신저"]);
});

test("unpinning the last shortcut persists across login reload", async ({ page }) => {
  const { patches } = await openPortal(page, { pinnedApps: ["wiki"] });
  await expect.poll(() => homeShortcuts(page)).toEqual(["위키"]);
  await editShortcuts(page);
  const editor = page.getByRole("dialog", { name: "내 바로가기 편집" });
  await editor.getByRole("checkbox", { name: "위키 내 바로가기에 추가" }).first().uncheck();
  await editor.getByRole("button", { name: "저장", exact: true }).click();
  await expect(editor).toHaveCount(0);
  expect(patches).toEqual([
    { method: "PATCH", path: "/api/v1/me/preferences", body: { pinnedApps: [], expectedPinnedApps:["wiki"] }, csrf: "launcher-csrf" },
  ]);
  await goHome(page);
  await expect.poll(() => homeShortcuts(page)).toEqual([]);
});

test("find and pin an app among 50, return after reload, and keep six rail shortcuts", async ({ page }) => {
  const apps = Array.from({ length: 50 }, (_, i) => ({
    ...base,
    id: String(i),
    appId: "catalog-" + i,
    name: "Catalog " + i,
  }));
  await openPortal(page, { apps, pinnedApps: apps.slice(0, 6).map((app) => app.appId) });
  await mockFrames(page, () => apps, () => ({ json: { title: "저장된 제목" } }));
  await page.goto("/environments/dev/apps/catalog-0");
  await page.getByRole("button", { name: "앱 런처" }).click();
  const menu = page.getByRole("dialog", { name: "앱 런처" });
  await menu.getByRole("searchbox").fill("Catalog 49");
  await menu.getByRole("button", { name: "Catalog 49 바로가기 추가", exact: true }).click();
  await expect(menu.getByRole("button", { name: "Catalog 49 바로가기 해제" })).toBeVisible();
  await page.goto("/environments/dev");
  await expect(page.locator("#my-shortcuts .shortcut-tile")).toHaveCount(7);
  const tile = page.locator("#my-shortcuts .shortcut-tile").filter({ hasText: "Catalog 49" });
  await tile.getByRole("link", { name: "Catalog 49 열기" }).click();
  await expect(page).toHaveURL(/apps\/catalog-49/);
  await expect(page.frameLocator("iframe.app-frame").getByLabel("문서 제목")).toHaveValue("저장된 제목");
  await expect(page.locator(".rail-apps .rail-item").filter({ hasText: "더 보기" })).toBeVisible();
  await expect(page.locator(".rail-apps .app-mark")).toHaveCount(7);
  await expect(page.locator(".rail-links").getByRole("link", { name: "Catalog 49" })).toHaveAccessibleDescription("열림");
});

test("pin the selected command result and remove the shortcut from home", async ({ page }) => {
  await openPortal(page);
  await page.keyboard.press("Control+k");
  const palette = page.getByRole("dialog");
  await palette.getByRole("combobox").fill("위키");
  await palette.getByRole("button", { name: "위키 바로가기 추가", exact: true }).click();
  await expect(palette.getByRole("button", { name: "위키 바로가기 해제" })).toBeVisible();
  await page.keyboard.press("Escape");
  const shortcuts = page.locator("#my-shortcuts");
  await shortcuts.getByRole("button", { name: "위키 바로가기 해제", exact: true }).click();
  await expect(shortcuts.getByRole("link", { name: "열기" })).toHaveCount(0);
  await expect.poll(() => homeShortcuts(page)).toEqual([]);
});

test("recent work opens a specific document page and omits revoked installations", async ({ page }) => {
  await openPortal(page);
  await page.route("**/api/v1/me/recent-work", (route) =>
    route.fulfill({
      json: {
        apps: [base.id, "no-access"],
        items: [
          {
            installationId: installations[1]!.id,
            title: "Project notes",
            path: "/docs/one?page=two",
            at: "2026-12-05T12:00:00Z",
          },
          { installationId: "no-access", title: "Hidden item", path: "/tasks/x", at: "2026-12-05T12:01:00Z" },
        ],
      },
    }),
  );
  await page.reload();
  const link = page.getByRole("link", { name: /Project notes/ });
  await expect(link).toHaveAttribute("href", /docs\/one\?page=two/);
  await expect(page.getByText("Hidden item")).toHaveCount(0);
});

test("pinning an open app keeps one link that survives closing its tab", async ({ page }) => {
  const { patches } = await openPortal(page, { pinnedApps: ["docs"] });
  await mockFrames(page, () => installations, () => ({ json: { title: "저장된 제목" } }));
  await page.goto("/environments/dev/apps/wiki");
  const wiki = page.locator("#platform-navigation").getByRole("link", { name: "위키", exact: true });
  await expect(wiki).toHaveAccessibleDescription("열림");
  await expect(wiki).toHaveAttribute("aria-current", "page");
  await page.locator(".shell-header").getByRole("button", { name: "위키 바로가기 추가", exact: true }).click();
  await expect(page.locator(".shell-header").getByRole("button", { name: "위키 바로가기 해제", exact: true })).toBeVisible();
  await expect.poll(() => railApps(page)).toEqual(["홈", "문서 관리", "위키"]);
  await expect(page.frameLocator("iframe.app-frame").getByLabel("문서 제목")).toBeVisible();
  await page.getByRole("button", { name: "위키 닫기" }).click();
  await expect(page.locator(".portal-overview")).toBeVisible();
  await expect(wiki).toBeVisible();
  await expect(wiki).not.toHaveAccessibleDescription("열림");
  expect(patches.map((patch) => patch.body)).toEqual([{ appPin: { id: "wiki", pinned: true } }]);
});

test("recent work replaces the summary card that lists the same visits", async ({ page }) => {
  await openPortal(page, { pinnedApps: ["docs"] });
  await page.route("**/api/v1/home/cards", (route) =>
    route.fulfill({
      json: {
        cards: [
          { installationId: installations[1]!.id, appName: "문서 관리", title: "최근 문서", status: "ok", items: [{ title: "Notes", path: "/d" }] },
          { installationId: installations[2]!.id, appName: "사내 메신저", title: "안 읽은 대화", status: "ok", items: [{ title: "Hello", path: "/c" }] },
        ],
      },
    }),
  );
  await page.route("**/api/v1/me/recent-work", (route) =>
    route.fulfill({
      json: {
        apps: [],
        items: [{ installationId: installations[1]!.id, title: "Notes", path: "/d", at: "2026-12-05T12:00:00Z" }],
        coveredHomeCards: [installations[1]!.id],
      },
    }),
  );
  await page.reload();
  await expect(page.getByRole("link", { name: /Notes/ })).toHaveCount(1);
  await expect(page.locator(".home-cards")).toContainText("안 읽은 대화");
  await expect(page.locator(".home-cards")).not.toContainText("최근 문서");
});

test("the editor restores the default shortcuts", async ({ page }) => {
  const { patches } = await openPortal(page, { pinnedApps: ["wiki", "chat"] });
  await editShortcuts(page);
  const editor = page.getByRole("dialog", { name: "내 바로가기 편집" });
  await editor.getByRole("button", { name: "기본 바로가기로" }).click();
  await expect(editor).toHaveCount(0);
  await expect(page.getByRole("button", { name: "바로가기 편집", exact: true })).toBeFocused();
  expect(patches.map((patch) => patch.body)).toEqual([
    { resetAppShortcuts: true, expectedPinnedApps: ["wiki", "chat"] },
  ]);
  await goHome(page);
  await expect.poll(() => homeShortcuts(page)).toEqual(["문서 관리"]);
});

test("an owner can open settings from all dev apps before pinning", async ({ page }) => {
  const owned = { ...base, appInstanceId: base.id };
  const other = { ...installations[1]!, appInstanceId: installations[1]!.id };
  await openPortal(page, { apps: [owned, other], developerSettingsApps: [owned.appInstanceId] });
  await openLauncher(page, "docs");
  const menu = page.getByRole("dialog", { name: "앱 런처" });
  const settings = menu.getByRole("link", { name: /장부 앱 설정/ });
  await expect(settings).toHaveAttribute("href", "https://console.example.test/developer/apps/" + owned.appInstanceId + "/settings");
  await expect(settings).toHaveAttribute("target", "_blank");
  await expect(menu.getByRole("link", { name: /문서 관리 앱 설정/ })).toHaveCount(0);
  await expect(menu.getByRole("button", { name: "장부 바로가기 추가" })).toHaveAttribute("aria-pressed", "false");
});

test("an owner edits the test audience and dev icon together in app settings", async ({ page }) => {
  await openConsole(page);
  const id = "40000000-0000-4000-8000-000000000009";
  let settings = { devVisibility: "private", iconKey: null as string | null };
  await page.route("**/api/v1/app-instances/" + id + "/developer-settings", async (route) => {
    if (route.request().method() === "PATCH") {
      const body = route.request().postDataJSON();
      expect(body.expected).toEqual(settings);
      settings = body.settings;
    }
    await route.fulfill({ json: { settings, icons: ["puzzle"], name: "Tetris" } });
  });
  await page.goto("/developer/apps/" + id + "/settings");
  await page.getByRole("radio", { name: /공용/ }).check();
  await page.getByRole("radio", { name: "퍼즐", exact: true }).check();
  await page.getByRole("button", { name: "저장", exact: true }).click();
  await expect(page.getByRole("status")).toContainText("저장했습니다.");
  expect(settings).toEqual({ devVisibility: "shared", iconKey: "puzzle" });
});

test("the phone drawer shows the same rail and Escape closes the launcher before the drawer", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openPortal(page, { pinnedApps: ["docs", "chat"] });
  await page.getByRole("button", { name: "메뉴 열기" }).click();
  const drawer = page.locator("#platform-navigation");
  await expect(drawer).toBeVisible();
  await expect.poll(() => railApps(page)).toEqual(["홈", "문서 관리", "사내 메신저"]);
  const launcher = drawer.getByRole("button", { name: "앱 런처" });
  await expect(launcher).toContainText("앱 런처");
  await launcher.click();
  const menu = page.getByRole("dialog", { name: "앱 런처" });
  await expect(menu).toBeVisible();
  await expect(menu.getByRole("link")).toHaveCount(4);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(drawer).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(drawer).toBeHidden();
});

async function openConsole(page: Page, options: { locale?: string } = {}) {
  await mockSurface(page, "console");
  const sent: Sent[] = [];
  let state = [
    { id: "c-work", title: "업무", iconKey: "briefcase", position: 0, appIds: ["ledger"], updatedAt },
  ];
  let created = 0;
  const page_ = () => ({
    revision: `layout-${created}`,
    categories: state.map((category, position) => ({ ...category, position })),
  });
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname;
    const method = request.method();
    if (path === "/api/v1/me")
      return route.fulfill({
        json: browserUser(route, {
          id: "admin",
          name: "관리자",
          admin: true,
          csrf: "console-csrf",
          preferences: { ...defaultPreferences, locale: options.locale ?? "ko-KR" },
        }),
      });
    if (path.startsWith("/api/v1/launcher/categories")) {
      if (method === "GET") return route.fulfill({ json: page_() });
      const body = method === "DELETE" ? null : request.postDataJSON();
      sent.push({ method, path, body, csrf: request.headers()["x-miy-csrf"] ?? null });
      if (method === "POST") {
        if (body.title === "거절") return route.fulfill({ status: 400, json: { error: { code: "invalid_category_title" } } });
        created += 1;
        state = [...state, { id: `c-new-${created}`, title: body.title, iconKey: body.iconKey, position: 0, appIds: [], updatedAt }];
      } else if (method === "PUT") {
        state = body.categories.map((category: { id: string; title: string; iconKey: string; appIds: string[] }) => ({
          ...category,
          position: 0,
          updatedAt,
        }));
      } else if (method === "DELETE") {
        state = state.filter((category) => !path.endsWith(`/${category.id}`));
      }
      return route.fulfill({ json: page_() });
    }
    const reply: Record<string, unknown> = {
      "/api/v1/installations": [],
      "/api/v1/runtime/installations": [],
      "/api/v1/app-registrations": [],
      "/api/v1/account-links": { available: true, links: [] },
      "/api/v1/users": [{ id: "admin", name: "관리자", admin: true, canDevelop: false, enabled: true }],
      "/api/v1/groups": [],
      "/api/v1/apps": {
        apps: [
          { id: "ledger", name: "장부", disabled: false, distribution: "organization" },
          { id: "wiki", name: "위키", disabled: false, distribution: "organization" },
          { id: "chat", name: "사내 메신저", disabled: false, distribution: "organization" },
        ],
        nextCursor: null,
      },
      "/api/v1/audit": { entries: [], nextCursor: null },
      "/api/v1/support/reports": { entries: [], nextCursor: null },
    };
    if (path in reply) return route.fulfill({ json: reply[path] });
    await route.fulfill({ status: 404, json: { error: { code: "not_found" } } });
  });
  await page.goto("/admin/launcher");
  return { sent };
}

const categorySection = (page: Page, title = "플랫폼 앱바 카테고리") =>
  page.locator("section").filter({ has: page.getByRole("heading", { name: title, exact: true }) }).first();

test("recovery protects an icon-only category draft and clears it after creation", async ({ page }) => {
  const { sent } = await openConsole(page);
  const section = categorySection(page);
  await section.getByRole("button", { name: "아이콘", exact: true }).first().click();
  await page.getByRole("dialog").getByRole("radio", { name: "rocket", exact: true }).click();
  await page.evaluate(() => window.dispatchEvent(new CustomEvent("miy:build-recovery", { detail: "update" })));
  const reload = page.getByRole("button", { name: "화면 새로고침" });
  const prompts: string[] = [];
  page.on("dialog", async dialog => {
    prompts.push(dialog.type());
    if (prompts.length === 1) await dialog.dismiss();
    else await dialog.accept();
  });
  await reload.click();
  await expect.poll(() => prompts).toEqual(["beforeunload"]);
  await section.getByLabel("새 카테고리").fill("현장 업무");
  await section.getByRole("button", { name: "카테고리 추가" }).click();
  await expect(section.getByLabel("새 카테고리")).toHaveValue("");
  expect(sent.find(request => request.method === "POST")?.body).toEqual({ title: "현장 업무", iconKey: "rocket" });
  await Promise.all([page.waitForEvent("load"), reload.click()]);
  expect(prompts).toEqual(["beforeunload"]);
});

test("the console category editor creates, renames, assigns, saves and deletes with the CSRF header", async ({ page }) => {
  const { sent } = await openConsole(page);
  const section = categorySection(page);
  await expect(page.getByRole("heading", { name: "포털 런처", exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: "구성 저장" })).toBeDisabled();
  await expect(section.getByText("전체 앱 3개 중 1개 분류")).toBeVisible();
  await expect(section.getByRole("button", { name: /^업무/ })).toHaveAttribute("aria-pressed", "true");
  await expect(section.getByRole("button", { name: "장부 · 카테고리에서 제거" })).toBeVisible();

  // A server error code is shown in the launcher's words.
  await section.getByLabel("새 카테고리").fill("거절");
  await section.getByRole("button", { name: "카테고리 추가" }).click();
  await expect(page.getByText("카테고리 이름은 1~120자로 입력해 주세요.", { exact: true })).toBeVisible();

  await section.getByLabel("새 카테고리").fill("현장 업무");
  await section.getByRole("button", { name: "카테고리 추가" }).click();
  await expect(page.getByText("앱바 카테고리를 추가했습니다.", { exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: /^현장 업무/ })).toHaveAttribute("aria-pressed", "true");

  // Rename, choose an icon, add an unassigned app and move one from another category.
  await section.getByRole("textbox", { name: "카테고리 이름" }).fill("현장 지원");
  await section.getByRole("button", { name: "아이콘", exact: true }).last().click();
  const picker = page.getByRole("dialog", { name: "현장 지원 아이콘 선택" });
  await picker.getByRole("searchbox", { name: "아이콘 검색" }).fill("rocket");
  await picker.getByRole("radio", { name: "rocket", exact: true }).click();
  await expect(picker).toHaveCount(0);
  const query = section.getByLabel("앱 검색");
  await query.fill("ㅇㅋ");
  await expect(section.getByRole("button", { name: /장부 · 이 카테고리로 이동/ })).toHaveCount(0);
  await section.getByRole("button", { name: "위키 · 이 카테고리에 추가" }).click();
  await query.fill("");
  await expect(section.getByText(/저장하지 않은 변경이 있습니다/)).toBeVisible();
  await section.getByRole("button", { name: "장부 · 이 카테고리로 이동" }).click();
  // The new category goes first.
  await section.getByRole("button", { name: "위로 이동", exact: true }).nth(1).click();
  await page.getByRole("button", { name: "구성 저장" }).click();
  await expect(page.getByText("앱바 카테고리 구성을 저장했습니다.", { exact: true })).toBeVisible();

  // Delete the emptied category after confirming.
  await section.getByRole("button", { name: /^업무/ }).click();
  await section.getByRole("button", { name: "삭제", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "업무 카테고리를 삭제할까요?" });
  await expect(dialog).toContainText("앱과 사용 권한은 그대로 유지됩니다");
  await page.keyboard.press("Escape");
  expect(sent.some(item => item.method === "DELETE")).toBe(false);
  await section.getByRole("button", { name: "삭제", exact: true }).click();
  await dialog.getByRole("button", { name: "삭제", exact: true }).click();
  await expect(page.getByText("앱바 카테고리를 삭제했습니다.", { exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: /^업무/ })).toHaveCount(0);

  expect(sent).toEqual([
    {
      method: "POST",
      path: "/api/v1/launcher/categories",
      body: { iconKey: "layout", title: "거절" },
      csrf: "console-csrf",
    },
    {
      method: "POST",
      path: "/api/v1/launcher/categories",
      body: { iconKey: "layout", title: "현장 업무" },
      csrf: "console-csrf",
    },
    {
      method: "PUT",
      path: "/api/v1/launcher/categories/layout",
      body: {
        expectedRevision: "layout-1",
        categories: [
          { appIds: ["wiki", "ledger"], iconKey: "rocket", id: "c-new-1", title: "현장 지원" },
          { appIds: [], iconKey: "briefcase", id: "c-work", title: "업무" },
        ],
      },
      csrf: "console-csrf",
    },
    { method: "DELETE", path: "/api/v1/launcher/categories/c-work", body: null, csrf: "console-csrf" },
  ]);
});

test("the launcher and the category editor speak English when the saved language is English", async ({ page }) => {
  await openPortal(page, { locale: "en-US", pinnedApps: ["wiki"] });
  await page.goto("/environments/dev/apps/chat");
  const launcher = page.getByRole("button", { name: "App launcher" });
  await expect(launcher).toContainText("All apps");
  await launcher.click();
  const menu = page.getByRole("dialog", { name: "App launcher" });
  await expect(menu.getByRole("group", { name: "Other apps", exact: true })).toBeVisible();
  await expect(menu.getByRole("link", { name: "Open 위키" })).toBeVisible();
  await menu.getByRole("button", { name: "Edit shortcuts" }).click();
  const editor = page.getByRole("dialog", { name: "Edit shortcuts" });
  await expect(editor).toContainText("1 shortcuts");
  await expect(editor.getByRole("button", { name: "Clear all" })).toBeVisible();
  await expect(editor.getByRole("checkbox", { name: "Add 장부 to shortcuts" })).toBeVisible();

  await page.unrouteAll({ behavior: "ignoreErrors" });
  await openConsole(page, { locale: "en-US" });
  await expect(page.locator("main h1")).toBeVisible();
  const section = categorySection(page, "Platform app bar categories");
  await expect(section.getByRole("button", { name: "Save layout" })).toBeVisible();
  await expect(section.getByRole("button", { name: "Add category" })).toBeVisible();
  await expect(section.getByText("1 apps")).toBeVisible();
});

test("a 100-app launcher keeps search and category controls available at the end", async ({ page }) => {
  await page.setViewportSize({ width: 1366, height: 768 });
  const apps = Array.from({ length: 100 }, (_, i) => ({
    ...base, id: String(i), appId: "catalog-" + i, name: i === 99 ? "해외 출장비 정산" : "Catalog " + i,
  }));
  await openPortal(page, { apps });
  const groups = Array.from({ length: 10 }, (_, i) => ({
    ...categories[0], id: "work-" + i, title: "Group " + i, position: i,
    appIds: apps.slice(i * 10, (i + 1) * 10).map(app => app.appId),
  }));
  let releaseCategories!: () => void;
  const pending = new Promise<void>(resolve => { releaseCategories = resolve; });
  await page.route("**/api/v1/launcher/categories", async route => {
    await pending;
    await route.fulfill({ json: { categories: groups } });
  });
  await openLauncher(page, "catalog-0");
  const menu = page.getByRole("dialog", { name: "앱 런처" });
  const items = menu.getByRole("link");
  const field = menu.getByRole("searchbox");
  const select = menu.getByRole("combobox", { name: "앱 분류" });
  await expect(menu).toBeVisible();
  try {
    await expect(items).toHaveCount(0);
  } finally {
    releaseCategories();
  }
  await expect(items).toHaveCount(100);
  await items.last().scrollIntoViewIfNeeded();
  await expect(items.last()).toBeInViewport();
  await expect(field).toBeInViewport({ ratio: 1 });
  await expect(select).toBeInViewport({ ratio: 1 });
  await select.selectOption("work-9");
  await expect(items).toHaveCount(10);
  await field.fill("해외출장비");
  await expect(items).toHaveCount(1);
  await expect(items.first()).toHaveAccessibleName("해외 출장비 정산 조직 제작 앱 열기");
  await select.selectOption("work-2");
  await expect(items).toHaveCount(0);
  await menu.getByRole("button", { name: "전체 앱에서 찾기" }).click();
  await expect(field).toBeFocused();
  await expect(field).toHaveValue("해외출장비");
  await expect(items).toHaveCount(1);
  await expect(select).toHaveValue("");
  await field.clear();
  await expect(items).toHaveCount(100);
  await expect(items.first()).toBeInViewport({ ratio: 1 });
  await field.fill("ㅎㅇㅊㅈ");
  await expect(items).toHaveCount(1);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Meta+k");
  const palette = page.getByRole("combobox");
  await palette.press("ArrowUp");
  await expect(page.getByRole("option", { selected: true })).toBeInViewport({ ratio: 1 });
  await palette.fill("ㅎㅇㅊㅈ");
  await expect(page.getByRole("option", { name: /해외 출장비 정산/ })).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/apps\/catalog-99$/);
  await page.getByRole("button", { name: "앱 런처" }).click();
  await field.fill("Catalog 98");
  await field.press("Enter");
  await expect(page).toHaveURL(/apps\/catalog-98$/);
});
