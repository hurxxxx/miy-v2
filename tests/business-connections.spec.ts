import { expect, test, type Page } from "@playwright/test";
import { browserUser, defaultPreferences, mockSurface } from "./browser-surface";

const id = (i: number) => "ab020a10-6082-46b5-9213-" + i.toString().padStart(12, "0");
const fields = [
  { name: "name", title: "이름", required: true, external: true },
  { name: "status", title: "상태", required: false, external: true },
  { name: "note", title: "내부 메모", required: false, external: false },
];
const operations = [
  { name: "get", summary: "단건 조회", effect: "read" },
  { name: "search", summary: "검색", effect: "read" },
  { name: "create", summary: "신규 등록", effect: "write" },
  { name: "download", summary: "첨부 파일 받기", effect: "download" },
];
const resource = { name: "items", title: "품목", description: "등록된 품목과 관련 문서를 검색합니다.",
  read: "workspace", write: "owner", hash: "a".repeat(64), fields, operations };
const at = new Date().toISOString();
const recentAccess = [{ at, client: "miy-cli", resource: "items", operation: "get",
  outcome: "succeeded", actor: "viewer", installationId: id(1) }];

async function setup(page: Page, admin: boolean, english = false) {
  await mockSurface(page, admin ? "console" : "portal");
  const apps = Array.from({ length: 120 }, (_, i) => ({
    name: i ? "업무 " + i : "물품 관리", installationId: id(i + 1), releaseId: id(i + 200), provider: id(i + 400),
    version: "2.0.1", environment: i % 2 ? "dev" : "prod", running: true, indexed: true,
    resources: i === 1 ? [] : [resource], imports: {}, operationCount: 6, managedCount: 4, undocumented: 1,
  }));
  const consumers = apps.map(a => ({ name: a.name, appKey: "office", provider: a.provider }));
  const offers = ["local", "agent"].map((channel, i) => ({
    id: id(810 + i), label: i ? "사내 도우미" : "개인 CLI 세션", client: i ? "assistant" : "miy-cli", channel,
    environment: i ? "dev" : "prod", app: apps[0].name, title: resource.title, resource: resource.name,
    fields: fields.filter(f => f.external), operations: operations.map(o => ({...o, write: o.effect === "write", bytes: o.name === "download"})),
  }));
  const sessions = [{ id: id(951), name: "작업용 노트북", createdAt: at, expiresAt: at }];
  const path = admin ? "/api/v1/business-admin" : "/api/v1/me/business";
  const state = { writes: [] as Record<string,unknown>[], deletes: 0, fail: false, initial: false };
  let current: object[] = [];
  await page.route("**/api/**", async route => {
    const r = route.request();
    const url = new URL(r.url()).pathname;
    const reply = (json: unknown, status = 200) => route.fulfill({ json, status });
    if (url === "/api/v1/me") return reply(browserUser(route, { id: "viewer", name: "사용자", admin,
      csrf: "fixture", preferences: {...defaultPreferences, locale: english ? "en-US" : "ko-KR", theme: english ? "dark" : "light" } }));
    if (!url.startsWith(path)) return reply([]);
    if (admin && url.endsWith("/operations")) {
      expect(url).toBe(path + "/installations/" + id(1) + "/releases/" + id(200) + "/operations");
      return reply({ installationId: id(1), releaseId: id(200), items: [
        { operationId: "listItems", path: "/items", method: "get", managed: false, hasDescription: false },
        { operationId: "business.items.get", path: "/resources/items/get", method: "post", managed: true, hasDescription: true },
      ] });
    }
    if (r.method() === "GET") {
      if (state.initial) return reply({ error: { code: "forbidden" } }, 403);
      return reply(admin ? { apps, connections: current, consumers, recentAccess } : { offers, sessions, links: current, recentAccess });
    }
    expect(r.headers()["x-miy-csrf"]).toBe("fixture");
    const action = path + (admin ? "/connections" : "");
    if (r.method() === "DELETE") {
      expect(url).toBe(action + "/" + id(850));
      state.deletes++;
      current = [];
      return route.fulfill({ status: 204, body: "" });
    }
    expect(r.method()).toBe("POST");
    expect(url).toBe(action);
    const body = r.postDataJSON();
    state.writes.push(body);
    if (state.fail) return reply({ error: { code: "business_contract_changed" } }, 409);
    current = [{ id: id(850), environment: "prod", linkedAt: at, label: "개인 CLI 세션", delayedEvents: 3, nextAttemptAt: at, ...body }];
    return reply({ id: id(850) });
  });
  await page.goto(admin ? "/admin/business" : "/settings/business");
  await expect(page.locator(".biz")).toBeVisible();
  return state;
}

async function shot(page: Page, name: string) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
  if (process.env.BIZ_UI_SCREENSHOTS) await page.screenshot({ path: process.env.BIZ_UI_SCREENSHOTS + "/" + name + ".png" });
}
const confirm = (page: Page, name: string) => page.getByRole("dialog").getByRole("button", { name, exact: true }).click();
async function revoke(page: Page) {
  await page.locator(".biz").getByRole("button", { name: "연결 해제" }).click();
  await confirm(page, "연결 해제");
  await expect(page.locator(".biz").getByRole("button", { name: "연결 해제" })).toHaveCount(0);
}

test("console searches 120 apps, verifies scope, subscribes and revokes", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const s = await setup(page, true);
  await expect(page.locator(".biz-menu button")).toHaveCount(120);
  await shot(page, "catalog");
  const search = page.locator(".biz").getByRole("searchbox");
  await search.fill("업무 119");
  await expect(page.locator(".biz-menu button")).toHaveCount(1);
  await page.getByLabel("환경", { exact: true }).selectOption("prod");
  await expect(page.getByText("조건에 맞는 앱이나 연결이 없습니다.")).toBeVisible();
  await search.fill("물품");
  await page.getByRole("button", { name: "연결 승인 설정" }).click();
  await page.getByLabel("사용할 앱").selectOption(id(402));
  await page.getByRole("checkbox", { name: /단건 조회/ }).check();
  await page.getByRole("checkbox", { name: /변경 알림/ }).check();
  await page.getByRole("checkbox", { name: /이름/ }).check();
  await page.getByText("특정 레코드로 제한").click();
  await page.locator(".biz textarea").fill("invalid");
  const review = page.getByRole("button", { name: "승인 범위 검토" });
  await expect(review).toBeDisabled();
  await page.locator(".biz textarea").fill(id(1001));
  await review.scrollIntoViewIfNeeded();
  await shot(page, "approval");
  await review.click();
  await expect(page.getByRole("dialog")).toContainText("레코드 1개로 제한");
  expect(s.writes).toHaveLength(0);
  await confirm(page, "연결 승인");
  await expect(page.locator(".biz-card")).toHaveCount(1);
  await expect(page.getByText(/전달 대기 중인 변경 알림 3건/)).toBeVisible();
  expect(s.writes).toEqual([expect.objectContaining({ client: id(402), installationId: id(1), releaseId: id(200),
    channel: "app", resource: "items", contractHash: resource.hash, fields: ["name"], operations: ["get"],
    recordIds: [id(1001)], events: true })]);
  await revoke(page);
  expect(s.deletes).toBe(1);
  await page.getByRole("button", { name: "최근 사용 기록" }).click();
  await expect(page.locator(".biz table")).toContainText("viewer");
});

test("the administrator can distinguish metadata from approved data without running a route", async ({ page }) => {
  const s = await setup(page, true);
  await page.getByText("API 목록 확인").click();
  const table = page.locator(".biz-inventory table");
  await expect(table).toContainText("business.items.get");
  await page.getByLabel("API 상태").selectOption("missing");
  await expect(table).toContainText("GET /items");
  await expect(table).not.toContainText("business.items.get");
  await page.getByRole("searchbox", { name: "작업 이름 또는 경로 검색" }).fill("listitems");
  await expect(table.locator("tbody tr")).toHaveCount(1);
  await shot(page, "inventory");
  await page.locator(".biz-menu button").nth(1).click();
  await expect(page.locator(".biz-blank code")).toHaveText("miy app data-plan");
  expect(s.writes).toHaveLength(0);
});

test("admin scopes never carry over to another channel and old contracts fail closed", async ({ page }) => {
  const s = await setup(page, true);
  await page.getByRole("button", { name: "연결 승인 설정" }).click();
  const channel = page.getByRole("combobox", { name: "연결 대상" });
  await channel.selectOption("workspace");
  await expect(page.getByRole("checkbox", { name: /신규 등록|첨부 파일/ })).toHaveCount(0);
  await page.getByRole("checkbox", { name: /내부 메모/ }).check();
  await channel.selectOption("agent");
  await expect(page.getByRole("checkbox", { name: /내부 메모/ })).toHaveCount(0);
  await page.getByLabel("OAuth 클라이언트 ID").fill("assistant");
  await page.getByRole("checkbox", { name: /신규 등록/ }).check();
  await page.getByRole("checkbox", { name: /상태/ }).check();
  const review = page.getByRole("button", { name: "승인 범위 검토" });
  await expect(review).toBeDisabled();
  await page.getByRole("checkbox", { name: /이름/ }).check();
  s.fail = true;
  await review.click();
  await confirm(page, "연결 승인");
  await expect(page.getByText(/계약이 변경됐습니다/).first()).toBeVisible();
  expect(s.writes).toHaveLength(1);
  await expect(page.locator(".biz-grant")).toBeVisible();
});

test("personal access is linked to one selected CLI session, then revoked", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const s = await setup(page, false);
  await page.getByRole("button", { name: "범위 선택" }).first().click();
  await expect(page.getByText("miy business setup miy-work")).toBeVisible();
  await page.getByRole("checkbox", { name: /검색/ }).check();
  await page.getByRole("checkbox", { name: /이름/ }).check();
  const connect = page.getByRole("button", { name: "이 범위로 연결" });
  await expect(connect).toBeDisabled();
  await page.locator(".biz select").selectOption(id(951));
  await expect(page.locator(".biz input:checked")).toHaveCount(0);
  await page.getByRole("checkbox", { name: /검색/ }).check();
  await page.getByRole("checkbox", { name: /이름/ }).check();
  await connect.scrollIntoViewIfNeeded();
  await shot(page, "session");
  await connect.click();
  await confirm(page, "이 범위로 연결");
  await expect(page.getByRole("button", { name: "연결 해제" })).toBeVisible();
  await page.getByText("도구 설정 방법").click();
  await page.evaluate(() => {
    Object.defineProperty(navigator, "clipboard", { value: { writeText: (value: string) => {
      document.documentElement.dataset.copied = value;
    } } });
  });
  await page.getByRole("button", { name: "명령 복사" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-copied", "miy business setup miy-work");
  expect(s.writes).toEqual([{ connectionId: id(810), sessionId: id(951), fields: ["name"], operations: ["search"] }]);
  await revoke(page);
  expect(s.deletes).toBe(1);
});

test("remote connection uses the portal endpoint in English dark mode and recovers from lost access", async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 1024 });
  const s = await setup(page, false, true);
  await page.locator(".biz-card button").last().click();
  await expect(page.locator(".biz-grant .biz-setup code")).toHaveText(new URL(page.url()).origin + "/mcp/business");
  await expect(page.locator(".biz select")).toHaveCount(0);
  await shot(page, "personal-dark");
  s.initial = true;
  await page.locator(".biz-between button").first().click();
  await expect(page.locator(".biz-notice")).toBeVisible();
  s.initial = false;
  await page.locator(".biz-notice button").click();
  await expect(page.locator(".biz-card")).toHaveCount(2);
  expect(s.writes).toHaveLength(0);
});

test("A file opens on the portal, checks this account, then requests bytes only after a click", async ({ page }) => {
  await setup(page, false);
  const methods: string[] = [];
  const ticket = id(501);
  await page.route("**/me/business/downloads/*", async route => {
    const request = route.request();
    const method = request.method();
    methods.push(method);
    expect(new URL(request.url()).pathname).toBe("/api/v1/me/business/downloads/" + ticket);
    const headers = {
      "x-miy-link-ttl": "120",
      "content-type": "application/octet-stream", "content-length": "6",
      "content-disposition": "attachment; filename=\"download\"; filename*=UTF-8''" + encodeURIComponent("최종본.txt"),
    };
    await route.fulfill({ status: 200, headers, body: method === "HEAD" ? undefined : "sample" });
  });
  await page.goto("/business/download#" + ticket);
  await expect(page.getByText("최종본.txt")).toBeVisible();
  await expect(page.getByText("6바이트")).toBeVisible();
  expect(methods.every(m => m === "HEAD")).toBeTruthy();
  const [file] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("button", {name:"파일 내려받기"}).click(),
  ]);
  expect(file.suggestedFilename()).toBe("최종본.txt");
  expect(methods.filter(m => m === "GET")).toHaveLength(1);
  const count = methods.length;
  await page.goto("/business/download#https://example.invalid");
  await expect(page.getByText(/만료된 링크입니다/)).toBeVisible();
  expect(methods).toHaveLength(count);
});

test("recent login dialog preserves the review page and never auto-resubmits a write", async ({ page }) => {
  const state = await setup(page, true);
  const dialog = page.getByRole("dialog", {name:"다시 로그인해 주세요"});
  const reauth = () => page.evaluate(() => window.dispatchEvent(new Event("miy:reauthenticate")));
  await reauth();
  await expect(dialog).toContainText("변경 내용은 저장되지 않았습니다.");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect(state.writes).toHaveLength(0);
  await page.route("**/auth/login?prompt=login", route => route.fulfill({contentType:"text/html",body:"Login"}));
  await reauth();
  await dialog.getByRole("button", {name:"다시 로그인"}).click();
  await expect(page).toHaveURL(/\/auth\/login\?prompt=login$/);
  expect(await page.evaluate(() => sessionStorage.getItem("miy.returnTo"))).toBe("/admin/business");
  expect(state.writes).toHaveLength(0);
});
