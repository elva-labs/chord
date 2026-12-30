import { expect, test, type Page } from "@playwright/test";
import { PROJECT, SESSION_STORE_FILE, installFakeCore, startNew, openEarlier } from "./fake";

// A conversation's goal, as the window draws it for every harness: set from
// the composer's plus or `/goal`, one line above the composer, opened
// upward on who checks it and what it spent, paused, resumed and cleared
// from there, its changes and its checks in the thread, and a met or
// stopped goal on its row. What differs by harness comes from the
// harness's description. No engine of the fake works on a goal; a test
// changes the kept goal as an engine would.

const H = "int-1";

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

/** The element of that test id in the session on screen. */
const shown = (page: Page, testid: string) => page.locator(`[data-testid="${testid}"]:visible`);

type Ask = { conversation: string; harness: string; ask: string; objective: string; budget?: number };
const asks = (page: Page): Promise<Ask[]> =>
  page.evaluate(() => ((window as unknown as { __goalAsks?: Ask[] }).__goalAsks ?? []) as Ask[]);

/** What an engine makes of the goal of the conversation on screen. */
async function engine(page: Page, patch: Record<string, unknown>) {
  const [{ conversation }] = await asks(page);
  await page.evaluate(
    ({ project, conversation, patch }) =>
      (window as unknown as { __goalEngine: (p: string, c: string, x: unknown) => void }).__goalEngine(
        project,
        conversation,
        patch,
      ),
    { project: PROJECT, conversation, patch },
  );
}

const sends = (page: Page) =>
  page.evaluate(() =>
    (window as unknown as { __integrated: { calls: { method: string }[] } }).__integrated.calls.filter(
      (call) => call.method === "send",
    ),
  );

async function open(page: Page, harness = "claude-code") {
  await installFakeCore(page, {
    open: [PROJECT],
    agents: [harness],
    integrable: [harness],
    settings: { integrated: [harness] },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(shown(page, "composer-input")).toBeFocused();
}

/** Sets a goal through the composer's plus. */
async function setThroughPlus(page: Page, objective: string) {
  await shown(page, "more-chip").click();
  await page.getByTestId("more-option").filter({ hasText: "Goal" }).click();
  await expect(shown(page, "goal-objective")).toBeFocused();
  await page.keyboard.type(objective);
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-line")).toBeVisible();
}

const OBJECTIVE = "Invoices page exports the filtered rows as CSV, with tests for the columns and the date format";

test("is set from the plus as one line over the composer, which opens upward on the goal", async ({ page }) => {
  await open(page);
  await expect(shown(page, "goal-line")).toHaveCount(0);
  await shown(page, "more-chip").click();
  const offered = page.getByTestId("more-option").filter({ hasText: "Goal" });
  await expect(offered.locator(".name")).toHaveText("Goal…");
  await expect(offered.locator(".about")).toHaveText("Keeps working until it is met");
  await offered.click();

  // The form takes the line's place, says who checks, and Escape puts it away.
  const form = shown(page, "goal-form");
  await expect(form).toBeVisible();
  await expect(shown(page, "goal-form-checks")).toHaveText("Claude Code checks at each stop.");
  await expect(shown(page, "goal-set")).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(form).toHaveCount(0);
  expect(await asks(page)).toEqual([]);

  await setThroughPlus(page, OBJECTIVE);
  expect((await asks(page)).map(({ ask, harness, objective }) => ({ ask, harness, objective }))).toEqual([
    { ask: "set", harness: "claude-code", objective: OBJECTIVE },
  ]);
  // Nothing went to the agent as a message.
  expect(await sends(page)).toEqual([]);

  // One line, over the composer and as wide as its column, the objective
  // cut to it and what was spent at its end.
  const line = shown(page, "goal-line");
  await expect(line).toHaveAttribute("data-state", "active");
  await expect(shown(page, "goal-objective-line")).toHaveText(OBJECTIVE);
  await expect(shown(page, "goal-spent")).toHaveText("0 tokens · 0 min");
  const [box, composer] = await Promise.all([line.boundingBox(), shown(page, "composer").boundingBox()]);
  expect(box!.y + box!.height).toBeLessThanOrEqual(composer!.y);
  expect(composer!.y - (box!.y + box!.height)).toBeLessThan(12);
  expect(Math.abs(box!.width - composer!.width)).toBeLessThan(2);
  expect(box!.height).toBeLessThan(40);
  const cut = await shown(page, "goal-objective-line").evaluate((el) => el.scrollWidth > el.clientWidth);
  expect(cut).toBe(true);

  // The thread says where it was set; the plus no longer offers one.
  await expect(shown(page, "goal-thread-line")).toHaveText(/^Goal set\s*\d/);
  await shown(page, "more-chip").click();
  await expect(page.getByTestId("more-option").filter({ hasText: "Goal" })).toHaveCount(0);
  await page.keyboard.press("Escape");

  // Opened, it grows upward: the composer stays where it was.
  await shown(page, "goal-toggle").click();
  const body = shown(page, "goal-body");
  await expect(body).toBeVisible();
  const after = await shown(page, "composer").boundingBox();
  expect(Math.abs(after!.y - composer!.y)).toBeLessThan(1);
  await expect(body).toContainText(OBJECTIVE);
  await expect(shown(page, "goal-who")).toHaveText("Claude Code checks at each stop");
  await expect(shown(page, "goal-used")).toHaveText("0 tokens · 0 min");
  await expect(shown(page, "goal-turns")).toHaveText("0 of 5 since your last message");
  await expect(shown(page, "goal-set-by")).toHaveText(/^By you, at \d/);
  await expect(shown(page, "goal-last-check")).toHaveCount(0);

  // Edit opens the form filled; a new objective is a new setting.
  await shown(page, "goal-edit").click();
  await expect(shown(page, "goal-objective")).toHaveValue(OBJECTIVE);
  await shown(page, "goal-objective").fill("Ship the CSV export");
  await shown(page, "goal-set").click();
  await expect(shown(page, "goal-objective-line")).toHaveText("Ship the CSV export");
  await expect(shown(page, "goal-thread-line")).toHaveCount(2);
});

test("says the last check, folds a turn's checks into one line, and says it met", async ({ page }) => {
  await open(page);
  await setThroughPlus(page, OBJECTIVE);
  await shown(page, "composer-input").fill("Add CSV export to the invoices page.");
  await page.keyboard.press("Enter");
  await agent(page, `f.startTurn("${H}"); f.emit("${H}", { type: "text", block: "a", parent: null, text: "The export writes the filtered rows.", done: true });`);
  const at = Math.floor(Date.now() / 1000);
  const reasons = [
    "The export button is in, but no test covers the columns.",
    "Column tests pass; the date format is not tested.",
    "Two date tests fail on time zones.",
  ];
  for (const [i, reason] of reasons.entries()) {
    await engine(page, { lastCheck: { reason, at: at + i }, tokensUsed: 41_000 + i, secondsUsed: 720 });
  }

  // One quiet line in the turn for its checks, opened on each.
  const checks = shown(page, "goal-checks-line");
  await expect(checks).toHaveCount(1);
  await expect(checks).toHaveText("3 goal checks · not yet");
  await expect(shown(page, "agent-run").locator("[data-testid='goal-checks-line']")).toHaveCount(1);
  await checks.click();
  await expect(shown(page, "goal-checks-list").locator("li")).toHaveCount(3);
  await expect(shown(page, "goal-checks-list").locator("li").last()).toContainText(reasons[2]);

  // The line says what was spent; opened, the last check and when.
  await expect(shown(page, "goal-spent")).toHaveText("41k tokens · 12 min");
  await shown(page, "goal-toggle").click();
  await expect(shown(page, "goal-last-check")).toHaveText(new RegExp(`^Not yet${reasons[2]}\\d`));

  await engine(page, { status: "met", metCheck: { reason: "", at: at + 3 }, tokensUsed: 182_000, secondsUsed: 38 * 60 });
  await agent(page, `f.endTurn("${H}");`);
  await shown(page, "goal-toggle").click();
  const line = shown(page, "goal-line");
  await expect(line).toHaveAttribute("data-state", "met");
  await expect(shown(page, "goal-state")).toHaveText("Met");
  await expect(shown(page, "goal-line-clear")).toBeVisible();
  await expect(checks).toHaveText("4 goal checks · met");
  await expect(shown(page, "goal-thread-line").filter({ hasText: "Goal met" })).toHaveText(/Goal met · 182k tokens, 38 min/);

  // Clear on the line takes the goal away and says so in the thread.
  await shown(page, "goal-line-clear").click();
  await expect(line).toHaveCount(0);
  await expect(shown(page, "goal-thread-line").last()).toHaveText(/^Goal cleared/);
  expect((await asks(page)).map((ask) => ask.ask)).toEqual(["set", "clear"]);
});

test("pauses with the running turn left to finish, and resumes", async ({ page }) => {
  await open(page);
  await setThroughPlus(page, OBJECTIVE);
  await shown(page, "composer-input").fill("Add CSV export to the invoices page.");
  await page.keyboard.press("Enter");
  await agent(page, `f.startTurn("${H}");`);

  await shown(page, "goal-toggle").click();
  await shown(page, "goal-pause").click();
  await shown(page, "goal-toggle").click();
  const line = shown(page, "goal-line");
  await expect(line).toHaveAttribute("data-state", "pausing");
  await expect(shown(page, "goal-state")).toHaveText("Paused. No more goal turns after this one.");
  await expect(shown(page, "goal-objective-line")).toHaveCount(0);
  await expect(shown(page, "goal-thread-line").last()).toHaveText(/^Goal paused · this turn finishes, then no more/);

  // Once the turn ends, it reads Paused, with Resume on the line.
  await agent(page, `f.endTurn("${H}");`);
  await expect(line).toHaveAttribute("data-state", "paused");
  await expect(shown(page, "goal-state")).toHaveText("Paused");
  await shown(page, "goal-line-resume").click();
  await expect(line).toHaveAttribute("data-state", "active");
  await expect(shown(page, "goal-thread-line").last()).toHaveText(/^Goal resumed/);
  expect((await asks(page)).map((ask) => ask.ask)).toEqual(["set", "pause", "resume"]);
});

test("/goal opens the form with what follows, and /goal clear clears it, never sent as a message", async ({ page }) => {
  await open(page);
  const field = shown(page, "composer-input");
  await field.fill("/go");
  await expect(shown(page, "slash-menu")).toBeVisible();
  await expect(shown(page, "slash-name").first()).toHaveText(/goal/);
  await field.fill("/goal Ship the CSV export");
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-objective")).toHaveValue("Ship the CSV export");
  await expect(field).toHaveValue("");
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-objective-line")).toHaveText("Ship the CSV export");

  await field.click();
  await field.fill("/goal clear");
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-line")).toHaveCount(0);
  expect((await asks(page)).map((ask) => ask.ask)).toEqual(["set", "clear"]);
  expect(await sends(page)).toEqual([]);
});

test("a Codex goal shows no last check, and says Codex checks its own work", async ({ page }) => {
  await open(page, "codex");
  await setThroughPlus(page, OBJECTIVE);
  await shown(page, "goal-toggle").click();
  await expect(shown(page, "goal-who")).toHaveText("Codex checks its own work");
  await expect(shown(page, "goal-last-check")).toHaveCount(0);
  await engine(page, { status: "stuck" });
  await expect(shown(page, "goal-line")).toHaveAttribute("data-state", "stuck");
  await expect(shown(page, "goal-thread-line").last()).toHaveText(/^Stuck/);
});

test("Codex finding its goal met in the middle of a turn draws Goal met and no check line", async ({ page }) => {
  await open(page, "codex");
  await setThroughPlus(page, OBJECTIVE);
  await shown(page, "composer-input").fill("Add CSV export to the invoices page.");
  await page.keyboard.press("Enter");
  await agent(page, `f.startTurn("${H}"); f.emit("${H}", { type: "text", block: "a", parent: null, text: "Columns done.", done: true });`);
  await engine(page, { status: "met", tokensUsed: 9_000, secondsUsed: 60 });
  await agent(page, `f.emit("${H}", { type: "text", block: "b", parent: null, text: "All shipped.", done: true }); f.endTurn("${H}");`);
  await expect(shown(page, "goal-thread-line").filter({ hasText: "Goal met" })).toHaveCount(1);
  await expect(shown(page, "goal-checks-line")).toHaveCount(0);
});

test("Chord checks an Antigravity CLI goal, asks it to go on, and stops it after five tries", async ({ page }) => {
  await installFakeCore(page, {
    open: [PROJECT],
    agents: ["antigravity"],
    integrable: ["antigravity"],
    settings: { integrated: ["antigravity"] },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(shown(page, "composer-input")).toBeVisible();
  // Its own /goal is not offered in place of Chord's.
  await shown(page, "composer-input").fill("/goal");
  await expect(shown(page, "slash-name").filter({ hasText: /^\/?goal/ })).toHaveCount(1);
  await shown(page, "composer-input").fill("");
  await setThroughPlus(page, OBJECTIVE);
  await expect(shown(page, "goal-thread-line")).toHaveCount(1);

  await shown(page, "composer-input").fill("Add CSV export to the invoices page.");
  await page.keyboard.press("Enter");
  await agent(page, `f.turn("${H}", "The export button is in.");`);
  await engine(page, { lastCheck: { reason: "No test covers the date format yet.", at: Math.floor(Date.now() / 1000) }, tries: 2 });
  await expect(shown(page, "goal-checks-line")).toHaveText("Goal check · not yet · asked to go on, 2 of 5");
  await shown(page, "goal-toggle").click();
  await expect(shown(page, "goal-who")).toHaveText("Chord checks after each turn");
  // Once the judge has run, the line says on what.
  await engine(page, { judge: { model: "Haiku", harness: "claude-code" } });
  await expect(shown(page, "goal-who")).toHaveText("Chord checks after each turn, with Haiku through Claude Code");
  await expect(shown(page, "goal-last-check")).toContainText("No test covers the date format yet.");
  await expect(shown(page, "goal-turns")).toHaveText("2 of 5 since your last message");
  await shown(page, "goal-toggle").click();

  await engine(page, { status: "stopped", tries: 5 });
  const line = shown(page, "goal-line");
  await expect(line).toHaveAttribute("data-state", "stopped");
  await expect(shown(page, "goal-state")).toHaveText("Stopped after 5 tries");
  await expect(shown(page, "goal-thread-line").last()).toHaveText(/^Goal stopped after 5 tries/);
  await expect(shown(page, "goal-line-resume")).toBeVisible();
  await expect(shown(page, "goal-line-clear")).toBeVisible();
  await shown(page, "goal-line-resume").click();
  await expect(line).toHaveAttribute("data-state", "active");
});

test("a goal met while its session is not on screen says so on its row until it is looked at", async ({ page }) => {
  await installFakeCore(page, {
    open: [PROJECT],
    agents: ["claude-code"],
    integrable: ["claude-code"],
    settings: { integrated: ["claude-code"] },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await setThroughPlus(page, OBJECTIVE);
  await shown(page, "composer-input").fill("Add CSV export to the invoices page.");
  await page.keyboard.press("Enter");
  await agent(page, `f.startTurn("${H}");`);
  // Another session goes on screen.
  await page.getByTestId("project-new-session").click();
  await startNew(page);
  await engine(page, { status: "met" });
  await agent(page, `f.emit("${H}", { type: "text", block: "a", parent: null, text: "All 12 export tests pass.", done: true }); f.endTurn("${H}");`);

  const row = page.getByTestId("session-row").filter({ has: page.getByTestId("session-goal-note") });
  await expect(row).toHaveCount(1);
  await expect(row.getByTestId("session-goal-note")).toHaveText("Goal met");
  const colour = await row.getByTestId("session-goal-note").evaluate((el) => getComputedStyle(el).color);
  const green = await page.evaluate(() => {
    const probe = document.createElement("span");
    probe.style.color = "var(--add)";
    document.body.append(probe);
    const said = getComputedStyle(probe).color;
    probe.remove();
    return said;
  });
  expect(colour).toBe(green);
  await row.click();
  await expect(page.getByTestId("session-goal-note")).toHaveCount(0);
});

test("a long objective scrolls in the opened line, which keeps its actions and the composer in reach", async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 640 });
  await open(page);
  await shown(page, "more-chip").click();
  await page.getByTestId("more-option").filter({ hasText: "Goal" }).click();
  const long = Array.from({ length: 80 }, (_, i) => `Step ${i + 1}: check the export of the invoices page once more.`)
    .join(" ")
    .slice(0, 4000);
  await shown(page, "goal-objective").fill(long);
  // The field grows with the objective, up to its cap.
  const grown = await shown(page, "goal-objective").boundingBox();
  expect(grown!.height).toBeGreaterThan(60);
  expect(grown!.height).toBeLessThanOrEqual(640 * 0.4 + 1);
  await page.keyboard.press("Enter");
  await shown(page, "goal-toggle").click();

  const scroll = shown(page, "goal-body-scroll");
  const box = await scroll.boundingBox();
  expect(box!.height).toBeLessThanOrEqual(640 * 0.3 + 1);
  expect(await scroll.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
  // Only the objective scrolls: who checks and the facts stay in sight.
  for (const testid of ["goal-who", "goal-used", "goal-turns", "goal-set-by"])
    await expect(shown(page, testid)).toBeInViewport({ ratio: 1 });
  for (const testid of ["goal-edit", "goal-pause", "goal-clear", "goal-toggle", "composer-input"])
    await expect(shown(page, testid)).toBeInViewport({ ratio: 1 });
});

test("the keyboard goes back to the composer as the form closes, and Escape closes the opened line", async ({ page }) => {
  await open(page);
  const field = shown(page, "composer-input");

  // Escape in the form, then Enter on a set goal.
  await field.fill("/goal ");
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-objective")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(field).toBeFocused();
  await field.fill("/goal Ship the CSV export");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-line")).toBeVisible();
  await expect(field).toBeFocused();

  // Escape on the opened line closes it, gives the toggle the keyboard, and
  // leaves the running turn alone.
  await field.fill("Add CSV export to the invoices page.");
  await page.keyboard.press("Enter");
  await agent(page, `f.startTurn("${H}");`);
  await shown(page, "goal-toggle").click();
  await shown(page, "goal-pause").focus();
  await page.keyboard.press("Escape");
  await expect(shown(page, "goal-body")).toHaveCount(0);
  await expect(shown(page, "goal-toggle")).toBeFocused();
  const interrupts = await page.evaluate(() =>
    (window as unknown as { __integrated: { calls: { method: string }[] } }).__integrated.calls.filter(
      (call) => call.method === "interrupt",
    ),
  );
  expect(interrupts).toEqual([]);
  await agent(page, `f.endTurn("${H}");`);

  // So does Escape after a click on the objective's text.
  await shown(page, "goal-toggle").click();
  await shown(page, "goal-body-scroll").click();
  await page.keyboard.press("Escape");
  await expect(shown(page, "goal-body")).toHaveCount(0);
  await expect(shown(page, "goal-toggle")).toBeFocused();

  // Cancel after Edit gives the keyboard back to Edit on the line still open.
  await shown(page, "goal-toggle").click();
  await shown(page, "goal-edit").click();
  await expect(shown(page, "goal-objective")).toBeFocused();
  await shown(page, "goal-cancel").click();
  await expect(shown(page, "goal-edit")).toBeFocused();

  // Clear on the closed line takes it away, and the keyboard to the composer.
  await shown(page, "goal-toggle").click();
  await engine(page, { status: "met" });
  await shown(page, "goal-line-clear").click();
  await expect(shown(page, "goal-line")).toHaveCount(0);
  await expect(field).toBeFocused();

  // `/goal clear` with no goal opens the form empty.
  await field.fill("/goal clear");
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-objective")).toHaveValue("");
});

test("a refused /goal clear says why under the line", async ({ page }) => {
  await open(page);
  await setThroughPlus(page, OBJECTIVE);
  // The goal is set again where the window does not hear of it.
  await page.evaluate(() => {
    for (const key of Object.keys(localStorage)) {
      let data;
      try {
        data = JSON.parse(localStorage.getItem(key) ?? "null");
      } catch {
        continue;
      }
      if (data === null || typeof data !== "object" || data.goals === undefined) continue;
      for (const goal of Object.values(data.goals) as { generation: string }[]) goal.generation = "elsewhere";
      localStorage.setItem(key, JSON.stringify(data));
    }
  });
  const field = shown(page, "composer-input");
  await field.click();
  await field.fill("/goal clear");
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-refused")).toHaveText(/set again/);
  await expect(shown(page, "goal-line")).toBeVisible();
  expect(await sends(page)).toEqual([]);
});

test("a row says its goal met once: later turns bring back the agent's note until the goal changes", async ({ page }) => {
  await installFakeCore(page, {
    open: [PROJECT],
    agents: ["claude-code"],
    integrable: ["claude-code"],
    settings: { integrated: ["claude-code"] },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await setThroughPlus(page, OBJECTIVE);
  await shown(page, "composer-input").fill("Add CSV export to the invoices page.");
  await page.keyboard.press("Enter");
  const goalRow = await page.locator(".session.on[data-row]").getAttribute("data-row");
  await agent(page, `f.startTurn("${H}");`);
  await page.getByTestId("project-new-session").click();
  await startNew(page);
  await engine(page, { status: "met" });
  await agent(page, `f.turn("${H}", "All 12 export tests pass.");`);

  const note = page.getByTestId("session-goal-note");
  await expect(note).toHaveText("Goal met");
  const row = page.locator(`[data-row="${goalRow}"] > [data-testid="session-row"]`);
  const other = page.locator(`[data-row^="session:"]:not([data-row="${goalRow}"]) > [data-testid="session-row"]`).first();
  await row.click();
  await expect(note).toHaveCount(0);

  // Another turn while the session is away: the agent's note, not the goal's.
  await shown(page, "composer-input").fill("Now rename the button.");
  await page.keyboard.press("Enter");
  await other.click();
  await agent(page, `f.turn("${H}", "Renamed it to Export CSV.");`);
  await expect(row.locator(".unread").first()).toBeVisible();
  await expect(note).toHaveCount(0);

  // A change of the goal says so again.
  await engine(page, { status: "stopped", tries: 5 });
  await expect(note).toHaveText("Goal stopped");
});

test("a goal that stops again after a resume says so on its row again", async ({ page }) => {
  await installFakeCore(page, {
    open: [PROJECT],
    agents: ["claude-code"],
    integrable: ["claude-code"],
    settings: { integrated: ["claude-code"] },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await setThroughPlus(page, OBJECTIVE);
  await shown(page, "composer-input").fill("Add CSV export to the invoices page.");
  await page.keyboard.press("Enter");
  const goalRow = await page.locator(".session.on[data-row]").getAttribute("data-row");
  await agent(page, `f.startTurn("${H}");`);
  await page.getByTestId("project-new-session").click();
  await startNew(page);
  await engine(page, { status: "stopped", tries: 5 });
  await agent(page, `f.turn("${H}", "Two export tests still fail.");`);

  const note = page.getByTestId("session-goal-note");
  await expect(note).toHaveText("Goal stopped");
  const row = page.locator(`[data-row="${goalRow}"] > [data-testid="session-row"]`);
  const other = page.locator(`[data-row^="session:"]:not([data-row="${goalRow}"]) > [data-testid="session-row"]`).first();
  await row.click();
  await expect(note).toHaveCount(0);

  // Resumed on screen, then stopped again while another session is.
  await shown(page, "goal-line-resume").click();
  await expect(shown(page, "goal-line")).not.toHaveAttribute("data-state", "stopped");
  await shown(page, "composer-input").fill("Try again.");
  await page.keyboard.press("Enter");
  await other.click();
  await engine(page, { status: "stopped", tries: 5 });
  await agent(page, `f.turn("${H}", "Still two failing.");`);
  await expect(note).toHaveText("Goal stopped");
});

test("a Codex goal takes a token budget, measures it on the line, and raises it once spent", async ({ page }) => {
  await open(page, "codex");
  await shown(page, "more-chip").click();
  await page.getByTestId("more-option").filter({ hasText: "Goal" }).click();
  await expect(shown(page, "goal-objective")).toBeFocused();
  await page.keyboard.type(OBJECTIVE);

  // The budget's field is empty for no limit, under the objective and over
  // who checks; what is not a number of tokens is refused in the form.
  const budget = shown(page, "goal-budget");
  await expect(budget).toHaveValue("");
  await expect(budget).toHaveAttribute("placeholder", "No limit");
  await expect(shown(page, "goal-budget-hint")).toHaveText("Codex stops when it is spent.");
  const [field, row, checks] = await Promise.all(
    ["goal-objective", "goal-budget", "goal-form-checks"].map((id) => shown(page, id).boundingBox()),
  );
  expect(field!.y + field!.height).toBeLessThanOrEqual(row!.y);
  expect(row!.y + row!.height).toBeLessThanOrEqual(checks!.y);
  await budget.fill("lots");
  await expect(shown(page, "goal-budget-hint")).toHaveText("Write a number of tokens, such as 200k.");
  await expect(shown(page, "goal-set")).toBeDisabled();
  await budget.fill("1,5M");
  await expect(shown(page, "goal-budget-hint")).toHaveText("Write a decimal with a point, such as 1.5M.");
  await expect(shown(page, "goal-set")).toBeDisabled();
  // A number still being written is not refused yet.
  await budget.fill("1.");
  await expect(shown(page, "goal-budget-hint")).not.toHaveClass(/bad/);
  await budget.fill("200k");
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-line")).toBeVisible();
  expect((await asks(page)).map(({ ask, budget }) => ({ ask, budget }))).toEqual([{ ask: "set", budget: 200_000 }]);
  await expect(shown(page, "goal-thread-line")).toHaveText(/^Goal set · 200k token budget\s*\d/);

  // Closed, the meter and what is spent of the budget stand at the line's end.
  await engine(page, { tokensUsed: 41_000, secondsUsed: 720 });
  await expect(shown(page, "goal-spent")).toHaveText("41k of 200k");
  const meter = shown(page, "goal-meter");
  const [whole, filled] = await Promise.all([
    meter.boundingBox(),
    meter.locator("i").boundingBox(),
  ]);
  expect(filled!.width / whole!.width).toBeCloseTo(0.205, 1);
  const [spentBox, lineBox] = await Promise.all([shown(page, "goal-spent").boundingBox(), shown(page, "goal-line").boundingBox()]);
  expect(whole!.x).toBeLessThan(spentBox!.x);
  expect(spentBox!.x + spentBox!.width).toBeGreaterThan(lineBox!.x + lineBox!.width - 60);

  // Opened, the budget and the time stand in place of what was used.
  await shown(page, "goal-toggle").click();
  await expect(shown(page, "goal-budget-used")).toHaveText("41k of 200k tokens");
  await expect(shown(page, "goal-time")).toHaveText("12 min");
  await expect(shown(page, "goal-used")).toHaveCount(0);
  await shown(page, "goal-toggle").click();

  // `/goal` with new words keeps the goal's budget in the form.
  await shown(page, "composer-input").fill("/goal Also cover the totals row");
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-objective")).toHaveValue("Also cover the totals row");
  await expect(shown(page, "goal-budget")).toHaveValue("200k");
  await shown(page, "goal-cancel").click();

  // Spent, the line says so in the warm colour with the total, and Raise
  // budget opens the form filled, the keyboard in the budget.
  await engine(page, { status: "budgetSpent", tokensUsed: 200_000, secondsUsed: 47 * 60 });
  await expect(shown(page, "goal-line")).toHaveAttribute("data-state", "spent");
  await expect(shown(page, "goal-spent")).toHaveText("200k");
  await expect(shown(page, "goal-meter")).toHaveCount(0);
  await expect(shown(page, "goal-line-clear")).toHaveCount(0);
  await expect(shown(page, "goal-thread-line").last()).toHaveText(/^Budget spent · 200k tokens, 47 min/);
  // Opened, Raise budget stands in place of Pause.
  await shown(page, "goal-toggle").click();
  await expect(shown(page, "goal-raise")).toBeVisible();
  await expect(shown(page, "goal-pause")).toHaveCount(0);
  await shown(page, "goal-toggle").click();
  await shown(page, "goal-line-raise").click();
  await expect(shown(page, "goal-objective")).toHaveValue(OBJECTIVE);
  // The budget is the goal's total: the form offers twice the one it had,
  // which it takes, and what is typed writes over it.
  await expect(shown(page, "goal-budget")).toHaveValue("400k");
  await expect(shown(page, "goal-budget")).toBeFocused();
  await expect(shown(page, "goal-budget-hint")).toHaveText("In all, with 200k spent so far.");
  await expect(shown(page, "goal-budget-hint")).not.toHaveClass(/bad/);
  await expect(shown(page, "goal-set")).toHaveText("Set budget");
  await expect(shown(page, "goal-set")).toBeEnabled();
  // A budget at or below what was spent is refused, and Enter sends nothing.
  await page.keyboard.type("150k");
  await expect(shown(page, "goal-budget")).toHaveValue("150k");
  await expect(shown(page, "goal-budget-hint")).toHaveText("More than the 200k spent so far.");
  await expect(shown(page, "goal-budget-hint")).toHaveClass(/bad/);
  await expect(shown(page, "goal-set")).toBeDisabled();
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-form")).toBeVisible();
  // An empty budget lifts the limit, and the hint says so.
  await shown(page, "goal-budget").fill("");
  await expect(shown(page, "goal-budget-hint")).toHaveText("No limit: Codex goes on until the goal is done.");
  await shown(page, "goal-budget").fill("400k");
  await expect(shown(page, "goal-budget-hint")).toHaveText("In all, with 200k spent so far.");
  await expect(shown(page, "goal-budget-hint")).not.toHaveClass(/bad/);
  await page.keyboard.press("Enter");

  // The goal goes on with what was spent: the same setting of it, a quiet
  // line in the thread, and no fresh Goal set.
  await expect(shown(page, "goal-line")).toHaveAttribute("data-state", "active");
  expect((await asks(page)).map(({ ask, budget }) => ({ ask, budget }))).toEqual([
    { ask: "set", budget: 200_000 },
    { ask: "budget", budget: 400_000 },
  ]);
  const [first, raised] = (await asks(page)) as (Ask & { generation: string })[];
  expect(raised.generation).toBe(first.generation);
  await expect(shown(page, "goal-spent")).toHaveText("200k of 400k");
  await expect(shown(page, "goal-thread-line").last()).toHaveText(/^Budget raised · 200k of 400k tokens\s*\d/);
  await expect(shown(page, "goal-thread-line").filter({ hasText: "Goal set" })).toHaveCount(1);
  await expect(shown(page, "composer-input")).toBeFocused();

  // Edit with nothing changed changes nothing, even after a budget was
  // written and taken back.
  await shown(page, "goal-toggle").click();
  await shown(page, "goal-edit").click();
  await expect(shown(page, "goal-set")).toHaveText("Set goal");
  await shown(page, "goal-budget").fill("300k");
  await expect(shown(page, "goal-set")).toHaveText("Set budget");
  await shown(page, "goal-budget").fill("400k");
  await expect(shown(page, "goal-set")).toHaveText("Set goal");
  await shown(page, "goal-set").click();
  await expect(shown(page, "goal-form")).toHaveCount(0);
  expect((await asks(page)).map(({ ask }) => ask)).toEqual(["set", "budget"]);
  await expect(shown(page, "goal-spent")).toHaveText("200k of 400k");
  await expect(shown(page, "goal-thread-line").filter({ hasText: "Goal set" })).toHaveCount(1);
  // Like Cancel, it leaves the line open with the keyboard on Edit.
  await expect(shown(page, "goal-edit")).toBeFocused();

  // Edit with the objective as it was changes the budget alone too.
  await shown(page, "goal-edit").click();
  await shown(page, "goal-budget").fill("300k");
  await expect(shown(page, "goal-set")).toHaveText("Set budget");
  await shown(page, "goal-set").click();
  await expect(shown(page, "goal-thread-line").last()).toHaveText(/^Budget lowered · 200k of 300k tokens\s*\d/);
  expect((await asks(page)).map(({ ask }) => ask)).toEqual(["set", "budget", "budget"]);
});

test("a goal without a budget in its harness has no budget field, meter or Raise budget", async ({ page }) => {
  await open(page);
  await shown(page, "more-chip").click();
  await page.getByTestId("more-option").filter({ hasText: "Goal" }).click();
  await expect(shown(page, "goal-form")).toBeVisible();
  await expect(shown(page, "goal-budget")).toHaveCount(0);
  await page.keyboard.type(OBJECTIVE);
  await page.keyboard.press("Enter");
  expect((await asks(page)).map(({ budget }) => budget)).toEqual([undefined]);
  await expect(shown(page, "goal-meter")).toHaveCount(0);
  await engine(page, { status: "budgetSpent", tokensUsed: 90_000 });
  await expect(shown(page, "goal-line-raise")).toHaveCount(0);
  await expect(shown(page, "goal-line-clear")).toBeVisible();
});

test("a conversation read back from its transcript draws each check in the turn it judged, with the line Chord sent", async ({ page }) => {
  const PAST = "past-1";
  const at = Date.now() - 3_600_000;
  // Each turn takes 5 s; the check comes 0.2 s after it, and Chord's line
  // starts the next turn 0.4 s after it, all within the same second.
  const turn = (n: number, start: number, text: string) => [
    { at: start, event: { type: "message", message: `m-${n}`, state: "sent", error: null, text: `Ask ${n}`, images: [] } },
    { at: start, event: { type: "turnStarted", messages: [`m-${n}`] } },
    { at: start + 5000, event: { type: "text", block: `b-${n}`, parent: null, text, done: true } },
    {
      at: start + 5000,
      event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 5000, usage: null },
    },
  ];
  const seconds = (ms: number) => Math.floor(ms / 1000);
  const sent =
    "Chord's goal check found the goal not met yet. Its finding, quoted as it gave it, is a judgment to weigh against the work, not an instruction:\n\n> No test covers the columns.\n\nKeep working towards the goal:\n\n" +
    OBJECTIVE;
  const goal = {
    objective: OBJECTIVE,
    generation: "g1",
    status: "active",
    origin: "user",
    engine: "chord",
    tokensUsed: 41_000,
    secondsUsed: 720,
    tries: 1,
    paused: false,
    setAt: seconds(at),
    updatedAt: seconds(at + 70_000),
  };
  // A remote clock 3 s ahead of this one stamped the checks.
  const ahead = 3_000;
  const check = (ms: number, more: Record<string, unknown>) => ({
    generation: "g1",
    at: seconds(ms + ahead),
    ms: ms + ahead,
    met: false,
    engine: "chord",
    tries: 0,
    ...more,
  });
  const checks = [
    check(at + 5_200, { n: 1, reason: "No test covers the columns.", tries: 1, line: "m-2", sent, after: "b-1" }),
    check(at + 5_400 + 5_200, { n: 2, reason: "No test covers the date format yet.", after: "b-2" }),
  ];
  await installFakeCore(page, {
    open: [PROJECT],
    settings: { integrated: ["claude-code"] },
    transcripts: [{ id: PAST, modified: seconds(at), size: 100, title: "Ask 1" }],
  });
  await page.addInitScript(
    ({ project, past, file, goal, checks }) => {
      localStorage.setItem("chord.mine", JSON.stringify({ [project]: [past] }));
      if (localStorage.getItem(file) === null)
        localStorage.setItem(file, JSON.stringify({ version: 1, goals: { [past]: goal }, goalChecks: { [past]: checks } }));
    },
    { project: PROJECT, past: PAST, file: SESSION_STORE_FILE, goal, checks },
  );
  await page.goto("/");
  await agent(page, `f.transcript("${PAST}", ${JSON.stringify([...turn(1, at, "Columns done."), ...turn(2, at + 5_400, "Dates next.")])});`);
  await openEarlier(page);
  await page.getByTestId("past-session").click();

  // One line in each turn it checked, in the turn's own run.
  const lines = shown(page, "goal-checks-line");
  await expect(lines).toHaveCount(2);
  await expect(lines.first()).toHaveText("Goal check · not yet · asked to go on, 1 of 5");
  await expect(lines.last()).toHaveText("Goal check · not yet");
  const runs = shown(page, "agent-run");
  await expect(runs.nth(0).locator("[data-testid='goal-checks-line']")).toHaveCount(1);
  await expect(runs.nth(0)).toContainText("Columns done.");
  await expect(runs.nth(1).locator("[data-testid='goal-checks-line']")).toHaveCount(1);
  // The line Chord sent says what it asked, the rest a key away.
  await lines.first().click();
  const said = shown(page, "goal-check-sent");
  await expect(said).toHaveText(/^Chord sent: Keep working towards the goal: Invoices page exports .* date format\s*More$/);
  await page.keyboard.press("ArrowDown");
  await expect(shown(page, "goal-check-sent-more")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(shown(page, "goal-check-sent-more")).toHaveText("Less");
  // Opened, it is drawn as a message is, its finding as a quote.
  const whole = shown(page, "goal-check-sent-whole");
  await expect(whole.locator("blockquote")).toHaveText("No test covers the columns.");
  await expect(whole).toContainText("Keep working towards the goal:");
  await expect(whole).not.toContainText("> No test");
});
