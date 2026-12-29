import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// The word "team" finds the teams wherever a session starts, and each says
// who builds, who approves and whom the person talks to.

const TEAMS = [
  { name: "Solo with a review", members: [{ agent: "Reviewer" }], gates: [{ who: "Reviewer", when: "change" }] },
  { name: "Quick fix", build: "Developer", members: [{ agent: "Developer" }, { agent: "Reviewer" }], gates: [{ who: "Reviewer", when: "change" }] },
  { name: "Pair", build: "Developer", members: [{ agent: "Developer" }], gates: [] },
];
const NAMES = TEAMS.map(({ name }) => name);
const WRITER = { id: "w1", title: "Team writer", description: "Writes to the team.", instructions: "Write.", readsOnly: false };

const labels = (page: Page) => page.getByTestId("palette-label");
const chip = (page: Page) => page.locator("[data-testid='agent-chip']:visible");
const selected = (page: Page) => page.locator("[data-testid='palette-row'][aria-selected='true'] [data-testid='palette-label']");

async function open(page: Page, more: Record<string, unknown> = {}) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: TEAMS, ...more } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await expect(page.getByTestId("palette-field")).toBeFocused();
}

test("team typed in New session lists the teams, and Enter leads the one under the cursor", async ({ page }) => {
  await open(page);
  await page.keyboard.type("team");
  await expect(labels(page)).toHaveText(NAMES);
  await expect(selected(page)).toHaveText(NAMES[0]);
  await expect(page.getByTestId("palette-team-says")).toHaveText("You talk to the lead. It hands over when everyone has approved.");
  await expect(page.getByTestId("palette-team-row").first()).toHaveText(/Lead\s*This session/);
  const said = (await page.getByTestId("palette-team-says").boundingBox())!;
  const first = (await page.getByTestId("palette-team-row").first().boundingBox())!;
  expect(said.y + said.height).toBeLessThanOrEqual(first.y);

  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect(page.getByTestId("palette-team-name")).toHaveText("Pair");
  await expect(page.getByTestId("palette-team-says")).toHaveText("You talk to the lead.");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("palette")).toHaveCount(0);
  await expect(chip(page)).toHaveText("Quick fix");
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("session-row")).toHaveCount(1);
});

test("a click on a team found by the word starts one session, however often it is pressed", async ({ page }) => {
  await open(page);
  await page.keyboard.type("team");
  await page.getByTestId("palette-row").filter({ hasText: "Solo with a review" }).dblclick();
  await expect(chip(page)).toHaveText("Solo with a review");
  await expect(page.getByTestId("session-row")).toHaveCount(1);
});

test("from a terminal's line the panel also says that it starts in Chord", async ({ page }) => {
  await open(page, { integrated: [] });
  await page.keyboard.type("team");
  await expect(labels(page)).toHaveText(NAMES);
  await expect(page.getByTestId("palette-team-says")).toBeVisible();
  await expect(page.getByTestId("palette-team-note")).toContainText("Starts in Chord, this time only.");
});

test("under As, an agent with team in its name stands above the teams", async ({ page }) => {
  await open(page, { agents: [WRITER] });
  await page.locator("[data-testid='palette-row'][data-kind='as']").click();
  await page.keyboard.type("team");
  await expect(labels(page)).toHaveText(["Team writer", ...NAMES]);
  await expect(selected(page)).toHaveText("Team writer");
});

test("a narrow palette says who builds and who approves in the list", async ({ page }) => {
  await page.setViewportSize({ width: 520, height: 800 });
  await open(page);
  await page.keyboard.type("team");
  await expect(page.getByTestId("palette-side")).toBeHidden();
  await expect(page.getByTestId("palette-detail")).toHaveText([
    "Lead builds, Reviewer approves",
    "Developer builds, Reviewer approves",
    "Developer builds",
  ]);
});

test("the composer names its list Agent or team, and the word finds the teams there", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Escape");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: /^\s*Agent or team\s*$/ }).click();
  const menu = page.getByRole("menu", { name: "Agent or team" });
  await expect(menu).toBeVisible();
  await expect(chip(page)).toHaveAccessibleName("Agent or team: none");
  await page.keyboard.type("team");
  await expect(page.getByTestId("agent-option")).toHaveText([/^\s*Solo with a review/, /^\s*Quick fix/, /^\s*Pair/, /New agent/]);
  await expect(page.getByTestId("agent-menu-heading")).toHaveCount(0);
  await expect(page.getByTestId("agent-menu-section")).toHaveText("Teams");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(chip(page)).toHaveAccessibleName("Team: Quick fix");
});
