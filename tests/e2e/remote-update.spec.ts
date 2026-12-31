import { projectPicker } from "./machineFixtures";
import { expect, test, type Page } from "@playwright/test";
import { dropped, installFakeCore, remoteCalls, startNew, tellDaemon, tellRemote } from "./fake";

// A machine whose Chord is not the build this app is: a newer one waiting
// there while the daemon runs sessions, a daemon too old for this app or
// newer than it. The window says so once for the machine in a toast, keeps
// it in Settings, marks the rows of a machine it cannot use, and restarts
// the machine on the newer build when asked, taking its conversations up
// again after.

const HOST = "chord://lab";
const PROJECT = `${HOST}/home/ada/dev/demo`;

/** An integrated session in the remote project, on screen, with a
    message sent. */
async function conversation(page: Page, extra: Parameters<typeof installFakeCore>[1] = {}) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] }, ...extra });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await page.getByTestId("composer-input").fill("Run the suite");
  await page.keyboard.press("Enter");
}

/** The account lists the machine with this Chord on it. */
async function listed(page: Page, chordVersion: string, state: "online" | "update" = "online") {
  await page.evaluate(
    ([version, at]) =>
      (window as unknown as { __setRelay: (read: unknown) => void }).__setRelay({
        relay: { state: "connected" },
        machines: [
          { device: "d-lab", machine: "lab", name: "lab", platform: "linux", state: at, choosable: at === "online", chordVersion: version, lastSeen: 0 },
        ],
      }),
    [chordVersion, state] as const,
  );
}

/** What the machine was asked to do. The window also reads its list of
    sessions for the questions of the one on screen. */
const asked = async (page: Page) =>
  (await remoteCalls(page)).filter(call => !call.startsWith("sessions_held "));

const toast = (page: Page) => page.getByTestId("machine-toast");

test.describe("an update waiting on a machine", () => {
  test("shows once in a toast at the window's top right, and Later puts it away until what it says changes", async ({
    page,
  }) => {
    await conversation(page);
    await tellDaemon(page, { host: HOST, version: "0.9.3", waiting: "0.9.4" });
    await expect(toast(page)).toBeVisible();
    await expect(toast(page)).toContainText("Update waiting on lab");
    await expect(toast(page)).toContainText(
      "Chord 0.9.4 is there. 1 session in demo runs on 0.9.3 until it ends, then it updates by itself.",
    );
    // Over the top right, under the panes' heads, clear of the window's
    // edge.
    const box = (await toast(page).boundingBox())!;
    const view = page.viewportSize()!;
    expect(box.x + box.width).toBeGreaterThan(view.width - 40);
    expect(box.x + box.width).toBeLessThanOrEqual(view.width);
    expect(box.y).toBeGreaterThan(30);
    expect(box.y).toBeLessThan(80);
    // The sessions work as before: nothing marks the rows.
    await expect(page.getByTestId("session-off")).toHaveCount(0);

    await page.getByTestId("machine-toast-later").click();
    await expect(toast(page)).toHaveCount(0);
    // A reconnect hears the same again, and the toast stays away.
    await tellRemote(page, dropped(HOST));
    await tellDaemon(page, { host: HOST, version: "0.9.3", waiting: "0.9.4" });
    await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [] });
    await expect(page.getByTestId("pane-off")).toHaveCount(0);
    await expect(toast(page)).toHaveCount(0);
    // A still newer build brings it back.
    await tellDaemon(page, { host: HOST, version: "0.9.3", waiting: "0.9.5" });
    await expect(toast(page)).toContainText("Chord 0.9.5 is there.");
  });

  test("goes by itself once the update went in", async ({ page }) => {
    await conversation(page);
    await tellDaemon(page, { host: HOST, version: "0.9.3", waiting: "0.9.4" });
    await expect(toast(page)).toBeVisible();
    await tellDaemon(page, { host: HOST, version: "0.9.4" });
    await expect(toast(page)).toHaveCount(0);
  });

  test("In Settings opens the Your machines tab with the machine's row and Restart", async ({ page }) => {
    await conversation(page);
    await listed(page, "0.9.3");
    await tellDaemon(page, { host: HOST, version: "0.9.3", waiting: "0.9.4" });
    await page.getByTestId("machine-toast-settings").click();
    await expect(page.getByTestId("settings-heading")).toHaveText("Your machines");
    const row = page.locator(`[data-testid='machine-row'][data-host='${HOST}']`);
    await expect(row.getByTestId("machine-line")).toHaveText("Linux · 1 session in demo · Chord 0.9.3");
    await expect(row.getByTestId("machine-state")).toHaveText("Update waiting");
    await expect(row.getByTestId("machine-inset")).toContainText("Chord 0.9.4 is there.");
    await expect(row.getByTestId("machine-restart")).toBeVisible();
  });
});

test.describe("restarting a machine for an update", () => {
  test("asks first with Cancel holding the keyboard, then says Restarting and takes the conversation up again on the new build", async ({
    page,
  }) => {
    await conversation(page);
    await tellDaemon(page, { host: HOST, version: "0.9.3", waiting: "0.9.4" });
    await page.getByTestId("machine-toast-restart").click();
    const sheet = page.getByTestId("restart");
    await expect(sheet).toContainText("Restart Chord on lab for the update?");
    await expect(sheet).toContainText("This stops 1 session there, in demo.");
    await expect(page.getByTestId("restart-after")).toHaveText("The sessions come back on 0.9.4 with their conversations.");
    await expect(page.getByTestId("restart-cancel")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(sheet).toHaveCount(0);
    expect(await asked(page)).toEqual([]);

    await page.getByTestId("machine-toast-restart").click();
    await page.getByTestId("restart-confirm").click();
    expect(await asked(page)).toEqual([`restart ${HOST}`]);
    await expect(toast(page)).toContainText("Restarting Chord on lab");
    await expect(page.getByTestId("machine-toast-progress")).toHaveText("Stopping 1 session");
    await expect(toast(page).locator("button")).toHaveCount(0);
    await expect(page.getByTestId("pane-off")).toHaveText("Restarting");
    await expect(page.getByTestId("session-off")).toHaveText("Restarting");
    await expect(page.getByTestId("composer-input")).toHaveAttribute(
      "placeholder",
      "Restarting Chord on lab. You can write once it is back.",
    );
    await expect(page.getByTestId("reach-line")).toHaveCount(0);

    await tellDaemon(page, { host: HOST, version: "0.9.4", restarted: true });
    await tellRemote(page, {
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: { integrated: [], stopped: [] },
      ended: [],
    });
    await expect(toast(page)).toHaveCount(0);
    await expect(page.getByTestId("pane-off")).toHaveCount(0);
    const line = page.getByTestId("read-again");
    await expect(line).toHaveText("Stopped for the update · restarted on lab with Chord 0.9.4");
    await expect(line).toBeVisible();
    // Taken up again as Resume would: the composer takes a message.
    await expect(page.getByTestId("session-ended")).toHaveCount(0);
    await expect(page.getByTestId("composer-input")).not.toHaveAttribute("readonly", "");
  });
});

test.describe("a turn a machine's update cut", () => {
  test("goes on by itself once the machine is back, and the row says so", async ({ page }) => {
    await conversation(page);
    type Fake = { calls: { method: string; id: string; text: string }[]; startTurn(id: string): void };
    const sent = () =>
      page.evaluate(() =>
        (window as unknown as { __integrated: Fake }).__integrated.calls
          .filter((call) => call.method === "send")
          .map(({ id, text }) => ({ id, text })),
      );
    const startTurn = (id: string) =>
      page.evaluate((id) => (window as unknown as { __integrated: Fake }).__integrated.startTurn(id), id);
    await expect.poll(async () => (await sent()).length).toBe(1);
    await startTurn((await sent())[0].id);
    await tellDaemon(page, { host: HOST, version: "0.9.3", waiting: "0.9.4" });
    await page.getByTestId("machine-toast-restart").click();
    await expect(page.getByTestId("restart")).toContainText("a running turn stops, and goes on once Chord is back.");
    await page.getByTestId("restart-confirm").click();
    await tellDaemon(page, { host: HOST, version: "0.9.4", restarted: true });
    await tellRemote(page, {
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: { integrated: [], stopped: [] },
      ended: [],
    });
    await expect.poll(async () => (await sent()).length).toBe(2);
    const asked = (await sent())[1];
    expect(asked.text).toContain("Chord restarted for an update");
    await startTurn(asked.id);
    await expect(page.getByTestId("session-away")).toHaveText("Went on after the update");
    await expect(page.getByTestId("session-away")).toBeVisible();
  });
});

test.describe("a machine this app cannot use", () => {
  test("too old with a newer build there: the rows say Needs a restart, still, the session's foot has Restart, and the conversation comes back after", async ({
    page,
  }) => {
    await conversation(page);
    await tellDaemon(page, {
      host: HOST,
      version: "0.8.2",
      waiting: "0.9.4",
      refused: "daemon",
      running: { integrated: 1, ptys: 0 },
    });
    await tellRemote(page, dropped(HOST, { tries: 1, trying: false, nextIn: 20_000 }));
    await expect(page.getByTestId("session-off")).toHaveText("Needs a restart");
    await expect(page.getByTestId("pane-off")).toHaveText("Needs a restart");
    await expect(page.locator("[data-testid='session-off'] .turn")).toHaveCount(0);
    await expect(page.getByTestId("reach-line")).toHaveCount(0);
    const foot = page.getByTestId("session-blocked");
    await expect(foot).toContainText("Chord on lab is too old for this app.");
    await expect(foot).toContainText("This session keeps running there. Restart Chord on lab to use it here.");
    await expect(page.getByTestId("composer-input")).toHaveCount(0);
    await expect(toast(page)).toContainText("lab needs a restart");
    await expect(toast(page)).toContainText("It runs Chord 0.8.2, too old for this app; 0.9.4 is there and starts on Restart.");
    await page.getByTestId("blocked-restart").click();
    await expect(page.getByTestId("restart")).toBeVisible();
    await page.getByTestId("restart-confirm").click();
    expect(await asked(page)).toEqual([`restart ${HOST}`]);
    await expect(page.getByTestId("session-off")).toHaveText("Restarting");
    await expect(page.getByTestId("session-blocked")).toHaveCount(0);

    await tellDaemon(page, { host: HOST, version: "0.9.4", restarted: true });
    await tellRemote(page, {
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: { integrated: [], stopped: [] },
      ended: [],
    });
    await expect(page.getByTestId("session-off")).toHaveCount(0);
    const line = page.getByTestId("read-again");
    await expect(line).toHaveText("Stopped for the update · restarted on lab with Chord 0.9.4");
    await expect(line).toBeVisible();
    await expect(page.getByTestId("composer-input")).toBeVisible();
    await expect(page.getByTestId("composer-input")).not.toHaveAttribute("readonly", "");
  });

  test("too old with nothing newer: the command it was installed with, in the toast, and Show how opens its update in Settings", async ({
    page,
  }) => {
    await conversation(page);
    await tellDaemon(page, { host: HOST, version: "0.8.2", refused: "daemon", installed: "brew" });
    await tellRemote(page, dropped(HOST, { tries: 1, trying: false, nextIn: 20_000 }));
    await expect(page.getByTestId("session-off")).toHaveText("Needs an update");
    await expect(toast(page)).toContainText("Chord on lab is too old");
    await expect(toast(page).getByTestId("update-command")).toHaveText("brew upgrade chord-remote");
    await page.getByTestId("machine-toast-try").click();
    expect(await asked(page)).toEqual([`retry ${HOST}`]);
    await listed(page, "0.8.2", "update");
    await page.getByTestId("blocked-show").click();
    await expect(page.getByTestId("settings-heading")).toHaveText("Your machines");
    const row = page.locator(`[data-testid='machine-row'][data-host='${HOST}']`);
    await expect(row.getByTestId("machine-state")).toHaveText("Too old");
    await expect(row.getByTestId("update-command")).toHaveText("chord-remote update");
    await expect(row.getByTestId("machine-update")).toBeVisible();
  });

  test("newer than this app: the rows say Needs this app updated, with Try again in the toast", async ({ page }) => {
    await conversation(page);
    await tellDaemon(page, { host: HOST, version: "1.0.0", refused: "app" });
    await tellRemote(page, dropped(HOST, { tries: 1, trying: false, nextIn: 20_000 }));
    await expect(page.getByTestId("session-off")).toHaveText("Needs this app updated");
    await expect(page.getByTestId("session-blocked")).toContainText("lab runs a newer Chord than this app.");
    await expect(page.getByTestId("session-blocked").locator("button")).toHaveCount(0);
    await expect(toast(page)).toContainText("lab runs Chord 1.0.0, newer than this app. Update Chord here to use it.");
    await expect(page.getByTestId("machine-toast-try")).toBeVisible();
  });
});

test.describe("the Your machines tab", () => {
  test("lists a machine a project is on while the relay is away, with what was last seen", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      localStorage.setItem("fake.relay", JSON.stringify({ relay: { state: "waiting" }, machines: [] }));
      localStorage.setItem(
        "chord.machines.seen",
        JSON.stringify({ "chord://lab": { version: "0.9.4", at: Date.now() - 3 * 86_400_000 } }),
      );
    });
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    await expect(page.getByTestId("session-row").or(page.getByTestId("start-agent")).first()).toBeVisible();
    await page.evaluate(() => (window as unknown as { __openSettings: () => void }).__openSettings());
    await page.getByTestId("settings-tab-machines").click();
    await expect(page.getByTestId("settings-machines")).toContainText("This app is Chord 1.0.0-test.");
    const rows = page.getByTestId("machine-row");
    await expect(rows).toHaveCount(1);
    await expect(rows.getByTestId("machine-line")).toHaveText("Through your account · last seen with Chord 0.9.4, 3 days ago");
    await expect(rows.getByTestId("machine-state")).toHaveText("Not connected");
    await expect(page.getByTestId("machine-add")).toHaveCount(0);
  });
});

test.describe("opening a machine whose Chord is too old", () => {
  test("shows both commands to run there, labelled, in place of the error, from a daemon too old to say how it was installed", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT] });
    await page.addInitScript(() => {
      (window as unknown as { __openTooOld: unknown }).__openTooOld = { version: "0.8.2" };
    });
    await page.goto("/");
    await projectPicker(page);
    await expect(page.getByTestId("remote")).toBeVisible();
    await page.getByTestId("relay-machine").click();
    const old = page.getByTestId("remote-too-old");
    await expect(old).toContainText("lab has Chord 0.8.2, too old for this app. Run this on lab to update it, then pick it again:");
    await expect(old.getByTestId("update-command-label")).toHaveText(["With Homebrew:", "Otherwise:"]);
    await expect(old.getByTestId("update-command")).toHaveText([
      "brew upgrade chord-remote",
      "curl -fsSL https://raw.githubusercontent.com/elva-labs/chord/main/scripts/install-remote.sh | CHORD_VERSION=v1.0.0-test sh",
    ]);
    // One below the other, the label above its command.
    const labels = await old.getByTestId("update-command-label").all();
    const commands = await old.getByTestId("update-command").all();
    const first = (await labels[0].boundingBox())!;
    const brew = (await commands[0].boundingBox())!;
    const second = (await labels[1].boundingBox())!;
    expect(first.y + first.height).toBeLessThanOrEqual(brew.y + 1);
    expect(brew.y + brew.height).toBeLessThanOrEqual(second.y + 1);
    await expect(page.getByTestId("remote-error")).toHaveCount(0);
  });
});
