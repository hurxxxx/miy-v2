import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";

export function answerActivity(route, status = 204) {
  const request = route.request();
  assert.equal(request.method(), "POST");
  assert.equal(request.headers().origin, new URL(request.url()).origin);
  return route.fulfill({ status });
}

// Exercise first paint with a slow home read and a real document navigation
// on return. The gateway tests cover state consumption and session issuance.
export async function checkSignIn(browser, dist) {
  const origin = "https://sso-test.invalid";
  const context = await browser.newContext();
  const page = await context.newPage();
  page.setDefaultTimeout(7000);
  const login = page.locator('a[href="/auth/login"]');
  const workspace = page.locator(".app");
  let checks = 0, logins = 0, home = 401, outcome = "checked";
  let activity = 204, touches = 0, delayed;
  await page.clock.install();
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
  await context.route(origin + "/**", async route => {
    const url = new URL(route.request().url());
    if (url.pathname === "/site-brand.json") return route.fulfill({ status: 404 });
    if (url.pathname === "/auth/activity") {
      ++touches;
      return answerActivity(route, activity);
    }
    if (url.pathname === "/api/home") {
      await initial.promise;
      if (delayed) await delayed.promise;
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

    const other = await context.newPage();
    await other.goto(origin);
    await other.locator(".app").waitFor();
    assert.equal(checks, 1);
    await page.bringToFront();
    assert.equal(touches, 0);
    await page.evaluate(() => window.dispatchEvent(new KeyboardEvent("keydown")));
    await page.clock.fastForward(16000);
    assert.equal(touches, 0);
    await Promise.all([page.waitForResponse(origin + "/auth/activity"), page.keyboard.press("Shift")]);
    await page.getByRole("button", { name: "로그아웃" }).click();
    assert.equal(touches, 1);
    await login.waitFor();
    await page.clock.fastForward(16000);
    await other.locator('a[href="/auth/login"]').waitFor({ timeout: 7000 });
    assert.equal(await other.locator(".app").count(), 0);
    await other.close();
    assert.equal(checks, 1);
    assert.equal(page.url(), origin + "/");
    console.log("PASS another console tab closes on its next home read without an SSO redirect");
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

    // A slow home read may return 200 after activity already ended the session.
    home = 200;
    for (activity of [401, 403]) {
      await page.reload();
      await workspace.waitFor();
      delayed = Promise.withResolvers();
      const poll = page.waitForRequest(origin + "/api/home");
      await page.clock.fastForward(16000);
      await poll;
      await page.keyboard.press("Shift");
      await login.waitFor();
      if (activity === 403) await page.getByText(/이 계정에는 콘솔 사용 권한이 없습니다/).waitFor();
      const response = page.waitForResponse(origin + "/api/home");
      delayed.resolve();
      delayed = undefined;
      await (await response).finished();
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      assert.equal(await workspace.count(), 0, "a stale poll reopened the workspace");
      assert.equal(await login.count(), 1);
      assert.equal(checks, 4);
    }
    assert.equal(touches, 3);
    assert.deepEqual(errors, []);
    console.log("PASS trusted input, throttling and session loss during an in-flight home read");
  } finally {
    initial.resolve();
    await context.close();
  }
}
