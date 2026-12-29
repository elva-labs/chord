import { projectPicker } from "./machineFixtures";
import { expect, test, type Page } from "@playwright/test";
import { dropped, installFakeCore, remoteCalls, startNew, tellRemote } from "./fake";

/**
 * The account's machines the relay reaches, in the "Project on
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
    { device: "d-studio", machine: "m-studio", name: "studio", platform: "macos", state: "asleep", choosable: false, chordVersion: "1.0.0", lastSeen: NOW - 40 * 60 },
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
  await projectPicker(page);
  await expect(page.getByTestId("remote")).toBeVisible();
}

test.describe("opening one of the account's machines", () => {
  test("says why it lists none while the relay is off", async ({ page }) => {
    await open(page, null);
    await expect(page.getByTestId("remote").locator("h2")).toHaveText("Project on another machine");
    await expect(page.getByTestId("relay-machines")).toHaveCount(0);
    await expect(page.getByTestId("remote-none")).toHaveText("Opening machines through the account is not on for your account yet.");
    await expect(page.getByTestId("remote")).toBeFocused();
    // Opening the dialog asks the account again who is there.
    await expect.poll(() => page.evaluate(() => (window as unknown as { __relayLooks?: number }).__relayLooks)).toBe(1);
  });

  test("points at the Chord account where this app is signed out", async ({ page }) => {
    await open(page, { relay: { state: "signed_out" }, machines: [] });
    await expect(page.getByTestId("remote-none")).toHaveText(
      "Sign in to your Chord account here to open your other machines through it.",
    );
    await expect(page.getByTestId("remote-account")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("remote")).toHaveCount(0);
    await expect(page.getByTestId("settings-heading")).toHaveText("Chord account");
  });

  test("says how to sign another machine in where the account has no other", async ({ page }) => {
    await open(page, { relay: { state: "connected" }, machines: [] });
    await expect(page.getByTestId("remote-none")).toContainText("No other machine is signed in to your Chord account.");
    await expect(page.getByTestId("add-server-command").locator("code")).toHaveText(
      "curl -fsSL https://raw.githubusercontent.com/elva-labs/chord/main/scripts/install-remote.sh | CHORD_VERSION=v1.0.0-test sh && ~/.chord/bin/chord-remote sign-in",
    );
    await expect(page.getByTestId("remote-account")).toHaveCount(0);
  });

  test("lists the machines, greying the ones it cannot open", async ({ page }) => {
    await open(page, LISTED);
    const rows = page.getByTestId("relay-machine");
    await expect(rows).toHaveCount(5);
    await expect(rows.nth(0)).toContainText("lab");
    await expect(rows.nth(0)).toContainText("Linux");
    await expect(rows.nth(0)).toContainText("Online");
    await expect(rows.nth(0)).toBeFocused();
    await expect(rows.nth(0)).toBeEnabled();
    // The row Enter opens is lit from the moment the dialog opens.
    const background = (n: number) => rows.nth(n).evaluate((row) => getComputedStyle(row).backgroundColor);
    expect(await background(0)).not.toBe(await background(1));
    await expect(rows.nth(1)).toContainText("Needs an update");
    await expect(rows.nth(2)).toContainText("Asleep, last seen 40 min ago");
    await expect(rows.nth(3)).toContainText("Offline, last seen 3 days ago");
    await expect(rows.nth(4)).toContainText("MacBook Pro");
    await expect(rows.nth(4)).toContainText("Mac");
    await expect(rows.nth(4)).toContainText("Doesn't let others open it");
    for (const n of [1, 2, 3, 4]) await expect(rows.nth(n)).toBeDisabled();
  });

  test("lists what arrives once the relay comes on", async ({ page }) => {
    await open(page, null);
    await expect(page.getByTestId("relay-machines")).toHaveCount(0);
    await page.evaluate((read) => (window as unknown as { __setRelay: (r: unknown) => void }).__setRelay(read), LISTED);
    await expect(page.getByTestId("relay-machine")).toHaveCount(5);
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

test.describe("a project on one of the account's machines out of reach", () => {
  const STUDIO = "chord://m-studio";
  const NOTES = `${STUDIO}/home/ada/notes`;
  const studio = (over: Record<string, unknown>) => ({
    relay: { state: "connected" },
    machines: [
      { device: "d-studio", machine: "m-studio", name: "studio", platform: "macos", state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: NOW, ...over },
    ],
  });

  async function onStudio(page: Page, relay: unknown) {
    await installFakeCore(page, { open: [NOTES] });
    await page.addInitScript((read) => localStorage.setItem("fake.relay", JSON.stringify(read)), relay);
    await page.goto("/");
    await expect(page.getByTestId("project-host")).toHaveText("studio");
    await page.getByTestId("new-session").click();
    await startNew(page);
    await expect(page.getByTestId("session-row")).toHaveCount(1);
  }

  const setRelay = (page: Page, read: unknown) =>
    page.evaluate((r) => (window as unknown as { __setRelay: (r: unknown) => void }).__setRelay(r), read);

  test("says it is asleep under the project at once, with Try now", async ({ page }) => {
    await onStudio(page, studio({ state: "asleep", choosable: false, lastSeen: NOW - 60 }));
    await tellRemote(page, dropped(STUDIO, { trying: false }));
    const line = page.getByTestId("reach-line");
    await expect(line).toBeVisible();
    await expect(line).toContainText("studio is asleep. Its sessions wait there and come back when it wakes.");
    await expect(page.getByTestId("reach-status")).toHaveText(/^Last seen /);
    await expect(page.getByTestId("session-row").getByTestId("session-off")).toHaveText("Asleep");
    // It sits right under its project's row.
    const head = await page.locator(`[data-row="project:${NOTES}"]`).boundingBox();
    const under = await line.boundingBox();
    expect(under!.y).toBeGreaterThanOrEqual(head!.y + head!.height - 1);
    expect(under!.y).toBeLessThan(head!.y + head!.height + 12);

    await page.getByTestId("reach-action").click();
    expect(await remoteCalls(page)).toContain(`retry ${STUDIO}`);

    // Once it wakes and the relay lists it there, it is tried as any is.
    await setRelay(page, studio({}));
    await tellRemote(page, { host: STUDIO, state: "connected", resumed: true, ended: [] });
    await expect(line).toHaveCount(0);
    await expect(page.getByTestId("session-row").getByTestId("session-off")).toHaveCount(0);
  });

  test("says offline, and not open, each in its own words", async ({ page }) => {
    await onStudio(page, studio({ state: "offline", choosable: false, lastSeen: NOW - 3 * 86400 }));
    await tellRemote(page, dropped(STUDIO, { trying: false }));
    await expect(page.getByTestId("reach-line")).toContainText("studio is offline.");
    await expect(page.getByTestId("reach-status")).toHaveText("Last seen 3 days ago");
    await expect(page.getByTestId("session-row").getByTestId("session-off")).toHaveText("Offline");

    await setRelay(page, studio({ state: "closed", choosable: false }));
    await expect(page.getByTestId("reach-line")).toContainText("studio doesn't let other machines open it.");
    await expect(page.getByTestId("reach-status")).toHaveCount(0);
    await expect(page.getByTestId("session-row").getByTestId("session-off")).toHaveText("Not open");
  });

  test("puts the offline line away until the machine has been online again", async ({ page }) => {
    await onStudio(page, studio({ state: "offline", choosable: false, lastSeen: NOW - 3 * 86400 }));
    await tellRemote(page, dropped(STUDIO, { trying: false }));
    const line = page.getByTestId("reach-line");
    const close = line.getByRole("button", { name: "Close" });
    await expect(close).toBeVisible();
    // The close sits in the card's top corner, clear of the words and
    // above Try now.
    const card = (await line.boundingBox())!;
    const x = (await close.boundingBox())!;
    const act = (await page.getByTestId("reach-action").boundingBox())!;
    expect(x.x + x.width).toBeLessThanOrEqual(card.x + card.width);
    expect(x.y).toBeGreaterThanOrEqual(card.y);
    expect(x.y + x.height).toBeLessThanOrEqual(act.y);
    const words = await line.locator(".reach-text").evaluate((p) => {
      const range = document.createRange();
      range.selectNodeContents(p);
      return Math.max(...[...range.getClientRects()].map((r) => r.right));
    });
    expect(words).toBeLessThanOrEqual(x.x);

    await close.click();
    await expect(line).toHaveCount(0);
    // The project, its session and the machine's chip stay as they are.
    await expect(page.getByTestId("project-host")).toHaveText("studio");
    await expect(page.getByTestId("session-row").getByTestId("session-off")).toHaveText("Offline");

    // It stays away across a restart.
    await page.reload();
    await expect(page.getByTestId("session-row").getByTestId("session-off")).toHaveText("Offline");
    await expect(line).toHaveCount(0);

    // Online again, then offline again: the line is back.
    await setRelay(page, studio({}));
    await tellRemote(page, { host: STUDIO, state: "connected", resumed: true, ended: [] });
    await expect(page.getByTestId("session-row").getByTestId("session-off")).toHaveCount(0);
    await setRelay(page, studio({ state: "offline", choosable: false, lastSeen: NOW }));
    await tellRemote(page, dropped(STUDIO, { trying: false }));
    await expect(line).toContainText("studio is offline.");
    await expect(close).toBeVisible();
  });

  test("puts the asleep line away too, and not one that asks for something", async ({ page }) => {
    await onStudio(page, studio({ state: "asleep", choosable: false, lastSeen: NOW - 60 }));
    await tellRemote(page, dropped(STUDIO, { trying: false }));
    const line = page.getByTestId("reach-line");
    // From the keyboard, Delete on the line puts it away as its × does.
    await page.getByTestId("session-row").click();
    await page.locator(".nav").focus();
    await page.keyboard.press("ArrowUp");
    await expect(line).toHaveClass(/cursor/);
    await page.keyboard.press("Delete");
    await expect(line).toHaveCount(0);
    await expect(page.getByTestId("session-row")).toHaveCount(1);
    await setRelay(page, studio({ state: "closed", choosable: false }));
    await expect(line).toContainText("studio doesn't let other machines open it.");
    await expect(line.getByRole("button", { name: "Close" })).toHaveCount(0);
  });

  test("with the relay off, points at Settings › Your machines", async ({ page }) => {
    await onStudio(page, studio({}));
    await setRelay(page, { relay: { state: "off" }, machines: [] });
    await tellRemote(page, dropped(STUDIO, { trying: false }));
    await expect(page.getByTestId("reach-line")).toContainText("Opening machines through your Chord account is off");
    await expect(page.getByTestId("session-row").getByTestId("session-off")).toHaveText("Relay off");
    await page.getByTestId("reach-action").click();
    await expect(page.getByTestId("settings")).toBeVisible();
    expect(await remoteCalls(page)).not.toContain(`retry ${STUDIO}`);
  });
});

test("an unheard machine is looking and then offline without refusal advice", async ({ page }) => {
  const machine = { ...LISTED.machines[0], machine: null, state: "offline", choosable: false, looking: true };
  await open(page, { relay: LISTED.relay, machines: [machine] });
  const row = page.getByTestId("relay-machine");
  await expect(row).toBeVisible();
  await expect(row).toContainText("Looking for this machine");
  await expect(row).toBeDisabled();
  await page.evaluate((read) => (window as unknown as { __setRelay: (r: unknown) => void }).__setRelay(read),
    { relay: LISTED.relay, machines: [{ ...machine, looking: false }] });
  await expect(row).toContainText("Offline");
  await expect(row).not.toContainText("Doesn't let");
});
