// Live unauthenticated login plus isolated client interactions using the built UI.
import { chromium } from "@playwright/test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

const browser = await chromium.launch({
  executablePath: process.env.CHROME_BIN || "/opt/google/chrome/chrome",
  args: ["--no-sandbox"],
});
try {
  const page = await browser.newPage();
  await page.goto("https://codex.miy.works");
  await page.getByRole("link", { name: "MIY 계정으로 로그인" }).click();
  await page.locator("input[name=username]").waitFor();
  const login = new URL(page.url());
  assert.equal(login.origin, "https://console.miy.works");
  assert.equal(login.searchParams.get("client_id"), "miy-codex-web");
  assert.equal(login.searchParams.get("code_challenge_method"), "S256");
  console.log("PASS public login and dedicated MIY identity form");

  const room = "11111111-1111-4111-8111-111111111111";
  const release = "22222222-2222-4222-8222-222222222222";
  const errors = [];
  let publishes = 0;
  page.on("pageerror", (error) => errors.push(error.message));
  await page.route("https://console-test.invalid/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (!path.startsWith("/api/")) {
      const asset = path === "/" ? "/index.html" : path;
      return route.fulfill({
        body: await readFile(
          new URL("../../web/codex-console/dist" + asset, import.meta.url),
        ),
        contentType: path.endsWith("js")
          ? "text/javascript"
          : path.endsWith("css")
            ? "text/css"
            : "text/html",
      });
    }
    const fixtures = {
      home: {
        rooms: [{ id: room, name: "개발 샘플", app: "sample", status: "idle" }],
        localOwner: true,
        miyConnected: true,
      },
      events: { events: [], status: "idle" },
      sources: {
        name: "복원 샘플",
        releases: [{ releaseId: release, environment: "dev", version: "1" }],
      },
      review: {
        key: "reviewed",
        app: "sample",
        version: "1",
        commit: "abc",
        image: "sha256:image",
        hash: "hash",
      },
      publish: { job: "test-job" },
    };
    const action = path.slice(5);
    if (action === "publish") {
      publishes++;
      assert.equal(route.request().postDataJSON().key, "reviewed");
    }
    assert.ok(Object.hasOwn(fixtures, action), action);
    await route.fulfill({ json: fixtures[action] });
  });
  await page.goto("https://console-test.invalid");
  await page.getByRole("button", { name: "dev 게시 검토" }).click();
  const publish = page.getByRole("button", { name: "이 빌드를 dev에 게시" });
  await publish.waitFor();
  assert.equal(publishes, 0);
  await publish.click();
  await page.getByRole("button", { name: "배포 상태 확인" }).waitFor();
  assert.equal(publishes, 1);
  await page.getByRole("button", { name: "새 작업공간" }).click();
  await page.getByRole("combobox").selectOption("release");
  await page.locator("input[name=app]").fill("sample");
  await page.getByRole("button", { name: "설치된 릴리스 조회" }).click();
  await page.waitForFunction(
    (r) => document.querySelector("input[name=release]")?.value === r,
    release,
  );
  assert.equal(await page.getByLabel("표시 이름").inputValue(), "복원 샘플");
  assert.deepEqual(errors, []);
  console.log(
    "PASS workspace navigation, release selection and explicit dev publishing with fixture data",
  );
} finally {
  await browser.close();
}
