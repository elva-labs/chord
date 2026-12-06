import { expect, test, type Page } from "@playwright/test";
import { installFakeCore } from "./fake";

// Keyboard navigation inside the project menu's sync controls in both Chromium
// and WebKit: reaching the info buttons and menuitemcheckbox switch via Tab,
// activating them with Enter and Space without running New session, dismissing
// tooltips with Escape before the menu closes (from both focus and hover), and
// retrying a failed switch by keyboard.

const CHORD = "/home/ada/chord";
const SCRATCH = "/home/ada/scratch";

function setOverview(page: Page, overview: Record<string, unknown>) {
  return page.evaluate(
    (overview) =>
      (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview(overview),
    overview,
  );
}

const signedIn = (fields: Record<string, unknown> = {}) => ({
  signedIn: true,
  login: "maja-lind",
  keys: "held",
  sync: { state: "running" },
  lastSynced: Date.now() - 2 * 60_000,
  ...fields,
});

async function setup(page: Page) {
  await installFakeCore(page, {
    open: [CHORD, SCRATCH],
    projectIdentities: {
      [CHORD]: { identity: { remote: "github.com/elva-labs/chord" } },
      [SCRATCH]: { identity: null, identityWhy: "noRemote", isGit: false },
    },
  });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await setOverview(page, signedIn({ projects: [] }));
}

test.describe("project menu sync keyboard interaction", () => {
  test("reaches the info button and menuitemcheckbox switch by Tab, activates them, and dismisses tips before the menu", async ({
    page,
  }) => {
    await setup(page);

    // Open chord's project menu via its more button (focus stays on the pane's nav).
    const chordHead = page.locator(`[data-row='project:${CHORD}']`);
    await chordHead.hover();
    await chordHead.getByTestId("project-more").click();
    const menu = page.getByTestId("project-menu");
    await expect(menu).toBeVisible();

    const infoBtn = menu.getByTestId("project-menu-sync-info");
    const toggle = menu.getByTestId("project-menu-sync-switch");
    await expect(toggle).toHaveRole("menuitemcheckbox");
    await expect(toggle).toHaveAccessibleName("Sync to my other machines");

    // Tab moves into the menu onto the sync info button and opens its tooltip.
    await page.keyboard.press("Tab");
    await expect(infoBtn).toBeFocused();
    const tip = page.getByRole("tooltip");
    await expect(tip).toBeVisible();
    await expect(tip).toContainText("Sessions, notes, conversations and work in progress, encrypted.");

    // Escape closes ONLY the tooltip and leaves the menu open with focus intact.
    await page.keyboard.press("Escape");
    await expect(tip).toHaveCount(0);
    await expect(menu).toBeVisible();
    await expect(infoBtn).toBeFocused();

    // Space and Enter on the focused info button own activation (reopen/close tip, never start a session).
    await page.keyboard.press("Space");
    await expect(tip).toBeVisible();
    await expect(menu).toBeVisible();
    await expect(page.locator("[data-testid='session-row']")).toHaveCount(0);

    await page.keyboard.press("Enter");
    await expect(tip).toHaveCount(0);
    await expect(menu).toBeVisible();
    await expect(page.locator("[data-testid='session-row']")).toHaveCount(0);

    // Tab moves from the info button to the menuitemcheckbox switch.
    await page.keyboard.press("Tab");
    await expect(toggle).toBeFocused();

    // Space toggles sync on without closing the menu or starting a session.
    await page.keyboard.press("Space");
    await expect(toggle).toHaveAttribute("aria-checked", "true");
    await expect(menu).toBeVisible();
    await expect(toggle).toBeFocused();
    await expect(chordHead.getByTestId("project-synced")).toBeVisible();
    await expect(page.locator("[data-testid='session-row']")).toHaveCount(0);

    // Enter toggles sync back off without starting a session.
    await page.keyboard.press("Enter");
    await expect(toggle).toHaveAttribute("aria-checked", "false");
    await expect(menu).toBeVisible();
    await expect(toggle).toBeFocused();
    await expect(chordHead.getByTestId("project-synced")).toHaveCount(0);
    await expect(page.locator("[data-testid='session-row']")).toHaveCount(0);

    // Escape with no tip open closes the menu.
    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);
  });

  test("dismisses a hover-opened tooltip on Escape while keeping the project menu open", async ({ page }) => {
    await setup(page);

    const chordHead = page.locator(`[data-row='project:${CHORD}']`);
    await chordHead.hover();
    await chordHead.getByTestId("project-more").click();
    const menu = page.getByTestId("project-menu");
    await expect(menu).toBeVisible();

    // Open tooltip via pointer hover (focus remains on nav, not the info button).
    await menu.getByTestId("project-menu-sync-info").hover();
    const tip = page.getByRole("tooltip");
    await expect(tip).toBeVisible();

    // First Escape dismisses only the hovered tooltip; menu stays open.
    await page.keyboard.press("Escape");
    await expect(tip).toHaveCount(0);
    await expect(menu).toBeVisible();

    // Second Escape closes the menu.
    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);
  });

  test("reaches the retry button by keyboard after a failed switch and skips disabled switches on no-remote projects", async ({
    page,
  }) => {
    await setup(page);
    await page.evaluate(() => {
      (window as unknown as { __projectSyncFails?: string | null }).__projectSyncFails =
        "the sync state could not be saved";
    });

    const chordHead = page.locator(`[data-row='project:${CHORD}']`);
    await chordHead.hover();
    await chordHead.getByTestId("project-more").click();
    const menu = page.getByTestId("project-menu");
    await expect(menu).toBeVisible();

    // Tab to info, Escape tip, Tab to switch, Space to trigger failed IPC.
    await page.keyboard.press("Tab");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Tab");
    const toggle = menu.getByTestId("project-menu-sync-switch");
    await expect(toggle).toBeFocused();
    await page.keyboard.press("Space");

    await expect(menu.getByTestId("project-menu-sync-error")).toBeVisible();
    const retry = menu.getByTestId("project-menu-sync-retry");
    await expect(retry).toBeVisible();

    // A retry that fails again keeps focus on the switch (never drops to BODY),
    // and Tab reaches Retry again.
    await page.keyboard.press("Tab");
    await expect(retry).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(menu.getByTestId("project-menu-sync-error")).toBeVisible();
    await expect(toggle).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(retry).toBeFocused();

    // Clear the error condition and press Enter on Retry: focus moves to the
    // project switch before Retry unmounts, and menu navigation keeps working.
    await page.evaluate(() => {
      (window as unknown as { __projectSyncFails?: string | null }).__projectSyncFails = null;
    });
    await page.keyboard.press("Enter");
    await expect(menu.getByTestId("project-menu-sync-error")).toHaveCount(0);
    await expect(toggle).toHaveAttribute("aria-checked", "true");
    await expect(toggle).toBeFocused();
    await expect(menu).toBeVisible();

    // ArrowDown from the focused switch moves menu highlight to Close project,
    // ArrowUp walks back up through Sync to Make inactive, and Enter activates it.
    await page.keyboard.press("ArrowDown");
    await expect(menu.getByTestId("close-project")).toHaveClass(/\bat\b/);
    await page.keyboard.press("ArrowUp");
    await expect(menu.getByTestId("project-menu-sync")).toHaveClass(/\bat\b/);
    await page.keyboard.press("ArrowUp");
    await expect(menu.getByTestId("project-menu-inactive")).toHaveClass(/\bat\b/);
    await page.keyboard.press("Enter");
    await expect(menu).toHaveCount(0);
    await expect(page.getByTestId("inactive-fold")).toBeVisible();

    // No-remote project: Tab skips the disabled switch and reaches the why-info button.
    const scratchHead = page.locator(`[data-row='project:${SCRATCH}']`);
    await scratchHead.hover();
    await scratchHead.getByTestId("project-more").click();
    await expect(menu).toBeVisible();
    await page.keyboard.press("Tab");
    await expect(menu.getByTestId("project-menu-sync-info")).toBeFocused();
    await page.keyboard.press("Tab");
    const whyInfo = menu.getByTestId("project-menu-sync-why-info");
    await expect(whyInfo).toBeFocused();
    await expect(page.getByRole("tooltip")).toContainText("A remote lets your machines match this project.");
    await page.keyboard.press("Escape");
    await expect(page.getByRole("tooltip")).toHaveCount(0);
    await expect(menu).toBeVisible();
  });

  test("ignores a deferred failure after menu dismissal and reopening", async ({ page }) => {
    await setup(page);
    await page.evaluate(() => {
      (window as unknown as { __projectSyncDefer?: boolean }).__projectSyncDefer = true;
    });

    const chordHead = page.locator(`[data-row='project:${CHORD}']`);
    await chordHead.hover();
    await chordHead.getByTestId("project-more").click();
    const menu = page.getByTestId("project-menu");
    await expect(menu).toBeVisible();

    // Start a deferred switch request, verify busy state, close and reopen the menu.
    const toggle = menu.getByTestId("project-menu-sync-switch");
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-busy", "true");

    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);

    await chordHead.hover();
    await chordHead.getByTestId("project-more").click();
    await expect(menu).toBeVisible();

    // Reject the stale deferred request: the reopened menu stays error-free.
    await page.evaluate(() => {
      const pending = (
        window as unknown as { __projectSyncPending?: { reject: (reason: string) => void }[] }
      ).__projectSyncPending;
      pending?.shift()?.reject("stale failure after dismissal");
    });
    await expect(menu.getByTestId("project-menu-sync-error")).toHaveCount(0);

    // Out-of-order pair: start two attempts, resolve the newer one, then reject the older one.
    await toggle.click();
    await toggle.click();
    await page.evaluate(() => {
      const pending = (
        window as unknown as {
          __projectSyncPending?: { resolve: () => void; reject: (reason: string) => void }[];
        }
      ).__projectSyncPending!;
      const older = pending.shift()!;
      const newer = pending.shift()!;
      newer.resolve();
      older.reject("older stale failure");
    });
    await expect(toggle).toHaveAttribute("aria-checked", "true");
    await expect(menu.getByTestId("project-menu-sync-error")).toHaveCount(0);
  });
});
