import { defaultPreferences, browserUser, mockSurface } from "./browser-surface";
import { test, expect, type BrowserContext, type Page } from "@playwright/test";
import type { Installation } from "../packages/sdk/src/index";
import { openNewTab } from "./new-tab";
import { mockFrames } from "./frame-mock";

// UI-1: the shell distinguishes loading, empty and failed reads with mocked APIs.
// These checks cover presentation only; they are not evidence for server auth.
test.beforeEach(async ({ page }) => { await mockSurface(page); });

const user = { preferences: {...defaultPreferences, pinnedApps:["shell-app","docs","inquiry","long"]}, id: "fixture", name: "셸 검증 사용자", admin: false, csrf: "fixture" };
const app: Installation = {
  id: "40000000-0000-4000-8000-000000000001",
  appId: "shell-app",
  name: "셸 검증 앱",
  releaseId: "50000000-0000-4000-8000-000000000001",
  environment: "dev",
  version: "1.0.0",
  dbStatus: "ready",
  runtimeStatus: "running",
  desiredState: "running",
  kind: "docker_app",
  canManage: false,
  ui: { entry: "/artifacts/health-fixture/mf-manifest.json", export: "./AppRoot", contractVersion: "miy.ui/v1alpha1" },
};

type Reply = { status: number; json: unknown } | "abort";
async function mock(page: Page | BrowserContext, handlers: { me: () => Reply; installations: () => Reply }) {
  await page.route("**/api/**", async (route) => {
    expect(route.request().method()).toBe("GET");
    const path = new URL(route.request().url()).pathname;
    const reply =
      path === "/api/v1/me"
        ? handlers.me()
        : path === "/api/v1/installations"
          ? handlers.installations()
          : { status: 200, json: { title: "저장된 제목" } };
    if (reply === "abort") return route.abort("connectionrefused");
    await route.fulfill(path === "/api/v1/me" && reply.status === 200 ? { ...reply, json: browserUser(route, reply.json as object) } : reply);
  });
}

test("a legacy bookmark stays on its original UUID when another owner uses the same app key", async ({ page }) => {
  await mockSurface(page, "dev_portal");
  const original = { ...app, appId: "inventory", appKey: "inventory", ownerSubject: "alice",
    appInstanceId: "d85a5b71-27ba-4807-834c-b8db3e9a7437", runtimeStatus: "stopped" };
  const peer = { ...original, id: "40000000-0000-4000-8000-000000000002", ownerSubject: "bob",
    appId: "i-eecbb44cedf34e0299dce2847d6800b2", appInstanceId: "eecbb44c-edf3-4e02-99dc-e2847d6800b2" };
  let installations = [peer, original];
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: installations }) });
  const legacy = "/environments/dev/apps/inventory/items?view=grid#today";
  await page.goto(legacy);
  await expect.poll(() => new URL(page.url()).pathname + new URL(page.url()).search + new URL(page.url()).hash)
    .toBe(`/a/${original.appInstanceId}/items?view=grid#today`);
  installations = [peer];
  await page.goto(legacy);
  await expect(page.getByText("앱에 접근할 수 없습니다")).toBeVisible();
  expect(new URL(page.url()).pathname).toBe("/environments/dev/apps/inventory/items");
  // The published CLI printed the internal ID for owner-scoped apps.
  const cliLink = legacy.replace("inventory", peer.appId);
  await page.goto(cliLink);
  await expect.poll(() => new URL(page.url()).pathname + new URL(page.url()).search + new URL(page.url()).hash)
    .toBe(`/a/${peer.appInstanceId}/items?view=grid#today`);
  installations = [{ ...peer, appInstanceId: original.appInstanceId }];
  await page.goto(cliLink);
  await expect(page.getByText("앱에 접근할 수 없습니다")).toBeVisible();
  await expect(page.getByText(/회사에서 앱 사용을 중지했거나/)).toBeVisible();
  await expect(page.getByText(/사용 환경을 관리자에게 알려 주세요/)).toBeVisible();
  await expect(page.getByRole("link", { name: "홈으로", exact: true }).first()).toBeVisible();
  installations = [peer];
  await page.goto(`/a/${peer.appInstanceId}`);
  await expect(page.getByText("앱이 실행 중이 아닙니다")).toBeVisible();
});

test("only a stopped development app with an unprepared database explains preview changes", async ({ page }) => {
  await mockSurface(page, "dev_portal");
  const installed = { ...app, canManage: false, canOpen: true, runtimeStatus: "stopped", dbStatus: "not_prepared" };
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [installed] }) });
  await page.goto("/environments/dev/apps/shell-app");
  await expect(page.getByText(/미리보기에서 DB 구조/)).toBeVisible();
  await expect(page.getByText(/호환되는 버전의 개발 배포/)).toBeVisible();
  installed.dbStatus = "ready";
  await page.reload();
  await expect(page.getByText(/지금은 앱을 사용할 수 없습니다/)).toBeVisible();
  await expect(page.getByText(/미리보기에서 DB 구조/)).toHaveCount(0);
});

test("a failed session read is shown as a connection error, not as signed out", async ({ page }) => {
  let me: Reply = { status: 503, json: { error: { code: "unavailable" } } };
  await mock(page, { me: () => me, installations: () => ({ status: 200, json: [app] }) });
  await page.goto("/environments/dev");
  await expect(page.getByRole("alert")).toContainText("서버에 연결하지 못했습니다");
  await expect(page.getByRole("link", { name: "로그인", exact: true })).toHaveCount(0);
  me = { status: 200, json: user };
  await page.getByRole("button", { name: "다시 시도" }).click();
  await expect(page.locator("header")).toContainText("셸 검증 사용자");
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("browser tabs follow the server surface and keep login details private", async ({ page }) => {
  await mock(page, { me: () => ({ status: 401, json: {} }), installations: () => "abort" });
  for (const [surface, service] of [["portal", "Portal"], ["dev_portal", "Dev"], ["console", "Console"]] as const) {
    // Each origin must start a new document, even when the path is identical.
    await page.goto("about:blank");
    await mockSurface(page, surface);
    await page.goto("/?returnTo=private-fragment#private-code");
    await expect(page).toHaveTitle("MIY " + service + " · 로그인");
  }
  await page.route("**/site-brand.json", route => route.fulfill({ json: { name: "Example Ops" } }));
  await page.goto("/cli/device/demo-code");
  await expect(page).toHaveTitle("Example Ops Console · 로그인");
});

test("401 alone shows the login screen", async ({ page }) => {
  await mock(page, { me: () => ({ status: 401, json: {} }), installations: () => ({ status: 401, json: {} }) });
  await page.goto("/environments/dev");
  await expect(page.getByRole("link", { name: "로그인", exact: true })).toBeVisible();
});

test("a confirmed sign-out closes stale content and stops polling, transient failures preserve the draft", async ({ page }) => {
  await page.clock.install();
  let identity: Reply = { status: 200, json: user };
  let list: Reply = { status: 200, json: [app] };
  let confirmations = 0;
  let polls = 0;
  await mock(page, {
    me: () => { confirmations++; return identity; },
    installations: () => { polls++; return list; },
  });
  await mockFrames(page, () => [app], () => ({ json: { title: "저장된 제목" } }));
  await page.goto("/environments/dev/apps/shell-app");
  const input = page.frameLocator("iframe.app-frame").getByLabel("문서 제목");
  await expect(input).toHaveValue("저장된 제목");
  await input.fill("작성 중");
  list = { status: 401, json: { error: { code: "unauthorized" } } };
  for (const response of ["abort", { status: 503, json: {} }, { status: 200, json: user }] as const) {
    identity = response;
    const before = confirmations;
    await page.clock.fastForward(3200);
    await expect.poll(() => confirmations).toBeGreaterThan(before);
    await expect(input).toBeVisible();
    await expect(input).toHaveValue("작성 중");
  }
  identity = { status: 401, json: {} };
  await page.clock.fastForward(3200);
  await expect(page.getByRole("alert")).toContainText("세션이 종료");
  await expect(page.getByRole("link", { name: "로그인", exact: true })).toHaveAttribute("href", "/auth/login?prompt=login");
  await expect(page.locator("iframe.app-frame")).toHaveCount(0);
  await expect(page.getByText(user.name)).toHaveCount(0);
  const stopped = { polls, confirmations };
  await page.clock.fastForward(90_000);
  expect({ polls, confirmations }).toEqual(stopped);
});

test("installation read failure is distinct from an empty list and can be retried", async ({ page }) => {
  let installations: Reply = "abort";
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => installations });
  await page.goto("/environments/dev");
  await expect(page.getByRole("alert")).toContainText("앱 목록을 불러오지 못했습니다");
  await expect(page.getByText("사용할 수 있는 앱이 없습니다")).toHaveCount(0);
  installations = { status: 200, json: [] };
  await page.getByRole("button", { name: "다시 시도" }).click();
  await expect(page.getByText("이 실행 환경에서 사용할 수 있는 앱이 없습니다")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "다시 시도" })).toHaveCount(0);
  installations = { status: 200, json: [app] };
  await page.locator(".portal-page-nav").getByRole("link", { name: "홈", exact: true }).click();
  await expect(page.getByRole("link", { name: "셸 검증 앱 열기", exact: true })).toBeVisible();
  installations = { status: 500, json: { error: { code: "internal_error" } } };
  await expect(page.getByRole("alert")).toContainText("최신 앱 상태를 확인하지 못했습니다");
  await expect(page.getByRole("link", { name: "셸 검증 앱 열기", exact: true })).toBeVisible();
});

test("installation polling settles when every response is slower than the polling interval", async ({
  page,
}) => {
  let completed = 0;
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/me") return route.fulfill({ json: browserUser(route, user) });
    // The header bell polls the unread count on business portals.
    if (path === "/api/v1/notifications/unread-count") return route.fulfill({ json: { unread: 0 } });
    // The home reads the apps' summary cards.
    if (path === "/api/v1/home/cards") return route.fulfill({ json: { cards: [] } });
    if (path === "/api/v1/me/recent-work") return route.fulfill({json:{apps:[],items:[]}});
    expect(path).toBe("/api/v1/installations");
    // A healthy but slow API must not leave the screen loading forever because
    // each three-second poll supersedes the previous request before it finishes.
    await new Promise((resolve) => setTimeout(resolve, 4000));
    if (page.isClosed()) return;
    await route.fulfill({ json: [app] });
    completed += 1;
  });
  await page.goto("/environments/dev");
  await expect(
    page.getByRole("link", { name: app.name + " 열기", exact: true }),
  ).toBeVisible({ timeout: 12000 });
  expect(completed).toBeGreaterThan(0);
  await expect(
    page.getByText("앱 목록을 불러오는 중…", { exact: true }),
  ).toHaveCount(0);
});

test("one shared poll observes permission revocation across navigation", async ({
  page,
}) => {
  let reads = 0;
  let releaseOlder!: () => void;
  let markOlderStarted!: () => void;
  let markOlderFinished!: () => void;
  const olderGate = new Promise<void>((resolve) => {
    releaseOlder = resolve;
  });
  const olderStarted = new Promise<void>((resolve) => {
    markOlderStarted = resolve;
  });
  const olderFinished = new Promise<void>((resolve) => {
    markOlderFinished = resolve;
  });
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/me") return route.fulfill({ json: browserUser(route, user) });
    // The CLI guide page is only a same-origin navigation target here.
    if (path === "/api/v1/cli/install") return route.fulfill({ status: 503, json: { error: { code: "fixture" } } });
    if (path === "/api/v1/notifications/unread-count") return route.fulfill({ json: { unread: 0 } });
    // The home reads the apps' summary cards.
    if (path === "/api/v1/home/cards") return route.fulfill({ json: { cards: [] } });
    if (path === "/api/v1/me/recent-work") return route.fulfill({json:{apps:[],items:[]}});
    expect(path).toBe("/api/v1/installations");
    const id = ++reads;
    if (id === 2) {
      markOlderStarted();
      await olderGate;
      await route.fulfill({ json: [app] });
      markOlderFinished();
      return;
    }
    await route.fulfill({ json: id === 1 ? [app] : [] });
  });
  try {
    await page.goto("/environments/dev");
    await expect(
      page.getByRole("link", { name: app.name + " 열기", exact: true }),
    ).toBeVisible();
    await olderStarted;
    await page.locator(".portal-account .portal-menu-button").click();
    await page.locator(".portal-account").getByRole("link", { name: "통합 설치", exact: true }).click();
    await page.locator(".portal-page-nav").getByRole("link", { name: "홈", exact: true }).click();
    expect(reads).toBe(2);
    releaseOlder();
    await olderFinished;
    await expect(page.getByText("이 실행 환경에서 사용할 수 있는 앱이 없습니다.")).toBeVisible();
    await page.evaluate(
      () =>
        new Promise<void>((resolve) =>
          requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
        ),
    );
    await expect(
      page.getByRole("link", { name: app.name + " 열기", exact: true }),
    ).toHaveCount(0);
    await expect(
      page.getByText("이 실행 환경에서 사용할 수 있는 앱이 없습니다."),
    ).toBeVisible();
  } finally {
    releaseOlder();
  }
});

test("app screen read failure is not reported as missing permission", async ({ page }) => {
  let failApp = true;
  await mock(page, {
    me: () => ({ status: 200, json: user }),
    installations: () => (failApp ? { status: 500, json: { error: { code: "internal_error" } } } : { status: 200, json: [app] }),
  });
  await page.goto("/environments/dev/apps/shell-app");
  await expect(page.getByRole("heading", { name: "앱 정보를 불러오지 못했습니다" })).toBeVisible();
  await expect(page.getByText("접근 권한이 없습니다")).toHaveCount(0);
});

test("business apps run in their own frame origin, not in the shell document", async ({ page }) => {
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [app] }) });
  await mockFrames(page, () => [app], () => ({ json: { title: "저장된 제목" } }));
  await page.goto("/environments/dev/apps/shell-app");
  const frame = page.frameLocator("iframe.app-frame");
  await expect(frame.getByLabel("문서 제목")).toHaveValue("저장된 제목");
  // No app code or app root in the shell document; the frame has its own origin.
  await expect(page.locator(".miy-app-root, [data-miy-app]")).toHaveCount(0);
  await expect(page.locator(".workspace > main iframe.app-frame")).toHaveCount(1);
  await expect(page.locator("iframe.app-frame")).toHaveAttribute("title", "셸 검증 앱");
  const app_frame = page.frames().find((value) => value.url().endsWith("/_miy/launch"))!;
  expect(new URL(app_frame.url()).origin).not.toBe(new URL(page.url()).origin);
  // Shell styles never reach the app document: it loads only its own origin's styles.
  const sheets = await app_frame.evaluate(() => ({
    own: location.origin,
    hrefs: [...document.styleSheets].map((sheet) => sheet.href ?? "inline"),
  }));
  expect(sheets.hrefs.every((href) => href === "inline" || new URL(href).origin === sheets.own)).toBe(true);
});

test("runtime confirmation is a keyboard modal: Escape cancels and focus returns", async ({ page }) => {
  await mockSurface(page, "console");
  const prod = { ...app, environment: "prod" as const, canManage: true };
  const writes: string[] = [];
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/me/activity") return route.fulfill({ status: 204, body: "" });
    if (route.request().method() !== "GET") writes.push(path);
    if (path === "/api/v1/me") return route.fulfill({ json: browserUser(route, { ...user, admin: true }) });
    if (path === "/api/v1/runtime/installations") return route.fulfill({ json: [prod] });
    if (path === "/api/v1/apps") return route.fulfill({ json: { apps: [], nextCursor: null } });
    if (path.endsWith("/runtime/preflight")) return route.fulfill({ json: { canSubmit: true, expectedState: {}, changes: [] } });
    return route.fulfill({ status: 500, json: { error: { code: "unexpected" } } });
  });
  await page.goto("/environments/prod");
  await expect(page.getByRole("button", { name: "중지", exact: true })).toHaveCount(0);
  await page.getByText("실행 관리", { exact: true }).click();
  const stop = page.getByRole("button", { name: "중지", exact: true });
  await stop.click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("button", { name: "취소" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(stop).toBeFocused();
  expect(writes).toEqual(["/api/v1/apps/shell-app/runtime/preflight"]);
});

test("rail opens apps in the same tab with accessible names and marks the current app", async ({ page }) => {
  const apps: Installation[] = [
    { ...app, id: "a1", appId: "docs", name: "문서 관리" },
    { ...app, id: "a2", appId: "inquiry", name: "문의 게시판" },
    { ...app, id: "a3", appId: "long", name: "아주 긴 이름을 가진 업무 앱 이름 표시 검증" },
  ];
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: apps }) });
  await mockFrames(page, () => apps, () => ({ json: { title: "저장된 제목" } }));
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/environments/dev");
  await page.getByRole("link", { name: "문의 게시판 열기", exact: true }).click();
  const rail = page.locator("#platform-navigation");
  await expect(page).toHaveTitle("MIY Dev · 문의 게시판");
  await expect(rail.getByRole("link", { name: "문서 관리", exact: true })).toContainText("문서");
  await expect(rail.getByRole("link", { name: "문의 게시판", exact: true })).toContainText("문의");
  const current = rail.getByRole("link", { name: "문의 게시판", exact: true });
  await expect(current).toHaveAccessibleDescription("열림");
  await current.hover();
  await expect(page.locator(".rail-tooltip")).toHaveText("문의 게시판 · 열림");
  await expect(rail.getByRole("link", { name: "문서 관리", exact: true })).not.toHaveAttribute("target");
  const pages = page.context().pages().length;
  await rail.getByRole("link", { name: "문서 관리", exact: true }).click();
  await expect(rail.getByRole("link", { name: "문서 관리", exact: true })).toHaveAttribute("aria-current", "page");
  await expect(page.locator("header")).toContainText("문서 관리");
  await expect(page).toHaveTitle("MIY Dev · 문서 관리");
  expect(page.context().pages()).toHaveLength(pages);
  for (const width of [1440, 768, 390]) {
    await page.setViewportSize({ width, height: 900 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  }
});

test("mobile drawer closes on Escape and returns focus to the toggle", async ({ page }) => {
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [app] }) });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/environments/dev");
  await expect(page.locator("header")).toContainText("테스트 · DEV");
  const toggle = page.getByRole("button", { name: "메뉴 열기" });
  await toggle.click();
  await expect(page.locator("#platform-navigation")).toBeVisible();
  await expect(page.locator("#platform-navigation").getByRole("link", { name: "셸 검증 앱", exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator("#platform-navigation")).toBeHidden();
  await expect(page.getByRole("button", { name: "메뉴 열기" })).toBeFocused();
});

// Hold only the indicated state at the portal boundary. Reloading a real
// document exercises the frame runtime before the delayed message arrives.
for (const pending of ["dirty", "clean"] as const) {
  test("a native reload uses the latest frame state before delivery of " + pending, async ({ page, browserName }) => {
    test.fixme(browserName === "webkit", "WebKit needs the portal to receive the state before it can prompt.");
    await page.setViewportSize({ width: 1440, height: 900 });
    await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [app] }) });
    await mockFrames(page, () => [app], () => ({ json: { title: "저장된 제목" } }));
    await page.addInitScript(() => {
      if (window !== window.top) return;
      window.addEventListener("message", event => {
        if (event.data?.type !== "guard.state") return;
        const state = event.data.payload.state;
        if (document.body.dataset.hold === state) {
          event.stopImmediatePropagation();
          document.body.dataset.held = state;
        } else document.body.dataset.received = state;
      }, true);
    });
    await page.goto("/environments/dev/apps/shell-app");
    const input = page.frameLocator("iframe.app-frame").getByLabel("문서 제목");
    await expect(input).toHaveValue("저장된 제목");
    await input.click();
    await expect(page.locator("body")).toHaveAttribute("data-received", "clean");
    if (pending === "clean") {
      await input.fill("임시 변경");
      await expect(page.locator("body")).toHaveAttribute("data-received", "dirty");
    }
    await page.evaluate(state => { document.body.dataset.hold = state; }, pending);
    await input.fill(pending === "dirty" ? "작성 중인 제목" : "저장된 제목");
    await expect(page.locator("body")).toHaveAttribute("data-held", pending);
    const prompts: string[] = [];
    page.on("dialog", async dialog => {
      prompts.push(dialog.type());
      await dialog.dismiss();
    });
    await page.reload({ waitUntil: "commit", timeout: 4000 }).catch(() => {});
    if (pending === "dirty") {
      expect(prompts).toEqual(["beforeunload"]);
      await expect(input).toHaveValue("작성 중인 제목");
    } else {
      expect(prompts).toEqual([]);
      await expect(page.locator("body")).not.toHaveAttribute("data-held", "clean");
      await expect(input).toHaveValue("저장된 제목");
    }
  });
}

test("a native reload uses delivered draft and cancellation state", async ({ page, browserName }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [app] }) });
  await mockFrames(page, () => [app], () => ({ json: { title: "저장된 제목" } }));
  await page.addInitScript(() => {
    if (window !== window.top) return;
    window.addEventListener("message", event => {
      if (event.data?.type !== "guard.state") return;
      document.body.dataset.delivered = event.data.payload.state;
      document.body.dataset.source = event.data.payload.nativeUnload ? "child" : "portal";
    });
  });
  await page.goto("/environments/dev/apps/shell-app");
  const input = page.frameLocator("iframe.app-frame").getByLabel("문서 제목");
  await expect(input).toHaveValue("저장된 제목");
  await input.click();
  await input.fill("마무리 전");
  await expect(page.locator("body")).toHaveAttribute("data-delivered", "dirty");
  if (browserName === "webkit") await expect(page.locator("body")).toHaveAttribute("data-source", "portal");
  const prompts: string[] = [];
  page.on("dialog", async dialog => {
    prompts.push(dialog.type());
    await dialog.dismiss();
  });
  await page.reload({ waitUntil: "commit", timeout: 4000 }).catch(() => {});
  expect(prompts).toEqual(["beforeunload"]);
  await expect(input).toHaveValue("마무리 전");
  await input.fill("저장된 제목");
  await expect(page.locator("body")).toHaveAttribute("data-delivered", "clean");
  await page.reload({ waitUntil: "commit" });
  expect(prompts).toEqual(["beforeunload"]);
  await expect(input).toHaveValue("저장된 제목");
});

test("a failed sign out keeps the open app, its draft and its leave guard", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [app] }) });
  await mockFrames(page, () => [app], () => ({ json: { title: "저장된 제목" } }));
  await page.route("**/auth/logout", route => route.fulfill({ status: 503, json: { error: { code: "unavailable" } } }));
  await page.goto("/environments/dev/apps/shell-app");
  const input = page.frameLocator("iframe.app-frame").getByLabel("문서 제목");
  await expect(input).toHaveValue("저장된 제목");
  await input.click();
  await input.fill("보관할 제목");
  const prompts: string[] = [];
  page.on("dialog", async dialog => {
    prompts.push(dialog.type());
    if (dialog.type() === "confirm") await dialog.accept();
    else await dialog.dismiss();
  });
  await page.locator(".portal-account .portal-menu-button").click();
  await page.getByRole("button", { name: "로그아웃" }).click();
  await expect(page.getByRole("alert").filter({ hasText: "로그아웃 완료 여부" })).toBeVisible();
  await expect(input).toHaveValue("보관할 제목");
  await page.evaluate(() => { setTimeout(() => location.reload(), 0); });
  await expect.poll(() => prompts).toEqual(["confirm", "beforeunload"]);
  await expect(input).toHaveValue("보관할 제목");
});

test("a restored draft without a frame gesture still asks the portal on reload", async ({ page, browserName }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [app] }) });
  await mockFrames(page, () => [app], () => ({ json: { title: "저장된 제목" } }));
  // A command evaluated by the browser driver can itself activate the child.
  // Restore from the child document's own timer before interacting with it.
  await page.addInitScript(() => {
    if (window === window.top) {
      window.addEventListener("message", event => {
        if (event.data?.type !== "guard.state") return;
        if (event.data.payload.state === "dirty") {
          document.body.dataset.handled = event.data.payload.nativeUnload ? "child" : "parent";
        } else if (event.data.payload.state === "clean" && document.body.dataset.handled) {
          document.body.dataset.saved = "yes";
          if (document.body.dataset.handled === "child") event.stopImmediatePropagation();
        }
      });
      return;
    }
    const timer = window.setInterval(() => {
      const element = document.querySelector<HTMLInputElement>('input[aria-label="문서 제목"]');
      if (element?.value !== "저장된 제목") return;
      clearInterval(timer);
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(element, "임시 백업에서 복원");
      element.dispatchEvent(new Event("input", { bubbles: true }));
    }, 50);
  });
  await page.goto("/environments/dev/apps/shell-app");
  const input = page.frameLocator("iframe.app-frame").getByLabel("문서 제목");
  await expect(page.locator("body")).toHaveAttribute("data-handled", "parent");
  await page.locator(".portal-account .portal-menu-button").click();
  await page.keyboard.press("Escape");
  await expect.poll(() => page.evaluate(() =>
    !window.dispatchEvent(new Event("miy:check-build-reload", { cancelable: true }))),
  ).toBe(true);
  const prompts: string[] = [];
  page.on("dialog", async dialog => {
    prompts.push(dialog.type());
    await dialog.dismiss();
  });
  await page.evaluate(() => { setTimeout(() => location.reload(), 0); });
  await expect.poll(() => prompts).toEqual(["beforeunload"]);
  await expect(input).toHaveValue("임시 백업에서 복원");
  await input.click();
  await expect(page.locator("body")).toHaveAttribute("data-handled", browserName === "webkit" ? "parent" : "child");
  await page.frameLocator("iframe.app-frame").getByRole("button", { name: "저장", exact: true }).click();
  // Wait for the app to finish saving. For a delegated frame the portal
  // still holds its last dirty state, as if the clean message were delayed.
  await expect(page.locator("body")).toHaveAttribute("data-saved", "yes");
  await expect.poll(() => page.evaluate(() =>
    window.dispatchEvent(new Event("miy:check-build-reload", { cancelable: true }))),
  ).toBe(true);
  await page.reload({ waitUntil: "commit" });
  expect(prompts).toEqual(["beforeunload"]);
});

test("the app keeps warning after a failed save and stops warning once saved", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [app] }) });
  let failed = true;
  let title = "저장된 제목";
  await mockFrames(page, () => [app], (_app, path, method) => {
    if (path === "/document" && method === "PUT") {
      if (failed) return { status: 503, json: { error: { code: "unavailable" } } };
      title = "수정한 문서";
    }
    return { json: { title } };
  });
  await page.goto("/environments/dev/apps/shell-app");
  const frame = page.frameLocator("iframe.app-frame");
  const input = frame.getByLabel("문서 제목");
  const save = frame.getByRole("button", { name: "저장", exact: true });
  await expect(input).toHaveValue(title);
  await input.click();
  await input.fill("수정한 문서");
  await save.click();
  await expect(frame.getByTestId("api-error")).not.toBeEmpty();
  const prompts: string[] = [];
  page.on("dialog", async dialog => {
    prompts.push(dialog.type());
    await dialog.dismiss();
  });
  for (const n of [1, 2]) {
    await page.evaluate(() => { setTimeout(() => location.reload(), 0); });
    await expect.poll(() => prompts.length).toBe(n);
    await expect(input).toHaveValue("수정한 문서");
  }
  failed = false;
  await page.evaluate(() => {
    window.addEventListener("message", event => {
      if (event.data?.type === "guard.state") document.body.dataset.received = event.data.payload.state;
    });
  });
  await save.click();
  await expect(page.locator("body")).toHaveAttribute("data-received", "clean");
  await page.reload({ waitUntil: "commit" });
  await expect(input).toHaveValue("수정한 문서");
  expect(prompts).toEqual(["beforeunload", "beforeunload"]);
});

test("confirmed sign out with a draft asks only once", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [app] }) });
  await mockFrames(page, () => [app], () => ({ json: { title: "저장된 제목" } }));
  await page.route("**/auth/logout", route => route.fulfill({ json: { redirect: "/session-ended" } }));
  let resume!: () => void;
  const delayed = new Promise<void>(resolve => { resume = resolve; });
  await page.route("**/session-ended", async route => {
    await delayed;
    await route.fulfill({ contentType: "text/html", body: "Done" });
  });
  await page.goto("/environments/dev/apps/shell-app");
  const input = page.frameLocator("iframe.app-frame").getByLabel("문서 제목");
  await expect(input).toHaveValue("저장된 제목");
  await input.click();
  await page.evaluate(() => {
    window.addEventListener("message", event => {
      if (event.data?.type === "guard.state") document.body.dataset.received = event.data.payload.state;
    });
  });
  await input.fill("미저장 제목");
  await expect(page.locator("body")).toHaveAttribute("data-received", "dirty");
  const prompts: string[] = [];
  page.on("dialog", async dialog => {
    prompts.push(dialog.type());
    await dialog.accept();
  });
  await page.locator(".portal-account .portal-menu-button").click();
  // Playwright locators wait for an in-flight navigation. Observe the old
  // document before allowing the destination response to commit.
  let inTransit: boolean | undefined;
  await page.exposeFunction("reportLeaving", (safe: boolean) => { inTransit = safe; });
  await page.evaluate(() => {
    const watcher = new MutationObserver(() => {
      const status = [...document.querySelectorAll<HTMLElement>('[role="status"]')]
        .find(node => node.textContent?.includes("다음 화면으로 이동하고 있습니다"));
      if (!status || !status.getClientRects().length) return;
      watcher.disconnect();
      const reload = [...document.querySelectorAll("button")].some(node => node.textContent?.trim() === "새로고침");
      (window as typeof window & { reportLeaving: (safe: boolean) => void }).reportLeaving(!reload);
    });
    watcher.observe(document.body, { childList: true, subtree: true });
  });
  await page.getByRole("button", { name: "로그아웃" }).click({ noWaitAfter: true });
  try { await expect.poll(() => inTransit).toBe(true); }
  finally { resume(); }
  await expect(page).toHaveURL(/\/session-ended$/);
  expect(prompts).toEqual(["confirm"]);
});

test("unsaved app input guards app switching and logout through the shell", async ({ page }) => {
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [app] }) });
  await mockFrames(page, () => [app], () => ({ json: { title: "저장된 제목" } }));
  const logouts: string[] = [];
  page.on("request", (r) => {
    if (new URL(r.url()).pathname === "/auth/logout") logouts.push(r.method());
  });
  await page.goto("/environments/dev/apps/shell-app");
  // The app reports its input state from its own frame; the shell decides from it.
  const input = page.frameLocator("iframe.app-frame").getByLabel("문서 제목");
  await expect(input).toHaveValue("저장된 제목");
  await input.fill("미저장 제목");
  const rail = page.locator("#platform-navigation");
  await page.context().route("https://console.example.test/**", (route) =>
    route.fulfill({ contentType: "text/html", body: "<p>관리 콘솔</p>" }),
  );
  await (await openNewTab(page, rail.getByRole("link", { name: "관리 콘솔", exact: true }))).close();
  await expect(input).toHaveValue("미저장 제목");
  await rail.getByRole("link", { name: "홈", exact: true }).click();
  await expect(page).toHaveURL(/\/environments\/dev$/);
  await expect(page.locator("iframe.app-frame")).toBeHidden();
  page.once("dialog", (dialog) => dialog.dismiss());
  await page.locator(".portal-account .portal-menu-button").click();
  await page.getByRole("button", { name: "로그아웃" }).click();
  expect(logouts).toEqual([]);
  const tabs = page.getByRole("navigation", { name: "열린 앱" });
  await expect(tabs).toHaveCount(0);
  await page.locator(".shell-header").getByRole("button", { name: "열린 앱 1 앱 전환" }).click();
  await page.getByRole("menuitem", { name: /셸 검증 앱.*저장 미확인/ }).click();
  await expect(input).toHaveValue("미저장 제목");
  page.once("dialog", async dialog => {
    expect(dialog.message()).toContain("저장하지 않은 제목");
    await dialog.dismiss();
  });
  await tabs.getByRole("button", { name: "셸 검증 앱 닫기" }).click();
  await expect(input).toHaveValue("미저장 제목");
  page.once("dialog", dialog => dialog.accept());
  await tabs.getByRole("button", { name: "셸 검증 앱 닫기" }).click();
  await expect(page.locator("iframe.app-frame")).toHaveCount(0);
});

test("the security settings start the password change on this origin only", async ({ page }) => {
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [] }) });
  await page.route("**/api/v1/me/sessions", (route) => route.fulfill({ json: { items: [] } }));
  await page.goto("/settings/security");
  const origin = new URL(page.url()).origin;
  // It replaces this page like sign-out does; it is not a new tab.
  await page.getByRole("button", { name: "비밀번호 변경" }).click();
  await expect(page).toHaveURL(`${origin}/auth/password`);

  // An address on another origin is never offered.
  await page.unroute("**/auth/options");
  await page.route("**/auth/options", async (route) => {
    const origin = new URL(route.request().url()).origin;
    await route.fulfill({
      json: {
        surface: "portal",
        portalOrigin: origin,
        devPortalOrigin: "https://dev-portal.example.test",
        consoleOrigin: "https://console.example.test",
        developmentLogin: false,
        developmentOrigin: origin,
        accounts: [],
        oauthUrl: "/auth/login",
        passwordUrl: "https://attacker.invalid/auth/password",
      },
    });
  });
  await page.goto("/settings/security");
  await expect(page.getByRole("heading", { name: "보안" })).toBeVisible();
  await expect(page.getByRole("button", { name: "비밀번호 변경" })).toHaveCount(0);
});

test("internal app navigation keeps the session read and unsaved input", async ({ page }) => {
  await mock(page, { me: () => ({ status: 200, json: user }), installations: () => ({ status: 200, json: [app] }) });
  let documentReads = 0;
  const frames = await mockFrames(page, () => [app], (_installation, path) => {
    if (path === "/document") documentReads += 1;
    return { json: { title: "저장된 제목" } };
  });
  const dialogs: string[] = [];
  page.on("dialog", (dialog) => {
    dialogs.push(dialog.message());
    void dialog.dismiss();
  });
  await page.goto("/environments/dev/apps/shell-app");
  const frame = page.frameLocator("iframe.app-frame");
  const input = frame.getByLabel("문서 제목");
  await expect(input).toHaveValue("저장된 제목");
  await input.fill("미저장 제목");
  // The app's own runtime.navigate: no question, the frame stays.
  await frame.getByRole("button", { name: "다음 화면" }).click();
  await expect(page).toHaveURL(/\/environments\/dev\/apps\/shell-app\/next$/);
  expect(dialogs).toEqual([]);
  expect(frames.launches).toBe(1);
  await expect(input).toHaveValue("미저장 제목");
  // Browser history and portal links still ask while input is unsaved.
  await page.goBack();
  await expect.poll(() => dialogs.length).toBe(1);
  await page.locator("#platform-navigation").getByRole("link", { name: "홈", exact: true }).click();
  await expect(page).toHaveURL(/\/environments\/dev$/);
  await page.locator("#platform-navigation").getByRole("link", { name: "셸 검증 앱", exact: true }).click();
  await expect(page).toHaveURL(/\/shell-app\/next$/);
  expect(dialogs).toHaveLength(1);
  await expect(input).toHaveValue("미저장 제목");
  expect(documentReads).toBe(1);
});
