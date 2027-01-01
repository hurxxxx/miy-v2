import { browserOptions, browserUser, mockSurface } from "./browser-surface";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { test, expect, type Page } from "@playwright/test";

const id = "93e7411d-b4d6-4a43-a9a6-a9e3998dc408";
const approvalPath = `/cli/device/${id}`;
const statusPath = `/api/v1/cli/devices/${id}`;

test("a status network failure after a rejected code does not expire a live request", async ({
  page,
}) => {
  await setup(page);
  let reads = 0;
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill(
      ++reads === 1
        ? { json: { status: "pending", expiresIn: 180, clientName: "miy CLI (Claude Code)" } }
        : { status: 503, json: { error: { code: "identity_unavailable" } } },
    ),
  );
  await page.route(`**${statusPath}/decision`, (route) =>
    route.fulfill({
      status: 409,
      json: { error: { code: "login_request_expired_or_decided" } },
    }),
  );
  await page.goto(approvalPath);
  await expect(page.getByText("miy CLI (Claude Code)", { exact: true })).toBeVisible();
  await page.getByLabel("인증 코드").fill("WRONG-CODE");
  await page.getByRole("button", { name: "이 계정으로 CLI 연결 승인" }).click();
  await expect(page.getByRole("alert")).toContainText(
    "상태를 다시 확인하지 못했습니다",
  );
  await expect(page.getByLabel("인증 코드")).toHaveValue("WRONG-CODE");
  await expect(page.getByRole("timer")).toBeVisible();
});

async function setup(page: Page, signedIn = true, admin = false, development?: boolean) {
  await mockSurface(page, "console");
  await page.route("**/api/**", (route) => {
    const path = new URL(route.request().url()).pathname;
    return route.fulfill({
      status: path === "/api/v1/me" && !signedIn ? 401 : 200,
      json:
        path === "/api/v1/me"
          ? browserUser(route, {
              id: "fixture",
              name: "검증 사용자",
              admin,
              development,
              csrf: "fixture-csrf",
            })
          : path === "/api/v1/apps" ? { apps: [], nextCursor: null } : [],
    });
  });
  await page.route("**/auth/options", (route) =>
    route.fulfill({
      json: {
        ...browserOptions(route),
        developmentLogin: development !== undefined,
        developmentOrigin: new URL(route.request().url()).origin,
        accounts: [],
        oauthUrl: "/auth/login",
      },
    }),
  );
}

test("approval shows the server lifetime and submits the exact code with browser CSRF", async ({
  page,
}, info) => {
  await setup(page);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill({ json: { status: "pending", expiresIn: 120 } }),
  );
  let submission: { code: string; csrf?: string } | undefined;
  await page.route(`**${statusPath}/decision`, async (route) => {
    submission = {
      code: route.request().postDataJSON().userCode,
      csrf: route.request().headers()["x-miy-csrf"],
    };
    await route.fulfill({ json: { status: "approved" } });
  });
  await page.goto(approvalPath);
  await expect(page.getByRole("timer")).toHaveText(/1분 5\d초|2분 0초/);
  await page.getByLabel("인증 코드").fill("ABCDE-FGHJK");
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  await page.screenshot({
    path: info.outputPath("mobile-approval.png"),
    fullPage: true,
  });
  await page.getByRole("button", { name: "이 계정으로 CLI 연결 승인" }).click();
  await expect(page.getByRole("status")).toContainText("승인했습니다");
  expect(submission).toEqual({ code: "ABCDE-FGHJK", csrf: "fixture-csrf" });
});

test("administrators can request a fresh sign-in without submitting a device decision", async ({ page }) => {
  await setup(page, true, true);
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill({ json: { status: "pending", expiresIn: 180 } }),
  );
  let decisions = 0;
  await page.route(`**${statusPath}/decision`, (route) => {
    decisions++;
    return route.abort();
  });
  await page.route("**/auth/login?prompt=login", (route) => route.fulfill({ body: "Sign-in" }));
  await page.goto(approvalPath);
  await expect(page.getByText(/개인별 운영 배포 권한.*10분/)).toBeVisible();
  const input = page.getByLabel("인증 코드");
  await input.fill("NOT-A-CODE");
  const again = page.getByRole("button", { name: "다시 로그인", exact: true });
  await again.click();
  await page.getByRole("dialog").getByRole("button", { name: "취소" }).click();
  await expect(input).toHaveValue("NOT-A-CODE");
  await again.click();
  await page.getByRole("dialog").getByRole("button", { name: "다시 로그인" }).click();
  await expect(page).toHaveURL(/\/auth\/login\?prompt=login$/);
  expect(decisions).toBe(0);
});

test("console sign-in returns to a pending request and requires a new code entry", async ({ page }) => {
  // The console also offers development login. This admin is using OIDC.
  await setup(page, true, true, false);
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill({ json: { status: "pending", expiresIn: 120 } }),
  );
  await page.route("**/auth/login?prompt=login", (route) =>
    route.fulfill({ status: 302, headers: { location: "/" } }),
  );
  let decisions = 0;
  await page.route(`**${statusPath}/decision`, (route) => {
    decisions++;
    return route.fulfill({ json: { status: "approved" } });
  });
  await page.goto(approvalPath);
  const code = page.getByLabel("인증 코드");
  await code.fill("OLD-INPUT");
  await page.getByRole("button", { name: "다시 로그인", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "다시 로그인" }).click();
  await expect(code).toHaveValue("");
  await expect(page).toHaveURL(new RegExp(approvalPath + "$"));
  expect(decisions).toBe(0);
  await code.fill("ABCDE-FGHJK");
  await page.getByRole("button", { name: "이 계정으로 CLI 연결 승인" }).click();
  await expect(page.getByRole("status")).toContainText("승인했습니다");
  expect(decisions).toBe(1);
});

test("console sign-in as another employee clears the administrator identity and pending input", async ({ page }) => {
  await setup(page, true, true);
  let switched = false;
  await page.route("**/api/v1/me", (route) => {
    if (!switched) return route.fallback();
    return route.fulfill({
      json: browserUser(route, {
        id: "new-employee",
        name: "새 담당자",
        admin: false,
        development: false,
        csrf: "new-fixture-csrf",
      }),
    });
  });
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill({ json: { status: "pending", expiresIn: 120 } }),
  );
  await page.route("**/auth/login?prompt=login", (route) => {
    switched = true;
    return route.fulfill({ status: 302, headers: { location: "/" } });
  });
  const decisions: (string | undefined)[] = [];
  await page.route(`**${statusPath}/decision`, (route) => {
    decisions.push(route.request().headers()["x-miy-csrf"]);
    return route.fulfill({ json: { status: "approved" } });
  });
  await page.goto(approvalPath);
  const panel = page.locator(".cli-approval");
  const code = page.getByLabel("인증 코드");
  await expect(panel).toContainText("검증 사용자");
  await code.fill("OLD-INPUT");
  await page.getByRole("button", { name: "다시 로그인", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "다시 로그인" }).click();
  await expect(panel).toContainText("새 담당자");
  await expect(panel).not.toContainText("검증 사용자");
  await expect(panel).not.toContainText("개인별 운영 배포 권한");
  await expect(panel.getByRole("button", { name: "다시 로그인" })).toHaveCount(0);
  await expect(code).toHaveValue("");
  expect(decisions).toEqual([]);
  await code.fill("ABCDE-FGHJK");
  await page.getByRole("button", { name: "이 계정으로 CLI 연결 승인" }).click();
  await expect(page.getByRole("status")).toContainText("승인했습니다");
  expect(decisions).toEqual(["new-fixture-csrf"]);
});

test("a device expiring during console sign-in cannot be approved on return", async ({ page }) => {
  await setup(page, true, true);
  let expired = false;
  let writes = 0;
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill(expired ? { status: 404, json: { error: { code: "not_found" } } }
      : { json: { status: "pending", expiresIn: 120 } }),
  );
  await page.route(`**${statusPath}/decision`, (route) => {
    writes++;
    return route.abort();
  });
  await page.route("**/auth/login?prompt=login", (route) => {
    expired = true;
    return route.fulfill({ status: 302, headers: { location: "/" } });
  });
  await page.goto(approvalPath);
  await page.getByRole("button", { name: "다시 로그인", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "다시 로그인" }).click();
  await expect(page.getByRole("status")).toContainText("만료됐거나");
  await expect(page).toHaveURL(new RegExp(approvalPath + "$"));
  await expect(page.getByLabel("인증 코드")).toHaveCount(0);
  expect(writes).toBe(0);
});

test("development login explains that changing deployment rights requires organizational login", async ({ page }) => {
  await setup(page, true, true, true);
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill({ json: { status: "pending", expiresIn: 120 } }),
  );
  await page.goto(approvalPath);
  await expect(page.getByText(/개발용 로그인으로는.*운영 배포 권한/)).toBeVisible();
  await expect(page.getByRole("button", { name: "다시 로그인" })).toHaveCount(0);
  await expect(page.getByLabel("인증 코드")).toBeVisible();
});

test("employees can approve a CLI without administrator access guidance", async ({ page }) => {
  await setup(page);
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill({ json: { status: "pending", expiresIn: 180 } }),
  );
  await page.goto(approvalPath);
  await expect(page.getByLabel("인증 코드")).toBeVisible();
  await expect(page.getByRole("button", { name: "다시 로그인" })).toHaveCount(0);
  await expect(page.getByText(/개인별 운영 배포 권한/)).toHaveCount(0);
});

test("expired or missing requests show a fresh-login command and cannot approve", async ({
  page,
}, info) => {
  await setup(page);
  let writes = 0;
  page.on("request", (request) => {
    if (request.method() === "POST") writes++;
  });
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill({ status: 404, json: { error: { code: "not_found" } } }),
  );
  await page.goto(approvalPath);
  await expect(page.getByRole("status")).toContainText("만료됐거나");
  await expect(page.locator("pre")).toHaveText("miy auth login");
  await expect(page.getByLabel("인증 코드")).toHaveCount(0);
  expect(writes).toBe(0);
  await page.screenshot({
    path: info.outputPath("expired-request.png"),
    fullPage: true,
  });
});

test("pending countdown disables an expired request without sending another approval", async ({
  page,
}) => {
  await setup(page);
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill({ json: { status: "pending", expiresIn: 2 } }),
  );
  await page.goto(approvalPath);
  await expect(page.getByRole("timer")).toBeVisible();
  await expect(page.getByRole("status")).toContainText("만료됐거나", {
    timeout: 6000,
  });
  await expect(
    page.getByRole("button", { name: "이 계정으로 CLI 연결 승인" }),
  ).toHaveCount(0);
});

test("a malformed approval code prompts correction without blaming sign-in", async ({ page }) => {
  await setup(page);
  await page.route(`**${statusPath}`, route =>
    route.fulfill({ json: { status: "pending", expiresIn: 180 } }));
  await page.route(`**${statusPath}/decision`, route =>
    route.fulfill({ status: 400, json: { error: { code: "invalid_user_code" } } }));
  await page.goto(approvalPath);
  await page.getByLabel("인증 코드").fill("123");
  await page.getByRole("button", { name: "이 계정으로 CLI 연결 승인" }).click();
  await expect(page.getByRole("alert")).toContainText("승인 코드 형식");
  await expect(page.getByLabel("인증 코드")).toBeEditable();
});

test("wrong code preserves a pending request so the user can correct it", async ({
  page,
}) => {
  await setup(page);
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill({ json: { status: "pending", expiresIn: 180 } }),
  );
  await page.route(`**${statusPath}/decision`, (route) =>
    route.fulfill({
      status: 409,
      json: { error: { code: "login_request_expired_or_decided" } },
    }),
  );
  await page.goto(approvalPath);
  await page.getByLabel("인증 코드").fill("WRONG-CODE");
  await page.getByRole("button", { name: "이 계정으로 CLI 연결 승인" }).click();
  await expect(page.getByRole("alert")).toContainText("최신 코드를 확인");
  await expect(page.getByLabel("인증 코드")).toHaveValue("WRONG-CODE");
  await expect(
    page.getByRole("button", { name: "이 계정으로 CLI 연결 승인" }),
  ).toBeEnabled();
});

test("a failed metadata read can be retried without starting a new device request", async ({
  page,
}) => {
  await setup(page);
  let reads = 0;
  await page.route(`**${statusPath}`, (route) =>
    route.fulfill(
      ++reads === 1
        ? { status: 503, json: { error: { code: "identity_unavailable" } } }
        : { json: { status: "pending", expiresIn: 120 } },
    ),
  );
  await page.goto(approvalPath);
  await page.getByRole("button", { name: "요청 다시 확인" }).click();
  await expect(page.getByRole("timer")).toBeVisible();
  expect(reads).toBe(2);
});

const browserPath = `/cli/authorize/${id}`;
const browserStatus = `/api/v1/cli/authorizations/${id}`;
const approve = (page: Page) => page.getByRole("button", { name: "이 계정으로 CLI 연결 승인" });

// Stands in for the waiting CLI: it takes the result on a loopback address and
// sends the browser back to the approval page, as cli_loopback.rs does.
async function waitingCli(page: Page) {
  const received: string[] = [];
  const server: Server = createServer((request, response) => {
    received.push(request.url!);
    response.writeHead(303, { location: new URL(browserPath, page.url()).href }).end();
  });
  await new Promise<void>(resolve => server.listen(0, "127.0.0.1", resolve));
  return {
    received,
    address: `http://127.0.0.1:${(server.address() as AddressInfo).port}/callback`,
    close: () => server.close(),
  };
}

for (const [decision, button, query, final, message] of [
  ["approve", "이 계정으로 CLI 연결 승인", "code=fixture-code&state=s", "consumed", "CLI를 연결했습니다"],
  ["deny", "거절", "error=access_denied&state=s", "denied", "거절한 요청입니다"],
] as const) {
  test(`a browser login needs one explicit ${decision} without a code and returns to the waiting CLI`, async ({ page }, info) => {
    await setup(page);
    await page.setViewportSize({ width: 390, height: 844 });
    const cli = await waitingCli(page);
    let status = "pending";
    const posts: { body: unknown; csrf?: string }[] = [];
    await page.route(`**${browserStatus}`, route => route.fulfill({
      json: { status, expiresIn: status === "pending" ? 300 : 0, clientName: "miy CLI (Codex)" },
    }));
    await page.route(`**${browserStatus}/decision`, route => {
      posts.push({ body: route.request().postDataJSON(), csrf: route.request().headers()["x-miy-csrf"] });
      status = final;
      return route.fulfill({ json: { id, status, redirectUrl: `${cli.address}?${query}` } });
    });
    await page.goto(browserPath);
    const panel = page.locator(".cli-approval");
    await expect(panel).toContainText("https://portal.example.test");
    await expect(panel).toContainText("검증 사용자");
    await expect(panel).toContainText("miy CLI (Codex)");
    await expect(panel).toContainText("직접 시작한 로그인인지 확인하세요");
    await expect(panel).toContainText("다른 사람이 보낸 링크라면 거절하세요");
    await expect(page.getByRole("timer")).toBeVisible();
    await expect(panel.getByRole("textbox")).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("browser-approval.png"), fullPage: true });
    expect(posts).toEqual([]);
    expect(cli.received).toEqual([]);
    await page.getByRole("button", { name: button, exact: true }).click();
    await expect(page.getByRole("status")).toContainText(message);
    expect(posts).toEqual([{ body: { decision }, csrf: "fixture-csrf" }]);
    expect(cli.received).toEqual([`/callback?${query}`]);
    await expect(page).toHaveURL(new RegExp(browserPath + "$"));
    await expect(approve(page)).toHaveCount(0);
    cli.close();
  });
}

for (const [status, message, command] of [
  ["approved", "연결을 마치지 못했습니다", true],
  ["consumed", "CLI를 연결했습니다", false],
  ["denied", "거절한 요청입니다", true],
  ["expired", "만료됐거나", true],
] as const) {
  test(`a browser login that is ${status} explains its state and cannot be decided`, async ({ page }) => {
    await setup(page);
    await page.route(`**${browserStatus}`, route => route.fulfill(status === "expired"
      ? { status: 404, json: { error: { code: "not_found" } } }
      : { json: { status, expiresIn: 30 } }));
    await page.goto(browserPath);
    await expect(page.getByRole("status")).toContainText(message);
    await expect(page.locator("pre")).toHaveCount(command ? 1 : 0);
    await expect(approve(page)).toHaveCount(0);
    await expect(page.getByRole("button", { name: "거절", exact: true })).toHaveCount(0);
  });
}

test("a browser login decided elsewhere shows its current state and sends nothing to the CLI", async ({ page }) => {
  await setup(page);
  let status = "pending";
  await page.route(`**${browserStatus}`, route => route.fulfill({ json: { status, expiresIn: 120 } }));
  await page.route(`**${browserStatus}/decision`, route => {
    status = "denied";
    return route.fulfill({ status: 409, json: { error: { code: "login_request_expired_or_decided" } } });
  });
  await page.goto(browserPath);
  await approve(page).click();
  await expect(page.getByRole("status")).toContainText("거절한 요청입니다");
  await expect(page).toHaveURL(new RegExp(browserPath + "$"));
});

test("an administrator can sign in again before approving a browser login", async ({ page }) => {
  await setup(page, true, true, false);
  let decisions = 0;
  await page.route(`**${browserStatus}`, route => route.fulfill({ json: { status: "pending", expiresIn: 120 } }));
  await page.route(`**${browserStatus}/decision`, route => { decisions++; return route.abort(); });
  await page.route("**/auth/login?prompt=login", route =>
    route.fulfill({ status: 302, headers: { location: "/" } }));
  await page.goto(browserPath);
  await expect(page.getByText(/개인별 운영 배포 권한.*10분/)).toBeVisible();
  await page.getByRole("button", { name: "다시 로그인", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "다시 로그인" }).click();
  await expect(page).toHaveURL(new RegExp(browserPath + "$"));
  await expect(approve(page)).toBeEnabled();
  expect(decisions).toBe(0);
});

test("OAuth recovery offers a new login and never reflects arbitrary callback input", async ({
  page,
}) => {
  await setup(page, false);
  await page.goto("/?login=expired&error=untrusted-callback-value");
  await expect(page.getByRole("alert")).toContainText("새 로그인을 시작");
  await expect(
    page.getByRole("link", { name: "로그인", exact: true }),
  ).toHaveAttribute("href", "/auth/login");
  await expect(page.locator("body")).not.toContainText(
    "untrusted-callback-value",
  );
  await page.goto("/?login=signing-out");
  await expect(page.getByRole("alert")).toContainText("모든 기기에서 로그아웃하는 중");
  await expect(page.getByRole("alert")).not.toContainText("만료");
  await expect(page.getByRole("link", { name: "로그인", exact: true })).toHaveAttribute("href", "/auth/login");
  await page.goto("/?login=forbidden");
  await expect(page.getByRole("alert")).toContainText(
    "관리자에게 계정 상태와 권한",
  );
});

test("390px shell leaves content usable, opens navigation and closes it after routing", async ({
  page,
}, info) => {
  await setup(page);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/environments/dev");
  const toggle = page.getByRole("button", { name: "메뉴 열기" });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator("#platform-navigation")).toBeHidden();
  expect(
    (await page.locator(".workspace > main").boundingBox())!.width,
  ).toBeGreaterThanOrEqual(380);
  expect(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  ).toBe(true);
  await toggle.click();
  await expect(page.getByRole("button", { name: "메뉴 닫기" })).toHaveAttribute(
    "aria-expanded",
    "true",
  );
  await page.getByRole("link", { name: "운영 영역", exact: true }).click();
  await expect(page).toHaveURL(/\/environments\/prod$/);
  await expect(page.locator("#platform-navigation")).toBeHidden();
  await page.screenshot({
    path: info.outputPath("mobile-shell.png"),
    fullPage: true,
  });
  await page.setViewportSize({ width: 1280, height: 900 });
  await expect(page.locator("#platform-navigation")).toBeVisible();
  await expect(page.getByRole("button", { name: /^메뉴 (열기|닫기)$/ })).toBeHidden();
});
