import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, remoteCalls, startNew } from "./fake";

/**
 * Settings › Your machines with the account's machines through the
 * relay, this machine as a host at the tab's head, and the chip in the
 * status bar while another machine is attached. The fake core lists what
 * a test puts in `fake.relay` and hosts as `fake.hosting` says.
 */

const NOW = Math.floor(Date.now() / 1000);
const GARDEN = "chord://m-pi/home/ada/garden";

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

const ATTACHED = { open: true, keepAwake: false, heldAwake: false, attached: [{ device: "d-studio", sessions: 1, since: NOW - 600 }] };

async function boot(
  page: Page,
  o: { relay?: unknown; hosting?: unknown; open?: string[]; width?: number; signedIn?: boolean } = {},
) {
  if (o.width !== undefined) await page.setViewportSize({ width: o.width, height: 900 });
  await installFakeCore(page, { open: o.open ?? [PROJECT] });
  await page.addInitScript(
    ([relay, hosting]) => {
      if (relay !== null) localStorage.setItem("fake.relay", JSON.stringify(relay));
      if (hosting !== null) localStorage.setItem("fake.hosting", JSON.stringify(hosting));
    },
    [o.relay ?? null, o.hosting ?? null] as const,
  );
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  if (o.signedIn !== false) {
    await page.evaluate((now) => {
      const w = window as unknown as Record<string, (value: unknown) => void>;
      w.__setAccountOverview({ signedIn: true, login: "maja-lind", keys: "held", sync: { state: "running" } });
      w.__setAccountMachines([
        { id: "d-here", label: "MacBook Air", platform: "macos", version: "1.0.0", registered: 0, lastSeen: now, current: true },
      ]);
    }, NOW);
  }
}

async function openTab(page: Page) {
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-machines").click();
  await expect(page.getByTestId("settings-machines")).toBeVisible();
}

const row = (page: Page, device: string) => page.locator(`[data-testid="machine-row"][data-device="${device}"]`);

function hostingCalls(page: Page): Promise<string[]> {
  return page.evaluate(() => (window as unknown as { __hostingCalls?: string[] }).__hostingCalls ?? []);
}

test.describe("the account's machines in Settings", () => {
  test("lists each by name with where it stands, the ones it cannot open greyed", async ({ page }) => {
    await boot(page, { relay: LISTED });
    await openTab(page);
    await expect(page.getByTestId("relay-head")).toContainText("Through your Chord account");
    await expect(page.getByTestId("relay-head")).toHaveAttribute("title", /Signed in as/);
    await expect(page.getByTestId("relay-head-word")).toHaveText("On");

    await expect(row(page, "d-lab").getByTestId("machine-line")).toHaveText("Linux · Online · Chord 1.0.0");
    await expect(row(page, "d-lab").getByTestId("machine-state")).toHaveText("Up to date");

    const build = row(page, "d-build");
    await expect(build.getByTestId("machine-state")).toHaveText("Too old");
    await expect(build.getByTestId("machine-inset")).toContainText("It runs Chord 0.9.0, too old for this app.");
    await expect(build.getByTestId("update-command").first()).toHaveText("chord-remote update");

    await expect(row(page, "d-studio").getByTestId("machine-line")).toHaveText(
      "macOS · last seen 40 min ago · Chord 1.0.0",
    );
    await expect(row(page, "d-studio").getByTestId("machine-state")).toHaveText("Asleep");
    await expect(row(page, "d-nuc").getByTestId("machine-line")).toHaveText(
      "Linux · last seen 3 days ago · Chord 1.0.0",
    );
    await expect(row(page, "d-nuc").getByTestId("machine-state")).toHaveText("Offline");

    const closed = row(page, "d-mbp");
    await expect(closed.getByTestId("machine-state")).toHaveText("Not open");
    await expect(closed.getByTestId("machine-inset")).toContainText("Use this machine from my others");
    // Greyed beside one it can open.
    const opacity = (n: string) =>
      row(page, n).locator(".s-name").first().evaluate((el) => Number(getComputedStyle(el).opacity));
    expect(await opacity("d-mbp")).toBeLessThan(0.7);
    expect(await opacity("d-lab")).toBe(1);

    await expect(page.getByTestId("machine-add")).toHaveCount(0);
  });

  test("updates a machine too old from here once asked, and says how it went", async ({ page }) => {
    await page.addInitScript(() =>
      localStorage.setItem("fake.relayUpdate", JSON.stringify({ "d-build": { error: "Homebrew keeps chord-remote there" } })),
    );
    await boot(page, { relay: LISTED });
    await openTab(page);
    const build = row(page, "d-build");
    await build.getByTestId("machine-update").click();
    await expect(build.getByTestId("machine-update-ask")).toContainText("Update Chord on buildbox?");
    await build.getByTestId("machine-update-cancel").click();
    await expect(build.getByTestId("machine-update-ask")).toHaveCount(0);
    expect(await remoteCalls(page)).not.toContain("relay update d-build");

    await build.getByTestId("machine-update").click();
    await build.getByTestId("machine-update-confirm").click();
    await expect(build.getByTestId("machine-update-said")).toHaveText("Homebrew keeps chord-remote there");
    expect(await remoteCalls(page)).toContain("relay update d-build");

    await page.evaluate(() => localStorage.setItem("fake.relayUpdate", "{}"));
    await build.getByTestId("machine-update").click();
    await build.getByTestId("machine-update-confirm").click();
    await expect(build.getByTestId("machine-update-said")).toHaveText(
      "Updated to Chord 1.0.0. buildbox restarts on it and is listed again once it is back.",
    );
  });

  test("offers Update there for a machine on an older release than this app", async ({ page }) => {
    const older = { device: "d-lab", machine: "m-lab", name: "lab", platform: "linux", state: "online", choosable: true, chordVersion: "1.0.0-beta.1", lastSeen: NOW };
    await boot(page, { relay: { relay: { state: "connected" }, machines: [older] } });
    await openTab(page);
    const lab = row(page, "d-lab");
    await expect(lab.getByTestId("machine-state")).toHaveText("Update available");
    await expect(lab.getByTestId("machine-inset")).toContainText("It runs Chord 1.0.0-beta.1, older than this app's 1.0.0-test.");
    const state = await lab.getByTestId("machine-state").boundingBox();
    const update = await lab.getByTestId("machine-update").boundingBox();
    expect(update!.y).toBeGreaterThan(state!.y + state!.height);
    await lab.getByTestId("machine-update").click();
    await lab.getByTestId("machine-update-confirm").click();
    await expect(lab.getByTestId("machine-update-said")).toHaveText(
      "Updated to Chord 1.0.0. lab restarts on it and is listed again once it is back.",
    );
  });

  test("says to update Chord on a desktop once it refused Update there, after a reload too", async ({ page }) => {
    const older = { device: "d-studio", machine: null, name: "studio", platform: "darwin", state: "online", choosable: true, chordVersion: "1.0.0-beta.1", lastSeen: NOW };
    await page.addInitScript(() => localStorage.setItem("fake.relayUpdate", JSON.stringify({ "d-studio": { desktop: true } })));
    await boot(page, { relay: { relay: { state: "connected" }, machines: [older] } });
    await openTab(page);
    const studio = row(page, "d-studio");
    await studio.getByTestId("machine-update").click();
    await studio.getByTestId("machine-update-confirm").click();
    await expect(studio.getByTestId("machine-desktop")).toBeVisible();
    await expect(studio.getByTestId("machine-update")).toHaveCount(0);
    await expect(studio.getByTestId("machine-inset")).not.toContainText("chord-remote update");

    await page.reload();
    await expect(page.getByTestId("status-bar")).toBeVisible();
    await openTab(page);
    await expect(studio.getByTestId("machine-desktop")).toContainText("update Chord on studio");
    await expect(studio.getByTestId("machine-update")).toHaveCount(0);
  });

  test("says a project here is on a machine the account no longer lists", async ({ page }) => {
    await boot(page, { relay: LISTED, open: [PROJECT, GARDEN] });
    await openTab(page);
    const gone = page.locator(`[data-testid="machine-row"][data-host="chord://m-pi"]`);
    await expect(gone.getByTestId("machine-state")).toHaveText("Signed out");
    await expect(gone.getByTestId("machine-line")).toHaveText("No longer in your account · the project garden here is on it");
    await expect(gone.getByTestId("machine-inset")).toContainText("Run ~/.chord/bin/chord-remote sign-in there");
  });

  test("says why when the relay is not on for the account, and lists what arrives once it is", async ({ page }) => {
    await boot(page, { relay: { relay: { state: "off" }, machines: [] } });
    await openTab(page);
    await expect(page.getByTestId("relay-head-word")).toHaveText("Off");
    await expect(page.getByTestId("relay-head")).toContainText("not on for your account yet");
    await expect(page.locator('[data-testid="machine-row"][data-device]')).toHaveCount(0);
    await page.evaluate((read) => (window as unknown as { __setRelay: (r: unknown) => void }).__setRelay(read), LISTED);
    await expect(page.locator('[data-testid="machine-row"][data-device]')).toHaveCount(5);
    await expect(page.getByTestId("relay-head-word")).toHaveText("On");
  });
});

test.describe("this machine at the tab's head", () => {
  test("asks in the row before letting other machines open it, then offers keeping it awake", async ({ page }) => {
    await boot(page, { relay: LISTED });
    await openTab(page);
    const group = page.getByTestId("this-machine");
    await expect(group).toContainText(/This (Mac|PC|computer)/);
    await expect(page.getByTestId("this-machine-name")).toHaveText("MacBook Air");
    await expect(page.getByTestId("host-open-line")).toContainText("Your other machines and phones can see its sessions");
    await expect(page.getByTestId("host-awake")).toHaveCount(0);
    // At the head, above the machines.
    const machines = (await row(page, "d-lab").boundingBox())!;
    const top = (await group.boundingBox())!;
    expect(top.y + top.height).toBeLessThan(machines.y);

    await page.getByTestId("host-open").click();
    const ask = page.getByTestId("host-open-ask");
    await expect(ask).toBeVisible();
    await expect(ask).toContainText("run commands and read and change files");
    // Nothing is changed until the ask is answered, and the switch shows
    // it is still off.
    expect(await hostingCalls(page)).toEqual([]);
    await expect(page.getByTestId("host-open")).toHaveAttribute("aria-checked", "false");
    // Pressing the switch again closes the ask.
    await page.getByTestId("host-open").click();
    await expect(ask).toHaveCount(0);
    await page.getByTestId("host-open").click();
    await expect(ask).toBeVisible();
    await page.getByTestId("host-open-cancel").click();
    await expect(ask).toHaveCount(0);
    await expect(page.getByTestId("host-open")).toHaveAttribute("aria-checked", "false");

    await page.getByTestId("host-open").click();
    await page.getByTestId("host-open-confirm").click();
    await expect(ask).toHaveCount(0);
    await expect(page.getByTestId("host-open")).toHaveAttribute("aria-checked", "true");
    await expect(page.getByTestId("host-open-line")).toContainText("start work and run commands here");
    await expect(page.getByTestId("host-awake")).toHaveAttribute("aria-checked", "false");
    await page.getByTestId("host-awake").click();
    await expect(page.getByTestId("host-awake")).toHaveAttribute("aria-checked", "true");
    expect(await hostingCalls(page)).toEqual(["open true", "keep awake true"]);

    // Turning it off asks nothing.
    await page.getByTestId("host-open").click();
    await expect(page.getByTestId("host-open")).toHaveAttribute("aria-checked", "false");
    await expect(page.getByTestId("host-open-ask")).toHaveCount(0);
    expect(await hostingCalls(page)).toEqual(["open true", "keep awake true", "open false"]);
  });

  test("is not offered signed out of the account", async ({ page }) => {
    await boot(page, { signedIn: false });
    await openTab(page);
    await expect(page.getByTestId("this-machine")).toHaveCount(0);
  });

  test("lists the machines attached by name, each with Disconnect", async ({ page }) => {
    await boot(page, { relay: LISTED, hosting: ATTACHED });
    await openTab(page);
    const attached = page.getByTestId("attached-row");
    await expect(attached).toHaveCount(1);
    await expect(attached).toContainText("studio");
    await expect(attached.getByTestId("attached-line")).toContainText("Mac · 1 session");
    await expect(attached.getByTestId("attached-line")).toContainText("Since ");
    await attached.getByTestId("attached-disconnect").click();
    await expect(page.getByTestId("attached-now")).toHaveCount(0);
    expect(await hostingCalls(page)).toEqual(["disconnect d-studio"]);
  });
});

test.describe("the chip while a machine is attached", () => {
  test("names it in the status bar before the account mark, with Disconnect in its popover", async ({ page }) => {
    await boot(page, { relay: LISTED, hosting: ATTACHED });
    const chip = page.getByTestId("attached-chip");
    await expect(chip).toHaveText("studio is attached");
    const at = (await chip.boundingBox())!;
    const mark = (await page.getByTestId("account-mark").boundingBox())!;
    expect(at.x + at.width).toBeLessThanOrEqual(mark.x);
    const bar = (await page.getByTestId("status-bar").boundingBox())!;
    expect(at.y).toBeGreaterThanOrEqual(bar.y);
    expect(at.y + at.height).toBeLessThanOrEqual(bar.y + bar.height);

    await chip.click();
    const popover = page.getByTestId("attached-popover");
    await expect(popover).toBeVisible();
    await expect(popover).toContainText("Through your Chord account, end to end encrypted.");
    await expect(popover.getByTestId("attached-popover-row")).toContainText("studio");
    // Above the bar, inside the window.
    const pop = (await popover.boundingBox())!;
    expect(pop.y + pop.height).toBeLessThanOrEqual(bar.y);
    expect(pop.x + pop.width).toBeLessThanOrEqual(page.viewportSize()!.width);
    await page.keyboard.press("Escape");
    await expect(popover).toHaveCount(0);

    await chip.click();
    await page.getByTestId("attached-popover-disconnect").click();
    await expect(chip).toHaveCount(0);
    await expect(popover).toHaveCount(0);
    expect(await hostingCalls(page)).toEqual(["disconnect d-studio"]);
  });

  test("says how many when more than one is attached, and opens Your machines from its popover", async ({ page }) => {
    await boot(page, {
      relay: LISTED,
      hosting: { ...ATTACHED, attached: [...ATTACHED.attached, { device: "d-lab", sessions: 2, since: NOW }] },
    });
    await expect(page.getByTestId("attached-chip")).toHaveText("2 machines attached");
    await page.getByTestId("attached-chip").click();
    await expect(page.getByTestId("attached-popover-row")).toHaveCount(2);
    await page.getByTestId("attached-popover-settings").click();
    await expect(page.getByTestId("settings-machines")).toBeVisible();
    await expect(page.getByTestId("attached-row")).toHaveCount(2);
  });

  test("comes and goes as machines attach and leave", async ({ page }) => {
    await boot(page, { relay: LISTED, hosting: { ...ATTACHED, attached: [] } });
    await expect(page.getByTestId("attached-chip")).toHaveCount(0);
    await page.evaluate((state) => (window as unknown as { __setHosting: (s: unknown) => void }).__setHosting(state), ATTACHED);
    await expect(page.getByTestId("attached-chip")).toHaveText("studio is attached");
    await page.evaluate(
      (state) => (window as unknown as { __setHosting: (s: unknown) => void }).__setHosting(state),
      { ...ATTACHED, attached: [] },
    );
    await expect(page.getByTestId("attached-chip")).toHaveCount(0);
  });

  test("fits the status bar at 800 wide", async ({ page }) => {
    await boot(page, { relay: LISTED, hosting: ATTACHED, width: 800 });
    const chip = (await page.getByTestId("attached-chip").boundingBox())!;
    const mark = (await page.getByTestId("account-mark").boundingBox())!;
    expect(chip.x + chip.width).toBeLessThanOrEqual(mark.x);
    expect(chip.x).toBeGreaterThan(0);
  });
});

test.describe("the machines in Settings › Chord account", () => {
  test("say whether each can be opened, link to Your machines, and removing one closes its relay connections", async ({
    page,
  }) => {
    await boot(page, { relay: LISTED });
    await page.evaluate((now) => {
      (window as unknown as Record<string, (value: unknown) => void>).__setAccountMachines([
        { id: "d-here", label: "MacBook Air", platform: "macos", version: "1.0.0", registered: 0, lastSeen: now, current: true },
        { id: "d-lab", label: "lab", platform: "linux", version: "1.0.0", registered: 0, lastSeen: now, current: false },
        { id: "d-mbp", label: "MacBook Pro", platform: "macos", version: "1.0.0", registered: 0, lastSeen: now, current: false },
      ]);
    }, NOW);
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-chordAccount").click();
    const machine = (id: string) => page.locator(`[data-testid="machine-row"][data-machine="${id}"]`);
    await expect(page.getByTestId("machine-row")).toHaveCount(0);
    await page.getByTestId("machines-remote-link").click();
    await expect(machine("d-lab")).toHaveAttribute("data-state", "online");
    await expect(machine("d-mbp")).toHaveAttribute("data-state", "closed");
    await expect(page.getByTestId("host-open")).toHaveAttribute("aria-checked", "false");

    const remove = machine("d-lab").getByTestId("machine-remove");
    await remove.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("machine-remove-cancel")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(remove).toBeFocused();
    await remove.click();
    await expect(page.getByTestId("machine-remove-ask")).toContainText("relay close at once");
    await page.getByTestId("machine-remove-cancel").click();

    await expect(page.getByTestId("settings-machines")).toBeVisible();
  });
});

test.describe("this machine's name", () => {
  const field = (page: Page) => page.getByTestId("machine-name-field");
  const renames = (page: Page) =>
    page.evaluate(() =>
      ((window as unknown as { __accountCalls: unknown[][] }).__accountCalls ?? []).filter(([call]) => call === "machineRename"),
    );

  test("Rename turns the name into a field, and Return keeps the new one", async ({ page }) => {
    await boot(page, { relay: LISTED });
    await openTab(page);
    const name = page.getByTestId("this-machine-name");
    await expect(name).toHaveText("MacBook Air");
    await expect(page.getByTestId("machine-name-line")).toContainText("macOS · Chord");

    await page.getByTestId("machine-rename").click();
    await expect(field(page)).toBeFocused();
    await expect(field(page)).toHaveValue("MacBook Air");
    await expect(page.getByTestId("machine-name-line")).toHaveText("Return keeps it, Escape leaves it as it was");
    await expect(page.getByTestId("machine-rename")).toHaveCount(0);
    // The field sits where the name was, in the row, at the top of the group.
    const head = (await page.getByTestId("this-machine").locator(".s-title").boundingBox())!;
    const box = (await field(page).boundingBox())!;
    expect(box.y).toBeGreaterThan(head.y + head.height);
    expect(box.y).toBeLessThan((await page.getByTestId("host-open").boundingBox())!.y);

    // The whole name is chosen, so what is typed replaces it.
    await page.keyboard.type("  Home MacBook ");
    await expect(field(page)).toHaveValue("  Home MacBook ");
    await page.keyboard.press("Enter");
    await expect(field(page)).toHaveCount(0);
    await expect(name).toHaveText("Home MacBook");
    await expect(page.getByTestId("machine-rename")).toBeFocused();
    await expect(page.getByTestId("settings-machines")).toBeVisible();
    expect(await renames(page)).toEqual([["machineRename", "Home MacBook"]]);
  });

  test("Escape leaves the name as it was and keeps Settings open", async ({ page }) => {
    await boot(page, { relay: LISTED });
    await openTab(page);
    await page.getByTestId("machine-rename").click();
    await page.keyboard.type("Something else");
    await page.keyboard.press("Escape");
    await expect(field(page)).toHaveCount(0);
    await expect(page.getByTestId("machine-rename")).toBeFocused();
    await expect(page.getByTestId("this-machine-name")).toHaveText("MacBook Air");
    await expect(page.getByTestId("settings-machines")).toBeVisible();
    expect(await renames(page)).toEqual([]);
  });

  test("says under the field why a name is refused, and why the account did not take one", async ({ page }) => {
    await boot(page, { relay: LISTED });
    await openTab(page);
    await page.getByTestId("machine-rename").click();
    const wide = (await field(page).boundingBox())!.width;
    await field(page).fill("   ");
    await field(page).press("Enter");
    const error = page.getByTestId("machine-name-error");
    await expect(error).toHaveText(/^Give this (Mac|PC|computer) a name\.$/);
    await expect(error).toBeVisible();
    await expect(field(page)).toHaveAttribute("aria-invalid", "true");
    expect(await renames(page)).toEqual([]);
    // Under the field, not beside it, and the field as wide as it was.
    const f = (await field(page).boundingBox())!;
    expect(f.width).toBe(wide);
    expect((await error.boundingBox())!.y).toBeGreaterThanOrEqual(f.y + f.height - 1);

    await field(page).fill("x".repeat(64));
    await field(page).press("Enter");
    await expect(error).toHaveText("That name is too long. Make it shorter.");

    // Typing again clears it.
    await field(page).fill("Home MacBook");
    await expect(error).toHaveCount(0);

    await page.evaluate(() => {
      const w = window as unknown as Record<string, (text?: string) => void>;
      w.__setRenameFails("the account service did not answer");
      w.__holdRename();
    });
    await page.keyboard.press("Enter");
    // On its way, the field takes no typing and keeps the focus.
    await expect(page.getByTestId("machine-name-line")).toHaveText("Renaming…");
    await expect(field(page)).toHaveAttribute("readonly", "");
    await expect(field(page)).toBeFocused();
    await page.evaluate(() => (window as unknown as { __releaseRename: () => void }).__releaseRename());
    await expect(error).toHaveText("The name didn't change: the account service did not answer.");
    await expect(field(page)).toHaveValue("Home MacBook");
    // The field kept the focus through the rename, so the keyboard still
    // reaches it: Escape closes the field and not Settings.
    await expect(field(page)).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(field(page)).toHaveCount(0);
    await expect(page.getByTestId("settings-machines")).toBeVisible();
    await expect(page.getByTestId("this-machine-name")).toHaveText("MacBook Air");
  });

  test("a click away keeps a new name, and leaves an empty or unchanged one as it was", async ({ page }) => {
    await boot(page, { relay: LISTED });
    await openTab(page);
    const away = page.getByTestId("this-machine").locator(".s-title");
    await page.getByTestId("machine-rename").click();
    await page.keyboard.type("Home MacBook");
    await away.click();
    await expect(field(page)).toHaveCount(0);
    await expect(page.getByTestId("this-machine-name")).toHaveText("Home MacBook");

    await page.getByTestId("machine-rename").click();
    await away.click();
    await expect(field(page)).toHaveCount(0);
    await page.getByTestId("machine-rename").click();
    await page.keyboard.press("Backspace");
    await away.click();
    await expect(field(page)).toHaveCount(0);
    await expect(page.getByTestId("this-machine-name")).toHaveText("Home MacBook");
    expect(await renames(page)).toEqual([["machineRename", "Home MacBook"]]);
  });

  test("opens closed again after Settings closed with the field open", async ({ page }) => {
    await boot(page, { relay: LISTED });
    await openTab(page);
    await page.getByTestId("machine-rename").click();
    await page.keyboard.type("x".repeat(64));
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("machine-name-error")).toBeVisible();
    await page.getByTestId("settings-close").click();
    await openTab(page);
    await expect(field(page)).toHaveCount(0);
    await expect(page.getByTestId("machine-name-error")).toHaveCount(0);
    await expect(page.getByTestId("this-machine-name")).toHaveText("MacBook Air");
  });
});

test("the second computer prompts once and its live activity reaches Settings at 800 wide", async ({ page }) => {
  await boot(page, { width: 800, relay: { relay: { state: "connected" }, machines: [] } });
  await expect(page.getByTestId("hosting-offer")).toHaveCount(0);
  await page.waitForFunction(() => "__setMachineLists" in window);
  await page.evaluate((machine) => {
    const w = window as unknown as Record<string, (value: unknown) => void>;
    w.__setRelay({ relay: { state: "connected" }, machines: [machine] });
    w.__setMachineLists([{ ...machine, projects: [], rows: ["a", "b", "c"].map(token => ({
      project: "/demo", token, running: true, waits: token === "c" ? "permission" : null,
    })) }]);
  }, LISTED.machines[0]);
  const offer = page.getByTestId("hosting-offer");
  await expect(offer).toBeInViewport();
  await offer.getByRole("button", { name: "Not now" }).click();
  await expect(offer).toHaveCount(0);
  await openTab(page);
  await expect(page.getByTestId("host-open")).toHaveAttribute("aria-checked", "false");
  await expect(row(page, "d-lab").getByTestId("machine-line")).toHaveText("Linux · 2 sessions working, 1 needs you · Chord 1.0.0");
  await page.getByTestId("add-device").click();
  // One command puts Chord on a server and signs it in, by its whole path.
  await expect(page.getByTestId("add-server-command").locator("code")).toHaveText(
    "curl -fsSL https://raw.githubusercontent.com/elva-labs/chord/main/scripts/install-remote.sh | CHORD_VERSION=v1.0.0-test sh && ~/.chord/bin/chord-remote sign-in",
  );
  await expect(page.getByTestId("add-server-command").getByRole("button", { name: "Copy the command" })).toBeVisible();
  await expect(page.getByTestId("phone-start")).toBeVisible();
  const scroll = page.getByTestId("settings-scroll");
  expect(await scroll.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.keyboard.press("Escape");
  await expect(offer).toHaveCount(0);
  expect(await hostingCalls(page)).toEqual(["open null"]);
});

test("an existing account can turn on access from the question and turn it off in Settings", async ({ page }) => {
  await boot(page, { relay: LISTED });
  const offer = page.getByTestId("hosting-offer");
  await expect(offer).toContainText("run commands and change files here");
  expect(await hostingCalls(page)).toEqual([]);
  await offer.getByRole("button", { name: "Turn on" }).click();
  await expect(offer).toHaveCount(0);
  await openTab(page);
  await expect(page.getByTestId("host-awake")).toBeVisible();
  await page.getByTestId("host-open").click();
  await expect(page.getByTestId("host-awake")).toHaveCount(0);
  await page.getByTestId("settings-close").click();
  await expect(offer).toHaveCount(0);
  expect(await hostingCalls(page)).toEqual(["open true", "open false"]);
});

test("the relay warning precedes last sightings with and without cached rows", async ({ page }) => {
  await boot(page, { relay: { relay: { state: "waiting" }, machines: [] } });
  await page.evaluate(now => {
    const w = window as unknown as Record<string, (value: unknown) => void>;
    w.__setAccountMachines(["fresh", "cached"].map(id => ({
      id, label: id, platform: "linux", version: "1.0.0-test", lastSeen: now, current: false, registered: 0,
    })));
    w.__setMachineLists([{ device: "cached", machine: "cached", platform: "linux", state: "offline", projects: [], rows: [], lastSeen: now }]);
  }, NOW);
  await openTab(page);
  for (const id of ["fresh", "cached"]) {
    const machine = row(page, id);
    await expect(machine.getByTestId("machine-line")).toHaveText(/^Linux · last seen (just now|\d+ min ago)$/);
    await expect(machine.getByTestId("machine-state")).toHaveCount(0);
    expect((await page.getByTestId("relay-head").boundingBox())!.y).toBeLessThan((await machine.boundingBox())!.y);
    await machine.getByTestId("machine-info").focus();
    await expect(machine.getByRole("tooltip")).toContainText("Chord 1.0.0-test");
    await expect(machine.getByRole("tooltip")).not.toContainText("Active now");
  }
});

async function accountAs(page: Page, login: string | null) {
  await page.evaluate(login => {
    const w = window as unknown as Record<string, (value: unknown) => void>;
    w.__setAccountOverview(login ? { signedIn: true, login, keys: "held", sync: { state: "running" } } : {});
  }, login);
}

test("unanswered offers survive reload and the answer and access follow the account", async ({ page }) => {
  await boot(page, { relay: LISTED, signedIn: false });
  await accountAs(page, "first");
  const offer = page.getByTestId("hosting-offer");
  await expect(offer).toBeInViewport();
  await page.reload();
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await accountAs(page, "first");
  await expect(offer).toBeInViewport();
  await page.getByTestId("hosting-yes").click();
  await expect(offer).toHaveCount(0);
  await accountAs(page, null);
  await accountAs(page, "second");
  await expect(offer).toBeInViewport();
  await page.getByTestId("hosting-later").click();
  await expect(offer).toHaveCount(0);
  await openTab(page);
  const toggle = page.getByTestId("host-open");
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await accountAs(page, "first");
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await accountAs(page, null);
  await expect(toggle).toHaveCount(0);
  await accountAs(page, "second");
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await page.clock.install();
  await page.getByTestId("settings-close").click();
  await page.clock.fastForward(5000);
  await expect(offer).toHaveCount(0);
});

test("the dock waits for quiet and yields to menus, dialogs and secret requests without moving Send", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 800 });
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const input = page.getByTestId("composer-input");
  await input.fill("Check the draft");
  await page.clock.install();
  await page.getByTestId("sessions-menu").click();
  await accountAs(page, "first");
  await page.evaluate(read => (window as unknown as { __setRelay(r: unknown): void }).__setRelay(read), LISTED);
  const offer = page.getByTestId("hosting-offer");
  await page.clock.fastForward(5000);
  await expect(offer).toHaveCount(0);
  await page.getByTestId("menu-settings").click();
  await page.clock.fastForward(5000);
  await expect(offer).toHaveCount(0);
  await page.getByTestId("settings-close").click();
  await input.focus();
  await page.clock.fastForward(2000);
  await page.keyboard.type(" please");
  await page.clock.fastForward(2000);
  await expect(offer).toHaveCount(0);
  const send = page.getByTestId("send");
  const before = (await send.boundingBox())!;
  await page.clock.fastForward(3500);
  await expect(offer).toBeInViewport();
  await expect(input).toBeFocused();
  const box = (await offer.boundingBox())!;
  expect(box.y + box.height).toBeLessThanOrEqual((await input.boundingBox())!.y);
  expect(await send.boundingBox()).toEqual(before);
  await page.evaluate(cwd => (window as unknown as { __secretRequest(r: unknown): void }).__secretRequest({
    id: "request", session: "another", name: "TEST_KEY", why: "Run tests", cwd,
  }), PROJECT);
  await expect(page.getByTestId("secret-ask")).toBeVisible();
  await expect(offer).toHaveCount(0);
  expect(await hostingCalls(page)).toEqual([]);
});

test("the offer waits for the other window's lock and releases it unanswered", async ({ page }) => {
  await boot(page, { relay: LISTED, signedIn: false });
  await page.clock.install();
  await page.evaluate(() => new Promise<void>(ready => {
    void navigator.locks.request("chord.hostingOffer", () => new Promise<void>(release => {
      Object.assign(window, { releaseOffer: release });
      ready();
    }));
  }));
  await accountAs(page, "first");
  await page.clock.fastForward(4000);
  const claims = () => page.evaluate(async () => {
    const { pending, held } = await navigator.locks.query();
    return [pending, held].map(list => list?.filter(lock => lock.name === "chord.hostingOffer").length);
  });
  await expect.poll(claims).toEqual([1, 1]);
  const offer = page.getByTestId("hosting-offer");
  await expect(offer).toHaveCount(0);
  await page.evaluate(() => (window as unknown as { releaseOffer(): void }).releaseOffer());
  await expect(offer).toBeInViewport();
  await page.getByTestId("sessions-menu").click();
  await expect.poll(claims).toEqual([0, 0]);
  await page.keyboard.press("Escape");
  await page.clock.fastForward(4000);
  await expect(offer).toBeInViewport();
  await page.getByTestId("hosting-later").click();
  await expect.poll(claims).toEqual([0, 0]);
  await page.clock.fastForward(4000);
  await expect(offer).toHaveCount(0);
});

test("the dock follows the look and attached and listed dots line up with names", async ({ page }) => {
  await boot(page, { width: 800, relay: LISTED });
  await openTab(page);
  await page.getByTestId("settings-tab-appearance").click();
  await page.getByTestId("look-modern").click();
  await page.getByTestId("settings-close").click();
  const offer = page.getByTestId("hosting-offer");
  await expect(offer).toBeInViewport({ timeout: 10000 });
  await expect(offer).toHaveCSS("border-top-left-radius", "10px");
  const agent = page.locator("section[data-pane=agent]");
  const pane = (await agent.boundingBox())!;
  const card = (await offer.boundingBox())!;
  expect(Math.abs(pane.y + pane.height - card.y - card.height)).toBeLessThan(20);
  await page.evaluate(state => (window as unknown as { __setHosting(s: unknown): void }).__setHosting(state), ATTACHED);
  await expect(offer).toHaveCount(0);
  await openTab(page);
  for (const machine of [page.getByTestId("attached-row"), row(page, "d-studio")]) {
    const name = (await machine.locator(".nm").boundingBox())!;
    const dot = (await machine.locator(".dot").boundingBox())!;
    expect(Math.abs(name.y + name.height / 2 - dot.y - dot.height / 2)).toBeLessThan(1);
  }
  await accountAs(page, null);
  await expect(page.getByTestId("attached-chip")).toHaveCount(0);
  await accountAs(page, "different");
  await expect(page.getByTestId("host-open")).toHaveAttribute("aria-checked", "false");
});
