import { expect, test, type Locator } from "@playwright/test";
import { heard, installFakePhone, onIphone, tellGate } from "./fake";

const box = async (locator: Locator) => (await locator.boundingBox())!;

for (const scheme of ["light", "dark"] as const) {
  test(`the lock screen holds its button at the foot, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await installFakePhone(page, { gate: "locked", unlocks: ["cancelled"], insets: { top: 40, right: 0, bottom: 30, left: 0 } });
    await page.goto("/");

    const locked = page.getByTestId("locked");
    const title = page.getByRole("heading", { name: "Chord is locked" });
    const button = page.getByTestId("unlock");
    await expect(title).toBeVisible();
    await expect(button).toBeEnabled();

    const viewport = page.viewportSize()!;
    const titleBox = await box(title);
    expect(Math.abs(titleBox.x + titleBox.width / 2 - viewport.width / 2)).toBeLessThan(1);
    const buttonBox = await box(button);
    expect(buttonBox.height).toBeGreaterThanOrEqual(48);
    expect(buttonBox.width).toBeGreaterThan(viewport.width - 2 * 24 - 1);
    expect(buttonBox.y + buttonBox.height).toBeLessThanOrEqual(viewport.height - 30 - 24 + 0.5);
    expect(buttonBox.y).toBeGreaterThan(titleBox.y + titleBox.height);
    const ground = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
    expect(ground).toBe(scheme === "dark" ? "rgb(14, 17, 18)" : "rgb(244, 246, 245)");
    await expect(locked).toBeVisible();
  });
}

test("a fresh start asks once by itself, and the app opens when the prompt is passed", async ({ page }) => {
  await installFakePhone(page, { gate: "locked", unlocks: ["cancelled"] });
  await page.goto("/");
  await expect(page.getByTestId("locked")).toBeVisible();
  await expect.poll(async () => (await heard(page)).unlocks).toBe(1);
  await expect(page.getByTestId("locked-said")).toHaveCount(0);
  expect((await heard(page)).refused).toBe(0);

  await page.getByTestId("unlock").click();
  await expect(page.getByTestId("welcome")).toBeVisible();
  await expect(page.getByTestId("locked")).toHaveCount(0);
  expect((await heard(page)).unlocks).toBe(2);
});

test("a prompt that does not take it says so and stays locked", async ({ page }) => {
  await installFakePhone(page, { gate: "locked", unlocks: ["failed"] });
  await page.goto("/");
  await expect(page.getByTestId("locked-said")).toHaveText("That was not recognised. Try again.");
  await expect(page.getByTestId("welcome")).toHaveCount(0);
});

test("the phone locking locks the app, and unlocking it asks again", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await expect(page.getByTestId("welcome")).toBeVisible();

  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("locked")).toBeVisible();
  await expect(page.getByTestId("welcome")).toHaveCount(0);
  expect((await heard(page)).unlocks).toBe(0);

  await tellGate(page, { state: "locked", ask: true });
  await expect(page.getByTestId("welcome")).toBeVisible();
  expect((await heard(page)).unlocks).toBe(1);
});

test("a phone with no screen lock is sent to set one", async ({ page }) => {
  await installFakePhone(page, { gate: "no-screen-lock" });
  await page.goto("/");
  await expect(page.getByRole("heading", { name: onIphone(page) ? "Set a passcode first" : "Set a screen lock first" })).toBeVisible();
  await page.getByTestId("open-lock-settings").click();
  await expect.poll(async () => (await heard(page)).settings).toBe(1);
  expect((await heard(page)).unlocks).toBe(0);

  // A screen lock set in the settings brings the lock, which asks.
  await tellGate(page, { state: "locked", ask: true });
  await expect(page.getByTestId("welcome")).toBeVisible();
});

test("settings that do not open are said", async ({ page }) => {
  await installFakePhone(page, { gate: "no-screen-lock", settingsFail: true });
  await page.goto("/");
  await page.getByTestId("open-lock-settings").click();
  await expect(page.getByTestId("no-screen-lock-said")).toBeVisible();
});

test("storage that does not open is said, with nothing to tap and nothing asked of the app", async ({ page }) => {
  await installFakePhone(page, { gate: "unavailable" });
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Chord cannot open secure storage" })).toBeVisible();
  await expect(page.getByRole("button")).toHaveCount(0);
  expect((await heard(page)).unlocks).toBe(0);
  expect((await heard(page)).refused).toBe(0);
});
