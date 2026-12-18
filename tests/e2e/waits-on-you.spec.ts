import { expect, test, type Page } from "@playwright/test";
import { installFakeCore } from "./fake";

// The fold "Waits on you" at the foot of the sessions pane: it holds each
// run of continuing a session here that waits on the user and has no
// project in use to sit under, whether or not any project is open, pinned
// above the chats, and is not there while none waits.

const CHORD = "/home/ada/chord";
const PORTAL = "/home/ada/portal";
const DAY = 24 * 3_600_000;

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

/** A run of chord, not broken, that can be claimed again. */
const CLAIMABLE = {
  ...OWN,
  token: "claim-1",
  waiting: { ...OWN.waiting, whole: true, onlyForget: false, backOn: "main" },
};

const CONTINUED = {
  outcome: "continued",
  token: "claim-1",
  harness: "claude-code",
  harnessAccount: null,
  placed: { conversation: {}, session: "placed-1", receipt: {} },
  folder: CHORD,
  project: CHORD,
  checkout: CHORD,
  worktree: false,
  branch: "storage-meter",
  head: "4c1e9a2f00112233",
  kept: null,
  machineId: "d2",
  machine: "Mac mini",
  unpushed: 0,
  changed: 0,
  workAt: null,
  leftOut: [],
  leftOutMore: 0,
  workNotCarried: null,
  fromPlatform: "macos",
  projectRootThere: "/Users/sam/chord",
};

/** Opens the window on `open` with `runs` saved as waiting in the core,
    each project used `used` milliseconds ago. */
async function launch(page: Page, open: string[], runs: unknown[], used?: Record<string, number>) {
  await installFakeCore(page, { open, used, settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.evaluate((list) => sessionStorage.setItem("fake.continueWaiting", JSON.stringify(list)), runs);
  await page.reload();
  await expect(page.getByTestId("status-bar")).toBeVisible();
}

const section = (page: Page, path: string) =>
  page.getByTestId("project-section").filter({ has: page.getByTitle(path, { exact: true }) });

const accountCalls = (page: Page) =>
  page.evaluate(() => (window as unknown as { __accountCalls?: unknown[][] }).__accountCalls ?? []);

/** The fold stands below everything in the tree, its last row clear of the
    quick chats bubble. */
async function expectAtFoot(page: Page) {
  const fold = (await page.getByTestId("waits-on-you").boundingBox())!;
  const tree = (await page.locator('[data-testid="sessions-nav"] .tree').boundingBox())!;
  const last = (await page.getByTestId("waits-on-you").locator("[data-row]").last().boundingBox())!;
  const chats = (await page.getByTestId("quick-chats-bubble").boundingBox())!;
  expect(fold.y).toBeGreaterThanOrEqual(tree.y + tree.height - 1);
  expect(last.y + last.height).toBeLessThanOrEqual(chats.y);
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
  // The card says how it ended; nothing waits, so the fold is gone.
  await expect(card.getByTestId("continue-ended")).toContainText("Kept as it is.");
  await expect(page.getByTestId("waits-on-you")).toHaveCount(0);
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

test("a run of a project folded under Inactive sits in Waits on you", async ({ page }) => {
  await launch(page, [PORTAL, CHORD], [OWN], { [PORTAL]: 0, [CHORD]: 30 * DAY });
  await expect(page.getByTestId("inactive-fold")).toHaveText(/1 project/);
  const fold = page.getByTestId("waits-on-you");
  await expect(fold.getByTestId("elsewhere-row")).toHaveCount(1);
  await expect(fold.getByTestId("elsewhere-row")).toContainText("Storage meter");
  await expect(section(page, PORTAL).getByTestId("elsewhere-row")).toHaveCount(0);
});

test("a run moves to its project as it opens and back as it closes, and the fold opens again for it", async ({ page }) => {
  await launch(page, [PORTAL], [OWN]);
  const fold = page.getByTestId("waits-on-you");
  await expect(fold.getByTestId("elsewhere-row")).toHaveCount(1);
  await fold.getByTestId("waits-fold").click();
  await expect(fold.getByTestId("waits-fold")).toHaveAttribute("aria-expanded", "false");

  await page.evaluate((path) => (window as unknown as { __openRequested: (paths: string[]) => void }).__openRequested([path]), CHORD);
  await expect(section(page, CHORD).getByTestId("elsewhere-row")).toHaveCount(1);
  await expect(page.getByTestId("waits-on-you")).toHaveCount(0);

  const head = page.locator(`[data-row="project:${CHORD}"]`);
  await head.hover();
  await head.getByTestId("project-more").click();
  await head.getByTestId("close-project").click();
  await expect(page.locator(`[data-row="project:${CHORD}"]`)).toHaveCount(0);
  await expect(fold.getByTestId("waits-fold")).toHaveAttribute("aria-expanded", "true");
  await expect(fold.getByTestId("elsewhere-row")).toHaveCount(1);
});

test("the fold goes as a run is let go, and its card says so until it is left", async ({ page }) => {
  await launch(page, [PORTAL], [BROKEN]);
  const fold = page.getByTestId("waits-on-you");
  await fold.getByTestId("elsewhere-row").click();
  const card = page.getByTestId("elsewhere-card");
  await card.getByTestId("continue-keep").click();
  await expect(card.getByTestId("continue-ended")).toContainText("Kept as it is.");
  await expect(page.getByTestId("waits-on-you")).toHaveCount(0);

  await page.locator(`[data-row="project:${PORTAL}"]`).click();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await expect(page.getByTestId("waits-on-you")).toHaveCount(0);
});

test("claiming a run of a project not open opens that project, the session under it", async ({ page }) => {
  await launch(page, [PORTAL], [CLAIMABLE]);
  await page.evaluate((outcome) => Object.assign(window, { __continueClaim: { "claim-1": outcome } }), CONTINUED);
  await page.getByTestId("waits-on-you").getByTestId("elsewhere-row").click();
  const card = page.getByTestId("elsewhere-card");
  await card.getByTestId("continue-claim").click();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await expect(page.getByTestId("waits-on-you")).toHaveCount(0);
  await expect(section(page, CHORD).getByTestId("session-row").filter({ hasText: "Storage meter" })).toHaveCount(1);
});

test("the keyboard walks from the fold to its row and opens the card", async ({ page }) => {
  await launch(page, [PORTAL], [BROKEN]);
  await page.locator(`[data-row="project:${PORTAL}"]`).click();
  await page.keyboard.press("ArrowDown");
  const toggle = page.getByTestId("waits-fold");
  await expect(toggle).toHaveClass(/cursor/);
  await page.keyboard.press("Enter");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await page.keyboard.press("Enter");
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("ArrowDown");
  await expect(page.locator('[data-row="away:broken-1"]')).toHaveClass(/cursor/);
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("elsewhere-card")).toBeVisible();
});

test("a run whose project cannot be opened is not claimed, and waits on with why", async ({ page }) => {
  await launch(page, [PORTAL], [CLAIMABLE]);
  await page.evaluate(
    ([path, outcome]) =>
      Object.assign(window, {
        __continueClaim: { "claim-1": outcome },
        __projectInfoFails: { [path as string]: `No such folder: ${path}` },
      }),
    [CHORD, CONTINUED] as const,
  );
  const fold = page.getByTestId("waits-on-you");
  await fold.getByTestId("elsewhere-row").click();
  const card = page.getByTestId("elsewhere-card");
  await card.getByTestId("continue-claim").click();
  await expect(card.getByTestId("continue-unsure-left")).toContainText(`No such folder: ${CHORD}`);
  await expect(card.getByTestId("continue-claim")).toBeEnabled();
  expect((await accountCalls(page)).filter((call) => call[0] === "continueClaim")).toEqual([]);
  await expect(fold.getByTestId("elsewhere-row")).toHaveCount(1);
  await expect(page.locator(`[data-row="project:${CHORD}"]`)).toHaveCount(0);
});
