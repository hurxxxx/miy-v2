import assert from "node:assert/strict";
import { join } from "node:path";
import { readFile } from "node:fs/promises";

const output = process.env.MIY_CODEX_TEST_SCREENSHOTS;
const button = (el, name) => el.getByRole("button", { name, exact: true });
async function shot(page, name) {
  if (!output) return;
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({ path: join(output, name + ".png"), animations: "disabled" });
}

export async function checkDesktop(p) {
  const errors = [];
  const httpErrors = [];
  p.on("response", (response) => {
    const path = new URL(response.url()).pathname;
    if (response.status() >= 400 && !(path === "/site-brand.json" && response.status() === 404))
      httpErrors.push([path.startsWith("/api/") ? path.split("/").slice(0, 3).join("/") : "asset", response.status()]);
  });
  p.on("pageerror", (error) => errors.push(error.message));
  p.setDefaultTimeout(8000);
  const thread = p.locator('[data-turn="A"]');
  const drawer = p.getByRole("complementary", { name: "파일 작업공간" });
  const prompt = p.getByRole("textbox", { name: "Codex에게 보낼 메시지" });
  const file = (name) => button(thread, name).click();
  const click = (name) => button(drawer, name).click();
  const close = () => click("닫기");
  const page = drawer.locator('canvas[aria-label="문서 페이지"][aria-busy=false]');
  const ready = async () => {
    await page.waitFor({ timeout: 80000 });
    assert.ok(await page.evaluate((el) => el.width > 300 && el.height > 180));
  };
  const stage = drawer.locator(".artifact-stage");
  const reset = async () => {
    await p.reload();
    await thread.waitFor();
    assert.equal(await drawer.count(), 0);
    await prompt.fill("");
  };
  try {
    await p.setViewportSize({ width: 1440, height: 900 });
    await reset();
    await file("발표 자료");
    await ready();
    await drawer.getByText("/ 3장", { exact: true }).waitFor();
    assert.equal(await drawer.locator(".page-strip button").count(), 3);
    await drawer.getByText("발표자 노트").click();
    await drawer.getByText("현황과 목표를 설명합니다.").waitFor();
    await shot(p, "slides");
    await click("슬라이드 2");
    const number = drawer.getByLabel("슬라이드 번호");
    await drawer.getByText("수치를 확인하고 다음 단계로 이동합니다.").waitFor();
    assert.equal(await number.inputValue(), "2");
    await click("확대");
    await button(drawer, "125%").waitFor();
    await click("발표 모드");
    await p.keyboard.press("End");
    await p.waitForFunction(() => document.querySelector(".document-controls input")?.value === "3");
    await ready();
    const bounds = await page.boundingBox();
    assert.ok(bounds.width > 1000 && bounds.height <= 900);
    await shot(p, "present");
    await p.keyboard.press("Escape");
    await button(drawer, "발표 모드").waitFor();
    await number.fill("1");
    await number.press("Enter");
    await drawer.getByText("현황과 목표를 설명합니다.").waitFor();
    await click("문서에서 찾기");
    await drawer.getByRole("searchbox").fill("Next");
    await drawer.getByText("1개 찾음").waitFor();
    await button(drawer.locator(".pdf-search"), "슬라이드 3").click();
    await click("주석");
    const rect = await drawer.getByLabel("주석 위치 선택").boundingBox();
    const point = (x, y) => p.mouse.move(rect.x + x * rect.width, rect.y + y * rect.height);
    await point(0.15, 0.2);
    await p.mouse.down();
    await point(0.45, 0.43);
    await p.mouse.up();
    await drawer.locator(".artifact-comment textarea").fill("여기에 기간을 추가해 주세요.");
    await click("대화 입력에 추가");
    assert.match(await prompt.inputValue(), /brief\.pptx \(슬라이드 3 · 가로 .*너비 .*기간을/s);
    await prompt.fill("");
    const downloaded = p.waitForEvent("download");
    await drawer.getByRole("link", { name: "원본 다운로드" }).click();
    assert.equal((await downloaded).suggestedFilename(), "brief.pptx");
    await close();
    console.log(
      "PASS real PPTX, thumbnails, zoom, notes, presenting, page search, annotated region into draft and download",
    );
    await file("요약 문서");
    await ready();
    await drawer.getByText("/ 2쪽", { exact: true }).waitFor();
    await click("다음");
    await ready();
    assert.equal(await drawer.getByLabel("페이지 번호").inputValue(), "2");
    await close();
    console.log("PASS real DOCX navigation in PDF viewer");

    await file("지역별 실적");
    await button(drawer, "분기 실적").waitFor();
    assert.equal(await drawer.getByText("비공개").count(), 0);
    await click("다음 목표");
    await click("D2 310");
    await drawer.locator(".cell-value").filter({ hasText: "=B2+C2" }).waitFor();
    await click("분기 실적");
    await click("1분기");
    assert.equal(await drawer.locator("tbody th").first().innerText(), "6");
    const filter = drawer.getByRole("searchbox");
    await filter.fill("서울");
    assert.equal(await drawer.locator("tbody tr").count(), 1);
    const csv = p.waitForEvent("download");
    await click("CSV");
    const body = await readFile(await (await csv).path(), "utf8");
    assert.ok(body.includes("서울") && !body.includes("인천"));
    await filter.fill("");
    await click("차트");
    await drawer.getByLabel("차트 종류").selectOption("line");
    await drawer.locator(".data-chart circle").first().click();
    await drawer.locator(".cell-value strong").waitFor();
    await shot(p, "chart");
    await drawer.getByLabel("차트 종류").selectOption("scatter");
    assert.equal(await drawer.locator(".data-chart circle").count(), 5);
    await drawer.getByLabel("차트 종류").selectOption("pie");
    await drawer.locator(".data-chart path[fill]").first().hover();
    assert.match(await drawer.locator(".data-chart p").innerText(), / · /);
    await click("이미지 보기");
    await drawer.locator(".data-chart img").waitFor();
    const exported = p.waitForEvent("download");
    await click("PNG");
    const header = (await readFile(await (await exported).path())).subarray(1, 4);
    assert.equal(header.toString(), "PNG");
    await click("대화형 차트");
    await drawer.locator(".data-chart > svg").waitFor();
    console.log("PASS pie, scatter, hover values, static chart, PNG image download and interactive chart");

    await click("인쇄 보기");
    await ready();
    await click("시트 보기");
    await click("D2 310");
    await shot(p, "grid");
    await close();
    console.log("PASS real XLSX sheets, values, formulas, filtering, sorting, chart selection, CSV export, PDF print view");

    await file("표·차트 열기");
    await click("B2 300");
    await click("차트");
    await drawer.locator(".data-chart rect").first().click();
    await close();
    await button(p.locator('[data-turn="V1"]'), "기록").click();
    await button(drawer, "B2 1").waitFor();
    await drawer.getByLabel("이 대화의 파일 버전").selectOption("0");
    await button(drawer, "B2 2").waitFor();
    const exportReview = p.waitForEvent("download");
    await click("CSV");
    const neutralized = await readFile(await (await exportReview).path(), "utf8");
    assert.ok(neutralized.includes("'=1+1") && neutralized.includes("'  +4"));
    await click("파일 목록");
    await drawer.getByRole("button", { name: /대화 파일/ }).click();
    assert.equal(await drawer.locator(".output-list li").filter({ hasText: "review.csv" }).count(), 2);
    await close();
    console.log("PASS Markdown table to chart, immutable CSV versions and formula-safe export");

    const formula = thread.locator(".katex");
    await formula.waitFor();
    assert.equal(await formula.locator("annotation").textContent(), "r = \\frac{b-a}{a}");
    const links = thread.locator(".answer-links");
    await links.locator("summary").click();
    assert.equal(await links.getByRole("link").count(), 2);
    for (const href of ["https://example.invalid/summary", "https://example.invalid/data"]) {
      assert.equal(await links.locator('a[href="' + href + '"]').getAttribute("rel"), "noreferrer noopener");
    }
    console.log("PASS answer links, web-search sources and local math formatting");
    const source = drawer.getByRole("textbox", { name: "파일 소스" });
    for (const language of ["mermaid", "vega-lite", "vega", "python", "tsx"]) {
      await thread.locator('[data-code-source="' + language + '"]').click();
      await source.waitFor();
      assert.equal(await drawer.locator("iframe").count(), 0);
      assert.equal(await button(drawer, "미리보기").count(), 0);
      assert.equal(await button(drawer, "Python 실행").count(), 0);
      if (language === "python") assert.match(await source.textContent(), /print/);
      if (language === "tsx") {
        await source.fill("export default function Score() {return <div>시안 수정</div>;}");
        await source.press("Control+s");
        await drawer.getByLabel("생성 파일 이름").fill("review.tsx");
        await click("사본 저장");
        await drawer.getByText("test · 생성 파일/review.tsx", { exact: true }).waitFor();
        await source.waitFor();
        assert.match(await source.textContent(), /시안 수정/);
        assert.equal(await drawer.locator("iframe").count(), 0);
      }
      await close();
    }
    console.log("PASS TSX, Python, Mermaid and Vega stay source-only, edited TSX saved as copy");
    await thread.locator('[data-html-preview="svg"]').click();
    await drawer.getByRole("img").waitFor();
    assert.equal(
      await drawer.getByRole("img").evaluate(async (node) => {
        await node.decode();
        const canvas = document.createElement("canvas");
        const ctx = canvas.getContext("2d");
        ctx.drawImage(node, 0, 0);
        return ctx.getImageData(100, 50, 1, 1).data[1];
      }),
      128,
    );
    await close();
    await file("답변 캔버스");
    await drawer.getByRole("heading", { name: "분기별 검토 자료" }).waitFor();
    await click("소스 보기");
    await source.waitFor();
    await close();
    await file("답변 캔버스");
    await source.waitFor();
    await click("미리보기");
    await close();
    console.log("PASS static SVG rasterization, Markdown mode memory");

    await file("답변 캔버스");
    await click("문서 편집");
    await source.waitFor();
    await source.fill("검토 중인 초안");
    await source.press("Control+a");
    await click("굵게");
    const strong = drawer.locator(".canvas-writing strong").filter({ hasText: "검토 중인 초안" });
    await strong.waitFor();
    assert.equal(await strong.innerText(), "검토 중인 초안");
    await click("실행 취소");
    await strong.waitFor({ state: "detached" });
    await click("다시 실행");
    await strong.waitFor();
    await shot(p, "writing");
    const copyDownload = p.waitForEvent("download");
    await click("편집본 다운로드");
    const download = await copyDownload;
    assert.equal(await readFile(await download.path(), "utf8"), "**검토 중인 초안**");
    const draftUpload = p.waitForResponse((r) => r.request().method() === "PUT" && r.url().includes("/api/references/"));
    const sentMessages = [];
    const watchSend = (request) => {
      if (request.url().endsWith("/api/send")) sentMessages.push(request.method());
    };
    p.on("request", watchSend);
    await click("편집본 첨부");
    const uploadedCopy = await draftUpload;
    assert.equal(uploadedCopy.status(), 200);
    assert.equal(uploadedCopy.request().postDataBuffer().toString("utf8"), "**검토 중인 초안**");
    const remove = p.getByTitle("첨부 해제").filter({ hasText: "편집본-Codex 답변.md" });
    await remove.waitFor();
    await source.press("Control+a");
    await click("수정 요청");
    await drawer.locator(".artifact-comment textarea").fill("고객에게 보낼 문장으로 바꿔줘");
    await click("대화 입력에 추가");
    assert.match(await prompt.inputValue(), /1행 · \*\*검토 중인 초안\*\*.*고객에게/s);
    assert.deepEqual(sentMessages, []);
    p.off("request", watchSend);
    await remove.click();
    await prompt.fill("");
    console.log("PASS upload a snapshot of edits and quote selected lines for review without a send");
    p.once("dialog", (dialog) => dialog.accept());
    await close();
    await file("답변 캔버스");
    await source.waitFor();
    assert.equal(await source.innerText(), "**검토 중인 초안**");
    p.once("dialog", (dialog) => dialog.accept());
    await click("초안 버리기");
    await drawer.getByRole("heading", { name: "분기별 검토 자료" }).waitFor();
    await close();
    console.log(
      "PASS answer editor, formatted Markdown, undo/redo, download edited copy, restore draft and return to original",
    );

    await thread
      .getByRole("heading")
      .first()
      .evaluate((el) => {
        el.scrollIntoView({ block: "center" });
      });
    await p.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    await thread
      .getByRole("heading")
      .first()
      .evaluate((el) => {
        getSelection().selectAllChildren(el);
      });
    await button(p, "대화에 인용").click();
    assert.match(await prompt.inputValue(), /> 분기별 검토 자료/);
    await prompt.fill("");
    await p.keyboard.press("Control+f");
    const modal = p.getByRole("dialog");
    await modal.getByRole("combobox").fill("증가율");
    assert.equal(await modal.getByRole("option").count(), 1);
    await p.keyboard.press("Enter");
    await thread.locator(".found-message").waitFor();
    await p.keyboard.press("Control+k");
    await modal.getByRole("combobox").fill("키보드");
    await p.keyboard.press("Enter");
    await modal.getByText("편집 중인 파일 저장").waitFor();
    await p.keyboard.press("Escape");
    await button(p, "사이드바 접기").click();
    assert.equal(await p.locator(".sidebar").isVisible(), false);
    await p.keyboard.press("Control+b");
    await p.locator(".sidebar").waitFor();
    const pin = p.locator(".pin-chat").first();
    await pin.click();
    await p.reload();
    await p.locator(".pin-chat.pinned").first().waitFor();
    await p.locator(".pin-chat.pinned").first().click();
    await p.keyboard.press("Control+,");
    const auto = modal.getByRole("checkbox", { name: /결과 파일 자동/ });
    assert.equal(await auto.isChecked(), false);
    await auto.check();
    assert.equal(await modal.getByLabel("알림을 받을 때").inputValue(), "never");
    await shot(p, "preferences");
    await p.reload();
    await button(p, "콘솔 설정").click();
    assert.equal(await auto.isChecked(), true);
    await p.keyboard.press("Escape");
    console.log(
      "PASS selection quote, find, command palette, sidebar and pinned chat, opt-in notification and preview settings",
    );

    await prompt.press("ArrowUp");
    assert.equal(await prompt.inputValue(), "결과 확인");
    await prompt.fill("");
    const uploaded = p.waitForResponse((r) => r.request().method() === "PUT" && r.url().includes("/api/references/"));
    await prompt.evaluate((el) => {
      const data = new DataTransfer();
      const image = atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+X9ZkAAAAASUVORK5CYII=");
      data.items.add(new File([Uint8Array.from(image, (c) => c.charCodeAt(0))], "capture.png", { type: "image/png" }));
      el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
    });
    assert.equal((await uploaded).status(), 200);
    await p.getByTitle("첨부 해제").filter({ hasText: "capture.png" }).click();
    let reads = 0;
    const retryOnce = (route) => (++reads === 1 ? route.abort("failed") : route.continue());
    await p.route("**/api/fileList", retryOnce);
    await p.keyboard.press("Control+Shift+e");
    const search = drawer.getByLabel("파일 이름 필터");
    await search.fill("brief");
    await button(drawer, "brief.pptx").waitFor();
    await p.unroute("**/api/fileList", retryOnce);
    assert.equal(reads, 2);
    console.log("PASS one retry after an interrupted directory read");
    assert.equal(await drawer.locator(".artifact-list li").count(), 1);
    await close();
    console.log("PASS last prompt recall, pasted screenshot attaches through gateway, and file filter");

    // Exercise the same event cursor and UI with deterministic completions.
    // No provider account, live model run, platform write or real OS notification.
    const threadId = process.env.TEST_THREAD;
    const book = { name: "regions.xlsx", path: "/work/app/regions.xlsx" };
    const html = { name: "index.html", path: "/work/app/index.html" };
    let id = 1;
    const done = (file) => {
      const turn = "batch-" + id;
      return [
        { id: id++, kind: "assistant", turn, body: { phase: "final_answer", text: "결과 " + turn, files: [file] } },
        { id: id++, kind: "turn", turn, body: { status: "completed", files: [file] } },
      ];
    };
    const initial = done(book);
    const waiting = [];
    await p.route("**/api/events", (route) => {
      const data = route.request().postDataJSON();
      if (data.wait) {
        waiting.push(route);
        return;
      }
      return route.fulfill({
        json: { events: initial, status: "idle", viewing: threadId, thread: threadId, version: "0", more: false },
      });
    });
    await p.addInitScript(() => {
      window.browserAlerts = [];
      window.asked = 0;
      window.Notification = class {
        static permission = "default";
        static async requestPermission() {
          window.asked++;
          return (this.permission = "granted");
        }
        constructor(title, options) {
          window.browserAlerts.push([title, options.body]);
        }
        close() {}
      };
    });
    const next = async (events, info = {}) => {
      const start = Date.now();
      while (!waiting.length && Date.now() - start < 4500) await new Promise((r) => setTimeout(r, 30));
      assert.ok(waiting.length, "poll did not resume");
      const poll = p.waitForRequest((r) => r.url().endsWith("/api/events") && r.postDataJSON().wait);
      await waiting.shift().fulfill({
        json: { events, status: "idle", viewing: threadId, thread: threadId, version: String(id), more: false, ...info },
      });
      await poll;
    };
    await p.reload();
    await p.getByText("결과 batch-1").waitFor();
    assert.equal(await p.locator(".result-card").count(), 1);
    assert.equal(await drawer.count(), 0);
    assert.equal(await p.evaluate(() => window.asked), 0);
    await button(p, "콘솔 설정").click();
    await modal.getByLabel("알림을 받을 때").selectOption("always");
    await modal.getByText("작업 완료", { exact: true }).waitFor();
    await p.keyboard.press("Escape");
    await next([], {
      status: "waiting",
      approval: { key: "a", kind: "command", decisions: ["decline"], reason: "private test text" },
    });
    await p.getByRole("alertdialog").waitFor();
    await p.keyboard.press("Control+Alt+u");
    await modal.getByText("응답 대기").waitFor();
    await p.keyboard.press("Escape");
    const question = { key: "b", blocking: true, questions: [{ id: "q", question: "private test question" }] };
    await next([], { status: "waiting", questions: [question] });
    await p.locator(".plan-question").waitFor();
    await next([], { status: "waiting", questions: [question] });
    await next(done(book));
    await button(drawer, "분기 실적").waitFor();
    const alerts = await p.evaluate(() => window.browserAlerts);
    assert.equal(alerts.length, 3);
    assert.ok(!JSON.stringify(alerts).includes("private"));
    await close();
    await next(done(html));
    await p.getByText("결과 batch-5").waitFor();
    assert.equal(await drawer.count(), 0);
    await next(done({ ...html, name: "book.xlsx" }));
    await p.getByText("결과 batch-7").waitFor();
    assert.equal(await drawer.count(), 0);
    await button(p, "콘솔 설정").click();
    await auto.uncheck();
    await modal.getByLabel("알림을 받을 때").selectOption("never");
    await p.keyboard.press("Escape");
    await next(done(book));
    await p.getByText("결과 batch-9").waitFor();
    assert.equal(await drawer.count(), 0);
    assert.equal(await p.evaluate(() => window.browserAlerts.length), 5);
    console.log(
      "PASS controlled event feed and notification API, activity queue, one alert per request, automatic file preview opt-out, no script auto-open",
    );
    assert.deepEqual(errors, []);
    assert.deepEqual(httpErrors, []);
  } catch (e) {
    await shot(p, "failed");
    throw e;
  }
}
