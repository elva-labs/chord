import { expect, test, type Page } from "@playwright/test";
import { dropped, installFakeCore, remoteCalls, startNew, tellRemote } from "./fake";

/**
 * A project on another machine, reached through the account. The fake core
 * lists the machines a test puts in `fake.relay`.
 */

const SESSIONS = "section[data-pane='sessions']";

const LAB = {
  relay: { state: "connected" },
  machines: [
    {
      device: "d-lab",
      machine: "m-lab",
      name: "lab",
      platform: "linux",
      state: "online",
      choosable: true,
      chordVersion: "1.0.0",
      lastSeen: Math.floor(Date.now() / 1000),
    },
  ],
};

async function open(page: Page) {
  await installFakeCore(page, { open: [] });
  await page.addInitScript((read) => localStorage.setItem("fake.relay", JSON.stringify(read)), LAB);
  await page.goto("/");
  await page.getByTestId("sessions-menu").click();
  await page.getByTestId("open-remote").click();
  await expect(page.getByTestId("remote")).toBeVisible();
}

test.describe("a remote project", () => {
  test("goes up and down a machine's folders, and opens the one shown", async ({ page }) => {
    await open(page);
    await page.getByTestId("relay-machine").click();
    await expect(page.getByTestId("remote-path")).toHaveText("/home/ada");
    await expect(page.getByTestId("remote-dir")).toHaveText(["dev", "notes"]);
    await page.getByTestId("remote-dir").filter({ hasText: "dev" }).click();
    await expect(page.getByTestId("remote-path")).toHaveText("/home/ada/dev");
    await page.getByTestId("remote-up").click();
    await expect(page.getByTestId("remote-path")).toHaveText("/home/ada");
    await page.getByTestId("remote-open").click();
    await expect(page.getByTestId("project-host")).toHaveText("lab");
  });

  test("says so for a machine it cannot open, and closes on Escape and the scrim", async ({ page }) => {
    await open(page);
    // The account let go of the machine after it was listed.
    await page.evaluate(() => localStorage.setItem("fake.relay", JSON.stringify({ relay: { state: "connected" }, machines: [] })));
    await page.getByTestId("relay-machine").click();
    await expect(page.getByTestId("remote-error")).toContainText("d-lab is not there to open");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("remote")).toHaveCount(0);
    await page.getByTestId("sessions-menu").click();
    await page.getByTestId("open-remote").click();
    await page.getByTestId("remote-scrim").click({ position: { x: 5, y: 5 } });
    await expect(page.getByTestId("remote")).toHaveCount(0);
  });

  test("is reached from the keyboard, on the sessions pane's cursor", async ({
    page,
  }) => {
    await installFakeCore(page, { open: [] });
    await page.goto("/");
    await expect(page.getByTestId("empty-open")).toBeVisible();
    await page.keyboard.press("ControlOrMeta+1");
    await page.keyboard.press("Home");
    await expect(page.getByTestId("project-sort")).toHaveClass(/cursor/);
    // The sort, then the menu beside it on the title's row.
    await page.keyboard.press("ArrowDown");
    await expect(page.getByTestId("sessions-menu")).toHaveClass(/cursor/);
    // Enter opens the menu, and the arrows walk its items.
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("sessions-menu-items")).toBeVisible();
    await page.keyboard.press("ArrowDown");
    await expect(page.getByTestId("new-project")).toHaveClass(/at/);
    await page.keyboard.press("ArrowDown");
    await expect(page.getByTestId("open-remote")).toHaveClass(/at/);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("sessions-menu-items")).toHaveCount(0);
    await expect(page.getByTestId("remote")).toBeVisible();
  });

  test("a connection going away leaves its sessions waiting, dimmed, until it is back", async ({
    page,
  }) => {
    await installFakeCore(page, { open: ["chord://lab/home/ada/dev/demo"] });
    await page.goto("/");
    await page.getByTestId("new-session").click();
    await startNew(page);
    const row = page.getByTestId("session-row");
    await expect(row).toHaveCount(1);

    await tellRemote(page, dropped("chord://lab"));
    await expect(row.getByTestId("session-off")).toHaveText("Reconnecting");
    const dimmed = await row.evaluate((el) => Number(getComputedStyle(el).opacity));
    expect(dimmed).toBeLessThan(1);
    // The first try runs at once and says nothing more.
    await expect(page.getByTestId("reach-line")).toHaveCount(0);

    await tellRemote(page, dropped("chord://lab", { tries: 1, trying: false, nextIn: 20_000 }));
    const line = page.getByTestId("reach-line");
    await expect(line).toBeVisible();
    await expect(line).toContainText("Can't reach lab. Its sessions keep running there.");
    await expect(page.getByTestId("reach-status")).toHaveText(/Next try in (20|19) s/);
    // It sits right under its project's row.
    const head = await page.locator('[data-row="project:chord://lab/home/ada/dev/demo"]').boundingBox();
    const under = await line.boundingBox();
    expect(under!.y).toBeGreaterThanOrEqual(head!.y + head!.height - 1);
    expect(under!.y).toBeLessThan(head!.y + head!.height + 12);

    await page.getByTestId("reach-action").click();
    expect(await remoteCalls(page)).toContain("retry chord://lab");
    await expect(page.getByTestId("reach-status")).toHaveText("Trying now");
    await expect(page.getByTestId("reach-action")).toBeDisabled();

    await tellRemote(page, { host: "chord://lab", state: "connected", resumed: true, ended: [] });
    await expect(page.getByTestId("reach-line")).toHaveCount(0);
    await expect(row.getByTestId("session-off")).toHaveCount(0);
    expect(await row.evaluate((el) => Number(getComputedStyle(el).opacity))).toBe(1);
  });
});

test.describe("a project kept from ssh", () => {
  const KEPT = "ssh://ada@lab/home/ada/dev/demo";
  const HERE = "/home/ada/dev/alpha";
  const stored = (page: Page) =>
    page.evaluate(() => JSON.parse(localStorage.getItem("chord.workspace") ?? "null") as { open: string[]; active: string | null });

  async function boot(page: Page, open = [KEPT, HERE]) {
    await installFakeCore(page, { open });
    await page.goto("/");
    await expect(page.getByTestId("leftover-project")).toBeVisible();
  }

  test("stays listed with what to do, below the projects that open, and nothing else under it", async ({ page }) => {
    await boot(page);
    const kept = page.getByTestId("leftover-project");
    await expect(kept).toContainText("demo");
    await expect(kept.getByTestId("project-host")).toHaveText("lab");
    await expect(kept).toContainText("Chord no longer uses ssh. Run chord-remote sign-in on lab");
    await expect(kept.getByRole("button")).toHaveText(["Remove"]);
    await expect(page.locator(`[data-row="project:${HERE}"]`)).toHaveClass(/on/);
    const pane = (await page.locator(SESSIONS).boundingBox())!;
    const above = (await page.locator(`[data-row="project:${HERE}"]`).boundingBox())!;
    const at = (await kept.boundingBox())!;
    expect(at.y).toBeGreaterThanOrEqual(above.y + above.height);
    expect(at.x).toBeGreaterThanOrEqual(pane.x);
    expect(at.x + at.width).toBeLessThanOrEqual(pane.x + pane.width);
  });

  test("goes for good on Remove", async ({ page }) => {
    await boot(page);
    expect((await stored(page)).open).toEqual([HERE, KEPT]);
    await page.getByTestId("leftover-remove").click();
    await expect(page.getByTestId("leftover-project")).toHaveCount(0);
    expect((await stored(page)).open).toEqual([HERE]);
  });

  test("is listed where it is the only one, and removed from the keyboard", async ({ page }) => {
    await boot(page, [KEPT]);
    await page.keyboard.press("ControlOrMeta+1");
    await page.keyboard.press("Home");
    // The sort, the menu, Go to and New session come before it.
    for (let at = 0; at < 4; at++) await page.keyboard.press("ArrowDown");
    await expect(page.locator(`[data-row="leftover:${KEPT}"]`)).toHaveClass(/cursor/);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("leftover-project")).toHaveCount(0);
    expect((await stored(page)).open).toEqual([]);
  });
});

// The projects are ordered by when the user last used each. The window
// putting one in front as it opens, or an agent asking to show something
// in one, is not the user using it, and moves nothing.
test.describe("when each project was last used", () => {
  const REMOTE = "chord://lab/srv/remote";
  const A = "/home/ada/dev/alpha";
  const B = "/home/ada/dev/beta";
  const HOUR = 3600 * 1000;
  const heads = (page: Page) =>
    page.locator(SESSIONS).locator("[data-row^='project:'] .name");

  test("stays as it was while the window opens, a remote project answering late", async ({
    page,
  }) => {
    await installFakeCore(page, {
      open: [REMOTE, A, B],
      active: REMOTE,
      used: { [A]: HOUR, [REMOTE]: 2 * HOUR, [B]: 3 * HOUR },
      held: [REMOTE],
    });
    await page.goto("/");
    // Alpha is in front while the remote project waits for its machine.
    await expect(heads(page)).toHaveText(["alpha", "beta"]);
    await expect(page.locator(`[data-row="project:${A}"]`)).toHaveClass(/on/);

    await page.evaluate((path) => {
      (window as unknown as { __describe: (path: string) => void }).__describe(path);
    }, REMOTE);
    await expect(page.locator(`[data-row="project:${REMOTE}"]`)).toHaveClass(/on/);
    await expect(heads(page)).toHaveText(["alpha", "remote", "beta"]);
  });

  test("stays as it was when an agent shows something in another project", async ({
    page,
  }) => {
    await installFakeCore(page, {
      open: [A, B, REMOTE],
      used: { [A]: HOUR, [REMOTE]: 2 * HOUR, [B]: 3 * HOUR },
    });
    await page.goto("/");
    await expect(heads(page)).toHaveText(["alpha", "remote", "beta"]);
    await page.evaluate((cwd) => {
      (window as unknown as { __showRequest: (request: unknown) => void }).__showRequest({
        path: `${cwd}/src/main.rs`,
        from: 1,
        to: 1,
        note: null,
        cwd,
      });
    }, B);
    await expect(page.locator(`[data-row="project:${B}"]`)).toHaveClass(/on/);
    await expect(heads(page)).toHaveText(["alpha", "remote", "beta"]);
  });
});

test.describe("new projects", () => {
  test("starts beside the latest local project and creates in the picked folder on Return", async ({ page }) => {
    await installFakeCore(page, { open: ["/work/api"] });
    await page.goto("/");
    await expect(page.getByTestId("project-head")).toContainText("api");
    await page.evaluate(() => localStorage.setItem("fake.pickedFolder", "/other"));
    await page.getByTestId("sessions-menu").click();
    await page.getByTestId("new-project").click();
    await expect(page.getByTestId("remote").locator("h2")).toHaveText(/On this (Mac|PC|computer)/);
    await expect(page.getByTestId("project-choice-clone")).toBeVisible();
    const field = page.getByTestId("project-name");
    await expect(field).toBeFocused();
    await expect(page.getByTestId("project-create")).toBeDisabled();
    await expect(page.getByTestId("project-place")).toHaveText("/work");
    await field.fill("web");
    await page.getByTestId("project-change").click();
    await expect(page.getByTestId("project-place")).toHaveText("/other");
    await expect(field).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("remote")).toHaveCount(0);
    await expect(page.getByTestId("project-head").filter({ hasText: "web" })).toBeVisible();
    expect(await remoteCalls(page)).toContain("create /other/web");
  });

  test("opens from Commands and hands the keyboard back on Escape", async ({ page }) => {
    await installFakeCore(page, { open: [] });
    await page.goto("/");
    await expect(page.getByTestId("empty-open")).toBeVisible();
    await page.keyboard.press("ControlOrMeta+1");
    await page.keyboard.press("ControlOrMeta+Shift+P");
    await page.getByTestId("palette-field").fill("new project");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("project-name")).toBeFocused();
    await expect(page.getByTestId("project-place")).toHaveText("~");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("remote")).toHaveCount(0);
    await expect(page.getByTestId("sessions-nav")).toBeFocused();
  });

  test("walks the remote folders with the keyboard, goes back and uses one", async ({ page }) => {
    await open(page);
    await page.getByTestId("relay-machine").click();
    const first = page.getByTestId("remote-dir").first();
    await expect(first).toBeFocused();
    await page.keyboard.press("Shift+Tab");
    await expect(page.getByTestId("project-choice-open")).toBeFocused();
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("Enter");
    const field = page.getByTestId("project-name");
    await expect(field).toBeFocused();
    await field.fill("shop-api");
    await page.getByTestId("project-change").click();
    await expect(first).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(page.getByTestId("remote-dir").last()).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("remote-path")).toHaveText(/\/notes$/);
    await page.getByTestId("project-back").click();
    await expect(page.getByTestId("project-place")).toHaveText("~");
    await page.getByTestId("project-change").click();
    await expect(first).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("remote-path")).toHaveText(/\/dev$/);
    await page.getByTestId("remote-open").click();
    await expect(field).toBeFocused();
    await expect(page.getByTestId("project-place")).toHaveText("~/dev");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("project-host")).toHaveText("lab");
    await expect(page.getByTestId("project-head")).toContainText("shop-api");
    expect(await remoteCalls(page)).toContain("create chord://m-lab/home/ada/dev/shop-api");
  });

  test("offers to open a taken folder below the form", async ({ page }) => {
    await open(page);
    await page.evaluate(() => localStorage.setItem("fake.taken", "chord://m-lab/home/ada/dev"));
    await page.getByTestId("relay-machine").click();
    await page.getByTestId("project-choice-new").click();
    await page.getByTestId("project-name").fill("  dev ");
    await page.evaluate(() => localStorage.setItem("fake.holdCreate", "yes"));
    await page.getByTestId("project-create").click();
    await expect(page.getByTestId("project-create")).toHaveText("Creating…");
    await expect(page.getByTestId("project-create")).toBeDisabled();
    await page.evaluate(() => window.dispatchEvent(new Event("finish-create")));
    const error = page.getByTestId("project-taken");
    await expect(error).toHaveText("There is already a folder called dev there.");
    await expect(page.getByTestId("project-name")).toHaveValue("dev");
    await expect(page.getByTestId("project-create")).toHaveText("Create and open");
    await expect(page.getByTestId("project-create")).toBeDisabled();
    const existing = page.getByTestId("project-open-existing");
    expect((await error.boundingBox())!.y).toBeGreaterThan((await page.getByTestId("project-place").boundingBox())!.y);
    expect((await existing.boundingBox())!.x).toBeLessThan((await page.getByTestId("project-create").boundingBox())!.x);
    await existing.click();
    await expect(page.getByTestId("project-head")).toContainText("dev");
  });

  test("keeps a failed creation editable without offering to open a file", async ({ page }) => {
    await installFakeCore(page, { open: [] });
    await page.goto("/");
    await page.evaluate(() => localStorage.setItem("fake.createError", "The name notes is already taken."));
    await page.getByTestId("sessions-menu").click();
    await page.getByTestId("new-project").click();
    const name = page.getByTestId("project-name");
    await name.fill("notes");
    await name.press("Enter");
    await expect(page.getByTestId("remote-error")).toHaveText("The name notes is already taken.");
    await expect(page.getByTestId("project-open-existing")).toHaveCount(0);
    await expect(name).toBeFocused();
    await name.fill("notes-app");
    await expect(page.getByTestId("remote-error")).toHaveCount(0);
  });

  test("shows the update failure and lets a desktop explain how to update it", async ({ page }) => {
    await open(page);
    await page.evaluate((lab) => {
      localStorage.setItem("fake.relay", JSON.stringify(lab));
      localStorage.setItem("fake.relayUpdate", JSON.stringify({ "d-lab": { error: "No answer." } }));
    }, { ...LAB, machines: [{ ...LAB.machines[0], canCreateProject: false }] });
    await page.getByTestId("relay-machine").click();
    await page.getByTestId("project-choice-new").click();
    const update = page.getByTestId("project-update-there");
    await update.click();
    await expect(page.getByTestId("remote-error")).toHaveText("No answer.");
    await page.evaluate(() => localStorage.setItem("fake.relayUpdate", JSON.stringify({ "d-lab": { desktop: true } })));
    await update.click();
    await expect(page.getByTestId("project-update")).toContainText("Update Chord on lab");
    await expect(page.getByTestId("remote-error")).toHaveCount(0);
    await expect(update).toHaveCount(0);
    await expect(page.getByTestId("project-machines")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("relay-machine")).toBeFocused();
  });

  test("returns to the machine list by keyboard after updating a server", async ({ page }) => {
    await open(page);
    await page.evaluate((lab) => localStorage.setItem("fake.relay", JSON.stringify(lab)), {
      ...LAB, machines: [{ ...LAB.machines[0], canCreateProject: false }],
    });
    await page.getByTestId("relay-machine").click();
    await page.getByTestId("project-choice-new").click();
    await page.getByTestId("project-update-there").click();
    await expect(page.getByTestId("project-update")).toContainText("Updated to Chord");
    await expect(page.getByTestId("project-machines")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("relay-machine")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("remote-dir").first()).toBeFocused();
  });

  test("offers home when the chosen folder disappears", async ({ page }) => {
    await open(page);
    await page.getByTestId("relay-machine").click();
    await page.getByTestId("project-choice-new").click();
    await page.getByTestId("project-name").fill("shop");
    await page.getByTestId("project-change").click();
    await page.getByTestId("remote-dir").first().click();
    await page.getByTestId("remote-open").click();
    await expect(page.getByTestId("project-place")).toHaveText("~/dev");
    await page.evaluate(() => localStorage.setItem("fake.missingDir", "chord://m-lab/home/ada/dev"));
    await page.getByTestId("project-change").click();
    await expect(page.getByTestId("remote-error")).toContainText("moved or been deleted");
    await expect(page.getByTestId("remote-path")).toHaveText("/home/ada");
    await expect(page.getByTestId("remote-dir").first()).toBeFocused();
    await page.getByTestId("remote-open").click();
    await expect(page.getByTestId("project-name")).toBeFocused();
    await expect(page.getByTestId("project-name")).toHaveValue("shop");
    await expect(page.getByTestId("project-place")).toHaveText("~");
    await expect(page.getByTestId("remote-error")).toHaveCount(0);
  });

  test("a machine without creation still opens folders", async ({ page }) => {
    await open(page);
    await page.evaluate((lab) => localStorage.setItem("fake.relay", JSON.stringify(lab)), {
      ...LAB, machines: [{ ...LAB.machines[0], canCreateProject: false }],
    });
    await page.getByTestId("relay-machine").click();
    await page.getByTestId("project-choice-new").click();
    await expect(page.getByTestId("project-update")).toContainText("lab has Chord 1.0.0");
    await expect(page.getByTestId("project-update-there")).toBeVisible();
    await expect(page.getByTestId("project-create")).toHaveCount(0);
    await page.getByTestId("project-choice-open").click();
    await page.getByTestId("remote-open").click();
    await expect(page.getByTestId("project-host")).toHaveText("lab");
  });
});

test("an unreachable folded project shows its last known work without breathing", async ({ page }) => {
  await installFakeCore(page, { open: ["chord://lab/work/demo"] });
  await page.goto("/");
  await page.getByTestId("new-session").click();
  await startNew(page);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  await page.evaluate(() => (window as unknown as { __sessionEvent: (e: unknown) => void })
    .__sessionEvent({ sessionId: "session-1", kind: "prompt" }));
  await page.getByTestId("project-fold").click();
  const mark = page.getByTestId("project-summary");
  await expect(mark).toHaveAttribute("title", "1 working");
  await tellRemote(page, dropped("chord://lab"));
  await expect(mark).toHaveAttribute("title", "Can't reach lab, 1 working when last seen");
  await expect(mark.locator(".dot")).toHaveCSS("animation-name", "none");
  await expect(mark.locator(".dot")).toHaveCSS("opacity", "0.5");
});
