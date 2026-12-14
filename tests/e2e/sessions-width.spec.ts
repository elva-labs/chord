import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

/**
 * The sessions pane keeps its width while the other panes give way: at a
 * window 800 wide it is drawn at 240 pixels or more, its projects and the
 * menu on a project's header in reach, and the changes pane is what goes.
 */

const SESSIONS = "section[data-pane='sessions']";
const AGENT = "section[data-pane='agent']";
const CHANGES = "section[data-pane='changes']";
const REMOTE = "chord://lab/srv/remote";

async function open(page: Page, look: string, appearance: string, width: number) {
  await page.setViewportSize({ width, height: 800 });
  await installFakeCore(page, { open: [PROJECT, REMOTE], settings: { look, appearance } });
  await page.goto("/");
  await expect(page.locator(AGENT)).toBeVisible();
  await expect(page.locator("[data-moving]")).toHaveCount(0);
}

for (const look of ["modern", "terminal"]) {
  for (const appearance of ["light", "dark"]) {
    test(`keeps the sessions pane at 240 or more at 800 wide, ${look} ${appearance}`, async ({ page }) => {
      await open(page, look, appearance, 800);
      const sessions = (await page.locator(SESSIONS).boundingBox())!;
      expect(sessions.width).toBeGreaterThanOrEqual(240);
      await expect(page.locator(CHANGES)).toHaveCount(0);

      const agent = (await page.locator(AGENT).boundingBox())!;
      expect(agent.width).toBeGreaterThanOrEqual(360);

      // The project on the remote machine has a header whose menu opens.
      const more = page.getByTestId("project-more").last();
      await expect(more).toBeVisible();
      const at = (await more.boundingBox())!;
      expect(at.x + at.width).toBeLessThanOrEqual(sessions.x + sessions.width);
      await more.click();
      await expect(page.getByTestId("project-menu")).toBeVisible();
    });
  }
}

test("brings the changes pane back from 876 wide, the sessions pane at its width", async ({ page }) => {
  await open(page, "modern", "light", 1024);
  await expect(page.locator(CHANGES)).toBeVisible();
  expect((await page.locator(SESSIONS).boundingBox())!.width).toBeGreaterThanOrEqual(240);
});
