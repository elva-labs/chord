import { expect, test, type Page } from "@playwright/test";
import { PROJECT, SETTINGS_FILE, installFakeCore, startNew } from "./fake";

/**
 * A team's rounds: set for the whole team or for one approval on the
 * Agents tab, written to the file only where set, and read back in a run
 * as the round a gate is in of how many it gives.
 */

const SHIP = {
  name: "Ship with checks",
  build: "Developer",
  members: [{ agent: "Researcher" }, { agent: "Developer" }, { agent: "Reviewer" }],
  gates: [
    { who: "Researcher", when: "plan" },
    { who: "Reviewer", when: "change" },
  ],
};

const file = (page: Page) => page.evaluate((key) => JSON.parse(localStorage.getItem(key) ?? "null"), SETTINGS_FILE);

const gateRounds = (page: Page, at: number) => page.locator(`[data-testid="team-gate-rounds"][data-gate="${at}"]`);

async function pick(page: Page, opener: ReturnType<Page["getByTestId"]>, name: string) {
  await opener.click();
  await page.getByTestId("team-rounds-option").filter({ hasText: name }).first().click();
  await expect(page.getByTestId("team-rounds-menu")).toHaveCount(0);
}

test("an approval's rounds are set beside who approves, apart from the team's, and kept on the gate", async ({ page }) => {
  await installFakeCore(page, { settings: { teams: [SHIP] } });
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-agents").click();
  await page.getByTestId("team-row").first().click();
  await expect(page.getByTestId("team-editor")).toBeVisible();

  // Both approvals follow the team's three, and say so in their names.
  await expect(page.getByTestId("team-rounds")).toHaveText("3 rounds");
  await expect(gateRounds(page, 0)).toHaveText("3 rounds");
  await expect(gateRounds(page, 1)).toHaveAccessibleName("Rounds of Reviewer's approval of the change: 3 rounds, as the team");
  // The picker sits on the approval's row, after who approves.
  const who = await page.locator('[data-testid="team-gate-who"][data-gate="1"]').boundingBox();
  const rounds = await gateRounds(page, 1).boundingBox();
  expect(Math.abs(rounds!.y - who!.y)).toBeLessThan(2);
  expect(rounds!.x).toBeGreaterThan(who!.x + who!.width);

  // The Reviewer's own five; the team's rounds then move the Researcher only.
  await pick(page, gateRounds(page, 1), "5 rounds");
  await expect(gateRounds(page, 1)).toHaveText("5 rounds");
  await expect(gateRounds(page, 1)).toHaveAttribute("data-own", "true");
  await expect(gateRounds(page, 1)).toBeFocused();
  await pick(page, page.getByTestId("team-rounds"), "4 rounds");
  await expect(gateRounds(page, 0)).toHaveText("4 rounds");
  await expect(gateRounds(page, 1)).toHaveText("5 rounds");

  await page.getByTestId("team-save").click();
  await expect(page.getByTestId("team-list")).toBeVisible();
  await expect.poll(async () => (await file(page))?.teams?.[0]).toMatchObject({
    rounds: 4,
    gates: [{ who: "Researcher", when: "plan" }, { who: "Reviewer", when: "change", rounds: 5 }],
  });
  const [researcher] = (await file(page)).teams[0].gates;
  expect(researcher).not.toHaveProperty("rounds");
});

test("a gate's row says the round it is in of the rounds its team gives it, until its limit", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  const lead = await page.evaluate(
    () =>
      (window as unknown as { __integrated: { calls: { method: string; options?: Record<string, unknown> }[] } }).__integrated.calls
        .filter((call) => call.method === "start")
        .at(-1)?.options?.token as string,
  );
  const state = (asks: number) => ({
    run: { lead, team: { name: "Quick fix", members: [], gates: [] }, folder: PROJECT, base: "abc", at: 1_790_000_000 },
    plan: null,
    places: [{ folder: PROJECT, base: "abc", start: "abc", head: "def", tree: { ok: "t" }, change: { ok: "c" }, changed: { ok: ["src/a.ts"] }, merged: false }],
    gone: [],
    paths: [],
    gates: [
      {
        gate: { id: 1, who: "Reviewer", when: "change", touches: [], rounds: 5, added: false },
        standing: "waiting",
        asks,
        atLimit: asks >= 5,
        allowed: 0,
        reason:
          asks >= 5
            ? "Reviewer asked for changes to the change 5 times; the gate waits for the user, who may allow another round or waive it"
            : "Reviewer asked for changes to the change",
        verdict: null,
        waiver: null,
        kept: null,
        folders: [],
      },
    ],
    line: "",
    buildingHeld: false,
    handingOverHeld: true,
    uncommittedHeld: false,
    waitsForTheUser: asks >= 5,
  });
  const set = (asks: number) =>
    page.evaluate(
      ([lead, state]) => {
        const w = window as unknown as { __runs?: Record<string, unknown>; __runChanged: (changed: { lead: string }) => void };
        (w.__runs ??= {})[lead] = state;
        w.__runChanged({ lead });
      },
      [lead, state(asks)] as const,
    );

  await set(2);
  await page.getByTestId("gate-line-toggle").click();
  const row = page.getByTestId("gate-row");
  await expect(row.getByTestId("gate-round")).toHaveText("Round 3 of 5");
  await expect(row.getByTestId("gate-round")).toBeVisible();

  await set(4);
  await expect(row.getByTestId("gate-round")).toHaveText("Round 5 of 5");

  // At its limit the row gives the core's reason in place of the round.
  await set(5);
  await expect(row.getByTestId("gate-limit")).toHaveText(
    "Reviewer asked for changes to the change 5 times; the approval waits for you: allow another round or waive it",
  );
  await expect(row.getByTestId("gate-round")).toHaveCount(0);
  await page.getByTestId("gate-line-toggle").click();
  await expect(page.getByTestId("gate-line-why")).toHaveText("Reviewer asked for changes 5 times");
  await expect(page.getByTestId("run-another-round")).toBeVisible();
});
