// The line over the composer that says which of its steps the agent is on.
import { expect, test, type Page } from "@playwright/test";
import type { SessionsList } from "../../src/phone";
import type { IntegratedEventBody, IntegratedHistory } from "../../src/core";
import { ASKS_TO_RUN, relayHistory, relaySnapshot, said } from "../conversations";
import { NOW, STUDIO, machine, session } from "../lists";
import { heard, installFakePhone, moveInsets, setConversation, setSessions, tellAgain, tellEvent, tellGate, type FakeConversation, type FakePhone } from "./fake";

/** Takes both schemes into the folder CHORD_PHONE_SHOTS names. */
async function shoot(page: Page, name: string) {
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (!folder) return;
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(700);
  for (const colorScheme of ["dark", "light"] as const) {
    await page.emulateMedia({ colorScheme });
    await page.screenshot({ scale: "css", path: `${folder}/${name}-${colorScheme}.png` });
  }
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

/** The same after many earlier turns, more than one part of a history. */
function afterMany(...events: IntegratedEventBody[]): IntegratedHistory {
  const before: IntegratedHistory["items"] = [];
  for (let i = 0; i < 30; i++) {
    const at = NOW - 9_000_000 + i * 5000;
    before.push(
      { at, event: said(`e${i}`, `Question ${i}`) },
      { at: at + 1, event: { type: "turnStarted", messages: [`e${i}`] } },
      { at: at + 2, event: { type: "text", block: `e${i}`, parent: null, text: `Answer ${i}: ${"The computer reads it. ".repeat(12)}`, done: true } },
      { at: at + 3, event: ended() },
    );
  }
  return { items: [...before, ...history(...events).items], cut: false };
}

async function open(page: Page, conversation: Partial<FakeConversation> = {}, options: Partial<FakePhone> = {}) {
  await installFakePhone(page, { sessions: list(), conversations: { relay: { snapshot: relaySnapshot(), history: history(plan(3)), ...conversation } }, ...options });
  await page.goto("/");
  await page.locator('[data-testid="session-row"][data-token="relay"]').click();
  await expect(page.getByTestId("composer-field")).toBeVisible();
  const line = page.getByTestId("step-line");
  return { line, rows: page.getByTestId("step-list"), composer: page.getByTestId("composer"), thread: page.getByTestId("thread") };
}

test("the line and its list in each state", async ({ page }) => {
  const { line, rows, composer } = await open(page);
  await expect(line).toHaveText(`3 of 6 ${NAMES[2]}`);
  const at = (await line.boundingBox())!;
  expect(at.height).toBe(48);
  expect((await composer.boundingBox())!.y - at.y - 48).toBeCloseTo(8, 0);
  await shoot(page, "line");

  await line.tap();
  await expect(rows.locator("li")).toHaveCount(6);
  await expect(line).toHaveAttribute("aria-expanded", "true");
  expect((await line.boundingBox())!.y).toBeCloseTo(at.y, 0);
  await shoot(page, "open");

  await tellEvent(page, ASKS_TO_RUN);
  const dock = page.getByTestId("conversation-ask");
  await expect(dock).toBeVisible();
  await expect(rows).toHaveCount(0);
  await expect(line).toHaveText(`3 of 6 ${NAMES[2]}`);
  const over = (await line.boundingBox())!;
  expect((await dock.boundingBox())!.y - over.y - 48).toBeCloseTo(8, 0);
  await shoot(page, "question");
  await tellEvent(page, { type: "answered", request: "r1", choice: "allow", answers: null, message: null });
  await expect(rows).toBeVisible();

  await tellEvent(page, ended("interrupted"));
  await expect(line).toHaveText(`Stopped at 3 of 6 ${NAMES[2]}`);
  await expect(rows).toContainText("Not finished");
  await shoot(page, "stopped-open");
  await line.tap();
  await expect(rows).toHaveCount(0);
  await shoot(page, "stopped");

  await tellEvent(page, plan(7));
  await expect(line).toHaveText("All 6 steps done");
});

test("a turn that ends with steps left says so", async ({ page }) => {
  const { line } = await open(page);
  await tellEvent(page, ended());
  await expect(line).toHaveText("Ended with 4 of 6 steps left");
  await shoot(page, "ended");
});

test("a finished list leaves after its turn and is kept in the thread", async ({ page }) => {
  const { line, rows, thread, composer } = await open(page);
  await expect(line).toBeVisible();
  await expect(page.getByTestId("planned-toggle")).toHaveCount(0);
  const at = (await composer.boundingBox())!.y;
  await tellEvent(page, plan(7));
  await expect(line).toHaveText("All 6 steps done");
  await shoot(page, "done");
  await tellEvent(page, ended());
  await expect(line).toHaveText("All 6 steps done");
  await expect(line).toHaveCount(0);
  expect((await composer.boundingBox())!.y).toBe(at);
  const kept = page.getByTestId("planned-toggle");
  await expect(kept).toHaveText("Planned 6 steps, all done");
  await kept.tap();
  await expect(rows.locator("li")).toHaveCount(6);
  await expect(thread.locator("ol")).toHaveCount(1);
  await shoot(page, "history");
});

/** A turn the agent begins by itself, as when a command it left running
    ends. */
const woken: IntegratedEventBody[] = [
  { type: "turnStarted", messages: [] },
  { type: "text", block: "woken", parent: null, text: "The export finished.", done: true },
];

test("a finished list stays gone when the agent goes on by itself, until it takes it up again", async ({ page }) => {
  const { line } = await open(page);
  await tellEvent(page, plan(7));
  await tellEvent(page, ended());
  await expect(line).toHaveCount(0);
  for (const event of woken) await tellEvent(page, event);
  await expect(page.getByText("The export finished.")).toBeVisible();
  await expect(line).toHaveCount(0);
  await tellEvent(page, plan(6));
  await expect(line).toHaveText(`6 of 6 ${NAMES[5]}`);
  await tellEvent(page, plan(7));
  await tellEvent(page, ended());
  await expect(line).toHaveText("All 6 steps done");
  await expect(line).toHaveCount(0);
});

test("a conversation opened as the agent goes on by itself shows no line for a list finished before", async ({ page }) => {
  const { line } = await open(page, { history: history(plan(7), ended(), ...woken) });
  await expect(page.getByText("The export finished.")).toBeVisible();
  await expect(page.getByTestId("planned-toggle")).toHaveText("Planned 6 steps, all done");
  await expect(line).toHaveCount(0);
});

test("a long list opens at the current step and scrolls inside itself", async ({ page }) => {
  const { line, rows } = await open(page, { history: history(plan(18, long(24))) });
  await line.tap();
  await expect(rows.locator("li").nth(17)).toBeInViewport();
  expect(await rows.evaluate((el) => el.scrollHeight > el.clientHeight && el.scrollTop > 0)).toBe(true);
  await shoot(page, "long");
});

/** Notes in every frame what the line says, where it stands and how tall
    the thread is, so that what shows for one frame only is seen too. */
async function watch(page: Page) {
  await page.evaluate(() => {
    const seen = new Set<string>();
    (window as never as { __SEEN__: Set<string> }).__SEEN__ = seen;
    const at = (id: string) => document.querySelector(`[data-testid="${id}"]`);
    const look = () => {
      const line = at("step-line")?.getBoundingClientRect();
      seen.add([at("step-line")?.textContent?.trim().replace(/\s+/g, " ") ?? "no line", line?.top ?? 0, line?.height ?? 0, at("step-list") ? "open" : "closed", at("thread")?.clientHeight ?? 0].join("|"));
      requestAnimationFrame(look);
    };
    look();
  });
  return () => page.evaluate(async () => {
    for (let i = 0; i < 20; i++) await new Promise(requestAnimationFrame);
    return [...(window as never as { __SEEN__: Set<string> }).__SEEN__];
  });
}
const reads = async (page: Page) => (await heard(page)).calls.filter((call) => call.method === "integrated_history").length;

test("a conversation opened midway shows the line with its first words", async ({ page }) => {
  await installFakePhone(page, { sessions: list(), conversations: { relay: { snapshot: relaySnapshot(), history: afterMany(plan(2), plan(3), plan(4)), partItems: 40 } } });
  await page.goto("/");
  await expect(page.getByTestId("session-row")).toBeVisible();
  const seen = await watch(page);
  await page.locator('[data-testid="session-row"][data-token="relay"]').click();
  await expect(page.getByTestId("step-line")).toHaveText(`4 of 6 ${NAMES[3]}`);
  const frames = (await seen()).filter((frame) => !frame.startsWith("no line"));
  expect(new Set(frames.map((frame) => frame.split("|")[0]))).toEqual(new Set([`4 of 6 ${NAMES[3]}`]));
  // Reading what came before it changes nothing in the line.
  const count = await reads(page);
  await page.getByTestId("thread").evaluate((el) => { el.dispatchEvent(new WheelEvent("wheel")); el.scrollTop = 100; });
  await expect.poll(() => reads(page)).toBeGreaterThan(count);
  expect((await seen()).filter((frame) => !frame.startsWith("no line"))).toEqual(frames);
});

for (const by of ["the running session", "the part read"] as const) test(`a conversation opened in the middle of a very long turn shows the line at once, told by ${by}`, async ({ page }) => {
  const steps = (plan(4) as Extract<IntegratedEventBody, { type: "plan" }>).steps;
  const told = { messages: ["m2"], at: NOW, steps };
  const work = Array.from({ length: 40 }, (_, i): IntegratedEventBody => ({ type: "text", block: `w${i}`, parent: null, text: `Went on with part ${i} of the work.`, done: true }));
  await installFakePhone(page, { sessions: list(), conversations: { relay: {
    snapshot: { ...relaySnapshot(), ...(by === "the running session" ? { plan: told } : {}) },
    history: history(plan(4), ...work), partItems: 30, ...(by === "the part read" ? { partPlan: told } : {}),
  } } });
  await page.goto("/");
  await expect(page.getByTestId("session-row")).toBeVisible();
  const seen = await watch(page);
  await page.locator('[data-testid="session-row"][data-token="relay"]').click();
  const line = page.getByTestId("step-line");
  await expect(line).toHaveText(`4 of 6 ${NAMES[3]}`);
  // The thread never shows without its line first.
  const heights = new Set((await seen()).filter((frame) => !frame.endsWith("|0")).map((frame) => frame.split("|").at(-1)));
  expect(heights.size).toBe(1);
  await line.tap();
  await expect(page.getByTestId("step-list").locator("li")).toHaveCount(6);
  await tellEvent(page, plan(5));
  await expect(line).toHaveText(`5 of 6 ${NAMES[4]}`);
  // The part that holds the list itself comes above, and it is there once.
  const count = await reads(page);
  await page.getByTestId("thread").evaluate((el) => { el.dispatchEvent(new WheelEvent("wheel")); el.scrollTop = 0; el.dispatchEvent(new Event("scroll")); });
  await expect.poll(() => reads(page)).toBeGreaterThan(count);
  await expect(line).toHaveText(`5 of 6 ${NAMES[4]}`);
  expect(await page.getByTestId("planned").count()).toBeLessThanOrEqual(1);
});

for (const kept of [true, false]) test(`a connection that drops and returns leaves the open list as it is, ${kept ? "kept in" : "missing from"} the agent's records`, async ({ page }) => {
  const { line, rows } = await open(page, kept ? {} : { history: history() });
  if (!kept) await tellEvent(page, plan(3));
  await expect(line).toBeVisible();
  await line.tap();
  await expect(rows).toBeVisible();
  const seen = await watch(page);
  expect(await seen()).toHaveLength(1);
  const count = await reads(page);
  await tellAgain(page);
  await expect.poll(() => reads(page)).toBeGreaterThan(count);
  expect(await seen()).toHaveLength(1);
  await tellEvent(page, plan(4));
  await expect(line).toHaveText(`4 of 6 ${NAMES[3]}`);
  await expect(rows.locator(".active")).toContainText(NAMES[3]);
});

test("a computer that goes away leaves the line, and its return moves it on", async ({ page }) => {
  const { line } = await open(page);
  await expect(line).toBeVisible();
  await setSessions(page, list(true));
  await expect(page.getByTestId("conversation-stalled")).toBeVisible();
  await expect(line).toHaveText(`3 of 6 ${NAMES[2]}`);
  await setConversation(page, "relay", { snapshot: relaySnapshot(), history: history(plan(3), plan(5)) });
  const seen = await watch(page);
  await setSessions(page, list());
  await tellAgain(page);
  await expect(line).toHaveText(`5 of 6 ${NAMES[4]}`);
  expect((await seen()).some((frame) => frame.startsWith("no line"))).toBe(false);
});

test("a lock and its end leave the line, with what was told meanwhile", async ({ page }) => {
  const { line, rows, composer } = await open(page);
  await line.tap();
  await expect(rows).toBeVisible();
  const at = (await composer.boundingBox())!.y;
  await tellGate(page, { state: "locked", ask: false });
  await tellEvent(page, plan(5));
  await tellGate(page, { state: "open", ask: false });
  await expect(line).toHaveText(`5 of 6 ${NAMES[4]}`);
  expect((await composer.boundingBox())!.y).toBe(at);
  // What it left in the back stack is one step at most: back closes the
  // list where it is still open, and then the conversation.
  if (await rows.count()) {
    await page.goBack();
    await expect(rows).toHaveCount(0);
  }
  await expect(page.getByTestId("conversation")).toBeVisible();
  await page.goBack();
  await expect(page.getByTestId("conversation")).toHaveCount(0);
});

test("a conversation opened after its list was finished shows no line to take away", async ({ page }) => {
  const { line } = await open(page, { snapshot: relaySnapshot(false), history: history(plan(7), ended()) });
  await expect(page.getByTestId("planned-toggle")).toBeVisible();
  await expect(line).toHaveCount(0);
});

test("with the keyboard up the list gives way, and a press keeps the keyboard", async ({ page }) => {
  await page.setViewportSize({ width: 412, height: 915 });
  const { line, rows, composer, thread } = await open(page, { history: history(plan(18, long(24))) });
  const field = page.getByTestId("composer-field");
  await field.tap();
  await moveInsets(page, { top: 24, right: 0, bottom: 24, left: 0, keyboard: 330 });
  await expect.poll(async () => (await composer.boundingBox())!.y).toBeLessThan(585);
  const at = (await line.boundingBox())!.y;
  await line.tap();
  await expect(rows).toBeVisible();
  await expect(field).toBeFocused();
  expect((await line.boundingBox())!.y).toBeCloseTo(at, 0);
  await expect(rows.locator("li").nth(17)).toBeInViewport();
  const foot = (await composer.boundingBox())!;
  expect(foot.y + foot.height).toBeLessThanOrEqual(585);
  expect((await thread.boundingBox())!.height).toBeGreaterThan(80);
  expect((await rows.boundingBox())!.y).toBeGreaterThan((await thread.boundingBox())!.y);
  await shoot(page, "keyboard");
  await line.tap();
  await expect(rows).toHaveCount(0);
  await expect(field).toBeFocused();
});

test("on a small phone with the keyboard up the open list leaves the thread room", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  const { line, rows, composer } = await open(page, { history: history(plan(18, long(24))) });
  await page.getByTestId("composer-field").tap();
  await moveInsets(page, { top: 24, right: 0, bottom: 24, left: 0, keyboard: 290 });
  await expect.poll(async () => (await composer.boundingBox())!.y).toBeLessThan(350);
  await line.tap();
  await expect(rows.locator("li").nth(17)).toBeInViewport();
  await shoot(page, "keyboard-small");
  expect((await rows.boundingBox())!.height).toBeGreaterThanOrEqual(40);
  // What stands over the list is the thread's.
  const card = (await page.getByTestId("conversation-card").boundingBox())!;
  expect((await page.getByTestId("steps-box").boundingBox())!.y - card.y).toBeGreaterThanOrEqual(44);
  const foot = (await composer.boundingBox())!;
  expect(foot.y + foot.height).toBeLessThanOrEqual(350);
});

test("a computer that sends no steps shows no line and leaves the page as it was", async ({ page }) => {
  const { line, composer, thread } = await open(page, { history: history() });
  await expect(page.getByText("Doing the host side now")).toBeVisible();
  await expect(line).toHaveCount(0);
  await expect(page.getByTestId("steps-box")).toHaveCount(0);
  const under = (await thread.boundingBox())!;
  expect((await composer.boundingBox())!.y).toBeCloseTo(under.y + under.height, 0);
});

test("a reader further up keeps their place as the line comes, opens, changes and goes", async ({ page }) => {
  const { line, rows, thread } = await open(page, { history: afterMany() });
  await expect(page.getByText("Doing the host side now")).toBeVisible();
  const words = page.getByText("Answer 28:", { exact: false });
  for (let i = 0; i < 40 && !(await words.isVisible()); i++) {
    await thread.evaluate((el) => { el.dispatchEvent(new WheelEvent("wheel")); el.scrollTop -= 300; });
    await page.evaluate(() => new Promise(requestAnimationFrame));
  }
  await words.evaluate((el) => { el.closest('[data-testid="thread"]')!.dispatchEvent(new WheelEvent("wheel")); el.scrollIntoView({ block: "center" }); });
  await expect(words).toBeVisible();
  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await settled();
  const at = (await words.boundingBox())!.y;
  const still = async () => { await settled(); expect((await words.boundingBox())!.y).toBeCloseTo(at, 0); };
  await tellEvent(page, plan(3));
  await expect(line).toBeVisible();
  await still();
  await line.tap();
  await expect(rows).toBeVisible();
  await still();
  await tellEvent(page, plan(5));
  await still();
  await line.tap();
  await tellEvent(page, plan(7));
  await tellEvent(page, ended());
  await expect(line).toHaveCount(0);
  await still();
});

test("the system's back closes the list, and the arrow leaves with it open", async ({ page }) => {
  const { line, rows } = await open(page);
  const screen = page.getByTestId("conversation");
  await line.tap();
  await expect(rows).toBeVisible();
  await page.goBack();
  await expect(rows).toHaveCount(0);
  await expect(screen).toBeVisible();

  // Closed by its line, it leaves nothing in the way of back.
  await line.tap();
  await line.tap();
  await expect(rows).toHaveCount(0);
  await line.tap();
  await expect(rows).toBeVisible();
  await page.getByTestId("back").tap();
  await expect(screen).toHaveCount(0);
  await expect(page.getByTestId("session-row")).toBeVisible();

  await page.locator('[data-testid="session-row"][data-token="relay"]').click();
  await expect(line).toBeVisible();
  await expect(rows).toHaveCount(0);
  await page.goBack();
  await expect(screen).toHaveCount(0);
});

test("a back under way as the list opens leaves nothing in the way of the next", async ({ page }) => {
  const { line, rows } = await open(page);
  const screen = page.getByTestId("conversation");
  await expect(line).toBeVisible();
  await line.evaluate((el: HTMLButtonElement) => { window.history.back(); el.click(); });
  await expect(screen).toHaveCount(0);
  await page.locator('[data-testid="session-row"][data-token="relay"]').click();
  await line.tap();
  await expect(rows).toBeVisible();
  await page.goBack();
  await expect(rows).toHaveCount(0);
  await expect(screen).toBeVisible();
  await page.goBack();
  await expect(screen).toHaveCount(0);
});

test("a sheet over the open list goes first", async ({ page }) => {
  const { line, rows } = await open(page);
  await line.tap();
  await page.getByTestId("top-menu").tap();
  const menu = page.getByTestId("session-menu");
  await expect(menu).toBeVisible();
  await page.goBack();
  await expect(menu).toHaveCount(0);
  await expect(rows).toBeVisible();
  await page.goBack();
  await expect(rows).toHaveCount(0);
  await expect(page.getByTestId("conversation")).toBeVisible();
  // Marked unread, the conversation is left from under the menu and list.
  await line.tap();
  await page.getByTestId("top-menu").tap();
  await page.getByTestId("mark-unread").tap();
  await expect(page.getByTestId("conversation")).toHaveCount(0);
});

test("a screen reader hears the line, goes into the list and comes back", async ({ page }) => {
  const { line, rows } = await open(page);
  await expect(page.getByRole("button", { name: `3 of 6 ${NAMES[2]}`, expanded: false })).toBeVisible();
  await line.focus();
  await line.press("Enter");
  const named = page.getByRole("list", { name: "The agent’s steps" });
  await expect(named).toBeFocused();
  await expect(named.getByRole("listitem")).toHaveCount(6);
  await expect(rows.locator("li").nth(0)).toHaveText(`${NAMES[0]}, done`);
  await expect(rows.locator("li").nth(2)).toHaveText(`${NAMES[2]}, under way`);
  await expect(rows.locator("li").nth(3)).toHaveText(`${NAMES[3]}, not started`);
  await page.keyboard.press("Escape");
  await expect(rows).toHaveCount(0);
  await expect(line).toBeFocused();
  // The line leaves with the focus in it: it goes to the conversation, and
  // no keyboard comes up.
  await tellEvent(page, plan(7));
  await tellEvent(page, ended());
  await expect(line).toHaveCount(0);
  await expect(page.getByTestId("conversation-card")).toBeFocused();
});
