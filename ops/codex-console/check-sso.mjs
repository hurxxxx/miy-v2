import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";

// Exercise first paint with a slow home read and a real document navigation
// on return. The gateway tests cover state consumption and session issuance.
export async function checkSignIn(browser, dist) {
  const origin = "https://sso-test.invalid";
  const page = await browser.newPage();
  page.setDefaultTimeout(7000);
  const login = page.locator('a[href="/auth/login"]');
  const workspace = page.locator(".app");
  let checks = 0, logins = 0, home = 401, outcome = "checked";
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.exposeFunction("sawLogin", () => ++logins);
  await page.addInitScript(() => {
    const observer = new MutationObserver(() => {
      if (document.querySelector('a[href="/auth/login"]')) {
        observer.disconnect();
        window.sawLogin();
      }
    });
    observer.observe(document, { childList: true, subtree: true });
  });
  const initial = Promise.withResolvers();
  await page.route(origin + "/**", async route => {
    const url = new URL(route.request().url());
    if (url.pathname === "/site-brand.json") return route.fulfill({ status: 404 });
    if (url.pathname === "/api/home") {
      await initial.promise;
      return home === 200
        ? route.fulfill({ json: { viewer: "fixture", rooms: [], localOwner: true } })
        : route.fulfill({ status: home });
    }
    if (url.pathname === "/auth/logout") {
      home = 401;
      return route.fulfill({ json: { ok: true } });
    }
    if (url.pathname === "/auth/login") {
      ++checks;
      assert.equal(url.search, "?prompt=none");
      if (checks === 1) home = 200;
      return route.fulfill({
        contentType: "text/html",
        body: '<script>location.replace("/?login=' + outcome + '")</script>',
      });
    }
    if (url.pathname.startsWith("/api/")) return route.fulfill({ json: {} });
    const path = url.pathname === "/" ? "/index.html" : url.pathname;
    return route.fulfill({
      body: await readFile(resolve(dist, "." + path)),
      contentType: path.endsWith(".js") ? "text/javascript" : path.endsWith(".css") ? "text/css"
        : path.endsWith(".woff2") ? "font/woff2" : "text/html",
    });
  });
  try {
    await page.goto(origin, { waitUntil: "domcontentloaded" });
    await page.getByRole("status").filter({ hasText: "로그인 확인 중" }).waitFor();
    assert.equal(await login.count(), 0);
    initial.resolve();
    await workspace.waitFor();
    assert.equal(page.url(), origin + "/");
    assert.equal(checks, 1);
    assert.equal(logins, 0);
    await page.reload();
    await workspace.waitFor();
    assert.equal(checks, 1);
    assert.equal(logins, 0);
    console.log("PASS existing SSO opens the console without a login flash, existing console session skips SSO");

    await page.getByRole("button", { name: "로그아웃" }).click();
    await login.waitFor();
    assert.equal(checks, 1);
    assert.equal(page.url(), origin + "/");
    await page.reload();
    await login.waitFor();
    assert.equal(checks, 2);
    assert.equal(page.url(), origin + "/");
    console.log("PASS logout does not restart SSO, anonymous check returns to manual login once");

    outcome = "denied";
    await page.reload();
    await page.getByText(/이 계정에는 콘솔 사용 권한이 없습니다/).waitFor();
    assert.equal(checks, 3);
    outcome = "failed";
    await page.reload();
    await page.getByText(/로그인 상태를 확인하지 못했습니다/).waitFor();
    assert.equal(checks, 4);
    home = 403;
    await page.reload();
    await page.getByText(/이 계정에는 콘솔 사용 권한이 없습니다/).waitFor();
    assert.equal(checks, 4);
    assert.deepEqual(errors, []);
    console.log("PASS a denied account, a failed check or revoked access never triggers a second sign-in");
  } finally {
    initial.resolve();
    await page.close();
  }
}
