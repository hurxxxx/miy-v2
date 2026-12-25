// Live unauthenticated login plus isolated client interactions using the built UI.
import { chromium } from "@playwright/test";
import { answerActivity, checkSignIn } from "./check-sso.mjs";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const dist = process.env.MIY_CODEX_WEB_DIST || fileURLToPath(new URL("../../web/codex-console/dist", import.meta.url));
const consoleOrigin = process.env.MIY_CODEX_TEST_ORIGIN;
const identityOrigin = process.env.MIY_CODEX_TEST_IDENTITY_ORIGIN;
if (consoleOrigin && !identityOrigin) {
  throw new Error("Set MIY_CODEX_TEST_IDENTITY_ORIGIN for the public login check");
}

const browser = await chromium.launch({
  executablePath: process.env.CHROME_BIN || "/opt/google/chrome/chrome",
  args: ["--no-sandbox"],
});
try {
  await checkSignIn(browser, dist);
  const page = await browser.newPage();
  if (consoleOrigin && !process.argv.includes("--fixtures-only")) {
    await page.goto(consoleOrigin);
    await page.locator('a[href="/auth/login"]').click();
    await page.locator("input[name=username]").waitFor();
    const login = new URL(page.url());
    assert.equal(login.origin, identityOrigin);
    assert.equal(login.searchParams.get("client_id"), "miy-codex-web");
    assert.equal(login.searchParams.get("code_challenge_method"), "S256");
    console.log("PASS public login and dedicated MIY identity form");
  }

  const room = "11111111-1111-4111-8111-111111111111";
  const preparing = "77777777-7777-4777-8777-777777777777";
  const prematureChecks = [];
  const release = "22222222-2222-4222-8222-222222222222";
  const promoted = "33333333-3333-4333-8333-333333333333";
  const pasted = "44444444-4444-4444-8444-444444444444";
  const instance = "55555555-5555-4555-8555-555555555555";
  const created = [];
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
    { id: 6, kind: "status", body: { text: "invalid_auth_request", level: "error" }, thread },
    { id: 7, kind: "status", body: { text: "앱 등록 승인 대기 중입니다.", level: "info" }, thread },
    { id: 8, kind: "status", body: { text: "프로젝트 CLI·MCP 연결 확인", level: "success" }, thread },
  ];
  await page.route("https://console-test.invalid/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/auth/activity") return answerActivity(route);
    if (path === "/site-brand.json") return route.fulfill({ status: 404 });
    if (!path.startsWith("/api/")) {
      const asset = path === "/" ? "/index.html" : path;
      return route.fulfill({
        body: await readFile(
          resolve(dist, "." + asset),
        ),
        contentType: path.endsWith("js")
          ? "text/javascript"
          : path.endsWith("css")
            ? "text/css"
            : path.endsWith(".woff2")
              ? "font/woff2"
              : "text/html",
      });
    }
    const input = route.request().postDataJSON() || {};
    const action = path.slice(5);
    if (input.room === preparing && action === "codexStatus") prematureChecks.push(input.room);
    if (action === "events") {
      polls++;
      // A waiting poll stays open, as the server holds it until the feed changes.
      if (input.wait) return;
      if (input.room === preparing) {
        return route.fulfill({ json: {
          events: [], more: false, status: "new", thread: null, viewing: null,
          progress: { label: "소스 복원과 프로젝트 설정" },
        } });
      }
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
        rooms: [
          { id: room, name: "개발 샘플", app: "sample", status: "waiting", thread, chats: [{ thread, title: "Add a filter", updated: Date.now(), messages: 2 }] },
          { id: preparing, name: "준비 중인 앱", app: "preparing", status: "new", thread: null, chats: [] },
        ],
        localOwner: true,
        miyConnected: true,
        viewer: "test-operator",
      },
      codexStatus: { connected: true, email: "owner@example.invalid", type: "chatgpt" },
      models: { models: [], model: null, effort: null },
      sourceApps: {
        complete: true,
        apps: [
          { id: "stock", appKey: "stock", appInstanceId: instance, name: "재고 관리", disabled: false, official: false, canDevelop: true },
          { id: "sample", name: "개발 샘플", disabled: false, official: false, canDevelop: true },
          { id: "hr", name: "인사", disabled: true, official: true, canDevelop: false },
        ],
      },
      sources: {
        name: "재고 관리",
        history: true,
        complete: true,
        releases: [
          { releaseId: release, version: "1.2.0", sourceCommit: "abc1234def", installed: ["dev"], deployed: ["dev"], deployments: 1, at: Date.now() - 3600e3, action: "deploy", status: "succeeded" },
          { releaseId: promoted, version: "1.1.0", sourceCommit: null, installed: ["prod"], deployed: ["dev", "prod"], deployments: 2, at: Date.now() - 86400e3, action: "promote", status: "succeeded" },
        ],
      },
      create: { id: room },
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
    if (action === "create") created.push(input);
    assert.ok(Object.hasOwn(fixtures, action), action);
    await route.fulfill({ json: fixtures[action] });
  });
  await page.goto("https://console-test.invalid");
  await page.getByText("MIY 개발 콘솔", { exact: true }).waitFor();
  assert.equal(await page.title(), "MIY Codex");
  const heading = page.locator(".top h1", { hasText: "개발 샘플" });
  await heading.waitFor();
  const loaded = await heading.evaluate(async (node) => {
    const style = getComputedStyle(node);
    const faces = await document.fonts.load(style.fontWeight + " " + style.fontSize + " " + style.fontFamily, node.textContent);
    return faces.some((face) => face.family.includes("Pretendard Variable") && face.status === "loaded");
  });
  assert(loaded, "The console must supply Korean glyphs on systems without a local Korean font");
  console.log("PASS bundled Korean web font for workspace titles");
  await page.getByText("Checking the harness").first().waitFor();
  await page.getByText("Done with").waitFor();
  for (const event of stored.filter(e => e.kind === "status")) {
    assert.equal(await page.getByText(event.body.text, { exact: true }).count(), 0);
  }
  assert.equal(await page.locator(".answer strong").innerText(), "markdown");
  await page.getByText("변경된 파일 1개").waitFor();
  assert.ok(polls >= 2, "the feed keeps a waiting poll open");
  console.log("PASS streamed reasoning, running command, markdown answer and turn diff");
  await Promise.all([
    page.waitForResponse((r) => r.url().endsWith("/api/approve")),
    page.getByRole("button", { name: "승인", exact: true }).click(),
  ]);
  assert.deepEqual(approvals, ["accept"]);
  // A previous room's loaded feed must never drive the next room's controls or draft migration.
  const draft = "miy-codex-draft:" + preparing;
  await page.evaluate(key => localStorage.setItem(key, "keep until a thread is ready"), draft);
  await page.locator(".ws-head").filter({ hasText: "준비 중인 앱" }).click();
  await page.getByText("소스 복원과 프로젝트 설정", { exact: true }).first().waitFor();
  assert.deepEqual(prematureChecks, []);
  assert.equal(await page.evaluate(key => localStorage.getItem(key), draft), "keep until a thread is ready");
  assert.equal(await page.getByRole("alertdialog").count(), 0);
  await page.locator(".ws-head").filter({ hasText: "개발 샘플" }).click();
  await page.getByText("Done with").waitFor();
  console.log("PASS workspace switches isolate account checks, drafts and approvals");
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
  await page.getByRole("radio", { name: /기존 앱 이어서 개발/ }).click();
  const apps = page.getByRole("listbox", { name: "복원할 앱" });
  await apps.getByRole("option").first().waitFor();
  assert.equal(await apps.getByRole("option", { name: /인사/ }).isDisabled(), true);
  // Initial consonants narrow the list; Enter picks the first app the account may develop.
  await page.getByPlaceholder(/앱 이름 또는 ID 검색/).fill("ㅈㄱ");
  assert.equal(await apps.getByRole("option").count(), 1);
  await page.getByPlaceholder(/앱 이름 또는 ID 검색/).press("Enter");
  const releases = page.getByRole("listbox", { name: "복원할 릴리스" });
  await releases.getByRole("option", { name: /v1\.2\.0/ }).waitFor();
  assert.equal(await releases.getByRole("option", { name: /v1\.2\.0/ }).getAttribute("aria-selected"), "true");
  assert.equal(await page.getByLabel("작업공간 이름").inputValue(), "재고 관리");
  const find = page.getByPlaceholder(/버전·릴리스 ID/);
  await find.fill("1.1");
  assert.equal(await releases.getByRole("option").count(), 1);
  await releases.getByRole("option", { name: /prod 실행 중/ }).click();
  assert.equal(await releases.getByRole("option", { name: /v1\.1\.0/ }).getAttribute("aria-selected"), "true");
  await find.fill(pasted);
  await releases.getByRole("option", { name: /입력한 릴리스 ID 사용/ }).click();
  await find.fill("");
  assert.equal(await releases.getByRole("option", { name: /입력한 릴리스 ID 사용/ }).getAttribute("aria-selected"), "true");
  await page.getByLabel("작업공간 이름").fill("재고 개선");
  await page.getByRole("button", { name: "작업공간 만들기" }).click();
  await page.getByRole("dialog", { name: "새 작업공간" }).waitFor({ state: "detached" });
  assert.deepEqual(created, [{ app: "stock", appInstanceId: instance, name: "재고 개선", release: pasted }]);
  assert.deepEqual(errors, []);
  console.log(
    "PASS workspace navigation, release selection and explicit dev publishing with fixture data",
  );
  await page.route("**/api/events", (route) => {
    if (route.request().postDataJSON().wait) return;
    return route.fulfill({ json: {
      events: [], more: false, status: "registration_pending", thread: null, viewing: null,
      readonly: false, version: "pending:1", live: null, approval: null, progress: null,
    } });
  });
  await page.route("**/api/prepare", (route) => route.fulfill({ json: {} }));
  await page.reload();
  const retry = page.getByRole("button", { name: "등록하고 계속" });
  await retry.waitFor();
  const [prepare] = await Promise.all([page.waitForRequest(r => r.url().endsWith("/api/prepare")), retry.click()]);
  assert.equal(prepare.postDataJSON().room, room);
  await page.unroute("**/api/events");
  await page.unroute("**/api/prepare");
  console.log("PASS pending app completes its registration from the same workspace");
  let finishCheck;
  const completed = new Promise(resolve => { finishCheck = resolve; });
  await page.route("**/api/events", async route => {
    const { wait, version } = route.request().postDataJSON();
    if (wait && version === "ready:2") return;
    if (wait) await completed;
    return route.fulfill({ json: {
      events: wait ? [] : stored, more: false, status: "idle", thread, viewing: thread,
      readonly: false, version: wait ? "ready:2" : "ready:1", progress: null,
      setupError: wait ? null : "MCP 확인 실패",
      setupResult: { level: wait ? "success" : "error", at: 1796529885000 },
    } });
  });
  await page.route("**/api/models", route => route.fulfill({ json: {
    model: "sample", effort: null, models: [{ id: "sample", name: "Sample", default: true,
      defaultEffort: "medium", efforts: [{ id: "medium" }, { id: "xhigh" }] }],
  } }));
  await page.route("**/api/send", route => route.fulfill({ json: {} }));
  await page.reload();
  const alert = page.getByRole("alert").filter({ hasText: "MCP 확인 실패" });
  await alert.waitFor();
  assert.equal(await alert.locator("time").getAttribute("datetime"), new Date(1796529885000).toISOString());
  finishCheck();
  await alert.waitFor({ state: "detached" });
  await page.getByText("프로젝트 CLI·MCP 연결 확인 완료", { exact: false }).waitFor();
  await page.getByText("Done with").waitFor();
  const effort = page.getByTitle("추론 강도");
  assert.equal(await effort.innerText(), "보통");
  await effort.click();
  assert.deepEqual(await page.getByRole("listbox").getByRole("option").allInnerTexts(), ["보통", "매우 높음"]);
  await effort.click();
  await page.locator(".composer textarea").fill("test");
  const [sent] = await Promise.all([
    page.waitForRequest(r => r.url().endsWith("/api/send")),
    page.locator(".composer textarea").press("Enter"),
  ]);
  assert.equal(sent.postDataJSON().effort, "medium");
  console.log("PASS setup error clears live, conversation stays visible and the composer sends its displayed effort");
  // A failed check offers the action its classification allows.
  let failed = { remedy: "repair", kind: "project", step: "harness", code: "app_api_contract_invalid", cyclesLeft: 2 };
  let hostIssues = [{ id: "codex_auth", level: "fail", text: "서버 Codex 계정 인증이 만료됐거나 확인되지 않습니다." }];
  await page.unroute("**/api/events");
  await page.unroute("**/api/send");
  await page.route("**/api/events", route => {
    if (route.request().postDataJSON().wait) return;
    return route.fulfill({ json: {
      events: [], more: false, status: "configured", thread: null, viewing: null, readonly: false,
      version: "failed:" + failed.remedy + (failed.reportId || ""), live: null, approval: null, progress: null,
      setupError: "하네스 검사 단계에서 실패했습니다. app_api_contract_invalid",
      setupResult: { level: "error", at: 1796529885000, ...failed },
    } });
  });
  await page.route("**/api/home", route => route.fulfill({ json: {
    rooms: [{ id: room, name: "개발 샘플", app: "sample", status: "configured", thread: null, chats: [] }],
    localOwner: true, miyConnected: true, subscriptionActive: true, viewer: "test-operator",
    host: { state: "fail", issues: hostIssues, at: 1796529885000 },
  } }));
  await page.route("**/api/send", route => route.fulfill({ json: {} }));
  await page.route("**/api/reportCheck", route => {
    failed = { ...failed, reportId: "99999999-9999-4999-8999-999999999999" };
    return route.fulfill({ json: { id: failed.reportId } });
  });
  await page.reload();
  await page.getByText("운영자 조치 필요: 서버 Codex 계정 인증이 만료됐거나 확인되지 않습니다.").waitFor();
  const failure = page.getByRole("alert").filter({ hasText: "하네스 검사 단계에서 실패했습니다" });
  const fix = failure.getByRole("button", { name: "Codex에게 수정 요청" });
  await fix.waitFor();
  assert.equal(await failure.getByRole("button", { name: "오류 신고 보내기" }).count(), 0);
  assert.equal(await failure.getByRole("button", { name: "개발 권한 다시 승인" }).count(), 0);
  const [fixing] = await Promise.all([page.waitForRequest(r => r.url().endsWith("/api/send")), fix.click()]);
  const request = fixing.postDataJSON();
  assert.deepEqual([request.repair, request.mode, request.room, request.expectedTurn], [true, "execute", room, null]);
  assert.match(request.nonce, /^[0-9a-f-]{36}$/);
  failed = { remedy: "report", kind: "platform", step: "project_mcp", code: "mcp_tool_error", cyclesLeft: 0 };
  hostIssues = [];
  await page.reload();
  assert.equal(await page.getByText("운영자 조치 필요").count(), 0);
  const unknown = page.getByRole("alert").filter({ hasText: "하네스 검사 단계에서 실패했습니다" });
  await unknown.getByText(/비공개 파일명, 소스 일부, 사용자 식별자/).waitFor();
  const report = unknown.getByRole("button", { name: "오류 신고 보내기" });
  await report.waitFor();
  assert.equal(await unknown.getByRole("button", { name: "Codex에게 수정 요청" }).count(), 0);
  const [reported] = await Promise.all([page.waitForRequest(r => r.url().endsWith("/api/reportCheck")), report.click()]);
  assert.equal(reported.postDataJSON().room, room);
  await page.reload();
  await page.getByRole("alert").getByText("신고 접수됨 · 99999999").waitFor();
  failed = { remedy: "approve", kind: "reapprove", step: "miy_connection", code: "session_expired_or_revoked", cyclesLeft: 0 };
  await page.reload();
  const approve = page.getByRole("alert").getByRole("button", { name: "개발 권한 다시 승인" });
  await approve.waitFor();
  assert.equal(await page.getByRole("alert").getByRole("button", { name: "다시 확인" }).count(), 0);
  await page.unroute("**/api/events");
  await page.unroute("**/api/home");
  await page.unroute("**/api/send");
  await page.unroute("**/api/reportCheck");
  assert.deepEqual(errors, []);
  console.log("PASS a failed check offers repair by Codex, a fault report or re-approval by its classification, and host notices");
  const revisions = [
    {id: 22, version: 2, turn: "turn-2", item: "item-2", body: "수정된 계획", refs: []},
    {id: 11, version: 1, turn: "turn-1", item: "item-1", body: "첫 번째 계획", refs: []},
  ];
  const answered = {id: 9, kind: "questionAnswer", thread, turn: "turn-1", body: {replies: [
    {question: "어떤 창고인가요?", answer: "서울 창고"},
    {question: "비고는?", answer: "나중에 추가"},
    {question: "비공개 값은?", answer: null},
  ]}};
  const final = [
    {id: 10, kind: "plan", native_id: "item-2", thread, turn: "turn-2", body: {text: revisions[0].body}},
    {id: 11, kind: "turn", thread, turn: "turn-2", body: {status: "completed"}},
  ];
  let finishPlan, finished = false, planSends = [];
  const finish = new Promise(resolve => { finishPlan = resolve; });
  await page.route("**/api/events", async route => {
    const {wait, after} = route.request().postDataJSON();
    if (wait && after >= 11) return;
    if (wait) await finish;
    const events = [...stored, answered, ...(finished ? final : [])].filter(e => e.id > after);
    return route.fulfill({json: {events, status: finished ? "idle" : "running", thread, viewing: thread, more: false,
      readonly: false, plans: finished ? revisions : revisions.slice(1), live: finished ? null : live, version: finished ? "p2" : "p1"}});
  });
  await page.route("**/api/planRevision", route => route.fulfill({json: revisions.find(p => p.id === route.request().postDataJSON().id)}));
  await page.route("**/api/send", route => {planSends.push(route.request().postDataJSON()); return route.fulfill({json: {}});});
  await page.reload();
  const replies = page.locator('[data-turn="turn-1"]').getByRole("region", {name: "Codex 질문과 내 답변"});
  await replies.getByText("서울 창고").waitFor();
  await replies.getByText("나중에 추가").waitFor();
  await replies.getByText("비공개 답변을 보냈습니다.").waitFor();
  const plans = page.getByRole("complementary", {name: "계획"});
  assert.equal(await plans.count(), 0);
  finished = true;
  finishPlan();
  await plans.getByText("수정된 계획", {exact: true}).waitFor();
  await plans.getByText("이 계획을 구현할까요, 계속 수정할까요?").waitFor();
  await plans.getByLabel("닫기").click();
  const card = page.getByRole("region", {name: "계획 v2 작성 완료"});
  await card.getByText("수정된 계획", {exact: true}).waitFor();
  await page.reload();
  await card.waitFor();
  await replies.getByText("서울 창고").waitFor();
  assert.equal(await plans.count(), 0);
  await card.getByRole("button", {name: "계획 v2 검토"}).click();
  await plans.getByRole("combobox").selectOption({label: "v1"});
  await plans.getByRole("button", {name: "계획 계속 수정"}).click();
  const edit = page.getByPlaceholder("이 계획에서 바꾸고 싶은 내용을 입력하세요");
  assert.equal(await edit.evaluate(el => document.activeElement === el), true);
  assert.equal(planSends.length, 0);
  await edit.fill("입고 기준을 수정해 주세요");
  await Promise.all([page.waitForResponse(r => r.url().endsWith("/api/send")), edit.press("Enter")]);
  assert.equal(planSends[0].mode, "plan");
  assert.equal(planSends[0].planRevisionId, 11);
  await card.getByRole("button").click();
  await plans.getByRole("button", {name: "이 계획으로 실행 · v2"}).click();
  await plans.waitFor({state: "detached"});
  assert.equal(planSends[1].mode, "execute");
  assert.equal(planSends[1].planRevisionId, 22);
  console.log("PASS answered questions survive reload; completed plan opens once, stays visible and supports explicit versioned revision or implementation");
  const implementationTurn = "turn-3";
  const update = "선택한 버전의 변경 파일을 확인하고 있습니다. ".repeat(8).trim();
  const implementation = [
    {id: 12, kind: "user", thread, body: {text: "계획 구현", planRevisionId: 11}},
    {id: 13, kind: "assistant", thread, turn: implementationTurn, body: {phase: "commentary", text: update}},
  ];
  const terminal = {id: 14, kind: "turn", thread, turn: implementationTurn, body: {status: "completed"}};
  let finishImplementation, implementationDone = false;
  const implementationEnd = new Promise(resolve => { finishImplementation = resolve; });
  await page.route("**/api/events", async route => {
    const {wait, after} = route.request().postDataJSON();
    if (wait && after >= terminal.id) return;
    if (wait) await implementationEnd;
    const events = [...stored, ...final, ...implementation, ...(implementationDone ? [terminal] : [])];
    const state = implementationDone ? "completed" : "running";
    return route.fulfill({json: {
      events: events.filter(e => e.id > after), more: false, thread, viewing: thread, readonly: false,
      status: implementationDone ? "idle" : "running", activeTurn: implementationDone ? null : implementationTurn,
      plans: [revisions[0], {...revisions[1], execution: {turn: implementationTurn, status: state}}],
      version: state, live: null, usage: {window: 100, last: {totalTokens: 10}},
    }});
  });
  await page.reload();
  const strip = page.locator(".workspace-status");
  const progressButton = strip.getByRole("button", {name: /최근 진행 내용/});
  for (const width of [1280, 390, 320]) {
    await page.setViewportSize({width, height: 800});
    await strip.getByText("계획 v1 구현 중", {exact: true}).waitFor();
    await page.getByText("컨텍스트 90% 남음", {exact: true}).waitFor();
    assert.equal(await progressButton.innerText(), update);
    await progressButton.click();
    assert.equal(await progressButton.getAttribute("aria-expanded"), "true");
    await progressButton.click();
    const statusTop = (await strip.boundingBox()).y;
    await page.locator(".scroller").evaluate(el => el.scrollTo(0, el.scrollHeight));
    assert.equal((await strip.boundingBox()).y, statusTop);
    assert.equal(await strip.evaluate(el => el.scrollWidth <= el.clientWidth), true);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  }
  await page.getByTitle("대화 계획").click();
  await plans.getByRole("combobox").selectOption({label: "v1"});
  await plans.getByText("계획 v1 구현 중", {exact:true}).waitFor();
  await plans.getByText("첫 번째 계획", {exact: true}).waitFor();
  assert.equal(await plans.getByRole("button", {name: /이 계획으로 실행|계획 계속 수정/}).count(), 0);
  implementationDone = true;
  finishImplementation();
  await plans.getByText("계획 v1 구현 작업 완료", {exact:true}).waitFor();
  await plans.getByRole("button", {name: "계획 계속 수정"}).waitFor();
  assert.equal(await plans.getByRole("button", {name: /이 계획으로 실행/}).count(), 0);
  await plans.getByRole("combobox").selectOption({label: "v2"});
  const decision = plans.getByRole("button", {name: "이 계획으로 실행 · v2"});
  await decision.waitFor();
  const bounds = await decision.boundingBox();
  assert.ok(bounds.y >= 0 && bounds.y + bounds.height <= 800);
  await plans.getByLabel("닫기").click();
  await page.reload();
  await strip.getByText("계획 v1 구현 작업 완료", {exact: true}).waitFor();
  assert.equal(await progressButton.count(), 0);
  await page.route("**/api/events", route => {
    if (route.request().postDataJSON().wait) return;
    return route.fulfill({json: {
      events: [...stored, ...final, ...implementation, terminal], thread, viewing: thread, readonly: false,
      activeTurn: "next-turn", status: "waiting", version: "next", more: false,
      plans: [{...revisions[1], execution: {turn: implementationTurn, status: "completed"}}],
      questions: [{key: "sample-question", blocking: true, questions: [{id: "a", question: "어떤 형식으로 정리할까요?"}]}],
    }});
  });
  await page.reload();
  await strip.getByText("답변 대기", {exact: true}).waitFor();
  assert.equal(await progressButton.innerText(), "어떤 형식으로 정리할까요?");
  assert.equal(await strip.getByText(/계획 v1/).count(), 0);
  assert.equal(planSends.length, 2);
  assert.deepEqual(errors, []);
  await page.setViewportSize({width: 1280, height: 720});
  console.log("PASS 320/390/1280px progress, context label, fixed summary, live version-specific completion, pending decision and reload");
  let approved = false;
  let anonymous = true;
  const siteName = "Example Ops";
  const siteImage = width => "data:image/svg+xml;base64," + Buffer.from(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="32" viewBox="0 0 ${width} 32"><rect width="${width}" height="32" fill="blue"/></svg>`
  ).toString("base64");
  const siteFile = { name: siteName, accent: "#FAC011", loginMessage: "Hello Workspace",
    logo: siteImage(144), icon: siteImage(32) };
  await page.route("https://approval-test.invalid/**", async route => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/auth/activity") return answerActivity(route);
    if (path === "/site-brand.json") {
      assert.equal(route.request().headers().cookie, undefined);
      assert.equal(route.request().headers().referer, undefined);
      return route.fulfill({ json: siteFile });
    }
    if (path === "/api/home" && anonymous) return route.fulfill({ status: 401 });
    if (!path.startsWith("/api/")) {
      const asset = path === "/" ? "/index.html" : path;
      return route.fulfill({body: await readFile(resolve(dist, "." + asset)),
        contentType:path.endsWith(".js")?"text/javascript":path.endsWith(".css")?"text/css":"text/html"});
    }
    const actions = {
      home: {rooms:[],localOwner:true,viewer:"test-operator",subscriptionActive:true,miyConnected:approved},
      miyLogin: {loginId:room, expiresAt:Math.floor((await page.evaluate(()=>Date.now()))/1000)+300, userCode:"DEMO-CODE",verificationUrl:"https://example.invalid"},
      miyPoll: {connected:approved},
    };
    return route.fulfill({json:actions[path.slice(5)]});
  });
  await page.goto("https://approval-test.invalid/?login=checked");
  const login = page.getByRole("link", { name: `${siteName} 계정으로 로그인` });
  await login.waitFor();
  assert.equal(await login.getAttribute("href"), "/auth/login");
  assert.equal(await page.title(), siteName + " Codex");
  await page.getByText("Hello Workspace").waitFor();
  await page.locator(".login-card .site-wordmark").waitFor();
  assert.equal(await page.locator(".login-card .site-wordmark").getAttribute("src"), siteFile.logo);
  assert.equal(await page.locator('link[rel="icon"]').getAttribute("href"), siteFile.icon);
  assert.match(await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--accent")), /^#[a-fA-F0-9]{6}$/);
  anonymous = false;
  await page.clock.install();
  await page.reload();
  await page.getByText(`${siteName} 개발 콘솔`, { exact: true }).waitFor();
  await page.locator(".sidebar .site-symbol").waitFor();
  assert.equal(await page.locator(".sidebar .site-symbol").getAttribute("src"), siteFile.icon);
  console.log("PASS branding changes logos, title, icon, welcome and accent without changing authentication");
  await page.getByRole("button",{name:"새 작업공간",exact:true}).first().click();
  const form=page.getByRole("dialog",{name:"새 작업공간"});
  await form.locator('[name="app"]').fill("approval-app");
  await form.locator('[name="name"]').fill("승인 후 계속");
  await page.clock.fastForward(16000);
  assert.equal(await page.evaluate(()=>document.activeElement.name),"name");
  await form.getByRole("button",{name:`${siteName} 앱 개발 권한 승인`,exact:true}).click();
  await page.getByText("DEMO-CODE",{exact:true}).waitFor();
  await page.clock.fastForward(181000);
  approved=true;
  await page.clock.runFor(5000);
  await form.waitFor();
  assert.equal(await form.locator('[name="name"]').inputValue(),"승인 후 계속");
  assert.equal(await form.locator('[name="app"]').inputValue(),"approval-app");
  console.log("PASS three-minute MIY approval returns to the populated workspace form");
  const idField = form.locator('[name="app"]');
  const create = form.getByRole("button", { name: "작업공간 만들기" });
  for (const invalid of ["stock_v2", "공백 포함", "재고", "a/b", "-abc", "abc!"]) {
    await idField.fill(invalid);
    assert.equal(await idField.getAttribute("aria-invalid"), "true");
    assert.equal(await create.isDisabled(), true);
    if (invalid.includes("_")) await form.getByText(/밑줄\(_\)은 사용할 수 없습니다/).waitFor();
  }
  await idField.fill("stock-v2");
  assert.equal(await create.isDisabled(), true);
  assert.equal(await form.getByText(/시스템 관리자와 배포 관리자/).isVisible(), true);
  await form.getByRole("radio", {name:/개인용/}).check();
  assert.equal(await create.isEnabled(), true);
  await form.getByRole("radio", {name:/공용/}).check();
  assert.equal(await create.isEnabled(), true);
  console.log("PASS invalid app IDs are blocked with inline guidance");
} finally {
  await browser.close();
}
