import { chromium, expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, installFakeCore, openEarlier } from "./fake";
import { topWord, wordAt } from "./readingLine";

const agent = (page: Page, script: string) => page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
const T = "[data-testid='thread']:visible";
const thread = (page: Page) => page.locator(T);
const gap = (page: Page) => thread(page).evaluate((n) => Math.round((n.scrollHeight - n.scrollTop - n.clientHeight) * 100) / 100);
const settle = (page: Page) => page.evaluate(() => new Promise<void>((d) => { let n = 0; const s = () => (++n > 8 ? d() : requestAnimationFrame(s)); s(); }));
const PAST = "past-sized";
async function openTurns(page: Page, turns: number) {
  const now = Date.now(); const items: unknown[] = []; let at = now - turns * 60_000 - 3_600_000;
  for (let turn = 1; turn <= turns; turn++) {
    const words = Array.from({ length: 450 }, (_, n) => `w${turn}x${n}`);
    items.push({ at, event: { type: "message", message: `m-${turn}`, state: "sent", error: null, text: `Question ${turn}`, images: [] } });
    items.push({ at, event: { type: "turnStarted", messages: [`m-${turn}`] } });
    items.push({ at, event: { type: "text", block: `b-${turn}`, parent: null, text: words.join(" "), done: true } });
    items.push({ at, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 1000, usage: null } });
    at += 60_000;
  }
  await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"] },
    transcripts: [{ id: PAST, modified: Math.floor(now / 1000) - 60, size: 100, title: "Question 1" }] });
  await page.addInitScript(({ project, past }) => localStorage.setItem("chord.mine", JSON.stringify({ [project]: [past] })), { project: PROJECT, past: PAST });
  await page.goto("/");
  await agent(page, `f.transcript("${PAST}", ${JSON.stringify(items)});`);
  await openEarlier(page);
  await page.getByTestId("past-session").click();
  await expect(page.getByTestId("agent-text").last()).toContainText(`w${turns}x0 `);
  await agent(page, `f.startTurn("int-1"); f.emit("int-1", { type: "text", block: "c", parent: null, done: true, text: "Before.\\n\\n\`\`\`\\n" + "wide code ".repeat(60) + "\\n" + "wide code ".repeat(60) + "\\n\`\`\`\\n\\nAfter.\\n\\n| a | b |\\n|---|---|\\n| " + "cell".repeat(80) + " | " + "cell".repeat(80) + " |\\n" });`);
  await expect(thread(page).getByText("After.")).toBeInViewport();
  await settle(page);
}

// The window goes from wide and low to narrow and tall, as when it is snapped.
for (const turns of [12, 200]) for (const by of [0, 150])
  test(`${by === 0 ? "the foot" : "a line near the foot"} stays as the window turns narrow and tall, ${turns} turns`, async ({ page }) => {
    await openTurns(page, turns);
    await agent(page, `f.emit("int-1", { type: "text", block: "big", parent: null, done: true, text: ${JSON.stringify(Array.from({ length: 2500 }, (_, i) => `w900x${i}`).join(" "))} });`);
    await page.setViewportSize({ width: 1700, height: 480 });
    await expect.poll(() => gap(page)).toBeLessThan(2);
    if (by > 0) {
      await thread(page).hover();
      await page.mouse.wheel(0, -by);
      await expect.poll(() => gap(page)).toBeGreaterThan(by - 10);
      // Later than any scroll could still be the reader's own.
      await page.waitForTimeout(1200);
    }
    const read = await topWord(page);
    await page.setViewportSize({ width: 700, height: 1050 });
    await expect.poll(() => thread(page).evaluate((el) => el.clientHeight > el.clientWidth)).toBe(true);
    if (by === 0) await expect.poll(() => gap(page)).toBeLessThan(2);
    else await expect.poll(async () => Math.abs(((await wordAt(page, read.word)) ?? Infinity) - read.at)).toBeLessThan(3);
  });

test("scroll bars that take room raise no observer errors as the pane narrows", async ({ browserName, baseURL }) => {
  test.skip(browserName !== "chromium", "Chromium alone can be started with such bars");
  const browser = await chromium.launch({ ignoreDefaultArgs: ["--hide-scrollbars"], args: ["--disable-features=OverlayScrollbar"] });
  const page = await (await browser.newContext({ viewport: { width: 1440, height: 900 }, baseURL })).newPage();
  await openTurns(page, 12);
  const errors = await page.evaluate(async () => {
    let errors = 0;
    window.addEventListener("error", (e) => { if (e.message.includes("ResizeObserver")) errors++; });
    const frame = document.querySelector<HTMLElement>("[data-testid='thread']")!.parentElement!;
    const full = frame.getBoundingClientRect().width;
    for (let by = 0; by < 200; by += 4) {
      frame.style.width = `${full - by}px`;
      await new Promise(requestAnimationFrame);
    }
    return errors;
  });
  await browser.close();
  expect(errors).toBe(0);
});
