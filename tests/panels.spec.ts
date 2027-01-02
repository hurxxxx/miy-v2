import { readFileSync } from "node:fs";
import { browserUser, defaultPreferences, mockSurface } from "./browser-surface";
import { test, expect, type Page, type Route } from "@playwright/test";
import type { Installation } from "../packages/sdk/src/index";
import { mockFrames, type FrameApi } from "./frame-mock";

// M5 in the portal: side panels (a secondary app frame with its own location)
// and the home's summary cards. Mocked API and frames: presentation only. The
// Core regression covers the manifest contract, pins and the card calls.
const planner: Installation = {
  id: "40000000-0000-4000-8000-000000000071",
  appId: "planner",
  name: "플래너",
  releaseId: "50000000-0000-4000-8000-000000000071",
  environment: "prod",
  version: "1.0.0",
  dbStatus: "ready",
  runtimeStatus: "running",
  desiredState: "running",
  kind: "docker_app",
  canManage: false,
  panels: [
    { id: "todos", title: "할 일", path: "/widgets/todos" },
    { id: "memos", title: "메모", path: "/widgets/memos" },
  ],
  ui: { entry: "/artifacts/health-fixture/mf-manifest.json", export: "./AppRoot", contractVersion: "miy.ui/v1alpha1" },
} as Installation;
const ledger: Installation = {
  ...planner,
  id: "40000000-0000-4000-8000-000000000072",
  appId: "ledger",
  name: "장부",
  releaseId: "50000000-0000-4000-8000-000000000072",
  panels: [],
} as Installation;

async function open(page: Page, options: {
  cards?: unknown;
  frameApi?: FrameApi;
  installations?: () => Installation[];
  pins?: string[];
  pinnedApps?: string[];
  userId?: () => string;
} = {}) {
  await mockSurface(page, "portal");
  let preferences = { ...defaultPreferences, pinnedApps: options.pinnedApps ?? (options.installations?.() ?? [planner,ledger]).map(app => app.appId), pinnedPanels: options.pins ?? [] };
  const patches: unknown[] = [];
  const launches: URLSearchParams[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/_miy/launch") launches.push(new URLSearchParams(request.postData() ?? ""));
  });
  await page.route("**/api/**", async (route: Route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/me")
      return route.fulfill({ json: browserUser(route, { id: options.userId?.() ?? "u", name: "패널 사용자", admin: false, csrf: "p-csrf", preferences }) });
    if (path === "/api/v1/me/preferences" && request.method() === "PATCH") {
      const body = request.postDataJSON() as { panelPin: { id: string; pinned: boolean } };
      patches.push({ body, csrf: request.headers()["x-miy-csrf"] ?? null });
      const pins = preferences.pinnedPanels.filter((id) => id !== body.panelPin.id);
      if (body.panelPin.pinned) pins.push(body.panelPin.id);
      preferences = { ...preferences, pinnedPanels: pins };
      return route.fulfill({ json: { name: "패널 사용자", preferences } });
    }
    if (path === "/api/v1/installations") return route.fulfill({ json: options.installations?.() ?? [planner, ledger] });
    if (path === "/api/v1/home/cards") return route.fulfill({ json: options.cards ?? { cards: [] } });
    if (path === "/api/v1/notifications/unread-count") return route.fulfill({ json: { unread: 0 } });
    if (path === "/api/v1/launcher/categories") return route.fulfill({ json: { categories: [] } });
    await route.fulfill({ status: 404, json: { error: { code: "not_found" } } });
  });
  await mockFrames(page, options.installations ?? (() => [planner, ledger]), options.frameApi ?? (() => ({ json: { title: "저장된 제목" } })));
  return { patches, launches };
}

test("a side panel opens beside the main frame with its own location", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const { launches } = await open(page);
  await page.goto("/environments/prod/apps/ledger/reports");
  await expect(page.locator("iframe.app-frame")).toHaveCount(1);
  await page.getByRole("button", { name: "보조 패널" }).click();
  const menu = page.getByRole("list", { name: "보조 패널" });
  await expect(menu.getByRole("button", { name: "할 일 플래너", exact: true })).toBeVisible();
  await menu.getByRole("button", { name: "할 일 플래너", exact: true }).click();
  const panel = page.getByRole("complementary", { name: "할 일 패널" });
  await expect(panel).toBeVisible();
  await expect(panel.locator("iframe")).toHaveAttribute("title", "할 일 패널");
  await expect(page.frameLocator("iframe.app-frame-panel").getByLabel("문서 제목")).toHaveValue("저장된 제목");
  // The panel launch names the panel's path; the address keeps the main frame's.
  await expect.poll(() => launches.map((form) => form.get("pathname"))).toContain("/widgets/todos");
  await expect(page).toHaveURL(/\/environments\/prod\/apps\/ledger\/reports$/);
  // Moving the main frame to another page keeps the panel open.
  await page.locator("#platform-navigation").getByRole("link", { name: "홈", exact: true }).click();
  await expect(page).toHaveURL(/\/environments\/prod$/);
  await expect(panel).toBeVisible();
  // One panel at a time: choosing another replaces it.
  await page.getByRole("button", { name: "보조 패널" }).click();
  await page.getByRole("list", { name: "보조 패널" }).getByRole("button", { name: "메모 플래너", exact: true }).click();
  await expect(page.getByRole("complementary", { name: "메모 패널" })).toBeVisible();
  await expect(page.locator("iframe.app-frame-panel")).toHaveCount(1);
  // Until the panel reports its input state, closing asks first (as for the main frame).
  await expect(page.frameLocator("iframe.app-frame-panel").getByLabel("문서 제목")).toHaveValue("저장된 제목");
  await page.getByRole("button", { name: "패널 닫기" }).click();
  await expect(page.locator("iframe.app-frame-panel")).toHaveCount(0);
});

test("pinning a panel saves the preference and shows it in the header", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const { patches } = await open(page);
  await page.goto("/environments/prod");
  await page.getByRole("button", { name: "보조 패널" }).click();
  await page.getByRole("button", { name: "메모 고정", exact: true }).click();
  await expect.poll(() => patches).toEqual([{ body: { panelPin: { id: "planner/memos", pinned: true } }, csrf: "p-csrf" }]);
  const chip = page.locator(".panel-chip", { hasText: "메모" });
  await expect(chip).toBeVisible();
  await expect(page.getByRole("button", { name: "메모 고정 해제" })).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Escape");
  await chip.click();
  await expect(page.getByRole("complementary", { name: "메모 패널" })).toBeVisible();
  await expect(chip).toHaveAttribute("aria-pressed", "true");
  await expect(page.frameLocator("iframe.app-frame-panel").getByLabel("문서 제목")).toHaveValue("저장된 제목");
});

test("a pin for a panel outside this portal can be removed", async ({ page }) => {
  const { patches } = await open(page, { pins: ["other/panel"] });
  await page.goto("/environments/prod");
  await page.getByRole("button", { name: "보조 패널" }).click();
  const unpin = page.getByRole("button", { name: "other/panel 고정 해제" });
  await expect(unpin).toBeVisible();
  await unpin.click();
  await expect.poll(() => patches).toEqual([{ body: { panelPin: { id: "other/panel", pinned: false } }, csrf: "p-csrf" }]);
  await expect(unpin).toHaveCount(0);
});

test("the full pin allowance keeps the panels menu and account actions inside the header", async ({ page }) => {
  const panels = Array.from({ length: 16 }, (_, index) => ({
    id: `panel-${index}`, title: `고정한 보조 패널 번호 ${index}`, path: "/widgets/todos",
  }));
  await open(page, {
    pins: panels.map(({ id }) => `planner/${id}`),
    installations: () => [{ ...planner, panels }, ledger],
  });
  await page.goto("/environments/prod");
  const toggle = page.getByRole("button", { name: "보조 패널", exact: true });
  const signOut = page.locator(".header-account").getByRole("button").last();
  await expect(toggle).toBeVisible();
  for (const width of [1024, 1400, 1920]) {
    await page.setViewportSize({ width, height: 850 });
    for (const element of [toggle, signOut]) {
      const bounds = await element.boundingBox();
      expect(bounds).toBeTruthy();
      expect(bounds!.x + bounds!.width).toBeLessThanOrEqual(width);
    }
  }
  await toggle.click();
  await expect(page.getByRole("list", { name: "보조 패널" }).locator("li")).toHaveCount(16);
});

test("a full reload releases the previous document's frame slot", async ({ page }) => {
  await open(page);
  await page.goto("/environments/prod/apps/ledger");
  await expect(page.frameLocator("iframe.app-frame").getByLabel("문서 제목")).toHaveValue("저장된 제목");
  const deletion = page.waitForRequest((request) =>
    request.method() === "DELETE" && new URL(request.url()).pathname.startsWith("/api/v1/app-frames/"),
  );
  await page.reload();
  await deletion;
  await expect(page.frameLocator("iframe.app-frame").getByLabel("문서 제목")).toHaveValue("저장된 제목");
});

test("unsaved input in a panel is confirmed before it closes", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await open(page);
  await page.goto("/environments/prod");
  await page.getByRole("button", { name: "보조 패널" }).click();
  await page.getByRole("list", { name: "보조 패널" }).getByRole("button", { name: "할 일 플래너", exact: true }).click();
  const input = page.frameLocator("iframe.app-frame-panel").getByLabel("문서 제목");
  await expect(input).toHaveValue("저장된 제목");
  await input.fill("미저장 제목");
  page.once("dialog", async (dialog) => {
    expect(dialog.message()).toContain("저장하지 않은 제목");
    await dialog.dismiss();
  });
  await page.getByRole("button", { name: "패널 닫기" }).click();
  await expect(input).toHaveValue("미저장 제목");
  page.once("dialog", (dialog) => dialog.accept());
  await page.getByRole("button", { name: "패널 닫기" }).click();
  await expect(page.locator("iframe.app-frame-panel")).toHaveCount(0);
});

test("a release change preserves the panel draft until an explicit reopen", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const { launches } = await open(page, {
    frameApi: (_app, _path, method) => method === "GET"
      ? { json: { title: "저장된 제목" } }
      : { status: 409, json: { error: { code: "release_changed_reload_required" } } },
  });
  await page.goto("/environments/prod");
  await page.getByRole("button", { name: "보조 패널" }).click();
  await page.getByRole("button", { name: "할 일 플래너", exact: true }).click();
  const frame = page.frameLocator("iframe.app-frame-panel");
  const input = frame.getByLabel("문서 제목");
  await expect(input).toHaveValue("저장된 제목");
  await input.fill("미저장 패널 제목");
  await frame.getByRole("button", { name: "저장", exact: true }).click();
  const reopen = page.getByRole("button", { name: "다시 열기", exact: true });
  await expect(reopen).toBeVisible();
  await expect(input).toHaveValue("미저장 패널 제목");
  expect(launches).toHaveLength(1);
  page.once("dialog", (dialog) => dialog.dismiss());
  await reopen.click();
  await expect(input).toHaveValue("미저장 패널 제목");
  page.once("dialog", (dialog) => dialog.accept());
  await reopen.click();
  await expect(input).toHaveValue("저장된 제목");
  expect(launches).toHaveLength(2);
});

test("promoting a panel closes it only when the main frame accepts navigation", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await open(page);
  await page.goto("/environments/prod/apps/ledger/reports");
  const main = page.frameLocator("iframe.app-frame:not(.app-frame-panel)").getByLabel("문서 제목");
  await expect(main).toHaveValue("저장된 제목");
  await page.getByRole("button", { name: "보조 패널" }).click();
  await page.getByRole("button", { name: "할 일 플래너", exact: true }).click();
  const panel = page.frameLocator("iframe.app-frame-panel").getByLabel("문서 제목");
  await expect(panel).toHaveValue("저장된 제목");
  await main.fill("미저장 주 화면 제목");
  await panel.fill("미저장 패널 제목");
  page.once("dialog", dialog => dialog.dismiss());
  await page.getByRole("button", { name: "앱에서 열기", exact: true }).click();
  await expect(page).toHaveURL(/\/apps\/ledger\/reports$/);
  await expect(panel).toHaveValue("미저장 패널 제목");
  page.on("dialog", (dialog) => dialog.accept());
  await page.getByRole("button", { name: "앱에서 열기", exact: true }).click();
  await expect(page).toHaveURL(/\/apps\/planner\/widgets\/todos$/);
  await expect(page.locator("iframe.app-frame-panel")).toHaveCount(0);
  await page.getByRole("navigation", { name: "열린 앱" }).getByRole("button", { name: /장부/ }).first().click();
  await expect(page.frameLocator("iframe.app-frame:visible").getByLabel("문서 제목")).toHaveValue("미저장 주 화면 제목");
});

test("narrow screens open the app at the panel's path instead", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 900 });
  await open(page);
  await page.goto("/environments/prod");
  await page.getByRole("button", { name: "보조 패널" }).click();
  await page.getByRole("list", { name: "보조 패널" }).getByRole("button", { name: "할 일 플래너", exact: true }).click();
  await expect(page).toHaveURL(/\/environments\/prod\/apps\/planner\/widgets\/todos$/);
  await expect(page.frameLocator("iframe.app-frame:visible").getByLabel("문서 제목")).toHaveValue("저장된 제목");
  await expect(page.locator("iframe.app-frame-panel")).toHaveCount(0);
});

test("the home shows summary cards as text and marks an app that did not answer", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await open(page, {
    cards: {
      cards: [
        {
          installationId: planner.id,
          appId: "planner",
          appName: "플래너",
          status: "ok",
          title: "오늘 일정",
          count: 2,
          items: [
            { title: "<b>주간 회의</b>", subtitle: "회의실 A", at: "2026-11-22T01:00:00Z", path: "/calendar?date=2026-11-22" },
            { title: "고객 통화", subtitle: null, at: null, path: null },
          ],
        },
        { installationId: ledger.id, appId: "ledger", appName: "장부", status: "unavailable", title: null, count: null, items: [] },
      ],
    },
  });
  await page.goto("/environments/prod");
  const cards = page.getByRole("region", { name: "요약" });
  await expect(cards.getByText("오늘 일정")).toBeVisible();
  // App text is shown as text, never as markup.
  await expect(cards.getByText("<b>주간 회의</b>")).toBeVisible();
  await expect(cards.locator("b")).toHaveCount(0);
  await expect(cards.getByText("고객 통화")).toBeVisible();
  await expect(cards.getByText("가져오지 못함")).toBeVisible();
  await cards.getByRole("link", { name: /주간 회의/ }).click();
  await expect(page).toHaveURL(/\/environments\/prod\/apps\/planner\/calendar\?date=2026-11-22$/);
  await page.unrouteAll({ behavior: "wait" });
});

test("an installation removed from the portal no longer displays its cached home card", async ({ page }) => {
  let apps = [planner, ledger];
  await open(page, {
    installations: () => apps,
    cards: { cards: [{
      installationId: planner.id,
      appId: planner.appId,
      appName: planner.name,
      status: "ok",
      title: "오늘 일정",
      count: 1,
      items: [{ title: "주간 회의" }],
    }] },
  });
  await page.goto("/environments/prod");
  await expect(page.getByText("주간 회의")).toBeVisible();
  apps = [{ ...planner, runtimeStatus: "removed", desiredState: "removed" }, ledger];
  await expect(page.getByText("주간 회의")).toHaveCount(0);
  await expect(page.getByRole("main").getByText("플래너", { exact: true })).toHaveCount(0);
  await expect(page.getByRole("main").getByText("장부", { exact: true })).toBeVisible();
});

test("a rollout pauses an admitted editor, restores its draft and still honors revocation", async ({ page }) => {
  const app = { ...planner, canOpen: true };
  let apps: Installation[] = [app];
  const { launches } = await open(page, { installations: () => apps });
  await page.goto("/environments/prod/apps/planner");
  const frame = page.locator("iframe.app-frame");
  const field = page.frameLocator("iframe.app-frame").getByLabel("문서 제목");
  await field.fill("저장하기 전의 제목");
  apps = [{ ...app, runtimeStatus: "deploying", updateInProgress: true }];
  await expect(frame).toHaveAttribute("inert", "");
  await expect(page.getByText(/업데이트하는 동안/)).toBeVisible();
  apps = [{ ...app, runtimeStatus: "recovery_required", updateInProgress: true }];
  await page.waitForResponse(r => r.url().includes("/installations") && r.request().method() === "GET");
  await expect(frame).toHaveAttribute("inert", "");
  apps = [{ ...app, runtimeStatus: "recovery_required", desiredState: "stopped" }];
  await expect(page.getByText(/앱 복구가 필요합니다/)).toBeVisible();
  await expect(frame).not.toHaveAttribute("inert", "");
  await expect(field).toHaveValue("저장하기 전의 제목");
  apps = [app];
  await expect(page.getByText(/앱 복구가 필요합니다/)).toHaveCount(0);
  await expect(frame).not.toHaveAttribute("inert", "");
  await expect(field).toHaveValue("저장하기 전의 제목");
  expect(launches).toHaveLength(1);
  apps = [{ ...app, runtimeStatus: "deploying", updateInProgress: true, inspectionOnly: true }];
  await expect(frame).toHaveCount(0);
});

test("a panel draft survives recovery, but neither it nor the main editor survives revoked use", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const app = { ...planner, canOpen: true };
  let apps: Installation[] = [app];
  const { launches } = await open(page, { installations: () => apps });
  await page.goto("/environments/prod/apps/planner");
  const main = page.frameLocator("iframe.app-frame:not(.app-frame-panel)").getByLabel("문서 제목");
  await main.fill("원래 제목");
  await page.getByRole("button", { name: "보조 패널" }).click();
  await page.getByRole("list", { name: "보조 패널" }).getByRole("button", { name: "할 일 플래너", exact: true }).click();
  const panel = page.frameLocator("iframe.app-frame-panel").getByLabel("문서 제목");
  await panel.fill("패널에 쓰던 제목");
  apps = [{ ...app, runtimeStatus: "deploying", updateInProgress: true }];
  await expect(page.locator("iframe.app-frame[inert]")).toHaveCount(2);
  apps = [{ ...app, runtimeStatus: "recovery_required", desiredState: "stopped" }];
  await expect(page.getByText(/앱 복구가 필요합니다/)).toHaveCount(2);
  await expect(main).toHaveValue("원래 제목");
  await expect(panel).toHaveValue("패널에 쓰던 제목");
  expect(launches).toHaveLength(2);
  apps = [{ ...app, canOpen: false, runtimeStatus: "recovery_required" }];
  await expect(page.locator("iframe.app-frame")).toHaveCount(0);
  await page.reload();
  await expect(page.locator("iframe.app-frame")).toHaveCount(0);
  expect(launches).toHaveLength(2);
});

for (const scenario of ["successive releases", "an interrupted activation"] as const) {
  test(`main and panel keep the admitted drafts through ${scenario} until access ends`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const app = { ...planner, canOpen: true };
    let apps: Installation[] = [app];
    const { launches } = await open(page, { installations: () => apps });
    await page.goto("/environments/prod/apps/planner");
    const main = page.frameLocator("iframe.app-frame:not(.app-frame-panel)").getByLabel("문서 제목");
    await main.fill("이전 버전의 본문");
    await page.getByRole("button", { name: "보조 패널" }).click();
    await page.getByRole("list", { name: "보조 패널" }).getByRole("button", { name: "할 일 플래너", exact: true }).click();
    const panel = page.frameLocator("iframe.app-frame-panel").getByLabel("문서 제목");
    await panel.fill("이전 버전의 메모");
    const frames = page.locator("iframe.app-frame");
    if (scenario === "successive releases") {
      const next = { ...app, releaseId: "50000000-0000-4000-8000-000000000073" };
      apps = [next];
      await expect(page.getByText("앱 상태가 변경되었습니다")).toBeVisible();
      await expect(page.locator(".side-panel")).toContainText("작성 중인 내용을 확인");
      apps = [{ ...next, runtimeStatus: "deploying", updateInProgress: true }];
      await expect(page.locator("iframe.app-frame[inert]")).toHaveCount(2);
      apps = [{ ...next, releaseId: "50000000-0000-4000-8000-000000000074" }];
    } else {
      apps = [{ ...app, runtimeStatus: "deploying" }];
      await expect(page.getByText(/앱 복구가 필요합니다/)).toHaveCount(2);
      apps = [{ ...app, runtimeStatus: "starting", updateInProgress: true }];
      await expect(page.locator("iframe.app-frame[inert]")).toHaveCount(2);
      apps = [{ ...app, runtimeStatus: "starting" }];
      await expect(page.getByText(/앱 복구가 필요합니다/)).toHaveCount(2);
    }
    await expect(page.locator("iframe.app-frame[inert]")).toHaveCount(0);
    await expect(main).toHaveValue("이전 버전의 본문");
    await expect(panel).toHaveValue("이전 버전의 메모");
    expect(launches).toHaveLength(2);
    apps = [{ ...apps[0], runtimeStatus: "deploying", updateInProgress: true, canOpen: false }];
    await expect(frames).toHaveCount(0);
    expect(launches).toHaveLength(2);
  });
}

test("opened apps reuse their frames over thirty round trips", async ({ page }) => {
  test.setTimeout(120_000);
  await page.setViewportSize({ width: 1400, height: 900 });
  const { launches } = await open(page);
  await page.goto("/environments/prod/apps/ledger/reports");
  const input = (title: string) => page.frameLocator(`iframe[title="${title}"]`).getByLabel("문서 제목");
  await expect(input("장부")).toBeVisible();
  const times: number[] = [];
  for (let round = 0; round < 30; round++) {
    for (const title of ["플래너", "장부"]) {
      const start = performance.now();
      await page.locator(".rail-apps").getByRole("link", { name: title, exact: true }).click();
      await input(title).waitFor({ state: "visible" });
      times.push(performance.now() - start);
    }
  }
  console.log(JSON.stringify({ switches: times.length, launches: launches.length,
    p95Ms: Math.round(times.sort((a,b) => a-b)[Math.ceil(times.length*.95)-1]!) }));
  expect(launches).toHaveLength(2);
  await expect(page).toHaveURL(/ledger\/reports$/);
});

const measureCost = process.env.MIY_MEASURE_TAB_COST === "1";
for (const count of measureCost ? [1, 5, 10] : [10]) {
  const title = measureCost ? `idle cost with ${count} resident app frames`
    : "ten resident apps share a single poll even while a response is pending";
  test(title, async ({ page, browser }) => {
    if (measureCost) test.setTimeout(420_000);
    else await page.clock.install();
    await page.setViewportSize({ width: 1400, height: 1000 });
    const apps = Array.from({ length: count }, (_, i) => ({
      ...ledger, id: `40000000-0000-4000-8000-${String(i+1).padStart(12, "0")}`,
      appId: `bench-${i}`, name: `Bench ${i}`,
    }));
    let polls = 0, requests = 0, sockets = 0;
    page.on("request", r => {
      ++requests;
      if (new URL(r.url()).pathname === "/api/v1/installations") ++polls;
    });
    page.on("websocket", ws => { ++sockets; ws.on("close", () => --sockets); });
    await open(page, { installations: () => apps });
    await page.goto("/environments/prod/apps/bench-0");
    for (const [index, app] of apps.entries()) {
      if (index > 0) {
        // The shortcut rail only shows a subset of the installed apps.
        await page.getByRole("button", { name: "앱 런처" }).click({ timeout: 10_000 });
        await page.getByRole("dialog", { name: "앱 런처" })
          .getByRole("link", { name: app.name + " 조직 제작 앱 열기", exact: true }).click({ timeout: 10_000 });
      }
      await page.frameLocator(`iframe[title="${app.name}"]`).getByLabel("문서 제목").waitFor({ timeout: 10_000 });
    }
    await expect(page.locator("iframe.app-frame")).toHaveCount(count);
    if (!measureCost) {
      // Hold the next refresh while several more polling periods elapse.
      // The same list serves all visible and hidden frames.
      const url = "**/api/v1/installations";
      let release!: () => void;
      const pending = new Promise<void>(resolve => { release = resolve; });
      await page.route(url, async route => {
        await pending;
        await route.fulfill({ json: apps });
      });
      polls = 0;
      const first = page.waitForResponse(url);
      try {
        await page.clock.runFor(3100);
        await expect.poll(() => polls).toBeGreaterThan(0);
        await page.clock.runFor(9500);
        expect(polls).toBe(1);
      } finally {
        release();
      }
      await (await first).finished();
      // The next scheduled refresh also proves polling resumed after the delay.
      await expect.poll(() => polls, { timeout: 7000 }).toBe(2);
      await expect(page.locator("iframe.app-frame")).toHaveCount(count);
      return;
    }
    const cdp = await browser.newBrowserCDPSession();
    async function rendererCost() {
      const { processInfo } = await cdp.send("SystemInfo.getProcessInfo");
      const renderers = processInfo.filter(p => p.type.toLowerCase() === "renderer");
      const rssKiB = renderers.reduce((sum, p) => sum + Number(/^VmRSS:\s+(\d+)/m.exec(readFileSync(`/proc/${p.id}/status`, "utf8"))?.[1] ?? 0), 0);
      return { rssMiB: Math.round(rssKiB / 1024), cpuSeconds: renderers.reduce((sum,p) => sum+p.cpuTime, 0) };
    }
    requests=0; polls=0;
    const start = await rendererCost();
    await page.waitForTimeout(300_000);
    const end = await rendererCost();
    console.log(JSON.stringify({ resident: count, seconds: 300, rssMiB: end.rssMiB, cpuSeconds: end.cpuSeconds - start.cpuSeconds, requests, polls, sockets }));
    expect(polls).toBeGreaterThan(80);
    expect(polls).toBeLessThanOrEqual(102);
    await expect(page.locator("iframe.app-frame")).toHaveCount(count);
    await cdp.detach();
  });
}

test("a full account keeps the previous tab, draft, and URL", async ({ page }) => {
  await open(page);
  await page.goto("/environments/prod/apps/ledger/reports");
  const input = page.frameLocator("iframe.app-frame:visible").getByLabel("문서 제목");
  await input.fill("보존할 입력");
  await page.route("**/api/v1/app-frames", route => route.fulfill({ status: 409, json: { error: { code: "frame_limit_reached" } } }));
  await page.locator("#platform-navigation").getByRole("link", { name: "플래너", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("10개");
  await expect(page.getByRole("link", { name: "웹 세션 관리" })).toHaveAttribute("href", "/settings/security");
  await expect(page).toHaveURL(/\/ledger\/reports$/);
  await expect(input).toHaveValue("보존할 입력");
  await expect(page.locator("iframe.app-frame")).toHaveCount(1);
});

test("choosing a replacement waits for release and respects both ways to cancel a dirty tab", async ({ page }) => {
  const { launches } = await open(page);
  await page.goto("/environments/prod/apps/ledger/reports?draft=1#summary");
  const input = page.frameLocator("iframe.app-frame:visible").getByLabel("문서 제목");
  await expect(input).toHaveValue("저장된 제목");
  await input.fill("보존할 입력");
  const order: string[] = [];
  await page.route(/\/api\/v1\/app-frames\/[a-f0-9-]{36}$/, async route => {
    if (route.request().method() !== "DELETE") return route.fallback();
    order.push("close");
    await new Promise(resolve => setTimeout(resolve, 200));
    order.push("released");
    await route.fulfill({ status: 204 });
  });
  await page.route("**/api/v1/app-frames", route => {
    order.push("open");
    if (order.includes("released")) return route.fallback();
    return route.fulfill({ status: 409, json: { error: { code: "frame_limit_reached" } } });
  });
  await page.locator("#platform-navigation").getByRole("link", { name: "플래너", exact: true }).click();
  const manage = page.getByRole("button", { name: "열린 앱 정리" });
  await manage.click();
  const dialog = page.getByRole("dialog", { name: "열린 앱 정리" });
  const replace = dialog.getByRole("button", { name: "선택한 앱 닫고 열기" });
  await expect(replace).toBeDisabled();
  await expect(dialog).toContainText("플래너");
  await dialog.getByRole("button", { name: "취소" }).click();
  await expect(input).toHaveValue("보존할 입력");
  await expect(page).toHaveURL(/ledger\/reports\?draft=1#summary$/);
  await manage.click();
  await dialog.getByRole("radio", { name: /장부.*저장 미확인/ }).check();
  page.once("dialog", async d => {
    expect(d.message()).toContain("저장하지 않은 제목");
    await d.dismiss();
  });
  await replace.click();
  await expect(dialog).toBeVisible();
  expect(order).toEqual(["open"]);
  page.once("dialog", d => d.accept());
  await replace.click();
  await expect(page).toHaveURL(/\/apps\/planner$/);
  await expect(page.locator("iframe.app-frame")).toHaveCount(1);
  await expect(input).toHaveValue("저장된 제목");
  await expect(manage).toHaveCount(0);
  expect(launches).toHaveLength(2);
  expect(order).toEqual(["open", "close", "released", "open"]);
});

test("opened-app filter returns to the existing editor and preserves the library query", async ({ page }) => {
  const { launches } = await open(page);
  await page.goto("/environments/prod/apps/ledger/reports?mode=edit#document");
  const input = page.frameLocator("iframe.app-frame:visible").getByLabel("문서 제목");
  await expect(input).toHaveValue("저장된 제목");
  await input.fill("이어서 작성");
  await page.locator(".portal-library-link").click();
  await page.locator(".directory-filters").getByRole("button", { name: /열린 앱.*1/ }).click();
  const search = page.locator(".directory-field input");
  await search.fill("ㅈㅂ");
  await expect(page.locator(".library-results .shortcut-tile")).toHaveCount(1);
  await page.locator(".library-results").getByRole("link", { name: "장부 열기" }).click();
  await expect(input).toHaveValue("이어서 작성");
  await expect(page).toHaveURL(/ledger\/reports\?mode=edit#document$/);
  await page.locator(".portal-library-link").click();
  await expect(search).toHaveValue("ㅈㅂ");
  await expect(page.locator("h1")).toContainText("열린 앱");
  expect(launches).toHaveLength(1);
});

test("a dynamic stylesheet keeps the current build and a new build protects edited portal input", async ({ page }) => {
  await page.clock.install();
  await open(page, { installations: () => [] });
  const address = "/search?q=earlier#position";
  await page.route("**/assets/extra-route.css", route => route.fulfill({
    contentType: "text/css", body: ":root { --route-loaded: yes; }",
  }));
  await page.goto(address);
  const field = page.getByRole("searchbox");
  await field.fill("아직 제출하지 않은 검색어");
  await page.addStyleTag({ url: "/assets/extra-route.css" });
  await expect(page.locator("html")).toHaveCSS("--route-loaded", "yes");
  const probe = () => page.evaluate(() => window.dispatchEvent(new Event("focus")));
  const checked = page.waitForResponse("**/index.html");
  await probe();
  const response = await checked;
  expect(response.ok()).toBe(true);
  const build = await page.locator('meta[name="miy-portal-build"]').getAttribute("content");
  expect(build).toMatch(/^[a-f0-9]{64}$/);
  expect(await response.text()).toContain(build);

  // Starting another probe proves the first body was processed. Hold the
  // new build so any banner at this point must come from the unchanged one.
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve; });
  await page.route("**/index.html", async route => {
    await pending;
    await route.fulfill({
      contentType: "text/html", body: `<head><meta name="miy-portal-build" content="${"b".repeat(64)}"></head>`,
    });
  });
  await page.clock.fastForward(60_001);
  const reload = page.getByRole("button", { name: "화면 새로고침" });
  try {
    await Promise.all([page.waitForRequest("**/index.html"), probe()]);
    await expect(page.locator(".build-recovery")).toHaveCount(0);
  } finally {
    release();
  }
  await expect(reload).toBeVisible();
  const prompts: string[] = [];
  page.once("dialog", async dialog => { prompts.push(dialog.type()); await dialog.dismiss(); });
  await reload.click();
  await expect(field).toHaveValue("아직 제출하지 않은 검색어");
  await expect(page).toHaveURL(new RegExp("/search\\?q=earlier#position$"));
  expect(prompts).toEqual(["beforeunload"]);
  page.once("dialog", async dialog => { prompts.push(dialog.type()); await dialog.accept(); });
  await Promise.all([page.waitForEvent("load"), reload.click()]);
  await expect(field).toHaveValue("earlier");
  await expect(page).toHaveURL(new RegExp("/search\\?q=earlier#position$"));
  expect(prompts).toEqual(["beforeunload", "beforeunload"]);
});

test("an entry chunk failure before React mounts offers one bounded manual recovery", async ({ page }) => {
  await page.route(/\/assets\/index-[^/]+\.js$/, route => route.abort("failed"));
  await page.goto("/settings/security?from=profile#sessions");
  const reload = page.getByRole("button", { name: "화면 새로고침" });
  await expect(page.getByRole("status")).toContainText("화면 일부를 불러오지 못했습니다");
  const prompts: string[] = [];
  page.on("dialog", async dialog => { prompts.push(dialog.type()); await dialog.dismiss(); });
  await Promise.all([page.waitForEvent("load"), reload.click()]);
  await expect(reload).toBeDisabled();
  await expect(page).toHaveURL(/\/settings\/security\?from=profile#sessions$/);
  expect(prompts).toEqual([]);
});

test("a runtime update keeps a hidden app draft and a panel draft", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const { launches } = await open(page);
  await page.route("**/_miy/runtime-version", route => route.fulfill({ body: "a".repeat(64) }));
  await page.goto("/environments/prod/apps/ledger/reports");
  const main = page.frameLocator("iframe.app-frame:not(.app-frame-panel)").getByLabel("문서 제목");
  await expect(main).toHaveValue("저장된 제목");
  await main.fill("앱 탭 초안");
  await page.locator("#platform-navigation").getByRole("link", { name: "홈", exact: true }).click();
  await page.getByRole("button", { name: "보조 패널" }).click();
  await page.getByRole("list", { name: "보조 패널" }).getByRole("button", { name: "할 일 플래너", exact: true }).click();
  const panelFrame = page.frameLocator("iframe.app-frame-panel");
  const panel = panelFrame.getByLabel("문서 제목");
  await expect(panel).toHaveValue("저장된 제목");
  await panel.fill("패널 초안");
  await panel.evaluate(() => window.dispatchEvent(new Event("focus")));
  const reload = page.getByRole("button", { name: "화면 새로고침" });
  await expect(reload).toBeVisible();
  page.once("dialog", async dialog => { expect(dialog.type()).toBe("beforeunload"); await dialog.dismiss(); });
  await reload.click();
  await expect(panel).toHaveValue("패널 초안");
  await expect(main).toHaveValue("앱 탭 초안");
  expect(launches).toHaveLength(2);
});

test("the parent receives a frame entry chunk failure before frame.ready and protects unknown input", async ({ page }) => {
  await open(page);
  await page.route(/\/_miy\/runtime\/assets\/mf-entry-bootstrap[^/]*\.js$/, route => route.abort("failed"));
  await page.goto("/environments/prod/apps/ledger/reports");
  const reload = page.getByRole("button", { name: "화면 새로고침" });
  await expect(page.locator(".build-recovery")).toContainText("화면 일부를 불러오지 못했습니다");
  page.once("dialog", async dialog => { expect(dialog.type()).toBe("beforeunload"); await dialog.dismiss(); });
  await reload.click();
  await expect(page).toHaveURL(/\/apps\/ledger\/reports$/);
  await expect(reload).toBeEnabled();
});

for (const failure of ["aborted", "missing"] as const) {
  test(`a ${failure} remote app manifest offers recovery`, async ({ page }) => {
    await open(page);
    await page.route("**/_miy/a/**/ui/mf-manifest.json", route =>
      failure === "aborted" ? route.abort("failed") : route.fulfill({ status: 404, body: "" }),
    );
    await page.goto("/environments/prod/apps/ledger/reports");
    await expect(page.locator(".build-recovery")).toContainText("화면 일부를 불러오지 못했습니다");
    await expect(page.getByRole("button", { name: "화면 새로고침" })).toBeEnabled();
  });
}

test("desktop app display keeps each tab's width, route and live draft", async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 1080 });
  const { launches } = await open(page);
  const route = "/environments/prod/apps/ledger/reports";
  await page.goto(route);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const frame = page.locator('iframe[title="장부"]');
  const input = page.frameLocator('iframe[title="장부"]').getByLabel("문서 제목");
  const rect = () => frame.boundingBox();
  await expect(input).toHaveValue("저장된 제목");
  await expect.poll(rect).toEqual({ x: 48, y: 48, width: 1872, height: 1032 });
  await button("기본 화면으로").click();
  await expect(button("화면 넓게 쓰기")).toBeVisible();
  const before = await rect();
  await expect(page.locator(".shell-header .open-app-tabs")).toBeVisible();
  await expect(page.locator("main .open-app-switcher")).toHaveCount(0);
  await input.fill("저장하지 않은 초안");
  await button("화면 넓게 쓰기").click();
  await expect.poll(rect).toEqual({ x: 48, y: 48, width: 1872, height: 1032 });
  await expect(page.locator(".shell-header .open-app-tabs")).toBeVisible();
  await page.locator(".rail-apps").getByRole("link", { name: "플래너", exact: true }).click();
  await expect(page.frameLocator('iframe[title="플래너"]').getByLabel("문서 제목")).toBeVisible();
  await expect(button("왼쪽 메뉴 숨기기")).toBeVisible();
  await page.getByRole("button", { name: /^장부\s*저장 미확인$/ }).click();
  await expect(page).toHaveURL(new RegExp(route + "$"));
  await button("왼쪽 메뉴 숨기기").click();
  await expect.poll(rect).toEqual({ x: 0, y: 48, width: 1920, height: 1032 });
  await button("전체 앱 · 앱 런처").click();
  await expect(page.getByRole("searchbox")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(button("전체 앱 · 앱 런처")).toBeFocused();
  await button("전체 화면").click();
  await expect.poll(rect).toEqual({ x: 0, y: 0, width: 1920, height: 1080 });
  await expect(input).toHaveValue("저장하지 않은 초안");
  await button("전체 화면 종료").click();
  await expect(button("전체 화면")).toBeFocused();
  await expect.poll(rect).toEqual({ x: 0, y: 48, width: 1920, height: 1032 });
  await button("왼쪽 아이콘 바 표시").click();
  await button("기본 화면으로").click();
  await expect.poll(rect).toEqual(before);
  await expect(input).toHaveValue("저장하지 않은 초안");
  expect(launches).toHaveLength(2);
});

test("the app layout persists locally but fullscreen ends on a portal navigation", async ({ page }) => {
  await page.setViewportSize({ width: 1366, height: 768 });
  let user = "first";
  await open(page, { userId: () => user });
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await page.goto("/environments/prod/apps/ledger");
  await expect(button("왼쪽 메뉴 숨기기")).toBeVisible();
  await button("왼쪽 메뉴 숨기기").click();
  const activeInput = page.frameLocator("iframe.app-frame:visible").getByLabel("문서 제목");
  // Finish the frame launch for each account before loading the next session.
  await expect(activeInput).toHaveValue("저장된 제목");
  user = "second";
  await page.reload();
  await expect(activeInput).toHaveValue("저장된 제목");
  await expect(button("왼쪽 메뉴 숨기기")).toBeVisible();
  user = "first";
  await page.reload();
  await expect(activeInput).toHaveValue("저장된 제목");
  await expect(button("왼쪽 아이콘 바 표시")).toBeVisible();
  await button("전체 화면").click();
  await expect(button("전체 화면 종료")).toBeVisible();
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox").fill("플래너");
  await page.keyboard.press("Enter");
  await expect(page.frameLocator('iframe[title="플래너"]').getByLabel("문서 제목")).toBeVisible();
  await expect(button("왼쪽 메뉴 숨기기")).toBeVisible();
  await expect.poll(() => page.evaluate(() => document.fullscreenElement === null)).toBe(true);
  await button("장부").click();
  await expect(button("왼쪽 아이콘 바 표시")).toBeVisible();
  await page.locator(".app-header-nav").getByRole("link", { name: "홈" }).click();
  await expect(page.locator("#my-shortcuts")).toBeVisible();
  await expect(button("화면 넓게 쓰기")).toHaveCount(0);
  await expect(button("검색")).toBeVisible();
  await expect(page.locator(".rail")).toHaveCSS("width", "96px");
  await expect(page.locator(".rail .rail-main .rail-label")).toHaveText(["홈", "전체 앱", "앱 만들기", /관리|연결/]);
  await expect(page.locator(".rail-links .app-mark")).toHaveCount(2);
});

test("window fullscreen keeps both main and panel drafts when browser fullscreen is unavailable", async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperty(document, "fullscreenEnabled", { value: false });
    Object.defineProperty(window, "localStorage", { get() { throw new Error("storage disabled"); } });
  });
  await page.setViewportSize({ width: 1366, height: 768 });
  const { launches } = await open(page);
  await page.goto("/environments/prod/apps/ledger");
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const input = page.frameLocator('iframe[title="장부"]').getByLabel("문서 제목");
  await input.fill("작성 중");
  await button("보조 패널").click();
  await button("메모 플래너").click();
  const panel = page.frameLocator("iframe.app-frame-panel").getByLabel("문서 제목");
  await panel.fill("패널 작성 중");
  await expect(button("왼쪽 메뉴 숨기기")).toBeVisible();
  await page.setViewportSize({ width: 1024, height: 768 });
  await button("왼쪽 메뉴 숨기기").click();
  await expect(page.locator(".open-app-name")).toBeInViewport({ ratio: 1 });
  await expect.poll(() => page.locator('iframe[title="장부"]').boundingBox())
    .toEqual({ x: 0, y: 48, width: 624, height: 720 });
  await expect(page.locator(".side-panel")).toHaveCSS("top", "48px");
  await button("왼쪽 아이콘 바 표시").click();
  await page.setViewportSize({ width: 1366, height: 768 });
  await expect(page.locator(".side-panel")).toHaveCSS("top", "48px");
  await expect(page.locator(".shell-header .open-app-name")).toBeInViewport({ ratio: 1 });
  await button("기본 화면으로").click();
  await expect(page.locator(".side-panel")).toHaveCSS("top", "64px");
  await expect(page.locator(".shell-header .open-app-name")).toBeInViewport({ ratio: 1 });
  await button("화면 넓게 쓰기").click();
  await button("전체 화면").click();
  await expect(page.locator(".side-panel")).toBeHidden();
  await expect.poll(() => page.locator('iframe[title="장부"]').boundingBox())
    .toEqual({ x: 0, y: 0, width: 1366, height: 768 });
  await page.keyboard.press("Escape");
  await expect(panel).toBeVisible();
  await expect(panel).toHaveValue("패널 작성 중");
  await expect(input).toHaveValue("작성 중");
  await expect(button("왼쪽 메뉴 숨기기")).toBeVisible();
  expect(launches).toHaveLength(2);
});

test("three open apps keep the same rail links and frames across tabs, the menu, Home and All apps", async ({ page }) => {
  const docs = { ...ledger, appId: "docs", name: "문서" };
  const board = { ...planner, appId: "whiteboard", name: "화이트보드", panels: [] };
  const chat = { ...ledger, id: "40000000-0000-4000-8000-000000000073", appId: "messenger", name: "메신저" };
  const { launches } = await open(page, { installations: () => [docs, board, chat], pinnedApps: [chat.appId] });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/environments/prod/apps/docs/reports?filter=recent#summary");
  const draft = page.frameLocator('iframe[title="문서"]').getByLabel("문서 제목");
  await draft.fill("초안 유지");
  const rail = page.locator("#platform-navigation");
  const links = rail.locator(".rail-links a");
  const launcher = rail.getByRole("button", { name: "앱 런처" });
  const tabs = page.getByRole("navigation", { name: "열린 앱" });
  const trigger = page.getByRole("button", { name: /^열린 앱 [0-9]+ 앱 전환$/ });
  const menu = page.getByRole("menu", { name: "열린 앱" });
  await launcher.click();
  await page.getByRole("dialog", { name: "앱 런처" }).getByRole("link", { name: /화이트보드/ }).click();
  await expect(page.frameLocator('iframe[title="화이트보드"]').getByLabel("문서 제목")).toBeVisible();
  await rail.getByRole("link", { name: "메신저" }).click();
  await expect(page.frameLocator('iframe[title="메신저"]').getByLabel("문서 제목")).toBeVisible();

  const positions = () => links.evaluateAll(items => items.map(item => ({
    name: item.getAttribute("aria-label"), top: item.getBoundingClientRect().top,
  })));
  const original = await positions();
  expect(original.map(item => item.name)).toEqual(["메신저", "문서", "화이트보드"]);
  const nodes = await links.elementHandles();
  const header = page.locator(".shell-header");
  const headerNode = await header.elementHandle();
  // Beside an app the rail is narrow and offers the launcher; the portal's own
  // pages name their destinations instead. The app links stay the same nodes.
  const unchanged = async (portalPage = false) => {
    expect(await headerNode!.evaluate(el => el.isConnected)).toBe(true);
    await expect(page.locator("main .open-app-switcher")).toHaveCount(0);
    await expect(header.locator(".open-app-select")).toBeVisible();
    await expect(rail).toHaveCSS("width", portalPage ? "96px" : "48px");
    await expect(launcher).toHaveCount(portalPage ? 0 : 1);
    await expect(rail.locator(".rail-links .app-mark")).toHaveCount(3);
    if (portalPage) expect((await positions()).map(item => item.name)).toEqual(original.map(item => item.name));
    else expect(await positions()).toEqual(original);
    for (const node of nodes) expect(await node.evaluate(el => el.isConnected)).toBe(true);
  };
  for (const name of ["문서", "화이트보드", "메신저"]) {
    await tabs.locator(".open-app-tab > button:first-child").filter({ hasText: name }).click();
    await expect(rail.getByRole("link", { name, exact: true })).toHaveAttribute("aria-current", "page");
    await unchanged();
  }
  await trigger.click();
  await expect(menu.getByRole("menuitem", { name: /문서.*저장 미확인/ })).toBeVisible();
  await expect(page.locator(".shell")).toHaveJSProperty("inert", true);
  await page.keyboard.press("Escape");
  await expect(trigger).toBeFocused();
  await expect(page.locator(".shell")).toHaveJSProperty("inert", false);
  await trigger.click();
  await expect(menu).toBeVisible();
  await page.mouse.move(15, 600, { steps: 4 });
  await page.mouse.click(15, 600);
  await expect(menu).toHaveCount(0);
  await expect(rail.getByRole("link", { name: "메신저" })).toHaveAttribute("aria-current", "page");

  await rail.getByRole("link", { name: "홈", exact: true }).click();
  await expect(page.locator("#my-shortcuts")).toBeVisible();
  await expect(tabs).toHaveCount(0);
  await expect(header.locator(".portal-search-trigger")).toBeVisible();
  await unchanged(true);
  await page.locator(".rail-main").getByRole("link", { name: "전체 앱", exact: true }).click();
  await expect(page.locator(".directory-filters")).toBeVisible();
  await expect(tabs).toHaveCount(0);
  await unchanged(true);
  await trigger.click();
  await menu.getByRole("menuitem", { name: /문서/ }).click();
  await expect(page).toHaveURL(/docs\/reports\?filter=recent#summary$/);
  await expect(draft).toHaveValue("초안 유지");
  await unchanged();
  expect(launches).toHaveLength(3);

  await tabs.getByRole("button", { name: "화이트보드 닫기" }).click();
  await expect(links).toHaveCount(2);
  await expect(rail.getByRole("link", { name: "화이트보드" })).toHaveCount(0);
  await tabs.getByRole("button", { name: "메신저 닫기" }).click();
  await expect(rail.getByRole("link", { name: "메신저" })).not.toHaveAccessibleDescription("열림");
  await expect(trigger).toHaveCount(0);
  page.once("dialog", dialog => dialog.accept());
  await tabs.getByRole("button", { name: "문서 닫기" }).click();
  await expect(page.locator("#my-shortcuts")).toBeVisible();
  await expect(links).toHaveCount(1);
  await expect(links).toHaveAttribute("aria-label", "메신저");
  await expect(header.locator(".open-app-switcher")).toHaveCount(0);
  await expect(rail).toHaveCSS("width", "96px");
});

test("portal pages keep only the header menu and return from the install guide to an unsaved app", async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 720 });
  const { launches } = await open(page);
  await page.route("**/api/v1/cli/install", route => route.fulfill({
    json: { schemaVersion: 1, serverUrl: "https://portal.example.test", cliVersion: "1.0.0",
      commands: { unix: "install", windows: "install", login: "miy auth login" } },
  }));
  const path = "/environments/prod/apps/ledger/reports?filter=open#summary";
  await page.goto(path);
  const draft = page.frameLocator('iframe[title="장부"]').getByLabel("문서 제목");
  await draft.fill("처리 중인 초안");
  const header = page.locator(".shell-header");
  const rail = page.locator("#platform-navigation");
  await rail.getByRole("link", { name: "플래너", exact: true }).click();
  await expect(header.locator(".open-app-tab")).toHaveCount(2);
  const trigger = header.getByRole("button", { name: "열린 앱 2 앱 전환" });
  const checkPage = async () => {
    await expect(header.locator(".portal-search-trigger")).toBeVisible();
    await expect(trigger).toBeInViewport({ ratio: 1 });
    await expect(page.locator(".open-app-tabs, main .open-app-switcher")).toHaveCount(0);
    await expect(page.locator("iframe.app-frame:visible")).toHaveCount(0);
    await expect(rail).toHaveCSS("width", "96px");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  };
  await rail.getByRole("link", { name: "앱 만들기", exact: true }).click();
  await expect(page.getByRole("heading", { name: "내 PC 연결하기", exact: true })).toBeVisible();
  await checkPage();
  await header.locator(".portal-account .portal-menu-button").click();
  await header.getByRole("link", { name: "내 설정", exact: true }).click();
  await expect(page).toHaveURL(/\/settings$/);
  await checkPage();
  await header.locator(".portal-search-trigger").click();
  await page.getByRole("combobox", { name: "명령 검색" }).fill("회의");
  await page.getByRole("option", { name: "통합 검색: 회의" }).click();
  await expect(page.getByRole("searchbox", { name: "검색어" })).toHaveValue("회의");
  await checkPage();
  await header.locator(".portal-account .portal-menu-button").click();
  await header.getByRole("link", { name: "앱 만들기", exact: true }).click();
  await page.getByRole("link", { name: "직접 설치하기" }).click();
  await page.locator(".setup-sections").getByRole("link", { name: "CLI 명령 문서" }).click();
  await expect(page.locator(".setup-article")).toHaveAttribute("id", "cli-reference");
  await page.evaluate(() => window.scrollBy(0, 500));
  await checkPage();
  await trigger.click();
  const menu = page.getByRole("menu", { name: "열린 앱" });
  await expect(menu.locator('[aria-current="page"]')).toHaveCount(0);
  await expect(menu.getByRole("menuitem", { name: /장부.*저장 미확인/ })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(trigger).toBeFocused();
  await trigger.click();
  await menu.getByRole("menuitem", { name: /장부/ }).click();
  await expect(page).toHaveURL(path);
  await expect(header.locator(".open-app-tab")).toHaveCount(2);
  await expect(draft).toHaveValue("처리 중인 초안");
  expect(launches).toHaveLength(2);
});

test("the open app menu yields focus to search and releases it on history and viewport changes", async ({ page }) => {
  const { launches } = await open(page);
  await page.goto("/environments/prod/apps/ledger/reports");
  const draft = page.frameLocator('iframe[title="장부"]').getByLabel("문서 제목");
  await draft.fill("작성 중");
  await page.locator(".rail-links").getByRole("link", { name: "플래너" }).click();
  await expect(page.frameLocator('iframe[title="플래너"]').getByLabel("문서 제목")).toBeVisible();
  const shell = page.locator(".shell");
  const menu = page.getByRole("menu", { name: "열린 앱" });
  const openMenu = async () => {
    await page.getByRole("button", { name: "열린 앱 2 앱 전환" }).click();
    await expect(menu).toBeVisible();
  };
  await openMenu();
  await page.keyboard.press("Control+k");
  const field = page.getByRole("combobox", { name: "명령 검색" });
  await expect(field).toBeFocused();
  await expect(menu).toHaveCount(0);
  await page.keyboard.type("plan");
  await expect(field).toHaveValue("plan");
  await page.keyboard.press("Escape");
  await expect(shell).toHaveJSProperty("inert", false);
  await openMenu();
  await page.goBack();
  await expect(page).toHaveURL(/ledger\/reports$/);
  await expect(menu).toHaveCount(0);
  await expect(shell).toHaveJSProperty("inert", false);
  await openMenu();
  await page.setViewportSize({ width: 990, height: 720 });
  await expect(menu).toHaveCount(0);
  await expect(shell).toHaveJSProperty("inert", false);
  await expect(draft).toHaveValue("작성 중");
  expect(launches).toHaveLength(2);
});

test("a crowded desktop header can switch ten open apps without losing a long tab's unsaved indicator", async ({ page }) => {
  const apps = Array.from({ length: 10 }, (_, index) => ({
    ...ledger, id: "40000000-0000-4000-8000-00000000100" + index, appId: "wide-" + index,
    name: "영업 운영 계획과 프로젝트별 비용 세부 내역 " + index,
  }));
  await page.setViewportSize({ width: 1920, height: 1080 });
  const { launches } = await open(page, { installations: () => apps });
  await page.goto("/environments/prod/apps/wide-0");
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const draft = page.frameLocator("iframe.app-frame:visible").getByLabel("문서 제목");
  await draft.fill("업무 초안");
  await expect(button("왼쪽 메뉴 숨기기")).toBeVisible();
  for (const app of apps.slice(1)) {
    await button("전체 앱 · 앱 런처").click();
    await page.getByRole("dialog", { name: "앱 런처" }).getByRole("link", { name: app.name + " 조직 제작 앱 열기", exact: true }).click();
    await expect(page.frameLocator('iframe[title="' + app.name + '"]').getByLabel("문서 제목")).toBeVisible();
  }
  await expect(button("왼쪽 메뉴 숨기기")).toBeVisible();
  await page.setViewportSize({ width: 1024, height: 500 });
  const rail = page.locator(".rail-apps");
  await expect(rail.getByRole("link", { name: apps[9].name })).toBeInViewport({ ratio: 0.99 });
  await expect(rail.getByRole("link", { name: "홈", exact: true })).toBeInViewport({ ratio: 1 });
  await expect(rail.locator(".rail-launcher")).toBeInViewport({ ratio: 1 });
  const active = page.locator(".open-app-tab[data-active=true]");
  const trigger = button("열린 앱 10 앱 전환");
  await expect(active).toContainText(apps[9].name);
  await expect(active).toBeInViewport({ ratio: 0.99 });
  await expect(trigger).toHaveAttribute("aria-haspopup", "menu");
  await trigger.click();
  const menu = page.getByRole("menu", { name: "열린 앱" });
  const choices = menu.getByRole("menuitem");
  await expect(choices).toHaveCount(10);
  await expect(menu.locator(".app-mark")).toHaveCount(10);
  await expect(choices.first()).toContainText("저장 미확인");
  await expect(choices.last().getByRole("img", { name: "현재 앱" })).toBeVisible();
  await page.keyboard.press("End");
  await expect(choices.last()).toBeFocused();
  await expect(choices.last()).toBeInViewport({ ratio: 0.99 });
  await expect(menu).toBeInViewport({ ratio: 0.99 });
  await page.keyboard.press("Home");
  await expect(choices.first()).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(menu).toHaveCount(0);
  await expect(draft).toHaveValue("업무 초안");
  await expect(rail.getByRole("link", { name: apps[0].name })).toBeInViewport({ ratio: 0.99 });
  await expect(active.locator('[aria-label="저장 미확인"]')).toBeInViewport({ ratio: 1 });
  await expect(button("전체 화면")).toBeInViewport({ ratio: 1 });
  await expect(page.locator(".shell")).toHaveJSProperty("scrollWidth", 1024);
  expect(launches).toHaveLength(10);
});
