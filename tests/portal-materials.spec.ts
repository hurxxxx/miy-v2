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
  const state = { admin: true, viewer: "viewer", evidence: null as unknown,
    checks: [] as string[], mutations: [] as string[], fail: false, missingInstaller: false, guide: undefined as typeof guide | undefined, requests: [] as string[] };
  await page.route("**/auth/options", r => r.fulfill({ json: { ...browserOptions(r), workspaceLauncher: true } }));
  await page.route("**/api/**", r => {
    const path = new URL(r.request().url()).pathname;
    if (r.request().method() !== "GET" && path.startsWith("/api/v1/me/tutorial/")) state.mutations.push(path);
    if (path === "/api/v1/me") return r.fulfill({ json: browserUser(r, {
      id: state.viewer, name: "관리 담당자", csrf: "fixture", admin: false,
    }) });
    if (path === "/api/v1/me/workspaces")
      return r.fulfill({ json: { console: state.admin ? "admin" : "prod", dev: true, codexOrigin: null } });
    if (path === "/api/v1/cli/install") return r.fulfill({ json: {
      cliVersion: "0.29.0", serverUrl: browserOptions(r).portalOrigin,
      commands: { unix: "install-unix", windows: "install-win" },
      downloads: state.missingInstaller ? [] : [{ target: "x86_64-apple-darwin" }, { target: "x86_64-pc-windows-msvc" }],
    } });
    if (path.startsWith("/api/v1/me/tutorial/")) {
      state.checks.push(path.split("/").pop()!);
      if (!state.admin) return r.fulfill({ status: 403, json: { error: { code: "forbidden" } } });
      if (state.fail) return r.fulfill({ status: 503, json: { error: { code: "unavailable" } } });
      return r.fulfill({ contentType: "application/json", body: JSON.stringify(state.evidence) });
    }
    if (r.request().method() !== "GET") state.mutations.push(path);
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
  await page.locator(".portal-account .portal-menu-button").click();
  await page.getByRole("link", { name: "튜토리얼", exact: true }).click();
  await expect(page.getByRole("heading", { name: "첫 앱 만들기" })).toBeVisible();
  await page.getByRole("link", { name: /참고 자료/ }).click();
  await expect(page.getByRole("heading", { name: "참고 자료" })).toBeVisible();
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
  await expect(page.getByRole("link", { name: "튜토리얼" })).toHaveCount(0);
  state.requests = [];
  await page.goto("/materials/guide");
  await expect(page.getByText("관리자만 자료실을 이용할 수 있습니다.")).toBeVisible();
  expect(state.requests.every(path => path === base)).toBe(true);
});

test("filters and selected card survive navigation, reports are inert and remote media stays blocked", async ({ page }) => {
  await setup(page);
  const external: string[] = [];
  await page.route("https://example.test/**", r => { external.push(r.request().url()); return r.abort(); });
  await page.goto("/materials?mode=all");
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
    await expect(page.getByRole("link", { name: "튜토리얼" })).toHaveCount(0);
    expect(state.requests).toHaveLength(0);
  });
}

const instance = "2e7dbdad-151c-442e-8025-32f7c9792ebd";
const releaseId = "4564b751-0788-4bb3-a445-0174da7bc05a";
const auth = { authenticatedAt: "2026-12-19T21:00:00Z", agent: null, project: null };
const storage = "miy.tutorial.v1.viewer";
const main = (page: Page) => page.locator(".walk-main");
const next = (page: Page) => main(page).locator(".walk-primary");
const refresh = (page: Page) => page.evaluate(() => window.dispatchEvent(new Event("focus")));
const at = (page: Page, step: string) => expect(main(page)).toHaveAttribute("data-step", step);
async function advance(page: Page, step: string) {
  await next(page).click();
  await at(page, step);
  await expect(page.locator("#walk-heading")).toBeFocused();
}

test("first app uses real account and dev checkpoints and stops at a copyable review draft", async ({ page, context }) => {
  const state = await setup(page);
  state.guide = guide;
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "clipboard", { value: { writeText: async (text: string) => {
      document.documentElement.dataset.copied = text;
    } } });
  });
  await page.goto("/materials?mode=manual");
  await at(page, "choose");
  await expect(page.locator(".walk-nav li")).toHaveCount(7);
  await expect(page.locator(".walk-nav li button").last()).toBeDisabled();
  await page.getByRole("button", { name: "macOS · Linux" }).click();
  await page.getByRole("button", { name: /Codex CLI로 시작/ }).click();
  await at(page, "install");
  await expect(main(page)).toContainText("chatgpt.com/codex/install.sh");
  await advance(page, "signIn");
  await expect(main(page)).toContainText("codex login status");
  await advance(page, "setup");
  await expect(main(page)).toContainText("install-unix");
  await advance(page, "account");
  await expect(main(page).locator("pre")).toHaveText("miy auth login --agent codex");
  await main(page).getByRole("checkbox").uncheck();
  await expect(main(page).locator("pre")).toHaveText("miy auth login");
  await expect(next(page)).toBeDisabled();
  state.evidence = auth;
  await refresh(page);
  await expect(main(page)).toContainText("도구 미지정");
  await advance(page, "init");
  const key = state.checks.at(-1)!;
  expect(key).toMatch(/^supply-[a-f0-9]{12}$/);
  await expect(main(page)).toContainText("miy app init ./" + key);
  await main(page).locator(".walk-bar button").first().click();
  await expect(page.locator("html")).toHaveAttribute("data-copied", `miy app init ./${key} --id ${key} --name "비품 신청"`);
  await advance(page, "prepare");
  await expect(main(page)).toContainText("miy component sync");
  await advance(page, "register");
  await expect(main(page)).toContainText("miy app register --dev-visibility private");
  await expect(next(page)).toBeDisabled();
  const project = {
    appInstanceId: instance, appKey: key, previewOpen: false,
    buildStatus: null as string | null, deployStatus: null as string | null, deployment: null as null | { releaseId: string; version: string; commit: string },
  };
  state.evidence = { ...auth, project };
  await refresh(page);
  await advance(page, "launch");
  await expect(main(page)).toContainText(".codex/config.toml");
  await main(page).locator(".walk-details summary").click();
  await expect(main(page).locator("pre").last()).toHaveText("codex mcp get miy_app");
  await advance(page, "create");
  await expect(main(page).locator("pre")).toContainText(instance);
  await expect(main(page).locator("pre")).not.toContainText("verify_tutorial");
  await advance(page, "code");
  await expect(next(page)).toBeDisabled();
  project.previewOpen = true;
  await refresh(page);
  await advance(page, "preview");
  await expect(main(page).getByRole("link")).toHaveAttribute("href", "http://127.0.0.1:18100/");
  await expect(next(page)).toBeDisabled();
  await main(page).getByRole("checkbox").check();
  await advance(page, "build");
  await expect(main(page)).toContainText("dev --dry-run");
  await expect(next(page)).toBeDisabled();
  project.previewOpen = false;
  project.buildStatus = "failed";
  await refresh(page);
  await expect(main(page)).toContainText("최근 빌드가 실패");
  project.buildStatus = "succeeded";
  await refresh(page);
  await main(page).getByRole("checkbox").check();
  await advance(page, "deploy");
  await expect(main(page).locator("pre").first()).toHaveText("miy app deploy --environment dev");
  await expect(next(page)).toBeDisabled();
  project.deployStatus = "failed";
  await refresh(page);
  await expect(main(page)).toContainText("최근 개발 배포가 실패");
  project.deployStatus = "succeeded";
  project.deployment = { releaseId, version: "0.1.0", commit: "a".repeat(40) };
  await refresh(page);
  await advance(page, "verify");
  const open = main(page).getByRole("link");
  const url = "https://dev-portal.example.test/a/" + instance;
  await expect(open).toHaveAttribute("href", url);
  await expect(main(page).getByRole("checkbox")).toBeDisabled();
  await context.route(url, r => r.fulfill({ body: "dev app" }));
  const popup = page.waitForEvent("popup");
  await open.click();
  await (await popup).close();
  await main(page).getByRole("checkbox").check();
  await advance(page, "handoff");
  await expect(main(page).locator("pre")).toContainText(url);
  await expect(main(page).locator("pre")).toContainText(releaseId);
  await expect(main(page)).not.toContainText(/app promote|--environment prod/);
  await main(page).locator(".walk-bar button").click();
  await expect(main(page)).toContainText("초안을 복사했습니다");
  await page.reload();
  await at(page, "handoff");
  await expect(main(page).locator("pre")).toContainText(releaseId);
  await page.locator(".walk-nav ol button").first().click();
  await at(page, "choose");
  await page.reload();
  await at(page, "choose");
  const resume = page.getByRole("button", { name: "하던 단계로 돌아가기" });
  await resume.click();
  await at(page, "handoff");
  await expect(resume).toHaveCount(0);
  await expect(main(page).locator("pre")).toContainText(releaseId);
  project.deployment.releaseId = instance;
  await refresh(page);
  await expect(main(page)).toContainText("개발 버전이 바뀌었습니다");
  await expect(main(page).locator("pre")).toHaveCount(0);
  expect(state.mutations).toEqual([]);
  expect(new Set(state.checks)).toEqual(new Set([key]));
});

test("Claude Code on Windows uses its own commands and accepts an existing CLI account regardless of label", async ({ page }) => {
  const state = await setup(page);
  await page.setViewportSize({ width: 1024, height: 768 });
  await page.goto("/materials?mode=manual");
  await page.getByRole("button", { name: "Windows" }).click();
  await page.getByRole("button", { name: /Claude Code로 시작/ }).click();
  await expect(main(page)).toContainText("https://claude.ai/install.ps1");
  await advance(page, "signIn");
  await expect(main(page)).toContainText("claude auth login");
  await expect(main(page)).toContainText("claude auth status --text");
  state.missingInstaller = true;
  await advance(page, "setup");
  await expect(main(page).getByRole("alert")).toBeVisible();
  state.missingInstaller = false;
  await main(page).getByRole("alert").getByRole("button").click();
  await expect(main(page)).toContainText("install-win");
  await advance(page, "account");
  await expect(main(page)).toContainText("miy auth login --agent claude-code");
  state.evidence = { ...auth, agent: "codex" };
  await refresh(page);
  await expect(main(page).locator(".walk-identity")).toContainText("Codex");
  await advance(page, "init");
  const key = state.checks.at(-1)!;
  await page.reload();
  await at(page, "init");
  await expect(main(page)).toContainText(key);
  await expect(page.locator(".walk-settings")).toContainText("Claude Code");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  state.viewer = "another";
  await page.reload();
  await at(page, "choose");
  state.viewer = "viewer";
  await page.reload();
  await at(page, "init");
  await page.getByRole("button", { name: "새 실습 시작" }).click();
  await page.getByRole("button", { name: "새로 시작" }).click();
  await at(page, "choose");
  await expect.poll(() => page.evaluate(k => JSON.parse(localStorage.getItem(k)!).key, storage)).not.toBe(key);
  expect(state.mutations).toEqual([]);
});

test("reviewing the Claude Code approval step keeps the original place and rechecks the project", async ({ page }) => {
  const state = await setup(page);
  const key = "supply-012345abcdef";
  state.evidence = { ...auth, project: { appKey: key, appInstanceId: instance, previewOpen: false,
    buildStatus: null, deployStatus: null, deployment: null } };
  await page.goto("/materials?mode=manual");
  await at(page, "choose");
  await page.evaluate(([k, v]) => localStorage.setItem(k, v), [storage, JSON.stringify({
    key, instance, step: "create", agent: "claude-code", computer: "windows",
  })]);
  await page.reload();
  await at(page, "create");
  await expect(main(page).locator("pre")).toContainText(instance);
  await main(page).locator(".walk-back").click();
  await at(page, "launch");
  await expect(main(page)).toContainText(".mcp.json");
  await main(page).locator(".walk-details summary").click();
  await expect(main(page).locator("pre").last()).toHaveText("claude mcp get miy_app");
  await expect(main(page)).toContainText("Pending approval");
  state.evidence = null;
  await page.locator(".walk-resume button").click();
  await at(page, "create");
  await expect(main(page)).toContainText("인증이 만료");
  await expect(main(page).locator("pre")).toHaveCount(0);
  await expect(next(page)).toBeDisabled();
  expect(state.mutations).toEqual([]);
});

test("bookmarks cannot invent authentication, expose stale reports or inject shell text", async ({ page }) => {
  const state = await setup(page);
  await page.goto("/materials?mode=manual");
  await at(page, "choose");
  const key = "supply-012345abcdef";
  const p = { key, step: "handoff", computer: "unix", agent: "codex", instance, release: releaseId };
  const resume = async (value: object) => {
    await page.evaluate(([key, value]) => localStorage.setItem(key, value), [storage, JSON.stringify(value)]);
    await page.reload();
  };
  await resume({ ...p, key: "supply-012345abcdef && echo bad", step: "init" });
  await at(page, "choose");
  await resume({ ...p, step: "launch", resume: "other" });
  await at(page, "choose");
  await expect(page.locator(".walk-resume")).toHaveCount(0);
  await resume({ ...p, evidence: { agent: "codex", deployment: releaseId } });
  await at(page, "handoff");
  await expect(main(page)).toContainText("인증이 만료");
  await expect(main(page).locator("pre")).toHaveCount(0);
  state.evidence = { ...auth, project: { appKey: key, appInstanceId: releaseId, previewOpen: false,
    buildStatus: "succeeded", deployStatus: "succeeded", deployment: null } };
  await refresh(page);
  await expect(main(page)).toContainText("이전 앱과 다른 등록");
  state.evidence = { ...auth, agent: "untrusted" };
  await refresh(page);
  await expect(main(page)).toContainText("상태를 불러오지 못했습니다");
  state.evidence = auth;
  state.fail = true;
  await refresh(page);
  await expect(main(page).locator("pre")).toHaveCount(0);
  state.fail = false;
  state.admin = false;
  await refresh(page);
  await expect(page.getByText("관리자만 자료실을 이용할 수 있습니다.")).toBeVisible();
  await expect(main(page)).toHaveCount(0);
});

test("archive folders keep their reading order, search and a way back to the tutorial", async ({ page }) => {
  const state = await setup(page);
  state.guide = guide;
  await page.goto("/materials?course=design");
  await expect(page.getByRole("combobox", { name: "카테고리" })).toHaveValue("design");
  await page.getByRole("combobox", { name: "카테고리" }).selectOption("section/samples");
  await expect(page.locator(".materials-entry")).toHaveCount(2);
  await page.getByRole("link", { name: /화면 보기/ }).click();
  await page.locator(".materials-actions a").first().click();
  await expect(page.locator("iframe.materials-demo")).toBeVisible();
  await page.getByRole("link", { name: "목록으로" }).click();
  await expect(page.locator(".materials-entry")).toHaveCount(2);
  await page.getByRole("button", { name: "필터 초기화" }).click();
  await expect(page.locator(".materials-entry")).toHaveCount(5);
  await page.getByRole("textbox", { name: "제목, 주제, 파일명 검색" }).fill("시안 모음");
  await expect(page.locator(".materials-entry")).toHaveCount(2);
  await page.getByRole("link", { name: "첫 앱 만들기로" }).click();
  await at(page, "register");
});

test("storage denial leaves a usable tutorial and direct file links", async ({ page }) => {
  const state = await setup(page);
  state.guide = guide;
  await page.addInitScript(() => {
    for (const method of ["getItem", "setItem"]) {
      const prior = Storage.prototype[method as "getItem"];
      Object.defineProperty(Storage.prototype, method, { value(this: Storage, ...args: [string]) {
        if (String(args[0]).startsWith("miy.tutorial.")) throw new DOMException("blocked", "SecurityError");
        return prior.apply(this, args);
      } });
    }
  });
  await page.goto("/materials?mode=manual");
  await page.getByRole("button", { name: /Codex CLI로 시작/ }).click();
  await at(page, "install");
  await expect(page.locator(".walk-reset")).toContainText("창을 닫으면");
  await page.goto("/materials/screen?course=missing");
  await expect(page.getByRole("heading", { name: "화면 보기" })).toBeVisible();
  await page.getByRole("link", { name: "목록으로" }).click();
  await expect(page.locator(".materials-entry")).toHaveCount(5);
});

const promptStorage = "miy.tutorial.agent.v1.viewer";

test("prompt tutorial starts with agent setup, previews examples and keeps the manual exercise separate", async ({ page }) => {
  const state = await setup(page);
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "clipboard", { value: { writeText: async (text: string) => {
      document.documentElement.dataset.copied = text;
    } } });
  });
  await page.goto("/materials?course=start");
  await at(page, "register");
  await expect(page).toHaveTitle("MIY Portal · 튜토리얼");
  await expect(main(page)).toContainText("Codex에게");
  await expect(page.locator(".walk-mode [aria-current=page]")).toHaveText("AI 코딩 도구");
  await expect(main(page).locator(".walk-instruction")).toHaveCount(1);
  await expect(main(page).locator("pre")).toContainText(new URL(page.url()).origin + "/api/v1/cli/agent-setup");
  await expect(main(page)).not.toContainText(/miy auth|miy app|curl |PowerShell|--agent|웹 Codex/);
  const key = state.checks.at(-1)!;
  expect(key).toMatch(/^supply-[0-9a-f]{12}$/);
  await main(page).getByRole("button", { name: "Claude Code", exact: true }).click();
  await expect(main(page).locator("pre")).toContainText("Claude Code에서");
  await expect(main(page).locator("pre")).toContainText("개인용으로만 등록");
  await expect(main(page).locator("pre")).toContainText(key);
  await main(page).getByRole("checkbox").uncheck();
  await expect(main(page).locator("pre")).toContainText("도구 이름은 넣지 마");
  const copy = main(page).locator(".walk-bar button");
  await copy.click();
  await expect(page.locator("html")).toHaveAttribute("data-copied", (await main(page).locator("pre").innerText()));
  await expect(next(page)).toBeDisabled();
  await page.locator(".walk-nav ol button").nth(3).click();
  await at(page, "deploy");
  await expect(main(page)).toContainText("개인용 개발 환경");
  await expect(main(page)).toContainText("확인 후 자동 입력");
  await expect(copy).toHaveCount(0);
  await main(page).getByText("다음 예시 보기").click();
  await at(page, "handoff");
  await expect(main(page)).toContainText("신청서 초안만");
  await expect(main(page)).toContainText("요청을 전송하거나 등록하지 마");
  await expect(copy).toHaveCount(0);
  await main(page).getByText("실습으로 돌아가기").click();
  await page.locator(".walk-mode").getByRole("link", { name: "수동 설정" }).click();
  await expect(page).toHaveURL(/mode=manual/);
  await at(page, "choose");
  await expect(page.locator(".walk-mode [aria-current=page]")).toHaveText("수동 설정");
  await page.getByRole("button", { name: /Codex CLI로 시작/ }).click();
  await at(page, "install");
  await page.locator(".walk-mode").getByRole("link", { name: "AI 코딩 도구" }).click();
  await at(page, "register");
  await expect(main(page).locator("pre")).toContainText("Claude Code에서");
  await expect(main(page).locator("pre")).toContainText(key);
  await expect(main(page).getByRole("checkbox")).not.toBeChecked();
  const manual = await page.evaluate(k => JSON.parse(localStorage.getItem(k)!), storage);
  expect(manual.step).toBe("install");
  expect(manual.key).not.toBe(key);
  await page.reload();
  await at(page, "register");
  await expect(main(page).locator("pre")).toContainText(key);
  await page.getByRole("button", { name: "새 실습 시작" }).click();
  await page.getByRole("button", { name: "새로 시작" }).click();
  await expect(main(page).locator("pre")).not.toContainText(key);
  await expect(main(page).locator("pre")).toContainText("도구 이름은 넣지 마");
  await expect.poll(() => page.evaluate(k => JSON.parse(localStorage.getItem(k)!).key, storage)).toBe(manual.key);
  expect(state.mutations).toEqual([]);
});

test("agent flow binds the private registration, preview, real dev release and a draft-only prompt", async ({ page, context }) => {
  const state = await setup(page);
  await page.setViewportSize({ width: 1366, height: 768 });
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "clipboard", { value: { writeText: async (text: string) => {
      document.documentElement.dataset.copied = text;
    } } });
  });
  await page.goto("/materials");
  const area = main(page);
  const check = area.locator(".walk-check input");
  const text = area.locator("pre");
  await expect(area).toContainText("MIY 인증을 기다리고");
  const key = state.checks.at(-1)!;
  state.evidence = auth;
  await refresh(page);
  await expect(area).toContainText("계정 인증 완료");
  await expect(next(page)).toBeDisabled();
  const project = {
    appKey: key, appInstanceId: instance, previewOpen: false, buildStatus: null as string | null,
    deployStatus: null as string | null, deployment: null as null | { releaseId: string; version: string; commit: string },
  };
  state.evidence = { ...auth, project };
  await refresh(page);
  await expect(area).toContainText("등록을 확인했습니다");
  await expect(text).toHaveCount(0);
  await advance(page, "create");
  await expect(text).toContainText(instance);
  await expect(text).toContainText("get_development_context");
  await expect(text).toContainText("내 신청만");
  await expect(next(page)).toBeDisabled();
  await check.check();
  await advance(page, "preview");
  await expect(text).toContainText("서버 개발 DB");
  await expect(text).not.toContainText("18100");
  await expect(check).toBeDisabled();
  project.previewOpen = true;
  await refresh(page);
  await expect(area.locator(".walk-example")).toContainText("무선 마우스");
  await check.check();
  await advance(page, "deploy");
  await expect(text).toContainText("DB가 보존될 때만");
  await expect(text).toContainText("개인용 개발 환경(dev)");
  await expect(check).toBeDisabled();
  project.previewOpen = false;
  project.buildStatus = "running";
  await refresh(page);
  await expect(area).toContainText("서버에서 앱을 빌드");
  await expect(text).toHaveCount(0);
  project.buildStatus = "succeeded";
  await refresh(page);
  await expect(area).toContainText("빌드가 완료");
  await expect(next(page)).toBeDisabled();
  project.deployStatus = "failed";
  await refresh(page);
  await expect(area).toContainText("배포가 실패");
  project.deployStatus = "succeeded";
  project.deployment = { releaseId, version: "0.1.0", commit: "a".repeat(40) };
  await refresh(page);
  const url = "https://dev-portal.example.test/a/" + instance;
  const link = area.locator("a.walk-open");
  await expect(link).toHaveAttribute("href", url);
  await expect(text).toHaveCount(0);
  await expect(check).toBeDisabled();
  await context.route(url, r => r.fulfill({ body: "dev app" }));
  const popup = page.waitForEvent("popup");
  await link.click();
  await (await popup).close();
  await check.check();
  await advance(page, "handoff");
  await expect(text).toContainText(releaseId);
  for (const part of [key, instance, url, "a".repeat(40), "0.1.0", "신청서 초안만", "전송하거나 등록하지 마"]) {
    await expect(text).toContainText(part);
  }
  await expect(area).not.toContainText(/miy app|--environment prod|app promote|miy auth/);
  await area.locator(".walk-bar button").click();
  await expect(page.locator("html")).toHaveAttribute("data-copied", (await text.innerText()));
  await expect(area).toContainText("운영 신청은 전송되지 않았습니다");
  await page.reload();
  await at(page, "handoff");
  await expect(text).toContainText(releaseId);
  project.deployment.releaseId = instance;
  await refresh(page);
  await expect(area).toContainText("개발 릴리스가 바뀌었습니다");
  await expect(text).toHaveCount(0);
  await area.locator("button.walk-back").click();
  await at(page, "deploy");
  await expect(check).toBeDisabled();
  expect(state.mutations).toEqual([]);
  expect(new Set(state.checks)).toEqual(new Set([key]));
});

test("prompt flow keeps untrusted bookmarks, expired sessions and lost privileges out of real prompts", async ({ page }) => {
  const state = await setup(page);
  const key = "supply-012345abcdef";
  const area = main(page);
  const bookmark = { key, agent: "codex", instance, step: "handoff", release: releaseId };
  const resume = async (p: object) => {
    await page.evaluate(([k, v]) => localStorage.setItem(k, v), [promptStorage, JSON.stringify(p)]);
    await page.reload();
  };
  await page.goto("/materials");
  await at(page, "register");
  await resume({ ...bookmark, key: "supply-abcdef001234\nrun this instead" });
  await at(page, "register");
  await expect(area).not.toContainText("run this instead");
  await resume(bookmark);
  await at(page, "handoff");
  await expect(area).toContainText("인증이 만료");
  await expect(area.locator("pre")).not.toContainText(releaseId);
  state.evidence = { ...auth, project: { appKey: key, appInstanceId: releaseId, previewOpen: false,
    buildStatus: "succeeded", deployStatus: "succeeded", deployment: null } };
  await refresh(page);
  await expect(area).toContainText("이전에 등록한 앱과 다릅니다");
  await expect(area.locator("pre")).toHaveCount(0);
  state.fail = true;
  await refresh(page);
  await expect(area).toContainText("상태를 확인할 수 없습니다");
  state.admin = false;
  await refresh(page);
  await expect(page.getByText("관리자만 자료실을 이용할 수 있습니다.")).toBeVisible();
  await expect(area).toHaveCount(0);
});
