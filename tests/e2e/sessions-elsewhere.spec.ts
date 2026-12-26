import { listMachines } from "./machineFixtures";
import { expect, test, type Page } from "@playwright/test";
import { installFakeCore } from "./fake";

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
  title: "Sync the session list",
  harness: "claude",
  harnessAccount: "maja@work",
  started: now - 3 * 3_600_000,
  lastTurn: now - 60_000,
  machineId: "d2",
  machine: "Mac mini",
  turn: "running",
};

const idle = {
  ...running,
  token: "away-2",
  title: "Tidy the docs",
  turn: "idle",
  lastTurn: now - 2 * 3_600_000,
};

async function setup(
  page: Page,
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
  });
  await listMachines(page, [running, idle], IDENTITY);
}

test("a project lists other machines' sessions, and one that cannot be reached shows its line", async ({
  page,
}) => {
  await setup(page);

  const fold = page.getByTestId("project-fold");
  const rows = page.getByTestId("elsewhere-row");
  await expect(rows).toHaveCount(2);
  await expect(rows.first().getByTestId("elsewhere-row-machine")).toHaveText("Mac mini");

  await rows.nth(1).click();
  await expect(page.getByText("Mac mini is offline.", {exact:true})).toBeVisible();
  await expect(page.getByTestId("away-view")).toHaveCount(0);

  await fold.click();
  await expect(rows).toHaveCount(0);
  await fold.click();
  await expect(rows).toHaveCount(2);
});

test("a session on a machine named the same as this one reads as the other one on its row", async ({ page }) => {
  await setup(page);
  await setOverview(page, {
    signedIn: true,
    login: "maja-lind",
    keys: "held",
    sync: { state: "running" },
    lastSynced: Date.now(),
    machineName: "Mac mini",
  });

  const rows = page.getByTestId("elsewhere-row");
  await expect(rows.first().getByTestId("elsewhere-row-machine")).toHaveText("the other Mac mini");
});

test("an offline row leaves the current project in front", async ({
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
  });
  await listMachines(page, [running], IDENTITY);
  await page.locator(`[data-row='project:${OTHER}']`).click();
  await page.getByTestId("elsewhere-row").click();
  await expect(page.getByText("Mac mini is offline.", {exact:true})).toBeVisible();
  await expect(page.getByTestId("away-view")).toHaveCount(0);
});
