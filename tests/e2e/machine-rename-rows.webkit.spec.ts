import { expect, test, type Page } from "@playwright/test";
import { PROJECT, NO_WORKFLOW, installFakeCore } from "./fake";

/**
 * A machine's name field in Settings › Machines while the list changes
 * under it, in Chromium and in WebKit, the app's own webview on macOS: a
 * row that moves, as rows do when a machine comes online or goes to sleep,
 * keeps its field open with what is typed, and a row that leaves the list
 * closes its field without sending, closed still when the row comes back.
 */

const NOW = Math.floor(Date.now() / 1000);

type Row = { device: string; machine: string; name: string; state: string };

const row = (device: string, name: string, state = "online"): Row => ({
  device,
  machine: `m-${device}`,
  name,
  state,
});

function relayOf(rows: Row[], state = "connected") {
  return {
    relay: { state },
    machines: rows.map((r) => ({
      ...r,
      platform: "linux",
      choosable: r.state === "online",
      chordVersion: "1.0.0",
      lastSeen: NOW,
    })),
  };
}

const three = [row("d-attic", "Attic box"), row("d-home", "Home MacBook"), row("d-lab", "Lab box")];

async function setRelay(page: Page, read: unknown) {
  await page.evaluate((read) => (window as unknown as { __setRelay: (r: unknown) => void }).__setRelay(read), read);
}

async function machinesPage(page: Page) {
  await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
  await page.addInitScript((read) => localStorage.setItem("fake.relay", JSON.stringify(read)), relayOf(three));
  await page.goto("/");
  await page.waitForFunction(() => "__setRelay" in window && "__setAccountOverview" in window);
  await page.evaluate(() =>
    (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview({
      signedIn: true,
      login: "ada",
      keys: "held",
      sync: { state: "running" },
      machineName: "Ada's MacBook Pro",
    }),
  );
  await setRelay(page, relayOf(three));
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-machines").click();
}

const machineRow = (page: Page, device: string) => page.locator(`[data-testid='machine-row'][data-device='${device}']`);

const calls = (page: Page) =>
  page.evaluate(() =>
    (window as unknown as { __accountCalls: unknown[][] }).__accountCalls.filter((call) => call[0] === "machineRename"),
  );

test("a row that moves while its name is typed keeps the field open, and sends nothing until Return", async ({ page }) => {
  await machinesPage(page);
  const devices = ["d-attic", "d-home", "d-lab"];
  for (const device of devices) {
    await machineRow(page, device).getByTestId("machine-row-rename").click();
    const field = machineRow(page, device).getByTestId("machine-name-field");
    await expect(field).toBeFocused();
    await page.keyboard.type("Hal");
    // The machines come in the other order, as when one goes to sleep.
    await setRelay(page, relayOf([...three].reverse()));
    await expect(page.getByTestId("machine-row").first()).toHaveAttribute("data-device", "d-lab");
    await expect(field).toBeFocused();
    await page.keyboard.type("lway");
    await expect(field).toHaveValue("Hallway");
    await setRelay(page, relayOf(three));
    await expect(page.getByTestId("machine-row").first()).toHaveAttribute("data-device", "d-attic");
    await expect(field).toBeFocused();
    expect(await calls(page)).toEqual([]);
    await page.keyboard.press("Escape");
    await expect(field).toHaveCount(0);
  }
  expect(await calls(page)).toEqual([]);

  await machineRow(page, "d-lab").getByTestId("machine-row-rename").click();
  await page.keyboard.type("Hal");
  await setRelay(page, relayOf([...three].reverse()));
  await page.keyboard.type("lway");
  await page.keyboard.press("Enter");
  await expect.poll(() => calls(page)).toEqual([["machineRename", "Hallway", "d-lab"]]);
});

test("a row that leaves the list while its name is typed closes its field, closed when it comes back", async ({ page }) => {
  await machinesPage(page);
  const lab = machineRow(page, "d-lab");
  await lab.getByTestId("machine-row-rename").click();
  await page.keyboard.type("Lab b");
  await setRelay(page, relayOf(three.filter((r) => r.device !== "d-lab")));
  await expect(lab).toHaveCount(0);
  await setRelay(page, relayOf(three));
  await expect(lab.locator(".nm")).toHaveText("Lab box");
  await expect(lab.getByTestId("machine-name-field")).toHaveCount(0);

  await lab.getByTestId("machine-row-rename").click();
  await page.keyboard.type("Lab b");
  await setRelay(page, relayOf([], "connecting"));
  await expect(lab).toHaveCount(0);
  await setRelay(page, relayOf(three));
  await expect(lab.getByTestId("machine-name-field")).toHaveCount(0);
  expect(await calls(page)).toEqual([]);
});
