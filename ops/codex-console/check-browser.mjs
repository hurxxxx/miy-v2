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
  const thread = "019a0000-0000-7000-8000-000000000001";
  const errors = [];
  let publishes = 0;
  const approvals = [];
  let polls = 0;
  page.on("pageerror", (error) => errors.push(error.message));
  const live = {
    turn: "turn-2",
    startedAt: Date.now(),
    rev: 3,
    ids: ["r1", "c1"],
    items: [
      { id: "r1", kind: "reasoning", body: { summary: ["**Checking the harness**\n\nRun the app check."] } },
      { id: "c1", kind: "command", body: { command: "miy app check", status: "inProgress", output: "running\n", actions: [] } },
    ],
    plan: { explanation: null, steps: [{ step: "Run checks", status: "inProgress" }] },
    diff: "",
    retry: null,
  };
  const stored = [
    { id: 1, kind: "user", body: { text: "Add a filter" }, thread, turn: null, at: Date.now() },
    { id: 2, kind: "command", body: { command: "ls", status: "completed", exitCode: 0, durationMs: 9, output: "a\nb", actions: [] }, thread, turn: "turn-1", at: Date.now() },
    { id: 3, kind: "assistant", body: { text: "Done with **markdown**", phase: "final_answer" }, thread, turn: "turn-1", at: Date.now() },
    { id: 4, kind: "turn", body: { status: "completed", durationMs: 4000, diff: "diff --git a/x.ts b/x.ts\n--- a/x.ts\n+++ b/x.ts\n@@ -1 +1 @@\n-a\n+b\n", plan: null, error: null, usage: null }, thread, turn: "turn-1", at: Date.now() },
    { id: 5, kind: "user", body: { text: "Now run the checks" }, thread, turn: null, at: Date.now() },
  ];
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
    const input = route.request().postDataJSON() || {};
    const action = path.slice(5);
    if (action === "events") {
      polls++;
      // A waiting poll stays open, as the server holds it until the feed changes.
      if (input.wait) return;
      return route.fulfill({
        json: {
          events: stored,
          more: false,
          status: "waiting",
          thread,
          viewing: thread,
          readonly: false,
          version: "test:1",
          live,
          approval: { key: "approval-1", kind: "command", itemId: "c1", command: "git push", cwd: "/work/app", reason: null, network: null, decisions: ["accept", "decline"] },
          progress: null,
          job: null,
          usage: { total: { totalTokens: 10 }, last: { totalTokens: 10 }, window: 100 },
        },
      });
    }
    const fixtures = {
      home: {
        rooms: [{ id: room, name: "개발 샘플", app: "sample", status: "waiting", thread, chats: [{ thread, title: "Add a filter", updated: Date.now(), messages: 2 }] }],
        localOwner: true,
        miyConnected: true,
      },
      codexStatus: { connected: true, email: "owner@example.invalid", type: "chatgpt" },
      models: { models: [], model: null, effort: null },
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
      job: { status: "running", releaseId: null, error: null, url: null },
      approve: {},
      resume: {},
    };
    if (action === "publish") {
      publishes++;
      assert.equal(input.key, "reviewed");
    }
    if (action === "approve") approvals.push(input.decision);
    assert.ok(Object.hasOwn(fixtures, action), action);
    await route.fulfill({ json: fixtures[action] });
  });
  await page.goto("https://console-test.invalid");
  await page.getByText("Checking the harness").first().waitFor();
  await page.getByText("Done with").waitFor();
  assert.equal(await page.locator(".answer strong").innerText(), "markdown");
  await page.getByText("변경된 파일 1개").waitFor();
  assert.ok(polls >= 2, "the feed keeps a waiting poll open");
  console.log("PASS streamed reasoning, running command, markdown answer and turn diff");
  await Promise.all([
    page.waitForResponse((r) => r.url().endsWith("/api/approve")),
    page.getByRole("button", { name: "승인", exact: true }).click(),
  ]);
  assert.deepEqual(approvals, ["accept"]);
  assert.equal(await page.getByRole("button", { name: "이 세션 동안 허용" }).count(), 0);
  console.log("PASS approval offers only the decisions the request allows");
  await page.getByRole("button", { name: "게시" }).click();
  await page.getByRole("button", { name: "빌드 검토" }).click();
  const publish = page.getByRole("button", { name: "이 빌드를 dev에 게시" });
  await publish.waitFor();
  assert.equal(publishes, 0);
  await publish.click();
  await page.getByRole("button", { name: "배포 상태 확인" }).waitFor();
  assert.equal(publishes, 1);
  await page.getByRole("button", { name: "닫기" }).click();
  await page.getByRole("button", { name: "새 작업공간" }).first().click();
  await page.getByRole("radio", { name: /기존 릴리스 복원/ }).click();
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
