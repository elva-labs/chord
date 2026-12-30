import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, SESSION_STORE_FILE, installFakeCore } from "./fake";

/**
 * A session row's × moves the session into Earlier under its project. It
 * stays there across a reload, nothing is deleted, and a running session
 * goes on running. Opened from Earlier, it stays there.
 */

const killed = (page: Page) =>
  page.evaluate(() => (window as unknown as { __killed?: string[] }).__killed ?? []);

/** Two rows in the project: one left open at the last quit, and the one on
    screen, started as the window opens. */
async function open(page: Page) {
  await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
  await page.addInitScript(
    ({ project }) => {
      if (localStorage.getItem("chord.open") !== null) return;
      localStorage.setItem(
        "chord.open",
        JSON.stringify({
          open: [
            { project, id: "left-open", agent: "claude-code", startIn: null, model: null },
            { project, id: "on-screen", agent: "claude-code", startIn: null, model: null },
          ],
          active: "on-screen",
        }),
      );
    },
    { project: PROJECT },
  );
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
}

const row = (page: Page, dormant: boolean) =>
  page
    .locator("[data-row^='session:']")
    .filter({ has: page.locator(dormant ? ".dot.dormant" : ".dot:not(.dormant)") });

/** Takes the pointer off the list, where the line a moved row leaves goes. */
const leaveList = (page: Page) => page.mouse.move(1000, 400);

/** Whether the row stands under the Earlier fold, drawn below it. */
async function underEarlier(page: Page, target: ReturnType<typeof row>) {
  const fold = page.getByTestId("earlier-fold");
  if ((await fold.getAttribute("aria-expanded")) !== "true") await fold.click();
  // The row fades out of its old place as it fades in under the fold.
  await expect(target).toHaveCount(1);
  await expect(target).toBeVisible();
  const at = (await target.boundingBox())!;
  const below = (await fold.boundingBox())!;
  return at.y >= below.y + below.height - 1;
}

test("the × moves a row into Earlier, and a reload keeps it there", async ({ page }) => {
  await open(page);
  const left = row(page, true);
  await left.hover();
  const x = left.getByTestId("close-session");
  await expect(x).toBeVisible();
  await expect(x).toHaveAttribute("title", "Move to Earlier");
  await expect(x).toHaveAttribute("aria-label", /^Move .* to Earlier$/);
  await x.click();
  await leaveList(page);

  const fold = page.getByTestId("earlier-fold");
  await expect(fold).toHaveText("Earlier · 1");
  await expect(left).toHaveCount(0);
  expect(await underEarlier(page, left)).toBe(true);
  // Behind the fold, the row has no ×.
  await left.hover();
  await expect(left.getByTestId("close-session")).toHaveCount(0);

  await page.reload();
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
  expect(await underEarlier(page, row(page, true))).toBe(true);

  // Opened from Earlier, it stays there.
  const id = await row(page, true).getAttribute("data-row");
  const opened = page.locator(`[data-row="${id}"]`);
  await opened.getByTestId("session-row").click();
  await expect(opened).toHaveClass(/\bon\b/);
  await leaveList(page);
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
  expect(await underEarlier(page, opened)).toBe(true);
});

test("a folded project's dot is grey once all its sessions are in Earlier", async ({ page }) => {
  await open(page);
  const project = page.locator(`[data-row="project:${PROJECT}"]`);
  const dot = project.getByTestId("project-summary").locator(".dot");
  for (const [left, colour] of [[1, /\b(recent|stale)\b/], [0, /^(?!.*\b(recent|stale|live|unread|permission)\b)/]] as const) {
    const first = page.locator("[data-row^='session:']").first();
    await first.hover();
    await first.getByTestId("close-session").click();
    await leaveList(page);
    await expect(page.locator("[data-row^='session:']")).toHaveCount(left);
    await project.getByTestId("project-fold").click();
    await expect(dot).toHaveClass(colour);
    await project.getByTestId("project-fold").click();
  }
});

test("the × moves a running session into Earlier without stopping it", async ({ page }) => {
  await open(page);
  const live = row(page, false);
  await live.hover();
  await live.getByTestId("close-session").click();
  await leaveList(page);
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
  expect(await underEarlier(page, live)).toBe(true);
  await expect(live.locator(".dot.live")).toHaveCount(1);
  expect(await killed(page)).toEqual([]);
});

test("the × moves a running session whose starter is gone into Earlier", async ({ page }) => {
  await page.addInitScript(({ file }) => {
    if (localStorage.getItem(file) !== null) return;
    localStorage.setItem(file, JSON.stringify({ desktop: { waiting: {}, starters: { "on-screen": "gone" } } }));
  }, { file: SESSION_STORE_FILE });
  await open(page);
  const live = row(page, false);
  await live.hover();
  await live.getByTestId("close-session").click();
  await leaveList(page);
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
  expect(await underEarlier(page, live)).toBe(true);
  expect(await killed(page)).toEqual([]);
});
