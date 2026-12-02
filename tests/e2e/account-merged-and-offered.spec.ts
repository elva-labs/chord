import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

// The rest of what the account's sync tells: a name made on two machines
// apart and merged, and plugins on elsewhere to install by hand, on the
// Chord account page against the fake core's account.

async function open(page: Page) {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.evaluate(() =>
    (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview({
      signedIn: true,
      login: "maja-lind",
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now() - 60_000,
      met: [{ kind: "agent", id: "reviewer", name: "Reviewer" }],
      offeredPlugins: [
        { id: "tools/lint", location: "https://good.example/tools", reference: null },
        { id: "own/notes", location: null, reference: null },
      ],
    }),
  );
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-chordAccount").click();
  await expect(page.getByTestId("settings-chord-account")).toBeVisible();
}

function accountCalls(page: Page): Promise<unknown[][]> {
  return page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
}

async function box(locator: Locator) {
  const found = await locator.boundingBox();
  expect(found).not.toBeNull();
  return found!;
}

test.beforeEach(async ({ page }) => open(page));

test("says a merged name under the card, one row high, until OK", async ({ page }) => {
  const met = page.getByTestId("account-met");
  await expect(met).toBeVisible();
  const card = await box(page.getByTestId("chord-account-card"));
  const line = await box(met);
  expect(line.y).toBeGreaterThan(card.y + card.height);
  expect(line.y).toBeLessThan((await box(page.getByTestId("chord-account-syncs"))).y);
  expect(Math.abs(line.x - card.x)).toBeLessThanOrEqual(1);
  expect(Math.abs(line.width - card.width)).toBeLessThanOrEqual(1);
  await expect(page.getByTestId("met-row")).toContainText("Made on two machines apart, and merged into one.");
  await page.getByTestId("met-dismiss").click();
  await expect(met).toHaveCount(0);
  expect(await accountCalls(page)).toEqual([["metDismiss", "agent", "reviewer"]]);
});

test("lists plugins on other machines between what syncs and the machines", async ({ page }) => {
  const offered = page.getByTestId("account-offered");
  await expect(offered).toBeVisible();
  const syncs = await box(page.getByTestId("chord-account-syncs"));
  const group = await box(offered);
  const machines = await box(page.getByTestId("chord-account-machines"));
  expect(group.y).toBeGreaterThan(syncs.y + syncs.height);
  expect(group.y + group.height).toBeLessThan(machines.y);
  const rows = page.getByTestId("offered-plugin");
  await expect(rows.nth(0).getByTestId("offered-install")).toBeVisible();
  await expect(rows.nth(1).getByTestId("offered-install")).toHaveCount(0);
  await expect(rows.nth(1).getByTestId("offered-not-found")).toBeVisible();
  // The button sits at the row's right end, inside it.
  const row = await box(rows.nth(0));
  const install = await box(rows.nth(0).getByTestId("offered-install"));
  expect(row.x + row.width - (install.x + install.width)).toBeLessThanOrEqual(20);
  await rows.nth(0).getByTestId("offered-install").click();
  await expect(rows.nth(0).getByTestId("offered-install")).toHaveText("Install");
  await expect(page.getByTestId("offered-error")).toHaveCount(0);
});
