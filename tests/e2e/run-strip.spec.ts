import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// A team's run, as it moves: the steps above the composer, the step on the
// lead's row in the sessions pane, and what each member's row says it does.

const team = {
  name: "Ship with checks",
  build: "Developer",
  members: [{ agent: "Developer", models: [{ harness: "claude-code", model: "sonnet-5-5" }] }, { agent: "Security reviewer" }, { agent: "Reviewer" }],
  gates: [
    { who: "Security reviewer", when: "plan" },
    { who: "Reviewer", when: "change" },
  ],
};

type Call = { method: string; options?: Record<string, unknown> };

const tokens = (page: Page) =>
  page.evaluate(() =>
    (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls
      .filter((call) => call.method === "start")
      .map((call) => call.options?.token as string),
  );

interface Gate {
  who: string;
  when: "plan" | "change";
  standing?: string;
  atLimit?: boolean;
  asks?: number;
}

/** Tells the window the run stands so. */
async function tell(
  page: Page,
  lead: string,
  state: {
    plan?: boolean;
    changed?: boolean;
    merged?: boolean;
    gates: Gate[];
    members?: { token: string; agent: string }[];
    handedOver?: { line: string; at: number } | null;
  },
) {
  await page.evaluate(
    ([lead, state, team]) => {
      const w = window as unknown as {
        __runs?: Record<string, unknown>;
        __runChanged: (changed: { lead: string }) => void;
      };
      (w.__runs ??= {})[lead] = {
        run: { lead, team, folder: "/projects/demo", base: "abc", at: 1_790_000_000 },
        plan: state.plan ? { version: 1, text: "## Plan\n\nRotate the refresh tokens.", paths: [], hash: "h", at: 1 } : null,
        places: [
          {
            folder: "/projects/demo",
            base: "abc",
            start: "abc",
            head: "def",
            tree: { ok: "tree" },
            change: { ok: "change" },
            changed: { ok: state.changed ? ["src/tokens.ts"] : [] },
            merged: state.merged ?? false,
          },
        ],
        gone: [],
        paths: [],
        gates: state.gates.map((gate, index) => ({
          gate: { id: index + 1, who: gate.who, when: gate.when, touches: null, rounds: 3, added: false },
          standing: gate.standing ?? "waiting",
          asks: gate.asks ?? 0,
          atLimit: gate.atLimit ?? false,
          reason: `${gate.who} has not reviewed the ${gate.when}`,
          verdict: null,
          waiver: null,
          kept: null,
          folders: [],
        })),
        members: state.members ?? [],
        handedOver: state.handedOver ?? null,
        line: "",
        buildingHeld: null,
        handingOverHeld: null,
        uncommittedHeld: null,
        waitsForTheUser: false,
      };
      w.__runChanged({ lead });
    },
    [lead, state, team] as const,
  );
}

async function lead(page: Page, settings: Record<string, unknown> = {}) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [team], ...settings } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  await page.getByTestId("agent-option").filter({ hasText: "Ship with checks" }).click();
  await page.getByTestId("composer-input").fill("Add refresh tokens to API sessions");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await tokens(page)).length).toBeGreaterThan(0);
  return (await tokens(page)).at(-1)!;
}

/** Has the lead start a member, and says the member's token. */
async function join(page: Page) {
  await page.evaluate(
    (project) =>
      (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
        id: "o-1",
        tool: "start",
        arguments: { project, prompt: "Read the plan", name: "Security reviewer" },
        cwd: project,
        session: "integrated-session-1",
      }),
    PROJECT,
  );
  await expect(page.getByTestId("started-session")).toBeVisible();
  await expect.poll(async () => (await tokens(page)).length).toBeGreaterThan(1);
  return (await tokens(page)).at(-1)!;
}

const plan = { who: "Security reviewer", when: "plan" } as const;
const change = { who: "Reviewer", when: "change" } as const;

test("the strip and the lead's row name the step as the run moves", async ({ page }) => {
  const own = await lead(page);
  const strip = page.getByTestId("gate-line");
  const row = page.getByTestId("session-step");

  await tell(page, own, { gates: [plan, change] });
  await expect(strip).toHaveAttribute("data-step", "plan");
  await expect(page.getByTestId("gate-line-why")).toContainText("the plan");
  await expect(row).toHaveText("Plan");
  await expect(page.getByTestId("session-team")).toHaveText("Ship with checks");

  await tell(page, own, { plan: true, gates: [plan, change] });
  await expect(strip).toHaveAttribute("data-step", "planGates");
  await expect(page.getByTestId("run-approvals-plan")).toHaveText("0 of 1");
  await expect(row).toHaveText("Plan · 0 of 1");

  const approved = { ...plan, standing: "approved" };
  await tell(page, own, { plan: true, changed: true, gates: [approved, { ...change, atLimit: true, asks: 3 }] });
  await expect(page.getByTestId("gate-line-why")).toHaveText("Reviewer asked for changes 3 times");
  await expect(row).toHaveText("Waits for you");
  await page.getByTestId("run-waive").click();
  await expect(page.getByTestId("gate-waive-why")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("run-waive")).toBeFocused();

  // Open, it is the team's flow top to bottom, above the composer.
  await page.getByTestId("gate-line-toggle").click();
  const ys: number[] = [];
  for (const id of ["run-step-plan", "run-step-build", "run-step-hand-over"])
    ys.push((await page.getByTestId(id).boundingBox())!.y);
  expect(ys).toEqual([...ys].sort((a, b) => a - b));
  await expect(page.getByTestId("run-step-build")).toContainText("Developer");
  await expect(page.getByTestId("run-step-build")).toContainText("Sonnet 5.5");
  const box = await strip.boundingBox();
  const composer = await page.getByTestId("composer-input").boundingBox();
  expect(box!.y + box!.height).toBeLessThanOrEqual(composer!.y);

  await page.getByTestId("run-plan-open").click();
  await expect(page.getByTestId("run-plan")).toContainText("Rotate the refresh tokens.");
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("run-plan-open")).toBeFocused();

  await tell(page, own, { plan: true, changed: true, gates: [approved, { ...change, standing: "approved" }] });
  await expect(strip).toHaveAttribute("data-step", "handOver");
  await expect(page.getByTestId("run-step-hand-over")).toHaveAttribute("aria-current", "step");
  await page.getByTestId("gate-line-toggle").click();
  await expect(page.getByTestId("gate-line-toggle")).toHaveAccessibleName(/^Handing over\. Lead/);

  await tell(page, own, { plan: true, changed: true, merged: true, gates: [approved, { ...change, standing: "approved" }] });
  await expect(strip).toHaveAttribute("data-step", "done");
});

test("a lead's hand-over makes the run done before its work is merged, with its line", async ({ page }) => {
  const own = await lead(page);
  const strip = page.getByTestId("gate-line");
  const row = page.getByTestId("session-step");
  const gates = [{ ...plan, standing: "approved" }, { ...change, standing: "approved" }];

  await tell(page, own, { plan: true, changed: true, gates });
  await expect(strip).toHaveAttribute("data-step", "handOver");
  await expect(row).toHaveText("Hand over");

  const line = "Opened pull request #12 with the refresh tokens";
  await tell(page, own, { plan: true, changed: true, gates, handedOver: { line, at: 1_790_000_100 } });
  await expect(strip).toHaveAttribute("data-step", "done");
  await expect(page.getByTestId("gate-line-why")).toHaveText("Done · handed over");
  await expect(page.getByTestId("gate-line-why")).toHaveAttribute("title", `Done · handed over: ${line}`);
  await expect(row).toHaveText("Done · handed over");
  await expect(strip).toHaveCSS("height", "32px");
  await expect(page.getByTestId("run-track").getByText("Hand over")).toBeVisible();

  await page.getByTestId("gate-line-toggle").click();
  const said = page.getByTestId("run-hand-over-line");
  await expect(said).toBeVisible();
  await expect(said).toHaveText(`Handed over: ${line}`);
  const step = await page.getByTestId("run-step-hand-over").boundingBox();
  const box = await said.boundingBox();
  expect(box!.y).toBeGreaterThanOrEqual(step!.y);
  expect(box!.y + box!.height).toBeLessThanOrEqual(step!.y + step!.height + 1);

  // The core drops the hand-over once the work moves on.
  await tell(page, own, { plan: true, changed: true, gates: [gates[0], change] });
  await expect(strip).toHaveAttribute("data-step", "changeGates");
  await expect(said).toBeHidden();
  await expect(row).toHaveText("Build · 0 of 1");
});

test("a narrow column keeps the current step and folds every completed step to a check", async ({ page }) => {
  const own = await lead(page);
  const strip = page.getByTestId("gate-line");
  const track = page.getByTestId("run-track");
  const gates = [{ ...plan, standing: "approved" }, { ...change, atLimit: true, asks: 3 }];
  await tell(page, own, { plan: true, changed: true, gates });
  await expect(page.getByTestId("run-waive")).toBeVisible();
  await strip.evaluate(node => node.style.width = "520px");
  await expect(track.locator('[data-state="done"]:visible')).toHaveCount(3);
  await expect(track.getByText("Build")).toBeHidden();
  await expect(track.getByText("Hand over")).toBeVisible();
  await strip.evaluate(node => node.style.width = "340px");
  await expect(track.locator("[data-state]:visible")).toHaveCount(1);
  await expect(track.getByText("0 of 1")).toBeVisible();
  await expect(page.getByTestId("gate-line-toggle")).toHaveAccessibleName(/Plan.*Build.*Hand over/);

  await tell(page, own, { plan: true, changed: true, merged: true, gates: [gates[0], { ...change, standing: "approved" }] });
  await expect(strip).toHaveAttribute("data-step", "done");
  await expect(track.locator('[data-state="done"]:visible svg')).toHaveCount(5);
  await expect(strip).toHaveCSS("height", "32px");
});

test("a lead that is not running leaves the steps without a state", async ({ page }) => {
  const own = await lead(page);
  const member = await join(page);
  await tell(page, own, { plan: true, gates: [plan, change], members: [{ token: member, agent: "Security reviewer" }] });
  // The run is shown in a member's view, as an ended lead's has no strip.
  await page.evaluate(
    ([own, member]) => {
      const w = window as unknown as { __runs: Record<string, unknown> };
      w.__runs[member] = w.__runs[own];
    },
    [own, member] as const,
  );
  await page.getByTestId("started-session").click();
  const strip = page.locator("[data-testid='gate-line']:visible");
  await strip.getByTestId("gate-line-toggle").click();
  await expect(strip.getByTestId("run-step-build")).toContainText("after the plan");

  await page.evaluate((own) => {
    type Started = { method: string; id: string; options?: { token?: string } };
    const fake = (window as unknown as { __integrated: { calls: Started[]; stop: (id: string) => void } }).__integrated;
    fake.stop(fake.calls.findLast((call) => call.method === "start" && call.options?.token === own)!.id);
  }, own);
  await expect(strip).not.toHaveAttribute("data-step");
  await expect(strip.getByTestId("run-step-build")).not.toContainText("after the plan");
  await expect(strip.getByTestId("gate-rows")).not.toContainText("not yet");
  await strip.evaluate((node) => ((node as HTMLElement).style.maxWidth = "420px"));
  await expect(strip.getByTestId("run-track").getByText("Hand over")).toBeHidden();

  // A recorded hand-over needs no live lead to be true, so it is marked.
  const line = "Opened pull request #12 with the refresh tokens, rotated on every refresh";
  await tell(page, own, {
    plan: true,
    changed: true,
    gates: [{ ...plan, standing: "approved" }, { ...change, standing: "approved" }],
    members: [{ token: member, agent: "Security reviewer" }],
    handedOver: { line, at: 1_790_000_100 },
  });
  await page.evaluate(
    ([own, member]) => {
      const w = window as unknown as { __runs: Record<string, unknown>; __runChanged: (changed: { lead: string }) => void };
      w.__runs[member] = w.__runs[own];
      w.__runChanged({ lead: own });
    },
    [own, member] as const,
  );
  await expect(strip).toHaveAttribute("data-step", "done");
  await expect(page.getByTestId("session-step")).toHaveText("Done · handed over");
  // In a narrow column the line wraps, whole, in the opened steps.
  const said = strip.getByTestId("run-hand-over-line");
  await expect(said).toHaveText(`Handed over: ${line}`);
  const lines = await said.evaluate((node) => node.clientHeight / parseFloat(getComputedStyle(node).lineHeight));
  expect(Math.round(lines)).toBeGreaterThanOrEqual(2);
  expect(await said.evaluate((node) => node.scrollHeight <= node.clientHeight)).toBe(true);
});

for (const look of ["modern", "terminal"]) {
  for (const appearance of ["light", "dark"]) {
    test(`a member's row says what it is doing, ${look} ${appearance}`, async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 760 });
      const own = await lead(page, { look, appearance });
      const member = await join(page);
      await tell(page, own, {
        plan: true,
        gates: [plan, change],
        members: [{ token: member, agent: "Security reviewer" }],
      });
      await expect(page.getByTestId("started-doing")).toHaveText("reading the plan");
      await expect(page.getByTestId("session-step")).toContainText("0 of 1");
      await page.getByTestId("gate-line-toggle").click();
      await expect(page.getByTestId("gate-standing").first()).toHaveText("Reading");
      await expect(page.locator("[data-testid='composer-input']:visible")).toHaveAttribute("placeholder", "Reply to the lead");
    });
  }
}

test("one line stands above the composer: the team's flow until the first message, then the run", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [team] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  await page.getByTestId("agent-option").filter({ hasText: "Ship with checks" }).click();
  const preview = page.getByTestId("team-track");
  const strip = page.getByTestId("gate-line");
  await expect(preview).toBeVisible();

  // A run read before anything is said does not add a second line.
  await expect.poll(async () => (await tokens(page)).length).toBeGreaterThan(0);
  await tell(page, (await tokens(page)).at(-1)!, { gates: [plan, change] });
  await expect(preview).toBeVisible();
  await expect(strip).toHaveCount(0);
  const before = (await preview.boundingBox())!;

  await page.getByTestId("composer-input").fill("Add refresh tokens to API sessions");
  await page.keyboard.press("Enter");
  await tell(page, (await tokens(page)).at(-1)!, { gates: [plan, change] });
  await expect(strip).toBeVisible();
  await expect(preview).toHaveCount(0);
  const after = (await strip.boundingBox())!;
  expect([after.x, after.width, after.height]).toEqual([before.x, before.width, before.height]);
});

test("a lead with a goal shows the run and the goal in one box, each opening on its own", async ({ page }) => {
  const own = await lead(page);
  await tell(page, own, { plan: true, changed: true, gates: [{ ...plan, standing: "approved" }, change] });
  const strip = page.getByTestId("gate-line");
  await expect(strip).toBeVisible();
  const alone = (await strip.boundingBox())!;

  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Goal" }).click();
  await page.keyboard.type("Invoices page exports the filtered rows as CSV, with tests");
  await page.keyboard.press("Enter");
  const goal = page.getByTestId("goal-line");
  await expect(goal).toBeVisible();

  // One box as wide as the run's line was: the run on top, the goal under
  // it with a rule between, and only the box drawn around them.
  const box = page.getByTestId("lead-box");
  const [outer, run, line, composer] = await Promise.all([box, strip, goal, page.getByTestId("composer-input")].map((one) => one.boundingBox()));
  expect([outer!.x, outer!.width]).toEqual([alone.x, alone.width]);
  expect([run!.x, run!.width, line!.x, line!.width]).toEqual([outer!.x, outer!.width, outer!.x, outer!.width]);
  expect(Math.abs(run!.y - outer!.y)).toBeLessThan(1);
  expect(Math.abs(line!.y - (run!.y + run!.height))).toBeLessThan(1);
  expect(Math.abs(line!.y + line!.height - (outer!.y + outer!.height))).toBeLessThan(1);
  expect(outer!.y + outer!.height).toBeLessThan(composer!.y);
  const drawn = (one: typeof box) => one.evaluate((el) => getComputedStyle(el).boxShadow);
  // The ring a colour draws inside the box, resolved where the box's own
  // colours are, to hold its computed ring against.
  const ring = (colour: string) =>
    box.evaluate((el, colour) => {
      const probe = document.createElement("i");
      probe.style.boxShadow = `inset 0 0 0 1px ${colour}`;
      el.append(probe);
      const resolved = getComputedStyle(probe).boxShadow;
      probe.remove();
      return resolved;
    }, colour);
  expect(await drawn(box)).toBe(await ring("var(--divider, var(--rule))"));
  expect(await drawn(strip)).toBe("none");
  expect(await drawn(goal)).toBe("none");
  expect(await goal.evaluate((el) => getComputedStyle(el).borderTopWidth)).toBe("1px");

  // The goal opens under its own line, inside the box; the run stays closed.
  await page.getByTestId("goal-toggle").click();
  const body = page.getByTestId("goal-body");
  await expect(body).toBeVisible();
  await expect(page.getByTestId("gate-rows")).toHaveCount(0);
  const [opened, runNow, goalBar, inside] = await Promise.all(
    [box, strip, page.getByTestId("goal-toggle"), body].map((one) => one.boundingBox()),
  );
  expect(runNow!.height).toBe(run!.height);
  expect(goalBar!.y).toBeGreaterThanOrEqual(runNow!.y + runNow!.height);
  expect(inside!.y).toBeGreaterThan(goalBar!.y + goalBar!.height - 1);
  expect(inside!.y + inside!.height).toBeLessThanOrEqual(opened!.y + opened!.height + 1);
  await page.keyboard.press("Escape");
  await expect(body).toHaveCount(0);

  // The run opens on its steps, still above the goal's line.
  await page.getByTestId("gate-line-toggle").click();
  await expect(page.getByTestId("gate-rows")).toBeVisible();
  const [rows, goalLine] = await Promise.all([page.getByTestId("gate-rows"), goal].map((one) => one.boundingBox()));
  expect(rows!.y + rows!.height).toBeLessThanOrEqual(goalLine!.y + 1);

  // A goal stopped short draws the box in the warm colour; the run's own
  // line keeps none of its own.
  await page.getByTestId("gate-line-toggle").click();
  await page.evaluate((project) => {
    const w = window as unknown as {
      __goalAsks: { conversation: string }[];
      __goalEngine: (p: string, c: string, x: unknown) => void;
    };
    w.__goalEngine(project, w.__goalAsks[0]!.conversation, { status: "stopped", tries: 5 });
  }, PROJECT);
  await expect(goal).toHaveAttribute("data-state", "stopped");
  expect(await drawn(box)).toBe(await ring("color-mix(in srgb, var(--dormant) 55%, var(--divider, var(--rule)))"));
  expect(await drawn(goal)).toBe("none");

  // Writing the goal again draws the box in the softer accent.
  await page.getByTestId("goal-toggle").click();
  await page.getByTestId("goal-edit").click();
  await expect(page.getByTestId("goal-form")).toBeVisible();
  expect(await drawn(box)).toBe(await ring("color-mix(in srgb, var(--accent) 60%, var(--divider, var(--rule)))"));
});

test("an agent added to the team while its run goes is started by the lead", async ({ page }) => {
  const designer = {
    title: "Designer",
    description: "Draws the screens.\n\nYou draw each screen before it is built.",
    model: null,
    effort: null,
    readsOnly: true,
  };
  const own = await lead(page, { agents: [designer] });
  await tell(page, own, { plan: true, gates: [{ ...plan, standing: "approved" }, change] });

  const ask = (id: string, agent: string) =>
    page.evaluate(
      ([project, id, agent]) =>
        (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
          id,
          tool: "start",
          arguments: { project, prompt: "Draw the token page", name: `Page by ${agent}`, agent },
          cwd: project,
          session: "integrated-session-1",
        }),
      [PROJECT, id, agent],
    );
  const answer = (id: string) =>
    page.evaluate(
      (id) =>
        (
          (window as unknown as { __conductAnswers?: { id: string; content: string | null; error: string | null }[] })
            .__conductAnswers ?? []
        ).find((one) => one.id === id) ?? null,
      id,
    );

  await ask("o-1", "Designer");
  await expect.poll(async () => (await answer("o-1"))?.error).toContain("the team has now: Developer, Security reviewer, Reviewer.");
  await expect(page.getByTestId("started-session")).toHaveCount(0);

  // The user adds the agent to the team, the run still going.
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-agents").click();
  await page.getByTestId("team-row").filter({ hasText: "Ship with checks" }).click();
  await page.getByTestId("team-member-add").click();
  await page.getByTestId("team-member-option").filter({ hasText: "Designer" }).click();
  await page.getByTestId("team-save").click();
  await expect(page.getByTestId("team-editor")).toHaveCount(0);
  await page.keyboard.press("Escape");

  await ask("o-2", "Designer");
  await expect(page.getByTestId("started-session")).toBeVisible();
  await expect.poll(async () => (await answer("o-2"))?.content).toBeTruthy();
  const started = await page.evaluate(
    () =>
      (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls
        .filter((call) => call.method === "start")
        .at(-1)?.options,
  );
  expect(started).toMatchObject({ joining: { by: own, agent: "Designer" }, readsOnly: true });

  // The run's steps stand as they did.
  await expect(page.getByTestId("run-approvals-plan")).toHaveText("1");
});

test("a lead at work is told once its turn ends of an agent added to its team, as Chord's message", async ({ page }) => {
  const own = await lead(page, {
    agents: [{ title: "Designer", description: "Draws the screens.", model: null, effort: null, readsOnly: true }],
  });
  await tell(page, own, { plan: true, gates: [{ ...plan, standing: "approved" }, change] });
  // The window knows the agents the run began with.
  await expect.poll(() => page.evaluate(() => localStorage.getItem("chord.leadAgents") ?? "")).toContain("Reviewer");
  const sends = () =>
    page.evaluate(() =>
      (window as unknown as { __integrated: { calls: { method: string; id?: string; text?: string }[] } }).__integrated.calls.filter(
        (call) => call.method === "send",
      ),
    );
  const id = (await sends()).at(-1)!.id!;
  const sent = async () => (await sends()).filter((call) => call.id === id).map((call) => call.text ?? "");
  const before = (await sent()).length;

  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-agents").click();
  await page.getByTestId("team-row").filter({ hasText: "Ship with checks" }).click();
  await page.getByTestId("team-member-add").click();
  await page.getByTestId("team-member-option").filter({ hasText: "Designer" }).click();
  await page.getByTestId("team-save").click();
  await expect(page.getByTestId("team-editor")).toHaveCount(0);
  await page.keyboard.press("Escape");

  // Its turn goes on with nothing sent into it.
  expect(await sent()).toHaveLength(before);
  await page.evaluate(
    (id) =>
      (window as unknown as { __integrated: { turn: (id: string, text: string) => void } }).__integrated.turn(id, "The plan is approved."),
    id,
  );
  const line =
    'The team you lead, "Ship with checks", changed: "Designer" was added, and this run can start it from now on. The agents it can start now: "Developer", "Security reviewer", "Reviewer" and "Designer". The gates tool says what each runs on.';
  await expect.poll(async () => (await sent()).slice(before)).toHaveLength(1);
  expect((await sent()).at(-1)).toMatch(/^From Chord, not the user/);
  expect((await sent()).at(-1)?.split("\n").slice(1)).toEqual([line]);

  // The thread shows it as Chord's, not the user's.
  const message = page.locator("[data-testid='conversation']:visible").getByTestId("user-message").last();
  await expect(message).toHaveAttribute("data-from", "workbench");
  await expect(message.locator(".bubble")).toHaveText(line);
  await expect(message.locator(".bubble")).toBeInViewport();
});
