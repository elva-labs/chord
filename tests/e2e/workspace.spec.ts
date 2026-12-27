import { expect, test } from "@playwright/test";
import { PROJECT, installFakeCore, startIntegrated } from "./fake";

test("an effect error leaves the window and its draft usable", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await startIntegrated(page);
  const draft = page.getByTestId("composer-input");
  await draft.fill("unfinished");

  // Fail the Settings effect that watches the height of the tab list.
  await page.evaluate(() => {
    const observe = ResizeObserver.prototype.observe;
    ResizeObserver.prototype.observe = function (element, options) {
      if (element.matches('[data-testid="settings-tab-list"]')) {
        ResizeObserver.prototype.observe = observe;
        throw new Error("tab measurement failed");
      }
      observe.call(this, element, options);
    };
  });
  const failure = page.waitForEvent("pageerror", (error) => error.message.includes("tab measurement failed"));
  await page.keyboard.press("ControlOrMeta+,");
  await failure;
  await page.getByTestId("settings-close").click();
  await expect(draft).toHaveValue("unfinished");
  await draft.press("End");
  await draft.press("!");
  await expect(draft).toHaveValue("unfinished!");
});
