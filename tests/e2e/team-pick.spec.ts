import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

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

async function open(page: Page) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [SHIP, QUICK] } });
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
  await expect(page.getByTestId("team-preview-row")).toHaveText(
    rows(
      ["Lead", "No agent · Opus"],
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
  await expect(option(page, "Ship with checks").getByText("Lead plans")).not.toBeInViewport();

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
  await expect(option(page, "Ship with checks").getByText("Lead plans · Developer builds · 2 gates")).toBeVisible();
});

test("the palette shows the team under the cursor beside the list", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [SHIP, QUICK] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await page.locator("[data-testid='palette-row'][data-kind='as']").click();
  await expect(page.getByTestId("palette-field")).toHaveAttribute("placeholder", "As which agent");

  const side = page.getByTestId("palette-side");
  await expect(side).toBeVisible();
  await expect(side).toContainText("No agent");
  await page.keyboard.press("End");
  await expect(page.getByTestId("palette-team-name")).toHaveText("Quick fix");
  await expect(page.getByTestId("palette-team-row")).toHaveText(
    rows(["Lead", "No agent"], ["Plan", "Lead"], ["Build", "Developer"], ["Approves", "Reviewer"], ["Hand over", ""]),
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
  await expect(ship.getByTestId("palette-detail")).toHaveText("Lead plans · Developer builds · 2 gates");
});
