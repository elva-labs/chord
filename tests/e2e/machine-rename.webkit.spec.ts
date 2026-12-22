import { expect, test } from "@playwright/test";
import { installFakeCore, PROJECT } from "./fake";

/**
 * The keyboard through a rename of this machine, in WebKit, the app's
 * webview on macOS, as well as in Chromium. While a rename is on its way
 * the field keeps the focus, so once the account refuses it Return and
 * Escape still reach the field, and Escape closes the field, not Settings.
 * Each key goes to whatever holds the focus, never to the field itself.
 */

test("the field keeps the keyboard through a rename the account refuses", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await page.waitForFunction(() => "__openSettings" in window);
  await page.evaluate(() => {
    const w = window as unknown as Record<string, (value?: unknown) => void>;
    w.__setAccountOverview({ signedIn: true, login: "ada", keys: "held", sync: { state: "running" } });
    w.__setAccountMachines([
      { id: "d-here", label: "MacBook Air", platform: "macos", version: "1.0.0", registered: 0, lastSeen: 0, current: true },
    ]);
    w.__setRenameFails("the account service did not answer");
    w.__holdRename();
    w.__openSettings();
  });
  await page.getByTestId("settings-tab-machines").click();
  const field = page.getByTestId("machine-name-field");

  await page.getByTestId("machine-rename").click();
  await expect(field).toBeFocused();
  await page.keyboard.type("Home MacBook");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("machine-name-line")).toHaveText("Renaming…");
  await page.evaluate(() => (window as unknown as { __releaseRename: () => void }).__releaseRename());
  await expect(page.getByTestId("machine-name-error")).toHaveText(
    "The name didn't change: the account service did not answer.",
  );

  // Typing still reaches the field.
  await page.keyboard.type("!");
  await expect(field).toHaveValue("Home MacBook!");
  await page.keyboard.press("Escape");
  await expect(field).toHaveCount(0);
  await expect(page.getByTestId("settings-machines")).toBeVisible();
  await expect(page.getByTestId("machine-rename")).toBeFocused();
  await expect(page.getByTestId("this-machine-name")).toHaveText("MacBook Air");
});
