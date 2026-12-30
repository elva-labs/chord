import { expect, test, type Page } from "@playwright/test";
import { topWord, wordAt } from "../../../tests/e2e/readingLine";
import { relaySnapshot, said } from "../conversations";
import type { IntegratedHistory } from "../../src/core";
import { NOW, STUDIO, machine, session } from "../lists";
import { installFakePhone } from "./fake";

// Turned back to portrait the view grows taller before the text wraps, and
// the browser scrolls it back at the old width.
const thread = (page: Page) => page.getByTestId("thread");
const gap = (page: Page) => thread(page).evaluate((node) => node.scrollHeight - node.scrollTop - node.clientHeight);

async function open(page: Page, turns: number) {
  const items: IntegratedHistory["items"] = [];
  let at = NOW - turns * 60_000;
  for (let turn = 0; turn < turns; turn += 1) {
    const text = Array.from({ length: turn < turns - 6 ? 20 : 600 }, (_, n) => `w${turn}x${n}`).join(" ");
    items.push({ at: (at += 1000), event: said(`m${turn}`, `Question ${turn}`) });
    items.push({ at: (at += 1000), event: { type: "turnStarted", messages: [`m${turn}`] }, model: "opus" });
    items.push({ at: (at += 1000), event: { type: "text", block: `a${turn}`, parent: null, text, done: true } });
    items.push({ at: (at += 1000), event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 20_000, usage: null } });
  }
  await installFakePhone(page, {
    sessions: { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")], sessions: [session("long", "Conversation", { harness: "claude-code", running: true })] },
    conversations: { long: { snapshot: relaySnapshot(), history: { items, cut: false } } },
  });
  await page.goto("/");
  await page.locator('[data-testid="session-row"][data-token="long"]').click();
  await expect(thread(page)).toContainText(`w${turns - 1}x599`);
  await expect.poll(() => gap(page)).toBeLessThan(2);
}

async function turn(page: Page) {
  const { width, height } = page.viewportSize()!;
  await page.setViewportSize({ width: height, height: width });
  await expect.poll(() => thread(page).evaluate((el) => el.clientWidth > el.clientHeight)).toBe(height > width);
}

for (const turns of [12, 200]) {
  test(`turning the phone twice at the foot stays there, ${turns} turns`, async ({ page }) => {
    await open(page, turns);
    await turn(page);
    await turn(page);
    await expect.poll(() => gap(page)).toBeLessThan(2);
  });

  test(`turning the phone twice a little above the foot keeps the line, ${turns} turns`, async ({ page }) => {
    await open(page, turns);
    await thread(page).evaluate((el) => {
      for (const y of [200, 320]) {
        const event = new Event(y === 200 ? "touchstart" : "touchmove", { bubbles: true });
        Object.defineProperty(event, "touches", { value: [{ clientX: 100, clientY: y }] });
        el.dispatchEvent(event);
      }
      el.scrollTop -= 120;
    });
    // Later than any scroll could still be the reader's own.
    await page.waitForTimeout(1200);
    expect(await gap(page)).toBeGreaterThan(100);
    const read = await topWord(page);
    await turn(page);
    await turn(page);
    await expect.poll(async () => Math.abs(((await wordAt(page, read.word)) ?? Infinity) - read.at)).toBeLessThan(3);
  });
}
