import { expect, test } from "@playwright/test";
import type { ReadHistory } from "../../src/historyParts";
import { NOW, STUDIO, machine, session } from "../lists";
import { heard, installFakePhone, setConversation, tellAgain, tellGate } from "./fake";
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

const pageOf = (start: number, end: number, scope: string): ReadHistory => {
  const items = history().items.slice(4 * start, 4 * end).map(item => ({ ...item, scope }));
  return { items, cut: false, part: { head: "d", before: false, after: false, missing: false,
    shortened: false, ids: items.map((_, n) => scope + (4 * start + n)) } };
};

for (const confirmed of [true, false]) test(confirmed
  ? "paging past empty and deleted conversations keeps the earlier answer"
  : "paging past a read error shows older answers and offers a retry after catch-up", async ({ page }) => {
  const turn = (n: number) => {
    const read = pageOf(n, n + 1, n === 0 ? "a" : n === 1 ? "b" : "d");
    for (const { event } of read.items) {
      if (event.type === "message") event.text = `Question ${n}`;
      if (event.type === "text") event.text = `Answer ${n}`;
    }
    return read;
  };
  const tail = turn(2);
  tail.part!.before = true;
  await installFakePhone(page, { sessions: list(), conversations: { parts: { history: tail, snapshot: null } } });
  await page.goto("/");
  await page.locator('[data-testid="session-row"][data-token="parts"]').click();
  const earlier = page.getByTestId("show-earlier-messages");
  await expect(earlier).toBeVisible();
  const first = turn(0);
  const chain = ["d", "gone", "b", "a"];
  if (confirmed) first.part!.chain = chain;
  await setConversation(page, "parts", { history: first, snapshot: null });
  await earlier.click();
  const answer = page.getByText("Answer 0");
  await expect(answer).toBeInViewport();
  const delta = turn(3);
  delta.part!.chain = chain;
  await setConversation(page, "parts", { history: delta, snapshot: null });
  await tellAgain(page);
  await expect(page.getByText("Answer 3")).toBeInViewport();
  // Paging keeps the reader on the anchored row until they return to the foot.
  await expect(answer).toBeInViewport();
  await page.getByTestId("jump-latest").click();
  const atFoot = turn(4);
  atFoot.part!.chain = chain;
  await setConversation(page, "parts", { history: atFoot, snapshot: null });
  await tellAgain(page);
  await expect(page.getByText("Answer 4")).toBeInViewport();
  if (confirmed) {
    await expect(answer).toBeVisible();
    await expect(earlier).toHaveCount(0);
  } else {
    await expect(answer).toHaveCount(0);
    await expect(earlier).toBeVisible();
    const recovered = turn(1);
    recovered.part!.chain = ["d", "gone", "b"];
    recovered.part!.before = true;
    await setConversation(page, "parts", { history: recovered, snapshot: null });
    await earlier.click();
    await expect(page.getByText("Answer 1")).toBeInViewport();
  }
});

for (const reading of ["foot", "newer", "older", "older side through unlock"] as const) test(`a repaired gap waits for a safe cut, reading at the ${reading}`, async ({ page }) => {
  const locking = reading === "older side through unlock";
  const readingOlder = reading === "older" || locking;
  const saved = pageOf(0, 10, "a");
  const d = pageOf(30, readingOlder ? 40 : 80, "d");
  saved.items.push(...d.items);
  saved.part!.ids.push(...d.part!.ids);
  await installFakePhone(page, { sessions: list(), conversations: { parts: { history: saved, snapshot: null } } });
  await page.goto("/");
  await page.locator('[data-testid="session-row"][data-token="parts"]').click();
  const thread = page.getByTestId("thread");
  const earlier = page.getByTestId("show-earlier-messages");
  const answer = (n: number) => page.getByText("Answer " + n + ":", { exact: false });
  await expect(answer(readingOlder ? 39 : 79)).toBeInViewport();
  const delta = pageOf(0, 0, "d");
  delta.part!.chain = ["d", "c", "b", "a"];
  if (readingOlder) {
    await answer(4).evaluate(el => {
      el.closest('[data-testid="thread"]')!.dispatchEvent(new WheelEvent("wheel"));
      el.scrollIntoView({ block: "center" });
    });
    await expect(answer(4)).toBeInViewport();
    const y = (await answer(4).boundingBox())!.y;
    if (locking) {
      await tellGate(page, { state: "locked", ask: false });
      await expect(page.getByTestId("locked")).toBeVisible();
    }
    const appended = pageOf(40, 41, "d");
    appended.part!.chain = delta.part!.chain;
    await setConversation(page, "parts", { snapshot: null, history: appended });
    await tellAgain(page);
    if (locking) await tellGate(page, { state: "open", ask: false });
    await expect(answer(40)).toHaveCount(1);
    await expect(earlier).toHaveCount(0);
    await expect.poll(async () => Math.abs(((await answer(4).boundingBox())?.y ?? Infinity) - y)).toBeLessThan(3);
    await page.getByTestId("jump-latest").click();
    await expect(answer(40)).toBeInViewport();
  }
  if (reading === "newer") {
    // Scrolled up, but still on the side that a cut keeps.
    for (let i = 0; i < 60 && !(await answer(70).isVisible()); i++) {
      await thread.evaluate(el => { el.dispatchEvent(new WheelEvent("wheel")); el.scrollTop -= 300; });
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(resolve)));
    }
    await answer(70).evaluate(el => {
      el.closest('[data-testid="thread"]')!.dispatchEvent(new WheelEvent("wheel"));
      el.scrollIntoView({ block: "center" });
    });
    await expect(answer(70)).toBeInViewport();
    const y = (await answer(70).boundingBox())!.y;
    const appended = pageOf(0, 0, "d");
    appended.part!.chain = delta.part!.chain;
    await setConversation(page, "parts", { snapshot: null, history: appended });
    const reads = async () => (await heard(page)).calls.filter(c => c.method === "integrated_history").length;
    const count = await reads();
    await tellAgain(page);
    await expect.poll(reads).toBeGreaterThan(count);
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    await expect(answer(70)).toBeInViewport();
    expect(Math.abs((await answer(70).boundingBox())!.y - y)).toBeLessThan(3);
    await expect(earlier).toHaveCount(0);
    await page.getByTestId("jump-latest").click();
    await expect(answer(79)).toBeInViewport();
  }
  const last = answer(readingOlder ? 40 : 79);
  // Latest scrolls smoothly. The last row enters the viewport before it stops.
  await expect.poll(() => thread.evaluate(el => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(3);
  const y = (await last.boundingBox())!.y;
  await setConversation(page, "parts", { snapshot: null, history: delta });
  await tellAgain(page);
  await expect(earlier).toHaveCount(1);
  await expect.poll(async () => Math.abs((await last.boundingBox())!.y - y)).toBeLessThan(3);
  await expect.poll(() => thread.evaluate(el => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(3);
  expect((await heard(page)).calls.filter(c => c.method === "integrated_history")).toHaveLength(reading === "foot" ? 2 : 3);
});
