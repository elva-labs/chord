import { expect, test, type Page } from "@playwright/test";
import { installFakeCore } from "./fake";

// The fold "Waits on you" at the foot of the sessions pane: it holds each
// run of continuing a session here that waits on the user and has no open
// project to sit under, whether or not any project is open, pinned above
// the chats, and is not there while none waits.

const CHORD = "/home/ada/chord";
const PORTAL = "/home/ada/portal";

const BROKEN = {
  token: "broken-1",
  project: null,
  title: null,
  harness: null,
  harnessAccount: null,
  machineId: null,
  machine: null,
  waiting: {
    reason:
      "What continuing it here did could not be read back from the state folder (missing field `project`). Undo is off: look over /elsewhere/checkout by hand, then let it go.",
    checkout: "/elsewhere/checkout",
    kept: null,
    whole: false,
    onlyForget: true,
    worktree: false,
    backOn: null,
  },
};

const OWN = {
  ...BROKEN,
  token: "own-1",
  project: CHORD,
  title: "Storage meter",
  machine: "Mac mini",
  waiting: { ...BROKEN.waiting, reason: "Its record could not be read.", checkout: CHORD },
};

/** Opens the window on `open` with `runs` saved as waiting in the core. */
async function launch(page: Page, open: string[], runs: unknown[]) {
  await installFakeCore(page, { open, settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.evaluate((list) => sessionStorage.setItem("fake.continueWaiting", JSON.stringify(list)), runs);
  await page.reload();
  await expect(page.getByTestId("status-bar")).toBeVisible();
}

const accountCalls = (page: Page) =>
  page.evaluate(() => (window as unknown as { __accountCalls?: unknown[][] }).__accountCalls ?? []);

/** The fold stands below everything in the tree and right above the chats. */
async function expectAtFoot(page: Page) {
  const fold = (await page.getByTestId("waits-on-you").boundingBox())!;
  const tree = (await page.locator('[data-testid="sessions-nav"] .tree').boundingBox())!;
  const chats = (await page.getByTestId("chats-foot").boundingBox())!;
  expect(fold.y).toBeGreaterThanOrEqual(tree.y + tree.height - 1);
  expect(fold.y + fold.height).toBeLessThanOrEqual(chats.y + 1);
}

test("with no project open, a broken run sits in Waits on you and is let go from its card", async ({ page }) => {
  await launch(page, [], [BROKEN]);
  await expect(page.getByTestId("agent-status")).toContainText("Open a project to start.");
  const fold = page.getByTestId("waits-on-you");
  await expect(fold).toBeVisible();
  await expect(fold.getByTestId("waits-fold")).toHaveText("Waits on you · 1");
  await expect(fold.getByTestId("waits-fold")).toHaveAttribute("aria-expanded", "true");
  await expectAtFoot(page);

  const row = fold.getByTestId("elsewhere-row");
  await expect(row).toBeVisible();
  await expect(row).toContainText("Untitled session");
  await expect(row).toContainText("Continuing waits on you");
  await row.click();
  const card = page.getByTestId("elsewhere-card");
  await expect(card).toBeVisible();
  await expect(card.getByTestId("continue-unsure-text")).toContainText("/elsewhere/checkout");
  await expect(fold.locator(".away-row.on")).toHaveCount(1);

  await card.getByTestId("continue-keep").click();
  await expect.poll(() => accountCalls(page)).toContainEqual(["continueForget", "broken-1"]);
  await expect(card.getByTestId("continue-ended")).toContainText("Kept as it is.");
});

test("with projects open, a run with no open project sits in Waits on you, and one with its project in its project", async ({
  page,
}) => {
  await launch(page, [PORTAL, CHORD], [BROKEN, OWN]);
  const fold = page.getByTestId("waits-on-you");
  await expect(fold.getByTestId("waits-fold")).toHaveText("Waits on you · 1");
  await expect(fold.getByTestId("elsewhere-row")).toHaveCount(1);
  await expect(fold.getByTestId("elsewhere-row")).toContainText("Untitled session");
  await expectAtFoot(page);

  // The run of chord stays in chord's fold of its other machines' sessions,
  // and no project borrows the broken one.
  const chord = page.getByTestId("project-section").filter({ has: page.getByTitle(CHORD, { exact: true }) });
  const portal = page.getByTestId("project-section").filter({ has: page.getByTitle(PORTAL, { exact: true }) });
  await expect(chord.getByTestId("elsewhere-row")).toHaveCount(1);
  await expect(chord.getByTestId("elsewhere-row")).toContainText("Storage meter");
  await expect(portal.getByTestId("elsewhere-row")).toHaveCount(0);

  // It folds like any fold, and keeps the cursor path.
  await fold.getByTestId("waits-fold").click();
  await expect(fold.getByTestId("waits-fold")).toHaveAttribute("aria-expanded", "false");
  await expect(fold.getByTestId("elsewhere-row")).toHaveCount(0);
  await fold.getByTestId("waits-fold").click();
  await fold.getByTestId("elsewhere-row").click();
  await expect(page.getByTestId("elsewhere-card").getByTestId("continue-keep")).toHaveText("Let it go");
});

test("with every run under an open project, there is no Waits on you", async ({ page }) => {
  await launch(page, [CHORD], [OWN]);
  await expect(page.getByTestId("elsewhere-row")).toHaveCount(1);
  await expect(page.getByTestId("waits-on-you")).toHaveCount(0);
});
