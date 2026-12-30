import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// Picking a team partway through a session: the list offers the teams
// after the first message too, a team picked leads from there at once,
// and while its run is on, leaving it for another team or an agent ends
// the run first, asked once in the run's line.

type Call = { method: string; options?: Record<string, unknown> };

const SHIP = {
  name: "Ship with checks",
  build: "Developer",
  members: [{ agent: "Developer" }, { agent: "Security reviewer" }, { agent: "Reviewer" }],
  gates: [
    { who: "Security reviewer", when: "plan" },
    { who: "Reviewer", when: "change" },
  ],
};
const SOLO = { name: "Solo with a review", members: [{ agent: "Reviewer" }], gates: [{ who: "Reviewer", when: "change" }] };

const chip = (page: Page, which: string) => page.locator(`[data-testid='${which}-chip']:visible`);
const option = (page: Page, name: string | RegExp) => page.getByTestId("agent-option").filter({ hasText: name });
const starts = async (page: Page) =>
  (await page.evaluate(() => (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls)).filter(
    (call) => call.method === "start",
  );
const ended = (page: Page) =>
  page.evaluate(() => (window as unknown as { __runsEnded?: { token: string }[] }).__runsEnded ?? []);
const token = async (page: Page) => (await starts(page)).at(-1)!.options!.token as string;

/** A session that worked as Developer for one turn, at rest, with the
    fixture's three files changed and not committed. */
async function underWay(page: Page, keepIntegrated = false) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [SHIP, SOLO] }, keepIntegrated });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await chip(page, "more").click();
  await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  await option(page, /^Developer/).click();
  await page.getByTestId("composer-input").fill("Add refresh tokens to API sessions");
  await page.keyboard.press("Enter");
  await page.evaluate(() => {
    const f = (window as unknown as { __integrated: { calls: Call[]; turn: (id: string, text: string) => void } }).__integrated;
    const id = (f.calls.filter((call) => call.method === "start").at(-1) as unknown as { id: string }).id;
    f.turn(id, "Refresh tokens now rotate on every use. Nothing is committed yet.");
  });
  await expect(page.getByTestId("agent-text").last()).toContainText("Nothing is committed yet");
}

/** Tells the window the run the lead leads stands so, as the core would. */
async function runIs(page: Page, lead: string, team: object, state: { approved?: boolean; handedOver?: boolean } = {}) {
  await page.evaluate(
    ([lead, team, state]) => {
      const t = team as { gates: { who: string; when: string }[] };
      const w = window as unknown as { __runs?: Record<string, unknown>; __runChanged: (c: { lead: string }) => void };
      (w.__runs ??= {})[lead] = {
        run: { lead, team, folder: "/projects/demo", base: "abc", at: 1_790_000_000 },
        plan: state.approved ? { version: 1, text: "## Plan", paths: [], hash: "h", at: 1 } : null,
        places: [
          { folder: "/projects/demo", base: "abc", start: "abc", head: "def", tree: { ok: "t" }, change: { ok: "c" }, changed: { ok: ["src/lib.rs"] }, merged: false },
        ],
        gone: [],
        paths: [],
        gates: t.gates.map((gate, index) => ({
          gate: { id: index + 1, who: gate.who, when: gate.when, touches: null, rounds: 3, added: false },
          standing: state.handedOver || (state.approved && gate.when === "plan") ? "approved" : "waiting",
          asks: 0,
          atLimit: false,
          reason: `${gate.who} has not reviewed the ${gate.when}`,
          verdict: null,
          waiver: null,
          kept: null,
          folders: [],
        })),
        members: [],
        handedOver: state.handedOver ? { line: "Refresh tokens rotate", at: 1_790_000_100 } : null,
        line: "",
        buildingHeld: null,
        handingOverHeld: null,
        uncommittedHeld: null,
        waitsForTheUser: false,
      };
      w.__runChanged({ lead });
    },
    [lead, team, state] as const,
  );
  await expect(page.getByTestId("gate-line")).toHaveAttribute("data-step", /.+/);
  if (state.handedOver) await expect(page.getByTestId("gate-line")).toHaveAttribute("data-step", "done");
}

/** Opens the agent list, from the plus where no agent shows. */
async function openList(page: Page) {
  if ((await chip(page, "agent").count()) === 0) {
    await chip(page, "more").click();
    await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  } else await chip(page, "agent").click();
  await expect(page.getByTestId("agent-menu")).toBeVisible();
}

/** Picks a team in the list, mid-session, and waits for the session to
    start again leading it. */
async function join(page: Page, name: string) {
  const before = (await starts(page)).length;
  await chip(page, "agent").click();
  await option(page, name).click();
  await expect.poll(async () => (await starts(page)).length).toBeGreaterThan(before);
}

test("mid-session the list offers the teams under the agents, the preview saying what a pick does", async ({ page }) => {
  await underWay(page);
  await chip(page, "agent").click();
  await expect(page.getByTestId("agent-menu-heading")).toHaveText("Agent, from your next message");
  await expect(page.getByTestId("agent-menu-section")).toHaveText("Teams");
  // No team leads, so there is nothing to leave for no agent.
  await expect(option(page, "No agent")).toHaveCount(0);
  await expect(option(page, /^Developer/)).toHaveAttribute("aria-checked", "true");

  await option(page, "Ship with checks").hover();
  const preview = page.getByTestId("team-preview");
  await expect(preview).toBeVisible();
  await expect(page.getByTestId("team-preview-row").first()).toHaveText(/^\s*Lead\s*This session\s*$/);
  await expect(page.getByTestId("team-preview-note")).toHaveText([
    "Begins here. The 3 uncommitted files count as its change.",
    "This session then reads only; Developer builds.",
  ]);
  const menu = (await page.getByTestId("agent-menu").boundingBox())!;
  const beside = (await page.getByTestId("agent-menu-beside").boundingBox())!;
  expect(beside.x).toBeGreaterThanOrEqual(menu.x + menu.width);

  // A team with no builder says only where it begins.
  await option(page, "Solo with a review").hover();
  await expect(page.getByTestId("team-preview-note")).toHaveText(["Begins here. The 3 uncommitted files count as its change."]);
});

test("a team picked mid-session leads from there at once, keeping the model and dropping the agent", async ({ page }) => {
  await underWay(page);
  const model = await chip(page, "model").textContent();
  const was = await starts(page);
  await join(page, "Ship with checks");

  // Nothing is asked: the session is resumed leading the team, which the
  // core begins anew from here, and a run it led is not ended first.
  const last = (await starts(page)).at(-1)!.options!;
  expect(last).toMatchObject({ team: "Ship with checks", token: was.at(-1)!.options!.token });
  expect(last.session).toBeTruthy();
  expect(last.again).toBeUndefined();
  expect(last.fromHere).toBe(true);
  expect(await ended(page)).toEqual([]);
  await expect(page.getByTestId("gate-end-ask")).toHaveCount(0);

  await expect(page.getByTestId("team-line")).toHaveText(/^Leads Ship with checks from here, \S+ \d{1,2}:\d{2}(?: [AP]M)?$/);
  await expect(chip(page, "agent")).toHaveText("Ship with checks");
  await expect(chip(page, "agent")).toBeEnabled();
  await expect(chip(page, "agent")).toHaveAttribute("title", "The team this session leads");
  await expect(chip(page, "model")).toHaveText(model!);
  await expect(chip(page, "mode")).toHaveText("Reads only");
  // The line under the thread sits under what was said before it.
  const said = (await page.getByTestId("agent-text").last().boundingBox())!;
  const line = (await page.getByTestId("team-line").boundingBox())!;
  expect(line.y).toBeGreaterThan(said.y + said.height);

  // Its run, read, says on its Build row what it already holds.
  await runIs(page, await token(page), SHIP);
  await expect(page.getByTestId("composer-input")).toHaveAttribute("placeholder", "Reply to the lead");
  await expect(page.getByTestId("gate-line-why")).toHaveText("Lead writes the plan");
  await page.getByTestId("gate-line-toggle").click();
  await expect(page.getByTestId("run-build-before")).toHaveText("Already holds the 3 files changed before the team joined");
  await expect(page.getByTestId("run-build-before")).toBeVisible();
});

test("while a run is on, another team is asked once in the run's line, and Cancel keeps all as it was", async ({ page }) => {
  await underWay(page);
  await join(page, "Ship with checks");
  const lead = await token(page);
  await runIs(page, lead, SHIP, { approved: true });

  await chip(page, "agent").click();
  // The list adds No agent at the top, and the team in use has the tick.
  await expect(page.getByTestId("agent-option").first()).toHaveText(/No agent/);
  await expect(option(page, "Ship with checks")).toHaveAttribute("aria-checked", "true");
  await expect(option(page, /^Developer/)).toHaveAttribute("aria-checked", "false");
  await option(page, "Solo with a review").hover();
  await expect(page.getByTestId("team-preview-row").first()).toHaveText(/^\s*Lead\s*This session\s*$/);
  await expect(page.getByTestId("team-preview-note")).toHaveText([
    "Ends the run of Ship with checks first. Reviewer has not approved its change.",
    "Then begins here, with what is not committed as its change.",
  ]);

  const before = (await starts(page)).length;
  await option(page, "Solo with a review").click();
  const ask = page.getByTestId("gate-end-ask");
  await expect(ask).toHaveText(
    /End this run\? Reviewer has not approved the change, and the run no longer waits for it\. Solo with a review begins here\./,
  );
  await expect(page.getByTestId("gate-end-confirm")).toHaveText("End and switch");
  await expect(page.getByTestId("gate-end-confirm")).toBeFocused();
  // Over the line, inside the conversation.
  const strip = (await page.getByTestId("gate-line").boundingBox())!;
  const box = (await ask.boundingBox())!;
  expect(box.y + box.height).toBeLessThanOrEqual(strip.y + 1);

  await page.getByTestId("gate-end-cancel").click();
  await expect(ask).toHaveCount(0);
  await expect(chip(page, "agent")).toHaveText("Ship with checks");
  expect((await starts(page)).length).toBe(before);
  expect(await ended(page)).toEqual([]);
});

test("switched, the run ends first and the next team leads from there, in one line", async ({ page }) => {
  await underWay(page);
  await join(page, "Ship with checks");
  const lead = await token(page);
  await runIs(page, lead, SHIP, { approved: true });

  const before = (await starts(page)).length;
  await chip(page, "agent").click();
  await option(page, "Solo with a review").click();
  await page.getByTestId("gate-end-confirm").click();
  await expect.poll(async () => (await starts(page)).length).toBeGreaterThan(before);
  expect(await ended(page)).toEqual([{ project: PROJECT, token: lead }]);
  const last = (await starts(page)).at(-1)!.options!;
  expect(last).toMatchObject({ team: "Solo with a review", token: lead, fromHere: true });
  expect(last.again).toBeUndefined();

  await expect(page.getByTestId("team-line").last()).toHaveText(
    /^Left Ship with checks, leads Solo with a review from here, \S+ \d{1,2}:\d{2}(?: [AP]M)?$/,
  );
  await expect(page.getByTestId("team-line")).toHaveCount(2);
  await expect(chip(page, "agent")).toHaveText("Solo with a review");
  // Solo has no builder, so the session no longer reads only.
  await expect(chip(page, "mode")).toHaveCount(0);
  await runIs(page, lead, SOLO);
  await expect(page.getByTestId("run-approvals-plan")).toHaveCount(0);
  await expect(page.getByTestId("gate-line-why")).toHaveText("Lead writes the plan");
});

test("an agent picked while a run is on asks End run; after the hand-over it leaves without asking", async ({ page }) => {
  await underWay(page);
  await join(page, "Ship with checks");
  const lead = await token(page);
  await runIs(page, lead, SHIP, { approved: true });

  await chip(page, "agent").click();
  await option(page, /^Developer/).click();
  await expect(page.getByTestId("gate-end-ask")).toHaveText(/End this run\?.*This session works as Developer from your next message\./);
  await expect(page.getByTestId("gate-end-confirm")).toHaveText("End run");
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("gate-end-ask")).toHaveCount(0);

  // Handed over, the run ends without asking.
  await runIs(page, lead, SHIP, { approved: true, handedOver: true });
  const before = (await starts(page)).length;
  await chip(page, "agent").click();
  await option(page, /^Developer/).click();
  await expect(page.getByTestId("gate-end-ask")).toHaveCount(0);
  await expect.poll(async () => (await starts(page)).length).toBeGreaterThan(before);
  expect(await ended(page)).toEqual([{ project: PROJECT, token: lead }]);
  expect((await starts(page)).at(-1)!.options!.team).toBeUndefined();
  await expect(page.getByTestId("team-line").last()).toHaveText(/^Left Ship with checks here, \S+ \d{1,2}:\d{2}(?: [AP]M)?$/);
  await expect(chip(page, "agent")).toHaveText("Developer");
  await expect(page.getByTestId("gate-line")).toHaveCount(0);
  await expect(page.getByTestId("composer-input")).not.toHaveAttribute("placeholder", "Reply to the lead");
});

test("no agent picked over a team mid-session leaves it, and the teams wait while a turn runs", async ({ page }) => {
  await underWay(page);
  await join(page, "Ship with checks");
  const lead = await token(page);
  // No run read: nothing is asked.
  await chip(page, "agent").click();
  await option(page, "No agent").click();
  await expect.poll(async () => (await ended(page)).length).toBe(1);
  await expect(page.getByTestId("team-line").last()).toHaveText(/^Left Ship with checks here/);
  expect((await starts(page)).at(-1)!.options).toMatchObject({ token: lead });

  // While a turn runs, a team cannot be taken up yet, and says so.
  await page.mouse.move(0, 0);
  await page.getByTestId("composer-input").fill("Keep going");
  await page.keyboard.press("Enter");
  await page.evaluate(() => {
    const f = (window as unknown as { __integrated: { calls: Call[]; startTurn: (id: string) => void } }).__integrated;
    f.startTurn((f.calls.filter((call) => call.method === "start").at(-1) as unknown as { id: string }).id);
  });
  await openList(page);
  await expect(option(page, "Ship with checks")).toHaveAttribute("aria-disabled", "true");
  await expect(option(page, "Ship with checks")).toContainText("Once this turn ends");
  await option(page, "Ship with checks").hover();
  await expect(page.getByTestId("team-preview-note")).toHaveText(["Can be picked once this turn ends."]);
});

test("the teams wait while the agent waits on an answer, and say to answer it first", async ({ page }) => {
  await underWay(page);
  await page.mouse.move(0, 0);
  await page.getByTestId("composer-input").fill("Keep going");
  await page.keyboard.press("Enter");
  await page.evaluate(() => {
    const f = (
      window as unknown as {
        __integrated: {
          calls: Call[];
          startTurn: (id: string) => void;
          question: (id: string, questions: object[]) => string;
        };
      }
    ).__integrated;
    const id = (f.calls.filter((call) => call.method === "start").at(-1) as unknown as { id: string }).id;
    f.startTurn(id);
    f.question(id, [{ header: null, question: "Which store?", options: [], multiple: false }]);
  });
  await expect(page.getByTestId("question").getByText("Which store?")).toBeVisible();
  await openList(page);
  await expect(option(page, "Ship with checks")).toHaveAttribute("aria-disabled", "true");
  await expect(option(page, "Ship with checks")).toContainText("Answer the agent first");
  await option(page, "Ship with checks").hover();
  await expect(page.getByTestId("team-preview-note")).toHaveText(["Can be picked once you answer the agent."]);
});

test("a team taken up mid-session is led again after a reload, its Build row still saying what it holds", async ({ page }) => {
  await underWay(page);
  await join(page, "Ship with checks");
  const lead = await token(page);
  await page.reload();
  await expect.poll(async () => (await starts(page)).length).toBeGreaterThan(0);
  const last = (await starts(page)).at(-1)!.options!;
  expect(last).toMatchObject({ team: "Ship with checks", again: true, token: lead });
  expect(last.fromHere).toBeUndefined();
  await expect(chip(page, "agent")).toHaveText("Ship with checks");
  await runIs(page, lead, SHIP);
  await expect(page.getByTestId("gate-line-why")).toHaveText("Lead writes the plan");
  await page.getByTestId("gate-line-toggle").click();
  await expect(page.getByTestId("run-build-before")).toHaveText("Already holds the 3 files changed before the team joined");
});

test("a team left mid-session stays left after a reload, its ended run not led again", async ({ page }) => {
  await underWay(page);
  await join(page, "Ship with checks");
  const lead = await token(page);
  await chip(page, "agent").click();
  await option(page, "No agent").click();
  await expect.poll(async () => (await ended(page)).length).toBe(1);
  await expect(page.getByTestId("team-line").last()).toHaveText(/^Left Ship with checks here/);
  await page.reload();
  await expect.poll(async () => (await starts(page)).length).toBeGreaterThan(0);
  const last = (await starts(page)).at(-1)!.options!;
  expect(last).toMatchObject({ token: lead });
  expect(last.team).toBeUndefined();
  expect(last.again).toBeUndefined();
  // No agent and no team: the agent chip makes way for the plus.
  await expect(chip(page, "agent")).toHaveCount(0);
});

test("the switch ask closes once a turn starts, and nothing of the pick is made", async ({ page }) => {
  await underWay(page);
  await join(page, "Ship with checks");
  const lead = await token(page);
  await runIs(page, lead, SHIP, { approved: true });
  const before = (await starts(page)).length;
  await chip(page, "agent").click();
  await option(page, /^Developer/).click();
  await expect(page.getByTestId("gate-end-ask")).toBeVisible();
  await page.evaluate(() => {
    const f = (window as unknown as { __integrated: { calls: Call[]; startTurn: (id: string) => void } }).__integrated;
    f.startTurn((f.calls.filter((call) => call.method === "start").at(-1) as unknown as { id: string }).id);
  });
  await expect(page.getByTestId("gate-end-ask")).toHaveCount(0);
  expect((await starts(page)).length).toBe(before);
  expect(await ended(page)).toEqual([]);
  await expect(chip(page, "agent")).toHaveText("Ship with checks");
  const configured = await page.evaluate(
    () => (window as unknown as { __integrated: { calls: { method: string; settings?: { readsOnly?: boolean } }[] } }).__integrated.calls,
  );
  expect(configured.slice(-3).filter((call) => call.method === "configure" && call.settings?.readsOnly === false)).toEqual([]);
});

const LINE_TIME = String.raw`, \S+ \d{1,2}:\d{2}(?: [AP]M)?$`;

test("a switch quit before its start went through begins the team picked from here, not the run it left", async ({ page }) => {
  await underWay(page);
  await join(page, "Ship with checks");
  const lead = await token(page);
  await runIs(page, lead, SHIP, { approved: true });
  // The start after the end is still on its way when the app is quit.
  await page.evaluate(() => ((window as unknown as { __startHeld?: boolean }).__startHeld = true));
  await chip(page, "agent").click();
  await option(page, "Solo with a review").click();
  await page.getByTestId("gate-end-confirm").click();
  await expect.poll(async () => (await ended(page)).length).toBe(1);
  await expect(page.getByTestId("team-line").last()).toHaveText(
    new RegExp(`^Left Ship with checks, leads Solo with a review from here${LINE_TIME}`),
  );

  await page.reload();
  await expect.poll(async () => (await starts(page)).length).toBeGreaterThan(0);
  const last = (await starts(page)).at(-1)!.options!;
  expect(last).toMatchObject({ team: "Solo with a review", fromHere: true, token: lead });
  expect(last.again).toBeUndefined();
  await expect(chip(page, "agent")).toHaveText("Solo with a review");
  await expect(page.getByTestId("team-line").last()).toHaveText(
    new RegExp(`^Left Ship with checks, leads Solo with a review from here${LINE_TIME}`),
  );
  // Once that start went through, the next leads the run it began.
  await page.reload();
  await expect.poll(async () => (await starts(page)).length).toBeGreaterThan(0);
  expect((await starts(page)).at(-1)!.options).toMatchObject({ team: "Solo with a review", again: true, token: lead });
});

test("a switch quit before its run ended keeps its line once the next start from here goes through", async ({ page }) => {
  await underWay(page);
  await join(page, "Ship with checks");
  const lead = await token(page);
  await runIs(page, lead, SHIP, { approved: true });
  // The end of the run is still on its way when the app is quit.
  await page.evaluate(() => ((window as unknown as { __runEndHeld?: boolean }).__runEndHeld = true));
  await chip(page, "agent").click();
  await option(page, "Solo with a review").click();
  await page.getByTestId("gate-end-confirm").click();
  await expect(page.getByTestId("team-line")).toHaveCount(1);

  await page.evaluate(() => delete (window as unknown as { __runEndHeld?: boolean }).__runEndHeld);
  await page.reload();
  await expect.poll(async () => (await starts(page)).length).toBeGreaterThan(0);
  expect((await starts(page)).at(-1)!.options).toMatchObject({ team: "Solo with a review", fromHere: true, token: lead });
  await expect(chip(page, "agent")).toHaveText("Solo with a review");
  await expect(page.getByTestId("team-line").last()).toHaveText(
    new RegExp(`^Left Ship with checks, leads Solo with a review from here${LINE_TIME}`),
  );
  await page.reload();
  await expect.poll(async () => (await starts(page)).length).toBeGreaterThan(0);
  await expect(page.getByTestId("team-line").last()).toHaveText(
    new RegExp(`^Left Ship with checks, leads Solo with a review from here${LINE_TIME}`),
  );
  await expect(page.getByTestId("team-line")).toHaveCount(2);
});

test("a switch whose run could not be ended draws no line and keeps the run as it stood, after a reload too", async ({ page }) => {
  await underWay(page);
  await join(page, "Ship with checks");
  const lead = await token(page);
  await runIs(page, lead, SHIP, { approved: true });
  await page.evaluate(() => ((window as unknown as { __runEndFails?: string }).__runEndFails = "The run store is busy."));
  await chip(page, "agent").click();
  await option(page, "Solo with a review").click();
  await page.getByTestId("gate-end-confirm").click();
  await expect(page.getByText("The run store is busy.", { exact: false })).toBeVisible();
  await expect(page.getByTestId("team-line")).toHaveCount(1);
  await expect(page.getByTestId("team-line")).toHaveText(new RegExp(`^Leads Ship with checks from here${LINE_TIME}`));
  expect(await ended(page)).toEqual([]);

  // Tried again, it leads the run it led.
  await page.evaluate(() => delete (window as unknown as { __runEndFails?: string }).__runEndFails);
  const before = (await starts(page)).length;
  await page.getByRole("button", { name: "Try again" }).click();
  await expect.poll(async () => (await starts(page)).length).toBeGreaterThan(before);
  expect((await starts(page)).at(-1)!.options).toMatchObject({ team: "Ship with checks", again: true, token: lead });
  await expect(chip(page, "agent")).toHaveText("Ship with checks");

  await page.reload();
  await expect.poll(async () => (await starts(page)).length).toBeGreaterThan(0);
  expect((await starts(page)).at(-1)!.options).toMatchObject({ team: "Ship with checks", again: true, token: lead });
  await expect(chip(page, "agent")).toHaveText("Ship with checks");
  await expect(page.getByTestId("team-line")).toHaveCount(1);
  await expect(page.getByTestId("team-line")).toHaveText(new RegExp(`^Leads Ship with checks from here${LINE_TIME}`));
  await runIs(page, lead, SHIP);
  await page.getByTestId("gate-line-toggle").click();
  await expect(page.getByTestId("run-build-before")).toHaveText("Already holds the 3 files changed before the team joined");
});

test("the thread's team lines are drawn again after a reload, each where it stood", async ({ page }) => {
  await underWay(page, true);
  await join(page, "Ship with checks");
  const lead = await token(page);
  await page.getByTestId("composer-input").fill("Write the plan");
  await page.keyboard.press("Enter");
  await page.evaluate(() => {
    const f = (window as unknown as { __integrated: { calls: Call[]; turn: (id: string, text: string) => void } }).__integrated;
    const id = (f.calls.filter((call) => call.method === "start").at(-1) as unknown as { id: string }).id;
    f.turn(id, "The plan is written.");
  });
  await expect(page.getByTestId("agent-text").last()).toContainText("The plan is written");
  await runIs(page, lead, SHIP, { approved: true, handedOver: true });
  await chip(page, "agent").click();
  await option(page, "Solo with a review").click();
  await expect.poll(async () => (await ended(page)).length).toBe(1);
  await expect(page.getByTestId("team-line")).toHaveCount(2);
  const before = await page.getByTestId("team-line").allTextContents();

  await page.reload();
  await expect(page.getByTestId("agent-text").last()).toContainText("The plan is written");
  await expect(page.getByTestId("team-line")).toHaveCount(2);
  expect(await page.getByTestId("team-line").allTextContents()).toEqual(before);
  // Joined between the first answer and the next message, switched after
  // the answer to it.
  const [joined, switched] = await page.getByTestId("team-line").all();
  const [first, second] = await page.getByTestId("agent-text").all();
  const asked = page.getByTestId("user-message").filter({ hasText: "Write the plan" });
  const box = async (locator: typeof joined) => (await locator.boundingBox())!;
  expect((await box(joined)).y).toBeGreaterThan((await box(first)).y + (await box(first)).height);
  expect((await box(joined)).y + (await box(joined)).height).toBeLessThanOrEqual((await box(asked)).y);
  expect((await box(switched)).y).toBeGreaterThan((await box(second)).y + (await box(second)).height);
  // Solo with a review has no builder, so the session it leads reads more
  // than reads only, after the reload as before it.
  await expect(chip(page, "agent")).toHaveText("Solo with a review");
  await expect(chip(page, "mode")).toHaveCount(0);
});

test("going back past a team line keeps it, as a reload draws it, the team staying on", async ({ page }) => {
  await underWay(page, true);
  await page.getByTestId("composer-input").fill("Rotate them on use");
  await page.keyboard.press("Enter");
  await page.evaluate(() => {
    const f = (window as unknown as { __integrated: { calls: Call[]; turn: (id: string, text: string) => void } }).__integrated;
    const id = (f.calls.filter((call) => call.method === "start").at(-1) as unknown as { id: string }).id;
    f.turn(id, "They rotate on use.");
  });
  await expect(page.getByTestId("agent-text").last()).toContainText("They rotate on use");
  await join(page, "Ship with checks");
  await page.getByTestId("composer-input").fill("Write the plan");
  await page.keyboard.press("Enter");
  await page.evaluate(() => {
    const f = (window as unknown as { __integrated: { calls: Call[]; turn: (id: string, text: string) => void } }).__integrated;
    const id = (f.calls.filter((call) => call.method === "start").at(-1) as unknown as { id: string }).id;
    f.turn(id, "The plan is written.");
  });
  await expect(page.getByTestId("agent-text").last()).toContainText("The plan is written");

  const message = page.getByTestId("user-message").filter({ hasText: "Rotate them on use" });
  await message.hover();
  await message.getByTestId("go-back-here").click();
  await page.getByTestId("composer-input").press("Enter");
  await expect(page.getByTestId("rewound")).toBeVisible();
  await expect(page.getByTestId("user-message")).toHaveCount(1);
  await expect(page.getByTestId("team-line")).toHaveText(new RegExp(`^Leads Ship with checks from here${LINE_TIME}`));
  await expect(chip(page, "agent")).toHaveText("Ship with checks");
  const said = (await page.getByTestId("agent-text").last().boundingBox())!;
  const line = (await page.getByTestId("team-line").boundingBox())!;
  expect(line.y).toBeGreaterThan(said.y + said.height);

  await page.reload();
  await expect(chip(page, "agent")).toHaveText("Ship with checks");
  await expect(page.getByTestId("team-line")).toHaveCount(1);
  await expect(page.getByTestId("team-line")).toHaveText(new RegExp(`^Leads Ship with checks from here${LINE_TIME}`));
});
