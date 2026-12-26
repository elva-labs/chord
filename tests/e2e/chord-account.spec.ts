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
    const storage = await box(page.getByTestId("chord-account-storage"));
    const machines = await box(page.getByTestId("chord-account-everywhere"));
    expect(card.y + card.height).toBeLessThan(syncs.y);
    expect(syncs.y + syncs.height).toBeLessThan(storage.y);
    expect(storage.y + storage.height).toBeLessThan(machines.y);
    await expect(page.getByTestId("sync-part")).toHaveCount(3);
    await expect(page.getByTestId("sync-projects-fold")).toBeVisible();
    await expect(page.getByTestId("machine-row")).toHaveCount(0);
    await page.getByTestId("machines-remote-link").click();
    await expect(page.getByTestId("machine-row")).toHaveCount(2);
    await expect(page.getByTestId("machines-count")).toHaveText("3 machines");
    await expect(page.getByTestId("this-machine-row").getByTestId("machine-remove")).toHaveCount(0);
  });

  test("shows Sessions storage, changes retention, and previews and frees older copies", async ({ page }) => {
    const MB = 1024 * 1024;
    const GB = 1024 * MB;
    const nowSec = Math.floor(Date.now() / 1000);
    await setOverview(
      page,
      signedIn({
        storage: {
          usedBytes: 312 * MB,
          limitBytes: GB,
          retentionDays: null,
          streams: [
            { id: "old-a", bytes: 120 * MB, lastUpload: nowSec - 45 * DAY, removedAt: null },
            { id: "old-b", bytes: 60 * MB, lastUpload: nowSec - 120 * DAY, removedAt: null },
            { id: "fresh", bytes: 132 * MB, lastUpload: nowSec - 3 * DAY, removedAt: null },
          ],
        },
      }),
    );
    await openPage(page);

    const group = page.getByTestId("chord-account-storage");
    await expect(group.getByTestId("storage-usage")).toHaveText("312 MB of 1 GB");
    await expect(group.getByTestId("storage-retention-summary")).toHaveText("Oldest leave first");

    const usedBox = await box(group.getByTestId("storage-bar-used"));
    expect(usedBox.width).toBeGreaterThan(20);

    await group.getByTestId("storage-fold").click();
    await expect(group.getByTestId("storage-say")).toContainText("Oldest cloud copies leave first.");
    await group.getByTestId("storage-retention-select").selectOption("90");
    await expect.poll(() => accountCalls(page)).toContainEqual(["storageRetention", 90]);

    await group.getByTestId("storage-free-open").click();
    await expect(group.getByTestId("storage-free-inset")).toBeVisible();
    const leaving = group.getByTestId("storage-bar-leaving");
    await expect(leaving).toHaveAttribute("aria-label", "Would leave: 180 MB");
    await expect(group.getByTestId("storage-leaving-legend")).toHaveText("Would leave: 180 MB");
    const leavingBox = await box(leaving);
    expect(leavingBox.width).toBeGreaterThan(10);
    await expect(group.getByTestId("storage-free-confirm")).toHaveText("Take out 180 MB");

    await group.getByTestId("storage-age-90").click();
    await expect(group.getByTestId("storage-free-confirm")).toHaveText("Take out 60 MB");
    await group.getByTestId("storage-free-confirm").click();

    await expect(group.getByTestId("storage-usage")).toHaveText("252 MB of 1 GB");
    await expect(group.getByTestId("storage-free-inset")).toHaveCount(0);
  });

  test("shows the warm full-storage strip when the limit is reached", async ({ page }) => {
    const MB = 1024 * 1024;
    const GB = 1024 * MB;
    const nowSec = Math.floor(Date.now() / 1000);
    await setOverview(
      page,
      signedIn({
        storage: {
          usedBytes: GB,
          limitBytes: GB,
          retentionDays: null,
          streams: [
            { id: "gone-1", bytes: 0, lastUpload: nowSec - 90 * DAY, removedAt: nowSec - 2 * DAY },
            { id: "gone-2", bytes: 0, lastUpload: nowSec - 75 * DAY, removedAt: nowSec - 1 * DAY },
            { id: "live", bytes: GB, lastUpload: nowSec - 1 * DAY, removedAt: null },
          ],
        },
      }),
    );
    await openPage(page);

    await expect(page.getByTestId("storage-meter")).toHaveAttribute("data-full", "true");
    await expect(page.getByTestId("storage-full-strip")).toBeVisible();
    await expect(page.getByTestId("storage-full-strip")).toContainText("Full.");
    await expect(page.getByTestId("storage-full-strip")).toContainText("2 old cloud copies left this week.");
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

  test("lists projects that sync, toggles them, and shows why a project with no remote cannot sync", async ({ page }) => {
    const chord = "/home/ada/chord";
    const portal = "/home/ada/client-portal";
    const taxes = "/home/ada/tax-returns";
    const scratch = "/home/ada/scratch";
    await installFakeCore(page, {
      open: [chord, portal, taxes, scratch],
      projectIdentities: {
        [chord]: { identity: { remote: "github.com/elva-labs/chord" } },
        [portal]: { identity: { remote: "github.com/acme/client-portal" } },
        [taxes]: { identity: { remote: "github.com/acme/tax-returns" } },
        [scratch]: { identity: null, identityWhy: "noRemote", isGit: false },
      },
    });
    await page.goto("/");
    await expect(page.getByTestId("status-bar")).toBeVisible();
    await setMachines(page);
    await setOverview(
      page,
      signedIn({
        projects: [
          { id: "p-chord", identity: { remote: "github.com/elva-labs/chord" }, display: "github.com/elva-labs/chord", name: "chord", sync: true, never: [] },
          { id: "p-portal", identity: { remote: "github.com/acme/client-portal" }, display: "github.com/acme/client-portal", name: "client-portal", sync: true, never: [] },
        ],
      }),
    );

    await openPage(page);
    await expect(page.getByTestId("sync-projects-count")).toHaveText("2 of 4");
    await page.getByTestId("sync-projects-fold").click();
    const list = page.getByTestId("sync-projects-list");
    await expect(list).toBeVisible();
    const rows = list.getByTestId("sync-project-row");
    await expect(rows).toHaveCount(4);

    // Turning tax-returns on updates the count and calls accountProjectSync.
    const taxRow = rows.nth(2);
    await expect(taxRow).toContainText("tax-returns");
    await expect(taxRow.getByTestId("sync-project-sub")).toHaveText("Off");
    await taxRow.getByTestId("sync-project-switch").click();
    await expect(page.getByTestId("sync-projects-count")).toHaveText("3 of 4");
    await expect(taxRow.getByTestId("sync-project-sub")).toHaveText("github.com/acme/tax-returns");
    await expect.poll(() => accountCalls(page)).toEqual([
      ["projectSync", { remote: "github.com/acme/tax-returns" }, "tax-returns", true],
    ]);

    // A project with no remote has a disabled switch and an info tip explaining why.
    const scratchRow = rows.nth(3);
    await expect(scratchRow.getByTestId("sync-project-switch")).toBeDisabled();
    await expect(scratchRow.getByTestId("sync-project-sub")).toContainText("Add a git remote to sync");
    const infoBtn = scratchRow.getByTestId("sync-project-why-info");
    await infoBtn.focus();
    const tip = page.getByRole("tooltip");
    await expect(tip).toBeVisible();
    await expect(tip).toContainText("A remote lets your machines match this project.");
    const tipBox = await box(tip);
    expect(tipBox.x).toBeGreaterThanOrEqual(0);
    expect(tipBox.x + tipBox.width).toBeLessThanOrEqual(page.viewportSize()!.width);

    // Turning Sessions off explains why project switches are disabled and links via aria-describedby.
    const sessionsRow = page.locator('[data-testid="sync-part"][data-part="sessions"]');
    await sessionsRow.getByTestId("sync-part-switch").click();
    const reason = list.getByTestId("sync-projects-disabled-reason");
    await expect(reason).toBeVisible();
    await expect(reason).toContainText("Turn Sessions on above to change which projects sync.");
    await expect(rows.nth(0).getByTestId("sync-project-switch")).toBeDisabled();
    await expect(rows.nth(0).getByTestId("sync-project-switch")).toHaveAttribute(
      "aria-describedby",
      "sync-projects-disabled-reason",
    );

    // Newer Sessions schema explains that Chord needs an update.
    await setOverview(
      page,
      signedIn({
        newerKinds: ["project"],
        projects: [
          { id: "p-chord", identity: { remote: "github.com/elva-labs/chord" }, display: "github.com/elva-labs/chord", name: "chord", sync: true, never: [] },
        ],
      }),
    );
    await expect(reason).toBeVisible();
    await expect(reason).toContainText("Update Chord to change which projects sync.");
    await expect(rows.nth(0).getByTestId("sync-project-switch")).toBeDisabled();
    await expect(rows.nth(0).getByTestId("sync-project-switch")).toHaveAttribute(
      "aria-describedby",
      "sync-projects-disabled-reason",
    );
  });
});

test.describe("a remote path that cannot sync", () => {
  const WHY = "This remote path can't sync";
  const TIP = "Chord can't match this remote path safely across machines. A plain URL for the same repository will sync.";
  const link = "/home/ada/linked";

  test("the project menu and Settings give it its own reason", async ({ page }) => {
    await installFakeCore(page, {
      open: [link],
      projectIdentities: { [link]: { identity: null, identityWhy: "unsupportedRemotePath", isGit: true } },
    });
    await page.goto("/");
    await expect(page.getByTestId("status-bar")).toBeVisible();
    await setOverview(page, signedIn({ projects: [] }));

    const head = page.locator(`[data-row='project:${link}']`);
    await head.hover();
    await head.getByTestId("project-more").click();
    const menu = page.getByTestId("project-menu");
    await expect(menu.getByTestId("project-menu-sync-switch")).toBeDisabled();
    await expect(menu.getByTestId("project-menu-sync-why")).toContainText(WHY);
    await menu.getByTestId("project-menu-sync-why-info").focus();
    await expect(page.getByRole("tooltip")).toContainText(TIP);
    await page.keyboard.press("Escape");

    await setMachines(page);
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-chordAccount").click();
    await expect(page.getByTestId("settings-chord-account")).toBeVisible();
    await page.getByTestId("sync-projects-fold").click();
    const row = page.getByTestId("sync-projects-list").getByTestId("sync-project-row").first();
    await expect(row.getByTestId("sync-project-sub")).toContainText(WHY);
    await row.getByTestId("sync-project-why-info").focus();
    await expect(page.getByRole("tooltip")).toContainText(TIP);
  });
});

test.describe("the project menu sync switch", () => {
  test("toggles project sync in place, marks synced projects, and disables projects with no remote", async ({ page }) => {
    const chord = "/home/ada/chord";
    const scratch = "/home/ada/scratch";
    await installFakeCore(page, {
      open: [chord, scratch],
      projectIdentities: {
        [chord]: { identity: { remote: "github.com/elva-labs/chord" } },
        [scratch]: { identity: null, identityWhy: "noRemote", isGit: false },
      },
    });
    await page.goto("/");
    await expect(page.getByTestId("status-bar")).toBeVisible();
    await setOverview(page, signedIn({ projects: [] }));

    // Open chord's project menu and switch sync on.
    const chordHead = page.locator(`[data-row='project:${chord}']`);
    await expect(chordHead.getByTestId("project-synced")).toHaveCount(0);
    await chordHead.hover();
    await chordHead.getByTestId("project-more").click();
    const menu = page.getByTestId("project-menu");
    await expect(menu).toBeVisible();
    const toggle = menu.getByTestId("project-menu-sync-switch");
    await expect(toggle).toHaveRole("menuitemcheckbox");
    await expect(toggle).toBeEnabled();
    await expect(toggle).toHaveAttribute("aria-checked", "false");

    // Hovering the info icon reveals the tooltip inside the viewport.
    await menu.getByTestId("project-menu-sync-info").hover();
    const syncTip = page.getByRole("tooltip");
    await expect(syncTip).toBeVisible();
    await expect(syncTip).toContainText("Sessions, notes, conversations and work in progress, encrypted.");

    // Toggling switches it on and adds the synced mark beside the project name.
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-checked", "true");
    await expect(chordHead.getByTestId("project-synced")).toBeVisible();
    await expect.poll(() => accountCalls(page)).toEqual([
      ["projectSync", { remote: "github.com/elva-labs/chord" }, "chord", true],
    ]);

    // Close menu and open scratch's project menu (no remote).
    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);

    const scratchHead = page.locator(`[data-row='project:${scratch}']`);
    await scratchHead.hover();
    await scratchHead.getByTestId("project-more").click();
    await expect(menu).toBeVisible();
    await expect(menu.getByTestId("project-menu-sync-switch")).toBeDisabled();
    await expect(menu.getByTestId("project-menu-sync-switch")).toHaveAttribute("aria-checked", "false");
    await expect(menu.getByTestId("project-menu-sync-why")).toContainText("Add a git remote to sync.");
    await menu.getByTestId("project-menu-sync-why-info").focus();
    await expect(page.getByRole("tooltip")).toContainText("A remote lets your machines match this project.");
  });

  test("shows an inline alert error with retry when switching fails, and clears it on retry or project change", async ({ page }) => {
    const chord = "/home/ada/chord";
    const portal = "/home/ada/client-portal";
    await installFakeCore(page, {
      open: [chord, portal],
      projectIdentities: {
        [chord]: { identity: { remote: "github.com/elva-labs/chord" } },
        [portal]: { identity: { remote: "github.com/acme/client-portal" } },
      },
    });
    await page.goto("/");
    await expect(page.getByTestId("status-bar")).toBeVisible();
    await setOverview(page, signedIn({ projects: [] }));
    await page.evaluate(() => {
      (window as unknown as { __projectSyncFails?: string | null }).__projectSyncFails =
        "the sync state could not be saved";
    });

    const chordHead = page.locator(`[data-row='project:${chord}']`);
    await chordHead.hover();
    await chordHead.getByTestId("project-more").click();
    const menu = page.getByTestId("project-menu");
    await expect(menu).toBeVisible();
    const toggle = menu.getByTestId("project-menu-sync-switch");
    await toggle.click();

    // Error alert appears inside the still-open menu with a Retry button.
    const error = menu.getByTestId("project-menu-sync-error");
    await expect(error).toBeVisible();
    await expect(error).toHaveRole("alert");
    await expect(error).toContainText("The switch did not change.");
    await expect(error).toContainText("The sync state could not be saved.");
    await expect(toggle).toHaveAttribute("aria-checked", "false");
    await expect
      .poll(async () =>
        menu.evaluate((el) => {
          const err = el.querySelector("[data-testid='project-menu-sync-error']");
          if (!err) return null;
          const m = el.getBoundingClientRect();
          const e = err.getBoundingClientRect();
          return {
            insideLeft: e.left >= m.left - 1,
            insideRight: e.right <= m.right + 1,
            inViewport: m.left >= 0 && m.right <= window.innerWidth,
          };
        }),
      )
      .toEqual({ insideLeft: true, insideRight: true, inViewport: true });

    // Closing the menu and opening another project clears the stale error.
    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);
    const portalHead = page.locator(`[data-row='project:${portal}']`);
    await portalHead.hover();
    await portalHead.getByTestId("project-more").click();
    await expect(menu).toBeVisible();
    await expect(menu.getByTestId("project-menu-sync-error")).toHaveCount(0);

    // Reopening chord starts clean; trigger failure again, then clear failure and click Retry.
    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);
    await chordHead.hover();
    await chordHead.getByTestId("project-more").click();
    await expect(menu.getByTestId("project-menu-sync-error")).toHaveCount(0);
    await menu.getByTestId("project-menu-sync-switch").click();
    await expect(menu.getByTestId("project-menu-sync-error")).toBeVisible();

    await page.evaluate(() => {
      (window as unknown as { __projectSyncFails?: string | null }).__projectSyncFails = null;
    });
    await menu.getByTestId("project-menu-sync-retry").click();
    await expect(menu.getByTestId("project-menu-sync-error")).toHaveCount(0);
    await expect(menu.getByTestId("project-menu-sync-switch")).toHaveAttribute("aria-checked", "true");
    await expect(chordHead.getByTestId("project-synced")).toBeVisible();
  });

  test("dims the project sync switch while a save or retry is in flight", async ({ page }) => {
    const chord = "/home/ada/chord";
    await installFakeCore(page, {
      open: [chord],
      projectIdentities: { [chord]: { identity: { remote: "github.com/elva-labs/chord" } } },
    });
    await page.goto("/");
    await expect(page.getByTestId("status-bar")).toBeVisible();
    await setOverview(page, signedIn({ projects: [] }));
    await page.evaluate(() => {
      (window as unknown as { __projectSyncDefer?: boolean }).__projectSyncDefer = true;
    });

    const chordHead = page.locator(`[data-row='project:${chord}']`);
    await chordHead.hover();
    await chordHead.getByTestId("project-more").click();
    const menu = page.getByTestId("project-menu");
    const toggle = menu.getByTestId("project-menu-sync-switch");
    const opacity = () => toggle.evaluate((el) => getComputedStyle(el).opacity);
    await expect.poll(opacity).toBe("1");

    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-busy", "true");
    await expect.poll(opacity).toBe("0.5");
    await expect(toggle).toBeFocused();

    await page.evaluate(() => {
      (window as unknown as { __projectSyncPending: { reject: (r: string) => void }[] }).__projectSyncPending
        .shift()!
        .reject("the sync state could not be saved");
    });
    await expect(menu.getByTestId("project-menu-sync-error")).toBeVisible();
    await expect.poll(opacity).toBe("1");

    await menu.getByTestId("project-menu-sync-retry").click();
    await expect(toggle).toHaveAttribute("aria-busy", "true");
    await expect.poll(opacity).toBe("0.5");
    await expect(toggle).toBeFocused();

    await page.evaluate(() => {
      (window as unknown as { __projectSyncPending: { resolve: () => void }[] }).__projectSyncPending
        .shift()!
        .resolve();
    });
    await expect(toggle).toHaveAttribute("aria-checked", "true");
    await expect.poll(opacity).toBe("1");
    await expect(toggle).toBeFocused();
  });
});
