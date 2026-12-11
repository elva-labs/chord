import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

/**
 * What the agent's diff tool opens in the viewer. Whatever the file, the
 * viewer shows it or says why it cannot: it never opens on an empty pane.
 */

const OTHER = "/home/ada/dev/other";
const VIEWER = "[data-testid='viewer']";
const CHANGES = "section[data-pane='changes']";

async function diffRequest(page: Page, request: Record<string, unknown>) {
  await page.evaluate(
    (request) =>
      (
        window as unknown as { __diffRequest: (request: unknown) => void }
      ).__diffRequest(request),
    request,
  );
}

test.describe("on one project", () => {
  test.beforeEach(async ({ page }) => {
    await installFakeCore(page);
    await page.goto("/");
    await expect(page.locator(CHANGES)).toBeVisible();
  });

  // A lead's diff of a file a sub-session committed in its own worktree,
  // under the project: the pane follows that worktree and shows the
  // commit's change to the file.
  test("opens a file in another session's worktree from there", async ({ page }) => {
    const tree = `${PROJECT}/.claude/worktrees/fix`;
    await diffRequest(page, {
      path: `${tree}/src/main.rs`,
      note: "Pages are followed now.",
      cwd: PROJECT,
      root: tree,
      commit: "dac43e15",
    });
    await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "reviewing");
    await expect(page.locator(`${VIEWER} .bar .path`)).toHaveText("src/main.rs");
    await expect(page.locator(VIEWER)).toHaveAttribute("data-view", "diff");
    await expect(page.locator(`${VIEWER} table.diff tr.add`).first()).toBeVisible();
    await expect(page.getByTestId("viewer-diff-of")).toHaveText(
      "The change to this file in dac43e15.",
    );
    await expect(page.locator(CHANGES)).toContainText("worktree fix");

    // Closing the viewer gives the pane its own checkout back.
    await page.locator(`${VIEWER} .close`).click();
    await expect(page.locator(CHANGES)).not.toContainText("worktree fix");
  });

  // A file with no uncommitted changes opens as it is, and says so.
  test("opens a committed file as it is, saying it has no changes", async ({ page }) => {
    await diffRequest(page, {
      path: `${PROJECT}/src/main.rs`,
      note: "The entry point.",
      cwd: PROJECT,
      root: PROJECT,
    });
    await expect(page.locator(`${VIEWER} .bar .path`)).toHaveText("src/main.rs");
    await expect(page.locator(VIEWER)).toHaveAttribute("data-view", "content");
    await expect(page.locator(`${VIEWER} table.lines tr`).first()).toBeVisible();
    await expect(page.getByTestId("viewer-unchanged")).toHaveText(
      "This file has no uncommitted changes, so it shows as it is.",
    );
  });

  // A file the tree does not list, as an older core sends one from another
  // worktree with no root: the viewer says why rather than standing empty.
  test("says why when the file is not among the files listed", async ({ page }) => {
    await diffRequest(page, {
      path: `${PROJECT}/.claude/worktrees/fix/src/main.rs`,
      note: null,
      cwd: PROJECT,
    });
    await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "reviewing");
    await expect(page.getByTestId("viewer-unshown")).toHaveText(
      ".claude/worktrees/fix/src/main.rs is not among the files git lists in demo, so the viewer cannot show it. Git may ignore it.",
    );
    await expect(page.locator(VIEWER)).not.toContainText("Pick a file to read it.");
  });
});

// A request for another project brings it forward, which clears and reads
// the tree again: the file opens once that is done, not into the tree being
// cleared.
test("opens a file in the project the request brings forward", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT, OTHER], active: PROJECT });
  await page.goto("/");
  await expect(page.locator(CHANGES)).toBeVisible();
  await diffRequest(page, {
    path: `${OTHER}/src/main.rs`,
    note: "Here.",
    cwd: OTHER,
    root: OTHER,
  });
  await expect(page.locator(`${VIEWER} .bar .path`)).toHaveText("src/main.rs");
  await expect(page.getByTestId("viewer-note")).toHaveText("Here.");
  await expect(page.getByTestId("viewer-unchanged")).toBeVisible();
});
