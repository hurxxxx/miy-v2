#!/usr/bin/env node
// Verify an existing, idle demo workspace without submitting a turn, build or deployment.
// See docs/CODEX-CONSOLE.md. Only this process's browser sessions are used.
import { constants } from "node:fs";
import { open } from "node:fs/promises";
import { isAbsolute } from "node:path";
import { parseArgs } from "node:util";
import { chromium } from "@playwright/test";

const results = [];
let stage = "arguments";
function expect(condition, code) {
  if (!condition) throw Object.assign(new Error(code), { safeCode: code });
}
function passed(check) {
  results.push(check);
}
function origin(input) {
  const url = new URL(input);
  expect(url.protocol === "https:" && url.origin === input, "https_origin_required");
  return url.origin;
}
async function identities(path) {
  expect(isAbsolute(path), "absolute_credentials_path_required");
  const file = await open(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  try {
    const stat = await file.stat();
    expect(stat.isFile() && stat.uid === process.getuid() && !(stat.mode & 0o077) && stat.size <= 16_384, "private_file_required");
    const accounts = JSON.parse(await file.readFile("utf8"));
    for (const key of ["owner", "outsider"]) {
      const who = accounts[key];
      expect(typeof who?.username === "string" && who.username && typeof who.password === "string" && who.password, "account_required");
    }
    expect(accounts.owner.username !== accounts.outsider.username, "distinct_accounts_required");
    return accounts;
  } finally {
    await file.close();
  }
}

async function verify(browser, site, issuer, room, accounts, role) {
  const owner = role === "owner";
  const ctx = await browser.newContext({ locale: "ko-KR", viewport: { width: 1366, height: 850 } });
  const home = (from = site) => ctx.request.post(site + "/api/home", { headers: { origin: from }, data: {} });
  const session = async () => (await ctx.cookies(site)).find(c => c.name === "__Host-miycodex");
  let admitWorkspace;
  const preflight = new Promise(resolve => { admitWorkspace = resolve; });
  try {
    stage = role + "_login";
    const page = await ctx.newPage();
    if (owner) {
      await page.addInitScript(({ site, room }) => {
        if (location.origin === site) localStorage.setItem("miy-codex-room", room);
      }, { site, room });
    }
    expect((await home()).status() === 401, "anonymous_admission");
    await page.goto(site);
    await page.locator('a[href="/auth/login"]').click();
    const form = page.locator("form").filter({ has: page.locator("input[name=username]") });
    await form.waitFor();
    const url = new URL(page.url());
    expect(url.origin === issuer && new URL(await form.getAttribute("action"), url).origin === issuer
      && url.searchParams.get("client_id") === "miy-codex-web"
      && url.searchParams.get("redirect_uri") === site + "/auth/callback"
      && url.searchParams.get("code_challenge_method") === "S256", "oidc_target_mismatch");
    // Keep the UI from auto-selecting a different workspace or resuming an
    // interrupted thread until the target has been checked through the API.
    await page.route(site + "/api/home", async route => {
      if (await preflight) await route.continue();
      else await route.abort();
    });
    await form.locator("input[name=username]").fill(accounts[role].username);
    await form.locator("input[name=password]").fill(accounts[role].password);
    const [callback] = await Promise.all([
      page.waitForResponse(r => r.url().startsWith(site + "/auth/callback?")),
      form.locator("#kc-login").click(),
    ]);
    if (!owner) {
      expect(callback.status() === 403 && !await session() && (await home()).status() === 401, "outsider_not_denied");
      passed("outsider_denied_without_session");
      return;
    }
    const cookie = await session();
    expect(callback.status() === 303 && cookie?.secure && cookie.httpOnly && cookie.domain === new URL(site).hostname
      && cookie.path === "/" && cookie.expires > Date.now() / 1000 && cookie.expires <= Date.now() / 1000 + 28805, "invalid_owner_session");
    passed("owner_oidc_and_host_cookie");
    stage = "owner_access";
    expect((await home(issuer)).status() === 403, "unexpected_origin_accepted");
    const res = await home();
    expect(res.ok(), "home_unavailable");
    const data = await res.json();
    expect(data.localOwner === true && data.subscriptionActive === true && data.miyConnected === true, "owner_connection_required");
    expect(data.host?.state === "ok", "host_check_not_ok");
    passed("owner_connection_and_healthy_host");
    stage = "workspace";
    const selected = data.rooms.find(r => r.id === room);
    expect(selected?.appInstanceId && !selected.busy && selected.status === "idle" && selected.thread, "idle_workspace_required");
    const events = await ctx.request.post(site + "/api/events", { headers: { origin: site }, data: { room } });
    expect(events.ok(), "events_unavailable");
    const feed = await events.json();
    expect(!feed.readonly && !feed.approval && !feed.progress && !feed.setupError
      && feed.thread === selected.thread && feed.status === "idle", "workspace_not_ready");
    admitWorkspace(true);
    const heading = page.locator('.ws-head[aria-current="true"] .ws-app');
    await heading.waitFor();
    expect(await heading.innerText() === selected.app, "wrong_workspace");
    await page.locator(".composer textarea:enabled").waitFor();
    await page.getByTitle("dev 게시", { exact: true }).waitFor();
    passed("idle_workspace_composer_and_publish_controls");
    stage = "workspace_fonts";
    const koreanReady = await heading.evaluate(async node => {
      const style = getComputedStyle(node);
      const faces = await document.fonts.load(style.fontWeight + " " + style.fontSize + " " + style.fontFamily, "개발 게시");
      return faces.some(face => face.family.includes("Pretendard Variable") && face.status === "loaded");
    });
    expect(koreanReady, "korean_font_missing");
    passed("self_hosted_korean_font");
    stage = "workspace_layout";
    for (const width of [1366, 390]) {
      await page.setViewportSize({ width, height: 820 });
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth + 1),
        "horizontal_overflow");
    }
    passed("desktop_and_mobile_layout");
  } finally {
    admitWorkspace(false);
    try {
      if (await session()) {
        const res = await ctx.request.post(site + "/auth/logout", { headers: { origin: site } });
        expect(res.ok() && (await home()).status() === 401, "session_cleanup_failed");
        passed("own_session_signed_out");
      }
    } finally {
      await ctx.close();
    }
  }
}

try {
  const { values } = parseArgs({
    options: Object.fromEntries(["origin", "identity-origin", "credentials-file", "room"].map(k => [k, { type: "string" }])),
  });
  const site = origin(values.origin), issuer = origin(values["identity-origin"]);
  const room = values.room;
  expect(issuer !== site && /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/.test(room), "invalid_installation_or_room");
  stage = "credentials";
  const accounts = await identities(values["credentials-file"]);
  stage = "browser";
  const browser = await chromium.launch();
  try {
    for (const role of ["outsider", "owner"]) await verify(browser, site, issuer, room, accounts, role);
  } finally {
    await browser.close();
  }
  console.log(JSON.stringify({ status: "PASS", checks: results }));
} catch (error) {
  const code = error.safeCode || (error.name === "TimeoutError" ? "timeout" : "check_failed");
  console.log(JSON.stringify({ status: "FAIL", stage, code, checks: results }));
  process.exitCode = 1;
}
