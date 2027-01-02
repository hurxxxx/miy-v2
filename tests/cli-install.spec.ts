import { browserOptions, browserUser, mockSurface } from "./browser-surface";
import { test, expect, type Page } from "@playwright/test";
import releaseNotes from "../crates/miy/release-notes.json";
import { openNewTab } from "./new-tab";

const serverUrl = "https://configured-platform.example:8443";
const guide = {
  schemaVersion: 1,
  serverUrl,
  cliVersion: releaseNotes.releases[0].cliVersion,
  downloads: ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"].map((target) => ({
    target, file: `miy-${target}`, sha256: "b".repeat(64), url: `/cli/downloads/fixture/miy-${target}`, checksumUrl: `/cli/downloads/fixture/miy-${target}.sha256`,
  })),
  commands: {
    unix: `curl -fsSL '${serverUrl}/api/v1/cli/install.sh' | bash`,
    windows: `& ([scriptblock]::Create((Invoke-RestMethod -Uri '${serverUrl}/api/v1/cli/install.ps1')))`,
    login: "miy auth login",
  },
};

async function setup(page: Page, signedIn = false, unavailable = false) {
  await mockSurface(page);
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/me") {
      await route.fulfill({
        status: signedIn ? 200 : 401,
        json: signedIn ? browserUser(route, { id: "fixture", name: "설치 사용자", admin: false, csrf: "fixture" }) : {},
      });
    } else if (path === "/api/v1/cli/install") {
      await route.fulfill({ status: unavailable ? 503 : 200, json: unavailable ? {} : guide });
    } else {
      await route.fulfill({ json: [] });
    }
  });
  await page.route("**/auth/options", (route) => route.fulfill({
    json: { ...browserOptions(route), developmentLogin: false, developmentOrigin: "", accounts: [], oauthUrl: "/auth/login" },
  }));
}

async function mockClipboard(page: Page) {
  await page.addInitScript(() => {
    const state = window as typeof window & { copiedCommand?: string };
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: async (text: string) => { state.copiedCommand = text; } },
    });
  });
}

test("macOS commands have a named group and copy only the command", async ({ page }) => {
  await setup(page);
  await mockClipboard(page);
  const target = "aarch64-apple-darwin";
  const file = "miy-" + target;
  const url = "/cli/downloads/fixture/" + file;
  await page.route("**/api/v1/cli/install", (route) => route.fulfill({ json: {
    ...guide, downloads: [{ target, file, sha256: "b".repeat(64), url, checksumUrl: url + ".sha256" }],
  } }));
  await page.goto("/cli/install#cli-setup");
  const name = "Linux·macOS 설치 명령";
  await expect(page.getByRole("group", { name, exact: true }).locator("code")).toHaveText(guide.commands.unix);
  const copy = page.getByRole("button", { name: name + " 복사", exact: true });
  await page.emulateMedia({ forcedColors: "active" });
  await page.keyboard.press("Tab");
  await copy.focus();
  await expect(copy).toBeFocused();
  await expect(copy).toHaveCSS("outline-style", "solid");
  await expect(copy).toHaveCSS("outline-width", "2px");
  await page.keyboard.press("Enter");
  await expect.poll(() => page.evaluate(() =>
    (window as typeof window & { copiedCommand?: string }).copiedCommand,
  )).toBe(guide.commands.unix);

  // Users should be able to paste the complete command without knowing
  // how to pass installer arguments through a pipeline.
  await page.getByText("새 터미널에서 다른 버전이 실행되나요?", { exact: true }).click();
  const persistLabel = "Linux·macOS 설치 경로 저장 명령";
  const persist = guide.commands.unix + " -s -- --persist-path";
  await expect(page.getByRole("group", { name: persistLabel, exact: true }).locator("code")).toHaveText(persist);
  await page.getByRole("button", { name: persistLabel + " 복사", exact: true }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as typeof window & { copiedCommand?: string }).copiedCommand,
  )).toBe(persist);
  await expect(page.getByRole("group", { name, exact: true }).locator("code")).toHaveText(guide.commands.unix);
});

test("the public page connects an AI coding tool in four steps with the server's own address", async ({ page }, testInfo) => {
  await setup(page);
  await mockClipboard(page);
  await page.goto("/cli/install");
  await expect(page).toHaveTitle("MIY Portal · 앱 만들기");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("내 PC 연결하기");
  await expect(page.getByRole("heading", { level: 2 })).toHaveText(["AI 코딩 도구 고르기", "요청문 복사", "Codex에 붙여 넣기", "브라우저에서 승인"]);
  // Nobody is signed in, so the page says nothing about a connection.
  await expect(page.getByText(/연결됨|연결 대기 중/)).toHaveCount(0);
  await expect(page.getByLabel("Windows 설치 명령", { exact: true })).toHaveCount(0);
  const agentUrl = serverUrl + "/api/v1/cli/agent-setup";
  const details = page.locator(".connect-request");
  await expect(details.locator("pre")).toBeHidden();
  await details.locator("summary").click();
  await expect(details.locator("pre")).toBeVisible();
  await expect(details.getByRole("link")).toHaveAttribute("href", agentUrl);
  const choice = page.getByRole("group", { name: "AI 코딩 도구 고르기" });
  await expect(choice.getByRole("button")).toHaveText(["Codex", "Claude Code", "다른 도구"]);
  await choice.getByRole("button", { name: "다른 도구" }).click();
  await expect(choice.getByRole("button")).toHaveText(["Codex", "Claude Code", "Pi", "Hermes"]);
  for (const agent of ["Codex", "Claude Code", "Pi", "Hermes"]) {
    await choice.getByRole("button", { name: agent, exact: true }).click();
    await expect(choice.getByRole("button", { name: agent, exact: true })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByRole("heading", { name: agent + "에 붙여 넣기" })).toBeVisible();
    const label = agent + "에 보낼 요청문";
    const prompt = await page.getByLabel(label, { exact: true }).innerText();
    expect(prompt).toContain(agentUrl);
    expect(prompt).toContain("get_contract");
    expect(prompt).not.toContain(new URL(page.url()).origin);
    await page.getByRole("button", { name: label + " 복사" }).click();
    await expect.poll(() => page.evaluate(() => (window as typeof window & { copiedCommand?: string }).copiedCommand)).toBe(prompt);
  }
  await expect(page.getByRole("link", { name: "가입 신청" })).toHaveAttribute("href", serverUrl + "/signup");
  await page.screenshot({ path: testInfo.outputPath("cli-install-desktop.png"), fullPage: true });
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.screenshot({ path: testInfo.outputPath("cli-install-mobile.png"), fullPage: true });
  await page.getByRole("link", { name: "잘 안 될 때" }).click();
  await expect(page.getByRole("article")).toHaveAccessibleName("업데이트와 연결 관리");
});

test("installing by hand uses the server configuration and copies exact commands", async ({ page }) => {
  await setup(page);
  await mockClipboard(page);
  await page.goto("/cli/install");
  await page.getByRole("link", { name: "직접 설치하기" }).click();
  await expect(page).toHaveURL(/#cli-setup$/);
  await expect(page.getByRole("heading", { name: "설치 문서", exact: true })).toBeVisible();
  await expect(page.getByTestId("cli-install-server")).toHaveText(serverUrl);
  expect(new URL(page.url()).origin).not.toBe(serverUrl);
  const contents = page.getByRole("navigation", { name: "설치 문서 목차" });
  await expect(contents.getByRole("link").first()).toHaveText("내 PC 연결하기");
  await expect(contents.locator('a[aria-current="page"]')).toHaveText("CLI 설치와 로그인");
  await expect(page.getByLabel("Linux·macOS 설치 명령", { exact: true })).toHaveText(guide.commands.unix);
  await expect(page.getByLabel("Windows 설치 명령", { exact: true })).toHaveText(guide.commands.windows);
  await expect(page.getByLabel("CLI 로그인 명령", { exact: true })).toHaveText("miy auth login");
  await expect(page.getByText("CLI에는 기본 IP나 도메인이 없습니다.", { exact: false })).toBeVisible();
  await expect(page.getByRole("heading", { name: "1. 명령 한 줄로 설치", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Windows 설치 명령 복사", exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as typeof window & { copiedCommand?: string }).copiedCommand)).toBe(guide.commands.windows);
  await page.getByRole("button", { name: "CLI 로그인 명령 복사", exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as typeof window & { copiedCommand?: string }).copiedCommand)).toBe(guide.commands.login);
  await expect(page.getByRole("link", { name: "회원가입 신청" })).toHaveAttribute("href", serverUrl + "/signup");
  await contents.getByRole("link", { name: "내 PC 연결하기" }).click();
  await expect(page.locator(".connect-steps")).toBeVisible();
});

test("signed-in users can open installation guidance from the platform menu", async ({ page }) => {
  await setup(page, true);
  await page.goto("/environments/dev");
  await page.locator(".portal-account .portal-menu-button").click();
  await page.locator(".portal-account").getByRole("link", { name: "앱 만들기", exact: true }).click();
  await expect(page.getByRole("heading", { name: "내 PC 연결하기" })).toBeVisible();
  await expect(page.locator("header.shell-header")).toContainText("설치 사용자");
  await expect(page.getByRole("link", { name: "가입 신청" })).toHaveCount(0);
  await page.getByRole("link", { name: "직접 설치하기" }).click();
  await expect(page.getByTestId("cli-install-server")).toHaveText(serverUrl);
  await page.getByRole("navigation", { name: "설치 문서 목차" }).getByRole("link", { name: "CLI 명령 문서" }).click();
  await expect(page.getByRole("article")).toContainText("docs/CLI-REFERENCE.md");
});

/** The signed-in person's own record: GET /api/v1/me/making. */
async function making(page: Page, answer: () => { connected: boolean } | null) {
  await page.route("**/api/v1/me/making", route => {
    const value = answer();
    return value ? route.fulfill({ json: { ...value, apps: [] } }) : route.fulfill({ status: 503, json: {} });
  });
}

test("the page notices the connection by itself and keeps the steps a person is reading", async ({ page }) => {
  await page.clock.install();
  await setup(page, true);
  let connected = false;
  await making(page, () => ({ connected }));
  await page.goto("/cli/install");
  const state = page.locator(".connect-page header").getByRole("status");
  await expect(state).toHaveText("연결 대기 중");
  await expect(page.locator(".connect-steps > li")).toHaveCount(4);
  await expect(page.locator(".connect-steps > .is-done")).toHaveCount(0);
  connected = true;
  await page.clock.fastForward(6000);
  await expect(state).toHaveText("연결됨");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("내 PC 연결하기");
  await expect(page.locator(".connect-steps > .is-done")).toHaveCount(1);
  await expect(page.locator(".connect-steps > .is-done")).toContainText("브라우저에서 승인");
  // The next visit starts from making an app.
  await page.reload();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("새 앱 만들기");
  await expect(page.locator(".connect-steps > li")).toHaveCount(3);
  await expect(page.getByLabel("Codex에 보낼 요청문", { exact: true })).toContainText("새 앱을 만들고 싶어");
  // The folded text starts with what the person is asking for, not with the connection.
  await expect(page.locator(".connect-request summary")).toHaveText(/^새 앱을 만들고 싶어/);
});

test("an unknown connection is not reported as missing", async ({ page }) => {
  await setup(page, true);
  await making(page, () => null);
  await page.goto("/cli/install");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("내 PC 연결하기");
  await expect(page.locator(".connect-steps > li")).toHaveCount(4);
  await expect(page.getByText(/연결됨|연결 대기 중/)).toHaveCount(0);
});

test("changing an app asks the tool to open the existing folder", async ({ page }) => {
  await setup(page, true);
  await making(page, () => ({ connected: true }));
  await page.goto("/cli/install#change-app");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("앱 고치기");
  await expect(page.getByText("앱 폴더에서 여세요.")).toBeVisible();
  await expect(page.getByLabel("Codex에 보낼 요청문", { exact: true })).toContainText("이미 만든 앱을 고치고 싶어");
});

for (const signedIn of [false, true]) {
  test("the " + (signedIn ? "signed-in" : "public") + " install header leaves the chapter and contents visible on scroll", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 680 });
    await setup(page, signedIn);
    await page.goto("/cli/install#cli-reference");
    const header = page.locator(signedIn ? ".shell-header" : ".public-bar");
    const contents = page.getByRole("navigation", { name: "설치 문서 목차" });
    await expect(header).toBeVisible();
    await expect(page.locator(".open-app-switcher")).toHaveCount(0);
    await expect(page.getByRole("article")).toHaveAccessibleName("CLI 명령 문서");
    await page.evaluate(() => window.scrollTo(0, 650));
    await expect.poll(() => page.evaluate(() => window.scrollY)).toBeGreaterThan(300);
    await expect(header).toBeInViewport({ ratio: 1 });
    const bottom = await header.evaluate(el => el.getBoundingClientRect().bottom);
    expect(await contents.evaluate(el => el.getBoundingClientRect().top)).toBeGreaterThanOrEqual(bottom);
    await contents.getByRole("link", { name: "CLI 설치와 로그인" }).click();
    await expect(page.getByRole("article")).toHaveAccessibleName("CLI 설치와 로그인");
    await expect.poll(() => page.locator(".setup-article").evaluate(el => el.getBoundingClientRect().top)).toBeGreaterThanOrEqual(bottom);
    await expect(page.locator("#setup-chapter-title")).toBeInViewport({ ratio: 1 });
    await expect(page.locator(".setup-article a").first()).toHaveCSS("text-decoration-line", "underline");
    if (!signedIn) await expect(page.locator(".shell, .portal-account")).toHaveCount(0);
  });
}

test("unavailable server guidance never falls back to a browser-derived installation command", async ({ page }) => {
  await setup(page, false, true);
  await page.goto("/cli/install");
  await expect(page.getByRole("alert")).toContainText("CLI 설치 정보를 불러오지 못했습니다");
  await expect(page.locator(".connect-steps, .connect-request")).toHaveCount(0);
  await expect(page.getByTestId("cli-install-server")).toHaveCount(0);
  await expect(page.getByRole("button", { name: /복사/ })).toHaveCount(0);
});

test("published candidate exposes immutable archive and checksum links with its install command", async ({ page }) => {
  await setup(page);
  const commit = "a".repeat(40);
  const file = "miy-0.6.0-x86_64-pc-windows-msvc.zip";
  const url = `/cli/downloads/${commit}/${file}`;
  const command = `$Archive = Join-Path $env:TEMP '${file}'\nInvoke-WebRequest -UseBasicParsing -Uri '${serverUrl}${url}' -OutFile $Archive\n# verified candidate installation\npowershell.exe -File .\\install-cli.ps1 -Server '${serverUrl}' -AddToPath`;
  await page.route("**/api/v1/cli/install", (route) => route.fulfill({ json: {
    ...guide, sourceCommit: commit,
    commands: { ...guide.commands, windows: command },
    downloads: [{ target: "x86_64-pc-windows-msvc", file, sha256: "b".repeat(64), url, checksumUrl: `${url}.sha256` }],
  } }));
  await page.goto("/cli/install#cli-setup");
  await page.getByText("설치 파일 직접 다운로드", { exact: true }).click();
  await expect(page.getByRole("link", { name: file, exact: true })).toHaveAttribute("href", url);
  await expect(page.getByRole("link", { name: "SHA-256", exact: true })).toHaveAttribute("href", `${url}.sha256`);
  await expect(page.getByLabel("Windows 설치 명령", { exact: true })).toHaveText(command);
  await expect(page.getByText(commit, { exact: true })).toBeVisible();
  await expect(page.getByText("설치 파일을 준비 중입니다.", { exact: false })).toHaveCount(0);
});

test("one-line commands stay primary when a Windows GUI installer is also published", async ({ page }, testInfo) => {
  await setup(page);
  await mockClipboard(page);
  const installerCommit = "d".repeat(40);
  const file = "MiySetup-0.6.0-windows-x64.exe";
  const url = `/cli/installers/${installerCommit}/${file}`;
  await page.route("**/api/v1/cli/install", (route) => route.fulfill({ json: {
    ...guide,
    windowsInstaller: { file, url, checksumUrl: `${url}.sha256`, sha256: "e".repeat(64) },
  } }));
  await page.goto("/cli/install#cli-setup");
  await expect(page.getByLabel("Windows 설치 명령", { exact: true })).toBeVisible();
  await page.getByText("설치 파일 직접 다운로드", { exact: true }).click();
  const download = page.getByRole("link", { name: "Windows 설치 파일 다운로드", exact: true });
  await expect(download).toHaveAttribute("href", url);
  await expect(download).toHaveAttribute("download", file);
  await expect(page.getByRole("link", { name: "설치 파일 SHA-256", exact: true })).toHaveAttribute("href", `${url}.sha256`);
  await expect(page.getByText("처음 설치하는 PC에서는 서버 주소 입력란이 비어 있습니다.", { exact: false })).toBeVisible();
  // The Windows installer window tells people to look for this name, so it has to be readable on the page.
  await expect(page.getByText("설치에 입력할 서버 주소", { exact: true })).toBeVisible();
  await expect(page.getByLabel("설치에 입력할 서버 주소", { exact: true })).toHaveText(serverUrl);
  await page.getByRole("button", { name: "설치에 입력할 서버 주소 복사", exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as typeof window & { copiedCommand?: string }).copiedCommand)).toBe(serverUrl);
  await expect(page.getByLabel("Windows 설치 명령", { exact: true })).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath("windows-installer-desktop.png"), fullPage: true });
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.screenshot({ path: testInfo.outputPath("windows-installer-mobile.png"), fullPage: true });
  await page.getByText("설치 파일 직접 다운로드", { exact: true }).click();
  await expect(page.getByLabel("Windows 설치 명령", { exact: true })).toHaveText(guide.commands.windows);
});

test("Windows setup guidance supports company HTTP IP servers without substituting a domain", async ({ page }) => {
  await setup(page);
  const companyUrl = "http://192.168.20.10:8080";
  await page.route("**/api/v1/cli/install", (route) => route.fulfill({ json: {
    ...guide, serverUrl: companyUrl,
    windowsInstaller: { file: "MiySetup-0.6.0-windows-x64.exe", url: "/cli/installers/fixture/setup.exe", checksumUrl: "/cli/installers/fixture/setup.exe.sha256", sha256: "e".repeat(64) },
  } }));
  await page.goto("/cli/install#cli-setup");
  await expect(page.getByTestId("cli-install-server")).toHaveText(companyUrl);
  await page.getByText("설치 파일 직접 다운로드", { exact: true }).click();
  await expect(page.getByLabel("설치에 입력할 서버 주소", { exact: true })).toHaveText(companyUrl);
  await expect(page.getByText("이 서버는 사내망 HTTP 구성으로 통신이 암호화되지 않습니다.")).toBeVisible();
});


test("missing packages do not advertise commands that cannot install", async ({ page }) => {
  await setup(page);
  await page.route("**/api/v1/cli/install", (route) => route.fulfill({ json: { ...guide, downloads: [] } }));
  await page.goto("/cli/install#cli-setup");
  await expect(page.getByText("이 서버에 Linux·macOS CLI 패키지가 아직 게시되지 않았습니다.", { exact: false })).toBeVisible();
  await expect(page.getByText("이 서버에 Windows CLI 패키지가 아직 게시되지 않았습니다.", { exact: false })).toBeVisible();
  await expect(page.getByLabel("Linux·macOS 설치 명령", { exact: true })).toHaveCount(0);
  await expect(page.getByLabel("Windows 설치 명령", { exact: true })).toHaveCount(0);
});

test("guide chapters support shared URLs, browser history and mobile navigation", async ({ page }) => {
  await setup(page);
  await mockClipboard(page);
  await page.setViewportSize({ width: 360, height: 800 });
  await page.goto("/cli/install#cli-usage");
  const contents = page.getByRole("navigation", { name: "설치 문서 목차" });
  const chapter = page.getByRole("article");
  await expect(chapter).toContainText("miy app init ./my-app");
  for (const [name, expected] of [
    ["CLI 명령 문서", "docs/CLI-REFERENCE.md"],
    ["MCP 설치와 연결", serverUrl + "/mcp"],
    ["업데이트와 연결 관리", "miy auth sessions list"],
  ]) {
    await contents.getByRole("link", { name, exact: true }).click();
    await expect(chapter).toHaveAccessibleName(name);
    await expect(contents.locator('a[aria-current="page"]')).toHaveText(name);
    await expect(chapter).toContainText(expected);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  }
  await expect(chapter.getByRole("link", { name: "콘솔에서 내 CLI 연결 열기" })).toHaveAttribute("href", serverUrl + "/cli/sessions");
  await page.goBack();
  await expect(chapter).toContainText("claude mcp get miy_app");
  await expect(chapter).toContainText("gemini mcp list");
  await expect(chapter).not.toContainText("miy business setup");
  for (const [client, command] of [
    ["Claude Code에 업무 데이터 연결", "claude mcp add miy_business -- miy business mcp"],
    ["Codex에 업무 데이터 연결", [
      "[mcp_servers.miy_business]", 'command = "miy"', 'args = ["business", "mcp"]',
      'env_vars = ["MIY_CONFIG_DIR", "MIY_CREDENTIAL_BACKEND", "MIY_CONTEXT", "XDG_CONFIG_HOME"]',
    ].join("\n")],
    ["원격 MCP로 업무 데이터 연결", serverUrl + "/mcp/business"],
  ]) {
    await chapter.getByRole("button", { name: client + " 복사", exact: true }).click();
    await expect.poll(() => page.evaluate(() => (window as typeof window & { copiedCommand?: string }).copiedCommand)).toBe(command);
  }
  await expect(chapter).toContainText("관리자가 자료를 제공하는 앱에서 개인 업무 에이전트의 조회를 허용해야 합니다");
  await expect(chapter).toContainText('pi mcp add miy_app --local');
  await expect(chapter).toContainText('hermes mcp add miy_app --command "$PWD/.miy-tools/miy"');
  await expect(chapter).toContainText('get_development_context');
  await expect(chapter).toContainText('projectFingerprint');
  await expect(chapter).toContainText('취소해도 종료 코드가 0일 수 있습니다');
  await chapter.getByRole('button', { name: 'Windows PowerShell' }).click();
  await expect(chapter).toContainText('MIY_APP_DIRECTORY=$($projectMcp.env.MIY_APP_DIRECTORY)');
  await expect(chapter).toContainText('hermes mcp add miy_app --command $projectMcp.command');
  await expect(chapter).not.toContainText('$PWD/.miy-tools/miy');
  await page.setViewportSize({ width: 360, height: 780 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.reload();
  await expect(chapter).toContainText("codex mcp get miy_app");
  await page.goForward();
  await expect(chapter).toHaveAccessibleName("업데이트와 연결 관리");
});

test("English setup guide uses the same project and remote MCP workflow", async ({ page }) => {
  await setup(page);
  await page.addInitScript(() => localStorage.setItem("miy:display-settings", JSON.stringify({ locale: "en-US" })));
  await page.goto("/cli/install");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Connect my computer");
  await expect(page.getByLabel("Request for Codex", { exact: true })).toContainText("get_contract");
  await page.getByRole("link", { name: "Install it yourself" }).click();
  const contents = page.getByRole("navigation", { name: "Installation reference contents" });
  await expect(contents.getByRole("link")).toHaveCount(7);
  await contents.getByRole("link", { name: "MCP setup" }).click();
  await expect(page.getByRole("article")).toContainText("get_cli_help");
  await expect(page.getByRole("article")).toContainText("Connect the project in Pi");
  await expect(page.getByRole("article")).toContainText("Connect a Hermes profile");
  await expect(page.getByRole("article")).toContainText("Cancelling can exit with code 0");
  await expect(page.getByRole("article")).toContainText("Connect to business data over remote MCP");
  await expect(page.getByRole("article")).toContainText(serverUrl + "/mcp");
});

async function publishVersion(page: Page, cliVersion: string) {
  await page.route("**/api/v1/cli/install", (route) => route.fulfill({ json: { ...guide, cliVersion } }));
}

for (const version of ["0.25.0", "0.28.1", "0.35.1"]) {
  test(`MCP guide follows the published ${version} CLI and the configured remote server`, async ({ page }) => {
    await setup(page);
    await publishVersion(page, version);
    await page.goto("/cli/install#mcp-setup");
    const chapter = page.getByRole("article");
    await expect(chapter).toContainText(serverUrl + "/mcp/business");
    await expect(chapter).toContainText("get_contract");
    await expect(chapter).not.toContainText("miy business setup");
    for (const instruction of ["miy business mcp", "[mcp_servers.miy_business]", "gemini mcp list"]) {
      if (version === "0.35.1") await expect(chapter).toContainText(instruction);
      else await expect(chapter).not.toContainText(instruction);
    }
    if (version === "0.25.0") await expect(chapter).not.toContainText("miy app dev-context");
    else await expect(chapter).toContainText("miy app dev-context");
  });
}

test("maintenance offers the current workflow without historical release instructions", async ({ page }) => {
  await setup(page);
  await mockClipboard(page);
  const [current] = releaseNotes.releases;
  await publishVersion(page, current.cliVersion);
  await page.context().route(serverUrl + "/cli/sessions", (route) => route.fulfill({ contentType: "text/html", body: "Sessions" }));
  await page.goto("/cli/install#maintenance");
  const chapter = page.getByRole("article", { name: "업데이트와 연결 관리" });
  await expect(chapter.getByRole("heading", { level: 3 })).toHaveText([
    "전역 CLI 업데이트", "기존 앱의 CLI와 MCP 갱신", "CLI 연결 조회와 회수", "문제 해결",
  ]);
  await expect(chapter).toContainText(current.cliVersion);
  await expect(chapter).toContainText("data.guidance.nextCommand");
  await expect(chapter).toContainText("null");
  await expect(chapter).not.toContainText(current.ko.action);
  await expect(chapter.locator("time, dl, a[href$='/release-notes']")).toHaveCount(0);
  await expect(chapter.getByRole("link", { name: "CLI 설치와 로그인" })).toHaveAttribute("href", "/cli/install#cli-setup");
  const commands = [
    "miy context show\nmiy --version", "miy --output json app check --harness-only",
    "miy app upgrade", "miy app setup", "miy auth sessions list",
  ];
  await expect(chapter.locator("pre:visible")).toHaveText(commands);
  for (const [index, command] of commands.entries()) {
    await chapter.getByRole("button").nth(index).click();
    await expect.poll(() => page.evaluate(() => (window as typeof window & { copiedCommand?: string }).copiedCommand)).toBe(command);
  }
  for (const [problem, expected] of [
    ["프로젝트 검사에 실패할 때", "protected_bundle_modified"],
    ["설치는 됐는데 인증에 실패할 때", "miy doctor --for operate"],
    ["CLI는 되는데 에이전트에 도구가 없을 때", "miy doctor --for develop"],
  ]) {
    const summary = chapter.getByText(problem, { exact: true });
    await expect(chapter.getByText(expected, { exact: false }).first()).toBeHidden();
    await summary.press("Enter");
    await expect(chapter.getByText(expected, { exact: false }).first()).toBeVisible();
  }
  const sessions = chapter.getByRole("link", { name: "콘솔에서 내 CLI 연결 열기" });
  await expect(sessions).toHaveAttribute("href", serverUrl + "/cli/sessions");
  await (await openNewTab(page, sessions)).close();
});

test("the release chapter keeps the published version visible and older instructions collapsed", async ({ page }) => {
  await setup(page, true);
  const [current, previous] = releaseNotes.releases;
  await publishVersion(page, current.cliVersion);
  const jsonUrl = serverUrl + "/api/v1/cli/release-notes";
  await page.context().route(jsonUrl, (route) => route.fulfill({ json: releaseNotes }));
  await page.goto("/cli/install#maintenance");
  await page.getByRole("article").getByRole("link", { name: "릴리스 노트" }).click();
  await expect(page).toHaveURL(/\/cli\/install#release-notes$/);
  const chapter = page.getByRole("article", { name: "릴리스 노트" });
  const contents = page.getByRole("navigation", { name: "설치 문서 목차" });
  await expect(contents.locator('a[aria-current="page"]')).toHaveText("릴리스 노트");
  await expect(chapter.getByText(current.ko.change, { exact: true })).toBeVisible();
  await expect(chapter.getByText(current.ko.action, { exact: true })).toBeVisible();
  await expect(chapter.getByText("SDK " + current.bundleVersion, { exact: true }).first()).toBeVisible();
  await expect(chapter.locator("time").first()).toHaveAttribute("datetime", current.date);
  await expect(chapter.locator("pre, details[open]")).toHaveCount(0);
  await expect(chapter.locator("details")).toHaveCount(releaseNotes.releases.length - 1);
  const earlier = chapter.locator("details").first();
  await expect(earlier.locator("summary")).toContainText(previous.cliVersion);
  await expect(earlier.locator("dl")).toBeHidden();
  await earlier.locator("summary").press("Space");
  await expect(earlier.locator("dl")).toBeVisible();
  await expect(earlier.locator("dl")).toContainText(previous.ko.action);
  const json = chapter.getByRole("link", { name: /JSON/ });
  await expect(json).toHaveAttribute("href", jsonUrl);
  await (await openNewTab(page, json)).close();
  await chapter.getByRole("link", { name: "업데이트와 연결 관리" }).click();
  await expect(contents.locator('a[aria-current="page"]')).toHaveText("업데이트와 연결 관리");
  await page.goBack();
  await expect(chapter).toBeVisible();
  await page.goForward();
  await expect(page.getByRole("article")).toHaveAccessibleName("업데이트와 연결 관리");
});

test("an older published CLI selects its own English notes and hides newer versions", async ({ page }) => {
  await setup(page);
  const [newer, current] = releaseNotes.releases;
  await publishVersion(page, current.cliVersion);
  await page.addInitScript(() => localStorage.setItem("miy:display-settings", JSON.stringify({ locale: "en-US" })));
  await page.goto("/cli/install#release-notes");
  const chapter = page.getByRole("article", { name: "Release notes" });
  await expect(chapter).toContainText("Published on this server");
  await expect(chapter.getByText(current.en.change, { exact: true })).toBeVisible();
  await expect(chapter).toContainText(current.en.action);
  await expect(chapter).not.toContainText(newer.cliVersion);
  await expect(chapter).not.toContainText(current.ko.change);
  await expect(chapter.locator("details")).toHaveCount(releaseNotes.releases.length - 2);
});

test("missing release notes never substitute another version's instructions", async ({ page }) => {
  await setup(page);
  await publishVersion(page, "0.0.0-unknown");
  await page.goto("/cli/install#release-notes");
  const chapter = page.getByRole("article", { name: "릴리스 노트" });
  await expect(chapter).toContainText("CLI 0.0.0-unknown의 릴리스 노트가 이 문서에 없습니다.");
  await expect(chapter.locator("time, details, dl")).toHaveCount(0);
  await expect(chapter.getByRole("link", { name: /JSON/ })).toHaveAttribute("href", serverUrl + "/api/v1/cli/release-notes");
});
