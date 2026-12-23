// The line over the composer that says which of its steps the agent is on.
import { expect, test, type Page } from "@playwright/test";
import type { SessionsList } from "../../src/phone";
import type { IntegratedEventBody, IntegratedHistory } from "../../src/core";
import { ASKS_TO_RUN, relayHistory, relaySnapshot, said } from "../conversations";
import { NOW, STUDIO, machine, session } from "../lists";
import { installFakePhone, tellEvent, type FakeConversation, type FakePhone } from "./fake";

/** Where the screenshots go when CHORD_PHONE_SHOTS names a folder. */
async function shoot(page: Page, name: string) {
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (!folder) return;
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(700);
  await page.screenshot({ scale: "css", path: `${folder}/${name}.png` });
}

const NAMES = [
  "Read how exports retry today",
  "Give each invoice a key that stays the same",
  "Refuse a second send with the same key",
  "Test a retry in the middle of a send",
  "Run all the tests",
  "Write the note for the release",
];
/** A list with its step `at` under way, counted from one. */
const plan = (at: number, names = NAMES): IntegratedEventBody => ({
  type: "plan", call: null, parent: null, text: null,
  steps: names.map((text, i) => ({ text, status: i + 1 < at ? "done" : i + 1 === at ? "active" : "pending" })),
});
const long = (n: number) => Array.from({ length: n }, (_, i) => `Step ${i + 1}`);
const ended = (outcome: "done" | "interrupted" = "done"): IntegratedEventBody =>
  ({ type: "turnEnded", outcome, error: null, totalCostUsd: null, durationMs: null, usage: null });

const list = (away = false): SessionsList => ({
  inAccount: true, relay: { state: "connected" },
  machines: [machine(STUDIO, "studio", away ? { state: "asleep", follows: "synced" } : {})],
  sessions: [session("relay", "Bound the relay's frame queue", { projectName: "chord", harness: "claude-code", running: true, lastTurn: NOW - 72_000, ...(away ? { held: false, live: false } : {}) })],
});
/** The running conversation, its last turn going on with `events`. */
function history(...events: IntegratedEventBody[]): IntegratedHistory {
  const { items } = relayHistory();
  const last = items[items.length - 1].at;
  return { items: [...items, ...events.map((event, i) => ({ at: last + i + 1, event }))], cut: false };
}

async function open(page: Page, conversation: Partial<FakeConversation> = {}, options: Partial<FakePhone> = {}) {
  await installFakePhone(page, { sessions: list(), conversations: { relay: { snapshot: relaySnapshot(), history: history(plan(3)), ...conversation } }, ...options });
  await page.goto("/");
  await page.locator('[data-testid="session-row"][data-token="relay"]').click();
  await expect(page.getByTestId("composer-field")).toBeVisible();
  const line = page.getByTestId("step-line");
  return { line, rows: page.getByTestId("step-list"), composer: page.getByTestId("composer"), thread: page.getByTestId("thread") };
}

for (const scheme of ["light", "dark"] as const) {
  test(`the line and its list in each state, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    const { line, rows, composer } = await open(page);
    await expect(line).toHaveText(`3 of 6 ${NAMES[2]}`);
    const at = (await line.boundingBox())!;
    expect(at.height).toBe(48);
    expect((await composer.boundingBox())!.y - at.y - 48).toBeCloseTo(8, 0);
    await shoot(page, `line-${scheme}`);

    await line.tap();
    await expect(rows.locator("li")).toHaveCount(6);
    await expect(line).toHaveAttribute("aria-expanded", "true");
    expect((await line.boundingBox())!.y).toBeCloseTo(at.y, 0);
    await shoot(page, `open-${scheme}`);

    await tellEvent(page, ASKS_TO_RUN);
    const dock = page.getByTestId("conversation-ask");
    await expect(dock).toBeVisible();
    await expect(rows).toHaveCount(0);
    await expect(line).toHaveText(`3 of 6 ${NAMES[2]}`);
    const over = (await line.boundingBox())!;
    expect((await dock.boundingBox())!.y - over.y - 48).toBeCloseTo(8, 0);
    await shoot(page, `question-${scheme}`);
    await tellEvent(page, { type: "answered", request: "r1", choice: "allow", answers: null, message: null });
    await expect(rows).toBeVisible();

    await tellEvent(page, ended("interrupted"));
    await expect(line).toHaveText(`Stopped at 3 of 6 ${NAMES[2]}`);
    await expect(rows).toContainText("Not finished");
    await shoot(page, `stopped-open-${scheme}`);
    await line.tap();
    await expect(rows).toHaveCount(0);
    await shoot(page, `stopped-${scheme}`);

    await tellEvent(page, plan(7));
    await expect(line).toHaveText("All 6 steps done");
    await shoot(page, `done-${scheme}`);
  });
}

test("a turn that ends with steps left says so", async ({ page }) => {
  const { line } = await open(page);
  await tellEvent(page, ended());
  await expect(line).toHaveText("Ended with 4 of 6 steps left");
  await shoot(page, "ended-light");
});

test("a finished list leaves after its turn and is kept in the thread", async ({ page }) => {
  const { line, rows, thread, composer } = await open(page);
  await expect(line).toBeVisible();
  await expect(page.getByTestId("planned-toggle")).toHaveCount(0);
  const at = (await composer.boundingBox())!.y;
  await tellEvent(page, plan(7));
  await tellEvent(page, ended());
  await expect(line).toHaveText("All 6 steps done");
  await expect(line).toHaveCount(0);
  expect((await composer.boundingBox())!.y).toBe(at);
  const kept = page.getByTestId("planned-toggle");
  await expect(kept).toHaveText("Planned 6 steps, all done");
  await kept.tap();
  await expect(rows.locator("li")).toHaveCount(6);
  await expect(thread.locator("ol")).toHaveCount(1);
  await shoot(page, "history-light");
});

test("a long list opens at the current step and scrolls inside itself", async ({ page }) => {
  const { line, rows } = await open(page, { history: history(plan(18, long(24))) });
  await line.tap();
  await expect(rows.locator("li").nth(17)).toBeInViewport();
  expect(await rows.evaluate((el) => el.scrollHeight > el.clientHeight && el.scrollTop > 0)).toBe(true);
  await shoot(page, "long-light");
});
