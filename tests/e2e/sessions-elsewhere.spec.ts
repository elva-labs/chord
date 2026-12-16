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

test("a session on a machine named the same as this one reads as the other one in its header", async ({ page }) => {
  await setup(page);
  await setOverview(page, {
    signedIn: true,
    login: "maja-lind",
    keys: "held",
    sync: { state: "running" },
    lastSynced: Date.now(),
    machineName: "Mac mini",
    projects: [{ id: "p-chord", identity: IDENTITY, name: "chord", sync: true, never: [] }],
    elsewhere: [running, idle],
  });

  const rows = page.getByTestId("elsewhere-row");
  await expect(rows.first().getByTestId("elsewhere-row-machine")).toHaveText("the other Mac mini");
  await rows.first().click();
  await expect(page.getByTestId("elsewhere-machine")).toHaveText("the other Mac mini");
});

test("a fold closed by hand stays closed after a reload", async ({ page }) => {
  await setup(page);
  const fold = page.getByTestId("elsewhere-fold");
  const rows = page.getByTestId("elsewhere-row");
  await expect(rows).toHaveCount(2);
  await fold.click();
  await expect(rows).toHaveCount(0);

  await setup(page);
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await expect(rows).toHaveCount(0);

  await fold.click();
  await setup(page);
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

test("the card shows the work snapshot, held-back files, and newer-work strip", async ({
  page,
}) => {
  const withSnapshot = {
    ...idle,
    token: "away-snap",
    title: "Tighten the snapshot filter",
    work: {
      ...running.work,
      unpushed: 2,
      changed: {
        count: 3,
        files: [
          { path: "src/filter.rs", mark: "changed" },
          { path: ".env.local", mark: "untracked" },
          { path: "fixtures/trust.sqlite", mark: "untracked" },
        ],
      },
    },
    workAt: now - 5 * 60_000,
    workSince: now - 2 * 60_000,
    snapshot: {
      stream: "snap-1",
      at: now - 15 * 60_000,
      size: 1400 * 1024,
      head: "0123456789abcdef",
      tooLarge: false,
      leftOut: [
        { path: ".env.local", reason: "neverCarry", pattern: ".env.*" },
        { path: "keys/dev.secret", reason: "projectNever", pattern: "*.secret" },
        { path: "fixtures/trust.sqlite", reason: "tooLarge", size: 48 * 1024 * 1024 },
      ],
      leftOutMore: 0,
    },
    snapshotRemoved: false,
  };
  await setup(page, true, [withSnapshot]);

  const row = page.getByTestId("elsewhere-row");
  await expect(row).toHaveCount(1);
  await row.click();

  const card = page.getByTestId("elsewhere-card");
  await expect(card.getByTestId("elsewhere-newer-strip")).toBeVisible();
  await expect(card.getByTestId("elsewhere-newer-strip")).toContainText(
    "Newer work is still on Mac mini.",
  );
  await card.getByTestId("elsewhere-newer-info").focus();
  await expect(page.getByRole("tooltip")).toContainText(
    "have not reached the account",
  );

  await expect(card.getByTestId("elsewhere-snapshot-line")).toContainText(
    "In your account · 1.4 MB",
  );
  const leftOut = card.getByTestId("elsewhere-left-out-line");
  await expect(leftOut).toHaveCount(3);
  await expect(leftOut.nth(0)).toContainText("Left out: .env.local");
  await expect(leftOut.nth(1)).toContainText("Left out: keys/dev.secret");
  await expect(leftOut.nth(2)).toContainText(
    "Left out: fixtures/trust.sqlite, 48 MB",
  );
});

test("the card shows too-large and removed snapshot states", async ({
  page,
}) => {
  const tooLarge = {
    ...idle,
    token: "away-big",
    title: "Rebuild the index",
    work: { ...running.work, unpushed: 5, changed: { count: 0, files: [] } },
    snapshot: {
      stream: "snap-big",
      at: now - 10 * 60_000,
      size: 78 * 1024 * 1024,
      head: "0123456789abcdef",
      tooLarge: true,
      leftOut: [],
      leftOutMore: 0,
    },
    snapshotRemoved: false,
  };
  const removed = {
    ...idle,
    token: "away-gone",
    title: "Old spike",
    work: { ...running.work, unpushed: 1, changed: { count: 0, files: [] } },
    snapshot: {
      stream: "snap-gone",
      at: now - 86_400_000,
      size: 256 * 1024,
      head: "0123456789abcdef",
      tooLarge: false,
      leftOut: [],
      leftOutMore: 0,
    },
    snapshotRemoved: true,
  };
  await setup(page, true, [tooLarge, removed]);

  const rows = page.getByTestId("elsewhere-row");
  await expect(rows.nth(0).getByTestId("elsewhere-row-state")).toContainText(
    "Too large to carry",
  );
  await rows.nth(0).click();
  await expect(page.getByTestId("elsewhere-snapshot-line")).toContainText(
    "Too large to carry · 78 MB",
  );
  await expect(page.getByTestId("elsewhere-snapshot-line")).toContainText(
    "Push the commits",
  );

  await rows.nth(1).click();
  await expect(page.getByTestId("elsewhere-snapshot-line")).toContainText(
    "Its work is no longer in the account",
  );
});

test("the card reports when unpushed commits contain a never-carry file", async ({
  page,
}) => {
  const heldBack = {
    ...idle,
    token: "away-incommit",
    title: "Add env config",
    work: { ...running.work, unpushed: 1, changed: { count: 0, files: [] } },
    snapshot: {
      stream: null,
      head: null,
      at: now - 5 * 60_000,
      size: 0,
      tooLarge: false,
      leftOut: [{ path: ".env", reason: "inCommit", pattern: ".env" }],
      leftOutMore: 0,
    },
    snapshotRemoved: false,
  };
  await setup(page, true, [heldBack]);

  const row = page.getByTestId("elsewhere-row").first();
  await expect(row.getByTestId("elsewhere-row-state")).toContainText(
    "Nothing in account",
  );
  await row.click();
  const line = page.getByTestId("elsewhere-snapshot-line");
  await expect(line).toContainText(
    "Nothing from this checkout is in the account: .env is in its unpushed commits.",
  );
  await line.locator("button").focus();
  await expect(page.getByRole("tooltip")).toContainText("not file contents");
});
