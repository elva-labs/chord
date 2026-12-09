import { expect, test, type Page } from "@playwright/test";
import { dropped, installFakeCore, remoteCalls, startNew, tellRemote } from "./fake";

/**
 * A project on another machine. The fake core plays two ways in: `lab`,
 * which the user's own ssh setup already reaches, and a token from a
 * machine's `chord-remote connect`.
 */

const SESSIONS = "section[data-pane='sessions']";

async function open(page: Page) {
  await installFakeCore(page, { open: [] });
  await page.goto("/");
  await page.getByTestId("sessions-menu").click();
  await page.getByTestId("open-remote").click();
  await expect(page.getByTestId("remote")).toBeVisible();
}

test.describe("a remote project", () => {
  test("pairs by a pasted token and opens a folder there", async ({ page }) => {
    await open(page);
    const token = page.getByTestId("remote-token");
    await expect(token).toBeFocused();
    await token.fill("awb1.demo");
    await page.getByTestId("remote-pair").click();

    await expect(page.getByTestId("remote").locator("h2")).toHaveText(
      "On ada@lab.example",
    );
    await expect(page.getByTestId("remote-path")).toHaveText("/home/ada");
    await expect(page.getByTestId("remote-dir")).toHaveText(["dev", "notes"]);
    await page.getByTestId("remote-dir").filter({ hasText: "dev" }).click();
    await page.getByTestId("remote-dir").filter({ hasText: "demo" }).click();
    await page.getByTestId("remote-open").click();

    await expect(page.getByTestId("remote")).toHaveCount(0);
    await expect(page.locator(SESSIONS)).toContainText("demo");
    await expect(page.getByTestId("project-host")).toHaveText(
      "ada@lab.example",
    );
    const stored = await page.evaluate(() =>
      localStorage.getItem("chord.workspace"),
    );
    expect(stored).toContain("ssh://ada@lab.example/home/ada/dev/demo");
  });

  test("says what is wrong with a token, before and after sending it", async ({
    page,
  }) => {
    await open(page);
    await page.getByTestId("remote-pair").click();
    await expect(page.getByTestId("remote-error")).toHaveText(
      "Paste what the machine printed.",
    );
    await page.getByTestId("remote-token").fill("not a token");
    await page.getByTestId("remote-pair").click();
    await expect(page.getByTestId("remote-error")).toContainText("not a token");
    await page.getByTestId("remote-token").fill("awb1.cutoff");
    await page.getByTestId("remote-pair").click();
    await expect(page.getByTestId("remote-error")).toContainText("not whole");
  });

  test("connects to a host the ssh setup knows, going up and down its folders", async ({
    page,
  }) => {
    await open(page);
    await page.getByTestId("remote-host").fill("lab");
    await page.getByTestId("remote-connect").click();
    await expect(page.getByTestId("remote-path")).toHaveText("/home/ada");
    await page.getByTestId("remote-dir").filter({ hasText: "dev" }).click();
    await expect(page.getByTestId("remote-path")).toHaveText("/home/ada/dev");
    await page.getByTestId("remote-up").click();
    await expect(page.getByTestId("remote-path")).toHaveText("/home/ada");
    await page.getByTestId("remote-open").click();
    await expect(page.getByTestId("project-host")).toHaveText("lab");
  });

  test("says so for a host it cannot reach, and closes on Escape and the scrim", async ({
    page,
  }) => {
    await open(page);
    await page.getByTestId("remote-connect").click();
    await expect(page.getByTestId("remote-error")).toHaveText(
      "Say which host.",
    );
    await page.getByTestId("remote-host").fill("nowhere");
    await page.getByTestId("remote-connect").click();
    await expect(page.getByTestId("remote-error")).toContainText(
      "Could not resolve hostname nowhere",
    );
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
    await expect(page.getByTestId("remote-token")).toBeFocused();
  });

  test("a connection going away leaves its sessions waiting, dimmed, until it is back", async ({
    page,
  }) => {
    await installFakeCore(page, { open: ["ssh://lab/home/ada/dev/demo"] });
    await page.goto("/");
    await page.getByTestId("new-session").click();
    await startNew(page);
    const row = page.getByTestId("session-row");
    await expect(row).toHaveCount(1);

    await tellRemote(page, dropped("lab"));
    await expect(row.getByTestId("session-off")).toHaveText("Reconnecting");
    const dimmed = await row.evaluate((el) => Number(getComputedStyle(el).opacity));
    expect(dimmed).toBeLessThan(1);
    // The first try runs at once and says nothing more.
    await expect(page.getByTestId("reach-line")).toHaveCount(0);

    await tellRemote(page, dropped("lab", { tries: 1, trying: false, nextIn: 20_000 }));
    const line = page.getByTestId("reach-line");
    await expect(line).toBeVisible();
    await expect(line).toContainText("Can't reach lab. Its sessions keep running there.");
    await expect(page.getByTestId("reach-status")).toHaveText(/Next try in (20|19) s/);
    // It sits right under its project's row.
    const head = await page.locator('[data-row="project:ssh://lab/home/ada/dev/demo"]').boundingBox();
    const under = await line.boundingBox();
    expect(under!.y).toBeGreaterThanOrEqual(head!.y + head!.height - 1);
    expect(under!.y).toBeLessThan(head!.y + head!.height + 12);

    await page.getByTestId("reach-action").click();
    expect(await remoteCalls(page)).toContain("retry lab");
    await expect(page.getByTestId("reach-status")).toHaveText("Trying now");
    await expect(page.getByTestId("reach-action")).toBeDisabled();

    await tellRemote(page, { host: "lab", state: "connected", resumed: true, ended: [] });
    await expect(page.getByTestId("reach-line")).toHaveCount(0);
    await expect(row.getByTestId("session-off")).toHaveCount(0);
    expect(await row.evaluate((el) => Number(getComputedStyle(el).opacity))).toBe(1);
  });
});

// The projects are ordered by when the user last used each. The window
// putting one in front as it opens, or an agent asking to show something
// in one, is not the user using it, and moves nothing.
test.describe("when each project was last used", () => {
  const REMOTE = "ssh://lab/srv/remote";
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
