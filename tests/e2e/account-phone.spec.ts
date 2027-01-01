import { projectPicker } from "./machineFixtures";
import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

// Adding a phone to the Chord account from the settings, against the fake
// core's account: the code, the phone that asks, how it ended, and where
// phones are listed and where they are not. `__phone` plays the phone.

const NOW = Math.floor(Date.now() / 1000);

const HERE = { id: "here", label: "Studio MacBook", platform: "macos", version: "1.0.0", registered: 0, lastSeen: NOW, current: true, addedBy: null };
const MINI = { id: "mini", label: "Mac mini", platform: "macos", version: "1.0.0", registered: 0, lastSeen: NOW, current: false, addedBy: null };
const PIXEL = { id: "pixel", label: "Pixel 9", platform: "android", version: "1.0.0", registered: 0, lastSeen: NOW, current: false, addedBy: "mini" };

type Told = Window & {
  __setAccountOverview: (overview: unknown) => void;
  __setAccountMachines: (machines: unknown) => void;
  __setAccountKey: (fields: unknown) => void;
  __phone: (fields: unknown) => void;
  __noPhones: (none: boolean) => void;
  __accountCalls: unknown[][];
};

/** Your machines with the steps for a phone open. */
async function open(page: Page, machines?: unknown[], relay?: unknown) {
  await openTab(page, machines, relay);
  await page.getByTestId("add-device").click();
  await page.getByTestId("add-phone").click();
  await expect(page.getByTestId("phone-start")).toBeVisible();
}

async function openTab(
  page: Page,
  machines: unknown[] = [HERE, MINI],
  relay: unknown = { relay: { state: "connected" }, machines: [] },
) {
  await installFakeCore(page, { open: [PROJECT] });
  await page.addInitScript((read) => localStorage.setItem("fake.relay", JSON.stringify(read)), relay);
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await setMachines(page, machines);
  await page.evaluate(() =>
    (window as unknown as Told).__setAccountOverview({
      signedIn: true,
      login: "maja-lind",
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now() - 120_000,
    }),
  );
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-machines").click();
}

const setMachines = (page: Page, machines: unknown[]) =>
  page.evaluate((machines) => (window as unknown as Told).__setAccountMachines(machines), machines);

const phone = (page: Page, fields: Record<string, unknown>) =>
  page.evaluate((fields) => (window as unknown as Told).__phone(fields), fields);

const calls = (page: Page) => page.evaluate(() => (window as unknown as Told).__accountCalls);

/** A phone used the code. */
const asks = (page: Page) =>
  phone(page, {
    status: "request",
    code: null,
    qr: null,
    name: "Pixel 9",
    platform: "android",
    version: "1.0.0",
    asked: Math.floor(Date.now() / 1000),
  });

test.describe("adding a phone", () => {
  test("shows a code to scan or type with the time it has left, until Hide", async ({ page }) => {
    await open(page);
    await page.getByTestId("phone-start").click();
    await expect(page.getByTestId("phone-short")).toHaveText("HX4F 9KQ2");
    await expect(page.getByTestId("phone-left")).toHaveText(/^(5:00|4:5\d) left$/);
    const qr = page.getByTestId("phone-qr");
    const box = (await qr.boundingBox())!;
    expect(box.width).toBeGreaterThanOrEqual(160);
    expect(box.height).toBe(box.width);
    // Dark on white in every theme, as a scanner needs it.
    expect(await qr.evaluate((svg) => [getComputedStyle(svg).backgroundColor, getComputedStyle(svg).fill])).toEqual([
      "rgb(255, 255, 255)",
      "rgb(0, 0, 0)",
    ]);
    await page.getByTestId("phone-hide").click();
    await expect(page.getByTestId("phone-code")).toHaveCount(0);
    await expect(page.getByTestId("phone-start")).toHaveText("Show code");
    expect(await calls(page)).toEqual([["phoneStart"], ["phoneCancel", "pair-1"]]);
  });

  test("brings the new code into view", async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 560 });
    await open(page);
    await page.getByTestId("phone-start").click();
    await expect(page.getByTestId("phone-code")).toBeInViewport({ ratio: 0.99 });
  });

  test("the account tab and popover give no digits to copy", async ({ page }) => {
    await open(page);
    await page.getByTestId("phone-start").click();
    await asks(page);
    await page.getByTestId("settings-tab-chordAccount").click();
    await expect(page.getByTestId("phone-digits")).toHaveValue("");
    await expect(page.getByTestId("phone-add")).toBeDisabled();
    await page.keyboard.press("Escape");
    await page.getByTestId("account-mark").click();
    const popover = page.getByTestId("account-popover");
    await expect(popover).toContainText("type the six digits shown on your phone");
    await expect(popover).not.toContainText(/\d{3} ?\d{3}/);
  });

  test("one wrong entry ends the request and explains how to start again", async ({ page }) => {
    await open(page);
    await page.getByTestId("phone-start").click();
    await asks(page);
    const field = page.getByTestId("phone-digits");
    await expect(field).toHaveValue("");
    await expect(page.locator("body")).not.toContainText("482 913");
    await field.fill("12345");
    await expect(page.getByTestId("phone-add")).toBeDisabled();
    await field.fill("123456");
    await expect(field).toHaveValue("123 456");
    await expect(page.getByTestId("phone-add")).toBeEnabled();
    await field.press("Enter");
    await expect(field).toHaveCount(0);
    await expect(page.getByTestId("phone-said")).toContainText("The digits did not match. Nothing was shared. Try again with a new code. If the phone asks whether it was added, choose No.");
  });

  test("adds the phone that asks, then lists and counts it", async ({ page }) => {
    await open(page);
    await page.getByTestId("phone-start").click();
    await expect(page.getByTestId("phone-code")).toBeVisible();
    await asks(page);
    await expect(page.getByTestId("phone-code")).toHaveCount(0);
    await expect(page.getByTestId("phone-request-line")).toHaveText("Pixel 9 · Android · sent its key just now");
    await expect(page.getByTestId("phone-digits")).toHaveValue("");
    await expect(page.getByTestId("account-mark-words")).toHaveText("A phone asks to join");
    await page.getByTestId("phone-digits").fill("482913");
    await page.getByTestId("phone-add").click();
    await expect(page.getByTestId("phone-said")).toContainText("Adding Pixel 9");

    await setMachines(page, [HERE, MINI, PIXEL]);
    await phone(page, { status: "added", device: "pixel" });
    await expect(page.getByTestId("phone-said")).toContainText("Pixel 9 is in your account");
    await expect(page.getByTestId("settings-heading")).toHaveText("Your machines");

    // This machine is closed to the others, and stays so unless asked.
    await expect(page.getByTestId("host-open-ask")).toContainText("The phone can open this machine once you let it.");
    await page.getByTestId("host-open-cancel").click();
    await expect(page.getByTestId("phone-said")).toHaveCount(0);
    await expect(page.getByTestId("machines-count")).toHaveText("2 machines, 1 phone");
    await expect(page.getByTestId("machine-row").last()).toContainText("Pixel 9");
  });

  test("leaves it asking when the check of who is there is cancelled", async ({ page }) => {
    await open(page);
    await page.getByTestId("phone-start").click();
    await asks(page);
    await page.evaluate(() => (window as unknown as Told).__setAccountKey({ passes: false }));
    await page.getByTestId("phone-digits").fill("482913");
    await page.getByTestId("phone-add").click();
    await expect(page.getByTestId("phone-add")).toBeEnabled();
    await expect(page.getByTestId("phone-digits")).toBeVisible();
    await expect(page.getByTestId("phone-error")).toHaveCount(0);
  });

  test("asks for the computer's password where the system cannot", async ({ page }) => {
    await open(page);
    await page.evaluate(() => (window as unknown as Told).__setAccountKey({ password: "right" }));
    await page.getByTestId("phone-start").click();
    await asks(page);
    await page.getByTestId("phone-digits").fill("482913");
    await page.getByTestId("phone-add").click();
    await page.keyboard.type("wrong");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("phone-error")).toHaveText("That is not your computer password. The phone was not added.");
    await page.keyboard.type("right");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("phone-said")).toContainText("Adding Pixel 9");
  });

  test("turns it away with Not me", async ({ page }) => {
    await open(page);
    await page.getByTestId("phone-start").click();
    await asks(page);
    await page.getByTestId("phone-not-me").click();
    await expect(page.getByTestId("phone-said")).toContainText("The phone was turned away");
    await page.getByTestId("phone-said-button").click();
    await expect(page.getByTestId("phone-start")).toBeVisible();
  });

  test("says at Your machines that a phone asks while another tab is open, and a click goes to it", async ({ page }) => {
    await open(page);
    await page.getByTestId("phone-start").click();
    await page.getByTestId("settings-tab-appearance").click();
    await asks(page);
    await expect(page.getByTestId("settings-tab-joining")).toHaveText("A phone asks to join");
    await expect(page.getByTestId("settings-heading")).toHaveText("Appearance");
    await page.getByTestId("settings-tab-machines").click();
    await expect(page.getByTestId("phone-digits")).toBeInViewport();
    await expect(page.getByTestId("settings-tab-joining")).toHaveCount(0);
  });

  test("says when a code ran out, and makes another", async ({ page }) => {
    await open(page);
    await page.getByTestId("phone-start").click();
    await expect(page.getByTestId("phone-code")).toBeVisible();
    await phone(page, { status: "expired", code: null, qr: null });
    await expect(page.getByTestId("phone-step-code")).toContainText("The code ran out before a phone used it.");
    await expect(page.getByTestId("phone-start")).toHaveText("New code");
    await page.getByTestId("phone-start").click();
    await expect(page.getByTestId("phone-code")).toBeVisible();
  });

  test("says when the account's service takes no phones", async ({ page }) => {
    await open(page);
    await page.evaluate(() => (window as unknown as Told).__noPhones(true));
    await page.getByTestId("phone-start").click();
    await expect(page.getByTestId("phone-step-code")).toContainText("Phones cannot be added yet.");
  });

  test("offers a new key for a phone that did not finish", async ({ page }) => {
    await open(page);
    await page.getByTestId("phone-start").click();
    await asks(page);
    await page.getByTestId("phone-digits").fill("482913");
    await page.getByTestId("phone-add").click();
    await phone(page, { status: "unfinished", suggestNewKey: true });
    await page.locator('[data-testid="phone-said-button"][data-button="makeNewKey"]').click();
    await expect(page.getByTestId("new-key-plan")).toBeVisible();
    await expect(page.getByTestId("phone-said")).toHaveCount(0);
  });

  test("fits at 800 wide", async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 700 });
    await open(page);
    await page.getByTestId("phone-start").click();
    const fits = () =>
      page.getByTestId("settings").evaluate((group) => group.scrollWidth <= group.clientWidth);
    await expect(page.getByTestId("phone-code")).toBeVisible();
    expect(await fits()).toBe(true);
    await asks(page);
    await expect(page.getByTestId("phone-add")).toBeVisible();
    expect(await fits()).toBe(true);
  });
});

test.describe("the account's phones", () => {
  test("are offered with the machine that added them when it is removed", async ({ page }) => {
    await open(page, [HERE, MINI, PIXEL]);
    await page.locator('[data-testid="machine-row"][data-machine="mini"]').getByTestId("machine-remove").click();
    const offer = page.getByTestId("machine-remove-phone");
    await expect(offer).toContainText("Added by Mac mini");
    await expect(offer.getByRole("checkbox")).not.toBeChecked();
    await offer.getByRole("checkbox").check();
    await page.getByTestId("machine-remove-confirm").click();
    await expect(page.getByTestId("machine-row")).toHaveCount(0);
    expect(await calls(page)).toEqual([
      ["machineRemove", "mini"],
      ["machineRemove", "pixel"],
    ]);
  });

  test("appear in Your machines but stay out of the project picker", async ({ page }) => {
    const listed = (id: string, name: string, platform: string, state: string) => ({
      device: id, machine: `m-${id}`, name, platform, state, choosable: state === "online", chordVersion: "1.0.0", lastSeen: NOW,
    });
    await open(page, [HERE, MINI, PIXEL], {
      relay: { state: "connected" },
      machines: [listed("mini", "Mac mini", "macos", "online"), listed("pixel", "Pixel 9", "android", "closed")],
    });
    await page.getByTestId("settings-tab-machines").click();
    const tab = page.getByTestId("settings-machines");
    await expect(tab).toContainText("Mac mini");
    await expect(tab).toContainText("Pixel 9");
    await page.keyboard.press("Escape");
    await projectPicker(page);
    await expect(page.getByTestId("relay-machine")).toHaveCount(1);
    await expect(page.getByTestId("relay-machine")).toContainText("Mac mini");
  });
});

test("a phone can be renamed while the relay is off", async ({ page }) => {
  await openTab(page, [HERE, PIXEL], { relay: { state: "off" }, machines: [] });
  const row = page.locator('[data-testid="machine-row"][data-device="pixel"]');
  await row.getByTestId("machine-row-rename").click();
  const field = row.getByTestId("machine-name-field");
  await field.fill("Pocket");
  await field.press("Enter");
  await expect(row).toContainText("Pocket");
  await expect(row.getByTestId("machine-remove")).toBeVisible();
  await expect(row.getByTestId("machine-update")).toHaveCount(0);
});
