import { test, expect, type Browser, type BrowserContext, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { closeSync, copyFileSync, mkdirSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
// @ts-expect-error plain ESM helpers shared with the CLI regression scripts
import { fixtureEnv, workflowArgs, workflowData } from "../scripts/lib/cli-workflow.mjs";
// @ts-expect-error plain ESM helpers shared with the CLI regression scripts
import { cliData } from "../scripts/lib/cli-result.mjs";
// @ts-expect-error plain ESM helper shared with the evidence regression checks
import { frameDiagnostic } from "../scripts/lib/frame-diagnostics.mjs";

// UI-5 on the disposable full stack (scripts/runtime-regression/stack-ui.sh):
// Keycloak login, a CLI-deployed Docker app with real health, controls and release
// change, and permission revocation while the app is open.
const origin = "http://localhost:18300";
const devPortalOrigin = "http://localhost:18307";
const consoleOrigin = "http://localhost:18305";
// Business apps run in their own frame origin (docs/APP-FRAMES.md).
const appFrame = (page: Page) => page.frameLocator("iframe.app-frame");
const root = resolve(__dirname, "..");
const state = join(root, ".local/stack-ui");
const credentials = JSON.parse(readFileSync(join(state, "credentials.json"), "utf8")) as Record<string, string>;
const appKey = "ui5-" + Date.now().toString(36);
const appName = `UI5 검증 ${appKey.slice(4)}`;
const work = join(state, "work", appKey);
const appDir = join(work, "app");
const adminDir = join(work, "admin");
const alice = "00000000-0000-4000-8000-000000000003";
const env = fixtureEnv(work, {
  PATH: `${process.env.HOME}/.cargo/bin:${process.env.PATH}`,
  CI: "true",
  CARGO_TARGET_DIR: join(work, "cargo"),
});
const binary = join(work, "miy");
const checks: string[] = [];
let sequence = 0;

function run(program: string, args: string[], cwd: string) {
  const log = openSync(join(work, `command-${++sequence}.log`), "w");
  try {
    return execFileSync(program, args, { cwd, env, encoding: "utf8", stdio: ["ignore", "pipe", log], maxBuffer: 16 << 20 });
  } finally {
    closeSync(log);
  }
}
const cli = (args: string[], cwd = appDir) => workflowData(cliData(run(binary, workflowArgs(args, cwd, env, binary), cwd)), args);
const container = () => `miy-app-${installation().id.replaceAll("-", "")}`;
const running = () => {
  try {
    return execFileSync("docker", ["inspect", "-f", "{{.State.Running}}", container()], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  } catch {
    return "absent";
  }
};
type Registration = { appId: string; appInstanceId: string };
type Installation = Registration & { id: string; environment: string; releaseId: string };
let registration: Registration;
let installationRow: Installation | undefined;
const installation = () => installationRow!;
const appUrl = () => `${devPortalOrigin}/a/${registration.appInstanceId}`;

function writeApp(version: string) {
  writeFileSync(
    join(appDir, "web/src/AppRoot.tsx"),
    `import {useState,useEffect} from 'react';import type {AppProps} from '@miy/sdk';
export default function AppRoot({runtime}:AppProps){const [draft,setDraft]=useState('');
const [boundary,setBoundary]=useState('');
async function checkBoundary(){let portalReadable=false;try{await (await fetch('${devPortalOrigin}/api/v1/me',{credentials:'include'})).json();portalReadable=true;}catch{}
let managementStatus=0;try{managementStatus=(await fetch('${devPortalOrigin}/api/v1/apps',{method:'POST',credentials:'include',headers:{'Content-Type':'application/json'},body:JSON.stringify({id:'boundary-${appKey}',name:'경계 확인 앱'})})).status;}catch{managementStatus=-1;}
let consoleReadable=false;try{await fetch('${consoleOrigin}/api/v1/me',{credentials:'include'});consoleReadable=true;}catch{}
setBoundary(JSON.stringify({portalReadable,managementStatus,consoleReadable}));}
useEffect(()=>runtime.setNavigationState({dirty:!!draft,message:'저장하지 않은 입력이 있습니다'}),[runtime.setNavigationState,draft]);
return <section><h1 data-testid="probe-version">UI5 probe ${version}</h1><input aria-label="메모" data-testid="draft" value={draft} onChange={e=>setDraft(e.target.value)}/><button onClick={checkBoundary}>경계 확인</button><output data-testid="boundary-result">{boundary}</output></section>;}`,
  );
  writeFileSync(join(appDir, "src/main.rs"), `use axum::{Json, Router, response::Html, routing::get};
use serde_json::json;
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let pool = miy_app_sdk::database().await?;
    let app = Router::new()
        .route("/ping", get(|| async { Json(json!({"message":"Ready to build"})) }))
        .route("/boundary-html", get(|| async { Html("<!doctype html><h1>Boundary HTML probe</h1><script>window.__boundaryHtmlExecuted=true</script>") }))
        .with_state(pool);
    miy_app_sdk::serve(app).await
}
`);
  const manifest = JSON.parse(readFileSync(join(appDir, "manifest.json"), "utf8"));
  // This probe replaces the scaffold API with its own raw HTML and JSON routes.
  delete manifest.apiContract;
  writeFileSync(join(appDir, "manifest.json"), JSON.stringify({ ...manifest, version }, null, 2) + "\n");
  run("git", ["add", "."], appDir);
  run("git", ["-c", "user.name=UI5 probe", "-c", "user.email=probe@localhost", "commit", "-qm", `UI5 probe ${version}`], appDir);
  cli(["build"]);
  cli(["deploy"]);
  installationRow = (cli(["status"]) as Installation[]).find((v) => v.environment === "dev");
  expect(installationRow).toMatchObject({ appKey, appId: registration.appId, appInstanceId: registration.appInstanceId });
}

// The deployed fixture app is a dev installation: it runs only on the dev portal.
type Surface = "portal" | "dev_portal" | "console";
async function surfaceOrigin(context: BrowserContext, surface: Surface) {
  const options = await (await context.request.get(origin + "/auth/options")).json();
  return { portal: options.portalOrigin, dev_portal: options.devPortalOrigin, console: options.consoleOrigin }[surface] as string;
}
async function signInPage(context: BrowserContext, user: string, surface: Surface) {
  const selectedOrigin = await surfaceOrigin(context, surface);
  const page = await context.newPage();
  page.on("pageerror", (e) => console.log(`[${user}] pageerror: ${frameDiagnostic(e.message)}`));
  page.on("console", (m) => m.type() === "error" && console.log(`[${user}] console: ${frameDiagnostic(m.text())}`));
  await page.goto(selectedOrigin + "/");
  const login = page.getByRole("link", { name: /^(OAuth로 로그인|로그인)$/ });
  const account = page.getByRole("button", { name: /계정 메뉴$/ });
  // The portal opens the sign-in form by itself; it stops at its own page after a sign-out.
  const form = page.locator("#username");
  await expect(login.or(form).or(account)).toBeVisible();
  if (await login.isVisible()) await login.click();
  await expect(form.or(account)).toBeVisible();
  if (await page.locator("#username").isVisible()) {
    await page.locator("#username").fill(user);
    await page.locator("#password").fill(credentials[user]!);
    await page.locator("#kc-login").click();
  }
  await expect(account).toBeVisible();
  expect(new URL(page.url()).origin).toBe(selectedOrigin);
  return page;
}
async function signIn(browser: Browser, user: string, surface: Surface = "dev_portal"): Promise<{ context: BrowserContext; page: Page }> {
  const context = await browser.newContext();
  return { context, page: await signInPage(context, user, surface) };
}
async function api(context: BrowserContext, path: string, method = "GET", data?: unknown, surface: Surface = "console") {
  const selectedOrigin = await surfaceOrigin(context, surface);
  const csrf = (await (await context.request.get(selectedOrigin + "/api/v1/me")).json()).csrf;
  return context.request.fetch(selectedOrigin + "/api/v1" + path, { method, data, headers: { origin: selectedOrigin, "x-miy-csrf": csrf } });
}
const appCard = (page: Page) => page.locator(".app-card").filter({ hasText: appName });
async function launcherEntry(page: Page) {
  await page.getByRole("button", { name: /앱 런처/ }).click();
  const launcher = page.getByRole("dialog", { name: "앱 런처" });
  await expect(launcher).toBeVisible();
  return launcher.getByRole("link", { name: `${appName} 조직 제작 앱 열기`, exact: true });
}
async function managedApp(page: Page) {
  await page.goto(consoleOrigin + "/environments/dev");
  const card = appCard(page);
  await card.getByRole("button", { name: "실행 관리", exact: true }).click();
  return card;
}

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  test.setTimeout(1200000);
  mkdirSync(adminDir, { recursive: true });
  copyFileSync(join(root, "target/debug/miy"), binary);
  cli(["auth", "login", "--account", "admin", "--url", origin], adminDir);
  // Publishing an already seeded version is accepted unchanged. The new project
  // below installs the template's default UI version from the seed alone.
  cli(["component", "publish", join(root, "registry/components/ui/1.0.1")], adminDir);
  cli(["init", appDir, "--id", appKey, "--name", appName], work);
  cli(["auth", "login", "--account", "developer", "--url", origin]);
  cli(["component", "sync"]);
  registration = cli(["register", "--dev-visibility", "private"]) as Registration;
  expect(registration).toMatchObject({ appKey, status: "approved", devVisibility: "private" });
  expect(registration.appId).toMatch(/^i-[0-9a-f]{32}$/);
  expect(registration.appId).toBe(`i-${registration.appInstanceId.replaceAll("-", "")}`);
  run("git", ["init", "-q"], appDir);
  writeApp("0.1.0");
  expect(installationRow?.id).toBeTruthy();
  expect(running()).toBe("true");
  checks.push("cli-build-deploy");
});

test("Keycloak login and logout through the new shell", async ({ browser }) => {
  const { context, page } = await signIn(browser, "admin");
  await expect(page.locator("header")).toContainText("admin");
  await expect(await launcherEntry(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: /계정 메뉴$/ }).click();
  await Promise.all([
    page.waitForResponse((r) => r.url() === devPortalOrigin + "/auth/logout" && r.status() === 200),
    page.getByRole("button", { name: "로그아웃" }).click(),
  ]);
  const login = page.getByRole("heading", { name: "로그인", exact: true });
  const confirmation = page.locator("#kc-logout");
  await expect(confirmation.or(login)).toBeVisible();
  if (await confirmation.isVisible()) await confirmation.click();
  await expect(login).toBeVisible();
  expect(new URL(page.url()).origin).toBe(devPortalOrigin);
  expect((await context.request.get((await surfaceOrigin(context, "dev_portal")) + "/api/v1/me")).status()).toBe(401);
  await context.close();
  checks.push("keycloak-login-logout");
});

test("deployed Docker app opens in the portal and runtime controls stay on the console", async ({ browser }) => {
  const { context, page } = await signIn(browser, "admin");
  const manifests: number[] = [];
  page.on("response", (r) => r.url().endsWith("mf-manifest.json") && manifests.push(r.status()));
  await expect(page.getByRole("button", { name: "실행 관리", exact: true })).toHaveCount(0);
  await (await launcherEntry(page)).click();
  await expect(page).toHaveURL(appUrl());
  await expect(appFrame(page).getByTestId("probe-version")).toHaveText("UI5 probe 0.1.0");
  await expect(page.locator(".miy-app-root")).toHaveCount(0);
  const tabs = page.getByRole("navigation", { name: "열린 앱" });
  await expect(tabs.getByRole("button", { name: appName, exact: true })).toHaveAttribute("aria-current", "page");
  await expect(page.getByText(/컨테이너:|마지막 서비스 검사:/)).toHaveCount(0);
  expect(manifests).toContain(200);
  // V1-O2: the deployment capped this installation's roles and the app tagged its connections.
  const sql = (query: string) =>
    execFileSync("docker", ["exec", "miy-stack-ui-postgres-1", "psql", "-X", "-At", "-U", "postgres", "-d", "miy_core", "-c", query], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    }).trim();
  expect(
    sql(
      `SELECT string_agg(r.rolconnlimit::text, ',' ORDER BY r.rolname = d.runtime_role DESC) FROM db_resources d ` +
        `JOIN pg_roles r ON r.rolname IN (d.runtime_role, d.migration_role) WHERE d.app_id = '${registration.appId}' AND d.environment = 'dev'`,
    ),
  ).toBe("6,2");
  await expect
    .poll(() => Number(sql(`SELECT count(*) FROM pg_stat_activity WHERE application_name = 'miy-app-${registration.appId}-dev'`)), { timeout: 20000 })
    .toBeGreaterThan(0);
  expect(Number(sql(`SELECT count(*) FROM pg_stat_activity WHERE application_name IN ('miy-core-serve', 'miy-core-worker')`))).toBeGreaterThan(0);

  const management = await signIn(browser, "admin", "console");
  const managedCard = await managedApp(management.page);
  await expect(managedCard.getByRole("status", { name: "앱 실행 및 서비스 상태" })).toContainText("서비스: 정상", { timeout: 60000 });
  await managedCard.getByRole("button", { name: "중지" }).click();
  await expect(managedCard.locator(".app-card-meta")).toContainText("stopped", { timeout: 120000 });
  expect(running()).toBe("false");
  await page.goto(appUrl());
  await expect(page.getByText("앱이 실행 중이 아닙니다", { exact: true })).toBeVisible();
  await managedCard.getByRole("button", { name: "시작", exact: true }).click();
  await expect(managedCard.getByRole("status", { name: "앱 실행 및 서비스 상태" })).toContainText("컨테이너: running · 서비스: 정상", {
    timeout: 120000,
  });
  expect(running()).toBe("true");
  await page.screenshot({ path: join(root, ".local/evidence/stack-ui/home.png"), fullPage: true });
  await management.context.close();
  await context.close();
  checks.push("remote-ui-from-core", "health", "db-connection-budget", "stop-start");
});

test("home keeps a draft, closing asks first, and a new release offers a reload", async ({ browser }) => {
  const { context, page } = await signIn(browser, "admin");
  const dialogs: string[] = [];
  let answer: "accept" | "dismiss" = "dismiss";
  page.on("dialog", async (d) => {
    dialogs.push(d.message());
    await d[answer]();
  });
  await page.goto(appUrl());
  const draft = appFrame(page).getByTestId("draft");
  const tabs = page.getByRole("navigation", { name: "열린 앱" });
  await draft.fill("작성 중");
  await expect(tabs.locator('[aria-label="저장 미확인"]')).toBeVisible();
  await page.locator("#platform-navigation").getByRole("link", { name: "홈", exact: true }).click();
  await expect(page).toHaveURL(devPortalOrigin + "/environments/dev");
  await expect(page.locator("iframe.app-frame")).toBeHidden();
  await page.getByRole("button", { name: "열린 앱 1 앱 전환" }).click();
  await page.getByRole("menuitem", { name: /저장 미확인/ }).click();
  await expect(draft).toHaveValue("작성 중");
  expect(dialogs).toEqual([]);
  await tabs.getByRole("button", { name: `${appName} 닫기`, exact: true }).click();
  expect(dialogs).toEqual([expect.stringContaining("저장하지 않은 입력")]);
  await expect(page).toHaveURL(appUrl());
  await expect(draft).toHaveValue("작성 중");

  writeApp("0.2.0");
  await expect(page.locator(".app-session-bar")).toContainText("앱 상태가 변경되었습니다", { timeout: 30000 });
  answer = "accept";
  await expect(draft).toHaveValue("작성 중");
  await page.locator(".app-session-bar").getByRole("button", { name: "새로고침" }).click();
  await expect(appFrame(page).getByTestId("probe-version")).toHaveText("UI5 probe 0.2.0", { timeout: 60000 });
  await expect(page.getByText(/컨테이너:|마지막 서비스 검사:/)).toHaveCount(0);
  await page.screenshot({ path: join(root, ".local/evidence/stack-ui/app.png"), fullPage: true });
  await context.close();
  checks.push("navigation-guard", "release-change");
});

test("a real app frame cannot use portal or console sessions or read the IdP, and portal cookies cannot reach app APIs", async ({ browser }) => {
  const { context, page } = await signIn(browser, "admin");
  try {
    // Keep both purpose cookies in the same browser context. A CORS failure with
    // no authenticated console session would not establish this boundary.
    const consolePage = await signInPage(context, "admin", "console");
    const consoleOrigin = await surfaceOrigin(context, "console");
    const consoleMe = await context.request.get(consoleOrigin + "/api/v1/me");
    expect(consoleMe.status()).toBe(200);
    expect((await consoleMe.json()).browserPurpose).toBe("console");
    const devOrigin = await surfaceOrigin(context, "dev_portal");
    await page.goto(appUrl());
    await expect(appFrame(page).getByTestId("probe-version")).toHaveText("UI5 probe 0.2.0");
    await expect(page.locator("iframe")).toHaveCount(1);
    // This button and the fetch calls are part of the built, deployed app, running
    // on its own frame origin: portal and console sessions are other origins.
    await appFrame(page).getByRole("button", { name: "경계 확인", exact: true }).click();
    await expect(appFrame(page).getByTestId("boundary-result")).toHaveText(
      JSON.stringify({ portalReadable: false, managementStatus: -1, consoleReadable: false }),
    );

    const identityUrl = consoleOrigin + "/identity/realms/miy/protocol/openid-connect/auth";
    const identity = await context.request.get(identityUrl);
    expect(identity.headers()["content-security-policy"]).toContain("frame-ancestors 'none'");
    expect(identity.headers()["x-frame-options"]?.toUpperCase()).toBe("DENY");
    const frame = await page.evaluate(async (url) => {
      // An attack probe, never the application execution mechanism.
      return new Promise<{ loaded: boolean; readable: boolean }>((resolve) => {
        const element = document.createElement("iframe");
        const timer = setTimeout(() => { element.remove(); resolve({ loaded: false, readable: false }); }, 10000);
        element.onload = () => {
          let readable = false;
          try { readable = !!element.contentWindow?.document.documentElement; } catch { /* cross-origin access denied */ }
          clearTimeout(timer);
          element.remove();
          resolve({ loaded: true, readable });
        };
        element.src = url;
        document.body.append(element);
      });
    }, identityUrl);
    expect(frame).toEqual({ loaded: true, readable: false });
    await expect(page.locator("iframe")).toHaveCount(1);

    // Portal and console cookies no longer reach app APIs (app frames use their
    // own credential; API HTML sandboxing is covered by the isolated regression).
    const apiPath = `/api/v1/installations/${installation().id}/api/boundary-html`;
    expect((await context.request.get(devOrigin + apiPath)).status()).toBe(403);
    expect([403, 404]).toContain((await context.request.get(consoleOrigin + apiPath)).status());
    await signInPage(context, "admin", "portal");
    expect((await context.request.get(origin + apiPath)).status()).toBe(403);
    await consolePage.close();
    checks.push("real-app-frame-portal-and-management-denied", "authenticated-console-cross-origin-read-denied", "idp-dom-and-framing-denied", "portal-cookie-app-api-denied");
  } finally { await context.close(); }
});

test("revoking a user's permission while the app is open", async ({ browser }) => {
  const admin = await signIn(browser, "admin", "console");
  const grant = async (enabled: boolean) => {
    const response = await api(admin.context, "/grants", "PUT", {
      userId: alice, appId: registration.appId, environment: "dev", permission: "use", enabled,
    });
    expect(response.status()).toBe(200);
    expect(await response.json()).toMatchObject({
      appId: registration.appId, userId: alice, changed: true, enabled, access: { canUse: enabled },
    });
  };
  await grant(true);
  const user = await signIn(browser, "alice");
  await (await launcherEntry(user.page)).click();
  await expect(user.page).toHaveURL(appUrl());
  await expect(appFrame(user.page).getByTestId("probe-version")).toHaveText("UI5 probe 0.2.0");
  await expect(appCard(user.page)).toHaveCount(0);

  await grant(false);
  const denied = user.page.getByText("앱에 접근할 수 없습니다", { exact: true });
  await expect(denied).toBeVisible({ timeout: 30000 });
  await expect(user.page.locator("iframe.app-frame")).toHaveCount(0);
  await user.page.getByRole("link", { name: "홈으로", exact: true }).click();
  await expect(await launcherEntry(user.page)).toHaveCount(0);
  await user.page.goto(appUrl());
  await expect(denied).toBeVisible();
  const visible = (await (await api(user.context, "/installations", "GET", undefined, "dev_portal")).json()) as Registration[];
  expect(visible.map((a) => a.appInstanceId)).not.toContain(registration.appInstanceId);
  await user.context.close();
  await admin.context.close();
  checks.push("grant-revocation-in-use");
});

test("removing the app goes through the confirm dialog and removes the container", async ({ browser }) => {
  const { context, page } = await signIn(browser, "admin", "console");
  const card = await managedApp(page);
  const trigger = card.getByRole("button", { name: "앱 제거(DB 보존)" });
  await trigger.click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText(registration.appId);
  await expect(dialog.getByRole("button", { name: "취소" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(trigger).toBeFocused();
  expect(running()).toBe("true");
  await trigger.click();
  await dialog.getByRole("button", { name: "앱 제거(DB 보존)" }).click();
  await expect(card).toHaveCount(0, { timeout: 120000 });
  const items = await (await api(context, "/runtime/installations")).json() as Installation[];
  expect(items.find((item) => item.id === installation().id)).toMatchObject({ runtimeStatus: "removed", dbStatus: "ready" });
  expect(running()).toBe("absent");
  await context.close();
  checks.push("remove-confirm-dialog");
});

test.afterAll(() => {
  mkdirSync(join(root, ".local/evidence/stack-ui"), { recursive: true });
  writeFileSync(
    join(root, ".local/evidence/stack-ui/result.json"),
    JSON.stringify({ appKey, appId: registration?.appId, installation: installationRow, checks }, null, 2),
  );
});
