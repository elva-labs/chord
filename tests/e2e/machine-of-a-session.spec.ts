import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, NO_WORKFLOW, installFakeCore, startNew } from "./fake";

/**
 * Which machine a session runs on. A session on another of the account's
 * machines names that machine first on the status bar, and its row in the
 * sessions list carries a quiet laptop after its name with the machine in
 * its hover. A session here looks as it always has. A machine of the same
 * name as this one reads "the other" before its name everywhere.
 */

const NOW = Math.floor(Date.now() / 1000);
const HOME = "chord://m-home";
const SHELL = `${HOME}/home/ada/dev/phone-app-shell`;

function relayWith(name: string) {
  return {
    relay: { state: "connected" },
    machines: [
      { device: "d-home", machine: "m-home", name, platform: "macos", state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: NOW },
    ],
  };
}

const project = (page: Page, path: string) => page.locator(`[data-row="project:${path}"]`);
const bar = (page: Page) => page.getByTestId("status-bar");

async function open(page: Page, options: { name?: string; settings?: Record<string, unknown> } = {}) {
  await installFakeCore(page, { open: [PROJECT, SHELL], settings: { ...NO_WORKFLOW, ...options.settings } });
  await page.addInitScript((read) => localStorage.setItem("fake.relay", JSON.stringify(read)), relayWith(options.name ?? "Home MacBook"));
  await page.goto("/");
  await expect(page.locator(".host").first()).toHaveText(options.name ?? "Home MacBook");
}

/** A session in the project at `path`, from that project's own +. */
async function startIn(page: Page, path: string) {
  await project(page, path).hover();
  await project(page, path).getByTestId("project-new-session").click();
  await startNew(page);
  await expect(bar(page)).toHaveAttribute("data-state", "running");
}

/** A colour as the browser computes it from a theme token. */
function token(page: Page, name: string): Promise<string> {
  return page.evaluate((name) => {
    const probe = document.createElement("span");
    probe.style.color = `var(${name})`;
    document.querySelector("[data-testid='status-bar']")!.append(probe);
    const color = getComputedStyle(probe).color;
    probe.remove();
    return color;
  }, name);
}

const color = (locator: Locator) => locator.evaluate((node) => getComputedStyle(node).color);

/** Whether a part's text is cut short, by more than a rounding. */
const cut = (locator: Locator) => locator.evaluate((node) => node.scrollWidth - node.clientWidth > 1);

test.describe("the footer", () => {
  test("names the machine first, in full ink, only for a session on another machine", async ({ page }) => {
    await open(page);
    await startIn(page, PROJECT);
    await expect(page.getByTestId("branch-readout")).toBeVisible();
    await expect(page.getByTestId("machine-readout")).toHaveCount(0);

    await startIn(page, SHELL);
    const machine = page.getByTestId("machine-readout");
    await expect(machine).toHaveText("Home MacBook");
    await expect(machine).toHaveAttribute("title", "Runs on Home MacBook, through the relay");
    expect(await color(machine)).toBe(await token(page, "--ink"));
    expect(await color(machine.locator("svg"))).toBe(await token(page, "--ink-2"));

    // It is the first thing on the bar, before the branch.
    const branch = page.getByTestId("branch-readout");
    await expect(branch).toBeVisible();
    const m = (await machine.boundingBox())!;
    const b = (await branch.boundingBox())!;
    const footer = (await bar(page).boundingBox())!;
    expect(m.x).toBeLessThan(footer.x + 20);
    expect(m.x + m.width).toBeLessThan(b.x);
    expect(Math.abs(m.y + m.height / 2 - (b.y + b.height / 2))).toBeLessThan(1.5);

    // Back on the session here, the bar is as it was.
    await page
      .locator("[data-testid='session-row']")
      .filter({ hasNot: page.getByTestId("session-machine") })
      .click();
    await expect(page.getByTestId("machine-readout")).toHaveCount(0);
  });

  test("lets the machine's name give way last of the left side", async ({ page }) => {
    await open(page, {
      name: "Home MacBook",
      settings: { accounts: { list: { Work: { directories: { "claude-code": "~/.claude-work" } } }, everywhere: null, overrides: {} } },
    });
    await startIn(page, SHELL);
    const machine = page.getByTestId("machine-readout").locator(".txt");
    const who = page.getByTestId("account-readout");
    await expect(machine).toBeVisible();
    await expect(who).toBeVisible();

    // Narrowed until the account's name is cut short: by then the branch
    // and the word "account:" have gone, and the machine's name is whole.
    let width = 900;
    while (!(await cut(who)) && width > 120) {
      width -= 10;
      await page.setViewportSize({ width, height: 700 });
      // The bar measures again before the frame after the resize is drawn.
      await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    }
    expect(await cut(who)).toBe(true);
    await expect(page.getByTestId("branch-readout")).toBeHidden();
    await expect(who.locator(".pre")).toBeHidden();
    expect(await cut(machine)).toBe(false);
  });
});

test.describe("the sessions list", () => {
  test("marks a session on another machine with a quiet laptop after its name", async ({ page }) => {
    await open(page);
    await startIn(page, PROJECT);
    await startIn(page, SHELL);

    const there = page.locator("[data-testid='session-row']").filter({ has: page.getByTestId("session-machine") });
    await expect(there).toHaveCount(1);
    await expect(page.getByTestId("session-row")).toHaveCount(2);
    const glyph = there.getByTestId("session-machine");
    await expect(glyph).toHaveAttribute("title", "On Home MacBook");
    expect(await color(glyph)).toBe(await token(page, "--ink-3"));
    const g = (await glyph.boundingBox())!;
    expect(Math.round(g.width)).toBe(12);
    // It follows the name, and the time stays at the row's end.
    const label = (await there.locator(".label").boundingBox())!;
    expect(g.x).toBeGreaterThanOrEqual(label.x + label.width);
    expect(g.x - (label.x + label.width)).toBeLessThan(8);
    const when = (await there.getByTestId("session-when").boundingBox())!;
    expect(when.x).toBeGreaterThan(g.x + g.width);
    // A lock it holds keeps beside the time, as on a row here.
    await page.evaluate(() => {
      const w = window as unknown as {
        __spawns: { token?: string }[];
        __secretHold: (s: string, n: string, v: string) => void;
      };
      w.__secretHold(w.__spawns.at(-1)!.token!, "DB_PASSWORD", "hunter22");
    });
    const lock = there.getByTestId("session-secrets");
    await expect(lock).toBeVisible();
    const l = (await lock.boundingBox())!;
    const after = (await there.getByTestId("session-when").boundingBox())!;
    expect(l.x).toBeGreaterThan(g.x + g.width + 8);
    expect(after.x - (l.x + l.width)).toBeLessThan(18);
    // The session here has none.
    const local = page.locator("[data-testid='session-row']").filter({ hasNot: page.getByTestId("session-machine") });
    await expect(local).toHaveCount(1);
  });

  test("All draws a cross-machine child only under its starter", async ({ page }) => {
    await open(page);
    await startIn(page, PROJECT);
    await page.evaluate(
      ({ cwd, shell }) =>
        (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
          id: "o-1",
          tool: "start",
          arguments: {
            project: shell,
            prompt: "Phone app shell and core seam, with a title long enough to be cut short in the list",
          },
          cwd,
          session: "session-1",
        }),
      { cwd: PROJECT, shell: SHELL },
    );
    await page.getByTestId("conduct-allow").click();
    const started = page.getByTestId("started-session");
    await expect(started).toHaveCount(1);
    await page.evaluate(async () => {
      const { sessions } = await import("/src/lib/sessions.svelte.ts" as string);
      const [starter, child] = sessions.all;
      const project = child.project.replace(/^chord:\/\/[^/]+/, "");
      (window as unknown as { __setMachineLists: (machines: unknown[]) => void }).__setMachineLists([{
        device: "d-home", machine: "m-home", name: "Home MacBook", platform: "macos", state: "online",
        lastSeen: 1, projects: [{ path: project, name: "shell", identity: null, inactive: false }],
        rows: [{ token: child.token, starter: starter.token, project, title: "Phone app shell",
          harness: child.agent, running: true, run: "r", unread: true, lastTurn: Date.now() }],
      }]);
    });
    await page.getByTestId("machine-chip").filter({ hasText: "All" }).click();
    await expect(started).toHaveCount(1);
    await expect(page.getByTestId("elsewhere-row")).toHaveCount(0);
  });

  test("marks a started session on another machine, its name cut before the mark", async ({ page }, info) => {
    await open(page);
    await startIn(page, PROJECT);
    await page.evaluate(
      ({ cwd, shell }) =>
        (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
          id: "o-1",
          tool: "start",
          arguments: {
            project: shell,
            prompt: "Phone app shell and core seam, with a title long enough to be cut short in the list",
          },
          cwd,
          session: "session-1",
        }),
      { cwd: PROJECT, shell: SHELL },
    );
    await page.getByTestId("conduct-allow").click();
    const started = page.getByTestId("started-session");
    await expect(started).toHaveCount(1);
    const glyph = started.getByTestId("session-machine");
    await expect(glyph).toBeVisible();
    await expect(glyph).toHaveAttribute("title", "On Home MacBook");

    // The name is cut short, and the mark stands whole after it, inside the
    // row.
    const label = started.locator(".label");
    await expect.poll(() => cut(label)).toBe(true);
    const l = (await label.boundingBox())!;
    const g = (await glyph.boundingBox())!;
    const row = (await started.boundingBox())!;
    expect(g.x).toBeGreaterThanOrEqual(l.x + l.width);
    expect(g.x + g.width).toBeLessThanOrEqual(row.x + row.width);
    expect(Math.abs(g.y + g.height / 2 - (l.y + l.height / 2))).toBeLessThan(2);
    const pane = (await page.locator("[data-pane='sessions']").boundingBox())!;
    await page.screenshot({
      path: info.outputPath("started.png"),
      clip: { x: pane.x, y: pane.y, width: pane.width, height: Math.min(pane.height, 320) },
    });
  });
});

test.describe("a machine named as this one", () => {
  test("reads as the other one everywhere, and its Machines row says why", async ({ page }) => {
    await open(page, { name: "Ada's MacBook Pro" });
    await page.evaluate(() =>
      (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview({
        signedIn: true,
        login: "ada",
        keys: "held",
        sync: { state: "running" },
        machineName: "Ada's MacBook Pro",
      }),
    );
    await expect(page.locator(".host").first()).toHaveText("the other Ada's MacBook Pro");
    await startIn(page, SHELL);
    await expect(page.getByTestId("machine-readout")).toHaveText("the other Ada's MacBook Pro");
    await expect(page.getByTestId("machine-readout")).toHaveAttribute(
      "title",
      "Runs on the other Ada's MacBook Pro, through the relay",
    );
    await expect(page.getByTestId("session-machine")).toHaveAttribute("title", "On the other Ada's MacBook Pro");

    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-machines").click();
    const row = page.locator("[data-testid='machine-row'][data-device='d-home']");
    await expect(row.locator(".nm")).toHaveText("the other Ada's MacBook Pro");
    await expect(row.getByTestId("machine-line")).toHaveText(
      /^Online · same name as this (Mac|PC|computer), rename it to tell them apart · /,
    );
  });

  test("tells the two apart everywhere at once once this machine is renamed", async ({ page }) => {
    await open(page, { name: "Ada's MacBook Pro" });
    await page.evaluate(() => {
      const w = window as unknown as Record<string, (value: unknown) => void>;
      w.__setAccountOverview({ signedIn: true, login: "ada", keys: "held", sync: { state: "running" }, machineName: "Ada's MacBook Pro" });
      w.__setAccountMachines([
        { id: "d-here", label: "Ada's MacBook Pro", platform: "macos", version: "1.0.0", registered: 0, lastSeen: 0, current: true },
      ]);
    });
    await startIn(page, SHELL);
    await expect(page.getByTestId("machine-readout")).toHaveText("the other Ada's MacBook Pro");

    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-machines").click();
    const row = page.locator("[data-testid='machine-row'][data-device='d-home']");
    await expect(row.locator(".nm")).toHaveText("the other Ada's MacBook Pro");
    await page.getByTestId("machine-rename").click();
    await page.getByTestId("machine-name-field").fill("Work MacBook");
    await page.getByTestId("machine-name-field").press("Enter");

    await expect(page.getByTestId("this-machine-name")).toHaveText("Work MacBook");
    await expect(row.locator(".nm")).toHaveText("Ada's MacBook Pro");
    await expect(row.getByTestId("machine-line")).not.toContainText("same name");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("machine-readout")).toHaveText("Ada's MacBook Pro");
  });
});

test.describe("renaming another machine", () => {
  const signedIn = (page: Page) =>
    page.evaluate(() =>
      (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview({
        signedIn: true,
        login: "ada",
        keys: "held",
        sync: { state: "running" },
        machineName: "Ada's MacBook Pro",
      }),
    );

  test("settles a clash from the other machine's row, and every place takes its new name", async ({ page }, info) => {
    await page.setViewportSize({ width: 1100, height: 700 });
    await open(page, { name: "Ada's MacBook Pro", settings: { appearance: "dark", look: "modern", palette: "rose" } });
    await signedIn(page);
    await startIn(page, SHELL);
    await expect(page.getByTestId("machine-readout")).toHaveText("the other Ada's MacBook Pro");

    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-machines").click();
    const row = page.locator("[data-testid='machine-row'][data-device='d-home']");
    const rename = row.getByTestId("machine-row-rename");
    await expect(rename).toBeVisible();
    // Rename sits at the row's right end, level with its name.
    const r = (await row.boundingBox())!;
    const b = (await rename.boundingBox())!;
    expect(r.x + r.width - (b.x + b.width)).toBeLessThan(24);
    expect(b.y).toBeGreaterThanOrEqual(r.y);
    expect(b.y + b.height).toBeLessThanOrEqual(r.y + r.height);
    await row.screenshot({ path: info.outputPath("row.png") });

    await rename.click();
    const field = row.getByTestId("machine-name-field");
    await expect(field).toBeFocused();
    await expect(field).toHaveValue("Ada's MacBook Pro");
    // The whole name is chosen, so typing replaces it.
    expect(await field.evaluate((node: HTMLInputElement) => [node.selectionStart, node.selectionEnd])).toEqual([0, 17]);
    await expect(row.getByTestId("machine-name-line")).toHaveText("Return keeps it, Escape leaves it as it was");
    await expect(rename).toHaveCount(0);
    // This machine's own name stays as it is, with its Rename.
    await expect(page.getByTestId("this-machine-name")).toHaveText("Ada's MacBook Pro");
    await page.keyboard.type("Home MacBook");
    await row.screenshot({ path: info.outputPath("renaming.png") });

    await field.press("Enter");
    await expect(field).toHaveCount(0);
    await expect(row.locator(".nm")).toHaveText("Home MacBook");
    await expect(row.getByTestId("machine-line")).not.toContainText("same name");
    await expect(rename).toBeFocused();
    await expect(page.getByTestId("this-machine-name")).toHaveText("Ada's MacBook Pro");
    expect(await page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls)).toContainEqual([
      "machineRename",
      "Home MacBook",
      "d-home",
    ]);
    await row.screenshot({ path: info.outputPath("renamed.png") });

    await page.keyboard.press("Escape");
    await expect(page.getByTestId("machine-readout")).toHaveText("Home MacBook");
    await expect(page.getByTestId("session-machine")).toHaveAttribute("title", "On Home MacBook");
    await expect(page.locator(".host").first()).toHaveText("Home MacBook");
  });

  test("Escape leaves the other machine's name as it was, and Settings open", async ({ page }) => {
    await open(page, { name: "Ada's MacBook Pro" });
    await signedIn(page);
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-machines").click();
    const row = page.locator("[data-testid='machine-row'][data-device='d-home']");
    await row.getByTestId("machine-row-rename").click();
    await row.getByTestId("machine-name-field").fill("Home MacBook");
    await row.getByTestId("machine-name-field").press("Escape");
    await expect(row.getByTestId("machine-name-field")).toHaveCount(0);
    await expect(row.locator(".nm")).toHaveText("the other Ada's MacBook Pro");
    await expect(row.getByTestId("machine-row-rename")).toBeFocused();
    await expect(page.getByTestId("settings-machines")).toBeVisible();
  });

  test("a machine gone from the account says so under the field", async ({ page }) => {
    await open(page, { name: "Ada's MacBook Pro" });
    await signedIn(page);
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-machines").click();
    const row = page.locator("[data-testid='machine-row'][data-device='d-home']");
    await row.getByTestId("machine-row-rename").click();
    // The machine leaves the account while the field is open.
    await page.evaluate(() =>
      localStorage.setItem("fake.relay", JSON.stringify({ relay: { state: "connected" }, machines: [] })),
    );
    await row.getByTestId("machine-name-field").fill("Home MacBook");
    await row.getByTestId("machine-name-field").press("Enter");
    await expect(row.getByTestId("machine-name-error")).toHaveText(
      "The name didn't change: that machine is no longer in the account.",
    );
  });

  const machinesPage = async (page: Page, read: unknown) => {
    await open(page, { name: "Ada's MacBook Pro" });
    await signedIn(page);
    await page.evaluate((read) => (window as unknown as { __setRelay: (r: unknown) => void }).__setRelay(read), read);
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-machines").click();
  };
  const twoMachines = {
    relay: { state: "connected" },
    machines: [
      { device: "d-home", machine: "m-home", name: "Home MacBook", platform: "macos", state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: NOW },
      { device: "d-lab", machine: "m-lab", name: "Lab box", platform: "linux", state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: NOW },
    ],
  };
  const calls = (page: Page) =>
    page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls.filter((call) => call[0] === "machineRename"));

  test("a row that goes away while its name is typed sends nothing", async ({ page }) => {
    await machinesPage(page, relayWith("Home MacBook"));
    const row = page.locator("[data-testid='machine-row'][data-device='d-home']");
    await row.getByTestId("machine-row-rename").click();
    await page.keyboard.type("Home Mac");
    // The relay drops: no machine is listed while it is not connected.
    await page.evaluate(() =>
      (window as unknown as { __setRelay: (r: unknown) => void }).__setRelay({ relay: { state: "connecting" }, machines: [] }),
    );
    await expect(row).toHaveCount(0);
    await page.evaluate((read) => (window as unknown as { __setRelay: (r: unknown) => void }).__setRelay(read), relayWith("Home MacBook"));
    await expect(row.locator(".nm")).toHaveText("Home MacBook");
    await expect(row.getByTestId("machine-name-field")).toHaveCount(0);
    expect(await calls(page)).toEqual([]);
  });

  test("a name not taken from one row is said there while the next row's field stays open", async ({ page }) => {
    await machinesPage(page, twoMachines);
    await page.evaluate(() => {
      const w = window as unknown as { __holdRename: () => void; __setRenameFails: (t: string) => void };
      w.__holdRename();
      w.__setRenameFails("too many renames, try again later");
    });
    const home = page.locator("[data-testid='machine-row'][data-device='d-home']");
    const lab = page.locator("[data-testid='machine-row'][data-device='d-lab']");
    await home.getByTestId("machine-row-rename").click();
    await page.keyboard.type("Home Mac");
    // Clicking the next Rename takes the focus away, which keeps the name.
    await lab.getByTestId("machine-row-rename").click();
    const field = lab.getByTestId("machine-name-field");
    await expect(field).toBeFocused();
    await page.keyboard.type("Lab");
    await page.evaluate(() => (window as unknown as { __releaseRename: () => void }).__releaseRename());
    await expect(home.getByTestId("machine-row-error")).toHaveText(
      "The name didn't change: too many renames, try again later.",
    );
    await expect(field).toBeFocused();
    await expect(field).toHaveValue("Lab");
    expect(await calls(page)).toEqual([["machineRename", "Home Mac", "d-home"]]);
  });

  test("a name taken from one row leaves the next row's field open and focused", async ({ page }) => {
    await machinesPage(page, twoMachines);
    await page.evaluate(() => {
      (window as unknown as { __holdRename: () => void }).__holdRename();
    });
    const home = page.locator("[data-testid='machine-row'][data-device='d-home']");
    const lab = page.locator("[data-testid='machine-row'][data-device='d-lab']");
    await home.getByTestId("machine-row-rename").click();
    await page.keyboard.type("Home Mac");
    await page.keyboard.press("Enter");
    await lab.getByTestId("machine-row-rename").click();
    const field = lab.getByTestId("machine-name-field");
    await expect(field).toBeFocused();
    await page.evaluate(() => (window as unknown as { __releaseRename: () => void }).__releaseRename());
    await expect(home.locator(".nm")).toHaveText("Home Mac");
    await expect(field).toBeFocused();
    await expect(field).toBeEditable();
  });

  test("a closed machine's field is drawn in full, and each Rename is named for its machine", async ({ page }) => {
    await machinesPage(page, {
      relay: { state: "connected" },
      machines: [
        { device: "d-home", machine: "m-home", name: "Home MacBook", platform: "macos", state: "closed", choosable: false, chordVersion: "1.0.0", lastSeen: NOW },
      ],
    });
    const row = page.locator("[data-testid='machine-row'][data-device='d-home']");
    await expect(page.getByRole("button", { name: "Rename Home MacBook", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "Rename Ada's MacBook Pro", exact: true })).toBeVisible();
    await expect(row.locator(".s-name")).toHaveCSS("opacity", "0.55");
    await row.getByTestId("machine-row-rename").click();
    await expect(row.locator(".s-name")).toHaveCSS("opacity", "1");
    await expect(row.getByTestId("machine-name-field")).toHaveCSS("opacity", "1");
  });

  test("a name changed on another machine shows without opening Settings once the core reads it", async ({ page }) => {
    await open(page, { name: "Ada's MacBook Pro" });
    await signedIn(page);
    await startIn(page, SHELL);
    await expect(page.getByTestId("machine-readout")).toHaveText("the other Ada's MacBook Pro");
    // Another machine renamed it; the core read the machines again for the
    // device change on the feed and says so in the overview.
    await page.evaluate((read) => localStorage.setItem("fake.relay", JSON.stringify(read)), relayWith("Home MacBook"));
    await page.evaluate(() =>
      (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview({
        signedIn: true,
        login: "ada",
        keys: "held",
        sync: { state: "running" },
        machineName: "Ada's MacBook Pro",
        machinesRead: 1,
      }),
    );
    await expect(page.getByTestId("machine-readout")).toHaveText("Home MacBook");
    await expect(page.locator(".host").first()).toHaveText("Home MacBook");
  });
});

/** The frames as the mockup draws them, in the rose palette and the modern
    look, saved beside the test's output for a look against the mockup's. */
for (const appearance of ["dark", "light"] as const) {
  test(`draws the footer and the list as the mockup does, ${appearance}`, async ({ page }, info) => {
    await page.setViewportSize({ width: 1100, height: 700 });
    await open(page, { settings: { appearance, look: "modern", palette: "rose" } });
    await startIn(page, PROJECT);
    await startIn(page, SHELL);
    await expect(page.getByTestId("machine-readout")).toBeVisible();
    const footer = (await bar(page).boundingBox())!;
    await page.screenshot({
      path: info.outputPath(`footer-${appearance}.png`),
      clip: { x: 0, y: footer.y - 30, width: 640, height: footer.height + 30 },
    });
    const pane = (await page.locator("[data-pane='sessions']").boundingBox())!;
    await page.screenshot({
      path: info.outputPath(`list-${appearance}.png`),
      clip: { x: pane.x, y: pane.y, width: pane.width, height: Math.min(pane.height, 320) },
    });
    // Nothing on the bar or the rows takes a colour of its own: the name
    // takes the bar's ink and the glyph the faint ink of the appearance.
    expect(await color(page.getByTestId("machine-readout"))).toBe(await token(page, "--ink"));
    expect(await color(page.getByTestId("session-machine"))).toBe(await token(page, "--ink-3"));
  });
}
