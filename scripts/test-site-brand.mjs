// Only test-site-brand.py uses this with its disposable, loopback installation.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFile, writeFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { chromium } from "@playwright/test";

const root = process.argv[2];
const settings = JSON.parse(await readFile(root + "/server.json", "utf8"));
const origins = [settings.origin, settings.devPortalOrigin, settings.consoleOrigin];
for (const origin of origins) assert.match(origin, /^http:\/\/127\.0\.0\.1:\d+$/);
assert.equal(settings.siteBrandDir, root + "/customer");
assert.equal(settings.siteBrandFile, root + "/customer/public/site-brand.json");
const source = settings.siteBrandDir + "/brand.json";
const original = await readFile(source, "utf8");
const brand = JSON.parse(original);
const browser = await chromium.launch();
let stage = "starting";
try {
  stage = "offline preview";
  const preview = await browser.newPage();
  preview.setDefaultTimeout(5000);
  let external = false;
  preview.on("request", request => { if (/^https?:/.test(request.url())) external = true; });
  await preview.context().setOffline(true);
  await preview.goto(pathToFileURL(settings.siteBrandDir + "/preview.html").href);
  await preview.getByRole("heading", { name: brand.name, exact: true }).waitFor();
  assert.equal(await preview.locator(".tabs b").count(), 4);
  assert.equal(await preview.locator(".login p").first().innerText(), brand.loginMessage);
  assert.equal(await preview.locator(".dark .site-wordmark").getAttribute("src"),
    JSON.parse(await readFile(settings.siteBrandFile, "utf8")).logoDark);
  await preview.getByRole("button", { name: "English" }).click();
  assert.equal(await preview.locator(".login p").first().innerText(), brand.loginMessageEn);
  assert.equal(external, false);
  await preview.close();
  console.log("PASS self-contained bilingual preview with no remote requests");

  const pages = [];
  for (const [index, origin] of origins.entries()) {
    stage = "anonymous installation guide " + index;
    const page = await browser.newPage();
    page.setDefaultTimeout(10000);
    const response = await page.request.get(origin + "/site-brand.json");
    assert.equal(response.status(), 200);
    assert.match(response.headers()["cache-control"], /no-store/);
    assert.equal((await response.json()).name, brand.name);
    stage = "installation logo " + index;
    await page.goto(origin + "/cli/install");
    await page.locator(".public-bar .site-wordmark:visible").waitFor();
    stage = "installation title " + index;
    await page.waitForFunction(title => document.title.startsWith(title), brand.name + " " + ["Portal", "Dev", "Console"][index]);
    pages.push(page);
  }
  for (const [locale, message] of [["ko-KR", brand.loginMessage], ["en-US", brand.loginMessageEn]]) {
    stage = "identity " + locale;
    const page = await browser.newPage({ locale, colorScheme: locale === "ko-KR" ? "light" : "dark" });
    page.setDefaultTimeout(15000);
    await page.goto(settings.consoleOrigin + "/auth/login");
    await page.locator("#kc-header-wrapper").filter({ hasText: message }).waitFor();
    assert((await page.title()).startsWith(brand.name));
    stage = "identity logo " + locale;
    const selector = locale === "ko-KR" ? ".site-day" : ".site-night";
    await page.locator("#kc-header-wrapper img" + selector).waitFor();
    assert(await page.locator("#username").isVisible());
    assert(await page.locator("#password").isVisible());
    assert(await page.locator("#kc-login").isEnabled());
    assert.equal(await page.locator("html").getAttribute("data-site-accent"), "");
    if (locale === "ko-KR") {
      stage = "real sign-in";
      if (new URL(page.url()).origin !== settings.consoleOrigin) throw new Error();
      await page.locator("#username").fill("admin");
      await page.locator("#password").fill(JSON.parse(await readFile(root + "/credentials.json", "utf8")).admin);
      await page.locator("#kc-login").click();
      await page.waitForURL(url => url.origin === settings.consoleOrigin && !url.pathname.startsWith("/identity"));
      await page.goto(settings.consoleOrigin + "/admin");
      await page.locator(".console-brand .site-wordmark").waitFor();
      stage = "signed session and recent login check";
      const who = await page.request.get(settings.consoleOrigin + "/api/v1/me");
      stage += " me=" + who.status();
      assert.equal(who.status(), 200);
      const { csrf } = await who.json();
      const guard = await page.request.put(settings.consoleOrigin + "/api/v1/grants", {
        headers: { origin: settings.consoleOrigin, "x-miy-csrf": csrf }, data: {},
      });
      // Correctly authenticated but malformed writes must reach DTO validation.
      stage += " guard=" + guard.status();
      if (guard.status() === 403 && (await guard.json()).error?.code === "reauthentication_required") stage += " missing auth_time";
      assert([400, 422].includes(guard.status()));
      const portal = page;
      stage += " cross-portal";
      await portal.goto(settings.origin + "/auth/login?prompt=none");
      await portal.waitForURL(url => url.origin === settings.origin && !url.pathname.startsWith("/auth"));
      const session = await portal.request.get(settings.origin + "/api/v1/me");
      stage += " portal=" + session.status();
      assert.equal(session.status(), 200);
      const out = await portal.request.post(settings.origin + "/auth/logout", {
        headers: { origin: settings.origin, "x-miy-csrf": (await session.json()).csrf },
      });
      stage += " logout=" + out.status();
      assert.equal(out.status(), 200);
      assert.equal((await page.request.get(settings.consoleOrigin + "/api/v1/me")).status(), 401);
      // Close the shared browser below.
      console.log("PASS recent authentication and cross-surface sign out");
    }
    await page.close();
  }
  for (const [name, content] of [["Replacement Workspace", '{"name":"Replacement Workspace"}'], [brand.name, original]]) {
    stage = "file-only change and restore";
    await writeFile(source, content);
    execFileSync("python3", ["scripts/site_brand.py", "build", "--dir", settings.siteBrandDir]);
    for (const page of pages) {
      await page.reload();
      await page.waitForFunction(expected => document.title.startsWith(expected + " "), name);
      assert.equal(await page.locator(".public-bar .site-wordmark:visible").count(), Number(name === brand.name));
    }
  }
  stage = "login with branding unavailable";
  const fallback = await browser.newPage();
  fallback.setDefaultTimeout(10000);
  await fallback.route("**/site-brand.json", route => route.abort());
  await fallback.goto(settings.consoleOrigin + "/auth/login");
  await fallback.locator("#username").waitFor();
  assert(await fallback.locator("#kc-login").isEnabled());
  assert.equal(await fallback.locator(".login-site-name").count(), 0);
  console.log("PASS bootstrap, Nginx, three origins, bilingual Keycloak, real sign-in, file-only change, restore and fallback");
} catch {
  // Never log Playwright details containing a sign-in URL or generated password.
  console.error("FAIL installation branding at " + stage);
  process.exitCode = 1;
} finally {
  await browser.close();
}
