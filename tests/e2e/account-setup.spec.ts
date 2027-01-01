import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// Setting the account up on this machine, approving another from here, and
// the account key on the Chord account page, against the fake core's
// account.

/** Set to a folder, the tests leave their screenshots there, each in the
    dark appearance and the light. */
const SHOTS = process.env.ACCOUNT_SHOTS;

const MAJA = { login: "maja-lind", name: "Maja Lind" };
const AGENT = "section[data-pane='agent']";
const NOW_S = () => Math.floor(Date.now() / 1000);

type Win = Record<string, (value: unknown) => void>;

async function open(page: Page) {
  await installFakeCore(page, { open: [PROJECT] });
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
}

async function setOverview(page: Page, overview: Record<string, unknown>) {
  await page.evaluate((overview) => (window as unknown as Win).__setAccountOverview(overview), overview);
}

async function setKey(page: Page, fields: Record<string, unknown>) {
  await page.evaluate((fields) => (window as unknown as Win).__setAccountKey(fields), fields);
}

/** Signs in through the fake: signed out first, then the overview given,
    as a sign-in in this window ends. */
async function signIn(page: Page, overview: Record<string, unknown>) {
  await setOverview(page, {});
  await setOverview(page, { signedIn: true, ...MAJA, ...overview });
}

function accountCalls(page: Page): Promise<unknown[][]> {
  return page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
}

async function box(locator: Locator) {
  const found = await locator.boundingBox();
  expect(found).not.toBeNull();
  return found!;
}

async function centred(page: Page, locator: Locator) {
  const dialog = await box(locator);
  const view = page.viewportSize()!;
  expect(Math.abs(dialog.x + dialog.width / 2 - view.width / 2)).toBeLessThanOrEqual(2);
  expect(Math.abs(dialog.y + dialog.height / 2 - view.height / 2)).toBeLessThanOrEqual(2);
  expect(dialog.width).toBeLessThanOrEqual(441);
}

/** Leaves a screenshot of `target`, dark and light, when asked to. */
async function shoot(page: Page, target: Locator, name: string) {
  if (SHOTS === undefined) return;
  for (const scheme of ["dark", "light"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await target.screenshot({ path: `${SHOTS}/${name}-${scheme}.png`, animations: "disabled" });
  }
  await page.emulateMedia({ colorScheme: "dark" });
}

/** Leaves a screenshot of the lower right corner, the mark and its
    popover, dark and light, when asked to. */
async function shootCorner(page: Page, name: string) {
  if (SHOTS === undefined) return;
  const popover = await box(page.getByTestId("account-popover"));
  const view = page.viewportSize()!;
  const x = Math.max(0, popover.x - 40);
  const y = Math.max(0, popover.y - 30);
  const clip = { x, y, width: view.width - x, height: view.height - y };
  for (const scheme of ["dark", "light"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await page.screenshot({ path: `${SHOTS}/${name}-${scheme}.png`, clip, animations: "disabled" });
  }
  await page.emulateMedia({ colorScheme: "dark" });
}

async function openAccountTab(page: Page) {
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-chordAccount").click();
  await expect(page.getByTestId("settings-chord-account")).toBeVisible();
}

test.describe("the first machine", () => {
  test("asks for the computer's password in the dialog where the system cannot ask", async ({ page }) => {
    await open(page);
    await setKey(page, { password: "hunter2" });
    await signIn(page, { keys: "held", keyUnshown: true, sync: { state: "running" } });
    const dialog = page.getByTestId("account-set-up");
    await expect(dialog).toHaveAttribute("data-page", "saveKey");
    await page.getByTestId("set-up-key-show").click();

    // The ask takes the place of Show and Save as a file.
    const ask = dialog.getByTestId("key-ask");
    await expect(ask).toHaveText(/^Type your computer password, the one you sign in with, to show the key\./);
    await expect(page.getByTestId("key-ask-password")).toHaveAttribute("placeholder", "Your computer password");
    await expect(page.getByTestId("set-up-key-show")).toHaveCount(0);
    await expect(page.getByTestId("key-ask-password")).toBeFocused();
    await shoot(page, dialog, "save-key-ask");

    await page.getByTestId("key-ask-password").fill("wrong");
    await page.keyboard.press("Enter");
    await expect(dialog.getByTestId("key-ask-wrong")).toBeVisible();
    await expect(page.getByTestId("set-up-key")).toHaveText("CHORD-····-····-····-····-····-····-····");

    // Escape closes the ask and leaves up the dialog, which waits for the
    // key to be saved.
    await page.keyboard.press("Escape");
    await expect(ask).toHaveCount(0);
    await expect(dialog).toBeVisible();
    await expect(page.getByTestId("set-up-key-show")).toBeVisible();

    await page.getByTestId("set-up-key-show").click();
    await page.getByTestId("key-ask-password").fill("hunter2");
    await page.getByTestId("key-ask-go").click();
    await expect(page.getByTestId("set-up-key")).toHaveText("CHORD-7KQ2-M9XD-4TPH-W3NB-R8NC-5VJY-P6GA");
    await expect(ask).toHaveCount(0);
    expect(await accountCalls(page)).toEqual([
      ["keyFirstShow"],
      ["keyFirstShow", "wrong"],
      ["keyFirstShow"],
      ["keyFirstShow", "hunter2"],
    ]);
  });

  test("saves the key it made: hidden until the check, then Copy and Save as a file", async ({ page }) => {
    await open(page);
    await signIn(page, { keys: "none", sync: { state: "off" } });
    await expect(page.getByTestId("account-set-up")).toHaveCount(0);
    await setOverview(page, { signedIn: true, ...MAJA, keys: "held", keyUnshown: true, sync: { state: "running" } });

    const dialog = page.getByTestId("account-set-up");
    await expect(dialog).toHaveAttribute("data-page", "saveKey");
    await centred(page, dialog);
    await expect(dialog).toContainText("Save your account key");
    await expect(dialog).toContainText("You are signed in as Maja Lind.");
    const key = page.getByTestId("set-up-key");
    await expect(key).toHaveText("CHORD-····-····-····-····-····-····-····");
    await shoot(page, dialog, "save-key-hidden");

    // The key waits to be saved: Escape leaves it up.
    await page.keyboard.press("Escape");
    await expect(dialog).toBeVisible();

    await page.getByTestId("set-up-key-show").click();
    await expect(key).toHaveText("CHORD-7KQ2-M9XD-4TPH-W3NB-R8NC-5VJY-P6GA");
    // The keyboard on Show goes on to Copy as it takes Show's place.
    await expect(page.getByTestId("set-up-key-copy")).toBeFocused();
    // Copy and Save as a file side by side, the width of the card.
    const copy = await box(page.getByTestId("set-up-key-copy"));
    const save = await box(page.getByTestId("set-up-key-save"));
    expect(Math.abs(copy.y - save.y)).toBeLessThanOrEqual(1);
    expect(Math.abs(copy.width - save.width)).toBeLessThanOrEqual(1);
    await shoot(page, dialog, "save-key-shown");

    await page.getByTestId("set-up-key-copy").click();
    await expect(page.getByTestId("set-up-key-copy")).toHaveText("Copied");
    await page.getByTestId("set-up-key-save").click();
    await expect(page.getByTestId("set-up-key-save")).toHaveText("Saved");
    expect(await page.evaluate(() => (window as unknown as { __clipboard: string }).__clipboard)).toBe(
      "CHORD-7KQ2-M9XD-4TPH-W3NB-R8NC-5VJY-P6GA",
    );
    await page.getByTestId("set-up-saved").click();
    await expect(dialog).toHaveCount(0);
    // The key hides as the dialog goes, and leaves the clipboard with it.
    await expect.poll(() => accountCalls(page)).toEqual([
      ["keyFirstShow"],
      ["keyCopy"],
      ["keySave", true],
      ["keyKept"],
      ["keyCopyEnd"],
    ]);
    expect(await page.evaluate(() => (window as unknown as { __clipboard: string | null }).__clipboard)).toBeNull();
  });

  test("hands the keyboard from Show on to Copy, and keeps it in the dialog", async ({ page }) => {
    await open(page);
    await signIn(page, { keys: "held", keyUnshown: true, sync: { state: "running" } });
    const dialog = page.getByTestId("account-set-up");
    await expect(page.getByTestId("set-up-key-show")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("set-up-key")).toHaveText("CHORD-7KQ2-M9XD-4TPH-W3NB-R8NC-5VJY-P6GA");
    await expect(page.getByTestId("set-up-key-copy")).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(page.getByTestId("set-up-key-save")).toBeFocused();
    for (let step = 0; step < 4; step++) {
      await page.keyboard.press("Tab");
      expect(await dialog.evaluate((node) => node.contains(document.activeElement))).toBe(true);
    }
  });

  test("keeps the key hidden when the check is cancelled", async ({ page }) => {
    await open(page);
    await setKey(page, { passes: false });
    await signIn(page, { keys: "held", keyUnshown: true, sync: { state: "running" } });
    await page.getByTestId("set-up-key-show").click();
    await expect.poll(() => accountCalls(page)).toEqual([["keyFirstShow"]]);
    await expect(page.getByTestId("set-up-key")).toHaveText("CHORD-····-····-····-····-····-····-····");
  });
});

test.describe("a machine joining", () => {
  test("explains an unverified key in the existing setup dialog", async ({ page }) => {
    await open(page);
    await signIn(page, { keys: "changed", sync: { state: "off" } });
    const dialog = page.getByTestId("account-set-up");
    await expect(dialog.getByTestId("account-key-changed")).toBeVisible();
    await expect(dialog.getByTestId("set-up-code")).toBeVisible();
    await centred(page, dialog);
    await dialog.getByTestId("set-up-use-key").click();
    await expect(dialog.getByText("Enter the newest account key, shown on the computer that made it.")).toBeVisible();
    await expect(dialog).toHaveAttribute("data-page", "enterKey");
  });

  test("shows a code started as the page opens, and Try again after a mismatch or the code running out", async ({
    page,
  }) => {
    await open(page);
    await signIn(page, { keys: "notHere", sync: { state: "off" } });
    const dialog = page.getByTestId("account-set-up");
    await expect(dialog).toHaveAttribute("data-page", "approve");
    await expect(page.getByTestId("set-up-code")).toHaveText("482 913");
    await expect(page.getByTestId("set-up-expires")).toHaveText("It works for 10 minutes");
    await centred(page, dialog);
    // The keyboard is on the dialog, not on the way to leave the pairing.
    await expect(dialog).toBeFocused();
    await shoot(page, dialog, "approve-waiting");
    await page.keyboard.press("Enter");
    await expect(dialog).toHaveAttribute("data-page", "approve");
    await expect(page.getByTestId("set-up-code")).toHaveText("482 913");

    await setOverview(page, {
      signedIn: true,
      ...MAJA,
      keys: "notHere",
      sync: { state: "off" },
      joining: { status: "mismatch", code: null, expires: NOW_S() + 300 },
    });
    await expect(dialog).toHaveAttribute("data-page", "mismatch");
    await expect(page.getByTestId("set-up-fault")).toHaveText(
      "The code did not match, so nothing was shared. Try again to get a new code.",
    );
    await shoot(page, dialog, "approve-mismatch");

    await setOverview(page, {
      signedIn: true,
      ...MAJA,
      keys: "notHere",
      sync: { state: "off" },
      joining: { status: "expired", code: null, expires: NOW_S() - 1 },
    });
    await expect(dialog).toHaveAttribute("data-page", "expired");
    await expect(page.getByTestId("set-up-fault")).toContainText("The code ran out");
    await shoot(page, dialog, "approve-expired");
    await page.getByTestId("set-up-try-again").click();
    await expect(dialog).toHaveAttribute("data-page", "approve");
    await expect(page.getByTestId("set-up-code")).toHaveText("482 913");

    // The code taken on the other machine: this one is joining.
    await setOverview(page, {
      signedIn: true,
      ...MAJA,
      keys: "notHere",
      sync: { state: "off" },
      joining: { status: "joining", code: null, expires: NOW_S() + 300 },
    });
    await expect(dialog.locator("h2")).toHaveText("Joining your account");
    await expect(page.getByTestId("set-up-label")).toHaveText("Adding this machine");
    await expect(page.getByTestId("set-up-code")).toHaveCount(0);
    await expect(page.getByTestId("set-up-expires")).toHaveCount(0);
    await expect(page.getByTestId("set-up-use-key")).toHaveCount(0);
    await shoot(page, dialog, "approve-joining");

    // Joining that kept failing says why, with Try again.
    await setOverview(page, {
      signedIn: true,
      ...MAJA,
      keys: "notHere",
      sync: { state: "off" },
      joining: { status: "failed", code: null, expires: NOW_S() + 300, error: "the account refused this machine" },
    });
    await expect(dialog).toHaveAttribute("data-page", "failed");
    await expect(page.getByTestId("set-up-fault")).toHaveText(
      "This machine could not finish joining your account. The account refused this machine.",
    );
    await expect(page.getByTestId("set-up-try-again")).toBeFocused();
    await shoot(page, dialog, "approve-failed");
    await page.getByTestId("set-up-try-again").click();
    await expect(page.getByTestId("set-up-code")).toHaveText("482 913");

    // Approved on the other machine: the dialog closes by itself.
    await setOverview(page, { signedIn: true, ...MAJA, keys: "held", sync: { state: "starting" } });
    await expect(dialog).toHaveCount(0);
    expect(await accountCalls(page)).toEqual([["pairStart"], ["pairStart"], ["pairStart"]]);
  });

  test("Cancel ends the pairing, and the account card sets it up again with a code asked for", async ({ page }) => {
    await open(page);
    await signIn(page, { keys: "notHere", sync: { state: "off" } });
    await expect(page.getByTestId("set-up-code")).toHaveText("482 913");
    await page.getByTestId("set-up-cancel").click();
    await expect(page.getByTestId("account-set-up")).toHaveCount(0);
    await expect(page.getByTestId("account-mark-words")).toHaveText("Not set up");
    await openAccountTab(page);
    await expect(page.getByTestId("chord-account-more")).toContainText("enter your account key");
    // Sign out, then Set up, the way on last.
    const signOut = await box(page.getByTestId("chord-account-more-sign-out"));
    expect((await box(page.getByTestId("chord-account-set-up"))).x).toBeGreaterThan(signOut.x);
    await page.getByTestId("chord-account-set-up").click();
    const dialog = page.getByTestId("account-set-up");
    await expect(dialog).toHaveAttribute("data-page", "approve");
    // Opened again, no pairing starts until asked for: each one left
    // counts against the tries.
    await expect(page.getByTestId("set-up-get-code")).toBeFocused();
    expect(await accountCalls(page)).toEqual([["pairStart"], ["pairCancel"]]);
    // Going to the key and leaving uses up nothing.
    await page.getByTestId("set-up-use-key").click();
    await page.getByTestId("set-up-cancel").click();
    await expect(dialog).toHaveCount(0);
    await page.getByTestId("chord-account-set-up").click();
    await page.getByTestId("set-up-get-code").click();
    await expect(page.getByTestId("set-up-code")).toHaveText("482 913");
    expect(await accountCalls(page)).toEqual([["pairStart"], ["pairCancel"], ["pairStart"]]);
  });

  test("a pairing that fails to start says why and offers Try again", async ({ page }) => {
    await open(page);
    await setKey(page, { pairFails: "offline" });
    await signIn(page, { keys: "notHere", sync: { state: "off" } });
    const dialog = page.getByTestId("account-set-up");
    await expect(dialog).toHaveAttribute("data-page", "approve");
    await expect(page.getByTestId("set-up-fault")).toHaveText(
      "It did not go through. Chord could not reach your account. Try again once you are online.",
    );
    // No spinner left turning, and no second word of the same failure.
    await expect(page.getByTestId("set-up-code")).toHaveCount(0);
    await expect(page.getByTestId("set-up-error")).toHaveCount(0);
    const retry = page.getByTestId("set-up-get-code");
    await expect(retry).toHaveText("Try again");
    await expect(retry).toBeFocused();
    await shoot(page, dialog, "approve-not-started");
    await setKey(page, { pairFails: null });
    await retry.click();
    await expect(page.getByTestId("set-up-code")).toHaveText("482 913");
    expect(await accountCalls(page)).toEqual([["pairStart"], ["pairStart"]]);
  });

  test("after three tries offers only the key, until a time", async ({ page }) => {
    await open(page);
    const until = NOW_S() + 30 * 60;
    await setKey(page, { blockedUntil: until });
    await signIn(page, { keys: "notHere", sync: { state: "off" } });
    const dialog = page.getByTestId("account-set-up");
    await expect(dialog).toHaveAttribute("data-page", "blocked");
    await expect(dialog).toContainText("Use your account key");
    const time = await page.evaluate(
      (until) =>
        new Date(until * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }).replace(/\s/g, "\u00a0"),
      until,
    );
    await expect(page.getByTestId("set-up-blocked")).toHaveText(
      `For now this machine can join with your account key only. Approving from another machine works again after ${time}.`,
    );
    await shoot(page, dialog, "blocked");
    await page.getByTestId("set-up-enter-key").click();
    await expect(dialog).toHaveAttribute("data-page", "enterKey");
    // No machine can approve it for now, so none is offered.
    await expect(page.getByTestId("set-up-use-machine")).toHaveCount(0);
  });

  test("takes the account key: empty, mistyped, not this account's, then joined", async ({ page }) => {
    await open(page);
    await signIn(page, { keys: "notHere", sync: { state: "off" } });
    const dialog = page.getByTestId("account-set-up");
    await expect(page.getByTestId("set-up-code")).toHaveText("482 913");
    await page.getByTestId("set-up-use-key").click();
    await expect(dialog).toHaveAttribute("data-page", "enterKey");
    const field = page.getByTestId("set-up-key-field");
    await expect(field).toBeFocused();
    await expect(page.getByTestId("set-up-continue")).toBeDisabled();
    await shoot(page, dialog, "enter-key-empty");

    await setKey(page, { join: "checksum" });
    await field.fill("CHORD-7KQ2-M9XD-4TPH-W3NB-R8NG-5VJY-P6GA");
    await page.getByTestId("set-up-continue").click();
    await expect(page.getByTestId("set-up-refused")).toHaveText(
      "This is not a whole account key: a character is wrong or missing. Nothing was sent. Check it, or paste it again.",
    );
    await expect(page.getByTestId("set-up-continue")).toBeDisabled();
    // Enter sends no more than the greyed Continue does.
    await field.press("Enter");
    await shoot(page, dialog, "enter-key-mistyped");

    await setKey(page, { join: "wrongKey" });
    await field.fill("CHORD-3WTA-K8QE-N2HD-7RVM-XC4B-J9FP-6YZG");
    await expect(page.getByTestId("set-up-refused")).toHaveCount(0);
    await field.press("Enter");
    await expect(page.getByTestId("set-up-refused")).toHaveText(
      "This key does not open your account. If you saved more than one, try another.",
    );
    await expect(page.getByTestId("set-up-continue")).toBeEnabled();
    await shoot(page, dialog, "enter-key-not-this-account");

    // A machine at hand after all: back to the code, the same pairing.
    await page.getByTestId("set-up-use-machine").click();
    await expect(dialog).toHaveAttribute("data-page", "approve");
    await expect(page.getByTestId("set-up-code")).toHaveText("482 913");
    await page.getByTestId("set-up-use-key").click();

    await setKey(page, { join: "joined" });
    await page.getByTestId("set-up-key-field").fill("CHORD-7KQ2-M9XD-4TPH-W3NB-R8NC-5VJY-P6GA");
    await page.getByTestId("set-up-continue").click();
    await expect(dialog).toHaveCount(0);
    await expect
      .poll(async () => (await accountCalls(page)).map((call) => call[0]))
      .toEqual(["pairStart", "joinKey", "joinKey", "joinKey", "pairCancel"]);
  });

  test("starts the account again without the key, then gives the new key to save", async ({ page }) => {
    await open(page);
    await signIn(page, { keys: "notHere", sync: { state: "off" } });
    const dialog = page.getByTestId("account-set-up");
    await page.getByTestId("set-up-use-key").click();
    await page.getByTestId("set-up-lost").click();
    await expect(dialog).toHaveAttribute("data-page", "reset");
    await expect(dialog).toContainText("Start your account again?");
    await expect(dialog).toContainText("Deleted from your account");
    await expect(dialog).toContainText("This machine becomes the first one and is given a new key.");
    await shoot(page, dialog, "start-again");
    // Cancel goes back to the key; Escape too.
    await page.getByTestId("set-up-cancel").click();
    await expect(dialog).toHaveAttribute("data-page", "enterKey");
    await page.getByTestId("set-up-lost").click();
    await page.getByTestId("set-up-start-again").click();
    await expect(dialog).toHaveAttribute("data-page", "saveKey");
    await expect(dialog).toContainText("Save your account key");
    expect((await accountCalls(page)).map((call) => call[0])).toEqual(["pairStart", "reset"]);
  });

  test("says a decline on another machine, also once signed out", async ({ page }) => {
    await open(page);
    await signIn(page, { keys: "notHere", sync: { state: "off" } });
    const dialog = page.getByTestId("account-set-up");
    await expect(page.getByTestId("set-up-code")).toHaveText("482 913");
    await setOverview(page, {
      signedIn: true,
      ...MAJA,
      keys: "notHere",
      sync: { state: "off" },
      joining: { status: "declined", code: null, expires: NOW_S() + 300 },
    });
    await setOverview(page, {});
    await expect(dialog).toHaveAttribute("data-page", "declined");
    await expect(dialog.locator("h2")).toHaveText("This machine was not let in");
    await expect(page.getByTestId("set-up-declined")).toHaveText(
      "The request was declined on another machine. You are not signed in here.",
    );
    // As tall as its words, with no empty space under the buttons.
    const card = await box(dialog);
    const buttons = await box(page.getByTestId("set-up-try-again"));
    expect(card.y + card.height - (buttons.y + buttons.height)).toBeLessThanOrEqual(40);
    await shoot(page, dialog, "declined");
    await page.getByTestId("set-up-try-again").click();
    await expect(dialog).toHaveCount(0);
    await expect.poll(async () => (await accountCalls(page)).map((call) => call[0])).toEqual([
      "pairStart",
      "pairCancel",
      "signIn",
    ]);
  });
});

test.describe("approving a machine from here", () => {
  const REQUEST = { pairing: "p1", platform: "macos", version: "1.0.0", created: 0, expires: 0 };

  async function asked(page: Page, fields: Record<string, unknown> = {}) {
    await open(page);
    await page.evaluate(() =>
      (window as unknown as Win).__setAccountMachines([
        { id: "studio", label: "Studio MacBook", platform: "macos", version: "1.0.0", registered: 0, lastSeen: 0, current: true },
        { id: "mini", label: "Mac mini", platform: "macos", version: "1.0.0", registered: 0, lastSeen: 0, current: false },
      ]),
    );
    await setOverview(page, {
      signedIn: true,
      ...MAJA,
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now(),
      requests: [{ ...REQUEST, created: NOW_S(), expires: NOW_S() + 600 }],
      ...fields,
    });
  }

  async function answered(page: Page, answer: Record<string, unknown>) {
    await setOverview(page, {
      signedIn: true,
      ...MAJA,
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now(),
      answers: [{ pairing: "p1", label: null, suggestNewKey: false, ...answer }],
    });
  }

  test("the mark says so and opens by itself, with Approve off until six digits", async ({ page }) => {
    await asked(page);
    await expect(page.getByTestId("account-mark-words")).toHaveText("A machine asks to join");
    const popover = page.getByTestId("account-popover");
    await expect(popover).toBeVisible();
    await expect(popover).toContainText("A machine wants to join your account");
    await expect(page.getByTestId("account-request-line")).toHaveText("macOS · Chord 1.0.0 · Asked just now");
    const field = page.getByTestId("account-request-code");
    await expect(field).not.toBeFocused();
    // A press in the popover gives the code field the keyboard.
    await page.getByTestId("account-request").click();
    await expect(field).toBeFocused();
    // The popover stands over the mark, inside the window.
    const mark = await box(page.getByTestId("account-mark"));
    const card = await box(popover);
    expect(card.y + card.height).toBeLessThanOrEqual(mark.y);
    expect(card.x + card.width).toBeLessThanOrEqual(page.viewportSize()!.width);
    await field.pressSequentially("4829");
    await expect(field).toHaveValue("482 9");
    await expect(page.getByTestId("account-request-approve")).toBeDisabled();
    await shootCorner(page, "request");
    await field.pressSequentially("13");
    await expect(field).toHaveValue("482 913");
    await page.getByTestId("account-request-approve").click();
    await expect(page.getByTestId("account-answer")).toHaveAttribute("data-state", "waiting");
    await shootCorner(page, "answer-waiting");
    expect(await accountCalls(page)).toEqual([["requestApprove", "p1", "482913"]]);

    await answered(page, { state: "joined", label: "MacBook Air" });
    await expect(page.getByTestId("account-answer-title")).toHaveText("MacBook Air has joined your account");
    await shootCorner(page, "answer-joined");
    await page.getByTestId("account-answer-button").click();
    await expect(popover).toHaveCount(0);
    await expect.poll(async () => (await accountCalls(page)).at(-1)).toEqual(["answerDismiss", "p1"]);
  });

  test("leaves the keyboard in the agent's terminal as it opens by itself, Escape too", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT] });
    await page.emulateMedia({ colorScheme: "dark" });
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();
    await page.getByTestId("start-agent").click();
    await startNew(page);
    const keyboard = page.locator(`${AGENT} [data-testid='terminal']:not(.hidden) .xterm-helper-textarea`);
    await keyboard.focus();
    await expect(keyboard).toBeFocused();
    const written = () =>
      page.evaluate(() =>
        ((window as unknown as { __written?: [string, string][] }).__written ?? []).map((w) => w[1]).join(""),
      );
    const before = await written();
    await setOverview(page, {
      signedIn: true,
      ...MAJA,
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now(),
      requests: [{ ...REQUEST, created: NOW_S(), expires: NOW_S() + 600 }],
    });
    const popover = page.getByTestId("account-popover");
    await expect(popover).toBeVisible();
    await expect(keyboard).toBeFocused();
    // Typing goes on into the terminal, not into the code.
    await page.keyboard.type("ls1");
    await expect.poll(written).toBe(`${before}ls1`);
    await expect(page.getByTestId("account-request-code")).toHaveValue("");
    // Escape is the agent's, and the popover stays.
    await page.keyboard.press("Escape");
    await expect.poll(written).toBe(`${before}ls1\u001b`);
    await expect(popover).toBeVisible();
    await shootCorner(page, "request-opened");
  });

  test("says a request that came while the window was in the background once it is in front", async ({ page }) => {
    await open(page);
    await page.evaluate(() => {
      (window as unknown as { __focused: boolean }).__focused = false;
      document.hasFocus = () => (window as unknown as { __focused: boolean }).__focused;
    });
    await setOverview(page, {
      signedIn: true,
      ...MAJA,
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now(),
      requests: [{ ...REQUEST, created: NOW_S(), expires: NOW_S() + 600 }],
    });
    await expect(page.getByTestId("account-mark-words")).toHaveText("A machine asks to join");
    await expect(page.getByTestId("account-popover")).toHaveCount(0);
    await page.evaluate(() => {
      (window as unknown as { __focused: boolean }).__focused = true;
      window.dispatchEvent(new FocusEvent("focus"));
    });
    await expect(page.getByTestId("account-popover")).toBeVisible();
    await expect(page.getByTestId("account-request")).toBeVisible();
  });

  test("with the settings open, is said at Your machines and answered there", async ({ page }) => {
    await open(page);
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-appearance").click();
    await setOverview(page, {
      signedIn: true,
      ...MAJA,
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now(),
      requests: [{ ...REQUEST, created: NOW_S(), expires: NOW_S() + 600 }],
    });
    // Nothing opens behind the settings, and the tab stays.
    const words = page.getByTestId("settings-tab-joining");
    await expect(words).toHaveText("A machine asks to join");
    await expect(page.getByTestId("account-popover")).toHaveCount(0);
    await expect(page.getByTestId("settings-heading")).toHaveText("Appearance");
    const entry = await box(page.getByTestId("settings-tab-machines"));
    const said = await box(words);
    expect(said.x + said.width).toBeLessThanOrEqual(entry.x + entry.width);
    // Closed, the popover asks as it would have.
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("account-popover")).toBeVisible();
    await expect(page.getByTestId("account-request")).toBeVisible();
    await page.keyboard.press("ControlOrMeta+,");
    await expect(page.getByTestId("account-popover")).toHaveCount(0);

    await words.click();
    await expect(page.getByTestId("settings-heading")).toHaveText("Your machines");
    await expect(words).toHaveCount(0);
    const code = page.getByTestId("request-row-code");
    await expect(code).toBeInViewport();
    await code.fill("482913");
    await page.getByTestId("request-row-approve").click();
    await expect.poll(async () => (await accountCalls(page)).at(-1)).toEqual(["requestApprove", "p1", "482913"]);
  });

  test("says a code that did not match", async ({ page }) => {
    await asked(page);
    await answered(page, { state: "mismatch" });
    await expect(page.getByTestId("account-answer-title")).toHaveText("The code did not match");
    await expect(page.getByTestId("account-answer-body")).toHaveText(
      "Nothing was shared. If it is yours, it can try again and will show a new code.",
    );
    await shootCorner(page, "answer-mismatch");
  });

  test("Not me turns it away, and a new key is offered when it may hold the key", async ({ page }) => {
    await asked(page);
    await page.getByTestId("account-request-not-me").click();
    await expect(page.getByTestId("account-answer")).toHaveAttribute("data-state", "notMe");
    await expect(page.getByTestId("account-answer-title")).toHaveText("Someone else signed in to your GitHub account");
    await expect(page.getByTestId("account-answer-button")).toHaveText(["Close", "Open GitHub"]);
    await shootCorner(page, "answer-not-me");

    await setKey(page, {
      plan: [
        { id: "studio", label: "Studio MacBook", added: NOW_S(), current: true, leftOut: null },
        { id: "mini", label: "Mac mini", added: NOW_S(), current: false, leftOut: null },
      ],
    });
    await answered(page, { state: "notMe", suggestNewKey: true });
    await expect(page.getByTestId("account-answer-body")).toContainText("it may have your account key");
    await expect(page.getByTestId("account-answer-button")).toHaveText(["Later", "Make a new key"]);
    await shootCorner(page, "answer-not-me-new-key");
    await page.getByTestId("account-answer-button").nth(1).click();
    await expect(page.getByTestId("new-key-plan")).toBeVisible();
    await expect(page.getByTestId("new-key-confirm")).toHaveText("Make the key for 2 machines");
    expect((await accountCalls(page)).map((call) => call[0])).toEqual(["requestNotMe", "answerDismiss", "newKeyPlan"]);
  });

  test("says a machine turned away after Approve may have the key, and offers a new one", async ({ page }) => {
    await asked(page);
    await answered(page, { state: "declined" });
    await expect(page.getByTestId("account-answer-title")).toHaveText("The machine was turned away");
    await expect(page.getByTestId("account-answer-body")).toContainText("it may have your account key");
    await expect(page.getByTestId("account-answer-button")).toHaveText(["Later", "Make a new key"]);
    await shootCorner(page, "answer-declined");
  });

  test("says a request that ran out after Approve may have taken the key, and offers a new one", async ({ page }) => {
    await asked(page);
    await answered(page, { state: "expired" });
    await expect(page.getByTestId("account-answer-title")).toHaveText("The request ran out");
    await expect(page.getByTestId("account-answer-body")).toContainText("it may have your account key");
    await expect(page.getByTestId("account-answer-button")).toHaveText(["Later", "Make a new key"]);
    await shootCorner(page, "answer-expired");
  });

  test("gives no time for an answer already joined when the window first saw it", async ({ page }) => {
    await open(page);
    await answered(page, { state: "joined", label: "MacBook Air" });
    await page.getByTestId("account-mark").click();
    await expect(page.getByTestId("account-answer-title")).toHaveText("MacBook Air has joined your account");
    await expect(page.getByTestId("account-answer")).toContainText("Approved on this machine");
  });

  test("the Chord account page shows the request above the waiting list", async ({ page }) => {
    await asked(page);
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("account-popover")).toHaveCount(0);
    await openAccountTab(page);
    const group = page.getByTestId("account-requests");
    await expect(group).toBeVisible();
    await expect(group).toContainText("A machine wants to join your account");
    // Right under the account card.
    const card = await box(page.getByTestId("chord-account-card"));
    const requests = await box(group);
    expect(requests.y).toBeGreaterThan(card.y + card.height);
    await expect(page.getByTestId("request-row-approve")).toBeDisabled();
    await page.getByTestId("request-row-code").pressSequentially("482913");
    await expect(page.getByTestId("request-row-approve")).toBeEnabled();
    await shoot(page, group, "page-request");
    await page.getByTestId("request-row-approve").click();
    await expect(page.getByTestId("answer-row")).toHaveAttribute("data-state", "waiting");
    expect(await accountCalls(page)).toEqual([["requestApprove", "p1", "482913"]]);
    await answered(page, { state: "joined", label: "MacBook Air" });
    await expect(page.getByTestId("answer-row-button")).toHaveText("Close");
  });
});

test.describe("the account key on the Chord account page", () => {
  const PLAN = [
    { id: "mini", label: "Mac mini", added: 1772668800, current: false, leftOut: null },
    { id: "studio", label: "Studio MacBook", added: 1772409600, current: true, leftOut: null },
    { id: "air", label: "MacBook Air", added: 1762905600, current: false, leftOut: null },
    { id: "old", label: "Old MacBook Pro", added: 1700000000, current: false, leftOut: "removed" },
    { id: "odd", label: null, added: 1700000000, current: false, leftOut: "certificate" },
    { id: "past", label: "Work laptop", added: 1700000000, current: false, leftOut: "removedUnverified" },
  ];

  async function onPage(page: Page) {
    await open(page);
    await page.evaluate(() =>
      (window as unknown as Win).__setAccountMachines([
        { id: "studio", label: "Studio MacBook", platform: "macos", version: "1.0.0", registered: 0, lastSeen: 0, current: true },
      ]),
    );
    await setKey(page, { plan: PLAN });
    await setOverview(page, { signedIn: true, ...MAJA, keys: "held", sync: { state: "running" }, lastSynced: Date.now() });
    await openAccountTab(page);
  }

  test("is hidden until the check, then shown with Copy and Hide until it hides itself", async ({ page }) => {
    await onPage(page);
    const group = page.getByTestId("account-key");
    await group.scrollIntoViewIfNeeded();
    // After the machines, at the end of the page.
    const machines = await box(page.getByTestId("chord-account-everywhere"));
    expect((await box(group)).y).toBeGreaterThan(machines.y + machines.height);
    await expect(page.getByTestId("account-key-text")).toHaveText("CHORD-····-····-····-····-····-····-····");
    await shoot(page, group, "key-hidden");
    await page.getByTestId("account-key-show").click();
    await expect(page.getByTestId("account-key-text")).toHaveText("CHORD-7KQ2-M9XD-4TPH-W3NB-R8NC-5VJY-P6GA");
    await expect(page.getByTestId("account-key-hides")).toHaveText("Hides itself in a minute.");
    await expect(page.getByTestId("account-key-copy")).toBeFocused();
    await shoot(page, group, "key-shown");
    await page.getByTestId("account-key-copy").click();
    await expect(page.getByTestId("account-key-copy")).toHaveText("Copied");
    await page.getByTestId("account-key-hide").click();
    await expect(page.getByTestId("account-key-text")).toHaveText("CHORD-····-····-····-····-····-····-····");
    // The keyboard on Hide goes back to Show, and the copy is taken back.
    await expect(page.getByTestId("account-key-show")).toBeFocused();
    await expect.poll(async () => (await accountCalls(page)).map((call) => call[0])).toEqual([
      "keyShow",
      "keyCopy",
      "keyCopyEnd",
    ]);

    // Closing the settings hides it too.
    await page.getByTestId("account-key-show").click();
    await expect(page.getByTestId("account-key-copy")).toBeVisible();
    await page.getByTestId("settings-close").click();
    await expect(page.getByTestId("settings")).toHaveCount(0);
    await openAccountTab(page);
    await expect(page.getByTestId("account-key-text")).toHaveText("CHORD-····-····-····-····-····-····-····");
  });

  test("asks for the computer's password where the system cannot: a wrong one, then the right one", async ({
    page,
  }) => {
    await onPage(page);
    await setKey(page, { password: "hunter2" });
    const group = page.getByTestId("account-key");
    const hidden = "CHORD-····-····-····-····-····-····-····";
    await page.getByTestId("account-key-show").click();

    // The ask opens in place under the key, its field taking the keyboard.
    const ask = page.getByTestId("key-ask");
    await expect(ask).toBeVisible();
    await expect(ask).toHaveText(/^Type your computer password, the one you sign in with, to show the key\./);
    await expect(page.getByTestId("key-ask-password")).toHaveAttribute("placeholder", "Your computer password");
    const field = page.getByTestId("key-ask-password");
    await expect(field).toBeFocused();
    await expect(field).toHaveAttribute("type", "password");
    await expect(page.getByTestId("key-ask-go")).toHaveText("Show");
    await expect(page.getByTestId("account-key-show")).toBeDisabled();
    const row = await box(page.getByTestId("account-key-row"));
    expect((await box(ask)).y).toBeGreaterThanOrEqual(row.y + row.height - 1);
    await shoot(page, group, "key-ask");

    await field.fill("wrong");
    await field.press("Enter");
    await expect(page.getByTestId("key-ask-wrong")).toHaveText(
      "That is not your computer password. The key stays hidden.",
    );
    await expect(page.getByTestId("account-key-text")).toHaveText(hidden);
    await expect(field).toHaveValue("");
    await expect(field).toBeFocused();
    await shoot(page, group, "key-ask-wrong");

    await field.fill("hunter2");
    await page.getByTestId("key-ask-go").click();
    await expect(page.getByTestId("account-key-text")).toHaveText("CHORD-7KQ2-M9XD-4TPH-W3NB-R8NC-5VJY-P6GA");
    await expect(ask).toHaveCount(0);
    await expect(page.getByTestId("key-ask-wrong")).toHaveCount(0);
    // Copying within the minute asks nothing more.
    await page.getByTestId("account-key-copy").click();
    await expect(page.getByTestId("account-key-copy")).toHaveText("Copied");
    await expect(ask).toHaveCount(0);
    expect(await accountCalls(page)).toEqual([["keyShow"], ["keyShow", "wrong"], ["keyShow", "hunter2"], ["keyCopy"]]);
  });

  test("keeps the key hidden when the password ask is cancelled, with the button or Escape", async ({ page }) => {
    await onPage(page);
    await setKey(page, { password: "hunter2" });
    const hidden = "CHORD-····-····-····-····-····-····-····";
    await page.getByTestId("account-key-show").click();
    await page.getByTestId("key-ask-password").fill("hunter2");
    await page.getByTestId("key-ask-cancel").click();
    await expect(page.getByTestId("key-ask")).toHaveCount(0);
    await expect(page.getByTestId("account-key-text")).toHaveText(hidden);
    await expect(page.getByTestId("account-key-show")).toBeFocused();

    // Escape closes the ask and leaves the settings open.
    await page.getByTestId("account-key-show").click();
    await expect(page.getByTestId("key-ask-password")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("key-ask")).toHaveCount(0);
    await expect(page.getByTestId("settings")).toBeVisible();
    await expect(page.getByTestId("account-key-text")).toHaveText(hidden);
    await expect(page.getByTestId("account-key-show")).toBeFocused();
    expect(await accountCalls(page)).toEqual([["keyShow"], ["keyShow"]]);
  });

  test("says what the system says while it checks, and stops asking after three wrong passwords", async ({ page }) => {
    await onPage(page);
    await setKey(page, { password: "hunter2", said: { words: "Place your finger on the reader", error: false } });
    await page.getByTestId("account-key-show").click();
    const field = page.getByTestId("key-ask-password");
    await field.fill("wrong");
    await field.press("Enter");
    await expect(page.getByTestId("key-ask-said")).toHaveText("Place your finger on the reader");
    await expect(page.getByTestId("key-ask-wrong")).toBeVisible();
    // An error the system says stands in the wrong-password line.
    await setKey(page, { said: { words: "The account is locked due to 3 failed logins.", error: true } });
    await field.fill("wrong");
    await field.press("Enter");
    await expect(page.getByTestId("key-ask-wrong")).toHaveText("The account is locked due to 3 failed logins.");
    await expect(field).toHaveValue("");
    await field.fill("wrong");
    await field.press("Enter");

    // The third ends the ask: the system refused, which is not a wrong
    // password.
    await expect(page.getByTestId("key-ask")).toHaveCount(0);
    await expect(page.getByTestId("key-ask-wrong")).toHaveCount(0);
    await expect(page.getByTestId("account-key-error")).toHaveText(
      "The key could not be shown. Too many wrong passwords. Try again later.",
    );
    await expect(page.getByTestId("account-key-text")).toHaveText("CHORD-····-····-····-····-····-····-····");
  });

  test("takes a copy that ends after the key hid off the clipboard", async ({ page }) => {
    await onPage(page);
    await setKey(page, { copyWaits: true });
    await page.getByTestId("account-key-show").click();
    await page.getByTestId("account-key-copy").click();
    await page.getByTestId("account-key-hide").click();
    await expect(page.getByTestId("account-key-text")).toHaveText("CHORD-····-····-····-····-····-····-····");
    await page.evaluate(() => (window as unknown as { __finishCopy: () => void }).__finishCopy());
    await expect.poll(async () => (await accountCalls(page)).map((call) => call[0])).toEqual([
      "keyShow",
      "keyCopy",
      "keyCopyEnd",
      "keyCopyEnd",
    ]);
    expect(await page.evaluate(() => (window as unknown as { __clipboard: string | null }).__clipboard)).toBeNull();
  });

  test("warns before a signed rotation about computers that cannot verify it", async ({ page }) => {
    await onPage(page);
    await setKey(page, { plan: PLAN.map((machine) => ({ ...machine, deviceProof: true })) });
    await page.getByTestId("new-key-make").click();
    await page.getByTestId("new-key-go").click();
    await expect(page.getByTestId("new-key-setup-warning")).toContainText("can't verify the new key");
    await expect(page.getByTestId("new-key-setup-warning")).toContainText("phone");
    await page.getByTestId("new-key-take-out").first().click();
    await page.getByTestId("new-key-take-out").first().click();
    await expect(page.getByTestId("new-key-setup-warning")).toHaveCount(0);
  });

  test("makes a new key: the ask, the machines it goes to, a list changed meanwhile, the key made", async ({ page }) => {
    await onPage(page);
    const group = page.getByTestId("account-key");
    await page.getByTestId("new-key-make").click();
    await expect(page.getByTestId("new-key-ask")).toContainText("Make a new account key?");
    await shoot(page, group, "new-key-ask");
    await page.getByTestId("new-key-go").click();

    const plan = page.getByTestId("new-key-plan");
    await expect(plan).toBeVisible();
    await expect(plan.getByTestId("new-key-setup-warning")).toHaveText("Your other computers must be set up again, and phones added again.");
    const going = page.getByTestId("new-key-machine");
    await expect(going).toHaveCount(3);
    // This machine first, and no way to take it out.
    await expect(going.nth(0)).toHaveAttribute("data-current", "true");
    await expect(going.nth(0).getByTestId("new-key-take-out")).toHaveCount(0);
    const left = page.getByTestId("new-key-left-out");
    await expect(left).toHaveCount(3);
    await expect(left.nth(0)).toContainText("Removed from your account");
    await expect(left.nth(1)).toContainText("Unnamed machine");
    await expect(left.nth(1)).toContainText("Its certificate does not verify");
    await expect(left.nth(2)).toContainText("This machine can't verify the removal");
    await expect(page.getByTestId("new-key-confirm")).toHaveText("Make the key for 3 machines");
    await plan.scrollIntoViewIfNeeded();
    await shoot(page, plan, "new-key-plan");

    await going.nth(2).getByTestId("new-key-take-out").click();
    await expect(page.getByTestId("new-key-confirm")).toHaveText("Make the key for 2 machines");
    await expect(page.getByTestId("new-key-left-out").filter({ hasText: "MacBook Air" })).toContainText(
      "Taken out, so it is removed",
    );

    // The machines changed meanwhile: the list again, said so.
    await setKey(page, { changed: PLAN.filter((machine) => machine.id !== "mini") });
    await page.getByTestId("new-key-confirm").click();
    await expect(page.getByTestId("new-key-changed")).toBeVisible();
    await expect(page.getByTestId("new-key-machine")).toHaveCount(1);
    await expect(page.getByTestId("new-key-confirm")).toHaveText("Make the key for 1 machine");
    await shoot(page, plan, "new-key-changed");

    await page.getByTestId("new-key-confirm").click();
    await expect(page.getByTestId("new-key-done")).toContainText("This is your new key.");
    await expect(page.getByTestId("account-key-text")).toHaveText("CHORD-7KQ2-M9XD-4TPH-W3NB-R8NC-5VJY-P6GA");
    await expect(page.getByTestId("account-key-save")).toBeVisible();
    await shoot(page, group, "new-key-done");
    await page.getByTestId("account-key-save").click();
    await expect(page.getByTestId("account-key-save")).toHaveText("Saved");
    await page.getByTestId("new-key-saved").click();
    await expect(page.getByTestId("new-key-done")).toHaveCount(0);
    await expect(page.getByTestId("account-key-text")).toHaveText("CHORD-····-····-····-····-····-····-····");
    expect(await accountCalls(page)).toEqual([
      ["newKeyPlan"],
      ["newKeyMake", ["air"]],
      ["newKeyMake", ["air"]],
      ["keyShow"],
      ["keySave", false],
      ["keyKept"],
    ]);
  });
});
