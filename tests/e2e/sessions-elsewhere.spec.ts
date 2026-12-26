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

test("a project that syncs lists other machines' sessions, and one that cannot be reached shows its line", async ({
  page,
}) => {
  await setup(page);

  const fold = page.getByTestId("elsewhere-fold");
  await expect(fold).toContainText("On other machines · 2");
  // One runs there, so the fold stands open by itself.
  const rows = page.getByTestId("elsewhere-row");
  await expect(rows).toHaveCount(2);
  await expect(rows.first().getByTestId("elsewhere-row-machine")).toHaveText("Mac mini");
  await expect(rows.first().getByTestId("elsewhere-row-state")).toContainText("Running there");

  await rows.nth(1).click();
  await expect(page.getByTestId("away-view")).toBeVisible();
  await expect(page.getByTestId("elsewhere-machine")).toHaveText("Mac mini");
  await expect(page.getByTestId("move-text")).toHaveText(/^Mac mini cannot be opened from here for now, and its conversation has not reached your account\.$/);
  await expect(page.getByTestId("away-composer")).toHaveAttribute("aria-disabled", "true");
  await expect(page.getByTestId("changes-elsewhere")).toHaveText(
    "This is Mac mini's session. Its changes show here once it is open or moves here.",
  );
  await expect(page.getByTestId("file-tree")).toHaveCount(0);

  // Folding the list closes it; the session stays until something else is picked.
  await fold.click();
  await expect(rows).toHaveCount(0);
  await expect(page.getByTestId("away-view")).toBeVisible();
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

test("a machine not yet listed draws no tag", async ({ page }) => {
  await setup(page, true, [{ ...running, machine: null }]);
  await expect(page.getByTestId("elsewhere-row")).toHaveCount(1);
  await expect(page.getByTestId("elsewhere-row-machine")).toHaveCount(0);
  await page.getByTestId("elsewhere-row").click();
  await expect(page.getByTestId("elsewhere-machine")).toHaveCount(0);
  await expect(page.getByTestId("move-text")).toContainText("Another machine");
});

test("a project that does not sync lists none", async ({ page }) => {
  await setup(page, false);
  await expect(page.getByTestId("elsewhere-fold")).toHaveCount(0);
  await expect(page.getByTestId("elsewhere-row")).toHaveCount(0);
});

/** Has the machine the sessions are on awake and reachable. */
const reachable = (page: Page) =>
  page.addInitScript(() =>
    localStorage.setItem("fake.relay", JSON.stringify({
      relay: { state: "connected" },
      machines: [{ device: "d-other", machine: "d2", name: "Mac mini", platform: "macos", state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: Date.now() }],
    })),
  );

test("an agent that cannot bring its conversation along starts from its notes, named as it was", async ({ page }) => {
  await reachable(page);
  await setup(page);
  await page.evaluate(() => {
    const line = { kind: "cannotCarry", id: "carry", level: "refuse", harness: "gemini", text: "It keeps its conversation there." };
    Object.assign(window, {
      __elsewhereBriefing: "Briefing from notes.",
      __continueChecks: { "away-2": { token: "away-2", project: null, lines: [line], places: [], canContinue: false, warned: false } },
    });
  });
  await page.getByTestId("elsewhere-row").nth(1).click({ button: "right" });
  await page.getByTestId("session-menu-move-here").click();
  await expect(page.getByTestId("move-text")).toContainText("cannot bring its conversation along.");
  await page.getByTestId("move-go").click();
  await expect(page.getByTestId("away-view")).toHaveCount(0);
  await expect(page.getByTestId("session-row").filter({ hasText: "Tidy the docs" })).toHaveCount(1);
  const calls = await page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
  expect(calls).toContainEqual(["elsewhereBriefing", "away-2"]);
});

test("a row of a project not in front brings it forward and keeps the session", async ({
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
  await expect(page.getByTestId("away-view")).toBeVisible();
  await page.waitForTimeout(300);
  await expect(page.getByTestId("away-view")).toBeVisible();
});

