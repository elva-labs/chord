import { expect, test, type Page } from "@playwright/test";
import { installFakeCore } from "./fake";

// The sessions of the user's other machines, read only: the "On other
// machines" fold below Earlier in a project that syncs, its rows, the card
// shown in the conversation's place with its notes and work, and going on
// from its notes.

const CHORD = "/home/ada/chord";
const IDENTITY = { remote: "github.com/elva-labs/chord" };

function setOverview(page: Page, overview: Record<string, unknown>) {
  return page.evaluate(
    (overview) =>
      (
        window as unknown as { __setAccountOverview: (o: unknown) => void }
      ).__setAccountOverview(overview),
    overview,
  );
}

const now = Date.now();

const running = {
  token: "away-1",
  project: "p-chord",
  title: "Sync the session list",
  harness: "claude",
  harnessAccount: "maja@work",
  started: now - 3 * 3_600_000,
  lastTurn: now - 60_000,
  machineId: "d2",
  machine: "Mac mini",
  turn: "running",
  turnAt: now - 60_000,
  work: {
    branch: "feat/list",
    head: "0123456789abcdef",
    upstream: "fedcba9876543210",
    remote: true,
    fetched: true,
    unavailable: false,
    unpushed: 2,
    changed: {
      count: 1,
      files: [{ path: "src/lib/list.ts", mark: "changed" }],
    },
  },
  workAt: now - 60_000,
  worktree: null,
  notes: {
    brief: { text: "Sessions on other machines", at: now / 1000 },
    notes: [
      {
        id: 4,
        title: "Rows settled",
        summary: "Rows sit below Earlier.",
        at: now / 1000 - 600,
      },
    ],
    items: [{ id: 9, text: "Write the e2e spec", at: now / 1000 - 300 }],
  },
};

const idle = {
  ...running,
  token: "away-2",
  title: "Tidy the docs",
  turn: "idle",
  turnAt: null,
  lastTurn: now - 2 * 3_600_000,
  work: { ...running.work, unpushed: 0, changed: { count: 0, files: [] } },
  notes: {
    brief: null,
    notes: [
      {
        id: 1,
        title: "Docs read through",
        summary: "Two pages left.",
        at: now / 1000 - 7200,
      },
    ],
    items: [],
  },
};

const quiet = {
  ...idle,
  token: "away-3",
  title: "Try the old parser",
  lastTurn: now - 26 * 3_600_000,
  notes: { brief: null, notes: [], items: [] },
};

async function setup(
  page: Page,
  sync = true,
  elsewhere: unknown[] = [running, idle],
) {
  await installFakeCore(page, {
    open: [CHORD],
    projectIdentities: { [CHORD]: { identity: IDENTITY } },
  });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await setOverview(page, {
    signedIn: true,
    login: "maja-lind",
    keys: "held",
    sync: { state: "running" },
    lastSynced: Date.now(),
    projects: [
      { id: "p-chord", identity: IDENTITY, name: "chord", sync, never: [] },
    ],
    elsewhere,
  });
}

test("a project that syncs lists other machines' sessions and shows one as a read-only card", async ({
  page,
}) => {
  await setup(page);

  const fold = page.getByTestId("elsewhere-fold");
  await expect(fold).toContainText("On other machines · 2");
  // One runs there, so the fold stands open by itself.
  const rows = page.getByTestId("elsewhere-row");
  await expect(rows).toHaveCount(2);
  await expect(rows.first().getByTestId("elsewhere-row-machine")).toHaveText(
    "Mac mini",
  );
  await expect(rows.first().getByTestId("elsewhere-row-state")).toContainText(
    "Running there",
  );

  await rows.first().click();
  const card = page.getByTestId("elsewhere-card");
  await expect(card).toBeVisible();
  await expect(page.getByTestId("elsewhere-machine")).toHaveText("Mac mini");
  await expect(card.getByTestId("elsewhere-kicker")).toContainText(
    "Running on Mac mini now",
  );
  await expect(card.getByTestId("elsewhere-title")).toHaveText(
    "Sync the session list",
  );
  await expect(card.getByTestId("elsewhere-note")).toContainText(
    "Rows settled",
  );
  await expect(card.getByTestId("elsewhere-item")).toHaveText(
    "Open: Write the e2e spec",
  );
  await expect(card.getByTestId("elsewhere-work-line").first()).toContainText(
    "Branch feat/list, 2 commits not pushed",
  );
  await expect(card.getByTestId("elsewhere-composer")).toHaveText(
    "Running on Mac mini",
  );

  // Folding the list closes it; the card stays until something else is picked.
  await fold.click();
  await expect(rows).toHaveCount(0);
  await fold.click();
  await expect(rows).toHaveCount(2);
});

test("going on from its notes starts a fresh session named as it was", async ({
  page,
}) => {
  await setup(page);
  await page.evaluate(() => {
    (window as unknown as { __elsewhereBriefing: string }).__elsewhereBriefing =
      "Briefing from notes.";
  });
  await page.getByTestId("elsewhere-row").nth(1).click();
  await expect(page.getByTestId("elsewhere-kicker")).toContainText(
    "On Mac mini · last turn 2 hours ago",
  );
  await page.getByTestId("elsewhere-go-on").click();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await expect(
    page
      .locator("[data-testid='session-row']")
      .filter({ hasText: "Tidy the docs" }),
  ).toHaveCount(1);
  const calls = await page.evaluate(
    () => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls,
  );
  expect(calls).toContainEqual(["elsewhereBriefing", "away-2"]);
});

test("a failed briefing says why and keeps the card", async ({ page }) => {
  await setup(page);
  await page.evaluate(() => {
    (
      window as unknown as { __elsewhereBriefingFails: string }
    ).__elsewhereBriefingFails = "the notes did not reach the account";
  });
  await page.getByTestId("elsewhere-row").nth(1).click();
  await page.getByTestId("elsewhere-go-on").click();
  await expect(page.getByTestId("elsewhere-failed")).toHaveText(
    "the notes did not reach the account",
  );
  await expect(page.getByTestId("elsewhere-card")).toBeVisible();
});

test("while it runs there, going on asks first and Cancel keeps the card", async ({
  page,
}) => {
  await setup(page);
  await page.getByTestId("elsewhere-row").first().click();
  await page.getByTestId("elsewhere-go-on").click();
  const ask = page.getByTestId("elsewhere-ask");
  await expect(ask).toContainText(
    "It's still running on Mac mini. Start here anyway?",
  );
  await expect(page.getByTestId("elsewhere-ask-start")).toBeFocused();
  await page.getByTestId("elsewhere-ask-cancel").click();
  await expect(ask).toHaveCount(0);
  await expect(page.getByTestId("elsewhere-go-on")).toBeFocused();
  await page.getByTestId("elsewhere-go-on").click();
  await page.getByTestId("elsewhere-ask-start").click();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await expect(
    page
      .locator("[data-testid='session-row']")
      .filter({ hasText: "Sync the session list" }),
  ).toHaveCount(1);
});

test("a session that kept no notes cannot be gone on from and says why", async ({
  page,
}) => {
  await setup(page, true, [quiet]);
  await page.getByTestId("elsewhere-fold").click();
  await page.getByTestId("elsewhere-row").click();
  await expect(page.getByTestId("elsewhere-go-on")).toBeDisabled();
  await expect(page.getByTestId("elsewhere-go-on-off")).toHaveText(
    "It kept no notes",
  );
  await expect(page.getByTestId("elsewhere-go-on")).toHaveAccessibleDescription(
    "It kept no notes",
  );
});

test("the card takes the focus and the changes pane does not show this machine's changes under it", async ({
  page,
}) => {
  await setup(page);
  await page.getByTestId("elsewhere-row").nth(1).click();
  await expect(page.getByTestId("elsewhere-title")).toBeFocused();
  await expect(page.getByTestId("changes-elsewhere")).toHaveText(
    "This is Mac mini's session. Its work is on the card.",
  );
  await expect(page.getByTestId("file-tree")).toHaveCount(0);
  // The first Tab stays in the card, on its first control.
  await page.keyboard.press("Tab");
  await expect(
    page.getByTestId("elsewhere-card").locator(":focus"),
  ).toHaveCount(1);
});

test("a machine not yet listed draws no tag", async ({ page }) => {
  await setup(page, true, [{ ...running, machine: null }]);
  await expect(page.getByTestId("elsewhere-row")).toHaveCount(1);
  await expect(page.getByTestId("elsewhere-row-machine")).toHaveCount(0);
  await page.getByTestId("elsewhere-row").click();
  await expect(page.getByTestId("elsewhere-machine")).toHaveCount(0);
  await expect(page.getByTestId("elsewhere-kicker")).toContainText(
    "Running on another machine now",
  );
});

test("a project that does not sync lists none", async ({ page }) => {
  await setup(page, false);
  await expect(page.getByTestId("elsewhere-fold")).toHaveCount(0);
  await expect(page.getByTestId("elsewhere-row")).toHaveCount(0);
});

test("a row of a project not in front brings it forward and keeps the card", async ({
  page,
}) => {
  const OTHER = "/home/ada/scratch";
  await installFakeCore(page, {
    open: [CHORD, OTHER],
    projectIdentities: {
      [CHORD]: { identity: IDENTITY },
      [OTHER]: { identity: null, identityWhy: "noRemote", isGit: false },
    },
  });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await setOverview(page, {
    signedIn: true,
    login: "maja-lind",
    keys: "held",
    sync: { state: "running" },
    projects: [
      {
        id: "p-chord",
        identity: IDENTITY,
        name: "chord",
        sync: true,
        never: [],
      },
    ],
    elsewhere: [running],
  });
  await page.locator(`[data-row='project:${OTHER}']`).click();
  await page.getByTestId("elsewhere-row").click();
  await expect(page.getByTestId("elsewhere-card")).toBeVisible();
  await page.waitForTimeout(300);
  await expect(page.getByTestId("elsewhere-card")).toBeVisible();
});

test("the ask goes once the turn there is no longer running", async ({
  page,
}) => {
  await setup(page);
  await page.getByTestId("elsewhere-row").first().click();
  await page.getByTestId("elsewhere-go-on").click();
  await expect(page.getByTestId("elsewhere-ask")).toBeVisible();
  await setOverview(page, {
    signedIn: true,
    login: "maja-lind",
    keys: "held",
    sync: { state: "running" },
    lastSynced: Date.now(),
    projects: [
      {
        id: "p-chord",
        identity: IDENTITY,
        name: "chord",
        sync: true,
        never: [],
      },
    ],
    elsewhere: [{ ...running, turn: "cutOff" }, idle],
  });
  await expect(page.getByTestId("elsewhere-ask")).toHaveCount(0);
  await expect(page.getByTestId("elsewhere-go-on")).toBeEnabled();
  // The focus Start held moves to the way on.
  await expect(page.getByTestId("elsewhere-go-on")).toBeFocused();
});
