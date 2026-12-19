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

const guide = {
  version: 1, revision: 1, courses: [
    { id: "start", title: "입문", description: "세 단계를 따라가세요.", sections: [], lessons: [
      { item: "screen", title: "홈 구성 살펴보기", tip: "바로가기를 찾으세요." },
      { item: "demo", title: "앱 전환 체험", tip: "열린 앱을 선택하세요." },
      { item: "guide", title: "결과 읽기", tip: "측정 범위를 확인하세요." },
    ] },
    { id: "design", title: "화면 비교", description: "두 화면을 비교합니다.", lessons: [
      { item: "book", title: "안내부터 읽기", tip: "첫 쪽부터 보세요." },
      { item: "demo", title: "시안 둘러보기", tip: "앱 전환 위치를 보세요." },
    ], sections: [
      { id: "samples", title: "시안 모음", items: ["screen", "demo"] },
      { id: "evidence", title: "근거 자료", items: ["table", "book", "guide"] },
    ] },
  ],
};

async function setup(page: Page, surface: "portal" | "console" | "dev_portal" = "portal") {
  await mockSurface(page, surface);
  const state = { admin: true, viewer: "viewer", guide: undefined as typeof guide | undefined, requests: [] as string[] };
  await page.route("**/auth/options", r => r.fulfill({ json: { ...browserOptions(r), workspaceLauncher: true } }));
  await page.route("**/api/**", r => {
    const path = new URL(r.request().url()).pathname;
    if (path === "/api/v1/me") return r.fulfill({ json: browserUser(r, {
      id: state.viewer, name: "관리 담당자", csrf: "fixture", admin: false,
    }) });
    if (path === "/api/v1/me/workspaces")
      return r.fulfill({ json: { console: state.admin ? "admin" : "prod", dev: true, codexOrigin: null } });
    if (!path.startsWith(base)) return r.fulfill({ json: [] });
    state.requests.push(path);
    if (!state.admin) return r.fulfill({ status: 403, json: { error: { code: "forbidden" } } });
    if (path === base) return r.fulfill({ json: { items, guide: state.guide } });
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

test("a lesson follows the curated order, resumes per course and completes only by choice", async ({ page }) => {
  const state = await setup(page);
  state.guide = guide;
  await page.goto("/materials");
  await expect(page.locator(".lessons-row strong")).toHaveText(["홈 구성 살펴보기", "앱 전환 체험", "결과 읽기"]);
  await expect(page.locator(".materials-entry")).toHaveCount(0);
  await expect(page.getByRole("progressbar")).toHaveAttribute("value", "0");
  await page.getByRole("link", { name: "1강 시작하기" }).click();
  await expect(page).toHaveURL(/\/materials\/screen\?course=start$/);
  await expect(page.getByText("바로가기를 찾으세요.")).toBeVisible();
  await page.locator(".materials-back").click();
  await expect(page.getByRole("progressbar")).toHaveAttribute("value", "0");
  await page.getByRole("link", { name: "1강 이어 보기" }).click();
  await page.getByRole("button", { name: "완료하고 다음" }).click();
  await expect(page.locator("iframe.materials-demo")).toBeVisible();
  await page.locator(".materials-back").click();
  await expect(page.getByRole("progressbar")).toHaveAttribute("value", "1");
  await page.reload();
  await page.getByRole("link", { name: "2강 이어 보기" }).click();
  await page.getByRole("link", { name: "이전 레슨" }).click();
  await expect(page.getByRole("img", { name: "화면 보기" })).toBeVisible();
  await page.getByRole("button", { name: "완료하고 다음" }).click();
  await expect(page.getByText("열린 앱을 선택하세요.")).toBeVisible();
  await page.getByRole("button", { name: "완료하고 다음" }).click();
  await expect(page.locator(".materials-reading")).toBeVisible();
  await page.getByRole("button", { name: "완료하고 목차로" }).click();
  await expect(page.getByRole("progressbar")).toHaveAttribute("value", "3");
  await page.getByRole("link", { name: "다음 과정" }).click();
  await expect(page.getByRole("heading", { name: "화면 비교" })).toBeVisible();
  await expect(page.getByRole("progressbar")).toHaveAttribute("value", "0");
  await page.locator(".lessons-course").first().click();
  await page.getByRole("button", { name: "진도 초기화" }).click();
  await expect(page.getByRole("link", { name: "1강 시작하기" })).toBeVisible();
});

test("search finds lessons and originals, and category folders keep their own reading order", async ({ page }) => {
  const state = await setup(page);
  state.guide = guide;
  await page.goto("/materials");
  const search = page.getByRole("textbox", { name: "레슨, 제목, 주제, 파일명 검색" });
  await search.pressSequentially("ㅂㄹㄱㄱ");
  await expect(search).toBeFocused();
  await expect(page.locator(".materials-entry")).toHaveCount(1);
  await page.locator(".lessons-matches").getByRole("link", { name: /홈 구성 살펴보기/ }).click();
  await expect(page).toHaveURL(/\/materials\/screen\?course=start$/);
  await page.locator(".materials-back").click();
  await page.locator(".lessons-course").nth(1).click();
  // Reusing an in-page link should move focus even when its hash hasn't changed.
  for (let i = 0; i < 2; i++) {
    await page.getByRole("link", { name: "참고 자료 5건" }).press("Enter");
    await expect(page.getByRole("region", { name: "주제별 참고 자료" })).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(page.getByRole("link", { name: "5건 모두 보기" })).toBeFocused();
  }
  await page.getByRole("link", { name: /근거 자료/ }).click();
  await expect(page.locator(".materials-entry strong")).toHaveText(["측정 결과", "안내서", "검증 보고서"]);
  await page.getByRole("button", { name: "목록 보기" }).click();
  await page.getByRole("link", { name: /측정 결과/ }).click();
  await page.getByRole("link", { name: "다음 자료" }).click();
  await expect(page.getByRole("heading", { name: "안내서" })).toBeVisible();
  await page.getByRole("link", { name: "목록으로" }).click();
  await expect(page.getByRole("combobox", { name: "카테고리" })).toHaveValue("section/evidence");
  await expect(page.locator(".materials-list #item-book")).toBeFocused();
  await page.getByRole("combobox", { name: "카테고리" }).selectOption("section/samples");
  await expect(page.locator(".materials-entry strong")).toHaveText(["화면 보기", "포털 체험"]);
  await page.getByRole("combobox", { name: "카테고리" }).selectOption("design");
  await expect(page.locator(".materials-entry")).toHaveCount(5);
  await page.getByRole("button", { name: /체험 1/ }).click();
  await expect(page.locator(".materials-entry strong")).toHaveText("포털 체험");
  await page.locator(".materials-to-lessons").click();
  await expect(page.getByRole("heading", { name: "화면 비교" })).toBeVisible();
  await page.getByRole("link", { name: /전체 자료 5/ }).click();
  await expect(page.locator(".materials-entry")).toHaveCount(5);
  await page.getByRole("link", { name: /포털 체험/ }).click();
  await expect(page.locator(".lessons-continue")).toHaveCount(0);
  await page.getByRole("link", { name: "목록으로" }).click();
  await expect(page.locator(".materials-entry")).toHaveCount(5);
});

test("a shared example uses its selected course, with private progress per user and revision", async ({ page }) => {
  const state = await setup(page);
  state.guide = guide;
  await page.goto("/materials/demo?course=design");
  await expect(page.getByText("앱 전환 위치를 보세요.")).toBeVisible();
  await page.getByRole("button", { name: "완료하고 목차로" }).click();
  await expect(page.getByRole("progressbar")).toHaveAttribute("value", "1");
  await expect(page.getByRole("link", { name: "1강 이어 보기" })).toBeVisible();
  const saved = await page.evaluate(() => sessionStorage.getItem("miy.materials.progress.viewer"));
  expect(saved).not.toMatch(/시안|앱 전환|design|demo|offline.html/);
  state.viewer = "another";
  await page.reload();
  await expect(page.getByRole("progressbar")).toHaveAttribute("value", "0");
  state.viewer = "viewer";
  await page.reload();
  await expect(page.getByRole("progressbar")).toHaveAttribute("value", "1");
  state.guide = { ...guide, revision: 2 };
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(page.getByRole("progressbar")).toHaveAttribute("value", "0");
  await page.goto("/materials/demo?course=start");
  await expect(page.getByText("열린 앱을 선택하세요.")).toBeVisible();
  state.admin = false;
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(page.getByText("관리자만 자료실을 이용할 수 있습니다.")).toBeVisible();
  await expect(page.locator("iframe.materials-demo, .lessons-continue")).toHaveCount(0);
});

test("direct and stale lesson links remain usable with tab storage blocked", async ({ page }) => {
  const state = await setup(page);
  state.guide = guide;
  await page.addInitScript(() => Object.defineProperty(window, "sessionStorage", {
    get() { throw new DOMException("disabled", "SecurityError"); },
  }));
  await page.goto("/materials/screen?course=start");
  await page.getByRole("button", { name: "완료하고 다음" }).click();
  await expect(page.locator("iframe.materials-demo")).toBeVisible();
  for (const suffix of ["", "?course=missing", "?course=design"]) {
    await page.goto("/materials/screen" + suffix);
    await expect(page.getByRole("heading", { name: "화면 보기" })).toBeVisible();
    await expect(page.locator(".lessons-continue")).toHaveCount(0);
  }
  await page.getByRole("link", { name: "목록으로" }).click();
  await expect(page.locator(".materials-entry")).toHaveCount(5);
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
