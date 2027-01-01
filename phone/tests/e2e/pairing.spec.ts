import { expect, test, type Locator } from "@playwright/test";
import { GOOD_CODE, heard, installFakePhone, onIphone, setPairing, setSessions, tellGate } from "./fake";

const box = async (locator: Locator) => (await locator.boundingBox())!;

const inAccount = { inAccount: true, relay: { state: "signed_out" as const }, machines: [], sessions: [] };

test("a typed code is read as the account reads it, joined, and the digits shown", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await page.getByTestId("type-code").click();

  const field = page.getByTestId("code-field");
  await expect(page.getByTestId("typed-code")).toBeVisible();
  await expect(field).toBeFocused();
  const go = page.getByTestId("continue");
  await expect(go).toBeDisabled();

  await page.keyboard.type("hx4f-9kq");
  const cells = page.getByTestId("pcode").locator(".cell");
  await expect(cells).toHaveText(["H", "X", "4", "F", "9", "K", "Q", ""]);
  await expect(go).toBeDisabled();
  await page.keyboard.type("2");
  await expect(go).toBeEnabled();

  // The eight boxes sit in a row across the page, four and four.
  const first = await box(cells.first());
  const last = await box(cells.last());
  expect(Math.abs(first.y - last.y)).toBeLessThan(1);
  expect(first.x).toBeCloseTo(24, 0);
  expect(last.x + last.width).toBeCloseTo(page.viewportSize()!.width - 24, 0);

  await page.keyboard.press("Enter");
  await expect(go).toHaveText("Looking up the code");
  await expect(page.getByTestId("check-digits")).toBeVisible();
  expect((await heard(page)).codes).toEqual([GOOD_CODE]);
  await expect(page.getByRole("heading")).toHaveText("Sent to your desktop");

  await setPairing(page, { state: "joined", digits: "482 117", desktop: "studio", phone: "Pixel 9", trouble: false });
  await expect(page.getByRole("heading")).toHaveText("Type these digits on studio");
  const digits = page.getByTestId("digits");
  await expect(digits).toHaveText("482 117");
  const digitsBox = await box(digits);
  expect(digitsBox.x).toBeCloseTo(24, 0);
  await expect(page.getByTestId("phone-name")).toContainText("Pixel 9");
  const cancel = await box(page.getByTestId("cancel"));
  expect(cancel.y + cancel.height).toBeCloseTo(page.viewportSize()!.height - 24, 0);

  // Nothing stays pushed under Check the digits, so the system's back
  // leaves the app from here, as from any root.
  await expect.poll(() => page.evaluate(() => history.state?.depth ?? 0)).toBe(0);
});

for (const added of [true, false]) {
  test(`computer confirmation before opening sessions, answer ${added}`, async ({ page }) => {
    await installFakePhone(page);
    await page.goto("/");
    await page.getByTestId("type-code").click();
    await page.getByTestId("code-field").fill(GOOD_CODE);
    await page.getByTestId("continue").click();
    await expect(page.getByTestId("check-digits")).toBeVisible();
    await setPairing(page, { state: "confirm", number: 7 });
    await setSessions(page, inAccount);
    await expect(page.getByRole("heading")).toHaveText("Does your computer say it was added?");
    await expect(page.getByTestId("confirm")).toContainText("Wait while your computer says “Adding”. Choose Yes when it says this phone is in your account.");
    await expect(page.getByTestId("sessions")).toHaveCount(0);
    await expect(page.getByTestId("confirm-no")).toBeInViewport();
    await page.getByTestId(added ? "confirm-yes" : "confirm-no").click();
    await expect(page.getByTestId(added ? "sessions" : "welcome")).toBeVisible();
  });
}

test("a code that does not go through says why and stays to be typed again", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await page.getByTestId("type-code").click();
  await page.keyboard.type("ABCD EFGH");
  await page.getByTestId("continue").click();
  const said = page.getByTestId("typed-said");
  await expect(said).toHaveText(/not known or has run out/);
  const saidBox = await box(said);
  expect(saidBox.y).toBeGreaterThan((await box(page.getByTestId("pcode"))).y);
  await expect(page.getByTestId("typed-code")).toBeVisible();

  const field = page.getByTestId("code-field");
  await field.press("Backspace");
  await expect(field).toHaveValue("ABCDEFG");
  await expect(said).toHaveCount(0);
});

test("cancelling on the phone goes back to Welcome with nothing said", async ({ page }) => {
  await installFakePhone(page, {
    pairing: { state: "joined", digits: "482 117", desktop: "studio", phone: "Pixel 9", trouble: false },
  });
  await page.goto("/");
  await page.getByTestId("cancel").click();
  await expect(page.getByTestId("welcome")).toBeVisible();
  await expect(page.getByTestId("welcome-said")).toHaveCount(0);
  expect((await heard(page)).pairCancels).toBe(1);
});

for (const scheme of ["light", "dark"] as const) {
  test(`Scan shows the camera through the page, its frame and the way out, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await installFakePhone(page);
    await page.goto("/");
    await page.getByTestId("scan").click();

    await expect(page.getByTestId("scan")).toBeVisible();
    await expect.poll(async () => (await heard(page)).scans).toBe(1);
    const clear = await page.evaluate(() => [
      getComputedStyle(document.documentElement).backgroundColor,
      getComputedStyle(document.body).backgroundColor,
    ]);
    expect(clear).toEqual(["rgba(0, 0, 0, 0)", "rgba(0, 0, 0, 0)"]);

    const viewport = page.viewportSize()!;
    const finder = await box(page.getByTestId("viewfinder"));
    const frame = await box(page.getByTestId("viewfinder").locator(".frame"));
    expect(Math.abs(frame.x + frame.width / 2 - viewport.width / 2)).toBeLessThan(1);
    expect(frame.y).toBeGreaterThan(finder.y);
    const way = await box(page.getByTestId("type-instead"));
    expect(way.y + way.height).toBeCloseTo(viewport.height - 16, 0);
    expect(way.y).toBeGreaterThan(finder.y + finder.height);
  });
}

test("leaving Scan by its arrow or the system's back puts the camera away", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await page.getByTestId("scan").click();
  await page.getByTestId("back").click();
  await expect(page.getByTestId("welcome")).toBeVisible();
  await expect.poll(async () => (await heard(page)).scanCancels).toBe(1);
  const ground = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  expect(ground).not.toBe("rgba(0, 0, 0, 0)");

  await page.getByTestId("scan").click();
  await expect(page.getByTestId("viewfinder")).toBeVisible();
  await page.goBack();
  await expect(page.getByTestId("welcome")).toBeVisible();
  await expect.poll(async () => (await heard(page)).scanCancels).toBe(2);
  await expect(page.getByTestId("welcome-said")).toHaveCount(0);
});

test("the typed code takes the camera's place", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await page.getByTestId("scan").click();
  await page.getByTestId("type-instead").click();
  await expect(page.getByTestId("typed-code")).toBeVisible();
  // The button and Scan's teardown can both put the camera away before
  // the scanner answers. Repeated cancellation is safe.
  await expect.poll(async () => (await heard(page)).scanCancels).toBeGreaterThanOrEqual(1);
  await expect(page.getByTestId("typed-why")).toHaveCount(0);

  // Back goes to Welcome, not to the camera.
  await page.getByTestId("back").click();
  await expect(page.getByTestId("welcome")).toBeVisible();
});

const unusable = [
  ["refused", "not allowed to use the camera"],
  ["no-camera", "has no camera"],
  ["no-services", "needs Google's services"],
] as const;

for (const [scan, why] of unusable) {
  test(`a camera that cannot be used opens the typed code saying why: ${scan}`, async ({ page }) => {
    await installFakePhone(page, { scan });
    await page.goto("/");
    await page.getByTestId("scan").click();
    await expect(page.getByTestId("typed-code")).toBeVisible();
    await expect(page.getByTestId("typed-why")).toContainText(why);
    await page.getByTestId("back").click();
    await expect(page.getByTestId("welcome")).toBeVisible();
  });
}

test("a scanned code goes straight on to the digits", async ({ page }) => {
  await installFakePhone(page, { scan: "joined" });
  await page.goto("/");
  await page.getByTestId("scan").click();
  await expect(page.getByTestId("check-digits")).toBeVisible();
  const ground = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  expect(ground).not.toBe("rgba(0, 0, 0, 0)");
  await setSessions(page, inAccount);
  await setPairing(page, { state: "paired", login: "maja" });
  await expect(page.getByTestId("sessions")).toBeVisible();
  await expect(page.getByTestId("confirm")).toHaveCount(0);
});

test("the app locking while the camera is up puts it away", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await page.getByTestId("scan").click();
  await expect.poll(async () => (await heard(page)).scans).toBe(1);
  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("locked")).toBeVisible();
  await expect.poll(async () => (await heard(page)).scanCancels).toBe(1);
});

test("a pairing to finish shows Finishing, says when the account cannot be reached, and opens the sessions", async ({
  page,
}) => {
  await installFakePhone(page, { pairing: { state: "finishing", trouble: false } });
  await page.goto("/");
  await expect(page.getByTestId("finishing")).toBeVisible();
  await expect(page.getByTestId("finishing-fine")).toHaveText("Finishing");

  await setPairing(page, { state: "finishing", trouble: true });
  await expect(page.getByTestId("finishing-fine")).toContainText("cannot reach your account");

  await setSessions(page, inAccount);
  await setPairing(page, { state: "paired", login: "maja" });
  await expect(page.getByTestId("sessions")).toBeVisible();
});

test("a new key lets the phone start setup again", async ({ page }) => {
  await installFakePhone(page, { sessions: inAccount });
  await page.goto("/");
  await expect(page.getByTestId("sessions")).toBeVisible();
  await setPairing(page, { state: "unpaired", ended: "key-changed", paused: true });
  await expect(page.getByTestId("welcome-said")).toHaveText("Your account got a new key. Add this phone again.");
  await page.getByRole("button", { name: "Add this phone again" }).click();
  await expect(page.getByTestId("typed-code")).toBeVisible();
});

for (const ended of ["reset-required", "account-restarted"] as const) {
  test(`reset is the primary action after ${ended}`, async ({ page }) => {
    await installFakePhone(page, { pairing: { state: "unpaired", ended, paused: true } });
    await page.goto("/");
    await expect(page.getByTestId("welcome-said")).toHaveText(
      "This phone can't be added with what it still keeps. Reset it, then add it again.",
    );
    const reset = page.getByTestId("reset");
    await expect(reset).toBeVisible();
    expect((await box(reset)).y).toBeLessThan((await box(page.getByTestId("scan"))).y);
    await reset.click();
    const words = page.getByTestId("reset-words");
    await expect(words).toBeVisible();
    if (ended === "account-restarted") await expect(words).not.toContainText("old entry");
    else await expect(words).toContainText("Then remove the old entry for this phone on a computer.");
  });
}

test("resetting a paused phone explains the loss and waits for confirmation", async ({ page }) => {
  await installFakePhone(page, { pairing: { state: "unpaired", ended: "key-changed", paused: true } });
  await page.goto("/");
  await page.getByTestId("reset").click();
  await expect(page.getByTestId("reset-words")).toContainText("unsent messages");
  await page.getByTestId("reset-keep").click();
  await expect(page.getByTestId("welcome-said")).toContainText("new key");
  await page.getByTestId("reset").click();
  await page.getByTestId("reset-confirm").click();
  await expect(page.getByTestId("reset")).toHaveCount(0);
  await expect(page.getByTestId("type-code")).toHaveText("Type the pairing code");
});

test("a phone removed from its account says it can be added again", async ({ page }) => {
  await installFakePhone(page, { sessions: inAccount });
  await page.goto("/");
  await expect(page.getByTestId("sessions")).toBeVisible();

  await setPairing(page, { state: "unpaired", ended: "removed" });
  await expect(page.getByTestId("welcome")).toBeVisible();
  const said = page.getByTestId("welcome-said");
  await expect(said).toContainText("You can add it again from a desktop.");
  expect((await box(said)).y + (await box(said)).height).toBeLessThan((await box(page.getByTestId("type-code"))).y);
});

test("a build with no account service cannot pair", async ({ page }) => {
  await installFakePhone(page, { stage: { issuer: null, production: false }, pairing: { state: "no-service" } });
  await page.goto("/");
  if (!onIphone(page)) await expect(page.getByTestId("scan")).toBeDisabled();
  await expect(page.getByTestId("type-code")).toBeDisabled();
  await expect(page.getByTestId("welcome-stage")).toHaveText("Development build, no account service");
});

for (const scheme of ["light", "dark"] as const) {
  for (const screen of ["cancelling", "stuck"] as const) {
    test(`${screen} keeps the pairing layout and recovery actions, ${scheme}`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await installFakePhone(page, {
        pairing: screen === "cancelling" ? { state: "cancelling" } : { state: "stuck", trouble: "damaged" },
      });
      await page.goto("/");
      const main = page.getByTestId(screen);
      await expect(main).toBeVisible();
      await expect(page.getByRole("heading")).toHaveText(
        screen === "cancelling" ? "Cancelling the pairing" : "This phone's pairing is damaged",
      );
      const hero = await box(main.locator(".hero"));
      expect(hero.x).toBe(24);
      expect(hero.y).toBe(64);
      expect(hero.width).toBe(page.viewportSize()!.width - 48);
      if (screen === "stuck") {
        const retry = page.getByTestId("retry");
        const reset = page.getByTestId("reset");
        await expect(retry).toBeEnabled();
        await expect(reset).toBeEnabled();
        expect((await box(retry)).width).toBe(page.viewportSize()!.width - 48);
        const last = await box(reset);
        expect(last.y + last.height).toBe(page.viewportSize()!.height - 24);
      } else {
        await expect(main.getByRole("button")).toHaveCount(0);
      }
      await page.evaluate(() => document.fonts.ready);
      if (process.env.CHORD_PAIRING_SHOTS) {
        await page.screenshot({ path: `${process.env.CHORD_PAIRING_SHOTS}/${screen}-${scheme}.png`, scale: "css" });
      }
      if (screen === "stuck") {
        await page.getByTestId("reset").click();
        await expect(page.getByTestId("reset-words")).toBeVisible();
        await expect(page.getByTestId("reset-confirm")).toBeEnabled();
        await page.getByTestId("reset-keep").click();
        await expect(page.getByTestId("retry")).toBeVisible();
      }
    });
  }
}

for (const scheme of ["light", "dark"] as const) {
  test(`a troubled finish offers Cancel at the foot, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await installFakePhone(page, { pairing: { state: "finishing", trouble: true } });
    await page.goto("/");
    const cancel = page.getByTestId("cancel");
    await expect(cancel).toBeVisible();
    const bounds = await box(cancel);
    expect(bounds.x).toBe(24);
    expect(bounds.width).toBe(page.viewportSize()!.width - 48);
    expect(bounds.y + bounds.height).toBe(page.viewportSize()!.height - 24);
    await page.evaluate(() => document.fonts.ready);
    if (process.env.CHORD_PAIRING_SHOTS)
      await page.screenshot({ path: `${process.env.CHORD_PAIRING_SHOTS}/finishing-cancel-${scheme}.png`, scale: "css" });
    await cancel.click();
    await expect(page.getByTestId("welcome")).toBeVisible();
  });
}

test("returning from the background requires another Scan tap", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await page.getByTestId("scan").click();
  await expect(page.getByTestId("viewfinder")).toBeVisible();
  await page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", { configurable: true, value: "hidden" });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await expect(page.getByTestId("welcome")).toBeVisible();
  await page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", { configurable: true, value: "visible" });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  expect((await heard(page)).scans).toBe(1);
  await page.getByTestId("scan").click();
  await expect(page.getByTestId("viewfinder")).toBeVisible();
  await expect.poll(async () => (await heard(page)).scans).toBe(2);
});


test("unfinished camera cleanup leaves Welcome usable for retry and typed entry", async ({ page }) => {
  await installFakePhone(page, { scanError: "The camera is still closing. Try Scan again or type the code." });
  await page.goto("/");
  await page.getByTestId("scan").click();
  await expect(page.getByText("The camera is still closing. Try Scan again or type the code.")).toBeVisible();
  await expect(page.getByTestId("scan")).toBeEnabled();
  await expect(page.getByTestId("type-code")).toBeEnabled();
  await page.getByTestId("scan").click();
  await expect(page.getByTestId("viewfinder")).toBeVisible();
  await page.getByTestId("back").click();
  await expect(page.getByTestId("type-code")).toBeVisible();
  await page.getByTestId("type-code").click();
  await expect(page.getByTestId("code-field")).toBeVisible();
});
