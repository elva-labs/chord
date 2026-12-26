import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

// The Chord account as the user meets it: the mark at the right end of the
// status bar, its popover, and the Chord account page of the settings,
// against the fake core's account, which a test sets with
// `__setAccountOverview` and `__setAccountMachines`.

const DAY = 86_400;

async function open(page: Page) {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
}

function setOverview(page: Page, overview: Record<string, unknown>) {
  return page.evaluate(
    (overview) =>
      (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview(overview),
    overview,
  );
}

function setMachines(page: Page) {
  return page.evaluate((day) => {
    const now = Math.floor(Date.now() / 1000);
    (window as unknown as { __setAccountMachines: (m: unknown) => void }).__setAccountMachines([
      { id: "here", label: "Studio MacBook", platform: "macos", version: "1.0.0", registered: 0, lastSeen: now, current: true },
      { id: "mini", label: "Mac mini", platform: "macos", version: "1.0.0", registered: 0, lastSeen: now - 3 * day, current: false },
      { id: "air", label: "MacBook Air", platform: "macos", version: "0.9.4", registered: 0, lastSeen: now - 4 * day, current: false },
    ]);
  }, DAY);
}

function accountCalls(page: Page): Promise<unknown[][]> {
  return page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
}

const signedIn = (fields: Record<string, unknown> = {}) => ({
  signedIn: true,
  login: "maja-lind",
  keys: "held",
  sync: { state: "running" },
  lastSynced: Date.now() - 2 * 60_000,
  ...fields,
});

async function box(locator: Locator) {
  const found = await locator.boundingBox();
  expect(found).not.toBeNull();
  return found!;
}

test.describe("the account's mark", () => {
  test.beforeEach(async ({ page }) => open(page));

  test("sits at the right end of the status bar, a person with no words signed out", async ({ page }) => {
    const bar = await box(page.getByTestId("status-bar"));
    const mark = await box(page.getByTestId("account-mark"));
    expect(bar.x + bar.width - (mark.x + mark.width)).toBeLessThanOrEqual(16);
    expect(mark.y).toBeGreaterThanOrEqual(bar.y);
    expect(mark.y + mark.height).toBeLessThanOrEqual(bar.y + bar.height + 0.5);
    await expect(page.getByTestId("account-mark-person")).toBeVisible();
    await expect(page.getByTestId("account-mark-words")).toHaveCount(0);
  });

  test("opens above the bar, inside the window, and offers to sign in", async ({ page }) => {
    await page.getByTestId("account-mark").click();
    const popover = page.getByTestId("account-popover");
    await expect(popover).toBeVisible();
    await expect(popover).toContainText("Not signed in");
    const bar = await box(page.getByTestId("status-bar"));
    const mark = await box(page.getByTestId("account-mark"));
    const pop = await box(popover);
    expect(pop.y + pop.height).toBeLessThanOrEqual(bar.y);
    expect(pop.x + pop.width).toBeLessThanOrEqual(page.viewportSize()!.width);
    expect(Math.abs(pop.x + pop.width - (mark.x + mark.width))).toBeLessThanOrEqual(8);
    await page.getByTestId("account-popover-sign-in").click();
    await expect.poll(() => accountCalls(page)).toEqual([["signIn"]]);
    await page.keyboard.press("Escape");
    await expect(popover).toHaveCount(0);
  });

  test("signed in, is the picture alone while all is well", async ({ page }) => {
    await setOverview(page, signedIn());
    await expect(page.getByTestId("account-mark-picture")).toBeVisible();
    await expect(page.getByTestId("account-mark-picture")).toHaveText("ML");
    await expect(page.getByTestId("account-mark-words")).toHaveCount(0);
    await page.getByTestId("account-mark").click();
    await expect(page.getByTestId("account-popover-state")).toContainText("Up to date");
    await expect(page.getByTestId("account-popover-state")).toContainText("Synced 2 min ago");
  });

  test("has words before the picture when something is to be done", async ({ page }) => {
    await setOverview(page, signedIn({ signInRanOut: true }));
    const words = page.getByTestId("account-mark-words");
    await expect(words).toHaveText("Sign in again");
    const said = await box(words);
    const picture = await box(page.getByTestId("account-mark-picture"));
    expect(said.x + said.width).toBeLessThanOrEqual(picture.x);
    // The bar's end stays where it was: the words grow leftwards.
    const bar = await box(page.getByTestId("status-bar"));
    expect(bar.x + bar.width - (picture.x + picture.width)).toBeLessThanOrEqual(16);

    await page.getByTestId("account-mark").click();
    await expect(page.getByTestId("account-popover-body")).toContainText("Your sign-in on this machine has run out.");
    await page.getByTestId("account-popover-action").click();
    await expect.poll(() => accountCalls(page)).toEqual([["signIn"]]);
  });

  test("turns while the first sync runs, and says offline once offline", async ({ page }) => {
    await setOverview(page, signedIn({ lastSynced: null }));
    await expect(page.getByTestId("account-mark-ring")).toBeVisible();
    await expect(page.getByTestId("account-mark-words")).toHaveCount(0);
    await setOverview(page, signedIn({ sync: { state: "waiting", until: Date.now() + 60_000, reason: "offline", error: "" } }));
    await expect(page.getByTestId("account-mark-ring")).toHaveCount(0);
    await expect(page.getByTestId("account-mark-words")).toHaveText("Offline");
  });

  test("signs out through the question on the settings page", async ({ page }) => {
    await setOverview(page, signedIn());
    await page.getByTestId("account-mark").click();
    await page.getByTestId("account-popover-sign-out").click();
    await expect(page.getByTestId("settings")).toBeVisible();
    await expect(page.getByTestId("settings-heading")).toHaveText("Chord account");
    const ask = page.getByTestId("chord-account-sign-out-ask");
    await expect(ask).toBeVisible();
    await expect(ask).toContainText("Sign out on this machine?");
    await page.getByTestId("chord-account-sign-out-confirm").click();
    await expect(page.getByTestId("chord-account-name")).toHaveText("Not signed in");
    await page.getByTestId("settings-close").click();
    await expect(page.getByTestId("account-mark-person")).toBeVisible();
  });
});

test.describe("the Chord account page", () => {
  test.beforeEach(async ({ page }) => {
    await open(page);
    await setMachines(page);
  });

  async function openPage(page: Page) {
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-chordAccount").click();
    await expect(page.getByTestId("settings-chord-account")).toBeVisible();
  }

  test("stands at the sidebar's foot, under a rule its full width", async ({ page }) => {
    await page.keyboard.press("ControlOrMeta+,");
    const nav = await box(page.locator("[data-testid='settings'] nav"));
    const foot = await box(page.getByTestId("settings-foot"));
    const chord = await box(page.getByTestId("settings-tab-chordAccount"));
    const last = await box(page.getByTestId("settings-tab-notifications"));
    await expect(page.getByTestId("settings-tab-accounts")).toHaveText("Harness accounts");
    expect(Math.abs(foot.x - nav.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(foot.x + foot.width - (nav.x + nav.width))).toBeLessThanOrEqual(1.5);
    expect(nav.y + nav.height - (foot.y + foot.height)).toBeLessThanOrEqual(1);
    expect(chord.y).toBeGreaterThan(last.y + last.height);
    await expect(page.getByTestId("settings-account-line")).toHaveText("Sign in");
  });

  test("keeps the foot in a short window while the tabs scroll", async ({ page }) => {
    await page.setViewportSize({ width: 1100, height: 380 });
    await page.keyboard.press("ControlOrMeta+,");
    const dialog = await box(page.getByTestId("settings"));
    const list = page.getByTestId("settings-tab-list");
    const chord = await box(page.getByTestId("settings-tab-chordAccount"));
    expect(chord.y + chord.height).toBeLessThanOrEqual(dialog.y + dialog.height);
    expect(await list.evaluate((node) => node.scrollHeight > node.clientHeight)).toBe(true);
    await list.evaluate((node) => (node.scrollTop = node.scrollHeight));
    const last = await box(page.getByTestId("settings-tab-notifications"));
    expect(last.y + last.height).toBeLessThanOrEqual((await box(page.getByTestId("settings-foot"))).y);
    expect((await box(page.getByTestId("settings-tab-chordAccount"))).y).toBe(chord.y);
  });

  test("signed out, is one card with one button", async ({ page }) => {
    await openPage(page);
    await expect(page.getByTestId("chord-account-name")).toHaveText("Not signed in");
    await expect(page.getByTestId("chord-account-sign-in")).toBeVisible();
    await expect(page.getByTestId("chord-account-syncs")).toHaveCount(0);
    await expect(page.getByTestId("chord-account-everywhere")).toHaveCount(0);
  });

  test("signed in, has the card, what syncs, then the machines", async ({ page }) => {
    await setOverview(page, signedIn());
    await openPage(page);
    await expect(page.getByTestId("chord-account-state")).toHaveText("Up to date, synced 2 min ago");
    const card = await box(page.getByTestId("chord-account-card"));
    const syncs = await box(page.getByTestId("chord-account-syncs"));
    const machines = await box(page.getByTestId("chord-account-everywhere"));
    expect(card.y + card.height).toBeLessThan(syncs.y);
    expect(syncs.y+syncs.height).toBeLessThan(machines.y);
 await expect(page.getByTestId("sync-part")).toHaveCount(2);
    await expect(page.getByTestId("machine-row")).toHaveCount(0);
    await page.getByTestId("machines-remote-link").click();
    await expect(page.getByTestId("machine-row")).toHaveCount(2);
    await expect(page.getByTestId("machines-count")).toHaveText("3 machines");
    await expect(page.getByTestId("this-machine-row").getByTestId("machine-remove")).toHaveCount(0);
  });

  test("opens a machine's removal under its row, and removes it on yes", async ({ page }) => {
    await setOverview(page, signedIn());
    await openPage(page);
    await page.getByTestId("settings-tab-machines").click();
    const row = page.locator('[data-testid="machine-row"][data-machine="air"]');
    await row.getByTestId("machine-remove").click();
    const ask = page.getByTestId("machine-remove-ask");
    await expect(ask).toBeVisible();
    await expect(ask).toContainText("Remove the other MacBook Air?");
    const under = await box(row.locator(".s-row"));
    const asked = await box(ask);
    expect(Math.abs(asked.y - (under.y + under.height))).toBeLessThanOrEqual(1.5);
    expect(Math.abs(asked.width - under.width)).toBeLessThanOrEqual(1);
    await expect(row.getByTestId("machine-remove")).toBeDisabled();
    await page.getByTestId("machine-remove-confirm").click();
    await expect(row).toHaveCount(0);
    await expect(page.getByTestId("machines-count")).toHaveText("2 machines");
    await expect.poll(() => accountCalls(page)).toEqual([["machineRemove", "air"]]);
    await expect(page.getByTestId("machine-removed-unsigned")).toHaveCount(0);
  });

  test("says when a machine's removal went unsigned, and offers a new account key", async ({ page }) => {
    await setOverview(page, signedIn());
    await page.evaluate(() =>
      (window as unknown as { __setRemovalSigned: (signed: boolean) => void }).__setRemovalSigned(false),
    );
    await openPage(page);
    await page.getByTestId("settings-tab-machines").click();
    const row = page.locator('[data-testid="machine-row"][data-machine="air"]');
    await row.getByTestId("machine-remove").click();
    await page.getByTestId("machine-remove-confirm").click();
    await expect(row).toHaveCount(0);
    const line = page.getByTestId("machine-removed-unsigned");
    await expect(line).toContainText("MacBook Air was removed without a signed statement");
    const last = await box(page.getByTestId("machine-row").last());
    const said = await box(line);
    expect(Math.abs(said.y - (last.y + last.height))).toBeLessThanOrEqual(1.5);
    // The words have as much room under them as above.
    const words = await box(line.locator("p"));
    expect(Math.abs(words.y - said.y - (said.y + said.height - words.y - words.height))).toBeLessThanOrEqual(2);
    await page.getByTestId("machine-removed-new-key").click();
    await expect(line).toHaveCount(0);
    await expect(page.getByTestId("new-key-ask")).toBeInViewport();
  });

  test("reads a part a newer Chord saved only, and says when the style sheet stays here", async ({ page }) => {
    await setOverview(page, signedIn({ newerKinds: ["workflow"], styleTooLarge: true }));
    await openPage(page);
    const agents = page.locator('[data-testid="sync-part"][data-part="agentsAndPreferences"]');
    await expect(agents.getByTestId("sync-part-read-only")).toBeVisible();
    await expect(agents.getByTestId("sync-part-switch")).toBeDisabled();
    const update = agents.getByTestId("sync-part-update");
    const toggle = await box(agents.getByTestId("sync-part-switch"));
    const button = await box(update);
    expect(button.x + button.width).toBeLessThanOrEqual(toggle.x);
    await update.click();
    await expect
      .poll(() => page.evaluate(() => (window as unknown as { __openedUrls?: string[] }).__openedUrls ?? []))
      .toEqual(["https://github.com/elva-labs/chord/releases/latest"]);
    const look = page.locator('[data-testid="sync-part"][data-part="look"]');
    await expect(look.getByTestId("sync-style-too-large")).toBeVisible();
    await expect(look.getByTestId("sync-part-switch")).toBeEnabled();
  });

  test("says a sign-out is refused while the key exists only here", async ({ page }) => {
    await setOverview(page, signedIn());
    await page.evaluate(() =>
      (window as unknown as { __setAccountSignOut: (a: unknown) => void }).__setAccountSignOut({ outcome: "keyNotKept" }),
    );
    await openPage(page);
    await page.getByTestId("chord-account-sign-out").click();
    await page.getByTestId("chord-account-sign-out-confirm").click();
    await expect(page.getByTestId("chord-account-key-not-kept")).toBeVisible();
    await expect(page.getByTestId("chord-account-key-not-kept")).toContainText(
      "Your account key exists only on this machine",
    );
    await expect(page.getByTestId("chord-account-name")).toHaveText("maja-lind");
  });

  test("says a machine without the keys is not set up here", async ({ page }) => {
    await setOverview(page, signedIn({ keys: "notHere", sync: { state: "off" } }));
    // A sign-in that ends without the keys opens setting up by itself once.
    await expect(page.getByTestId("account-set-up")).toBeVisible();
    await page.getByTestId("set-up-cancel").click();
    await expect(page.getByTestId("set-up-scrim")).toHaveCount(0);
    await openPage(page);
    await expect(page.getByTestId("chord-account-state")).toHaveText("Not set up on this machine");
    await expect(page.getByTestId("chord-account-more")).toBeVisible();
    await expect(page.getByTestId("chord-account-syncs")).toHaveCount(0);
  });

});
