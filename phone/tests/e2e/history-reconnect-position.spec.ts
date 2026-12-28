import { expect, test } from "@playwright/test";
import type { ReadHistory } from "../../src/historyParts";
import { NOW, STUDIO, machine, session } from "../lists";
import { heard, installFakePhone, setConversation, tellAgain } from "./fake";
import type { SessionsList } from "../../src/phone";
const list = (): SessionsList => ({ inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio", {})], sessions: [session("parts", "Read a long conversation", { projectName: "chord", harness: "claude-code", running: false })] });
function history(): ReadHistory {
  const items: ReadHistory["items"] = [];
  for (let i = 0; i < 80; i++) items.push(
    { at: NOW - 800000 + i * 5000, event: { type: "message", message: `m${i}`, state: "sent", error: null, text: `Question ${i}: How does it reach the phone? ${"More words. ".repeat(i % 5 * 8)}`, images: [] } },
    { at: NOW - 799999 + i * 5000, event: { type: "turnStarted", messages: [`m${i}`] } },
    { at: NOW - 799998 + i * 5000, event: { type: "text", block: `b${i}`, parent: null, text: `Answer ${i}: The computer reads it. ${"And says more. ".repeat(i % 7 * 10)}`, done: true } },
    { at: NOW - 799997 + i * 5000, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 2000, usage: null } },
  );
  return { items, cut: false };
}
for (const partItems of [undefined, 16]) test(`the text read stays put through a read after a drop, ${partItems ? "in parts" : "whole"}`, async ({ page }) => {
  await installFakePhone(page, { sessions: list(), conversations: { parts: { history: history(), snapshot: null, partItems } } });
  await page.goto("/"); await page.locator('[data-testid="session-row"][data-token="parts"]').click();
  await expect(page.getByText("Answer 79:", { exact: false })).toBeVisible();
  const thread = page.getByTestId("thread");
  const reads = async () => (await heard(page)).calls.filter((c) => c.method === "integrated_history").length;
  if (partItems) for (let n = 2; n <= 3; n++) {
    await thread.evaluate((el) => { el.scrollTop = 120; });
    await expect.poll(reads).toBe(n);
    await expect(page.getByTestId("show-earlier-messages")).toBeEnabled();
  }
  const anchor = page.getByTestId("user-message").filter({ hasText: "Question 73:" });
  if (!partItems) for (let i = 0; i < 60 && !(await anchor.isVisible()); i++) { await thread.evaluate((el) => { el.dispatchEvent(new WheelEvent("wheel")); el.scrollTop -= 300; }); await page.evaluate(() => new Promise(resolve => requestAnimationFrame(resolve))); }
  await anchor.evaluate((el) => { el.closest('[data-testid="thread"]')!.dispatchEvent(new WheelEvent("wheel")); el.scrollIntoView({ block: "center" }); });
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  const before = (await anchor.boundingBox())!.y; const count = await reads();
  await tellAgain(page);
  await expect.poll(reads).toBeGreaterThan(count);
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  const box = await anchor.boundingBox();
  console.log(partItems ?? "whole", "before", before, "after", box?.y, "reads", count, await reads());
  expect(box).not.toBeNull();
  expect(Math.abs(box!.y - before)).toBeLessThan(3);
});

for (const anchor of [1, 10]) test(`repair inserts B without moving question ${anchor}`, async ({ page }) => {
  const pageOf = (start: number, end: number, scope: string): ReadHistory => {
    const items = history().items.slice(4 * start, 4 * end).map(item => ({ ...item, scope }));
    return { items, cut: false, part: { head: "c", before: start > 0, after: false, missing: false,
      shortened: false, ids: items.map((_, n) => scope + n), start: scope + "0" } };
  };
  const saved = pageOf(0, 3, "a");
  const c = pageOf(5, 14, "c");
  saved.items.push(...c.items);
  saved.part!.ids.push(...c.part!.ids);
  await installFakePhone(page, { sessions: list(), conversations: { parts: { history: saved, snapshot: null } } });
  await page.goto("/");
  await page.locator('[data-testid="session-row"][data-token="parts"]').click();
  const question = (n: number) => page.getByTestId("user-message").filter({ hasText: "Question " + n + ":" });
  await expect(question(13)).toBeVisible();
  await question(anchor).evaluate(el => {
    el.closest('[data-testid="thread"]')!.dispatchEvent(new WheelEvent("wheel"));
    el.scrollIntoView({ block: "center" });
  });
  await expect(question(anchor)).toBeInViewport();
  const y = (await question(anchor).boundingBox())!.y;
  const delta = pageOf(0, 0, "c");
  delta.part!.chain = ["c", "b", "a"];
  const last = pageOf(4, 5, "b");
  last.part!.ids = last.items.map((_, n) => "b" + (n + 4));
  await setConversation(page, "parts", { snapshot: null, history: delta, beforePages: { c0: last, b4: pageOf(3, 4, "b") } });
  await tellAgain(page);
  await expect(question(3)).toHaveCount(1);
  await expect.poll(async () => Math.abs((await question(anchor).boundingBox())!.y - y)).toBeLessThan(3);
  await expect(page.getByTestId("user-message")).toHaveText(Array.from({ length: 14 }, (_, n) => new RegExp("Question " + n + ":")));
});
