import { expect, test, type Page } from "@playwright/test";
import { OPEN, quitWithMany } from "./manySessions";

// A window that comes back with many sessions at work takes typing while
// they start. What the start does is counted, not timed, so the bounds hold
// on a busy machine.

const front = (page: Page) => page.locator("[data-testid='conversation'].active");
const field = (page: Page) => front(page).getByTestId("composer-input");

const started = (page: Page) =>
  page.evaluate(
    () =>
      (window as unknown as { __integrated: { calls: { method: string }[] } }).__integrated.calls.filter(
        (call) => call.method === "start",
      ).length,
  );

const desktopWrites = (page: Page) =>
  page.evaluate(() => (window as unknown as { __desktopWrites: { writes: number; told: number } }).__desktopWrites);

test("many sessions come up behind the one in front, which takes typing meanwhile", async ({ page }) => {
  await quitWithMany(page, { scale: 0.2 });
  await page.goto("/");

  // Typed as the others start, into the conversation on screen.
  await expect(field(page)).toBeVisible();
  await field(page).focus();
  const words = "typed while they start";
  await page.keyboard.type(words);
  await expect(field(page)).toHaveValue(words);
  await expect.poll(() => started(page), { timeout: 30_000 }).toBe(OPEN);
  await expect(page.getByTestId("conversation")).toHaveCount(OPEN);
  await expect(field(page)).toHaveValue(words);
  await expect(field(page)).toBeFocused();

  // The record is written as rows change, and says nothing new of who
  // started whom, so the window is not sent the whole store each time.
  await expect.poll(async () => (await desktopWrites(page)).writes).toBeGreaterThan(0);
  expect((await desktopWrites(page)).told).toBeLessThanOrEqual(2);

  // Only the conversation on screen has drawn its thread.
  await expect(page.getByTestId("thread")).toHaveCount(1);
  await expect(front(page).getByTestId("thread")).toBeVisible();
});

test("a session that came up behind shows its thread at its foot when it is opened, and keeps it", async ({ page }) => {
  await quitWithMany(page, { scale: 0.2 });
  await page.goto("/");
  await expect.poll(() => started(page), { timeout: 30_000 }).toBe(OPEN);
  const first = await front(page).getAttribute("data-session");

  await page.locator(`[data-testid='session-row']`).filter({ hasText: "Work item 7 " }).first().click();
  await expect(front(page)).not.toHaveAttribute("data-session", first!);
  const thread = front(page).getByTestId("thread");
  await expect(thread).toBeVisible();
  await expect
    .poll(() => thread.evaluate((node) => node.scrollHeight > node.clientHeight && node.scrollHeight - node.scrollTop - node.clientHeight < 2))
    .toBe(true);
  await expect(page.getByTestId("thread")).toHaveCount(2);
});
