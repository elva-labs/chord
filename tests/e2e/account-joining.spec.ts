import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

// The choice syncing waits on when this machine and the account both have
// settings, opened from the mark's popover and from the account card,
// against the fake core's account.

const CLASH = {
  kind: "agent",
  id: "reviewer",
  name: "Reviewer",
  here: { title: "Reviewer", description: "You review a change before it is merged.\nPoint out style problems as well as bugs." },
  account: { title: "Reviewer", description: "You review a change before it is merged.\nLeave style to the formatter." },
};

async function open(page: Page, kinds: string[], clashes: unknown[]) {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.evaluate(
    ({ kinds, clashes }) => {
      const w = window as unknown as Record<string, (value: unknown) => void>;
      w.__setAccountMachines([
        { id: "air", label: "MacBook Air", platform: "macos", version: "1.0.0", registered: 0, lastSeen: 0, current: true },
      ]);
      w.__setAccountOverview({
        signedIn: true,
        login: "maja-lind",
        keys: "held",
        sync: { state: "choosing", kinds, clashes },
      });
    },
    { kinds, clashes },
  );
  // Signing in on a machine that has to choose opens the dialog once by
  // itself; Escape leaves the choice for later.
  await expect(page.getByTestId("join-account")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("join-account")).toHaveCount(0);
}

function accountCalls(page: Page): Promise<unknown[][]> {
  return page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
}

async function box(locator: Locator) {
  const found = await locator.boundingBox();
  expect(found).not.toBeNull();
  return found!;
}

async function centred(page: Page, locator: Locator) {
  const dialog = await box(locator);
  const view = page.viewportSize()!;
  expect(Math.abs(dialog.x + dialog.width / 2 - view.width / 2)).toBeLessThanOrEqual(2);
  expect(Math.abs(dialog.y + dialog.height / 2 - view.height / 2)).toBeLessThanOrEqual(2);
  expect(dialog.y).toBeGreaterThanOrEqual(0);
  expect(dialog.y + dialog.height).toBeLessThanOrEqual(view.height);
}

test("opens from the mark, centred, and goes through both pages", async ({ page }) => {
  await open(page, ["look", "key-chords", "prefs"], [CLASH]);
  await expect(page.getByTestId("account-mark-words")).toHaveText("Choose to sync");
  await page.getByTestId("account-mark").click();
  await page.getByTestId("account-popover-action").click();
  const dialog = page.getByTestId("join-account");
  await expect(dialog).toBeVisible();
  await expect(dialog).toHaveAttribute("data-page", "settings");
  await centred(page, dialog);
  await expect(dialog).toContainText("Which settings go on?");
  const sides = page.getByTestId("join-side");
  await expect(sides.nth(0)).toHaveAttribute("aria-checked", "true");
  // The two choices stand one over the other, the full width of the dialog.
  const first = await box(sides.nth(0));
  const second = await box(sides.nth(1));
  expect(second.y).toBeGreaterThanOrEqual(first.y + first.height);
  expect(Math.abs(first.width - second.width)).toBeLessThanOrEqual(1);
  await expect(page.getByTestId("join-kept")).toBeVisible();

  await page.getByTestId("join-continue").click();
  await expect(dialog).toHaveAttribute("data-page", "names");
  await centred(page, dialog);
  const clash = page.getByTestId("join-clash");
  // Both copies side by side.
  const here = await box(clash.getByTestId("join-clash-here"));
  const account = await box(clash.getByTestId("join-clash-account"));
  expect(Math.abs(here.y - account.y)).toBeLessThanOrEqual(1);
  expect(account.x).toBeGreaterThanOrEqual(here.x + here.width - 1);
  await expect(clash.getByTestId("join-keep").nth(0)).toHaveAttribute("aria-checked", "true");
  await expect(clash.getByTestId("join-hint")).toHaveText('This machine\'s becomes "Reviewer (MacBook Air)"');
  await page.getByTestId("join-continue").click();
  await expect(dialog).toHaveCount(0);
  await expect
    .poll(() => accountCalls(page))
    .toEqual([["choose", "account", [{ kind: "agent", id: "reviewer", keep: "both", account: CLASH.account }]]]);
  await expect(page.getByTestId("account-mark-words")).toHaveCount(0);
});

test("opens from the card over the settings, the names alone, and Escape leaves it", async ({ page }) => {
  await open(page, [], [CLASH]);
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-chordAccount").click();
  await expect(page.getByTestId("chord-account-more")).toContainText("Syncing starts once you choose");
  await page.getByTestId("chord-account-choose").click();
  const dialog = page.getByTestId("join-account");
  await expect(dialog).toHaveAttribute("data-page", "names");
  await expect(page.getByTestId("join-back")).toHaveCount(0);
  // Over the settings: a press in its middle lands on the dialog.
  const middle = await box(dialog);
  const hit = await page.evaluate(
    ({ x, y }) => document.elementFromPoint(x, y)?.closest("[data-testid='join-account']") !== null,
    { x: middle.x + middle.width / 2, y: middle.y + 20 },
  );
  expect(hit).toBe(true);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(page.getByTestId("settings")).toBeVisible();
  expect(await accountCalls(page)).toEqual([]);
});
