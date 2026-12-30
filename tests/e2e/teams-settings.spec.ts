import { expect, test, type Page } from "@playwright/test";
import { PROJECT, SETTINGS_FILE, installFakeCore } from "./fake";

/**
 * The teams on the Agents settings page: those in use are listed over the
 * agents, and a team is made, changed and removed there as its flow, Lead,
 * Plan, Build and Hand over, the first change writing the whole list as
 * the file's own and leaving its workflows be.
 */

const AGENT = "section[data-pane='agent']";

const file = (page: Page) =>
  page.evaluate((key) => JSON.parse(localStorage.getItem(key) ?? "null"), SETTINGS_FILE);

async function openAgents(page: Page) {
  await expect(page.locator(AGENT)).toBeVisible();
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-agents").click();
  await expect(page.getByTestId("settings-agents")).toBeVisible();
}

const SHIP = {
  name: "Ship with checks",
  build: "Developer",
  members: [{ agent: "Researcher" }, { agent: "Developer" }, { agent: "Reviewer" }],
  gates: [
    { who: "Researcher", when: "plan" },
    { who: "Reviewer", when: "change" },
  ],
};

test("lists the teams the workflows give, and the first change keeps them all", async ({ page }) => {
  const workflows = [{ name: "Mine", steps: [] }];
  await installFakeCore(page, { settings: { workflows } });
  await page.addInitScript((ship) => {
    (window as unknown as { __teamsInUse: unknown[] }).__teamsInUse = [ship];
  }, SHIP);
  await page.goto("/");
  await openAgents(page);

  const row = page.getByTestId("team-row");
  await expect(row).toHaveCount(1);
  await expect(row).toContainText("Ship with checks");
  await expect(row).toContainText("Developer builds, Researcher and Reviewer approve");

  await page.getByTestId("team-new").click();
  await expect(page.getByTestId("team-name")).toBeFocused();
  await page.getByTestId("team-save").click();
  await expect(page.getByTestId("team-problem")).toHaveText("A team needs a name.");
  await page.getByTestId("team-name").fill("Infra");

  // An approval of the plan is added under Plan: it opens on who
  // approves, those that only read first, and puts the one picked on the
  // team.
  await page.locator("[data-testid='team-gate-add'][data-when='plan']").click();
  const who = page.getByTestId("team-who-option");
  await expect(who.first()).toContainText("Researcher");
  await expect(who.nth(4)).toContainText("Developer");
  await page.getByTestId("team-who-option").filter({ hasText: "Cloud architect" }).click();
  const gate = page.getByTestId("team-gate");
  await expect(gate).toHaveCount(1);
  await expect(gate).toHaveAttribute("data-when", "plan");
  await expect(gate.getByTestId("team-gate-who")).toHaveText("Cloud architect");
  await expect(gate.getByTestId("team-gate-who")).toBeFocused();
  // An agent that approves has a step, so it is not among those the lead
  // can also call.
  await expect(page.getByTestId("team-member")).toHaveCount(0);
  const plan = await page.locator("[data-testid='team-step'][data-step='plan']").boundingBox();
  const build = await page.locator("[data-testid='team-step'][data-step='build']").boundingBox();
  const approval = await gate.boundingBox();
  expect(approval!.y).toBeGreaterThan(plan!.y);
  expect(approval!.y).toBeLessThan(build!.y);

  // The ⋯ is named for its approval, and opened by Enter it puts the
  // keyboard in its paths field.
  await expect(page.getByTestId("team-gate-more")).toHaveAccessibleName(
    "More for Cloud architect's approval of the plan",
  );
  await page.getByTestId("team-gate-more").focus();
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("team-gate-touches")).toBeFocused();
  // The core says what will not do, a path outside the project too.
  await page.getByTestId("team-gate-touches").fill("infra/**, /etc");
  await page.getByTestId("team-gate-touches-done").click();
  await page.getByTestId("team-save").click();
  await expect(page.getByTestId("team-problem")).toHaveText(
    'Cloud architect\'s approval in Infra holds for paths in the project, such as infra/**, not "/etc".',
  );
  await page.getByTestId("team-gate-more").click();
  await page.getByTestId("team-gate-touches").fill("infra/**, deploy/*.yml");
  await page.getByTestId("team-gate-touches").press("Enter");
  await expect(page.getByTestId("team-gate-cond")).toHaveText("only infra/** or deploy/*.yml");
  await expect(page.getByTestId("team-problem")).toHaveCount(0);

  await page.getByTestId("team-member-add").click();
  await page.getByTestId("team-member-option").filter({ hasText: "Developer" }).click();
  await expect(page.getByTestId("team-member")).toHaveAttribute("data-agent", "Developer");
  await page.getByTestId("team-save").click();

  await expect(row).toHaveCount(2);
  await expect(page.locator("[data-team='Infra']")).toContainText("Lead builds, Cloud architect approves some plans");
  await expect(page.locator("[data-team='Infra']")).toBeFocused();
  await expect.poll(() => file(page)).toMatchObject({
    workflows,
    teams: [
      SHIP,
      {
        name: "Infra",
        members: [{ agent: "Cloud architect" }, { agent: "Developer" }],
        gates: [{ who: "Cloud architect", when: "plan", touches: ["infra/**", "deploy/*.yml"] }],
      },
    ],
  });
});

test("an agent left with no step is one the lead can also call, taken off there, and a team is removed", async ({
  page,
}) => {
  await installFakeCore(page, { settings: { teams: [SHIP] } });
  await page.goto("/");
  await openAgents(page);

  await page.locator("[data-team='Ship with checks']").click();
  // Every agent plans, builds or approves.
  await expect(page.getByTestId("team-member")).toHaveCount(0);
  await expect(page.getByTestId("team-build")).toHaveText("Developer");

  // Building left to the lead keeps Developer on the team, to call.
  await page.getByTestId("team-build").click();
  await page.getByTestId("team-step-option").filter({ hasText: "The lead" }).click();
  await expect(page.getByTestId("team-build")).toHaveText("The lead");
  await expect(page.getByTestId("team-build")).toBeFocused();
  await expect(page.getByTestId("team-build-model")).toHaveCount(0);
  await expect(page.getByTestId("team-member")).toHaveAttribute("data-agent", "Developer");

  // An approval removed leaves its agent on the team too.
  const change = page.locator("[data-testid='team-gate'][data-when='change']");
  await change.getByTestId("team-gate-more").click();
  await page.getByTestId("team-gate-remove").click();
  await expect(change).toHaveCount(0);
  await expect(page.locator("[data-testid='team-gate-add'][data-when='change']")).toBeFocused();
  await expect(page.getByTestId("team-member")).toHaveCount(2);
  const reviewer = page.locator("[data-testid='team-member'][data-agent='Reviewer']").getByTestId("team-member-remove");
  await expect(reviewer).toHaveAttribute("aria-label", "Take Reviewer off the team");
  await reviewer.click();
  await expect(page.getByTestId("team-member")).toHaveCount(1);

  await page.getByTestId("team-save").click();
  await expect(page.locator("[data-team='Ship with checks']")).toContainText("Lead builds, Researcher approves");
  await expect
    .poll(async () => (await file(page))?.teams)
    .toEqual([
      {
        name: "Ship with checks",
        members: [{ agent: "Researcher" }, { agent: "Developer" }],
        gates: [{ who: "Researcher", when: "plan" }],
      },
    ]);

  await page.locator("[data-team='Ship with checks']").click();
  await page.getByTestId("team-more").click();
  await page.getByTestId("team-more-option").click();
  await page.getByTestId("team-remove-ask-confirm").click();
  await expect(page.getByTestId("team-row")).toHaveCount(0);
  await expect(page.getByTestId("team-new")).toHaveText("Blank team");
  await expect.poll(async () => (await file(page))?.teams).toEqual([]);
});

test("the lead, who plans and who builds are picked with their models, and a lead that only reads may not build", async ({
  page,
}) => {
  await installFakeCore(page, { settings: { teams: [SHIP] } });
  await page.goto("/");
  await openAgents(page);
  await page.locator("[data-team='Ship with checks']").click();

  // The lead runs as an agent that only reads, and Build is left to it:
  // the core's reason stands under Build at once, and Save keeps nothing.
  await page.getByTestId("team-lead").click();
  await page.getByTestId("team-step-option").filter({ hasText: "Researcher" }).click();
  await expect(page.getByTestId("team-lead")).toHaveText("Researcher");
  await page.getByTestId("team-build").click();
  // Build offers the agents that only read last, and they cannot be picked.
  // Each is one line: the lead with its agent, one that only reads with
  // a short word on why.
  const reads = page.getByTestId("team-step-option").filter({ hasText: /^Reviewer/ });
  await expect(reads).toHaveAttribute("aria-disabled", "true");
  await expect(reads.getByTestId("team-step-option-end")).toHaveText("reads only");
  await expect(
    page.getByTestId("team-step-option").filter({ hasText: "The lead" }).getByTestId("team-step-option-end"),
  ).toHaveText("As Researcher");
  await expect(page.getByTestId("team-step-menu").locator(".about")).toHaveCount(0);
  await page.getByTestId("team-step-option").filter({ hasText: "The lead" }).click();
  const why = page.locator("[data-testid='team-problem'][data-step='build']");
  await expect(why).toHaveText(
    "The lead of Ship with checks works as Researcher, which only reads, so Ship with checks needs another agent to build.",
  );
  const build = await page.locator("[data-testid='team-step'][data-step='build']").boundingBox();
  const firstChange = await page.locator("[data-testid='team-gate'][data-when='change']").boundingBox();
  const said = await why.boundingBox();
  expect(said!.y).toBeGreaterThan(build!.y);
  expect(said!.y).toBeLessThan(firstChange!.y);
  await expect(page.getByTestId("team-build")).toHaveAccessibleDescription(
    "The lead of Ship with checks works as Researcher, which only reads, so Ship with checks needs another agent to build.",
  );
  await page.getByTestId("team-save").click();
  await expect(page.getByTestId("team-editor")).toBeVisible();

  // Developer builds again, on Sonnet; Tester plans and joins the team.
  await page.getByTestId("team-build").click();
  await page.getByTestId("team-step-option").filter({ hasText: "Developer" }).click();
  await expect(why).toHaveCount(0);
  await page.getByTestId("team-build-model").click();
  await page.getByTestId("team-model-option").filter({ hasText: /^Sonnet/ }).click();
  await expect(page.getByTestId("team-build-model")).toHaveText("Sonnet");
  await page.getByTestId("team-plan").click();
  await page.getByTestId("team-step-option").filter({ hasText: "Tester" }).click();
  await expect(page.getByTestId("team-plan")).toHaveText("Tester");
  await expect(page.getByTestId("team-member")).toHaveCount(0);
  await page.getByTestId("team-lead-model").click();
  await page.getByTestId("team-model-option").filter({ hasText: /^Opus/ }).click();
  await expect(page.getByTestId("team-lead-model")).toHaveText("Opus");

  // An approver who also plans is allowed, with a quiet hint under Plan.
  await page.locator("[data-testid='team-gate-add'][data-when='plan']").click();
  await page.getByTestId("team-who-option").filter({ hasText: "Tester" }).click();
  await expect(page.locator("[data-testid='team-hint'][data-step='plan']")).toHaveText(
    "Tester both plans and approves the plan.",
  );

  await page.getByTestId("team-save").click();
  await expect(page.getByTestId("team-editor")).toHaveCount(0);
  await expect(page.locator("[data-team='Ship with checks']")).toContainText("Developer builds, 3 agents approve");
  await expect(page.locator("[data-team='Ship with checks']").getByTestId("team-row-model")).toHaveText("Opus");
  await expect
    .poll(async () => (await file(page))?.teams)
    .toEqual([
      {
        ...SHIP,
        lead: { agent: "Researcher", models: [{ harness: "claude-code", model: "opus" }] },
        plan: "Tester",
        members: [
          { agent: "Researcher" },
          { agent: "Developer", models: [{ harness: "claude-code", model: "sonnet" }] },
          { agent: "Reviewer" },
          { agent: "Tester" },
        ],
        gates: [...SHIP.gates, { who: "Tester", when: "plan" }],
      },
    ]);
});

test("picking the model in use keeps a step's list of models, and another replaces it", async ({ page }) => {
  const models = [
    { harness: "claude-code", model: "sonnet" },
    { harness: "claude-code", model: "opus" },
  ];
  const team = {
    ...SHIP,
    members: [{ agent: "Researcher" }, { agent: "Developer", models }, { agent: "Reviewer" }],
  };
  await installFakeCore(page, { settings: { teams: [team] } });
  await page.goto("/");
  await openAgents(page);
  await page.locator("[data-team='Ship with checks']").click();

  const pick = page.getByTestId("team-build-model");
  await expect(pick).toHaveText("Sonnet +1");
  await pick.click();
  await expect(page.getByTestId("team-model-menu-note")).toHaveText(
    "Now: Sonnet, then Opus. Picking another replaces both.",
  );
  await page.getByTestId("team-model-option").filter({ hasText: /^Sonnet/ }).click();
  await expect(page.getByTestId("team-model-menu")).toHaveCount(0);
  await expect(pick).toHaveText("Sonnet +1");
  await expect(pick).toBeFocused();

  await pick.click();
  await page.getByTestId("team-model-option").filter({ hasText: /^Opus/ }).click();
  await expect(pick).toHaveText("Opus");
  await page.getByTestId("team-save").click();
  await expect(page.getByTestId("team-editor")).toHaveCount(0);
  await expect
    .poll(async () => (await file(page))?.teams?.[0]?.members?.[1])
    .toEqual({ agent: "Developer", models: [{ harness: "claude-code", model: "opus" }] });
});

test("in the narrowest window a long agent name stays inside its column", async ({ page }) => {
  const long = "Infrastructure and cloud platform security reviewer";
  await page.setViewportSize({ width: 706, height: 560 });
  await installFakeCore(page, {
    settings: {
      teams: [
        {
          name: "Long names",
          plan: long,
          build: long,
          members: [{ agent: long }],
          gates: [{ who: long, when: "change" }],
        },
      ],
    },
  });
  await page.goto("/");
  await openAgents(page);
  await page.locator("[data-team='Long names']").click();

  const box = async (selector: string) => (await page.locator(selector).boundingBox())!;
  for (const step of ["plan", "build"]) {
    const pick = await box(`[data-testid='team-${step}']`);
    const end = await box(`[data-testid='team-step'][data-step='${step}'] .e`);
    expect(pick.x + pick.width).toBeLessThanOrEqual(end.x);
  }
  const who = await box("[data-testid='team-gate-who']");
  const more = await box("[data-testid='team-gate-more']");
  expect(who.x + who.width).toBeLessThanOrEqual(more.x);
});

test("a long lead agent leaves the lead's name whole in Who builds, its words at the end cut short", async ({ page }) => {
  const long = "Principal infrastructure and cloud platform security reviewer";
  await installFakeCore(page, {
    settings: {
      teams: [
        {
          name: "Long lead",
          lead: { agent: long, models: [{ harness: "claude-code", model: "opus" }] },
          members: [{ agent: "Developer" }],
          gates: [],
        },
      ],
    },
  });
  await page.goto("/");
  await openAgents(page);
  await page.locator("[data-team='Long lead']").click();

  for (const step of ["plan", "build"]) {
    await page.getByTestId(`team-${step}`).click();
    const menu = page.getByTestId("team-step-menu");
    const lead = page.getByTestId("team-step-option").filter({ hasText: "The lead" });
    await expect(lead.getByTestId("team-step-option-end")).toHaveText(`As ${long}, Opus`);
    // The name keeps its whole width, and nothing runs past the menu.
    const name = lead.locator(".nm");
    expect(await name.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    const end = await lead.getByTestId("team-step-option-end").evaluate((el) => el.scrollWidth > el.clientWidth);
    expect(end).toBe(true);
    const nameBox = (await name.boundingBox())!;
    const endBox = (await lead.getByTestId("team-step-option-end").boundingBox())!;
    const menuBox = (await menu.boundingBox())!;
    expect(nameBox.x + nameBox.width).toBeLessThanOrEqual(endBox.x);
    expect(endBox.x + endBox.width).toBeLessThanOrEqual(menuBox.x + menuBox.width);
    expect(await menu.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.keyboard.press("Escape");
  }
});

test("a long agent that only reads keeps its reads only and lock in Who builds, its name cut short", async ({
  page,
}) => {
  const long = "Principal infrastructure and cloud platform security reviewer";
  await installFakeCore(page, {
    settings: {
      agents: [{ title: long, description: "Reviews the platform.", model: null, effort: null, readsOnly: true }],
      teams: [{ name: "Long reader", members: [{ agent: "Developer" }], gates: [] }],
    },
  });
  await page.goto("/");
  await openAgents(page);
  await page.locator("[data-team='Long reader']").click();

  await page.getByTestId("team-build").click();
  const menu = page.getByTestId("team-step-menu");
  const row = page.getByTestId("team-step-option").filter({ hasText: long.slice(0, 20) });
  await expect(row).toHaveAttribute("aria-disabled", "true");
  await expect(row.getByTestId("team-step-option-end")).toHaveText("reads only");
  // The name gives way: the words and the lock stand whole inside the row.
  const name = row.locator(".nm");
  expect(await name.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
  expect(await row.getByTestId("team-step-option-end").evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  const rowBox = (await row.boundingBox())!;
  const nameBox = (await name.boundingBox())!;
  const lock = (await row.getByTestId("team-step-option-lock").boundingBox())!;
  expect(lock.width).toBeGreaterThan(0);
  expect(nameBox.x + nameBox.width).toBeLessThanOrEqual(lock.x);
  expect(lock.x + lock.width).toBeLessThanOrEqual(rowBox.x + rowBox.width);
  expect(await menu.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});

test("with no teams, the starters are offered to add, then a blank one", async ({ page }) => {
  await installFakeCore(page, { settings: { teams: [] } });
  await page.goto("/");
  await openAgents(page);

  const starters = page.getByTestId("team-starter");
  await expect(starters).toHaveCount(3);
  await expect(starters.nth(0)).toContainText("Solo with a review");
  await expect(starters.nth(0)).toContainText("Lead builds, Reviewer approves");
  await expect(starters.nth(1)).toContainText("Quick fix");
  await expect(starters.nth(2)).toContainText("Ship with checks");
  await expect(starters.nth(2)).toContainText("Developer builds, up to 3 agents approve");
  await expect(page.getByTestId("team-new")).toHaveText("Blank team");
  await expect(page.getByTestId("team-about")).toBeVisible();

  // Two presses before the core answers add it once.
  await starters.nth(0).evaluate((starter: HTMLElement) => {
    starter.click();
    starter.click();
  });
  const solo = page.locator("[data-testid='team-row'][data-team='Solo with a review']");
  await expect(solo).toBeFocused();
  await expect(starters).toHaveCount(0);
  await expect(page.getByTestId("team-new")).toHaveText("New team");
  await expect
    .poll(async () => (await file(page))?.teams)
    .toEqual([{ name: "Solo with a review", members: [{ agent: "Reviewer" }], gates: [{ who: "Reviewer", when: "change" }] }]);

  // A blank team opens the editor on an empty flow.
  await page.getByTestId("team-new").click();
  await expect(page.getByTestId("team-name")).toBeFocused();
  await expect(page.getByTestId("team-lead")).toHaveText("No agent");
  await expect(page.getByTestId("team-plan")).toHaveText("The lead");
  await expect(page.getByTestId("team-build")).toHaveText("The lead");
});

test("asks before an edit is dropped, by Back, Cancel or Escape, and only once something changed", async ({ page }) => {
  await installFakeCore(page, { settings: { teams: [SHIP] } });
  await page.goto("/");
  await openAgents(page);
  const ship = page.locator("[data-team='Ship with checks']");
  const editor = page.getByTestId("team-editor");
  const ask = page.getByTestId("team-discard-ask");

  // Unchanged, Escape goes back to the list and Settings stays open.
  await ship.click();
  await page.keyboard.press("Escape");
  await expect(editor).toHaveCount(0);
  await expect(page.getByTestId("settings-agents")).toBeVisible();

  for (const leave of ["Escape", "team-back", "team-cancel"]) {
    await ship.click();
    await page.getByTestId("team-name").fill("Ship it");
    if (leave === "Escape") await page.keyboard.press("Escape");
    else await page.getByTestId(leave).click();
    await expect(ask).toContainText('Discard changes to "Ship with checks"?');
    await expect(page.getByTestId("settings-agents")).toBeVisible();
    // Cancel keeps the edit; Escape on the question does the same.
    await page.keyboard.press("Escape");
    await expect(ask).toHaveCount(0);
    await expect(page.getByTestId("team-name")).toHaveValue("Ship it");
    if (leave === "Escape") await page.keyboard.press("Escape");
    else await page.getByTestId(leave).click();
    await page.getByTestId("team-discard-ask-confirm").click();
    await expect(editor).toHaveCount(0);
    await expect(ship).toBeVisible();
  }

  // With a gate's popover open, Escape puts it away and nothing more,
  // changed or not.
  await ship.click();
  for (const change of [false, true]) {
    if (change) await page.getByTestId("team-name").fill("Ship it");
    await page.getByTestId("team-gate-more").first().click();
    await expect(page.getByTestId("team-gate-touches")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("team-gate-touches")).toHaveCount(0);
    await expect(editor).toBeVisible();
    await expect(ask).toHaveCount(0);
  }
  expect((await file(page)).teams).toEqual([SHIP]);
});

test("Enter in the name saves, and the core's problems show together, the weightiest first", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { teams: [SHIP] } });
  await page.goto("/");
  await openAgents(page);

  await page.getByTestId("team-new").click();
  await page.getByTestId("team-name").fill("ship with checks");
  await page.getByTestId("team-name").press("Enter");
  const problems = page.getByTestId("team-problem");
  await expect(problems).toHaveText([
    "There is already a team called ship with checks.",
    "Ship with checks needs at least one agent.",
  ]);
  await expect(problems.first()).toBeVisible();
  await expect(page.getByTestId("team-editor").locator("[role='alert']").first()).toBeAttached();

  await page.getByTestId("team-name").fill('Quote " team');
  await expect(problems.first()).toHaveText("A team's name has no quotation marks and nothing unprintable.");

  // A path no file matches yet is only a hint, and the team saves.
  await page.getByTestId("team-name").fill("Infra");
  await page.locator("[data-testid='team-gate-add'][data-when='change']").click();
  await page.getByTestId("team-who-option").filter({ hasText: "Cloud architect" }).click();
  await page.getByTestId("team-gate-more").click();
  await page.getByTestId("team-gate-touches").fill("nowhere/**");
  await page.getByTestId("team-gate-touches").press("Enter");
  await expect(page.getByTestId("team-hint")).toHaveText([
    "The lead builds: no other agent of the team can change files.",
    "No file in the open projects matches nowhere/** yet.",
  ]);
  await expect(problems).toHaveCount(0);
  await page.getByTestId("team-name").press("Enter");
  await expect(page.getByTestId("team-editor")).toHaveCount(0);
  await expect(page.locator("[data-team='Infra']")).toContainText("Lead builds, Cloud architect approves some changes");
});

test("refuses a seventeenth team", async ({ page }) => {
  const teams = Array.from({ length: 16 }, (_, at) => ({ ...SHIP, name: `Team ${at + 1}` }));
  await installFakeCore(page, { settings: { teams } });
  await page.goto("/");
  await openAgents(page);
  await expect(page.getByTestId("team-row")).toHaveCount(16);
  await page.getByTestId("team-new").click();
  await page.getByTestId("team-name").fill("One more");
  await page.getByTestId("team-save").click();
  await expect(page.getByTestId("team-problem").first()).toHaveText("The settings hold 16 teams at most.");
  expect((await file(page)).teams).toHaveLength(16);
});

test("a team a workflow gave says where its rounds came from, only while the file has no teams", async ({ page }) => {
  const workflow = (name: string, limit: number) => ({
    name,
    orchestrator: { agent: "claude-code", model: "opus" },
    startOnly: false,
    steps: [
      { kind: "work", name: "Work", models: [{ agent: "claude-code", model: "sonnet" }], parallel: 1 },
      {
        kind: "review",
        name: "Review",
        models: [{ agent: "claude-code", model: "opus" }],
        reviewerApproves: true,
        orchestratorAgrees: true,
        backTo: "Work",
        limit,
      },
    ],
  });
  const given = (name: string, rounds: number) => ({
    name,
    members: [{ agent: "Developer" }, { agent: "Reviewer" }],
    gates: [{ who: "Reviewer", when: "change" }],
    rounds,
  });
  await installFakeCore(page, {
    settings: { workflows: { list: [workflow("Careful", 3), workflow("Patient", 10)], default: null, overrides: {} } },
  });
  await page.addInitScript(
    (teams) => ((window as unknown as { __teamsInUse: unknown[] }).__teamsInUse = teams),
    [given("Careful", 4), given("Patient", 10)],
  );
  await page.goto("/");
  await openAgents(page);

  const from = page.getByTestId("team-rounds-from");
  await page.locator("[data-team='Careful']").click();
  await expect(from).toHaveText(
    "From the workflow Careful: its review could send the work back 3 times, so the Reviewer still gets 4 looks before you are asked.",
  );
  await page.getByTestId("team-back").click();
  await page.locator("[data-team='Patient']").click();
  await expect(from).toHaveText(
    "From the workflow Patient: its review could send the work back 10 times, so the Reviewer gets 10 looks, the most, one fewer than before.",
  );

  // The first save makes the teams the file's own, so the line goes.
  await page.getByTestId("team-save").click();
  await expect.poll(async () => (await file(page))?.teams?.length).toBe(2);
  await page.locator("[data-team='Patient']").click();
  await expect(page.getByTestId("team-editor")).toBeVisible();
  await expect(page.getByTestId("team-rounds")).toHaveText("10 rounds");
  await expect(from).toHaveCount(0);
});
