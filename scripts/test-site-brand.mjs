// Only test-site-brand.py uses this with its disposable, loopback installation.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFile, writeFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { chromium } from "@playwright/test";

function luminance(color) {
  const rgb = /^rgb\((\d+), (\d+), (\d+)\)$/.exec(color);
  assert(rgb, "Login text and its background must be opaque");
  const [r, g, b] = rgb.slice(1).map(value => {
    const channel = Number(value) / 255;
    return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

async function checkLoginContrast(locator) {
  const colors = await locator.evaluate(element => {
    for (let node = element; node; node = node.parentElement) {
      const style = getComputedStyle(node);
      if (style.backgroundImage !== "none" || style.opacity !== "1") break;
      if (style.backgroundColor !== "rgba(0, 0, 0, 0)") {
        return [getComputedStyle(element).color, style.backgroundColor];
      }
    }
    throw new Error("Cannot determine the login text background");
  });
  const [low, high] = colors.map(luminance).sort((a, b) => a - b);
  assert((high + 0.05) / (low + 0.05) >= 4.5, "Low contrast on login text");
}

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
    stage = "identity message contrast " + locale;
    await checkLoginContrast(page.locator("#kc-header-wrapper p"));
    stage = "identity logo " + locale;
    const selector = locale === "ko-KR" ? ".site-day" : ".site-night";
    await page.locator("#kc-header-wrapper img" + selector).waitFor();
    stage = "identity theme versions " + locale;
    const files = await page.evaluate(() => performance.getEntriesByType("resource").map(entry => entry.name));
    for (const file of ["css/brand.css", "css/login.css", "js/login.js", "js/brand.js"])
      assert(files.some(name => name.includes("/login/miy/" + file + "?v=")), file);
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
      // The provider has confirmed it already, so no page is left to answer.
      assert.equal((await out.json()).redirect, settings.origin + "/?login=signed-out");
      const everywhere = async expected => {
        for (const origin of origins) assert.equal((await page.request.get(origin + "/api/v1/me")).status(), expected);
      };
      await everywhere(401);
      console.log("PASS recent authentication and cross-surface sign out");
      const arrive = origin => page.waitForURL(url => url.origin === origin && !/^\/(auth|identity)\b/.test(url.pathname));
      const signIn = async () => {
        await page.goto(settings.origin + "/auth/login");
        await page.locator("#username").fill("admin");
        await page.locator("#password").fill(JSON.parse(await readFile(root + "/credentials.json", "utf8")).admin);
        await page.locator("#kc-login").click();
        await arrive(settings.origin);
        for (const origin of origins.slice(1)) {
          await page.goto(origin + "/auth/login");
          await arrive(origin);
        }
        await everywhere(200);
      };
      stage = "sign in again in the same browser";
      await signIn();
      for (const silent of [true, false]) {
        stage = "sign in again after a sign out that never reached the provider, silent=" + silent;
        execFileSync("docker", ["exec", "-i", process.env.MIY_DATABASE_CONTAINER, "psql", "-qX", "-v", "ON_ERROR_STOP=1",
          "-U", "postgres", "-d", "miy_core"], { stdio: ["pipe", "ignore", "ignore"], input:
          `WITH gone AS (DELETE FROM sessions RETURNING sso_key,user_id)
           INSERT INTO sso_logout_events(event_key,sso_key,user_id,issued_at)
           SELECT DISTINCT 'interrupted '||sso_key,sso_key,user_id,date_trunc('second',clock_timestamp()) FROM gone` });
        if (silent) {
          await page.goto(settings.origin + "/auth/login?prompt=none");
          await arrive(settings.origin);
        }
        await everywhere(401);
        await signIn();
      }
      console.log("PASS sign in again after a finished and an interrupted sign out");
      // Close the shared browser below.
    }
    await page.close();
  }
  for (const [name, content] of [["Replacement Workspace", '{"name":"Replacement Workspace"}'], [brand.name, original]]) {
    stage = "file-only change and restore";
    await writeFile(source, content);
    execFileSync("python3", ["scripts/site_brand.py", "build", "--dir", settings.siteBrandDir]);
    if (name !== brand.name) {
      for (const colorScheme of ["light", "dark"]) {
        stage = "login name without a logo " + colorScheme;
        const page = await browser.newPage({ colorScheme });
        await page.goto(settings.consoleOrigin + "/auth/login");
        const heading = page.locator("#kc-header-wrapper .login-site-name bdi").filter({ hasText: name });
        await heading.waitFor();
        await checkLoginContrast(heading);
        await page.close();
      }
    }
    stage = "public name " + (name === brand.name ? "restore" : "replacement");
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
