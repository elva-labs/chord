import { expect, test, type Page } from "@playwright/test";
import { dropped, installFakeCore, remoteCalls, startNew, tellRemote } from "./fake";

// A project on another machine whose connection comes and goes: the
// sessions there run on, kept by the machine. The window dims what it
// cannot reach, says why, lets the user let go of the machine or stop
// what runs there, and on return carries on or reads each session again.

const HOST = "lab";
const PROJECT = `ssh://${HOST}/home/ada/dev/demo`;
const H = "int-1";

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

/** An integrated session in the remote project, on screen. */
async function conversation(page: Page) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
}

/** A terminal session in the remote project, on screen. */
async function terminal(page: Page) {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await page.getByTestId("new-session").click();
  await startNew(page);
  await expect(page.getByTestId("session-row")).toHaveCount(1);
}

async function menu(page: Page) {
  await page.locator(`[data-row="project:${PROJECT}"]`).hover();
  await page.getByTestId("project-more").click();
  await expect(page.getByTestId("project-menu")).toBeVisible();
}

test.describe("a conversation on a machine out of reach", () => {
  test("stays readable, takes no message and says why, beside its title too", async ({ page }) => {
    await conversation(page);
    await page.getByTestId("composer-input").fill("Run the suite");
    await page.keyboard.press("Enter");
    await tellRemote(page, dropped(HOST));
    await expect(page.getByTestId("pane-off")).toHaveText("Reconnecting");
    const field = page.getByTestId("composer-input");
    await expect(field).toHaveAttribute("placeholder", "Reconnecting to lab. You can write once it is back.");
    await expect(field).toHaveAttribute("readonly", "");
    // No banner over the conversation: what was said is still there.
    await expect(page.getByTestId("conversation-thread").or(page.locator("[data-testid='thread']"))).toContainText(
      "Run the suite",
    );

    const changes = page.locator("section[data-pane='changes'] .split");
    const faded = () => changes.evaluate((el) => Number(getComputedStyle(el).opacity));
    expect(await faded()).toBeLessThan(1);

    await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [] });
    await expect(page.getByTestId("pane-off")).toHaveCount(0);
    expect(await faded()).toBe(1);
    await expect(field).not.toHaveAttribute("readonly", "");
    await expect(page.getByTestId("read-again")).toHaveCount(0);
  });

  test("is read again from the machine when it could not send what was missed, and says so", async ({ page }) => {
    await conversation(page);
    await page.getByTestId("composer-input").fill("Run the suite");
    await page.keyboard.press("Enter");
    await tellRemote(page, dropped(HOST));
    await tellRemote(page, {
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: { integrated: [{ id: H, sessionId: null }], stopped: [] },
      ended: [],
    });
    const line = page.getByTestId("read-again");
    await expect(line).toHaveText("Read again from lab");
    await expect(line).toBeVisible();
    await expect(page.getByTestId("composer-input")).not.toHaveAttribute("readonly", "");
  });

  test("that ended while away says so on its row and its foot, with Resume", async ({ page }) => {
    await conversation(page);
    await tellRemote(page, dropped(HOST));
    await tellRemote(page, {
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: { integrated: [], stopped: [] },
      ended: [],
    });
    await expect(page.getByTestId("session-away")).toHaveText("Ended while disconnected");
    await expect(page.getByTestId("session-ended")).toContainText("Ended on lab while Chord was away.");
    await expect(page.getByTestId("resume-session")).toBeVisible();
  });

  test("that the idle limit stopped says so", async ({ page }) => {
    await conversation(page);
    await tellRemote(page, dropped(HOST));
    await tellRemote(page, {
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: { integrated: [], stopped: [{ id: H, kind: "integrated", limit: 43_200 }] },
      ended: [],
    });
    await expect(page.getByTestId("session-away")).toHaveText("Stopped after 12 h idle");
    await expect(page.getByTestId("session-ended")).toContainText("Stopped on lab after 12 h with no window open.");
  });
});

test.describe("a terminal on a machine out of reach", () => {
  test("takes no typing and says why along its foot", async ({ page }) => {
    await terminal(page);
    await tellRemote(page, dropped(HOST));
    const strip = page.getByTestId("terminal-off");
    await expect(strip).toHaveText("Reconnecting to lab. Typing is off until it is back.");
    await expect(strip).toBeVisible();
    await page.locator(".xterm").first().click();
    await page.keyboard.type("ls");
    const written = await page.evaluate(
      () => (window as unknown as { __written?: [string, string][] }).__written ?? [],
    );
    expect(written.filter(([, data]) => data.includes("l"))).toEqual([]);
    await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [] });
    await expect(strip).toHaveCount(0);
  });

  test("whose earlier output the machine no longer keeps says so atop it", async ({ page }) => {
    await terminal(page);
    const id = await page.evaluate(
      () => ((window as unknown as { __spawns: { ptyId: string }[] }).__spawns.at(-1) as { ptyId: string }).ptyId,
    );
    expect(id).toBe(`ssh://${HOST}#pty-1`);
    await page.evaluate((pty) => (window as unknown as { __ptyTruncated: (id: string) => void }).__ptyTruncated(pty), id);
    const kept = page.getByTestId("terminal-kept");
    await expect(kept).toHaveText("Earlier output is no longer kept on lab");
    const box = await kept.boundingBox();
    const term = await page.getByTestId("terminal").first().boundingBox();
    expect(Math.abs(box!.y - term!.y)).toBeLessThan(2);
  });

  test("that ended while away ends, saying so", async ({ page }) => {
    await terminal(page);
    await tellRemote(page, dropped(HOST));
    await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [`ssh://${HOST}#pty-1`] });
    await expect(page.getByTestId("session-away")).toHaveText("Ended while disconnected");
  });
});

test.describe("letting go of a machine", () => {
  test("Disconnect keeps the rows, dimmed, with Connect and no countdown", async ({ page }) => {
    await terminal(page);
    await menu(page);
    await expect(page.getByTestId("project-menu-disconnect")).toContainText("Disconnect from lab");
    await expect(page.getByTestId("project-menu-disconnect")).toContainText("Leave its sessions running there.");
    await page.getByTestId("project-menu-disconnect").click();
    expect(await remoteCalls(page)).toContain(`disconnect ${HOST}`);
    await expect(page.getByTestId("session-off")).toHaveText("Disconnected");
    const line = page.getByTestId("reach-line");
    await expect(line).toContainText("Disconnected from lab. Its sessions keep running there.");
    await expect(page.getByTestId("reach-status")).toHaveCount(0);
    await expect(page.getByTestId("reach-action")).toHaveText("Connect");
    await page.getByTestId("reach-action").click();
    expect(await remoteCalls(page)).toContain(`retry ${HOST}`);
    await expect(page.getByTestId("session-off")).toHaveText("Reconnecting");
  });

  test("Stop sessions asks first, counting what stops, with Cancel holding the keyboard", async ({ page }) => {
    await terminal(page);
    await menu(page);
    await expect(page.getByTestId("project-menu-stop-sessions")).toContainText("End its 1 session there.");
    await page.getByTestId("project-menu-stop-sessions").click();
    const sheet = page.getByTestId("stop-sessions");
    await expect(sheet).toContainText("Stop 1 session on lab?");
    await expect(page.getByTestId("stop-sessions-cancel")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(sheet).toHaveCount(0);
    expect(await remoteCalls(page)).not.toContain(`stop ${HOST}`);

    await menu(page);
    await page.getByTestId("project-menu-stop-sessions").click();
    await page.getByTestId("stop-sessions-confirm").click();
    await expect(sheet).toHaveCount(0);
    expect(await remoteCalls(page)).toContain(`stop ${HOST}`);
  });
});

test.describe("quitting with sessions running on a machine", () => {
  test("says they keep running there, and offers to stop them first", async ({ page }) => {
    await conversation(page);
    await page.getByTestId("composer-input").fill("Run the suite");
    await page.keyboard.press("Enter");
    await agent(page, `f.startTurn("${H}");`);
    await page.evaluate(() => (window as unknown as { __quit: () => void }).__quit());
    const sheet = page.getByTestId("close-window");
    await expect(sheet).toContainText("Quit with 1 session running on lab?");
    await expect(sheet).toContainText("It keeps running on lab, and Chord picks it up when it opens again.");
    await expect(page.getByTestId("close-window-confirm")).toHaveText("Quit");
    await expect(page.getByTestId("close-window-stop-remote")).toHaveText("Stop them and quit");
    await page.getByTestId("close-window-stop-remote").click();
    expect(await remoteCalls(page)).toContain(`stop ${HOST}`);
  });
});
