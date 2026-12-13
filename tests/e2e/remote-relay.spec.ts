import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, remoteCalls } from "./fake";

/**
 * The account's machines the relay reaches, in the "Open a project on
 * another machine" dialog. The fake core lists what a test puts in
 * `fake.relay`; with nothing there the relay is off for the account, as
 * it is in production.
 */

const NOW = Math.floor(Date.now() / 1000);

const LISTED = {
  relay: { state: "connected" },
  machines: [
    { device: "d-lab", machine: "m-lab", name: "lab", platform: "linux", state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: NOW },
    { device: "d-build", machine: "m-build", name: "buildbox", platform: "linux", state: "update", choosable: false, chordVersion: "0.9.0", lastSeen: NOW },
    { device: "d-nuc", machine: "m-nuc", name: "nuc", platform: "linux", state: "offline", choosable: false, chordVersion: "1.0.0", lastSeen: NOW - 3 * 86400 },
    { device: "d-mbp", machine: null, name: "MacBook Pro", platform: "macos", state: "closed", choosable: false, chordVersion: "1.0.0", lastSeen: NOW },
  ],
};

async function open(page: Page, relay: unknown) {
  await installFakeCore(page, { open: [] });
  if (relay !== null) {
    await page.addInitScript((read) => localStorage.setItem("fake.relay", JSON.stringify(read)), relay);
  }
  await page.goto("/");
  await page.getByTestId("sessions-menu").click();
  await page.getByTestId("open-remote").click();
  await expect(page.getByTestId("remote")).toBeVisible();
}

test.describe("opening one of the account's machines", () => {
  test("lists none while the relay is off, and the ssh ways stay", async ({ page }) => {
    await open(page, null);
    await expect(page.getByTestId("remote").locator("h2")).toHaveText("Open a project on another machine");
    await expect(page.getByTestId("relay-machines")).toHaveCount(0);
    await expect(page.getByTestId("remote-token")).toBeFocused();
    // Opening the dialog asks the account again who is there.
    await expect.poll(() => page.evaluate(() => (window as unknown as { __relayLooks?: number }).__relayLooks)).toBe(1);
  });

  test("lists the machines, greying the ones it cannot open", async ({ page }) => {
    await open(page, LISTED);
    const rows = page.getByTestId("relay-machine");
    await expect(rows).toHaveCount(4);
    await expect(rows.nth(0)).toContainText("lab");
    await expect(rows.nth(0)).toContainText("Linux");
    await expect(rows.nth(0)).toContainText("Online");
    await expect(rows.nth(0)).toBeFocused();
    await expect(rows.nth(0)).toBeEnabled();
    // The row Enter opens is lit from the moment the dialog opens.
    const background = (n: number) => rows.nth(n).evaluate((row) => getComputedStyle(row).backgroundColor);
    expect(await background(0)).not.toBe(await background(1));
    await expect(rows.nth(1)).toContainText("Needs an update");
    await expect(rows.nth(2)).toContainText("Offline, last seen 3 days ago");
    await expect(rows.nth(3)).toContainText("MacBook Pro");
    await expect(rows.nth(3)).toContainText("Mac");
    await expect(rows.nth(3)).toContainText("Doesn't let others open it");
    for (const n of [1, 2, 3]) await expect(rows.nth(n)).toBeDisabled();
  });

  test("lists what arrives once the relay comes on", async ({ page }) => {
    await open(page, null);
    await expect(page.getByTestId("relay-machines")).toHaveCount(0);
    await page.evaluate((read) => (window as unknown as { __setRelay: (r: unknown) => void }).__setRelay(read), LISTED);
    await expect(page.getByTestId("relay-machine")).toHaveCount(4);
  });

  test("opens a folder on the picked machine, its project named by the machine", async ({ page }) => {
    await open(page, LISTED);
    await page.getByTestId("relay-machine").filter({ hasText: "lab" }).click();
    await expect(page.getByTestId("remote").locator("h2")).toHaveText("On lab");
    await expect(page.getByTestId("remote-path")).toHaveText("/home/ada");
    await page.getByTestId("remote-dir").filter({ hasText: "dev" }).click();
    await page.getByTestId("remote-dir").filter({ hasText: "demo" }).click();
    await page.getByTestId("remote-open").click();

    await expect(page.getByTestId("remote")).toHaveCount(0);
    await expect(page.getByTestId("project-host")).toHaveText("lab");
    expect(await remoteCalls(page)).toContain("relay open d-lab");
    const stored = await page.evaluate(() => localStorage.getItem("chord.workspace"));
    expect(stored).toContain("chord://m-lab/home/ada/dev/demo");
  });
});
