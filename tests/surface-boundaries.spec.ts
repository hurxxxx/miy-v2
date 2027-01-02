import { test, expect, type Page } from "@playwright/test";
import { browserOptions, browserUser, defaultPreferences, mockSurface } from "./browser-surface";
import { openNewTab } from "./new-tab";

// Mocked presentation/routing checks only. Backend purpose/Origin enforcement is
// verified independently against the isolated core; these are not server auth proof.
const user = {
  id: "developer",
  name: "사내 개발 담당자",
  csrf: "fixture-csrf",
  admin: false,
};
const app = {
  id: "fixture-installation",
  appId: "ledger",
  name: "<script>회사 장부</script>",
  releaseId: "fixture-release",
  environment: "prod",
  version: "9.8.7",
  kind: "docker_app",
  distribution: "default_official",
  dbStatus: "ready",
  runtimeStatus: "running",
  desiredState: "running",
  canManage: true,
  appDisabled: false,
  canOpen: true,
  ui: {
    entry: "/artifacts/untrusted/mf-manifest.json",
    export: "./AppRoot",
    contractVersion: "miy.ui/v1alpha1",
  },
};

async function setup(page: Page, surface: "portal" | "dev_portal" | "console") {
  await mockSurface(page, surface);
  const reads: string[] = [];
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    reads.push(path);
    if (path === "/api/v1/me")
      return route.fulfill({ json: browserUser(route, user) });
    if (
      path === "/api/v1/installations" ||
      path === "/api/v1/runtime/installations"
    )
      return route.fulfill({ json: [app] });
    if (path === "/api/v1/apps")
      return route.fulfill({
        json: {
          apps: [{ id: "new-app", name: "아직 설치하지 않은 담당 앱", distribution: "optional_official", disabled: false }],
          nextCursor: null,
        },
      });
    return route.fulfill({
      status: 404,
      json: { error: { code: "not_found" } },
    });
  });
  return reads;
}

test("console distinguishes the last healthy release from a failed promotion requiring recovery", async ({ page }) => {
  await setup(page, "console");
  const attempted = "d1f1b488-1111-4111-8111-223344556677";
  await page.route("**/api/v1/runtime/installations", (route) => route.fulfill({ json: [{
    ...app, canOpen: false, desiredState: "stopped", runtimeStatus: "recovery_required",
    lastOperation: { id: "job", action: "promote", status: "failed", releaseId: attempted },
  }] }));
  await page.goto("/environments/prod");
  await expect(page.getByText("마지막 정상 v9.8.7")).toBeVisible();
  await expect(page.getByText(attempted)).toBeVisible();
  await expect(page.getByText("복구 필요", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "시작", exact: true })).toHaveCount(0);
});

test("portal shows business apps without management controls or operational metadata", async ({
  page,
}) => {
  const reads = await setup(page, "portal");
  await page.goto("/environments/prod?surface=console");
  await expect(
    page.getByRole("heading", { name: "업무 홈", exact: true }),
  ).toBeVisible();
  // Business pages name the environment only where it can be confused: the dev portal, the console and apps.
  await expect(page.getByText("운영 · PROD", { exact: true })).toHaveCount(0);
  await expect(page.getByRole("navigation", { name: "실행 환경", includeHidden: true })).toHaveCount(0);
  const appLink = page.locator("#my-shortcuts").getByRole("link", { name: app.name + " 열기", exact: true });
  await expect(appLink).toBeVisible();
  // Same-origin app navigation stays in this tab; only other origins open a new tab.
  await expect(appLink).not.toHaveAttribute("target");
  await expect(appLink).toHaveAttribute("href", "/environments/prod/apps/ledger");
  await expect(
    page.getByRole("button", { name: /중지|재시작|제거|시작/ }),
  ).toHaveCount(0);
  await expect(page.getByText("DB ready", { exact: true })).toHaveCount(0);
  await expect(page.getByText("v9.8.7", { exact: true })).toHaveCount(0);
  await page.locator(".portal-account .portal-menu-button").click();
  await expect(
    page.locator(".portal-account").getByRole("link", { name: "관리 콘솔", exact: true }),
  ).toHaveAttribute("href", "https://console.example.test/environments/prod");
  await expect(
    page.getByRole("link", { name: "플랫폼 관리", exact: true }),
  ).toHaveCount(0);
  expect(reads).not.toContain("/api/v1/runtime/installations");
  expect(reads).not.toContain("/api/v1/apps");
  await page.context().route("https://console.example.test/**", (route) =>
    route.fulfill({ contentType: "text/html", body: "<p>관리 콘솔</p>" }),
  );
  await (await openNewTab(page, page.locator(".portal-account").getByRole("link", { name: "관리 콘솔", exact: true }))).close();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("button", { name: "메뉴 열기" }).click();
  await expect(page.locator("#platform-navigation")).toBeVisible();
  await expect(page.locator("#platform-navigation").getByRole("link", { name: "관리 콘솔", exact: true })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "실행 환경", includeHidden: true })).toHaveCount(0);
});

test("the app library identifies the distribution of each visible release", async ({ page }) => {
  await setup(page, "portal");
  await page.route("**/api/v1/installations", (route) =>
    route.fulfill({ json: [
      { ...app, id: "planner", appId: "planner", name: "일정" },
      { ...app, id: "plm", appId: "plm", name: "제품 설계", distribution: "optional_official" },
      { ...app, id: "local", appId: "local", name: "현장 점검", distribution: "organization" },
    ] }),
  );
  await page.goto("/environments/prod/apps/planner");
  await page.getByRole("button", { name: "앱 런처" }).click();
  for (const [distribution,name] of [
    ["기본 제공 앱", "일정"], ["공식 업무 앱", "제품 설계"], ["조직 제작 앱", "현장 점검"],
  ]) {
    await expect(page.getByRole("dialog", { name: "앱 런처" }).getByRole("link", { name: name + " " + distribution + " 열기", exact: true })).toContainText(distribution);
  }

});

test("a non-admin console user sees manageable apps, including disabled and uninstalled apps", async ({
  page,
}) => {
  const reads = await setup(page, "console");
  await page.route("**/api/v1/runtime/installations", (route) =>
    route.fulfill({ json: [{ ...app, appDisabled: true, canOpen: false }] }),
  );
  await page.goto("/environments/prod");
  await expect(
    page.getByRole("heading", { name: "내가 관리하는 앱", exact: true }),
  ).toBeVisible();
  await expect(page.getByText("회사 사용 중지", { exact: true })).toBeVisible();
  await expect(
    page.getByRole("button", { name: "중지", exact: true }),
  ).toBeVisible();
  const official = page.getByRole("region", { name: "공식 앱" });
  await expect(official).toContainText("아직 설치하지 않은 담당 앱");
  await expect(official).toContainText("공식 업무 앱");
  await expect(official.getByRole("link")).toHaveCount(0);
  await expect(
    page.getByRole("link", { name: /포털에서 앱 열기/ }),
  ).toHaveCount(0);
  await expect(
    page.getByRole("link", { name: "플랫폼 관리", exact: true }),
  ).toHaveCount(0);
  await expect(
    page.getByRole("heading", { name: app.name, exact: true }),
  ).toBeVisible();
  await expect(page.locator("main script")).toHaveCount(0);
  expect(reads).not.toContain("/api/v1/installations");
  await page.context().route("https://portal.example.test/**", (route) =>
    route.fulfill({ contentType: "text/html", body: "<p>업무 포털</p>" }),
  );
  await (await openNewTab(page, page.getByRole("link", { name: "업무 포털", exact: true }))).close();
  await page.goto("/admin");
  await expect(
    page.getByRole("heading", { name: "관리자 권한이 필요합니다" }),
  ).toBeVisible();
});

test("console environment lists uninstalled official apps and excludes removed test installations for its environment", async ({
  page,
}) => {
  await setup(page, "console");
  const removed = {
    ...app,
    id: "removed-dev-installation",
    appId: "archived-test",
    name: "정리한 테스트 앱",
    environment: "dev",
    distribution: "organization",
    runtimeStatus: "removed",
    desiredState: "removed",
  };
  await page.route("**/api/v1/me", (route) =>
    route.fulfill({ json: browserUser(route, { ...user, admin: true }) }),
  );
  await page.route("**/api/v1/runtime/installations", (route) =>
    route.fulfill({ json: [
      removed,
      { ...removed, id: "running-prod-installation", environment: "prod", runtimeStatus: "running", desiredState: "running" },
    ] }),
  );
  await page.route("**/api/v1/apps?*", (route) =>
    route.fulfill({ json: {
      apps: [
        { id: "official-docs", name: "공식 문서", distribution: "optional_official", disabled: false },
        { id: removed.appId, name: removed.name, distribution: "organization", disabled: false },
        { id: "not-deployed", name: "설치 대기 중인 조직 앱", distribution: "organization", disabled: false },
      ],
      nextCursor: null,
    } }),
  );

  await page.goto("/environments/dev");
  await expect(page.getByRole("heading", { name: "테스트 환경 설치", exact: true })).toBeVisible();
  await page.getByRole("button", { name: /^공식 앱/ }).click();
  await expect(page.getByRole("heading", { name: "공식 앱", exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: "공식 문서", exact: true })).toHaveAttribute("href", "/admin/apps/official-docs/installations?environment=dev");
  await expect(page.getByText("미설치", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: /^조직 앱/ }).click();
  const pendingApp = page.getByRole("link", { name: "설치 대기 중인 조직 앱" });
  await expect(pendingApp).toBeVisible();
  await expect(pendingApp).toHaveCSS("text-decoration-line", "underline");
  await expect(pendingApp).toHaveAttribute("href", "/admin/apps/not-deployed/installations?environment=dev");
  await expect(page.getByText(removed.name, { exact: false })).toHaveCount(0);
  await page.getByRole("button", { name: /^공식 앱/ }).click();

  await page.setViewportSize({ width: 360, height: 800 });
  const official = page.getByRole("region", { name: "공식 앱" });
  await expect(official.getByRole("link", { name: "공식 문서", exact: true })).toBeVisible();
  expect(await official.evaluate((section) => section.scrollWidth <= section.clientWidth)).toBe(true);

  await page.goto("/environments/prod");
  await expect(page.getByRole("heading", { name: new RegExp(removed.name) })).toBeVisible();
  await page.getByRole("button", { name: /^공식 앱/ }).click();
  await expect(official.getByRole("link")).toHaveAttribute("href", "/admin/apps/official-docs/installations?environment=prod");
});

test("organization catalog settings link is distinct from the adjacent app name without color", async ({ page }) => {
  await setup(page, "console");
  const appInstanceId = "40000000-0000-4000-8000-000000000009";
  const other = "40000000-0000-4000-8000-000000000010";
  await page.route("**/api/v1/me", (route) =>
    route.fulfill({ json: browserUser(route, { ...user, developerSettingsApps: [appInstanceId, other] }) }),
  );
  await page.route("**/api/v1/apps?*", (route) => route.fulfill({ json: {
    apps: [
      { id: "inventory", name: "재고 관리", appInstanceId, distribution: "organization" },
      { id: "orders", name: "주문 관리", appInstanceId: other, distribution: "organization" },
    ], nextCursor: null,
  } }));
  await page.route("**/api/v1/app-instances/" + appInstanceId + "/developer-settings", (route) => route.fulfill({ json: {
    settings: { devVisibility: "private", iconKey: null }, icons: ["puzzle"], name: "재고 관리",
  } }));
  await page.goto("/environments/dev");
  const catalog = page.getByRole("region", { name: "등록된 담당 앱" });
  await expect(catalog.getByRole("link", { name: "주문 관리 앱 설정" })).toBeVisible();
  const link = catalog.getByRole("link", { name: "재고 관리 앱 설정" });
  await expect(link).toHaveAttribute("href", "/developer/apps/" + appInstanceId + "/settings");
  await expect(link).toHaveCSS("text-decoration-line", "underline");
  await link.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "재고 관리 설정", exact: true })).toBeVisible();
});

test("organization catalog remains visible when the installation list is unavailable", async ({ page }) => {
  await setup(page, "console");
  await page.route("**/api/v1/runtime/installations", (route) => route.fulfill({ status: 503, json: {} }));
  await page.route("**/api/v1/apps?*", (route) => route.fulfill({ json: {
    apps: [{ id: "inventory", name: "재고 관리", distribution: "organization" }], nextCursor: null,
  } }));
  await page.goto("/");
  const catalog = page.getByRole("region", { name: "등록된 담당 앱" });
  await expect(catalog).toContainText("재고 관리");
  await expect(catalog).toContainText("설치 상태를 확인할 수 없습니다.");
});

// Legacy /apps paths are dev apps (dev portal); prod apps open on the prod portal.
for (const [path, portal] of [
  ["/apps/ledger/nested", "https://dev-portal.example.test"],
  ["/environments/prod/apps/ledger/nested", "https://portal.example.test"],
] as const) {
  test(`console rejects business route ${path} before importing the remote runtime`, async ({
    page,
  }) => {
    const reads = await setup(page, "console");
    const loaded: string[] = [];
    page.on("request", (request) =>
      loaded.push(new URL(request.url()).pathname),
    );
    await page.goto(`${path}?surface=portal&next=https://attacker.invalid`);
    await expect(
      page.getByRole("heading", { name: "업무 앱은 포털에서 열어 주세요" }),
    ).toBeVisible();
    await expect(
      page.getByRole("link", { name: "업무 포털에서 열기" }),
    ).toHaveAttribute("href", `${portal}${path}`);
    expect(reads.filter((entry) => entry !== "/api/v1/me")).toEqual([]);
    expect(
      loaded.filter(
        (entry) =>
          entry.startsWith("/artifacts/") || /\/AppView[-.]/.test(entry),
      ),
    ).toEqual([]);
    await expect(page.locator("iframe")).toHaveCount(0);
    await page.context().route(`${portal}/**`, (route) =>
      route.fulfill({ contentType: "text/html", body: "<p>업무 앱</p>" }),
    );
    await (await openNewTab(page, page.getByRole("link", { name: "업무 포털에서 열기" }))).close();
  });
}

for (const path of [
  "/admin",
  "/admin/users",
  "/admin/apps/ledger/access",
  "/cli/authorize/fixture-id",
  "/cli/device/fixture-id",
  "/cli/sessions",
  "/join",
  "/reset-password",
]) {
  test(`portal sends ${path} to the fixed console without forwarding redirect input`, async ({
    page,
  }) => {
    const reads = await setup(page, "portal");
    await page.route("https://console.example.test/**", (route) =>
      route.fulfill({ contentType: "text/html", body: "<p>신뢰 콘솔</p>" }),
    );
    await page.goto(
      `${path}?next=https://attacker.invalid&surface=console#credential`,
    );
    await expect(page).toHaveURL(`https://console.example.test${path}`);
    expect(
      reads.filter((entry) =>
        /approve|decision|registrations|users/.test(entry),
      ),
    ).toEqual([]);
  });
}

test("missing or mismatched server surface configuration fails before loading an app", async ({
  page,
}) => {
  await setup(page, "console");
  await page.route("**/auth/options", (route) =>
    route.fulfill({
      json: { ...browserOptions(route), surface: "unexpected" },
    }),
  );
  await page.goto("/apps/ledger");
  await expect(page.getByRole("alert")).toContainText(
    "서버에 연결하지 못했습니다",
  );
  await expect(
    page.getByRole("link", { name: "업무 포털에서 열기" }),
  ).toHaveCount(0);
  await page.unroute("**/auth/options");
  await mockSurface(page, "portal");
  await page.route("**/api/v1/me", (route) =>
    route.fulfill({
      json: { ...browserUser(route, user), browserPurpose: "console" },
    }),
  );
  await page.reload();
  await expect(page.getByRole("alert")).toContainText(
    "서버에 연결하지 못했습니다",
  );
  await expect(page.locator(".miy-app-root")).toHaveCount(0);
});

test("the prod portal sends dev app paths to the dev portal before sign-in or any app import", async ({
  page,
}) => {
  const loaded: string[] = [];
  page.on("request", (request) => loaded.push(new URL(request.url()).pathname));
  await page.route("**/auth/options", (route) =>
    route.fulfill({ json: browserOptions(route, "portal") }),
  );
  await page.route("**/api/v1/me", (route) =>
    route.fulfill({ status: 401, json: { error: { code: "unauthorized" } } }),
  );
  await page.context().route("https://dev-portal.example.test/**", (route) =>
    route.fulfill({ contentType: "text/html", body: "<p>테스트 포털</p>" }),
  );
  for (const path of ["/environments/dev/apps/ledger", "/apps/ledger"]) {
    await page.goto(`${path}?next=https://attacker.invalid`);
    // Only the path crosses: the query is dropped and no app code is imported.
    await expect(page).toHaveURL(`https://dev-portal.example.test${path}`);
  }
  expect(
    loaded.filter(
      (entry) => entry.startsWith("/artifacts/") || /\/AppView[-.]/.test(entry),
    ),
  ).toEqual([]);
});

test("a server from before the dev portal split keeps both environments on its portal", async ({
  page,
}) => {
  // Deploying this UI ahead of the server transition must not break production.
  await page.route("**/auth/options", (route) => {
    const { devPortalOrigin: _omitted, ...options } = browserOptions(route, "portal");
    return route.fulfill({ json: options });
  });
  await page.route("**/api/**", (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/me") {
      const { portalOrigin, consoleOrigin } = browserOptions(route, "portal");
      return route.fulfill({
        json: { ...user, browserPurpose: "portal", portalOrigin, consoleOrigin, canManageConsole: true },
      });
    }
    return route.fulfill({ json: [] });
  });
  await page.goto("/environments/dev");
  await expect(page).toHaveURL(/\/environments\/dev$/);
  await page.locator(".portal-account .portal-menu-button").click();
  await expect(page.getByRole("button", { name: "로그아웃" })).toBeVisible();
  await page.keyboard.press("Escape");
  const prod = page
    .getByRole("navigation", { name: "실행 환경" })
    .filter({ visible: true })
    .getByRole("link", { name: "운영 영역" });
  await expect(prod).not.toHaveAttribute("target");
  await prod.click();
  await expect(page).toHaveURL(/\/environments\/prod$/);
});

test("a dev portal origin that is missing or shared with another surface is rejected", async ({
  page,
}) => {
  for (const change of [
    (options: Record<string, unknown>) => ({ ...options, devPortalOrigin: undefined }),
    (options: Record<string, unknown>) => ({ ...options, devPortalOrigin: options.portalOrigin }),
    (options: Record<string, unknown>) => ({ ...options, devPortalOrigin: options.consoleOrigin }),
  ]) {
    await page.unroute("**/auth/options");
    await page.route("**/auth/options", (route) =>
      route.fulfill({ json: change(browserOptions(route, "dev_portal")) }),
    );
    await page.goto("/environments/dev");
    await expect(page.getByRole("alert")).toContainText("서버에 연결하지 못했습니다");
    await expect(page.locator(".miy-app-root")).toHaveCount(0);
  }
});

test("console lists and revokes both device and legacy CLI connections with the current CSRF", async ({
  page,
}) => {
  await setup(page, "console");
  const requests: { path: string; csrf?: string }[] = [];
  const expiresAt = new Date(Date.now() + 3600000).toISOString();
  const device = [
    {
      id: "device-id",
      clientName: "회사 CLI",
      createdAt: "2026-11-06T00:00:00Z",
      lastUsedAt: "2026-11-06T00:08:07Z",
      expiresAt,
      revokedAt: null,
    },
  ];
  const legacy = [
    { id: "legacy-id", createdAt: "2026-11-06T00:00:00Z", expiresAt },
  ];
  await page.route("**/api/v1/cli/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    const isLegacy = path.includes("legacy-sessions");
    if (route.request().method() === "DELETE") {
      requests.push({ path, csrf: route.request().headers()["x-miy-csrf"] });
      if (requests.length === 1) return route.fulfill({ status: 503, json: { error: { code: "unavailable" } } });
      if (isLegacy) legacy.splice(0);
      else device.splice(0);
      return route.fulfill({ json: { revoked: true } });
    }
    return route.fulfill({
      json: { sessions: isLegacy ? legacy : device, nextCursor: null },
    });
  });
  await page.goto("/cli/sessions");
  await expect(
    page.getByRole("heading", { name: "내 CLI 연결", exact: true }),
  ).toBeVisible();
  await expect(page.getByText(/miy auth status.*sessionId.*miy --context NAME auth status/)).toBeVisible();
  const connection = page.locator(".registration-row").filter({ hasText: "회사 CLI" });
  await expect(connection.locator("strong")).toContainText("회사 CLI · device-i");
  await expect(connection).toContainText(/마지막 사용.*9:08:07/);
  await expect(connection).not.toContainText("00:08:07Z");
  await expect(connection.getByRole("button")).toHaveAccessibleDescription("회사 CLI · device-i");
  for (const title of ["CLI 로그인 세션", "기존 방식 CLI 연결"]) {
    const panel = page
      .locator(".ui-panel")
      .filter({ has: page.getByRole("heading", { name: title, exact: true }) });
    const revoke = panel.getByRole("button", { name: "연결 철회", exact: true });
    const count = requests.length;
    await revoke.click();
    const dialog = page.getByRole("dialog", { name: "이 CLI 연결을 철회할까요?" });
    await expect(dialog).toContainText(title === "CLI 로그인 세션" ? "device-id" : "legacy-id");
    await expect(dialog).toContainText("다시 사용하려면 로그인해야 합니다.");
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(revoke).toBeFocused();
    expect(requests).toHaveLength(count);
    await revoke.click();
    await dialog.getByRole("button", { name: "연결 철회", exact: true }).dblclick();
    if (title === "CLI 로그인 세션") {
      await expect(panel.getByRole("status").filter({ hasText: "연결을 철회하지 못했습니다" })).toBeFocused();
      await expect(revoke).toBeEnabled();
      expect(requests).toHaveLength(1);
      await revoke.click();
      await dialog.getByRole("button", { name: "연결 철회", exact: true }).click();
    }
    await expect(panel.getByRole("status").filter({ hasText: "CLI 연결을 철회했습니다." })).toBeFocused();
    await expect(
      panel.getByText("표시할 연결이 없습니다.", { exact: true }),
    ).toBeVisible();
  }
  expect(requests).toEqual([
    { path: "/api/v1/cli/sessions/device-id", csrf: "fixture-csrf" },
    { path: "/api/v1/cli/sessions/device-id", csrf: "fixture-csrf" },
    { path: "/api/v1/cli/legacy-sessions/legacy-id", csrf: "fixture-csrf" },
  ]);
});

test("portal root offers only authorized workspaces and keeps the scoped console distinct", async ({ page }) => {
  await setup(page, "portal");
  await page.route("**/auth/options", r => r.fulfill({ json: { ...browserOptions(r), workspaceLauncher: true } }));
  let access = { dev: true, console: "prod" as string | null, codexOrigin: null as string | null };
  await page.route("**/api/v1/me/workspaces", r => r.fulfill({ json: access }));
  await page.goto("/");
  await expect(page.getByRole("heading", { level: 1 })).toContainText("업무 홈");
  // The workspaces are inside the account menu.
  const account = page.locator(".portal-account .portal-menu-button");
  await account.click();
  const choices = page.getByRole("navigation", { name: "업무공간", exact: true });
  const destinations = choices.getByRole("link");
  await expect(destinations).toHaveText(["내 업무 앱", /개발 중인 앱 테스트/, /담당 앱 관리/]);
  await expect(choices.getByRole("link", { name: /담당 앱 관리/ })).toHaveAttribute("href", "https://console.example.test/environments/prod");
  await expect(choices.getByRole("link", { name: /개발 중인 앱 테스트/ })).toHaveAttribute("href", "https://dev-portal.example.test");
  // Each external destination shows the address that it opens.
  await expect(choices.getByText("dev-portal.example.test", { exact: true })).toBeVisible();
  await expect(choices.getByText("console.example.test", { exact: true })).toBeVisible();
  access = { dev: true, console: "admin", codexOrigin: "https://codex.example.test" };
  await page.reload();
  await account.click();
  await expect(destinations).toHaveText(["내 업무 앱", /AI로 앱 만들기/, /개발 중인 앱 테스트/, /사용자·권한 관리/]);
  await expect(choices.getByRole("link", { name: /사용자·권한 관리/ })).toHaveAttribute("href", "https://console.example.test/admin/users");
  await expect(choices.getByRole("link", { name: /AI로 앱 만들기/ })).toHaveAttribute("href", "https://codex.example.test");
  await expect(choices.getByText("codex.example.test", { exact: true })).toBeVisible();
  await expect(choices.getByRole("link", { name: /AI로 앱 만들기/ })).toHaveAttribute("target", "_blank");
  await choices.getByRole("link", { name: "내 업무 앱", exact: true }).click();
  await expect(page).toHaveURL(/\/environments\/prod$/);
  await page.locator(".portal-account .portal-menu-button").click();
  await expect(page.locator(".portal-account").getByRole("link", { name: "관리 콘솔", exact: true }))
    .toHaveAttribute("href", "https://console.example.test/admin");
  access = { dev: false, console: null, codexOrigin: null };
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "업무 홈", exact: true })).toBeVisible();
  await account.click();
  await expect(page.locator(".portal-account").getByRole("link", { name: "내 설정", exact: true })).toBeVisible();
  await expect(choices).toHaveCount(0);
});

test("an empty category layout still groups the visible catalog, without changing personal pins", async ({ page }) => {
  await setup(page, "portal");
  const apps = ["messenger", "whiteboard", "docs", "pms", "plm"].map((key, index) => ({
    ...app, id: "visible-" + index, appId: key, name: key.toUpperCase(), manifestName: key,
  }));
  const hidden = { ...apps[2], id: "hidden", appId: "private", name: "Hidden" };
  await page.route("**/api/v1/installations", r => r.fulfill({ json: apps }));
  await page.route("**/api/v1/me", r => r.fulfill({ json: browserUser(r, {
    ...user, preferences: { ...defaultPreferences, pinnedApps: ["private", "messenger"] },
  }) }));
  await page.route("**/api/v1/me/recent-work", r => r.fulfill({
    json: { apps: [hidden.id, apps[1].id], items: [], coveredHomeCards: [] },
  }));
  let categories: unknown[] = [];
  await page.route("**/api/v1/launcher/categories", r => r.fulfill({ json: { categories } }));
  await page.goto("/");
  // The person's own shortcut comes first; the other apps follow.
  await expect(page.locator("#shortcuts-list .shortcut-tile-name")).toHaveText(["MESSENGER", "WHITEBOARD", "DOCS", "PMS", "PLM"]);
  await page.locator(".rail-main").getByRole("link", { name: "전체 앱", exact: true }).click();
  const edit = page.locator(".desktop-edit");
  await edit.click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(edit).toBeFocused();
  await expect(page.locator(".directory-group h2")).toHaveText([/소통·협업.*2/, /문서·자료.*1/, /기획·운영.*2/]);
  const side = page.locator(".directory-filters");
  await side.getByRole("button", { name: /기획·운영/ }).click();
  await expect(page.locator(".library-results .shortcut-tile-name")).toHaveText(["PMS", "PLM"]);
  await side.getByRole("button", { name: /최근 앱/ }).click();
  await expect(page.locator(".library-results .shortcut-tile-name")).toHaveText(["WHITEBOARD"]);
  await expect(page.getByText("Hidden")).toHaveCount(0);
  categories = [{ id: "team", title: "팀 업무", iconKey: "folder", appIds: ["private", "docs", "pms"] }];
  await page.reload();
  await expect(page.locator(".directory-group h2").first()).toContainText("팀 업무");
  await expect(side).not.toContainText("기획·운영");
  await expect(page.locator(".directory-group").first().locator(".shortcut-tile-name")).toHaveText(["DOCS", "PMS"]);
  await expect(page.locator(".app-directory .shortcut-tile")).toHaveCount(5);
});

test("the start page lists shortcuts first, then the other running apps", async ({ page }) => {
  await setup(page, "portal");
  await page.route("**/auth/options", r => r.fulfill({ json: { ...browserOptions(r), workspaceLauncher: true } }));
  await page.route("**/api/v1/me/workspaces", r => r.fulfill({ json: { dev: true, console: null, codexOrigin: null } }));
  const stopped = { ...app, id: "stopped-installation", appId: "stopped", name: "Stopped", runtimeStatus: "stopped" };
  await page.route("**/api/v1/installations", r => r.fulfill({ json: [app, stopped] }));
  let pinnedApps: string[] = [];
  await page.route("**/api/v1/me", r => r.fulfill({ json: browserUser(r, { ...user, preferences: { ...defaultPreferences, pinnedApps } }) }));
  await page.route("**/api/v1/me/recent-work", r => r.fulfill({ json: { apps: [stopped.id, app.id], items: [], coveredHomeCards: [] } }));
  await page.goto("/");
  const myApps = page.locator(".work-home");
  await expect(myApps.getByRole("heading", { name: "내 앱" })).toBeVisible();
  await expect(myApps.getByRole("link", { name: /Stopped/ })).toHaveCount(0);
  pinnedApps = ["stopped", "ledger"];
  await page.reload();
  await expect(myApps.locator("#shortcuts-list .shortcut-tile-name")).toHaveText(["Stopped", app.name]);
  await expect(myApps.getByRole("link", { name: /Stopped/ })).toHaveCount(0);
  await myApps.getByRole("link", { name: app.name + " 열기", exact: true }).click();
  await expect(page).toHaveURL(/\/environments\/prod\/apps\/ledger$/);
});

test("the business home leads to making an app and lists the apps this person made", async ({ page }) => {
  await setup(page, "portal");
  let making: unknown = { connected: false, apps: [] };
  await page.route("**/api/v1/me/making", r => making ? r.fulfill({ json: making }) : r.fulfill({ status: 503, json: {} }));
  await page.goto("/");
  const maker = page.locator(".make-app");
  await expect(maker.getByRole("listitem")).toHaveCount(3);
  await expect(maker.locator(".is-done")).toHaveCount(0);
  await expect(maker.getByRole("link")).toHaveAttribute("href", "/cli/install");
  await expect(page.locator(".made-apps")).toHaveCount(0);
  const made = (id: string, state: object) => ({ appId: id, appInstanceId: null, appKey: null, name: "앱 " + id, iconKey: null, testable: false, inReview: false, inUse: false, ...state });
  making = { connected: true, apps: [
    made("draft", {}), made("testing", { testable: true }), made("review", { testable: true, inReview: true, inUse: true }), made("used", { testable: true, inUse: true }),
  ] };
  await page.reload();
  await expect(maker.locator(".is-done")).toHaveCount(1);
  const rows = page.locator(".made-apps li");
  await expect(rows).toHaveText([/앱 draft만드는 중/, /앱 testing테스트 중/, /앱 review배포 검토 중/, /앱 used사용 중/]);
  await expect(rows.nth(0).getByRole("link")).toHaveCount(1);
  await expect(rows.nth(1).getByRole("link", { name: /테스트/ })).toHaveAttribute("href", "https://dev-portal.example.test/environments/dev/apps/testing");
  await expect(rows.nth(1).getByRole("link", { name: /고치기/ })).toHaveAttribute("href", "/cli/install#change-app");
  // A failed read hides what is unknown and keeps the way to make an app.
  making = null;
  await page.reload();
  await expect(maker.getByRole("link")).toBeVisible();
  await expect(maker.locator(".is-done")).toHaveCount(0);
  await expect(page.locator(".made-apps")).toHaveCount(0);
});

test("a signed-out portal app link resumes with its query and fragment after sign-in", async ({ page }) => {
  await setup(page, "portal");
  await page.route("**/auth/options", r => r.fulfill({ json: { ...browserOptions(r), workspaceLauncher: true } }));
  let signedIn = false;
  await page.route("**/api/v1/me", r => signedIn ? r.fulfill({ json: browserUser(r, user) }) : r.fulfill({ status: 401 }));
  await page.route("**/auth/login", async r => {
    signedIn = true;
    await r.fulfill({ status: 302, headers: { location: "/" } });
  });
  const direct = "/environments/prod/apps/ledger/overview?view=open#today";
  await page.goto(direct);
  await page.locator('a[href="/auth/login"]').click();
  await expect(page).toHaveURL(url => url.pathname + url.search + url.hash === direct);
  await expect(page.getByRole("navigation", { name: "업무공간", exact: true })).toHaveCount(0);
});

for (const [surface, target] of [
  ["portal", "/environments/prod/apps/ledger/overview?view=open#today"],
  ["portal", "/environments/prod/library?q=ledger"],
  ["dev_portal", "/settings/profile"],
  ["console", "/admin/users?view=list#team"],
] as const) {
  test(`an existing SSO session opens a ${surface} bookmark without a login click (${target})`, async ({ page }) => {
    await setup(page, surface);
    await page.route("**/auth/options", r => r.fulfill({ json: { ...browserOptions(r, surface), checkSso: true } }));
    let checks = 0;
    await page.route("**/api/v1/me", r => checks ? r.fulfill({ json: browserUser(r, user) }) : r.fulfill({ status: 401 }));
    await page.route("**/auth/login?prompt=none", r => {
      checks++;
      return r.fulfill({ status: 303, headers: { location: "/?login=checked" } });
    });
    await page.goto(target);
    await expect.poll(() => checks).toBe(1);
    await expect(page).toHaveURL(url => url.pathname + url.search + url.hash === target);
    await expect(page.locator(".login-card")).toHaveCount(0);
    await page.reload();
    await expect(page.locator(".shell")).toBeVisible();
    expect(checks).toBe(1);
  });
}

test("a guest goes straight to the sign-in form after one silent check and returns to the original page", async ({ page }) => {
  await setup(page, "portal");
  await page.route("**/auth/options", r => r.fulfill({ json: { ...browserOptions(r), checkSso: true } }));
  let checks = 0;
  let signedIn = false;
  await page.route("**/api/v1/me", r => signedIn ? r.fulfill({ json: browserUser(r, user) }) : r.fulfill({ status: 401 }));
  await page.route("**/auth/login?prompt=none", r => {
    checks++;
    return r.fulfill({ status: 303, headers: { location: "/?login=checked" } });
  });
  await page.route("**/auth/login", r => {
    signedIn = true;
    return r.fulfill({ status: 303, headers: { location: "/" } });
  });
  const target = "/environments/prod/apps/ledger/overview?view=open#today";
  await page.goto(target);
  await expect(page.locator(".shell")).toBeVisible();
  await expect(page).toHaveURL(url => url.pathname + url.search + url.hash === target);
  await expect(page.locator(".login-card")).toHaveCount(0);
  expect(checks).toBe(1);
  expect(signedIn).toBe(true);
});

test("a sign-out or a failed sign-in stops at the login page instead of opening the form again", async ({ page }) => {
  await setup(page, "portal");
  await page.route("**/auth/options", r => r.fulfill({ json: { ...browserOptions(r), checkSso: true } }));
  await page.route("**/api/v1/me", r => r.fulfill({ status: 401 }));
  let redirects = 0;
  await page.route("**/auth/login*", r => { redirects++; return r.abort(); });
  for (const result of ["signed-out", "expired", "forbidden", "unavailable", "signing-out"]) {
    await page.goto("/?login=" + result);
    await expect(page.getByRole("link", { name: "로그인", exact: true })).toBeVisible();
  }
  expect(redirects).toBe(0);
});

test("my profile distinguishes active groups, a failed read and no assignments without saving edits", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setup(page, "portal");
  let state = "assigned";
  let changes = 0;
  page.on("request", request => { if (request.method() === "PATCH") changes++; });
  await page.route("**/api/v1/me/memberships", route => {
    expect(route.request().method()).toBe("GET");
    if (state === "failed") return route.fulfill({ status: 503, json: { error: { code: "unavailable" } } });
    return route.fulfill({ json: state === "assigned"
      ? { primary: "제품 개발실", manual: ["설계 검토자", "업무 앱 실습"] }
      : { primary: null, manual: [] } });
  });
  await page.goto("/settings/profile");
  const mine = page.getByRole("group", { name: "내 소속" });
  await expect(mine).toContainText("제품 개발실");
  await expect(mine).toContainText("설계 검토자");
  await expect(mine).toContainText("업무 앱 실습");
  const refresh = mine.getByRole("button", { name: "소속 새로고침" });
  const name = page.getByRole("textbox", { name: "표시 이름" });
  await name.fill("아직 저장하지 않은 이름");
  state = "failed";
  await refresh.click();
  await expect(mine.getByRole("alert")).toContainText("소속을 확인하지 못했습니다");
  await expect(mine).not.toContainText("제품 개발실");
  await expect(mine).not.toContainText("없음");
  state = "none";
  await refresh.click();
  await expect(mine.getByText("없음", { exact: true })).toHaveCount(2);
  await expect(name).toHaveValue("아직 저장하지 않은 이름");
  expect(changes).toBe(0);
});

test("development request history opens from the managed app and follows current access", async ({ page }) => {
  await setup(page, "console");
  const row = { ...app, appInstanceId: "40000000-0000-4000-8000-000000000011", environment: "dev" };
  await page.route("**/api/v1/runtime/installations", route => route.fulfill({ json: [row] }));
  let reads = 0;
  let summaryOnly = false;
  await page.route("**/app-instances/*/promotion-requests", route => {
    reads++;
    const pending = { id: "request", status: "pending", summary: "승인 검토 중", submittedAt: "2026-12-19T03:00:00Z" };
    return route.fulfill({ json: { requests: summaryOnly ? [pending] : [
      { ...pending, actor: "developer", releaseVersion: "1.0.0", releaseId: row.releaseId,
        status: "rejected", reason: "수량이 비어 있는 경우를 확인해 주세요." },
    ] } });
  });
  await page.goto("/environments/dev");
  const button = page.getByRole("button", { name: /운영 신청 이력/ });
  await expect(button).toBeVisible();
  expect(reads).toBe(0);
  await button.click();
  const dialog = page.getByRole("dialog", { name: /운영 신청 이력/ });
  await expect(dialog).toContainText("수량이 비어");
  summaryOnly = true;
  await dialog.getByRole("button", { name: "이력 새로고침" }).click();
  await expect(dialog).toContainText("이력을 불러오지 못했습니다");
  await expect(dialog).not.toContainText("수량이 비어");
  await page.keyboard.press("Escape");
  row.canManage = false;
  await page.reload();
  await expect(page.locator(".app-card").first()).toBeVisible();
  await expect(button).toHaveCount(0);
});

test("a dev co-developer sees the latest promotion result without private diagnostics", async ({ page }) => {
  await setup(page, "console");
  const status = { releaseId: app.releaseId, status: "failed" };
  const row: Record<string, unknown> = { ...app, environment: "dev", promotionOutcome: status };
  const managed: Record<string, unknown>[] = [row, { ...app, id: "other-prod", appId: "other", version: "8.0.1" }];
  await page.route("**/api/v1/runtime/installations", route => route.fulfill({ json: managed }));
  await page.goto("/environments/dev");
  const notice = page.locator(".managed-review-notice");
  await expect(notice).toContainText("최근 신청 결과");
  await expect(notice).toContainText("운영 배포 9.8.7 실패");
  await expect(notice).toContainText("배포 관리자");
  await expect(notice).not.toContainText("신청자에게");
  await expect(notice).not.toContainText("8.0.1");
  await expect(notice).not.toContainText("SQLSTATE");

  row.promotionOutcome = { ...status, migrationFailure: {
    version: 5, fileName: "0005_limit.sql", sqlState: "55P03", rolledBack: true,
  } };
  await page.reload();
  await expect(notice).toContainText("0005_limit.sql");
  await expect(notice).toContainText("55P03");
  await expect(notice).toContainText("DB 잠금");
  await expect(notice).toContainText("별도 배포");
  await expect(notice).not.toContainText("운영에서 실행 중");

  // A direct deployment can succeed after the reviewed job failed. Only
  // the matching, readable prod installation supplies a running version.
  managed.push({ ...app, id: "ledger-prod", canManage: false });
  await page.reload();
  await expect(notice).toContainText("최근 신청 결과");
  await expect(notice).not.toContainText("운영에서 실행 중");
  managed[2].canManage = true;
  await page.reload();
  await expect(notice).toContainText("운영 배포 9.8.7 실패");
  await expect(notice).toContainText("운영에서 실행 중인 버전 9.8.7");
  managed[2].runtimeStatus = "stopped";
  await page.reload();
  await expect(notice).toContainText("최근 신청 결과");
  await expect(notice).not.toContainText("운영에서 실행 중");

  row.promotionOutcome = { ...status, releaseId: "older-release" };
  await page.reload();
  await expect(page.locator(".app-card")).toBeVisible();
  await expect(notice).toHaveCount(0);
});

test("developers can withdraw a queued dev job and see when the worker has already claimed it", async ({ page }) => {
  await setup(page, "console");
  const queued = { status: "queued", step: "queued", canCancel: true, createdAt: new Date().toISOString(), finishedAt: null as string | null, errorCode: null as string | null, version: null };
  const jobs = [
    { ...queued, id: "a3c90000-0000-4000-8000-000000000001", appId: "tetris", name: "테트리스", kind: "build" },
    { ...queued, id: "a3c90000-0000-4000-8000-000000000002", appId: "puzzle", name: "퍼즐", kind: "deployment" },
  ];
  await page.route("**/api/v1/dev/jobs", route => route.fulfill({ json: { jobs } }));
  await page.route("**/api/v1/dev/jobs/*/cancel", async route => {
    expect(route.request().method()).toBe("POST");
    expect(route.request().headers()["x-miy-csrf"]).toBe(user.csrf);
    const job = jobs.find(job => route.request().url().endsWith(`/${job.id}/cancel`))!;
    job.canCancel = false;
    if (job.kind === "build") {
      job.step = "cancelled";
      job.status = "failed";
      job.errorCode = "job_cancelled";
      job.finishedAt = new Date().toISOString();
      return route.fulfill({ json: { id: job.id, status: "cancelled" } });
    }
    job.step = "prepare_image";
    job.status = "running";
    return route.fulfill({ status: 409, json: { error: { code: "job_not_cancellable" } } });
  });
  await page.goto("/environments/dev");
  const region = page.getByRole("region", { name: "내 dev 빌드·배포" });
  const current = region.getByRole("list", { name: "진행 중이거나 확인할 작업" });
  const build = current.getByRole("listitem").filter({ hasText: "테트리스" });
  const deployment = current.getByRole("listitem").filter({ hasText: "퍼즐" });
  await expect(deployment).not.toContainText("단계");
  await build.getByRole("button", { name: "작업 취소" }).click();
  // A withdrawn job is finished: it leaves the first screen for the folded history.
  await expect(region.getByRole("status")).toContainText("테트리스 작업을 취소했습니다");
  await expect(build).toHaveCount(0);
  await deployment.getByRole("button", { name: "작업 취소" }).click();
  await expect(region.getByRole("status")).toContainText("이미 처리된");
  await expect(deployment).toContainText("단계 prepare_image");
  await expect(region.getByRole("button", { name: "작업 취소" })).toHaveCount(0);
  await region.getByRole("button", { name: "완료 이력 보기 (1건)" }).click();
  const cancelled = region.getByRole("list", { name: "완료 이력" }).getByRole("listitem");
  await expect(cancelled).toContainText("취소됨");
  await expect(cancelled).not.toContainText("job_cancelled");
});

test("the dev job list opens on unfinished work and unresolved failures and folds finished jobs away", async ({ page }) => {
  await setup(page, "console");
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  const ago = (hours: number) => new Date(Date.now() - hours * 3600_000).toISOString();
  const job = (id: string, appId: string, name: string, kind: string, hours: number, result: Record<string, unknown>) => ({
    id: `${id}-0000-4000-8000-000000000000`, appId, name, kind, canCancel: false, createdAt: ago(hours + 0.1), finishedAt: ago(hours),
    errorCode: null, version: null, ...result,
  });
  const done = { status: "succeeded", step: "ready" };
  const finished = [
    job("11111111", "plm", "PLM", "build", 2, { ...done, version: "0.1.7" }),
    job("22222222", "docs", "문서", "build", 3, done),
    // Replaced by the later successful build of the same app.
    job("33333333", "docs", "문서", "build", 4, { status: "failed", step: "failed", errorCode: "build_failed" }),
    // Still that app's latest build, but older than a week.
    job("44444444", "board", "게시판", "build", 8 * 24, { status: "failed", step: "failed", errorCode: "build_failed" }),
  ];
  let jobs = finished;
  await page.route("**/api/v1/dev/jobs", route => route.fulfill({ json: { jobs } }));
  await page.goto("/environments/dev");
  const region = page.getByRole("region", { name: "내 dev 빌드·배포" });
  const toggle = region.getByRole("button", { name: "완료 이력 보기 (4건)" });
  await expect(region).toContainText("진행 중이거나 확인할 작업이 없습니다.");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(region.getByRole("listitem")).toHaveCount(0);

  jobs = [job("55555555", "plm", "PLM", "deployment", 1, { status: "failed", step: "health_check", errorCode: "docker_unavailable" }), ...finished];
  await region.getByRole("button", { name: "새로고침" }).click();
  const current = region.getByRole("list", { name: "진행 중이거나 확인할 작업" }).getByRole("listitem");
  await expect(current).toHaveCount(1);
  await expect(current).toContainText("PLM · 배포");
  await expect(current).toContainText("실패");
  await expect(current).toContainText("단계 health_check");
  await expect(current).toContainText("오류 docker_unavailable");
  await expect(region).not.toContainText("진행 중이거나 확인할 작업이 없습니다.");

  await toggle.click();
  const history = region.getByRole("list", { name: "완료 이력" });
  await expect(region.getByRole("button", { name: "완료 이력 접기" })).toHaveAttribute("aria-expanded", "true");
  await expect(history.getByRole("listitem")).toHaveCount(4);
  const build = history.getByRole("listitem").filter({ hasText: "PLM" });
  await expect(build).toContainText("완료");
  await expect(build).toContainText("v0.1.7");
  // Finished rows carry no internal step code and only the short job ID.
  await expect(build).not.toContainText("ready");
  await expect(build).not.toContainText("11111111-0000");
  await build.getByRole("button", { name: "작업 ID 11111111 복사" }).click();
  await expect(region.getByRole("status")).toContainText("11111111-0000-4000-8000-000000000000");
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("11111111-0000-4000-8000-000000000000");
});

for (const admin of [true, false]) {
  test("desktop console shares the compact portal shell, scoped commands and account menu " + (admin ? "with" : "without") + " admin access", async ({ page }) => {
    const reads = await setup(page, "console");
    await page.route("**/api/v1/me", (route) =>
      route.fulfill({ json: browserUser(route, { ...user, admin, name: "홍길동".repeat(12) }) }),
    );
    await page.route("**/api/v1/cli/install", (route) =>
      route.fulfill({ json: { schemaVersion: 1, serverUrl: "https://portal.example.test",
        cliVersion: "0.28.1", commands: { unix: "install", windows: "install", login: "miy auth login" } } }),
    );
    await page.goto("/cli/install#maintenance");
    await expect(page.getByRole("article")).toHaveAccessibleName("업데이트와 연결 관리");
    const header = page.locator("header.shell-header");
    const rail = page.locator("#platform-navigation");
    const links = header.locator(".portal-page-nav");
    await expect(page.getByRole("article")).toHaveAccessibleName("업데이트와 연결 관리");
    for (const width of [1024, 1280, 1440, 1920]) {
      await page.setViewportSize({ width, height: 800 });
      await expect(rail).toHaveCSS("width", "48px");
      await expect(header).toHaveCSS("height", "68px");
      await expect(header.locator(".portal-avatar")).toBeVisible();
      await expect(header.locator(".env-switch-header")).toBeVisible();
      await expect(links.getByRole("link", { name: "내 CLI 연결" })).toHaveAttribute("href", "/cli/sessions");
      await expect(links.locator('a[href="/admin"]')).toHaveCount(admin ? 1 : 0);
      await expect(rail.locator('a[href="/admin"]')).toHaveCount(admin ? 1 : 0);
      expect(await header.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    }
    await expect(page.locator(".portal-library-link, .rail-launcher, .open-app-switcher, .app-display-actions, iframe.app-frame")).toHaveCount(0);
    await rail.getByRole("link", { name: "내 CLI 연결" }).focus();
    await expect(page.locator(".rail-tooltip")).toContainText("내 CLI 연결");
    await header.locator(".portal-search-trigger").click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog.getByText("플랫폼 관리", { exact: true })).toHaveCount(admin ? 1 : 0);
    await expect(dialog.getByText("앱 만들기", { exact: true })).toBeVisible();
    await page.keyboard.press("Escape");
    const account = header.locator(".portal-account");
    await account.getByRole("button").click();
    await expect(account.getByRole("link", { name: "업무 포털" })).toHaveAttribute("href", "https://dev-portal.example.test/environments/dev");
    await expect(account.getByRole("button", { name: "로그아웃" })).toBeVisible();
    await page.keyboard.press("Escape");
    expect(reads).not.toContain("/api/v1/me/workspaces");
  });
}
