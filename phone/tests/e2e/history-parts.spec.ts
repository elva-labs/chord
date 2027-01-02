import { expect, test } from "@playwright/test";
import { GOING_ON_HEAD, GOING_ON_END } from "../../../src/lib/instructions";
import type { ReadHistory } from "../../src/historyParts";
import { NOW, STUDIO, machine, session } from "../lists";
import { heard, installFakePhone, tellEvent } from "./fake";
import type { SessionsList } from "../../src/phone";

const list = (away = false): SessionsList => ({ inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio", away ? { state: "asleep", follows: "away" } : {})], sessions: [session("parts", "Read a long conversation", { projectName: "chord", harness: "claude-code", running: false, ...(away ? { held: false, live: false } : {}) })] });
function history(): ReadHistory {
  const items: ReadHistory["items"] = [];
  for (let i = 0; i < 80; i++) items.push(
    { at: NOW - 800000 + i * 5000, event: { type: "message", message: `m${i}`, state: "sent", error: null, text: `Question ${i}: How does the conversation reach the phone?`, images: [] } },
    { at: NOW - 799999 + i * 5000, event: { type: "turnStarted", messages: [`m${i}`] } },
    { at: NOW - 799998 + i * 5000, event: { type: "text", block: `b${i}`, parent: null, text: `Answer ${i}: The computer reads the conversation and sends the part requested. Earlier messages stay available above this turn.`, done: true } },
    { at: NOW - 799997 + i * 5000, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 2000, usage: null } },
  );
  return { items, cut: false };
}
for (const scheme of ["light", "dark"] as const) {
  test(`offline last read uses the existing conversation card, ${scheme}`, async ({ page }) => {
    await page.clock.install({ time: NOW });
    await page.emulateMedia({ colorScheme: scheme });
    const whole = history(); const cached: ReadHistory = { items: whole.items.slice(-16), cut: true, part: { ids: whole.items.slice(-16).map((_,i) => `item-${304+i}`), before: true, after: false, missing: false, shortened: false } };
    await installFakePhone(page, { sessions: list(true), histories: { [`${STUDIO}/parts`]: cached }, conversations: { parts: { history: whole, snapshot: null, partItems: 16 } } });
    await page.goto("/"); await page.locator('[data-testid="session-row"][data-token="parts"]').click();
    await expect(page.getByText("Answer 79:", { exact: false })).toBeVisible();
    await expect(page.getByTestId("conversation-stalled")).toHaveText("studio is away. The conversation goes on when it is back.");
    await expect(page.getByTestId("conversation-failed")).toHaveCount(0);
    expect((await heard(page)).calls.filter(c => c.method === "integrated_history")).toHaveLength(0);
    await expect.poll(async () => { const card = await page.getByTestId("conversation-card").boundingBox(); return card?.width ?? 0; }).toBeGreaterThan(380);
    if (process.env.SHOTS) { await page.evaluate(() => document.fonts.ready); await page.screenshot({ scale: "css", path: `${process.env.SHOTS}/last-read-${scheme}.png` }); }
  });

  test(`earlier turns keep the visible message in place, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await installFakePhone(page, { sessions: list(), conversations: { parts: { history: history(), snapshot: null, partItems: 16 } } });
    await page.goto("/"); await page.locator('[data-testid="session-row"][data-token="parts"]').click();
    await expect(page.getByText("Answer 79:", { exact: false })).toBeVisible();
    const thread = page.getByTestId("thread");
    // Keep an entry just inside the view while the next part is in flight.
    await page.evaluate(() => {
      const phone = window.__CHORD_PHONE__!; const call = phone.conversationCall;
      let release!: () => void;
      phone.conversationCall = async (...args) => {
        if (args[2] === "integrated_history" && (args[3]?.part as { before?: string })?.before) await new Promise<void>(done => { release = done; });
        return call(...args);
      };
      (window as unknown as { release: () => void }).release = () => release();
    });
    await thread.evaluate(el => { el.scrollTop = 100; });
    await expect(page.getByTestId("show-earlier-messages")).toBeDisabled();
    await thread.evaluate(el => { el.scrollTop = 150; });
    const anchor = page.getByTestId("user-message").filter({ hasText: "Question 76:" });
    const before = (await anchor.boundingBox())!.y;
    await page.evaluate(() => (window as unknown as { release: () => void }).release());
    await expect(page.getByTestId("show-earlier-messages")).toBeEnabled();
    await expect.poll(async () => Math.abs((await anchor.boundingBox())!.y - before)).toBeLessThan(3);
    await expect.poll(async () => (await heard(page)).calls.filter(c => c.method === "integrated_history").length).toBe(2);
    await thread.evaluate(el => { el.scrollTop -= 450; });
    await expect(page.getByText("Answer 74:", { exact: false })).toBeVisible();
    if (process.env.SHOTS) { await page.evaluate(() => document.fonts.ready); await page.screenshot({ scale: "css", path: `${process.env.SHOTS}/earlier-${scheme}.png` }); }
  });
}

for (const look of ["modern", "terminal"] as const) {
  for (const scheme of ["light", "dark"] as const) {
    test(`earlier conversations and their briefings, ${look}, ${scheme}`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      const items = history().items.slice(0, 12);
      const questions = ["How does the phone catch up?", "What happens offline?", "Can I still see pictures?"];
      const replies = ["It asks for messages after the last one it read.", "The messages you read stay on the phone.", "Pictures you opened are kept too."];
      for (let i = 0; i < 3; i++) {
        const item = items[i * 4];
        const answer = items[i * 4 + 2].event;
        item.wentOn = i > 0;
        item.startCut = i === 1;
        if (item.event.type === "message") item.event.text = i === 0 ? questions[i] :
          [GOING_ON_HEAD, "The session is about reading messages on the phone.", GOING_ON_END, "", questions[i]].join("\n");
        if (answer.type === "text") answer.text = replies[i];
      }
      await installFakePhone(page, {
        sessions: list(), appearance: { look: { look, palette: "teal" }, themes: [] },
        conversations: { parts: { history: { items, cut: false }, snapshot: null, partItems: 4 } },
      });
      await page.goto("/");
      await page.locator('[data-testid="session-row"][data-token="parts"]').click();
      const earlier = page.getByTestId("show-earlier-messages");
      await earlier.click();
      await expect(page.getByText(questions[1])).toBeVisible();
      await earlier.click();
      await expect(earlier).toHaveCount(0);
      const lines = page.getByTestId("went-on");
      await expect(lines).toHaveText(["Went on from its notes here", "Went on from its notes here"]);
      await page.evaluate(() => document.fonts.ready);
      for (let i = 0; i < 2; i++) {
        const line = (await lines.nth(i).boundingBox())!;
        expect(line.y).toBeGreaterThan((await page.getByText(replies[i]).boundingBox())!.y);
        expect(line.y + line.height).toBeLessThanOrEqual((await page.getByText(questions[i + 1]).boundingBox())!.y);
      }
      await expect(page.getByTestId("linked-start-cut")).toBeVisible();
      const folded = page.getByTestId("workbench-briefing-text");
      await expect(folded).toHaveCount(0);
      if (process.env.SHOTS) await page.screenshot({ scale: "css", path: `${process.env.SHOTS}/notes-${look}-${scheme}.png` });
      await page.getByTestId("workbench-briefing").last().click();
      await expect(folded).toHaveText("The session is about reading messages on the phone.");
    });
  }
}

test("an open thread marks a live switch before the next history read", async ({ page }) => {
  const items = history().items.slice(0, 4);
  await installFakePhone(page, { sessions: list(), conversations: { parts: { history: { items, cut: false }, snapshot: null } } });
  await page.goto("/");
  await page.locator('[data-testid="session-row"][data-token="parts"]').click();
  await expect(page.getByTestId("user-message")).toBeVisible();
  await tellEvent(page, {
    type: "message", message: "next", state: "sent", error: null, images: [],
    text: [GOING_ON_HEAD, "Continue reading", GOING_ON_END, "", "Go on"].join("\n"),
  });
  const line = page.getByTestId("went-on");
  await expect(line).toBeVisible();
  await expect(page.getByTestId("workbench-briefing")).toBeVisible();
  expect((await line.boundingBox())!.y).toBeLessThan((await page.getByText("Go on", { exact: true }).boundingBox())!.y);
});
