import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, SETTINGS_FILE, installFakeCore, startNew } from "./fake";

// Picking a team shows what it does: beside the composer's list and the
// palette's, the team under the cursor reads as its flow, and once picked
// its flow stands over the composer until the first message.

const SHIP = {
  name: "Ship with checks",
  lead: { models: [{ harness: "claude-code", model: "opus" }] },
  build: "Developer",
  members: [
    { agent: "Researcher" },
    { agent: "Developer", models: [{ harness: "claude-code", model: "sonnet" }] },
    { agent: "Reviewer" },
    { agent: "Tester" },
  ],
  gates: [
    { who: "Researcher", when: "plan", touches: ["infra/**"] },
    { who: "Reviewer", when: "change" },
  ],
};

/** A team whose flow runs long: four approvals, each limited to paths. */
const GATED = {
  name: "Gated release with a long name",
  plan: "Software architect",
  build: "Developer",
  members: [
    { agent: "Software architect", models: [{ harness: "claude-code", model: "opus" }] },
    { agent: "Developer", models: [{ harness: "claude-code", model: "sonnet" }] },
    { agent: "Security reviewer" },
    { agent: "Cloud architect" },
    { agent: "Reviewer" },
    { agent: "Tester" },
  ],
  gates: [
    { who: "Security reviewer", when: "plan", touches: ["src/auth/**", "src/session/**"] },
    { who: "Cloud architect", when: "plan", touches: ["infra/**"] },
    { who: "Reviewer", when: "change" },
    { who: "Tester", when: "change", touches: ["tests/**"] },
  ],
};

/** Longer again: eight approvals, taller than a short window has room for. */
const LONG = {
  ...GATED,
  name: "Long release",
  gates: [
    ...GATED.gates,
    { who: "Reviewer", when: "plan" },
    { who: "Tester", when: "plan" },
    { who: "Security reviewer", when: "change", touches: ["src/auth/**"] },
    { who: "Cloud architect", when: "change", touches: ["infra/**"] },
  ],
};

const QUICK = {
  name: "Quick fix",
  build: "Developer",
  members: [{ agent: "Developer" }, { agent: "Reviewer" }],
  gates: [{ who: "Reviewer", when: "change" }],
};

/** Each row of a flow, by its step and who does it, whatever the spaces. */
const rows = (...said: [string, string][]) =>
  said.map(([step, who]) => new RegExp(`^\\s*${step}\\s*${who.replace(/[*.]/g, "\\$&")}\\s*$`));

const chip = (page: Page, which: string) => page.locator(`[data-testid='${which}-chip']:visible`);
const option = (page: Page, name: string) => page.getByTestId("agent-option").filter({ hasText: name });

/** Whether what is painted at each of the element's corners is the
    element, rather than a header or a pane over it, or nothing where a
    pane cut it off. */
const painted = (box: Locator) =>
  box.evaluate((el) => {
    const r = el.getBoundingClientRect();
    // Far enough in to be inside a rounded corner.
    const inset = 12;
    return [
      [r.left + inset, r.top + inset],
      [r.right - inset, r.top + inset],
      [r.left + inset, r.bottom - inset],
      [r.right - inset, r.bottom - inset],
    ].every(([x, y]) => el.contains(document.elementFromPoint(x, y)));
  });

async function open(page: Page, teams: object[] = [SHIP, QUICK], look = "modern") {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams, look } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
}

async function openMenu(page: Page) {
  if ((await chip(page, "agent").count()) === 0) {
    await chip(page, "more").click();
    await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  } else {
    await chip(page, "agent").click();
  }
  await expect(page.getByTestId("agent-menu")).toBeVisible();
}

test("the team under the pointer shows its flow beside the composer's list", async ({ page }) => {
  await open(page);
  await openMenu(page);
  const beside = page.getByTestId("agent-menu-beside");
  await expect(beside).toBeHidden();

  await option(page, "Ship with checks").hover();
  const preview = page.getByTestId("team-preview");
  await expect(preview).toBeVisible();
  await expect(page.getByTestId("team-preview-name")).toHaveText("Ship with checks");
  await expect(page.getByTestId("team-preview-says")).toHaveText("You talk to the lead. It hands over when everyone has approved.");
  await expect(page.getByTestId("team-preview-row")).toHaveText(
    rows(
      ["Lead", "This session · Opus"],
      ["Plan", "Lead"],
      ["Approves", "Researcherinfra/**"],
      ["Build", "Developer · Sonnet"],
      ["Approves", "Reviewer"],
      ["Hand over", ""],
    ),
  );
  await expect(page.getByTestId("team-preview-also")).toHaveText("Can also call Tester");

  // Beside the list, its foot level with the list's, and the team's own
  // line left to the flow.
  const menu = (await page.getByTestId("agent-menu").boundingBox())!;
  const box = (await beside.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(menu.x + menu.width);
  expect(Math.abs(box.y + box.height - (menu.y + menu.height))).toBeLessThan(2);
  await expect(option(page, "Ship with checks").getByText("Developer builds")).not.toBeInViewport();

  await option(page, "Quick fix").hover();
  await expect(page.getByTestId("team-preview-name")).toHaveText("Quick fix");
  await option(page, "No agent").hover();
  await expect(beside).toBeHidden();

  // The keyboard marks a team as the pointer does; New agent is last.
  await page.keyboard.press("End");
  await expect(page.getByTestId("agent-menu-beside")).toBeHidden();
  await page.keyboard.press("ArrowUp");
  await expect(page.getByTestId("team-preview-name")).toHaveText("Quick fix");
});

test("a team picked stands over the composer until the first message, its model still the user's", async ({ page }) => {
  await open(page);
  await openMenu(page);
  await option(page, "Ship with checks").click();
  await expect(chip(page, "agent")).toHaveText("Ship with checks");

  const track = page.getByTestId("team-track");
  await expect(track).toBeVisible();
  await expect(page.getByTestId("team-track-stop")).toHaveText(["PlanLead", "1", "BuildDeveloper", "1", "Hand over"]);
  const strip = (await track.boundingBox())!;
  const composer = (await page.getByTestId("composer").boundingBox())!;
  expect(strip.y + strip.height).toBeLessThanOrEqual(composer.y);

  await page.getByTestId("team-track-toggle").click();
  await expect(page.getByTestId("team-track-flow-row")).toHaveCount(6);
  await page.getByTestId("team-track-toggle").click();
  await expect(page.getByTestId("team-track-flow")).toHaveCount(0);

  // Reopened, the list shows the team in use beside it.
  await openMenu(page);
  await expect(page.getByTestId("team-preview-name")).toHaveText("Ship with checks");
  await page.keyboard.press("Escape");

  await expect(chip(page, "model")).toBeEnabled();
  await page.getByTestId("composer-input").fill("Add refresh tokens to API sessions");
  await page.keyboard.press("Enter");
  await expect(track).toHaveCount(0);
  await expect(chip(page, "model")).toBeEnabled();
});

test("with no room beside the list, a team says its flow in one line", async ({ page }) => {
  await page.setViewportSize({ width: 560, height: 800 });
  await open(page);
  await openMenu(page);
  await option(page, "Ship with checks").hover();
  await expect(page.getByTestId("agent-menu-beside")).toHaveCount(0);
  await expect(option(page, "Ship with checks").getByText("Developer builds, up to 2 agents approve")).toBeVisible();
});

test("the palette shows the team under the cursor beside the list", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [SHIP, QUICK] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await page.locator("[data-testid='palette-row'][data-kind='as']").click();
  await expect(page.getByTestId("palette-field")).toHaveAttribute("placeholder", "As which agent or team");

  const side = page.getByTestId("palette-side");
  await expect(side).toBeVisible();
  await expect(side).toContainText("No agent");
  await page.keyboard.press("End");
  await expect(page.getByTestId("palette-team-name")).toHaveText("Quick fix");
  await expect(page.getByTestId("palette-team-row")).toHaveText(
    rows(["Lead", "This session"], ["Plan", "Lead"], ["Build", "Developer"], ["Approves", "Reviewer"], ["Hand over", ""]),
  );
  const list = (await page.locator("#palette-list").boundingBox())!;
  const box = (await side.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(list.x + list.width - 1);

  await page.keyboard.press("Enter");
  await expect(page.getByTestId("palette")).toHaveCount(0);
  await expect(chip(page, "agent")).toHaveText("Quick fix");
  await expect(page.getByTestId("team-track")).toBeVisible();
});

test("a narrow palette keeps each team's line in place of its flow", async ({ page }) => {
  await page.setViewportSize({ width: 520, height: 800 });
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [SHIP, QUICK] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await page.locator("[data-testid='palette-row'][data-kind='as']").click();
  await expect(page.getByTestId("palette-side")).toBeHidden();
  const ship = page.getByTestId("palette-row").filter({ hasText: "Ship with checks" });
  await expect(ship.getByTestId("palette-detail")).toBeVisible();
  await expect(ship.getByTestId("palette-detail")).toHaveText("Developer builds, up to 2 agents approve");
});

test("the team picked stays over the composer when a setting changes", async ({ page }) => {
  await open(page);
  await openMenu(page);
  await option(page, "Ship with checks").click();
  await expect(page.getByTestId("team-track")).toBeVisible();

  await page.evaluate((key) => {
    const next = { ...JSON.parse(localStorage.getItem(key) ?? "{}"), look: "terminal" };
    localStorage.setItem(key, JSON.stringify(next));
    (window as unknown as { __settingsChanged: (settings: unknown) => void }).__settingsChanged(next);
  }, SETTINGS_FILE);
  await expect(page.locator("html")).not.toHaveAttribute("data-look", "modern");
  await expect(page.getByTestId("team-track")).toBeVisible();
});

test("where the stops do not fit, the line over the composer sums the team up", async ({ page }) => {
  await open(page, [GATED]);
  await openMenu(page);
  await option(page, "Gated release").click();
  await expect(page.getByTestId("team-track-stop").first()).toBeVisible();
  await expect(page.getByTestId("team-track-summary")).toHaveCount(0);

  await page.setViewportSize({ width: 460, height: 800 });
  const summary = page.getByTestId("team-track-summary");
  await expect(summary).toHaveText("Developer builds, up to 4 agents approve");
  await expect(page.getByTestId("team-track-stop").first()).toBeHidden();
  await expect(page.getByTestId("team-track-toggle")).toHaveAccessibleName(
    "Gated release with a long name's flow: Developer builds, up to 4 agents approve",
  );
});

for (const look of ["modern", "terminal"])
test(`a long flow keeps inside a short window and leaves the composer in reach, ${look}`, async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 400 });
  await open(page, [LONG], look);
  await openMenu(page);
  // The team's line takes no width from the flow that shows in its place.
  expect((await option(page, "Long release").locator(".about").boundingBox())!.width).toBeLessThan(30);
  await option(page, "Long release").hover();
  await expect(page.getByTestId("team-preview")).toBeVisible();
  expect(await painted(page.getByTestId("agent-menu-beside").locator("[data-card]"))).toBe(true);
  expect(await painted(page.getByTestId("agent-menu"))).toBe(true);

  await option(page, "Long release").click();
  await page.getByTestId("team-track-toggle").click();
  await expect(page.getByTestId("team-track-flow")).toBeVisible();
  expect((await page.getByTestId("team-track").boundingBox())!.height).toBeLessThanOrEqual(400 / 2);
  const input = (await page.getByTestId("composer-input").boundingBox())!;
  expect(input.y + input.height).toBeLessThanOrEqual(400);
  await page.getByTestId("composer-input").click();
  await expect(page.getByTestId("composer-input")).toBeFocused();
});

test("a long flow's who, models and paths are read whole, not cut", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [GATED], look: "terminal" } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await page.locator("[data-testid='palette-row'][data-kind='as']").click();
  await page.keyboard.press("End");
  await expect(page.getByTestId("palette-team-name")).toHaveText("Gated release with a long name");
  const cut = await page.getByTestId("palette-team-row").evaluateAll((rows) =>
    rows.flatMap((row) => [...row.querySelectorAll("span, code")]).filter((el) => el.scrollWidth > el.clientWidth + 1).length,
  );
  expect(cut).toBe(0);
  await expect(page.getByTestId("palette-team-row").nth(2)).toContainText("src/session/**");
});

test("the palette's As entries keep their lines for a screen reader beside the flow", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [SHIP, QUICK] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await page.locator("[data-testid='palette-row'][data-kind='as']").click();
  await expect(page.getByTestId("palette-side")).toBeVisible();
  const ship = page.getByTestId("palette-row").filter({ hasText: "Ship with checks" });
  await expect(ship).toHaveAccessibleName(/Developer builds, up to 2 agents approve/);
  await expect(ship.getByTestId("palette-detail")).not.toBeInViewport();
});

for (const look of ["modern", "terminal"])
test(`beside the composer's list at an ordinary width, a team shows whole or as its one line, ${look}`, async ({ page }) => {
  await page.setViewportSize({ width: 1100, height: 800 });
  await open(page, [LONG], look);
  await openMenu(page);
  await option(page, "Long release").hover();
  const card = page.getByTestId("agent-menu-beside").locator("[data-card]");
  if ((await card.count()) > 0 && (await card.isVisible())) expect(await painted(card)).toBe(true);
  else await expect(option(page, "Long release").getByText("Developer builds, up to 4 agents approve")).toBeVisible();
  expect(await painted(page.getByTestId("agent-menu"))).toBe(true);
});
