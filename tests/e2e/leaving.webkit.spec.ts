import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, installFakeCore } from "./fake";

/**
 * A row put away or stopped leaves a line in its place while the pointer or
 * the keyboard is in the list, with the way back on it.
 */

const killed = (page: Page) =>
  page.evaluate(() => (window as unknown as { __killed?: string[] }).__killed ?? []);

async function open(page: Page) {
  await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
  await page.addInitScript(
    ({ project }) =>
      localStorage.setItem(
        "chord.open",
        JSON.stringify({
          open: ["on-screen", "second", "third"].map((id) => ({ project, id, agent: "claude-code", startIn: null, model: null })),
          active: "on-screen",
        }),
      ),
    { project: PROJECT },
  );
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  await expect(page.getByTestId("session-row")).toHaveCount(3);
}

const running = (page: Page) => page.locator("[data-row^='session:']").filter({ has: page.locator(".dot:not(.dormant)") });
const line = (page: Page) => page.getByTestId("left-line");
const tops = (page: Page) =>
  page.locator("[data-row^='session:']").evaluateAll((rows) => rows.map((row) => Math.round(row.getBoundingClientRect().top)));

test("× leaves a line where the row stood, clear of the pointer, and Undo brings the row back", async ({ page }) => {
  await open(page);
  const before = await tops(page);
  const row = running(page);
  const id = await row.getAttribute("data-row");
  await row.hover();
  const x = (await row.getByTestId("close-session").boundingBox())!;
  // A double click on × puts one session away and nothing more.
  await page.mouse.dblclick(x.x + x.width / 2, x.y + x.height / 2);
  await expect(line(page)).toHaveCount(1);
  await expect(line(page)).toHaveText(/Moved to Earlier\s*Undo/);
  await expect.poll(() => tops(page)).toEqual(before);
  const undo = (await page.getByTestId("left-line-back").boundingBox())!;
  expect(undo.x + undo.width).toBeLessThan(x.x);
  await expect(page.getByTestId("earlier-fold")).toHaveCount(0);

  await page.getByTestId("left-line-back").dblclick();
  await expect(line(page)).toHaveCount(0);
  await expect(page.locator(`[data-row="${id}"]`).getByTestId("session-row")).toBeVisible();
  await expect.poll(() => tops(page)).toEqual(before);
  expect(await killed(page)).toEqual([]);
});

test("the line stays through a click on another row and goes when the pointer leaves", async ({ page }) => {
  await open(page);
  const row = running(page);
  const id = (await row.getAttribute("data-row"))!;
  await row.hover();
  await row.getByTestId("close-session").click();
  await expect(line(page)).toBeVisible();
  await page.locator(`[data-row^='session:']:not([data-row="${id}"])`).first().getByTestId("session-row").click();
  await expect(line(page)).toBeVisible();
  const pane = (await page.locator("[data-pane='sessions']").boundingBox())!;
  await page.mouse.move(pane.x + pane.width + 200, 400);
  await expect(line(page)).toHaveCount(0);
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
});

test("Stop session leaves a line whose Resume goes on with the same conversation", async ({ page }) => {
  await open(page);
  const spawned = () =>
    page.evaluate(() => (window as unknown as { __spawns: { session: string }[] }).__spawns.map((one) => one.session));
  await running(page).getByTestId("session-row").click({ button: "right" });
  const stop = page.getByTestId("session-menu-stop");
  await expect(stop).toHaveText("Stop session");
  await stop.click();
  await expect(line(page)).toHaveText(/Stopped\s*Resume/);
  await expect.poll(async () => (await killed(page)).length).toBe(1);
  await page.getByTestId("left-line-back").click();
  await expect(line(page)).toHaveCount(0);
  await expect.poll(spawned).toEqual(["on-screen", "on-screen"]);
  await expect(page.getByTestId("session-row")).toHaveCount(3);
});
