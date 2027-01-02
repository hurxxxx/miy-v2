import { browserUser, mockSurface } from "./browser-surface";
import { test, expect, type Page } from "@playwright/test";
import type { Installation } from "../packages/sdk/src/index";
import { openNewTab } from "./new-tab";
import { mockFrames, type FrameApi, type FrameMockOptions } from "./frame-mock";
import { browserPermissionLabels } from "../web/platform/src/app/browser-permissions";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";

// Exercise media APIs without accessing any system audio or camera hardware.
test.use({ channel: "chromium", launchOptions: { args: ["--use-fake-device-for-media-stream"] } });

test("service health changes independently from process controls", async ({
  page,
}, testInfo) => {
  await mockSurface(page, "console");
  const app: Installation = {
    id: "test-installation",
    appId: "health-probe",
    name: "상태 검증 앱",
    releaseId: "test-release",
    environment: "dev",
    version: "1.0.0",
    dbStatus: "ready",
    runtimeStatus: "running",
    desiredState: "running",
    kind: "docker_app",
    canManage: true,
    health: {
      status: "healthy",
      consecutiveFailures: 0,
      checkedAt: new Date().toISOString(),
      errorCode: null,
    },
    ui: {
      entry: "/unused-manifest.json",
      export: "./AppRoot",
      contractVersion: "miy.ui/v1alpha1",
    },
  };
  let writes = 0;
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.pathname === "/api/v1/me/activity") {
      expect(request.method()).toBe("POST");
      expect(request.headers()["x-miy-csrf"]).toBe("fixture");
      return route.fulfill({ status: 204 });
    }
    if (request.method() !== "GET") writes++;
    const value =
      url.pathname === "/api/v1/me"
        ? browserUser(route, { id: "fixture", name: "검증 관리자", admin: true, csrf: "fixture" })
        : url.pathname === "/api/v1/installations"
          ? [app]
          : url.pathname === "/api/v1/runtime/installations"
            ? [{ ...app, appDisabled: false, canOpen: true }]
            : url.pathname === "/api/v1/apps/health-probe"
              ? { app: { id: app.appId, name: app.name, distribution: "organization", disabled: false }, installations: [{ ...app, canOpen: true }] }
              : url.pathname === "/api/v1/apps" ? { apps: [], nextCursor: null } : [];
    await route.fulfill({ json: value });
  });
  await page.goto("/environments/dev");
  const status = page.getByRole("status", { name: "앱 실행 및 서비스 상태" });
  await expect(status).toContainText("컨테이너: running · 서비스: 정상");
  await page.context().route("https://dev-portal.example.test/**", (route) =>
    route.fulfill({ contentType: "text/html", body: "<p>업무 앱</p>" }),
  );
  await (await openNewTab(page, page.getByRole("link", { name: "포털에서 앱 열기", exact: true }))).close();
  app.health = {
    ...app.health!,
    status: "degraded",
    consecutiveFailures: 1,
    errorCode: "health_http_failed",
  };
  await expect(status).toContainText("응답 확인 중 (1/3회 실패)");
  app.health = { ...app.health!, status: "unhealthy", consecutiveFailures: 3 };
  await expect(status).toContainText("컨테이너: running · 서비스: 응답 비정상");
  await expect(page.getByRole("button", { name: "중지", exact: true })).toHaveCount(0);
  await page.getByText("실행 관리", { exact: true }).click();
  await expect(
    page.getByRole("button", { name: "중지", exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "시작", exact: true }),
  ).toHaveCount(0);
  await page.screenshot({
    path: testInfo.outputPath("unhealthy.png"),
    fullPage: true,
  });
  await page.goto("/admin/apps/health-probe/runtime");
  await expect(status).toContainText("서비스: 응답 비정상");
  app.health = {
    ...app.health!,
    status: "healthy",
    consecutiveFailures: 0,
    errorCode: null,
    checkedAt: new Date().toISOString(),
  };
  await expect(status).toContainText("서비스: 정상");
  app.health.checkedAt = new Date(Date.now() - 60000).toISOString();
  await expect(status).toContainText("서비스: 확인 지연");
  app.runtimeStatus = "stopped";
  app.desiredState = "stopped";
  app.health = {
    status: "not_applicable",
    consecutiveFailures: 0,
    checkedAt: null,
    errorCode: null,
  };
  await expect(status).toContainText(
    "컨테이너: stopped · 서비스: 검사 대상 아님",
  );
  await expect(
    page.getByRole("button", { name: "시작", exact: true }),
  ).toBeVisible();
  expect(writes).toBe(0);
});

const app = (page: Page) => page.frameLocator("iframe.app-frame:visible");
// Load a real Federation module in its frame, with synthetic API data and no platform writes.
async function appHarness(page: Page, options: FrameMockOptions = {}, api?: FrameApi) {
  await mockSurface(page);
  const first: Installation = {
    id: "10000000-0000-4000-8000-000000000001",
    appId: "first-app",
    name: "첫 번째 앱",
    releaseId: "20000000-0000-4000-8000-000000000001",
    environment: "dev",
    version: "1.0.0",
    dbStatus: "ready",
    runtimeStatus: "running",
    desiredState: "running",
    kind: "docker_app",
    canManage: true,
    health: {
      status: "healthy",
      consecutiveFailures: 0,
      checkedAt: new Date().toISOString(),
      errorCode: null,
    },
    ui: {
      entry: "/artifacts/health-fixture/mf-manifest.json",
      export: "./AppRoot",
      contractVersion: "miy.ui/v1alpha1",
    },
  };
  const second: Installation = {
    ...first,
    id: "10000000-0000-4000-8000-000000000002",
    appId: "second-app",
    name: "두 번째 앱",
    releaseId: "20000000-0000-4000-8000-000000000002",
  };
  const production: Installation = {
    ...first,
    id: "10000000-0000-4000-8000-000000000003",
    environment: "prod",
  };
  const apps = [first, second, production],
    apiCalls: string[] = [];
  let hold: ((route: import("@playwright/test").Route) => void) | undefined;
  await page.route("**/api/**", async (route) => {
    expect(route.request().method()).toBe("GET");
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/installations" && hold) {
      const pending = hold;
      hold = undefined;
      pending(route);
      return;
    }
    await route.fulfill({
      json:
        path === "/api/v1/me"
          ? browserUser(route, { id: "fixture", name: "검증 사용자", admin: true, csrf: "fixture" })
          : path === "/api/v1/installations"
            ? apps
            : { title: "저장된 제목" },
    });
  });
  // Apps run in their own frames; their API reaches this mock by frame origin. A
  // call signed with an old release is refused like the server does (409).
  const frames = await mockFrames(page, () => apps, (installation, path, method, release) => {
    if (release !== installation.releaseId)
      return { status: 409, json: { error: { code: "release_changed_reload_required" } } };
    apiCalls.push(`/api/v1/installations/${installation.id}/api${path}`);
    return api?.(installation, path, method, release) ?? { json: { title: "저장된 제목" } };
  }, options);
  await page.goto("/environments/dev/apps/first-app");
  await expect(app(page).getByLabel("문서 제목")).toHaveValue("저장된 제목");
  return {
    apps,
    first,
    second,
    production,
    apiCalls,
    frames,
    holdNextPoll: () =>
      new Promise<import("@playwright/test").Route>((resolve) => {
        hold = resolve;
      }),
  };
}

async function reopenFrame(page: Page, decision: "accept" | "dismiss", message = "저장하지 않은 제목") {
  const pending = page.waitForEvent("dialog");
  const click = page.getByRole("button", { name: "다시 열기", exact: true }).click();
  const dialog = await pending;
  expect(dialog.type()).toBe("confirm");
  expect(dialog.message()).toContain(message);
  await dialog[decision]();
  await click;
}

test("the browser permission list matches the CLI and core and binds only the app origin", async ({ page }) => {
  const features = (await readFile("crates/miy/src/frame-features.txt", "utf8")).trim().split("\n");
  expect(Object.keys(browserPermissionLabels).sort()).toEqual(features.map(name => "frame:" + name).sort());
  await appHarness(page, { allow: features });
  const origin = await app(page).getByLabel("문서 제목").evaluate(node => new URL(node.ownerDocument.URL).origin);
  expect(origin).not.toBe(new URL(page.url()).origin);
  await expect(page.locator("iframe.app-frame")).toHaveAttribute("allow", features.map(name => name + " " + origin).join("; "));
});

test.describe("browser device delegation", () => {
  test("microphone recording and camera work inside the app, then stop on withdrawal", async ({ page, context }) => {
    await context.grantPermissions(["microphone", "camera", "geolocation"]);
    await context.setGeolocation({ latitude: 37.55, longitude: 127.01 });
    const allow = ["microphone", "camera", "display-capture", "geolocation"];
    await appHarness(page, { allow });
    const tag = page.locator("iframe.app-frame");
    const original = await (await tag.elementHandle()).contentFrame();
    const captured = await app(page).getByLabel("문서 제목").evaluate(async node => {
      const doc = node.ownerDocument;
      const policy = (doc as Document & { featurePolicy: { allowsFeature: (s: string) => boolean } }).featurePolicy;
      const devices = await navigator.mediaDevices.getUserMedia({ audio: true, video: true });
      const audio = new MediaRecorder(new MediaStream(devices.getAudioTracks()));
      const bytes = await new Promise<number>((resolve, reject) => {
        audio.ondataavailable = e => { if (e.data.size > 0) resolve(e.data.size); };
        audio.onerror = reject;
        audio.start(150);
      });
      audio.stop();
      const location = await new Promise<boolean>((resolve, reject) =>
        navigator.geolocation.getCurrentPosition(pos => resolve(pos.coords.latitude === 37.55), reject));
      // Leave a microphone track open so removing the actual frame is necessary.
      const [video] = devices.getVideoTracks();
      return {
        bytes, location, camera: video.readyState === "live" && (video.getSettings().width ?? 0) > 0,
        display: policy.allowsFeature("display-capture"),
        clipboard: policy.allowsFeature("clipboard-read"),
      };
    });
    expect(captured).toMatchObject({ location: true, camera: true, display: true, clipboard: false });
    expect(captured.bytes).toBeGreaterThan(0);
    allow.shift();
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect(tag).toHaveCount(0);
    expect(original?.isDetached()).toBe(true);
    await page.getByRole("button", { name: "다시 열기" }).click();
    await expect(app(page).getByLabel("문서 제목")).toBeVisible();
    const denial = await app(page).getByLabel("문서 제목").evaluate(async () => {
      try {
        const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
        stream.getTracks().forEach(track => track.stop());
        return "allowed";
      } catch (error) { return (error as DOMException).name; }
    });
    expect(denial).toBe("NotAllowedError");
  });

  test("delegation alone cannot override browser refusal", async ({ page, context }) => {
    await context.grantPermissions([]);
    await appHarness(page, { allow: ["microphone", "camera"] });
    const denial = await app(page).getByLabel("문서 제목").evaluate(async () => {
      try {
        const stream = await navigator.mediaDevices.getUserMedia({ audio: true, video: true });
        stream.getTracks().forEach(track => track.stop());
        return "allowed";
      } catch (error) { return (error as DOMException).name; }
    });
    expect(denial).toBe("NotAllowedError");
  });
});

test("browser permissions are withdrawn from an already running document", async ({ page }) => {
  await page.clock.install();
  const allow = ["fullscreen", "clipboard-write"];
  const { frames } = await appHarness(page, { allow });
  const tag = page.locator("iframe.app-frame");
  const original = await (await tag.elementHandle()).contentFrame();
  expect(original).not.toBeNull();
  await expect(tag).toHaveAttribute("allow", /fullscreen .+; clipboard-write /);
  const input = app(page).getByLabel("문서 제목");
  await input.fill("임시 입력");
  // A transport error is not a denial. Recovery clears the warning in place.
  const path = /\/api\/v1\/app-frames\/[a-f0-9-]{36}$/;
  const offline = (route: import("@playwright/test").Route) =>
    route.request().method() === "GET" ? route.fulfill({ status: 503 }) : route.fallback();
  await page.route(path, offline);
  await page.clock.fastForward(10_100);
  await expect(page.getByRole("alert")).toContainText("브라우저 권한을 다시 확인");
  await expect(input).toHaveValue("임시 입력");
  await page.unroute(path, offline);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(page.getByText(/브라우저 권한을 다시 확인/)).toHaveCount(0);
  await expect(input).toHaveValue("임시 입력");
  await page.clock.fastForward(61_000);
  await expect(input).toHaveValue("임시 입력");

  // Any reduction requires replacing the browsing context. Hiding it or
  // editing allow on the existing element does not revoke its privileges.
  allow.shift();
  const closed = page.waitForRequest(r => r.method() === "DELETE" && path.test(r.url()));
  await page.clock.fastForward(10_100);
  await expect(page.getByRole("alert")).toContainText("이 앱 화면을 닫았습니다");
  await closed;
  expect(original?.isDetached()).toBe(true);
  await expect(tag).toHaveCount(0);
  await page.getByRole("button", { name: "다시 열기", exact: true }).click();
  await expect(tag).toHaveAttribute("allow", /^clipboard-write /);
  await expect(input).toHaveValue("저장된 제목");
  expect(frames.launches).toBe(2);
});

test("an explicit loss of frame access closes its delegated document on return", async ({ page }) => {
  await appHarness(page, { allow: ["fullscreen"] });
  await page.route(/\/api\/v1\/app-frames\/[a-f0-9-]{36}$/, route =>
    route.request().method() === "GET" ? route.fulfill({ status: 403 }) : route.fallback());
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(page.getByRole("alert")).toContainText("이 앱 화면을 닫았습니다");
  await expect(page.locator("iframe.app-frame")).toHaveCount(0);
});

test("unconfirmed device permissions expire during a persistent outage", async ({ page }) => {
  await page.clock.install();
  await appHarness(page, { allow: ["fullscreen"] });
  await page.route(/\/api\/v1\/app-frames\/[a-f0-9-]{36}$/, route =>
    route.request().method() === "GET" ? route.abort() : route.fallback());
  await page.clock.fastForward(10_100);
  await expect(page.getByRole("alert")).toContainText("브라우저 권한을 다시 확인");
  await page.clock.fastForward(60_100);
  await expect(page.getByRole("alert")).toContainText("이 앱 화면을 닫았습니다");
  await expect(page.locator("iframe.app-frame")).toHaveCount(0);
});

test("ordinary frames neither poll device permissions nor lose input on focus", async ({ page }) => {
  await page.clock.install();
  let checks = 0;
  page.on("request", request => {
    if (request.method() === "GET" && /\/api\/v1\/app-frames\/[a-f0-9-]{36}$/.test(request.url())) checks++;
  });
  await appHarness(page);
  const input = app(page).getByLabel("문서 제목");
  await input.fill("유지할 입력");
  await page.clock.fastForward(75_000);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(input).toHaveValue("유지할 입력");
  expect(checks).toBe(0);
});

test("absolute frame expiry preserves dirty input until an explicitly confirmed relaunch", async ({ page }) => {
  await page.clock.install();
  const { apiCalls, frames } = await appHarness(page, { tokenLifetimeMs: 20_000, frameLifetimeMs: 20_000 });
  const input = app(page).getByLabel("문서 제목");
  await input.fill("만료 후에도 남을 입력");
  await page.clock.fastForward(20_100);
  await expect(page.getByRole("alert")).toContainText("앱 세션이 끝났습니다");
  await expect(input).toBeVisible();
  await input.selectText();
  expect(await input.evaluate((input: HTMLInputElement) => input.value.slice(
    input.selectionStart ?? 0, input.selectionEnd ?? 0,
  ))).toBe("만료 후에도 남을 입력");
  await expect(input).toHaveValue("만료 후에도 남을 입력");
  expect(frames).toEqual({ launches: 1, portal: 0, exchange: 0 });
  const reads = apiCalls.length;
  await app(page).getByRole("button", { name: "API 확인" }).click();
  await expect(app(page).getByTestId("api-error")).toContainText("frame_session_ended");
  expect(apiCalls).toHaveLength(reads);
  await reopenFrame(page, "dismiss");
  await expect(input).toHaveValue("만료 후에도 남을 입력");
  expect(frames.launches).toBe(1);
  await reopenFrame(page, "accept");
  await expect(input).toHaveValue("저장된 제목");
  await expect(page.getByRole("alert")).toHaveCount(0);
  expect(frames.launches).toBe(2);
});

for (const stage of ["portal", "exchange"] as const) {
  for (const failure of [
    { status: 401, code: "unauthorized", expected: "frame_session_ended", notice: "앱 세션이 끝났습니다" },
    { status: 404, code: "not_found", expected: "frame_session_ended", notice: "앱 세션이 끝났습니다" },
    { status: 403, code: "forbidden", expected: "frame_access_denied", notice: "앱 사용 권한을 확인할 수 없습니다" },
    { status: 409, code: "release_changed_reload_required", expected: "release_changed_reload_required", notice: "앱 상태가 변경되었습니다" },
  ]) {
    test(`frame renewal ${stage} ${failure.status} reports the reason without discarding input`, async ({ page }) => {
      await page.clock.install();
      const { apiCalls, frames } = await appHarness(page, {
        tokenLifetimeMs: 90_000,
        renewal: (current) => current === stage
          ? { status: failure.status, json: { error: { code: failure.code } } }
          : undefined,
      });
      const retained = page.frameLocator("iframe.app-frame");
      const input = retained.getByLabel("문서 제목");
      await input.fill("갱신 거부 중 작성 내용");
      // Exercise the runtime's scheduled renewal, not a synthetic frame.error.
      await page.clock.fastForward(30_100);
      await expect(page.getByText(failure.notice, { exact: false })).toBeVisible();
      await expect(input).toHaveValue("갱신 거부 중 작성 내용");
      const reads = apiCalls.length;
      const probe = retained.locator("button").filter({ hasText: "API 확인" });
      if (failure.status === 403) {
        await expect(page.locator("iframe.app-frame")).toBeHidden();
        await probe.evaluate(button => (button as HTMLButtonElement).click());
      } else {
        await expect(input).toBeVisible();
        await probe.click();
      }
      await expect(retained.getByTestId("api-error")).toContainText(failure.expected);
      expect(apiCalls).toHaveLength(reads);
      expect(frames).toEqual({ launches: 1, portal: 1, exchange: stage === "exchange" ? 1 : 0 });
      if (failure.status !== 409) {
        await reopenFrame(page, "dismiss");
        await expect(input).toHaveValue("갱신 거부 중 작성 내용");
        expect(frames.launches).toBe(1);
      } else {
        await expect(page.getByText("앱 세션이 끝났습니다", { exact: false })).toHaveCount(0);
        const pending = page.waitForEvent("dialog");
        const reload = page.getByRole("button", { name: "새로고침", exact: true }).click();
        const dialog = await pending;
        expect(dialog.type()).toBe("beforeunload");
        await dialog.dismiss();
        await reload;
        await expect(input).toHaveValue("갱신 거부 중 작성 내용");
      }
      await page.clock.fastForward(60_000);
      expect(frames.portal).toBe(1);
    });
  }

  test(`transient ${stage} renewal failure retries without ending or replacing the frame`, async ({ page }) => {
    await page.clock.install();
    const { apiCalls, frames } = await appHarness(page, {
      tokenLifetimeMs: 90_000,
      renewal: (current, attempt) => current === stage && attempt === 1 ? "network_error" : undefined,
    });
    const input = app(page).getByLabel("문서 제목");
    await input.fill("통신 복구 후에도 남을 입력");
    await page.clock.fastForward(30_100);
    await expect.poll(() => frames[stage]).toBe(1);
    await expect(page.getByRole("alert")).toHaveCount(0);
    await expect(input).toHaveValue("통신 복구 후에도 남을 입력");
    await page.clock.fastForward(30_100);
    await expect.poll(() => frames[stage]).toBe(2);
    await expect.poll(() => frames.exchange).toBe(stage === "exchange" ? 2 : 1);
    const reads = apiCalls.length;
    await app(page).getByRole("button", { name: "API 확인" }).click();
    await expect.poll(() => apiCalls.length).toBe(reads + 1);
    await expect(page.getByRole("alert")).toHaveCount(0);
    await expect(input).toHaveValue("통신 복구 후에도 남을 입력");
    expect(frames.launches).toBe(1);
  });
}

test("absolute frame expiry interrupts a pending renewal without accepting a late success", async ({ page }) => {
  await page.clock.install();
  let completeRenewal: ((value: undefined) => void) | undefined;
  const { apiCalls, frames } = await appHarness(page, {
    tokenLifetimeMs: 10_000,
    frameLifetimeMs: 20_000,
    renewal: (stage) => stage === "exchange"
      ? new Promise<undefined>((resolve) => { completeRenewal = resolve; })
      : undefined,
  });
  const input = app(page).getByLabel("문서 제목");
  await input.fill("절대 만료 경계의 입력");
  await page.clock.fastForward(5_100);
  await expect.poll(() => frames.exchange).toBe(1);
  await page.clock.fastForward(15_000);
  await expect(page.getByRole("alert")).toContainText("앱 세션이 끝났습니다");
  completeRenewal!(undefined);
  const reads = apiCalls.length;
  await app(page).getByRole("button", { name: "API 확인" }).click();
  await expect(app(page).getByTestId("api-error")).toContainText("frame_session_ended");
  await expect(input).toHaveValue("절대 만료 경계의 입력");
  expect(apiCalls).toHaveLength(reads);
  expect(frames.launches).toBe(1);
});

test("absolute frame expiry is reported while a transient renewal waits to retry", async ({ page }) => {
  await page.clock.install();
  const { frames } = await appHarness(page, {
    tokenLifetimeMs: 10_000,
    frameLifetimeMs: 20_000,
    renewal: () => "network_error",
  });
  const input = app(page).getByLabel("문서 제목");
  await input.fill("재시도 대기 중 입력");
  await page.clock.fastForward(5_100);
  await expect.poll(() => frames.portal).toBe(1);
  await page.clock.fastForward(15_000);
  await expect(page.getByRole("alert")).toContainText("앱 세션이 끝났습니다");
  await expect(input).toHaveValue("재시도 대기 중 입력");
  await page.clock.fastForward(30_000);
  expect(frames).toEqual({ launches: 1, portal: 1, exchange: 0 });
});

for (const state of ["dirty", "unknown", "clean"] as const) {
  test(`frame relaunch messages preserve ${state} input protection`, async ({ page }) => {
    const { frames } = await appHarness(page);
    const input = app(page).getByLabel("문서 제목");
    if (state !== "clean") await input.fill("재실행 요청 중 입력");
    await input.evaluate((element, { state, origin }) => {
      const frame = element.ownerDocument.defaultView!;
      const post = (type: string, payload: Record<string, unknown>) => frame.parent.postMessage({
        protocol: "miy.frame/v1", id: "relaunch-fixture", type, payload,
      }, origin);
      // Simulate the unknown state of an old SDK and the server's relaunch
      // document. Session failures above always come from the real runtime.
      if (state === "unknown") post("guard.state", { state });
      post("frame.relaunch", {});
    }, { state, origin: new URL(page.url()).origin });
    if (state === "clean") {
      await expect.poll(() => frames.launches).toBe(2);
      await expect(input).toHaveValue("저장된 제목");
      await expect(page.getByRole("alert")).toHaveCount(0);
    } else {
      await expect(page.getByRole("alert")).toContainText("앱을 다시 열어야 합니다");
      await expect(page.getByRole("alert")).toContainText("저장하지 않은 입력이 사라질 수");
      await expect(input).toHaveValue("재실행 요청 중 입력");
      await reopenFrame(page, "dismiss", state === "unknown" ? "저장 상태를 확인할 수 없습니다" : "저장하지 않은 제목");
      await expect(input).toHaveValue("재실행 요청 중 입력");
      expect(frames.launches).toBe(1);
    }
  });
}

test("business API unauthorized responses do not claim that a renewable frame session ended", async ({ page }) => {
  const { frames, apiCalls } = await appHarness(page, {}, (_installation, path) => path === "/probe"
    ? { status: 401, json: { error: { code: "business_login_required" } } }
    : { json: { title: "저장된 제목" } });
  await app(page).getByLabel("문서 제목").fill("업무 권한과 별개인 입력");
  const reads = apiCalls.length;
  await app(page).getByRole("button", { name: "API 확인" }).click();
  await expect(app(page).getByTestId("api-error")).toContainText("business_login_required");
  // An app's own 401 is a business answer: sent once, no renewal.
  expect(apiCalls).toHaveLength(reads + 1);
  expect(frames).toEqual({ launches: 1, portal: 0, exchange: 0 });
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(app(page).getByLabel("문서 제목")).toHaveValue("업무 권한과 별개인 입력");
});

test("a business 401 on a write is never resent", async ({ page }) => {
  const writes: string[] = [];
  const { frames } = await appHarness(page, {}, (_installation, path, method) => {
    if (method === "PUT") {
      writes.push(path);
      // Even an app that copies Core's mark cannot make the runtime resend:
      // app headers never pass the real gateway, and this mock reply has none.
      return { status: 401, json: { error: { code: "external_system_login_required" } } };
    }
    return { json: { title: "저장된 제목" } };
  });
  await app(page).getByLabel("문서 제목").fill("한 번만 저장");
  await app(page).getByRole("button", { name: "저장" }).click();
  await expect(app(page).getByTestId("api-error")).toContainText("external_system_login_required");
  expect(writes).toEqual(["/document"]);
  expect(frames).toEqual({ launches: 1, portal: 0, exchange: 0 });
});

test("a frame credential that Core refused is renewed and the write resent once", async ({ page }) => {
  const writes: string[] = [];
  const { frames } = await appHarness(page, {}, (_installation, path, method) => {
    if (method === "PUT") {
      writes.push(path);
      // Core refused the token before the app saw the request.
      return writes.length === 1
        ? { status: 401, json: { error: { code: "unauthorized" } }, headers: { "x-miy-frame-credential": "rejected" } }
        : { json: { ok: true } };
    }
    return { json: { title: "저장된 제목" } };
  });
  await app(page).getByLabel("문서 제목").fill("갱신 뒤 저장");
  await app(page).getByRole("button", { name: "저장" }).click();
  await expect.poll(() => writes.length).toBe(2);
  await expect(app(page).getByTestId("api-error")).toHaveText("");
  expect(frames).toEqual({ launches: 1, portal: 1, exchange: 1 });
  await expect(app(page).getByLabel("문서 제목")).toHaveValue("갱신 뒤 저장");
});

test("health observations preserve SDK callbacks and unsaved input; release change still blocks APIs", async ({
  page,
}) => {
  const { first, apiCalls } = await appHarness(page);
  const input = app(page).getByLabel("문서 제목");
  await input.fill("미저장 내용");
  const reads = apiCalls.length;
  first.health = {
    ...first.health!,
    status: "degraded",
    consecutiveFailures: 1,
    checkedAt: new Date().toISOString(),
  };
  await expect(
    page.getByRole("status", { name: "앱 이용 안내" }),
  ).toContainText("앱의 응답을 확인하고 있습니다");
  await expect(page.getByText(/컨테이너:|마지막 서비스 검사:|검사 결과:/)).toHaveCount(0);
  await expect(input).toHaveValue("미저장 내용");
  expect(apiCalls.length).toBe(reads);
  first.health = {
    ...first.health,
    status: "healthy",
    consecutiveFailures: 0,
    checkedAt: new Date().toISOString(),
  };
  await expect(
    page.getByRole("status", { name: "앱 이용 안내" }),
  ).toHaveCount(0);
  await expect(input).toHaveValue("미저장 내용");
  expect(apiCalls.length).toBe(reads);
  first.releaseId = "30000000-0000-4000-8000-000000000001";
  await expect(page.getByText("앱 상태가 변경되었습니다")).toBeVisible();
  // The frame's call carries its launched release: refused, and the frame stops.
  await app(page).getByRole("button", { name: "API 확인" }).click();
  await expect(app(page).getByTestId("api-error")).toContainText(
    "release_changed_reload_required",
  );
  await app(page).getByRole("button", { name: "API 확인" }).click();
  await expect(input).toHaveValue("미저장 내용");
  expect(apiCalls.length).toBe(reads);
});

test("the dev portal identifies its environment without switching on desktop or mobile", async ({
  page,
}) => {
  await appHarness(page);
  const badge = page.getByText("테스트 · DEV", { exact: true });
  const switcher = page.getByRole("navigation", { name: "실행 환경", includeHidden: true });
  await expect(badge).toBeVisible();
  await expect(switcher).toHaveCount(0);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("button", { name: "메뉴 열기" }).click();
  await expect(page.locator("#platform-navigation")).toBeVisible();
  await expect(badge).toBeVisible();
  await expect(switcher).toHaveCount(0);
});

for (const target of ["app"] as const) {
  test(`late polling response cannot cross the ${target} boundary`, async ({
    page,
  }) => {
    const harness = await appHarness(page);
    const pending = await harness.holdNextPoll();
    const next = harness.second;
    await page.getByRole("button", {name:"앱 런처"}).click();
    await page.getByRole("dialog", { name: "앱 런처" }).getByRole("link", { name: "두 번째 앱 조직 제작 앱 열기", exact: true }).click();
    await expect(app(page).getByTestId("installation")).toHaveText(next.id);
    harness.first.health = {
      ...harness.first.health!,
      checkedAt: new Date(Date.now() + 5000).toISOString(),
    };
    await pending.fulfill({ json: harness.apps });
    await app(page).getByRole("button", { name: "API 확인" }).click();
    await expect
      .poll(() => harness.apiCalls.at(-1))
      .toBe(`/api/v1/installations/${next.id}/api/probe`);
    await expect(app(page).getByTestId("installation")).toHaveText(next.id);
    await expect(page).toHaveURL(
      new RegExp(`/environments/${next.environment}/apps/${next.appId}$`),
    );
  });
}

test("device approval displays origin/account and sends the typed code with CSRF exactly once", async ({ page }) => {
  await mockSurface(page, "console");
  const id="11111111-2222-4333-8444-555555555555";
  const decisions: unknown[]=[];
  await page.route("**/api/**",async route=>{
    const path=new URL(route.request().url()).pathname;
    if(path==="/api/v1/me") return route.fulfill({json:browserUser(route,{id:"fixture-user",name:"승인할 계정",admin:false,csrf:"fixture-csrf"})});
    if(path===`/api/v1/cli/devices/${id}`) return route.fulfill({json:{status:"pending",expiresIn:300}});
    if(path===`/api/v1/cli/devices/${id}/decision`){
      expect(route.request().headers()["x-miy-csrf"]).toBe("fixture-csrf");
      decisions.push(route.request().postDataJSON());return route.fulfill({json:{approved:true}});
    }
    return route.fulfill({json:[]});
  });
  await page.goto(`/cli/device/${id}`);
  await expect(page.getByRole("heading",{name:"CLI를 내 계정에 연결할까요?"})).toBeVisible();
  await expect(page.locator("main").getByText("승인할 계정",{exact:true})).toBeVisible();
  // The address that the CLI uses, not the address of this console page.
  await expect(page.getByText("portal.example.test",{exact:true})).toBeVisible();
  const approve=page.getByRole("button",{name:"승인",exact:true});
  await expect(approve).toBeDisabled();
  await page.getByLabel("인증 코드").fill("ABCDE-FGHJK");
  await approve.click();
  await expect(page.getByRole("status")).toContainText("승인했습니다");
  expect(decisions).toEqual([{userCode:"ABCDE-FGHJK",decision:"approve"}]);
  await expect(approve).toHaveCount(0);
});

test("production controls confirm the exact target and preserve the inspected expected state", async ({ page }) => {
  await mockSurface(page, "console");
  const app={id:"aaaaaaaa-1111-4222-8333-bbbbbbbbbbbb",appId:"confirmed-app",name:"확인 대상",releaseId:"cccccccc-1111-4222-8333-dddddddddddd",environment:"prod",version:"1.0.0",dbStatus:"ready",runtimeStatus:"running",desiredState:"running",kind:"docker_app",canManage:true,health:{status:"healthy",consecutiveFailures:0,checkedAt:new Date().toISOString()},ui:{entry:"/unused",export:"./AppRoot",contractVersion:"miy.ui/v1alpha1"}};
  const expectedState={target:{appId:app.appId,environment:"prod"},installation:{installationId:app.id,generation:12}};
  const mutations: Record<string,unknown>[]=[];
  await page.route("**/api/**",async route=>{
    const path=new URL(route.request().url()).pathname;
    if(path==="/api/v1/me")return route.fulfill({json:browserUser(route,{id:"fixture",name:"관리자",admin:true,csrf:"fixture-csrf"})});
    if(path==="/api/v1/runtime/installations")return route.fulfill({json:[app]});
    if(path==="/api/v1/apps")return route.fulfill({json:{apps:[],nextCursor:null}});
    if(path.endsWith("/runtime/preflight")){
      expect(route.request().postDataJSON()).toEqual({target:{appId:app.appId,environment:"prod"},action:"stop"});
      return route.fulfill({json:{canSubmit:true,expectedState,changes:["stop_runtime"]}});
    }
    if(path.endsWith("/runtime")){
      mutations.push(route.request().postDataJSON());
      return route.fulfill({status:409,json:{error:{code:"state_changed",message:"state_changed"}}});
    }
    return route.fulfill({json:[]});
  });
  await page.goto("/environments/prod");
  await page.getByRole("button", { name: "실행 관리", exact: true }).click();
  await page.getByRole("button",{name:"중지",exact:true}).click();
  const confirmation=page.getByRole("dialog");
  await expect(confirmation).toContainText("confirmed-app");
  await expect(confirmation).toContainText("prod");
  await confirmation.getByRole("button",{name:"취소"}).click();
  await expect(confirmation).toHaveCount(0);
  await expect(page.getByRole("button",{name:"중지",exact:true})).toBeEnabled();
  expect(mutations).toHaveLength(0);
  await page.getByRole("button",{name:"중지",exact:true}).click();
  await page.getByRole("dialog").getByRole("button",{name:"중지",exact:true}).click();
  await expect(page.getByRole("alert")).toContainText("state_changed");
  expect(mutations).toHaveLength(1);
  expect(mutations[0]).toMatchObject({action:"stop",environment:"prod",expectedState,confirmed:true});
  await expect(page.getByRole("button",{name:"중지",exact:true})).toBeEnabled();
});

const uploadApp = {
  id: "40000000-0000-4000-8000-000000000091",
  appId: "upload-app",
  name: "업로드 앱",
  releaseId: "50000000-0000-4000-8000-000000000091",
  environment: "dev",
  version: "1.0.0",
  dbStatus: "ready",
  runtimeStatus: "running",
  desiredState: "running",
  kind: "docker_app",
  canManage: false,
  panels: [],
  ui: { entry: "/artifacts/health-fixture/mf-manifest.json", export: "./AppRoot", contractVersion: "miy.ui/v1alpha1" },
} as unknown as Installation;

test("fileApi uploads report their progress through the frame runtime", async ({ page }) => {
  await mockSurface(page);
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/me") return route.fulfill({ json: browserUser(route, { id: "u", name: "업로드 사용자", admin: false, csrf: "u-csrf" }) });
    if (path === "/api/v1/installations") return route.fulfill({ json: [uploadApp] });
    return route.fulfill({ json: { title: "저장된 제목" } });
  });
  const uploads: string[] = [];
  await mockFrames(page, () => [uploadApp], (_installation, path, method) => {
    if (path === "/files/upload") uploads.push(method);
    return { json: { title: "저장된 제목" } };
  });
  await page.goto("/environments/dev/apps/upload-app");
  const frame = page.frameLocator("iframe.app-frame");
  await expect(frame.getByLabel("문서 제목")).toHaveValue("저장된 제목");
  await frame.getByRole("button", { name: "업로드" }).click();
  await expect(frame.getByTestId("upload-progress")).toHaveText(/^262144\/262144 완료 200$/);
  expect(uploads).toEqual(["PUT"]);
});

test("approved frame features reach the iframe allow list and portalUrl names the portal address", async ({ page }) => {
  await mockSurface(page);
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/me") return route.fulfill({ json: browserUser(route, { id: "u", name: "기능 사용자", admin: false, csrf: "u-csrf" }) });
    if (path === "/api/v1/installations") return route.fulfill({ json: [uploadApp] });
    return route.fulfill({ json: { title: "저장된 제목" } });
  });
  // A feature outside the platform's list never reaches the attribute.
  await mockFrames(page, () => [uploadApp], () => ({ json: { title: "저장된 제목" } }), { allow: ["clipboard-write", "unknown", "microphone *", "camera; usb *", "clipboard-write"] });
  await page.goto("/environments/dev/apps/upload-app");
  const frame = page.frameLocator("iframe.app-frame");
  await expect(frame.getByLabel("문서 제목")).toHaveValue("저장된 제목");
  const frameOrigin = new URL(await frame.getByTestId("portal-url").evaluate((node) => node.ownerDocument.URL)).origin;
  await expect(page.locator("iframe.app-frame")).toHaveAttribute("allow", `clipboard-write ${frameOrigin}`);
  const origin = new URL(page.url()).origin;
  await expect(frame.getByTestId("portal-url")).toHaveText(`${origin}/environments/dev/apps/upload-app/shared?x=1`);
});

test("a native frame download can recheck an unavailable receipt without downloading twice", async ({ page }) => {
  await mockSurface(page);
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/me") return route.fulfill({ json: browserUser(route, { id: "u", name: "받기 사용자", admin: false, csrf: "u-csrf" }) });
    if (path === "/api/v1/installations") return route.fulfill({ json: [uploadApp] });
    return route.fulfill({ json: { title: "저장된 제목" } });
  });
  await mockFrames(page, () => [uploadApp], () => ({ json: { title: "저장된 제목" } }));
  let downloads = 0;
  let statusReads = 0;
  let receipt: "pending" | "unavailable" | "sent" = "pending";
  const server = createServer((request, response) => {
    const url = new URL(request.url ?? "/", "http://127.0.0.1:18190");
    if (url.pathname.endsWith("/status")) {
      if (request.headers.authorization !== `Bearer miy_frame_${"t".repeat(43)}`) {
        response.writeHead(401).end();
        return;
      }
      statusReads += 1;
      response.setHeader("Content-Type", "application/json");
      if (receipt === "unavailable") {
        response.writeHead(404).end(JSON.stringify({ error: { code: "not_found" } }));
        return;
      }
      response.end(JSON.stringify({ status: receipt }));
      return;
    }
    if (url.searchParams.get("track") !== "1") {
      response.writeHead(400).end();
      return;
    }
    downloads += 1;
    response.setHeader("Content-Type", "application/octet-stream");
    response.setHeader("Content-Disposition", 'attachment; filename="receipt.bin"');
    response.end("receipt test");
  });
  // A browser's native download can bypass Playwright's routing hooks.
  server.listen(18190, "127.0.0.1");
  await once(server, "listening");
  try {
    await page.route("**/_miy/downloads/**", (route) => route.continue());
    await page.goto("/environments/dev/apps/upload-app");
    const frame = page.frameLocator("iframe.app-frame");
    const received = page.waitForEvent("download");
    await frame.getByRole("button", { name: "다운로드 확인", exact: true }).click();
    await expect(frame.getByTestId("download-progress")).toHaveText("전송 확인 중");
    const file = await received;
    expect(file.suggestedFilename()).toBe("receipt.bin");
    expect(await readFile(await file.path(), "utf8")).toBe("receipt test");
    await expect.poll(() => statusReads).toBeGreaterThan(0);
    receipt = "unavailable";
    await expect(frame.getByTestId("download-progress")).toHaveText("전송 확인 실패");
    receipt = "sent";
    await frame.getByRole("button", { name: "다운로드 상태 다시 확인" }).click();
    await expect(frame.getByTestId("download-progress")).toHaveText("전송 확인됨");
    expect(downloads).toBe(1);
  } finally {
    server.close();
    server.closeAllConnections();
    await once(server, "close");
  }
});
