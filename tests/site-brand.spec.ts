import { expect, test, type Page } from "@playwright/test";
import { browserUser, defaultPreferences, mockSurface } from "./browser-surface";

type Brand = { name: string; [key: string]: string };
async function installation(page: Page) {
  const state = { anonymous: true, dark: false, file: null as Brand | null, unavailable: false };
  await page.route("**/site-brand.json", route => {
    const req = route.request();
    expect(req.method()).toBe("GET");
    expect(req.headers().cookie).toBeUndefined();
    expect(req.headers().referer).toBeUndefined();
    if (state.unavailable) return route.abort();
    return route.fulfill(state.file ? { json: state.file } : { contentType: "text/html", body: "<html></html>" });
  });
  await page.route("**/api/**", route => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/me") return route.fulfill(state.anonymous ? { status: 401, json: {} } : {
      json: browserUser(route, { id: "tester", name: "관리자", admin: true, csrf: "fixture",
        preferences: { ...defaultPreferences, theme: state.dark ? "dark" : "light" } }),
    });
    if (path === "/api/v1/cli/install") return route.fulfill({ json: {
      schemaVersion: 1, serverUrl: "https://portal.example.test", cliVersion: "0.30.0", downloads: [],
      commands: { unix: "install", windows: "install", login: "miy auth login" },
    } });
    return route.fulfill({ json: [] });
  });
  return state;
}

async function png(page: Page, width: number) {
  return page.evaluate(width => {
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = 64;
    const context = canvas.getContext("2d")!;
    context.fillStyle = "#3755A9";
    context.fillRect(0, 0, width, 64);
    return canvas.toDataURL("image/png");
  }, width);
}

test("a transient 404 during a brand update recovers on the login page", async ({ page }) => {
  const state = await installation(page);
  state.file = { name: "Updated" };
  await mockSurface(page, "console");
  await page.route("**/site-brand.json", route => route.fulfill({ status: 404 }), { times: 1 });
  await page.goto("/");
  await expect(page).toHaveTitle("Updated Console · 로그인");
  await expect(page.locator(".login-brand .site-name")).toHaveText("Updated");
});

test("the same public file supplies login, tab icon and install guide without session data", async ({ page }) => {
  const state = await installation(page);
  state.file = { name: "Shared Workspace", loginMessage: "<b>Read me</b>", accent: "#0055AB",
    logo: "data:image/svg+xml;base64," + Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 64"><rect width="320" height="64" fill="blue"/></svg>').toString("base64"), icon: await png(page, 64) };
  await page.context().addCookies([{ name: "test", value: "fixture", url: "http://127.0.0.1:18147" }]);
  for (const [surface, service] of [["portal", "Portal"], ["dev_portal", "Dev"], ["console", "Console"]] as const) {
    await mockSurface(page, surface);
    await page.goto("/?private=omitted");
    await expect(page).toHaveTitle("Shared Workspace " + service + " · 로그인");
    await expect(page.locator(".login-card .site-welcome")).toHaveText("<b>Read me</b>");
    await expect(page.locator(".site-welcome b")).toHaveCount(0);
    await expect(page.locator(".login-brand .site-wordmark")).toBeVisible();
    await expect(page.locator('link[rel="icon"]')).toHaveAttribute("href", state.file.icon);
    await expect(page.locator(".login-primary")).toHaveAttribute("href", "/auth/login");
    await expect(page.locator(".login-primary")).toHaveCSS("background-color", "rgb(0, 85, 171)");
  }
  await page.goto("/cli/install");
  await expect(page.locator(".public-bar .site-wordmark")).toBeVisible();
  expect(await page.locator(".public-bar .site-wordmark").evaluate(el => el.clientWidth >= 100)).toBe(true);
  await expect(page.locator(".public-bar .brand")).toHaveAttribute("href", "/");
  await expect(page).toHaveTitle(/^Shared Workspace .+ · 앱 만들기$/);
  // The request that a person pastes into a tool never carries the site's own text.
  await expect(page.locator(".connect-request pre")).not.toContainText("Shared Workspace");
});

test("a file swap updates an open tab on return; unavailable, invalid or external branding never blocks login", async ({ page }) => {
  const state = await installation(page);
  await mockSurface(page, "portal");
  let outside = false;
  await page.route("https://example.invalid/**", route => { outside = true; return route.abort(); });
  state.file = { name: "First" };
  await page.goto("/");
  await expect(page).toHaveTitle("First Portal · 로그인");
  const refresh = () => page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  const firstIcon = await page.locator('link[rel="icon"]').elementHandle();
  const read = page.waitForResponse(res => res.url().endsWith("/site-brand.json"));
  await refresh();
  await (await read).finished();
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  expect(await firstIcon.evaluate(link => link === document.querySelector('link[rel="icon"]'))).toBe(true);
  state.file = { name: "Replacement", accent: "#FFFF88" };
  await refresh();
  await expect(page).toHaveTitle("Replacement Portal · 로그인");
  await expect(page.locator("html")).toHaveAttribute("data-site-accent", "");
  state.unavailable = true;
  const failure = page.waitForEvent("requestfailed", req => req.url().endsWith("/site-brand.json"));
  await refresh();
  await failure;
  await expect(page).toHaveTitle("Replacement Portal · 로그인");
  state.unavailable = false;
  state.file = null;
  await refresh();
  await expect(page).toHaveTitle("MIY Portal · 로그인");
  await expect(page.locator("html")).not.toHaveAttribute("data-site-accent", "");
  await expect(page.locator('link[rel="icon"]')).toHaveCount(0);
  for (const invalid of [
    { name: "Invalid\u202e" }, { name: "Unknown", logo: "https://example.invalid/logo" },
    { name: "Bad", accent: "url(https://example.invalid/)" }, { name: "Bad", icon: "data:image/png;base64,AAAA" },
  ] as Brand[]) {
    state.file = invalid;
    await page.reload();
    await expect(page.locator(".login-brand")).toHaveText("miy");
    await expect(page.locator(".login-primary")).toBeVisible();
  }
  state.unavailable = true;
  await page.reload();
  await expect(page.locator(".login-primary")).toBeVisible();
  expect(outside).toBe(false);
});

test("dark wordmarks and compact initials stay inside the shell for a long site name", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const state = await installation(page);
  state.file = { name: "Long Company ".repeat(6).trim(), shortName: "업무실", accent: "#FFFFFF",
    logo: await png(page, 350), logoDark: await png(page, 360) };
  await mockSurface(page, "console");
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto("/");
  await expect(page.locator(".site-night")).toBeVisible();
  await expect(page.locator(".site-day")).toBeHidden();
  await page.emulateMedia({ colorScheme: "light" });
  await expect(page.locator(".site-day")).toBeVisible();
  await expect(page.locator(".site-night")).toBeHidden();
  state.anonymous = false;
  state.dark = true;
  await page.goto("/admin/users");
  await expect(page.locator(".console-brand .site-wordmark")).toHaveAttribute("src", state.file.logoDark);
  await mockSurface(page, "portal");
  await page.goto("/");
  const home = page.locator(".rail-brand");
  await expect(home).toHaveAccessibleName(state.file.name + " 홈");
  await expect(home.locator(".site-monogram")).toHaveText("업무실");
  expect(await home.locator(".site-monogram").evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});
