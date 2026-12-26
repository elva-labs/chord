import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

// Signing every machine out, exporting what the account holds and
// deleting the account, on the Chord account page, against the fake
// core's account, whose answers a test sets with `__setAccountLeaving`.

async function box(locator: Locator) {
  const found = await locator.boundingBox();
  expect(found).not.toBeNull();
  return found!;
}

function call(page: Page, name: string, ...args: unknown[]) {
  return page.evaluate(
    ({ name, args }) => (window as unknown as Record<string, (...a: unknown[]) => unknown>)[name](...args),
    { name, args },
  );
}

function accountCalls(page: Page): Promise<unknown[][]> {
  return page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
}

test.beforeEach(async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.evaluate(() => {
    const now = Math.floor(Date.now() / 1000);
    (window as unknown as { __setAccountMachines: (m: unknown) => void }).__setAccountMachines([
      { id: "here", label: "Studio MacBook", platform: "macos", version: "1.0.0", registered: 0, lastSeen: now, current: true },
      { id: "mini", label: "Mac mini", platform: "macos", version: "1.0.0", registered: 0, lastSeen: now, current: false },
      { id: "air", label: "MacBook Air", platform: "macos", version: "1.0.0", registered: 0, lastSeen: now, current: false },
    ]);
  });
  await call(page, "__setAccountOverview", {
    signedIn: true,
    login: "maja-lind",
    keys: "held",
    sync: { state: "running" },
    lastSynced: Date.now(),
  });
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-chordAccount").click();
  await expect(page.getByTestId("account-everywhere")).toBeVisible();
});

test.describe("sign out everywhere", () => {
  test("asks under its row, says each machine keeps its key, and leaves the card saying to sign in again", async ({ page }) => {
    const row = page.getByTestId("account-everywhere");
    await row.getByTestId("account-everywhere-open").click();
    const ask = page.getByTestId("account-everywhere-ask");
    await expect(ask).toContainText("Sign out all 3 machines?");
    const under = await box(row);
    const asked = await box(ask);
    expect(Math.abs(asked.y - (under.y + under.height))).toBeLessThanOrEqual(1.5);
    await expect(ask).toContainText("each keeps your account key");
    // Cancel and the step sit at the right.
    const confirm = await box(ask.getByTestId("account-everywhere-confirm"));
    expect(confirm.x + confirm.width).toBeGreaterThan(asked.x + asked.width - 30);

    await ask.getByTestId("account-everywhere-confirm").click();
    await expect(page.getByTestId("chord-account-card")).toHaveAttribute("data-state", "signedOutEverywhere");
    await expect(page.getByTestId("chord-account-more")).toContainText("this one too");
    await expect(page.getByTestId("chord-account-sign-in-again")).toBeVisible();
    await expect(page.getByTestId("account-everywhere")).toHaveCount(0);
    await expect(page.getByTestId("account-your-data")).toHaveCount(0);
    expect(await accountCalls(page)).toContainEqual(["signOutEverywhere"]);
  });

  test("says when no answer came, changes nothing, and tries again", async ({ page }) => {
    await call(page, "__setAccountLeaving", { everywhere: { outcome: "unknown" } });
    await page.getByTestId("account-everywhere-open").click();
    await page.getByTestId("account-everywhere-confirm").click();
    const ask = page.getByTestId("account-everywhere-ask");
    await expect(ask.getByTestId("account-everywhere-unknown")).toContainText("Nothing changed on this machine");
    await expect(ask.getByTestId("account-everywhere-confirm")).toHaveText("Try again");
    await expect(page.getByTestId("chord-account-card")).toHaveAttribute("data-state", "upToDate");

    await call(page, "__setAccountLeaving", { everywhere: { outcome: "signedOut", cleared: true } });
    await ask.getByTestId("account-everywhere-confirm").click();
    await expect(page.getByTestId("chord-account-card")).toHaveAttribute("data-state", "signedOutEverywhere");
    await expect(page.getByTestId("account-everywhere-uncleared")).toHaveCount(0);
  });

  test("says when this machine's keychain kept its sign-in", async ({ page }) => {
    await call(page, "__setAccountLeaving", { everywhere: { outcome: "signedOut", cleared: false } });
    await page.getByTestId("account-everywhere-open").click();
    await page.getByTestId("account-everywhere-confirm").click();
    await expect(page.getByTestId("chord-account-card")).toHaveAttribute("data-state", "signedOutEverywhere");
    await expect(page.getByTestId("account-everywhere-uncleared")).toContainText(
      "This machine's sign-in could not be removed from its keychain.",
    );
  });

  test("says nobody was signed out when another machine had removed this one", async ({ page }) => {
    await call(page, "__setAccountLeaving", { everywhere: { outcome: "removed" } });
    await page.getByTestId("account-everywhere-open").click();
    await page.getByTestId("account-everywhere-confirm").click();
    await expect(page.getByTestId("account-everywhere-error")).toContainText("Nobody was signed out.");
    await expect(page.getByTestId("account-everywhere-ask")).toHaveCount(0);
    await expect(page.getByTestId("chord-account-card")).not.toHaveAttribute("data-state", "signedOutEverywhere");
  });

  test("says a failure under the machines, the question still open", async ({ page }) => {
    await call(page, "__setAccountLeaving", { everywhere: { fails: "the account refused it" } });
    await page.getByTestId("account-everywhere-open").click();
    await page.getByTestId("account-everywhere-confirm").click();
    await expect(page.getByTestId("account-everywhere-error")).toContainText("The account refused it.");
    await expect(page.getByTestId("account-everywhere-ask")).toBeVisible();
    await page.getByTestId("account-everywhere-cancel").click();
    await expect(page.getByTestId("account-everywhere-ask")).toHaveCount(0);
    await expect(page.getByTestId("account-everywhere-error")).toHaveCount(0);
  });
});

test.describe("export my data", () => {
  test("follows its progress in its row, cancels, then saves and shows the file", async ({ page }) => {
    await call(page, "__setAccountLeaving", { exportWaits: true });
    const row = page.getByTestId("account-export");
    await row.getByTestId("account-export-start").click();
    await expect(row).toHaveAttribute("data-state", "running");
    await call(page, "__exportProgress", { stage: "transcripts", done: 212 });
    await expect(row.getByTestId("account-export-line")).toHaveText("Listing transcripts, 212 sessions");
    await expect(page.getByTestId("account-delete-open")).toBeDisabled();
    await row.getByTestId("account-export-cancel").click();
    await expect(row).toHaveAttribute("data-state", "idle");
    await expect(row.getByTestId("account-export-line")).toHaveText(
      "Everything stored on your account, as files you can read.",
    );

    await row.getByTestId("account-export-start").click();
    await call(page, "__finishExport");
    await expect(row).toHaveAttribute("data-state", "done");
    await expect(row.getByTestId("account-export-line")).toHaveText(
      /^Saved to Downloads as chord-export-\d{4}-\d{2}-\d{2}\.zip, 950 MB$/,
    );
    await row.getByTestId("account-export-show").click();
    const revealed = await page.evaluate(() => (window as unknown as { __revealed?: string[] }).__revealed);
    expect(revealed?.[0]).toMatch(/chord-export-.*\.zip$/);
  });
});

test.describe("delete account", () => {
  test("opens a dialog over the settings that deletes once the login is typed", async ({ page }) => {
    await call(page, "__setAccountLeaving", { deleteWaits: true });
    await page.getByTestId("account-delete-open").click();
    const dialog = page.getByTestId("account-delete-dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog.getByTestId("account-delete-machines")).toHaveText(
      "All 3 machines are signed out, and this one forgets the account key. Settings and sessions on them stay as they are.",
    );
    // Centred in the window, over the settings, with the field taking the keyboard.
    const shown = await box(dialog);
    const viewport = page.viewportSize()!;
    expect(Math.abs(shown.x + shown.width / 2 - viewport.width / 2)).toBeLessThanOrEqual(1);
    expect(Math.abs(shown.y + shown.height / 2 - viewport.height / 2)).toBeLessThanOrEqual(1);
    await expect(dialog.getByTestId("account-delete-typed")).toBeFocused();
    const confirm = dialog.getByTestId("account-delete-confirm");
    await expect(confirm).toBeDisabled();
    await page.keyboard.type("maja-lin");
    await expect(confirm).toBeDisabled();
    await page.keyboard.type("D");
    await expect(confirm).toBeEnabled();

    await page.keyboard.press("Enter");
    await expect(dialog).toHaveAttribute("data-stage", "busy");
    await expect(dialog.getByTestId("account-delete-waiting")).toContainText("Finish signing in with GitHub");
    await expect(confirm).toBeDisabled();
    await call(page, "__finishDelete");
    await expect(dialog).toHaveCount(0);
    await expect(page.getByTestId("chord-account-name")).toHaveText("Not signed in");
    await expect(page.getByTestId("chord-account-deleted")).toContainText("Your Chord account is deleted");
    expect(await accountCalls(page)).toContainEqual(["delete", "maja-linD"]);
    await page.getByTestId("chord-account-deleted-ok").click();
    await expect(page.getByTestId("chord-account-deleted")).toHaveCount(0);
  });

  test("says when no answer came, and Escape ends a sign-in it waits on", async ({ page }) => {
    await call(page, "__setAccountLeaving", { delete: { outcome: "unknown" } });
    await page.getByTestId("account-delete-open").click();
    const dialog = page.getByTestId("account-delete-dialog");
    await dialog.getByTestId("account-delete-typed").fill("maja-lind");
    await dialog.getByTestId("account-delete-confirm").click();
    await expect(dialog.getByTestId("account-delete-unknown")).toContainText("Nothing changed on this machine");
    await expect(dialog.getByTestId("account-delete-confirm")).toHaveText("Try again");
    await expect(page.getByTestId("chord-account-card")).toHaveAttribute("data-state", "upToDate");

    await call(page, "__setAccountLeaving", { delete: { outcome: "deleted", cleared: true }, deleteWaits: true });
    await dialog.getByTestId("account-delete-confirm").click();
    await expect(dialog.getByTestId("account-delete-waiting")).toBeVisible();
    // The keyboard stays in the dialog, on nothing the wait disabled.
    await expect
      .poll(() =>
        dialog.evaluate((box) => {
          const held = document.activeElement;
          return held !== null && box.contains(held) && !held.matches(":disabled");
        }),
      )
      .toBe(true);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    // The settings stay open under it.
    await expect(page.getByTestId("settings-chord-account")).toBeVisible();
    await expect.poll(async () => (await accountCalls(page)).some((made) => made[0] === "signInCancel")).toBe(true);
  });

  test("past the sign-in it says it is deleting and cannot be closed until the answer", async ({ page }) => {
    await call(page, "__setAccountLeaving", { delete: { outcome: "unknown" }, deleteWaits: "deleting" });
    await page.getByTestId("account-delete-open").click();
    const dialog = page.getByTestId("account-delete-dialog");
    await dialog.getByTestId("account-delete-typed").fill("maja-lind");
    await dialog.getByTestId("account-delete-confirm").click();
    await expect(dialog.getByTestId("account-delete-deleting")).toHaveText("Deleting the account.");
    await expect(dialog.getByTestId("account-delete-waiting")).toHaveCount(0);
    await expect(dialog.getByTestId("account-delete-confirm")).toHaveText("Deleting…");
    await expect(dialog.getByTestId("account-delete-cancel")).toBeDisabled();
    await page.keyboard.press("Escape");
    await expect(dialog).toBeVisible();
    await call(page, "__finishDelete");
    await expect(dialog.getByTestId("account-delete-unknown")).toContainText("Nothing changed on this machine");
    await expect(dialog.getByTestId("account-delete-cancel")).toBeEnabled();
    expect((await accountCalls(page)).some((made) => made[0] === "signInCancel")).toBe(false);
  });

  test("says a sign-in with a different GitHub account when the login is not known", async ({ page }) => {
    await call(page, "__setAccountLeaving", { delete: { outcome: "otherLogin", login: null } });
    await page.getByTestId("account-delete-open").click();
    const dialog = page.getByTestId("account-delete-dialog");
    await dialog.getByTestId("account-delete-typed").fill("maja-lind");
    await dialog.getByTestId("account-delete-confirm").click();
    await expect(dialog.getByTestId("account-delete-error")).toHaveText(
      "Not deleted. You signed in with a different GitHub account in the browser.",
    );
  });

  test("says when the deleted account's keychain records stayed", async ({ page }) => {
    await call(page, "__setAccountLeaving", { delete: { outcome: "deleted", cleared: false } });
    await page.getByTestId("account-delete-open").click();
    const dialog = page.getByTestId("account-delete-dialog");
    await dialog.getByTestId("account-delete-typed").fill("maja-lind");
    await dialog.getByTestId("account-delete-confirm").click();
    await expect(page.getByTestId("chord-account-deleted").locator("small")).toHaveText(
      "Everything stored on it is removed. This machine is signed out, and its settings and sessions stay as they are. Its key and sign-in could not be removed from this machine's keychain; they open nothing now.",
    );
  });

  test("says who signed in when it was someone else, and offers the export first", async ({ page }) => {
    await call(page, "__setAccountLeaving", { delete: { outcome: "otherLogin", login: "someone-else" } });
    await page.getByTestId("account-delete-open").click();
    const dialog = page.getByTestId("account-delete-dialog");
    await dialog.getByTestId("account-delete-typed").fill("maja-lind");
    await dialog.getByTestId("account-delete-confirm").click();
    await expect(dialog.getByTestId("account-delete-error")).toHaveText(
      "Not deleted. You signed in as someone-else, not maja-lind.",
    );
    await dialog.getByTestId("account-delete-export").click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByTestId("account-export")).toHaveAttribute("data-state", "done");
  });
});

test("links the account's terms and privacy page", async ({ page }) => {
  const links = page.getByTestId("chord-account-pages");
  await expect(links.getByTestId("chord-account-terms")).toHaveAttribute("href", "https://chord.elva.land/terms");
  await links.getByTestId("chord-account-privacy").click();
  const opened = await page.evaluate(() => (window as unknown as { __openedUrls?: string[] }).__openedUrls);
  expect(opened).toEqual(["https://chord.elva.land/privacy"]);
});
