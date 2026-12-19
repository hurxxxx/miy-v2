import assert from "node:assert/strict";
import { checkDesktop } from "./check-desktop.mjs";
import { chromium } from "@playwright/test";
const origin = process.env.TEST_ORIGIN,
  rooms = JSON.parse(process.env.TEST_ROOMS),
  cookies = JSON.parse(process.env.TEST_COOKIES);
const browser = await chromium.launch({ executablePath: "/opt/google/chrome/chrome", args: ["--no-sandbox"] });
try {
  const ctx = await browser.newContext({ ignoreHTTPSErrors: true, acceptDownloads: true });
  await ctx.addCookies([{ url: origin, name: "__Host-miycodex", value: cookies[0], secure: true, httpOnly: true }]);
  const p = await ctx.newPage();
  p.setDefaultTimeout(10000);
  p.on("pageerror", (e) => console.error("page error", e.message));
  await p.route("**/api/codexStatus", (r) => r.fulfill({ json: { connected: true, email: "test@example.invalid" } }));
  await p.route("**/api/models", (r) => r.fulfill({ json: { models: [] } }));
  await p.goto(origin);
  const request = (method, input) =>
    p.evaluate(
      async ({ method, input }) => {
        const r = await fetch("/api/" + method, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(input),
        });
        return [r.status, await r.json()];
      },
      { method, input },
    );
  await p.getByRole("img", { name: "generated-image.png" }).waitFor();
  await p.getByTitle("작업공간 파일").click();
  const drawer = p.getByRole("complementary", { name: "파일 작업공간" });
  await drawer.getByText("test/", { exact: true }).waitFor();
  await drawer.getByRole("button", { name: "notes.txt", exact: true }).click();
  await drawer.getByText("test/notes.txt", { exact: true }).waitFor();
  await drawer.getByRole("button", { name: "닫기" }).click();
  console.log("PASS workspace file list and file show app-relative paths");
  await p.getByRole("button", { name: "페이지", exact: true }).click();
  const preview = p.locator("iframe[title='HTML 캔버스']");
  await drawer.getByRole("textbox", { name: "파일 소스" }).waitFor();
  assert.equal(await preview.count(), 0);
  await drawer.getByRole("button", { name: "격리된 HTML 미리보기", exact: true }).click();
  await preview.waitFor();
  assert.equal(await preview.getAttribute("sandbox"), "allow-scripts");
  const frame = p.frameLocator("iframe[title='HTML 캔버스']");
  await frame.getByText("Count").click();
  assert.equal(await frame.locator("output").innerText(), "1");
  assert.equal(await frame.locator("output").evaluate((el) => getComputedStyle(el).color), "rgb(40, 60, 80)");
  console.log("PASS HTML opens as source until explicit sandbox preview, local JS and stylesheet");
  await p.getByRole("button", { name: "주석", exact: true }).click();
  await p.getByRole("button", { name: "주석 위치 선택" }).click({ position: { x: 60, y: 70 } });
  await p.getByPlaceholder("이 위치에서 바꿀 내용을 적으세요.").fill("데모 수정");
  await p.getByRole("button", { name: "대화 입력에 추가" }).click();
  assert.ok(await p.locator("textarea").evaluateAll((els) => els.some((el) => el.value.includes("데모 수정"))));
  console.log("PASS canvas annotation into current thread draft");
  await p.getByRole("button", { name: "메모", exact: true }).click();
  const editor = p.getByRole("textbox", { name: "파일 소스" });
  await editor.waitFor();
  await editor.fill("saved through code editor");
  await Promise.all([
    p.waitForResponse((r) => r.url().endsWith("/api/fileSave") && r.status() === 200),
    p.getByRole("button", { name: "저장", exact: true }).click(),
  ]);
  const meta = (await request("fileInfo", { room: rooms[0], path: "notes.txt" }))[1];
  const getFile = (room, path) => ctx.request.get(origin + "/files/" + room + "?" + new URLSearchParams({ path }));
  assert.equal(await (await getFile(rooms[0], "notes.txt")).text(), "saved through code editor");
  const big = "x".repeat(70000);
  assert.equal(
    (
      await request("fileSave", {
        room: rooms[0],
        path: "notes.txt",
        version: meta.version,
        text: big,
        expectedThread: process.env.TEST_THREAD,
      })
    )[0],
    200,
  );
  assert.equal(
    (
      await request("fileSave", {
        room: rooms[0],
        path: "notes.txt",
        version: meta.version,
        text: "stale",
        expectedThread: process.env.TEST_THREAD,
      })
    )[0],
    409,
  );
  assert.equal((await request("fileList", { room: rooms[1], path: "/work/app" }))[0], 404);
  assert.equal((await getFile(rooms[1], "binary.bin")).status(), 404);
  const binary = await getFile(rooms[0], "binary.bin");
  assert.equal(binary.status(), 200);
  assert.equal((await binary.body()).length, 2097152);
  assert.match(binary.headers()["content-disposition"], /^attachment/);
  // The saved file changed outside the editor. A recovered, subsequently
  // edited draft must keep its original version across subsequent restores.
  const refresh = p.getByRole("button", { name: "새로고침", exact: true });
  for (const value of ["unfinished draft", "a later revision"]) {
    await editor.fill(value);
    await drawer.getByRole("button", { name: "편집본 다운로드" }).waitFor();
    p.once("dialog", (dialog) => dialog.accept());
    await refresh.click();
    await drawer.getByText(/작성 중에 원본이 변경/).waitFor();
    assert.ok(await drawer.getByRole("button", { name: "저장", exact: true }).isDisabled());
    await editor.waitFor();
    assert.equal(await editor.innerText(), value);
  }
  p.once("dialog", (dialog) => dialog.accept());
  await drawer.getByRole("button", { name: "최신 파일 열기" }).click();
  await drawer.getByText(/작성 중에 원본이 변경/).waitFor({ state: "detached" });
  await editor.waitFor();
  assert.ok((await editor.textContent()).startsWith("xxxx"));
  console.log("PASS stale draft cannot override newer content after edits, refresh and recovery");
  const pending = p.waitForEvent("download");
  await p.getByRole("button", { name: "새로고침", exact: true }).click();
  await editor.waitFor();
  await p.getByRole("link", { name: "원본 다운로드" }).click();
  const dl = await pending;
  assert.equal(dl.suggestedFilename(), "notes.txt");
  console.log("PASS user download, 2 MiB binary transport, code save, stale edit and other-room denial");
  await p.getByRole("button", { name: "보고서", exact: true }).click();
  const canvas = p.locator("canvas[aria-label='문서 페이지']");
  await canvas.waitFor({ timeout: 80000 });
  await p.waitForFunction(() => document.querySelector("canvas")?.width > 300, {}, { timeout: 30000 });
  console.log("PASS real Office to PDF rendering in browser");
  await p.reload();
  await p.getByRole("button", { name: "메모", exact: true }).click();
  await editor.waitFor();
  assert.ok((await editor.textContent()).startsWith("xxxx"));
  const duplicate = {
    room: rooms[0],
    expectedThread: process.env.TEST_THREAD,
    createCopy: true,
    name: "canvas.html",
    text: "<canvas></canvas>",
  };
  assert.equal((await request("fileSave", duplicate))[0], 200);
  assert.equal((await request("fileSave", duplicate))[0], 409);
  assert.equal(await (await getFile(rooms[0], "/mnt/data/canvas.html")).text(), duplicate.text);
  console.log("PASS reopened conversation and edited source");
  await drawer.getByRole("button", { name: "닫기" }).click();
  await p.getByLabel("파일 첨부", { exact: true }).click();
  const refs = p.getByRole("complementary", { name: "참조 파일" });
  const original = { name: "재고 원본.xlsx", mimeType: "application/octet-stream", buffer: Buffer.alloc(100000, 37) };
  const upload = (f) =>
    Promise.all([
      p.waitForResponse((r) => r.request().method() === "PUT" && r.url().includes("/api/references/")),
      refs.locator('input[type="file"]').setInputFiles(f),
    ]).then(([r]) => r);
  const uploaded = await upload(original);
  assert.equal(uploaded.status(), 200);
  const { id } = await uploaded.json();
  const downloadPath = "reference:" + id;
  assert.deepEqual(await (await getFile(rooms[0], downloadPath)).body(), original.buffer);
  assert.equal((await getFile(rooms[1], downloadPath)).status(), 404);
  await refs.getByRole("checkbox").waitFor();
  assert.equal(await refs.getByRole("checkbox").isChecked(), true);
  await refs.getByText("선택 완료").click();
  await p.locator('textarea[aria-label="Codex에게 보낼 메시지"]').fill("");
  await p.route("**/api/send", (r) => r.fulfill({ json: {} }));
  let [sent] = await Promise.all([
    p.waitForRequest((r) => r.url().endsWith("/api/send")),
    p.getByRole("button", { name: "보내기", exact: true }).click(),
  ]);
  assert.deepEqual(sent.postDataJSON().attachmentIds, [id]);
  assert.equal(sent.postDataJSON().text, "");
  await p.getByTitle("대화 계획").click();
  const plans = p.getByRole("complementary", { name: "계획" });
  await plans.getByText("재고 계획 둘째 버전").waitFor();
  await plans.getByRole("combobox").selectOption({ label: "v1" });
  await plans.getByText("재고 계획 첫 버전").waitFor();
  const version = Number(await plans.getByRole("combobox").inputValue());
  [sent] = await Promise.all([
    p.waitForRequest((r) => r.url().endsWith("/api/send")),
    plans.getByRole("button", { name: /이 계획으로 실행/ }).click(),
  ]);
  assert.equal(sent.postDataJSON().planRevisionId, version);
  assert.equal((await request("planRevision", { room: rooms[1], thread: process.env.TEST_THREAD, id: version }))[0], 404);
  await plans.waitFor({ state: "detached" });
  await p.getByLabel("파일 첨부", { exact: true }).click();
  p.once("dialog", (d) => d.accept());
  await refs.getByRole("button", { name: original.name + " 삭제" }).click();
  const recover = refs.getByRole("button", { name: "원본 복구" });
  await recover.waitFor();
  assert.equal((await getFile(rooms[0], downloadPath)).status(), 404);
  // Arm the restore picker and select an incorrect original, then the matching one.
  await recover.click();
  assert.equal((await upload({ ...original, buffer: Buffer.from("wrong") })).status(), 409);
  await recover.click();
  assert.equal((await upload(original)).status(), 200);
  assert.deepEqual(await (await getFile(rooms[0], downloadPath)).body(), original.buffer);
  console.log(
    "PASS streamed Korean filename upload, attachment-only prompt, old plan selection, owner checks and hash-bound restore",
  );
  await checkDesktop(p);
} finally {
  await browser.close();
}
