import { test, expect, type Page } from "@playwright/test";
import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { delimiter, join, resolve } from "node:path";
import { openNewTab } from "./new-tab";

// UI-5: the new shell against the real core server (current source) and a
// disposable database, using the explicit loopback development login.
// Not covered here: OIDC/Keycloak login, deployed Docker apps and remote app UIs.

// Development login returns to the platform home; then open the target page.
type Surface = "portal" | "dev_portal" | "console";
async function serverOrigins(page: Page) {
  return (await (await page.request.get("/auth/options")).json()) as Record<"portalOrigin" | "devPortalOrigin" | "consoleOrigin", string>;
}
async function signIn(page: Page, label: RegExp, path?: string, surface: Surface = "portal") {
  const origins = await serverOrigins(page);
  const origin = { portal: origins.portalOrigin, dev_portal: origins.devPortalOrigin, console: origins.consoleOrigin }[surface];
  await page.goto(origin + "/");
  await page.getByRole("button", { name: label }).click();
  await expect(page.getByRole("button", { name: /계정 메뉴$/ })).toBeVisible();
  if (path) await page.goto(origin + path);
}

test("anonymous visitors see the login screen backed by server options", async ({ page }) => {
  await page.goto("/environments/dev");
  await expect(page.getByRole("heading", { name: "로그인" })).toBeVisible();
  for (const label of ["관리자로 시작", "개발자", "사용자 A", "사용자 B"])
    await expect(page.getByRole("button", { name: new RegExp(label) })).toBeVisible();
  expect((await page.request.get("/api/v1/me")).status()).toBe(401);
});

test("admin signs in, sees an empty launcher, real directory data and survives reload", async ({ page }) => {
  await signIn(page, /관리자로 시작/);
  await expect(page.locator("header")).toContainText("admin");
  await expect(page.getByText("아직 사용할 수 있는 앱이 없습니다.")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  const rail = page.locator("#platform-navigation");
  const consolePage = await openNewTab(page, rail.getByRole("link", { name: "관리 콘솔", exact: true }));
  await consolePage.getByRole("button", { name: /관리자로 시작/ }).click();
  await expect(consolePage).toHaveURL(/\/admin$/);
  await expect(consolePage.getByRole("heading", { name: "플랫폼 관리" })).toBeVisible();
  const adminNav = consolePage.getByRole("navigation", { name: "플랫폼 관리" });
  await expect(consolePage.getByRole("heading", { name: "앱 등록 승인 대기" })).toBeVisible();
  await expect(consolePage.getByRole("heading", { name: "릴리스 권한 승인 대기" })).toBeVisible();
  await adminNav.getByRole("link", { name: "사용자", exact: true }).click();
  await expect(consolePage).toHaveURL(/\/admin\/users$/);
  await expect(consolePage.getByText("alice", { exact: true })).toBeVisible();
  await consolePage.reload();
  await expect(consolePage.getByText("alice", { exact: true })).toBeVisible();
  await adminNav.getByRole("link", { name: "개요", exact: true }).click();
  await consolePage.reload();
  await expect(consolePage.getByRole("heading", { name: "플랫폼 관리" })).toBeVisible();
  await consolePage.getByRole("link", { name: "운영 영역", exact: true }).click();
  await expect(consolePage).toHaveURL(/\/environments\/prod$/);
  await expect(consolePage.getByRole("heading", { name: "내가 관리하는 앱", exact: true })).toBeVisible();
  const portalPage = await openNewTab(consolePage, consolePage.getByRole("link", { name: "업무 포털", exact: true }));
  await expect(portalPage.getByRole("heading", { name: "업무 홈", exact: true })).toBeVisible();
  await portalPage.close();
  await consolePage.close();
});

test("organization changes appear in the linked user directory and audit", async ({ page }) => {
  const { consoleOrigin } = await serverOrigins(page);
  const address = `${consoleOrigin}/admin/users?q=alice`;
  const listingReads: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/api/v1/runtime/installations") listingReads.push(request.url());
  });
  await page.goto(address);
  await page.getByRole("button", { name: /관리자로 시작/ }).click();
  await expect(page).toHaveURL(address);
  await expect(page.locator(".user-account")).toHaveCount(1);
  await expect(page.locator(".user-account")).toContainText("alice");
  await page.getByRole("link", { name: "조직도", exact: true }).click();
  const name = "브라우저 검증 조직";
  await page.getByRole("button", { name: "조직 만들기" }).click();
  await page.getByLabel("이름", { exact: true }).fill(name);
  await page.getByRole("button", { name: "만들기", exact: true }).click();
  await expect(page).toHaveURL(/\/admin\/organization\?group=[0-9a-f-]+$/);
  const detail = page.getByRole("region", { name: `${name} 구성원` });
  await detail.getByRole("combobox", { name: "주 소속으로 지정할 사용자" }).fill("alice");
  await detail.getByRole("option", { name: /^alice \(/ }).click();
  await detail.getByRole("button", { name: "주 소속 지정" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "주 소속 지정" }).click();
  await expect(detail.getByRole("listitem")).toContainText("alice");
  await page.getByRole("link", { name: "이 조직의 사용자 보기" }).click();
  await expect(page).toHaveURL(/\/admin\/users\?organization=[0-9a-f-]+$/);
  await expect(page.locator(".user-account")).toHaveCount(1);
  await expect(page.locator(".user-account")).toContainText("alice");
  await page.getByRole("link", { name: "감사", exact: true }).click();
  await expect(page.getByText("주 소속 지정", { exact: true })).toBeVisible();
  expect(listingReads).toHaveLength(0);
});

test("a new owner registration is already approved and the catalog opens access by instance", async ({ page }) => {
  await signIn(page, /관리자로 시작/, "/admin", "console");
  const { consoleOrigin } = await serverOrigins(page);
  const { csrf, id } = await (await page.request.get(consoleOrigin + "/api/v1/me")).json();
  const registration = await page.request.post(consoleOrigin + "/api/v1/app-registrations", {
    data: { appKey: "console-regression-app", name: "소유자 확인 앱" },
    headers: { origin: consoleOrigin, "x-miy-csrf": csrf },
  });
  expect(registration.ok()).toBeTruthy();
  const registered = await registration.json();
  expect(registered).toMatchObject({
    appKey: "console-regression-app", status: "approved", ownerSubject: id, requestedBy: id, devVisibility: "private",
  });
  expect(registered.appInstanceId).toMatch(/^[0-9a-f-]{36}$/);
  await page.reload();
  await expect(page.getByRole("heading", { name: "앱 등록 승인 대기" })).toBeVisible();
  await page.getByRole("link", { name: "등록 신청 보기" }).click();
  await expect(page).toHaveURL(/\/admin\/apps#registration-requests$/);
  await expect(page.locator(".registration-row").filter({ hasText: registered.name })).toHaveCount(0);
  await page.getByRole("link", { name: registered.name, exact: true }).click();
  await expect(page).toHaveURL(consoleOrigin + "/admin/apps/" + registered.appInstanceId);
  await expect(page.getByRole("heading", { name: registered.name, exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "앱 접근", exact: true })).toBeVisible();
});

test("the business portal tells each person only what they are making themselves", async ({ page, playwright }) => {
  await signIn(page, /개발자/, "/", "console");
  const { portalOrigin, devPortalOrigin, consoleOrigin } = await serverOrigins(page);
  const name = "만드는 앱 " + Date.now();
  const registration = await page.request.post(consoleOrigin + "/api/v1/app-registrations", {
    headers: { origin: consoleOrigin, "x-miy-csrf": (await (await page.request.get(consoleOrigin + "/api/v1/me")).json()).csrf },
    data: { appKey: "making-" + Date.now(), name },
  });
  expect(registration.ok()).toBe(true);
  await signIn(page, /개발자/);
  const mine = await (await page.request.get(portalOrigin + "/api/v1/me/making")).json();
  expect(mine.apps.filter((app: { name: string }) => app.name === name))
    .toMatchObject([{ testable: false, inReview: false, inUse: false }]);
  await page.goto(portalOrigin + "/");
  await expect(page.locator(".made-apps li").filter({ hasText: name })).toContainText("만드는 중");
  // Another origin never answers, and nobody sees another person's app here, an administrator included.
  await signIn(page, /개발자/, undefined, "dev_portal");
  for (const origin of [devPortalOrigin, consoleOrigin])
    expect((await page.request.get(origin + "/api/v1/me/making")).status()).toBe(403);
  const other = await playwright.request.newContext();
  expect((await other.get(portalOrigin + "/api/v1/me/making")).status()).toBe(401);
  await other.dispose();
  await page.context().clearCookies();
  await signIn(page, /관리자로 시작/);
  const theirs = await page.request.get(portalOrigin + "/api/v1/me/making");
  expect(theirs.ok()).toBe(true);
  expect(await theirs.text()).not.toContain(name);
});

test("a development admin cannot grant production deploy but can grant and revoke use", async ({ page }) => {
  await signIn(page, /관리자로 시작/, "/admin/apps", "console");
  await page.getByRole("button", { name: "등록 신청 보기" }).click();
  await page.getByText("앱 등록 전 개인 권한", { exact: true }).click();
  const user = page.getByRole("combobox", { name: "사용자", exact: true });
  await user.fill("alice");
  await page.getByRole("option", { name: /^alice \(/ }).click();
  await page.getByLabel("앱 ID").fill("missing-app");
  await page.getByRole("combobox", { name: "환경", exact: true }).selectOption("prod");
  await page.getByRole("combobox", { name: "권한", exact: true }).selectOption("deploy");
  await page.getByRole("button", { name: "권한 적용" }).click();
  const dialog = page.getByRole("dialog", { name: "운영 배포 권한을 부여할까요?" });
  await expect(dialog).toContainText("비공개 개발 앱을 포함해 모든 개발·운영 앱");
  await expect(dialog).toContainText("선택한 앱에만");
  const [denied] = await Promise.all([
    page.waitForResponse((r) => r.url().endsWith("/api/v1/grants") && r.request().method() === "PUT"),
    dialog.getByRole("button", { name: "권한 부여" }).click(),
  ]);
  expect(denied.request().headers()["x-miy-csrf"]).toBeTruthy();
  expect(denied.request().postDataJSON()).toMatchObject({
    appId: "missing-app", environment: "prod", permission: "deploy", enabled: true,
  });
  expect(denied.status()).toBe(403);
  await expect(page.locator("p[role=status]")).toContainText("현재 세션에서는 권한을 변경할 수 없습니다");
  const { consoleOrigin } = await serverOrigins(page);
  const lookup = await page.request.get(consoleOrigin + "/api/v1/grants?appId=missing-app&environment=prod");
  expect(lookup.status()).toBe(200);
  expect((await lookup.json()).grants).toEqual([]);

  await page.getByRole("combobox", { name: "권한", exact: true }).selectOption("use");
  await page.getByRole("button", { name: "권한 적용" }).click();
  const use = page.getByRole("dialog", { name: "운영 사용 권한을 부여할까요?" });
  const [response] = await Promise.all([
    page.waitForResponse(r => r.url().endsWith("/api/v1/grants") && r.request().method() === "PUT"),
    use.getByRole("button", { name: "권한 부여" }).click(),
  ]);
  expect(response.request().headers()["x-miy-csrf"]).toBeTruthy();
  expect(response.request().postDataJSON()).toEqual({ ...denied.request().postDataJSON(), permission: "use" });
  // A pre-registration grant is inactive until the app exists.
  expect(response.status()).toBe(200);
  await expect(page.locator("p[role=status]")).toHaveText("권한을 변경했습니다.");

  // Only simulate the failed directory. Grant lookup, confirmation, the
  // mutation and the subsequent read use the real console and database.
  await page.route("**/api/v1/users/directory*", route =>
    route.fulfill({ status: 503, json: { error: { code: "unavailable" } } }));
  await page.reload();
  await page.getByRole("button", { name: "등록 신청 보기" }).click();
  await page.getByText("앱 등록 전 개인 권한", { exact: true }).click();
  const granted = response.request().postDataJSON();
  await page.getByLabel("앱 ID").fill(granted.appId);
  await page.getByLabel("계정 ID", { exact: true }).fill(granted.userId);
  await page.getByRole("combobox", { name: "환경", exact: true }).selectOption("prod");
  await page.getByRole("combobox", { name: "권한", exact: true }).selectOption("use");
  const revoke = page.getByRole("button", { name: "회수", exact: true });
  await revoke.click();
  const confirm = page.getByRole("dialog", { name: "운영 사용 권한을 회수할까요?" });
  await expect(confirm).toContainText(granted.userId);
  const [removed] = await Promise.all([
    page.waitForResponse(r => r.url().endsWith("/api/v1/grants") && r.request().method() === "PUT"),
    confirm.getByRole("button", { name: "권한 회수" }).click(),
  ]);
  expect(removed.status()).toBe(200);
  expect(removed.request().postDataJSON()).toEqual({ ...granted, enabled: false });
  await revoke.click();
  await expect(page.getByText(/일치하는 개인 권한을 찾지 못했습니다/)).toBeVisible();
});

test("a regular user gets only what the server allows", async ({ page }) => {
  await signIn(page, /사용자 A/);
  await expect(page.locator("#platform-navigation").getByRole("link", { name: "플랫폼 관리" })).toHaveCount(0);
  await page.goto("/admin/apps/absent/access");
  await expect(page).toHaveURL((await serverOrigins(page)).consoleOrigin + "/admin/apps/absent/access");
  await page.getByRole("button", { name: /사용자 A/ }).click();
  await expect(page.getByRole("button", { name: /계정 메뉴$/ })).toBeVisible();
  await page.goto((await serverOrigins(page)).consoleOrigin + "/admin");
  await expect(page.getByRole("heading", { name: "관리자 권한이 필요합니다" })).toBeVisible();
  const origins = await serverOrigins(page);
  for (const path of ["/api/v1/users", "/api/v1/users/directory", "/api/v1/admin/overview"]) {
    expect((await page.request.get(origins.consoleOrigin + path)).status()).toBe(403);
  }
  // Dev apps live on the dev portal only: the prod portal moves the path there,
  // and the dev portal has its own sign-in.
  await page.goto("/environments/dev/apps/missing-app");
  await expect(page).toHaveURL((await serverOrigins(page)).devPortalOrigin + "/environments/dev/apps/missing-app");
  await signIn(page, /사용자 A/, "/environments/dev/apps/missing-app", "dev_portal");
  await expect(page.getByRole("heading", { name: "앱에 접근할 수 없습니다" })).toBeVisible();
  for (const origin of [origins.portalOrigin, origins.devPortalOrigin]) {
    for (const path of ["/api/v1/users", "/api/v1/users/directory", "/api/v1/admin/overview"]) {
      expect((await page.request.get(origin + path)).status()).toBe(403);
    }
  }
  await page.goto("/environments/stage");
  await expect(page.getByText("존재하지 않는 실행 환경입니다")).toBeVisible();
});

test("CLI device approval completes end to end through the new shell", async ({ page, playwright, baseURL }) => {
  const client = await playwright.request.newContext({ baseURL });
  const started = await client.post("/auth/cli/device", {
    data: { clientId: randomUUID(), clientName: "Server UI regression" },
  });
  expect(started.status()).toBe(200);
  const device = await started.json();
  await page.goto(device.verificationPath);
  await page.getByRole("button", { name: /사용자 A/ }).click();
  await expect(page).toHaveURL(new RegExp(`${device.verificationPath}$`));
  await expect(page.getByRole("heading", { name: "CLI를 내 계정에 연결할까요?" })).toBeVisible();
  await expect(page.locator("main").getByText("alice", { exact: true })).toBeVisible();
  const approve = page.getByRole("button", { name: "승인", exact: true });
  await expect(approve).toBeDisabled();
  await page.getByLabel("인증 코드").fill(device.userCode);
  await approve.click();
  await expect(page.getByRole("status")).toContainText("승인했습니다");
  const exchange = await client.post("/auth/cli/token", {
    data: { grantType: "device_code", id: device.id, deviceCode: device.deviceCode },
  });
  expect(exchange.status()).toBe(200);
  expect((await exchange.json()).status).toBe("approved");
  await client.dispose();
});

// The real CLI of this source. Only the OS browser launcher is replaced: it
// writes down the address, which the test opens in its own browser.
async function startCli(dir: string, origin: string) {
  mkdirSync(dir, { recursive: true });
  const opened = join(dir, "opened");
  for (const name of ["open", "xdg-open"]) {
    writeFileSync(join(dir, name), '#!/bin/sh\nprintf "%s" "$1" > "$MIY_FIXTURE_OPENED"\n');
    chmodSync(join(dir, name), 0o755);
  }
  const env: NodeJS.ProcessEnv = {
    ...process.env, PATH: dir + delimiter + process.env.PATH, DISPLAY: ":fixture", MIY_FIXTURE_OPENED: opened,
    MIY_CONFIG_DIR: join(dir, "config"), MIY_CREDENTIAL_BACKEND: "file",
  };
  for (const name of ["MIY_CONTEXT", "SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]) delete env[name];
  function run(...args: string[]) {
    const child = spawn(process.env.MIY_CLI_BINARY ?? resolve("target/debug/miy"), ["--output", "json", "--no-input", ...args],
      { cwd: dir, env, stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    child.stdout.on("data", chunk => stdout += chunk);
    const done = new Promise<{ exit: number | null; data: any; error: any }>(finish =>
      child.on("close", exit => finish({ exit, ...(stdout ? JSON.parse(stdout) : { data: null, error: null }) })));
    return { child, done, output: () => stdout };
  }
  expect((await run("context", "init", "--url", origin).done).exit).toBe(0);
  const login = run("auth", "login", "--agent", "codex");
  await expect.poll(() => existsSync(opened) && readFileSync(opened, "utf8")).toBeTruthy();
  return { run, login, address: readFileSync(opened, "utf8") };
}

test("the real CLI finishes by itself after one browser approval or refusal", async ({ page, baseURL }, info) => {
  test.skip(process.platform === "win32" || existsSync("/.dockerenv"), "needs a replaceable browser launcher");
  const cli = await startCli(info.outputPath("approved"), baseURL!);
  await page.goto(cli.address);
  await page.getByRole("button", { name: /사용자 A/ }).click();
  await expect(page.getByRole("heading", { name: "이 PC를 내 계정에 연결할까요?" })).toBeVisible();
  const panel = page.locator(".cli-approval");
  await expect(panel).toContainText(baseURL!);
  await expect(panel).toContainText("alice");
  await expect(panel).toContainText("miy CLI (Codex)");
  await expect(panel.getByRole("textbox")).toHaveCount(0);
  expect(cli.login.output()).toBe("");
  await page.getByRole("button", { name: "승인", exact: true }).click();
  await expect(page.getByRole("status")).toContainText("연결했습니다");
  await expect(page).toHaveURL(new RegExp("/cli/authorize/[0-9a-f-]{36}$"));
  const result = await cli.login.done;
  expect(result).toMatchObject({ exit: 0, data: { status: "authenticated" } });
  expect(result.data.say).toMatch(new RegExp(`${baseURL} as alice`));
  expect((await cli.run("auth", "status").done).data).toMatchObject({ authenticated: true, sessionId: result.data.sessionId });

  // The business portal notices the connection and the later sign-out.
  const portal = await page.context().newPage();
  await signIn(portal, /사용자 A/);
  const { portalOrigin } = await serverOrigins(portal);
  const connected = async () => (await (await portal.request.get(portalOrigin + "/api/v1/me/making")).json()).connected;
  expect(await connected()).toBe(true);
  expect((await cli.run("auth", "logout").done).exit).toBe(0);
  // An earlier test left another connection of this person: end it in the console.
  const { consoleOrigin } = await serverOrigins(page);
  const headers = { origin: consoleOrigin, "x-miy-csrf": (await (await page.request.get(consoleOrigin + "/api/v1/me")).json()).csrf };
  const list = await (await page.request.get(consoleOrigin + "/api/v1/cli/sessions")).json();
  const active = list.sessions.filter((session: { revokedAt: string | null }) => !session.revokedAt);
  expect(active.map((session: { id: string }) => session.id)).not.toContain(result.data.sessionId);
  expect(await connected()).toBe(active.length > 0);
  for (const session of active)
    expect((await page.request.delete(consoleOrigin + "/api/v1/cli/sessions/" + session.id, { headers })).ok()).toBe(true);
  expect(await connected()).toBe(false);
  await portal.close();

  const refused = await startCli(info.outputPath("refused"), baseURL!);
  await page.goto(refused.address);
  await page.getByRole("button", { name: "거절", exact: true }).click();
  await expect(page.getByRole("status")).toContainText("거절한 요청입니다");
  expect(await refused.login.done).toMatchObject({ exit: 3, error: { code: "login_denied" } });
});

test("approving a login link from another computer gives its sender nothing", async ({ page, baseURL }, info) => {
  test.skip(process.platform === "win32" || existsSync("/.dockerenv"), "needs a replaceable browser launcher");
  // The sender's CLI waits on the sender's own loopback address. The victim's
  // browser resolves 127.0.0.1 to the victim's computer, where nothing listens.
  const sender = await startCli(info.outputPath("sender"), baseURL!);
  const results: string[] = [];
  await page.route(/^http:\/\/127\.0\.0\.1:\d+\/callback\?/, route => {
    results.push(route.request().url());
    return route.abort("connectionrefused");
  });
  await page.goto(sender.address);
  await page.getByRole("button", { name: /사용자 B/ }).click();
  await page.getByRole("button", { name: "승인", exact: true }).click();
  await expect.poll(() => results.length).toBe(1);
  const code = new URL(results[0]!).searchParams.get("code");
  expect(code).toMatch(/^miy_code_/);
  // The server approved it, yet the sender's CLI is still waiting with nothing.
  const origins = await (await page.request.get(baseURL + "/auth/options")).json();
  const path = new URL(sender.address).pathname.replace("/cli/authorize/", "/api/v1/cli/authorizations/");
  expect((await (await page.request.get(origins.consoleOrigin + path)).json()).status).toBe("approved");
  await new Promise(done => setTimeout(done, 1500));
  expect(sender.login.child.exitCode).toBeNull();
  expect(sender.login.output()).toBe("");
  sender.login.child.kill("SIGINT");
  const result = await sender.login.done;
  expect(result).toMatchObject({ exit: 130, error: { code: "login_interrupted" } });
  expect(JSON.stringify(result)).not.toContain(code!);
  expect((await sender.run("auth", "status").done).exit).toBe(3);
  const sessions = await (await page.request.get(origins.consoleOrigin + "/api/v1/cli/sessions")).json();
  expect(sessions.sessions).toEqual([]);
});

test("logout ends the server session and returns to the login screen", async ({ page }) => {
  await signIn(page, /개발자/);
  await page.getByRole("button", { name: /계정 메뉴$/ }).click();
  await Promise.all([
    page.waitForResponse((r) => r.url().endsWith("/auth/logout") && r.status() === 200),
    page.getByRole("button", { name: "로그아웃" }).click(),
  ]);
  // The shell follows the server's redirect itself.
  await expect(page.getByRole("heading", { name: "로그인" })).toBeVisible();
  expect((await page.request.get("/api/v1/me")).status()).toBe(401);
});

test("signed-in CLI install page reads the server guide", async ({ page, baseURL }) => {
  await signIn(page, /사용자 B/);
  await page.locator("#platform-navigation").getByRole("link", { name: "앱 만들기", exact: true }).click();
  await expect(page.getByRole("heading", { name: "내 PC 연결하기", exact: true })).toBeVisible();
  await expect(page.locator(".connect-request pre")).toContainText(baseURL + "/api/v1/cli/agent-setup");
  await page.getByRole("link", { name: "직접 설치하기" }).click();
  await expect(page.getByTestId("cli-install-server")).toHaveText(baseURL!);
});

test("anonymous reports persist once, stay private and support administrator triage", async ({ page, playwright, baseURL }) => {
  const client = await playwright.request.newContext({ baseURL });
  try {
    const input = {
      schemaVersion: 1, id: randomUUID(), message: "Mac 인증 오류\npassword=PRIVATE-SENTINEL\n<script>alert(1)</script>",
      diagnostics: { cliVersion: "0.12.0", bundleVersion: "0.11.0", os: "macos", arch: "aarch64", configSource: "home", executable: "project", lastError: null },
    };
    const endpoint = "/api/v1/support/reports";
    expect((await client.post(endpoint, { data: input, headers: { authorization: "Bearer broken" } })).status()).toBe(201);
    expect((await client.post(endpoint, { data: input })).status()).toBe(200);
    expect((await client.post(endpoint, { data: { ...input, message: "changed" } })).status()).toBe(409);
    expect((await client.get(endpoint)).status()).toBe(403);
    expect((await client.patch(`${endpoint}/${input.id}`, { data: { status: "resolved", note: "", revision: 1 } })).status()).toBe(403);
    expect((await client.post(endpoint, { data: input, headers: { origin: String(baseURL) } })).status()).toBe(403);
    expect((await client.post(endpoint, { data: { ...input, id: randomUUID(), credentials: "disallowed" } })).status()).toBe(422);
    const keyed = { ...input, id: randomUUID(), message: "한😀".repeat(16000) };
    const receiptHeaders = { "x-miy-report-key": randomUUID() };
    expect((await client.post(endpoint, { data: keyed, headers: receiptHeaders })).status()).toBe(201);
    const resultUrl = endpoint + "/result";
    const first = await client.post(resultUrl, { data: keyed, headers: receiptHeaders });
    expect(await first.json()).toEqual({ id: keyed.id, status: "open", result: "" });
    expect((await client.post(resultUrl, { data: keyed })).status()).toBe(404);
    expect((await client.post(resultUrl, { data: keyed, headers: { "x-miy-report-key": randomUUID() } })).status()).toBe(404);
    expect((await client.post(resultUrl, { data: { ...input, message: "wrong receipt" } })).status()).toBe(404);
    expect((await client.post(resultUrl, { data: input, headers: { origin: String(baseURL) } })).status()).toBe(403);
    expect((await client.post(endpoint, { data: { ...input, id: randomUUID(), message: "한".repeat(32001) } })).status()).toBe(400);
    expect((await client.post(endpoint, { data: { ...input, id: randomUUID(), message: "x".repeat(262145) } })).status()).toBe(413);
    const origins = await serverOrigins(page);
    expect((await client.get(origins.consoleOrigin + endpoint)).status()).toBe(401);
    expect((await client.post(origins.devPortalOrigin + endpoint, { data: input })).status()).toBe(403);
    expect((await client.post(origins.consoleOrigin + endpoint, { data: input })).status()).toBe(403);
    await signIn(page, /사용자 A/, "/admin", "console");
    expect((await page.request.get(origins.consoleOrigin + endpoint)).status()).toBe(403);
    await page.getByRole("button", { name: /계정 메뉴$/ }).click();
    await page.getByRole("button", { name: "로그아웃" }).click();
    await expect(page.getByRole("heading", { name: "로그인", exact: true })).toBeVisible();
    await signIn(page, /관리자로 시작/, "/admin/support", "console");
    await page.getByRole("button", { name: "신고 조회", exact: true }).click();
    const report = page.locator("details.support-report").filter({ hasText: input.id });
    await report.locator(":scope > summary").click();
    await expect(report.getByText(input.id, { exact: true })).toBeVisible();
    await expect(report).not.toContainText("PRIVATE-SENTINEL");
    await expect(report).toContainText("[redacted sensitive line]");
    expect(await report.locator("script").count()).toBe(0);
    await report.getByRole("combobox", { name: "처리 상태" }).selectOption("investigating");
    await report.getByLabel("관리자 내부 메모").fill("안전한 OS 오류 코드를 확인 중");
    await report.getByLabel("제보자에게 표시할 조치 결과").fill("Axum 핸들러 수정 확인");
    await report.getByRole("button", { name: "처리 저장" }).click();
    await expect(page.getByText("처리 상태와 메모를 저장했습니다.")).toBeVisible();
    const me = await (await page.request.get(origins.consoleOrigin + "/api/v1/me")).json();
    const published = await client.post(resultUrl, { data: input });
    expect(published.headers()["cache-control"]).toBe("no-store");
    expect(await published.json()).toEqual({ id: input.id, status: "investigating", result: "Axum 핸들러 수정 확인" });
    const update = { status: "resolved", note: "해결 확인", revision: 1 };
    expect((await page.request.patch(origins.consoleOrigin + endpoint + `/${input.id}`, { data: update, headers: { origin: origins.consoleOrigin, "x-miy-csrf": me.csrf } })).status()).toBe(409);
    expect((await page.request.patch(origins.consoleOrigin + endpoint + `/${input.id}`, { data: { ...update, revision: 2 } })).status()).toBe(403);
    await page.reload();
    await page.getByRole("button", { name: "신고 조회", exact: true }).click();
    await report.locator(":scope > summary").click();
    await expect(report.getByLabel("관리자 내부 메모")).toHaveValue("안전한 OS 오류 코드를 확인 중");
    const entries = await (await page.request.get(origins.consoleOrigin + endpoint)).json();
    expect(entries.entries.filter((entry: {id: string}) => entry.id === input.id)).toHaveLength(1);
    // Fill the bounded hourly intake in this disposable database only.
    for (let i = 0; i < 118; i++) {
      expect((await client.post(endpoint, { data: { ...input, id: randomUUID(), message: "rate fixture" } })).status()).toBe(201);
    }
    expect((await client.post(endpoint, { data: { ...input, id: randomUUID() } })).status()).toBe(429);
    // A receipt retry still succeeds at capacity, without another row.
    expect((await client.post(endpoint, { data: input })).status()).toBe(200);
  } finally { await client.dispose(); }
});
