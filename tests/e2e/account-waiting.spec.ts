import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

// Changes from other machines that wait for the user's yes: the offer over
// the open session, the count on the mark and the Chord account tab, and
// the list on the Chord account page, against the fake core's account.

const AGENT = "section[data-pane='agent']";
const MINUTE = 60_000;

const DESCRIPTION_HERE = [
  "You review a change before it is merged.",
  "Read the whole diff before you comment.",
  "Point out style problems as well as bugs.",
  "End with one line: merge, or what must change first.",
].join("\n");
const DESCRIPTION_THERE = [
  "You review a change before it is merged.",
  "Read the whole diff before you comment.",
  "Leave style to the formatter. Point out bugs, missing tests",
  "and anything that would surprise the next reader.",
  "End with one line: merge, or what must change first.",
].join("\n");

function waiting(now: number) {
  const agent = { title: "Reviewer", model: null, effort: null, readsOnly: true };
  return [
    {
      kind: "agent",
      id: "reviewer",
      name: "Reviewer",
      from: "mini",
      fromLabel: "Mac mini",
      at: now - 20 * MINUTE,
      here: { ...agent, description: DESCRIPTION_HERE },
      incoming: { ...agent, description: DESCRIPTION_THERE },
      changed: ["description"],
      digest: "d-reviewer",
    },
    {
      kind: "workflow",
      id: "ship",
      name: "Ship a release",
      from: "mini",
      fromLabel: "Mac mini",
      at: now - 26 * 60 * MINUTE,
      here: null,
      incoming: {
        name: "Ship a release",
        orchestrator: { agent: "claude", model: "opus" },
        steps: [
          { kind: "work", name: "Build", models: [], parallel: 1 },
          { kind: "review", name: "Check", models: [], backTo: "Build", limit: 2 },
        ],
      },
      changed: ["name", "orchestrator", "steps"],
      digest: "d-ship",
    },
    {
      kind: "hooks",
      id: "main",
      name: null,
      from: "mini",
      fromLabel: "Mac mini",
      at: now - 26 * 60 * MINUTE,
      here: { everywhere: false },
      incoming: { everywhere: true },
      changed: ["everywhere"],
      digest: "d-hooks",
    },
  ];
}

async function open(page: Page) {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await expect(page.locator(AGENT)).toBeVisible();
  await setWaiting(page);
}

function setWaiting(page: Page) {
  return page.evaluate(
    (list) =>
      (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview({
        signedIn: true,
        login: "maja-lind",
        keys: "held",
        sync: { state: "running" },
        lastSynced: Date.now() - 2 * 60_000,
        waiting: list,
      }),
    waiting(Date.now()),
  );
}

function accountCalls(page: Page): Promise<unknown[][]> {
  return page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
}

async function box(locator: Locator) {
  const found = await locator.boundingBox();
  expect(found).not.toBeNull();
  return found!;
}

test.describe("changes waiting for a yes", () => {
  test.beforeEach(async ({ page }) => open(page));

  test("are offered once over the session, at its top right, and Look at them opens the list", async ({ page }) => {
    const offer = page.getByTestId("account-offer");
    await expect(offer).toBeVisible();
    await expect(offer).toContainText("3 changes from Mac mini wait for you");
    const pane = await box(page.locator(AGENT));
    const card = await box(offer);
    expect(card.x).toBeGreaterThanOrEqual(pane.x);
    expect(card.x + card.width).toBeLessThanOrEqual(pane.x + pane.width);
    expect(pane.x + pane.width - (card.x + card.width)).toBeLessThanOrEqual(20);
    expect(card.y - pane.y).toBeLessThanOrEqual(60);
    await expect(page.getByTestId("account-mark-words")).toHaveText("3 to approve");
    await page.getByTestId("account-offer-look").click();
    await expect(page.getByTestId("settings-heading")).toHaveText("Chord account");
    await expect(page.getByTestId("settings-tab-count")).toHaveText("3");
    await expect(page.getByTestId("waiting-row")).toHaveCount(3);
    await page.getByTestId("settings-close").click();
    await expect(page.getByTestId("account-offer")).toHaveCount(0);
    await page.reload();
    await expect(page.locator(AGENT)).toBeVisible();
    await setWaiting(page);
    await expect(page.getByTestId("account-mark-words")).toHaveText("3 to approve");
    await expect(page.getByTestId("account-offer")).toHaveCount(0);
  });

  test("Later puts the offer away and leaves the count on the mark", async ({ page }) => {
    await page.getByTestId("account-offer-later").click();
    await expect(page.getByTestId("account-offer")).toHaveCount(0);
    await expect(page.getByTestId("account-mark-words")).toHaveText("3 to approve");
  });

  test("lists the changes above what syncs, and opens one in place", async ({ page }) => {
    await page.getByTestId("account-offer-look").click();
    const list = page.getByTestId("account-waiting");
    await expect(list).toBeVisible();
    const syncs = await box(page.getByTestId("chord-account-syncs"));
    expect((await box(list)).y).toBeLessThan(syncs.y);
    const rows = page.getByTestId("waiting-row");
    await expect(rows.nth(0).getByTestId("waiting-line")).toHaveText("Its description changed on Mac mini, 20 minutes ago");
    await expect(rows.nth(1).getByTestId("waiting-line")).toHaveText("New on Mac mini, yesterday");
    const second = await box(rows.nth(1));
    await rows.nth(0).getByTestId("waiting-look").click();
    const change = page.getByTestId("waiting-change");
    await expect(change).toBeVisible();
    await expect(change.getByTestId("waiting-line-del")).toHaveText(/Point out style problems/);
    await expect(change.getByTestId("waiting-line-add")).toHaveCount(2);
    await expect(change.getByTestId("waiting-note")).toHaveText("Model, effort and files did not change");
    // The change opens inside its row, which pushes the rows under it down.
    const row = await box(rows.nth(0));
    const opened = await box(change);
    expect(opened.y).toBeGreaterThanOrEqual(row.y);
    expect(opened.y + opened.height).toBeLessThanOrEqual(row.y + row.height + 0.5);
    expect((await box(rows.nth(1))).y).toBeGreaterThan(second.y + 60);
    // The answers sit on one line, under the change.
    const use = await box(change.getByTestId("waiting-use"));
    const keep = await box(change.getByTestId("waiting-keep"));
    expect(Math.abs(use.y - keep.y)).toBeLessThanOrEqual(1);
    expect(use.x).toBeLessThan(keep.x);
  });

  test("answers stay in place until the settings close", async ({ page }) => {
    await page.getByTestId("account-offer-look").click();
    const rows = page.getByTestId("waiting-row");
    await rows.nth(0).getByTestId("waiting-look").click();
    await page.getByTestId("waiting-use").click();
    await expect.poll(() => accountCalls(page)).toEqual([["approve", "agent", "reviewer", "d-reviewer"]]);
    const done = page.getByTestId("waiting-answered");
    await expect(done).toHaveText(/Reviewer uses Mac mini's description/);
    expect((await box(done)).y).toBeLessThan((await box(rows.nth(0))).y);
    await expect(page.getByTestId("settings-tab-count")).toHaveText("2");
    await expect(page.getByTestId("account-mark-words")).toHaveText("2 to approve");

    await page.getByTestId("waiting-row").nth(1).getByTestId("waiting-look").click();
    await expect(page.getByTestId("waiting-facts")).toContainText("On in every project");
    await page.getByTestId("waiting-keep").click();
    await expect(page.getByTestId("waiting-answered")).toHaveCount(2);
    await expect(page.getByTestId("waiting-answered").nth(1)).toContainText("Hooks stay off here");

    await page.getByTestId("waiting-look").click();
    await expect(page.getByTestId("waiting-diff")).toContainText("1. Build: work on any model");
    await page.getByTestId("waiting-use").click();
    await expect(page.getByTestId("waiting-answered")).toHaveCount(3);
    await expect(page.getByTestId("waiting-after")).toHaveText("All answered. This list goes away when you close Settings.");
    await expect(page.getByTestId("settings-tab-count")).toHaveCount(0);

    await page.getByTestId("settings-close").click();
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-chordAccount").click();
    await expect(page.getByTestId("settings-chord-account")).toBeVisible();
    await expect(page.getByTestId("account-waiting")).toHaveCount(0);
  });

  test("hands the keyboard on as it answers, and Undo puts a change back", async ({ page }) => {
    await page.getByTestId("account-offer-look").click();
    const rows = page.getByTestId("waiting-row");
    await rows.nth(0).getByTestId("waiting-look").click();
    await expect(page.getByTestId("waiting-close")).toBeFocused();
    await page.getByTestId("waiting-keep").click();
    await expect(rows.nth(0).getByTestId("waiting-look")).toBeFocused();
    const done = page.getByTestId("waiting-answered");
    await expect(done).toHaveCount(1);
    await done.getByTestId("waiting-undo").click();
    await expect.poll(() => accountCalls(page)).toEqual([
      ["decline", "agent", "reviewer", "d-reviewer"],
      ["reopen", "agent", "reviewer", "d-reviewer"],
    ]);
    await expect(done).toHaveCount(0);
    await expect(rows).toHaveCount(3);
    await expect(page.getByTestId("account-mark-words")).toHaveText("3 to approve");
  });
});

test.describe("things kept here, gone from the account", () => {
  test.beforeEach(async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();
    await page.evaluate(
      (now) =>
        (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview({
          signedIn: true,
          login: "sample-user",
          keys: "held",
          sync: { state: "running" },
          lastSynced: now - 2 * 60_000,
          kept: [
            { kind: "theme", id: "dusk", name: "Dusk", at: now - 3 * 60 * 60_000 },
            { kind: "agent", id: "scout", name: "Scout", at: now - 5 * 60_000 },
          ],
        }),
      Date.now(),
    );
  });

  for (const look of ["modern", "terminal"] as const) {
    for (const appearance of ["light", "dark"] as const) {
      test(`kept copies in ${look} ${appearance}`, async ({ page }) => {
        await page.evaluate(({ look, appearance }) => {
          (window as unknown as { __settingsChanged: (settings: unknown) => void }).__settingsChanged({ look, appearance });
        }, { look, appearance });
        await page.keyboard.press("ControlOrMeta+,");
        await page.getByTestId("settings-tab-chordAccount").click();
        await expect(page.getByTestId("kept-row")).toHaveCount(2);
        await expect(page.locator("html")).toHaveAttribute("data-theme", appearance);
        if (look === "modern") await expect(page.locator("html")).toHaveAttribute("data-look", "modern");
        else await expect(page.locator("html")).not.toHaveAttribute("data-look");
        if (process.env.CHORD_KEPT_SHOTS) {
          await page.getByTestId("settings").screenshot({ path: `.claude/mockups/v2/account/shots/kept/${look}-${appearance}.png` });
        }
        await page.evaluate((list) => {
          (window as unknown as { __setAccountOverview: (overview: unknown) => void }).__setAccountOverview({
            signedIn: true, login: "sample-user", keys: "held", sync: { state: "running" },
            waiting: list,
            kept: [
              { kind: "theme", id: "dusk", name: "Dusk", at: Date.now() - 3 * 60 * 60_000 },
              { kind: "agent", id: "scout", name: "Scout", at: Date.now() - 5 * 60_000 },
            ],
          });
        }, waiting(Date.now()).slice(0, 1));
        await expect(page.getByTestId("account-mark-words")).toHaveText("3 to answer");
        await expect(page.getByTestId("account-waiting")).toContainText("Waiting for your answer");
        await expect(page.getByTestId("waiting-after")).toContainText("Copies gone from your account stay here until you choose.");
        await page.setViewportSize({ width: 900, height: 780 });
        await expect(page.getByTestId("kept-write-back").first()).toBeVisible();
      });
    }
  }

  test("show in the list with their two answers, and say what was done", async ({ page }) => {
    await expect(page.getByTestId("account-mark-words")).toHaveText("2 to answer");
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-chordAccount").click();
    await expect(page.getByTestId("settings-tab-count")).toHaveText("2");
    const rows = page.getByTestId("kept-row");
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0).getByTestId("kept-line")).toHaveText("Gone from your account 3 hours ago, kept here");
    for (const id of ["kept-remove", "kept-write-back"]) {
      const button = rows.nth(0).getByTestId(id);
      await expect(button).toBeVisible();
      const row = await box(rows.nth(0));
      const control = await box(button);
      expect(control.x).toBeGreaterThanOrEqual(row.x);
      expect(control.x + control.width).toBeLessThanOrEqual(row.x + row.width);
      expect(control.y).toBeGreaterThanOrEqual(row.y);
      expect(control.y + control.height).toBeLessThanOrEqual(row.y + row.height);
    }

    await rows.nth(0).getByTestId("kept-remove").click();
    await expect(rows.nth(0).getByTestId("kept-cancel")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(rows).toHaveCount(2);
    await expect.poll(() => accountCalls(page)).toEqual([]);
    await rows.nth(0).getByTestId("kept-remove").click();
    await rows.nth(0).getByTestId("kept-confirm").click();
    await expect(page.getByTestId("kept-answered")).toHaveText("Dusk is removed here");
    await expect(page.getByTestId("kept-row").getByTestId("kept-write-back")).toBeFocused();
    await page.getByTestId("kept-write-back").click();
    await expect(page.getByTestId("kept-answered").nth(1)).toHaveText("Scout is back in your account");
    await expect.poll(() => accountCalls(page)).toEqual([
      ["keptRemove", "theme", "dusk"],
      ["keptWriteBack", "agent", "scout"],
    ]);
    await expect(page.getByTestId("waiting-after")).toHaveText("All answered. This list goes away when you close Settings.");
    await expect(page.getByTestId("settings-tab-count")).toHaveCount(0);
  });
});
