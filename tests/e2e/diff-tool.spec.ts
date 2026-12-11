import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

/**
 * What the agent's diff tool opens in the viewer. Whatever the file, the
 * viewer shows it or says why it cannot: it never opens on an empty pane.
 */

const OTHER = "/home/ada/dev/other";
const VIEWER = "[data-testid='viewer']";
const CHANGES = "section[data-pane='changes']";

/** Has the fake core list a worktree of the project, as git would. */
async function listWorktree(page: Page, project: string, name: string) {
  await page.evaluate(
    ({ project, name }) => {
      const w = window as unknown as { __worktrees?: Record<string, unknown[]> };
      (w.__worktrees ??= {})[project] = [
        { name, path: `${project}/.claude/worktrees/${name}`, branch: name, merged: false, dirty: false },
      ];
    },
    { project, name },
  );
}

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
    await listWorktree(page, PROJECT, "fix");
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
    await expect(page.getByTestId("viewer-diff-of")).toHaveText("Changes in dac43e15");
    await expect(page.getByTestId("viewing-worktree")).toContainText("Showing worktree fix");

    // The whole file has no commit's change above it.
    await page.getByTestId("changes-menu").click();
    await page.getByTestId("menu-view-content").click();
    await expect(page.locator(VIEWER)).toHaveAttribute("data-view", "content");
    await expect(page.getByTestId("viewer-diff-of")).toHaveCount(0);

    // Closing the viewer gives the pane its own checkout back.
    await page.locator(`${VIEWER} .close`).click();
    await expect(page.getByTestId("viewing-worktree")).toHaveCount(0);
  });

  // The way back from another session's worktree is on screen.
  test("goes back to its own checkout from the worktree it shows", async ({ page }) => {
    const tree = `${PROJECT}/.claude/worktrees/fix`;
    await listWorktree(page, PROJECT, "fix");
    await diffRequest(page, { path: `${tree}/src/main.rs`, note: null, cwd: PROJECT, root: tree });
    await expect(page.locator(`${VIEWER} .bar .path`)).toHaveText("src/main.rs");
    await page.getByTestId("viewing-back").click();
    await expect(page.getByTestId("viewing-worktree")).toHaveCount(0);
    await expect(page.locator(VIEWER)).toContainText("Pick a file to read it.");
  });

  // A folder that is not a worktree git lists for the project is not
  // followed: the viewer says so.
  test("does not follow a folder that is not one of the project's worktrees", async ({ page }) => {
    const tree = `${PROJECT}/.claude/worktrees/stray`;
    await diffRequest(page, { path: `${tree}/src/main.rs`, note: null, cwd: PROJECT, root: tree });
    await expect(page.getByTestId("viewer-unshown")).toHaveText(
      "stray is not a worktree of demo, so this file can't be shown here.",
    );
    await expect(page.getByTestId("viewing-worktree")).toHaveCount(0);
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
    await expect(page.getByTestId("viewer-unchanged")).toHaveText("No uncommitted changes.");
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
      "Git doesn't list this file in demo, so it can't be shown here.",
    );
    await expect(page.locator(VIEWER)).not.toContainText("Pick a file to read it.");
    // Nothing is chosen, so the keyboard is not put on a row of the tree.
    await expect(page.locator(`${CHANGES} [data-testid='file-tree']`)).not.toBeFocused();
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
