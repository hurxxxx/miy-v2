import { test, expect, type Page } from "@playwright/test";
import { browserOptions, browserUser, mockSurface } from "./browser-surface";

const base = "/api/v1/me/materials";
const image = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=", "base64");
const items = [
  { id: "demo", title: "포털 체험", kind: "demo", topic: "design", filename: "offline.html" },
  { id: "guide", title: "검증 보고서", kind: "markdown", topic: "platform", filename: "report.md" },
  { id: "book", title: "안내서", kind: "pdf", topic: "cli", filename: "book.pdf", pages: 2 },
  { id: "table", title: "측정 결과", kind: "csv", topic: "design", filename: "results.csv" },
  { id: "screen", title: "화면 보기", kind: "image", topic: "portal", filename: "screen.png", cover: true },
].map(item => ({ cover: false, pages: 0, date: "2026-12-19", summary: "", size: 76, ...item }));

async function setup(page: Page, surface: "portal" | "console" | "dev_portal" = "portal") {
  await mockSurface(page, surface);
  const state = { admin: true, requests: [] as string[] };
  await page.route("**/auth/options", r => r.fulfill({ json: { ...browserOptions(r), workspaceLauncher: true } }));
  await page.route("**/api/**", r => {
    const path = new URL(r.request().url()).pathname;
    if (path === "/api/v1/me") return r.fulfill({ json: browserUser(r, {
      id: "viewer", name: "관리 담당자", csrf: "fixture", admin: false,
    }) });
    if (path === "/api/v1/me/workspaces")
      return r.fulfill({ json: { console: state.admin ? "admin" : "prod", dev: true, codexOrigin: null } });
    if (!path.startsWith(base)) return r.fulfill({ json: [] });
    state.requests.push(path);
    if (!state.admin) return r.fulfill({ status: 403, json: { error: { code: "forbidden" } } });
    if (path === base) return r.fulfill({ json: { items } });
    if (path.endsWith("/demo/file")) return r.fulfill({ body: "<!doctype html><button onclick=\"this.textContent='OK'\">Start</button>" });
    if (path.endsWith("/guide/file")) return r.fulfill({ body: [
      "# 결과", "", "[링크](https://example.test/)", "", "<script>alert(0)</script>", "",
      "![외부](https://example.test/image)", "", "|검사|결과|", "|---|---|", "|본문|완료|",
    ].join("\n") });
    if (path.endsWith("/table/file")) return r.fulfill({ body: 'title,value\n"one, one","a\nb"\nother,42\n' });
    return r.fulfill({ contentType: "image/png", body: image });
  });
  return state;
}

test("only the admin workspace gets the materials menu, and a revoked session loses the viewer", async ({ page }) => {
  const state = await setup(page);
  await page.goto("/");
  await page.getByRole("link", { name: "자료실", exact: true }).click();
  await expect(page.getByRole("heading", { name: "자료실" })).toBeVisible();
  await page.getByRole("link", { name: /포털 체험/ }).click();
  const demo = page.locator("iframe.materials-demo");
  await expect(demo).toHaveAttribute("sandbox", "allow-scripts");
  await expect(demo).toHaveAttribute("referrerpolicy", "no-referrer");
  const frame = page.frameLocator("iframe.materials-demo");
  await frame.getByText("Start").click();
  await expect(frame.getByText("OK")).toBeVisible();
  expect(await frame.locator("body").evaluate(() => self.origin)).toBe("null");
  expect(await frame.locator("meta[http-equiv]").getAttribute("content")).toContain("connect-src 'none'");
  await page.getByRole("button", { name: "처음부터" }).click();
  await expect(frame.getByText("Start")).toBeVisible();
  state.admin = false;
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(page.getByText("관리자만 자료실을 이용할 수 있습니다.")).toBeVisible();
  await expect(demo).toHaveCount(0);
  await expect(page.getByRole("link", { name: "자료실" })).toHaveCount(0);
  state.requests = [];
  await page.goto("/materials/guide");
  await expect(page.getByText("관리자만 자료실을 이용할 수 있습니다.")).toBeVisible();
  expect(state.requests.every(path => path === base)).toBe(true);
});

test("filters and selected card survive navigation, reports are inert and remote media stays blocked", async ({ page }) => {
  await setup(page);
  const external: string[] = [];
  await page.route("https://example.test/**", r => { external.push(r.request().url()); return r.abort(); });
  await page.goto("/materials");
  await page.getByRole("button", { name: "목록 보기" }).click();
  await page.getByRole("textbox", { name: "제목, 주제, 파일명 검색" }).fill("ㄱㅈㅂㄱㅅ");
  await expect(page.locator(".materials-list .materials-entry")).toHaveCount(1);
  await page.getByRole("link", { name: /검증 보고서/ }).click();
  await expect(page.getByRole("cell", { name: "완료" })).toBeVisible();
  await expect(page.locator("article :is(script,a,img,iframe,style)")).toHaveCount(0);
  expect(external).toHaveLength(0);
  await page.getByRole("link", { name: "목록으로" }).click();
  await expect(page.getByRole("textbox", { name: "제목, 주제, 파일명 검색" })).toHaveValue("ㄱㅈㅂㄱㅅ");
  await expect(page.locator(".materials-list .materials-entry")).toHaveCount(1);
  await page.getByRole("button", { name: "필터 초기화" }).click();
  await page.getByRole("combobox", { name: "주제" }).selectOption("design");
  await expect(page.locator(".materials-entry")).toHaveCount(2);
  await page.getByRole("button", { name: /데이터 1/ }).click();
  await page.getByRole("link", { name: /측정 결과/ }).click();
  await expect(page.getByRole("cell", { name: "one, one" })).toBeVisible();
  await page.getByRole("textbox", { name: "표 안에서 검색" }).fill("42");
  await expect(page.getByRole("row")).toHaveCount(2);
  await expect(page.getByRole("cell", { name: "42" })).toBeVisible();
});

test("PDF pages and images use the protected preview route and original is a download", async ({ page }) => {
  const state = await setup(page);
  await page.goto("/materials/book");
  await expect(page.getByRole("img", { name: "안내서" })).toHaveAttribute("src", base + "/book/page-1");
  await page.getByRole("button", { name: "다음 페이지" }).click();
  await expect(page.getByRole("button", { name: "다음 페이지" })).toBeDisabled();
  await expect(page.getByRole("img", { name: "안내서" })).toHaveAttribute("src", base + "/book/page-2");
  await expect(page.getByRole("link", { name: "원본 다운로드" })).toHaveAttribute("download", "book.pdf");
  await expect(page.getByRole("link", { name: "원본 다운로드" })).toHaveAttribute("href", base + "/book/file");
  await page.getByRole("button", { name: "확대", exact: true }).click();
  await page.getByRole("button", { name: "화면에 맞추기" }).click();
  await page.goto("/materials/screen");
  await expect(page.getByRole("img", { name: "화면 보기" })).toHaveAttribute("src", base + "/screen/cover");
  await page.getByRole("button", { name: "화면 넓게 보기" }).click();
  await page.getByRole("button", { name: "넓게 보기 종료" }).click();
  await expect(page.getByRole("button", { name: "화면 넓게 보기" })).toBeVisible();
  expect(state.requests.some(path => path.endsWith("/file"))).toBe(false);
  await page.goto("/materials/unknown");
  await expect(page.getByText("자료를 찾을 수 없습니다.")).toBeVisible();
});

for (const surface of ["dev_portal", "console"] as const) {
  test(surface + " does not offer or request materials", async ({ page }) => {
    const state = await setup(page, surface);
    await page.goto("/materials");
    await expect(page.locator(".shell")).toBeVisible();
    await expect(page.getByRole("link", { name: "자료실" })).toHaveCount(0);
    expect(state.requests).toHaveLength(0);
  });
}
