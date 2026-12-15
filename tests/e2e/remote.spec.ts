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
