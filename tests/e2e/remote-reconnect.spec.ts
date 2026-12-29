import { expect, test, type Page } from "@playwright/test";
import { dropped, installFakeCore, remoteCalls, sessionRowOf, startNew, tellRemote } from "./fake";

// A project on another machine whose connection comes and goes: the
// sessions there run on, kept by the machine. The window dims what it
// cannot reach, says why, lets the user let go of the machine or stop
// what runs there, and on return carries on or reads each session again.

const HOST = "chord://lab";
const PROJECT = `${HOST}/home/ada/dev/demo`;
const H = "int-1";

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

/** An integrated session in the remote project, on screen. */
async function conversation(page: Page, open: string[] = [PROJECT]) {
  await installFakeCore(page, { open, settings: { integrated: ["claude-code"] } });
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

  test("stops saying it works and takes no stop while the machine is away", async ({ page }) => {
    await conversation(page);
    await page.getByTestId("composer-input").fill("Run the suite");
    await page.keyboard.press("Enter");
    await agent(page, `f.startTurn("${H}"); f.think("${H}", "Running the suite");`);
    await expect(page.getByTestId("stop")).toBeVisible();
    await expect(page.getByTestId("now")).toBeVisible();
    await tellRemote(page, dropped(HOST));
    await expect(page.getByTestId("stop")).toHaveCount(0);
    await expect(page.getByTestId("send")).toBeDisabled();
    await expect(page.getByTestId("now")).toHaveCount(0);
    await page.getByTestId("composer-input").press("Escape");
    expect(
      await page.evaluate(() =>
        (window as unknown as { __integrated: { calls: { method: string }[] } }).__integrated.calls.filter(
          (call) => call.method === "interrupt",
        ),
      ),
    ).toEqual([]);
    await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [] });
    await expect(page.getByTestId("stop")).toBeVisible();
    await expect(page.getByTestId("now")).toBeVisible();
  });

  test("that ended mid-turn while away no longer says it works", async ({ page }) => {
    await conversation(page);
    await page.getByTestId("composer-input").fill("Run the suite");
    await page.keyboard.press("Enter");
    await agent(page, `f.startTurn("${H}"); f.think("${H}", "Running the suite");`);
    await tellRemote(page, dropped(HOST));
    await tellRemote(page, { host: HOST, state: "connected", resumed: false, sessions: { integrated: [], stopped: [] }, ended: [] });
    await expect(page.getByTestId("session-ended")).toContainText("Ended on lab while Chord was away.");
    await expect(page.getByTestId("now")).toHaveCount(0);
    await expect(page.getByTestId("stop")).toHaveCount(0);
    // Nothing here heard how the turn went, so it is not said to have failed.
    await expect(page.getByTestId("turn-outcome")).toHaveCount(0);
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

  test("whose earlier output the machine no longer keeps gets what it still keeps, says so atop it, and lets go once typed in", async ({ page }) => {
    await terminal(page);
    const id = await page.evaluate(
      () => ((window as unknown as { __spawns: { ptyId: string }[] }).__spawns.at(-1) as { ptyId: string }).ptyId,
    );
    expect(id).toBe(`${HOST}#pty-1`);
    const truncated = (pty: string) =>
      page.evaluate((one) => (window as unknown as { __ptyTruncated: (id: string) => void }).__ptyTruncated(one), pty);
    const say = (text: string) =>
      page.evaluate(([one, words]) => (window as unknown as { __say: (id: string, text: string) => void }).__say(one, words), [id, text]);
    const kept = page.getByTestId("terminal-kept");
    // Falling behind a flood of its own output while connected says
    // nothing.
    await truncated(id);
    await expect(kept).toHaveCount(0);
    // Caught up after a resync: the terminal was reset and given the ring.
    await tellRemote(page, dropped(HOST));
    await truncated(id);
    await say("what the ring still holds\r\n");
    await tellRemote(page, { host: HOST, state: "connected", resumed: false, sessions: { integrated: [], stopped: [] }, ended: [] });
    await expect(kept).toHaveText("Earlier output is no longer kept on lab");
    await expect(page.locator(".xterm-rows").first()).toContainText("what the ring still holds");
    const box = await kept.boundingBox();
    const term = await page.getByTestId("terminal").first().boundingBox();
    expect(Math.abs(box!.y - term!.y)).toBeLessThan(2);
    await page.locator(".xterm").first().click();
    await page.keyboard.type("l");
    await expect(kept).toHaveCount(0);
  });

  test("that ended while away ends, saying so", async ({ page }) => {
    await terminal(page);
    await tellRemote(page, dropped(HOST));
    await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [`${HOST}#pty-1`] });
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

  test("a terminal agent names the computer that stopped it in its end message", async ({ page }) => {
    await terminal(page);
    await page.evaluate((id) => {
      const w = window as unknown as { __endPty: (event: unknown) => void };
      w.__endPty({ id, code: 1, clean: false, by: { client: "other", label: "studio" } });
    }, `${HOST}#pty-1`);
    await expect(page.getByTestId("agent-status")).toContainText("Stopped from studio.");
  });

  test("Stop sessions counts the whole machine with no rows here and asks again for new work", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    const report = (terminals: string[]) => page.evaluate((terminals) => {
      Object.assign(window, { __stopPreview: { run: "host", integrated: ["int-1"], agents: [], terminals } });
    }, terminals);
    await report(["pty-1"]);
    await menu(page);
    await page.getByTestId("project-menu-stop-sessions").click();
    const sheet = page.getByTestId("stop-sessions");
    await expect(sheet).toContainText("Stop 1 agent and 1 terminal on lab?");
    await expect(sheet).toContainText("all sessions on lab across every project");
    await report(["pty-1", "pty-2"]);
    await page.getByTestId("stop-sessions-confirm").click();
    await expect(sheet).toContainText("Stop 1 agent and 2 terminals on lab?");
    await expect(page.getByTestId("stop-sessions-cancel")).toBeFocused();
    // Close cancels the question, and leaves the window.
    await page.keyboard.press("ControlOrMeta+w");
    await expect(sheet).toHaveCount(0);
    await expect(page.getByTestId("close-window")).toHaveCount(0);
    expect(await remoteCalls(page)).not.toContain(`stop ${HOST}`);
  });

  test("Stop sessions on an older host asks about everything without a local count", async ({ page }) => {
    await terminal(page);
    await page.evaluate(() => { Object.assign(window, { __stopPreview: "unsupported" }); });
    await menu(page);
    await page.getByTestId("project-menu-stop-sessions").click();
    const sheet = page.getByTestId("stop-sessions");
    await expect(sheet).toContainText("Stop all agents and terminals on lab?");
    await expect(sheet).toContainText("including those started on lab itself");
    expect(await remoteCalls(page)).not.toContain(`stop ${HOST}`);
    await page.getByTestId("stop-sessions-confirm").click();
    await expect(sheet).toHaveCount(0);
    expect(await remoteCalls(page)).toContain(`stop ${HOST}`);
  });

  test("Stop sessions only offers OK when the host is empty", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    await page.evaluate(() => {
      Object.assign(window, { __stopPreview: { run: "host", integrated: [], agents: [], terminals: [] } });
    });
    await menu(page);
    await page.getByTestId("project-menu-stop-sessions").click();
    await expect(page.getByTestId("stop-sessions")).toContainText("Nothing is running on lab.");
    await expect(page.getByTestId("stop-sessions-confirm")).toHaveCount(0);
    await page.getByTestId("stop-sessions-ok").click();
    expect(await remoteCalls(page)).not.toContain(`stop ${HOST}`);
  });

  test("Stop sessions asks first, counting what stops, with Cancel holding the keyboard", async ({ page }) => {
    await terminal(page);
    await menu(page);
    await expect(page.getByTestId("project-menu-stop-sessions")).toContainText("End all sessions in every project.");
    await page.getByTestId("project-menu-stop-sessions").click();
    const sheet = page.getByTestId("stop-sessions");
    await expect(sheet).toContainText("Stop 1 agent on lab?");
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
  const controls = (page: Page) =>
    page.evaluate(() => (window as unknown as { __windowControls?: string[] }).__windowControls ?? []);
  const quit = (page: Page) => page.evaluate(() => (window as unknown as { __quit: () => void }).__quit());

  async function working(page: Page, open: string[] = [PROJECT]) {
    await conversation(page, open);
    await page.getByTestId("composer-input").fill("Run the suite");
    await page.keyboard.press("Enter");
    await agent(page, `f.startTurn("${H}");`);
  }

  test("a remote stop leaves a background row read while a crash marks it unread", async ({ page }) => {
    await working(page);
    await page.getByTestId("new-session").click();
    await startNew(page);
    const first = sessionRowOf(page, 1);
    await expect(sessionRowOf(page, 2)).toBeVisible();
    await agent(page, `
      f.emit("${H}", { type: "state", state: "idle", stopped: true });
      f.emit("${H}", { type: "ended", clean: false, code: null, stopped: true });
    `);
    await expect(first.locator(".dot:not(.live)")).toBeVisible();
    await expect(first.locator(".dot.unread")).toHaveCount(0);
    await first.click();
    await agent(page, 'f.end("int-2", false);');
    await expect(sessionRowOf(page, 2).locator(".dot.unread")).toBeVisible();
  });

  test("an unanswered preview leaves work running without suggesting an update", async ({ page }) => {
    await working(page);
    await page.evaluate(() => { Object.assign(window, { __stopPreview: "timeout" }); });
    await quit(page);
    const question = page.getByTestId("close-window");
    await expect(question).toContainText("lab did not answer, so work there will keep running.");
    await expect(question).not.toContainText("Update Chord");
    await expect(page.getByTestId("close-window-stop-remote")).toHaveCount(0);
  });

  test("leaves work running when the host cannot stop by run id", async ({ page }) => {
    await working(page);
    await page.evaluate(() => { Object.assign(window, { __stopPreview: "unsupported" }); });
    await quit(page);
    await expect(page.getByTestId("close-window")).toContainText("Update Chord on lab");
    await expect(page.getByTestId("close-window-stop-remote")).toHaveCount(0);
  });

  test("says they keep running there, offers to stop them first, and quits once they stop", async ({ page }) => {
    await working(page);
    await quit(page);
    const sheet = page.getByTestId("close-window");
    await expect(sheet).toContainText("Quit with 1 session running on lab?");
    await expect(sheet).toContainText("It keeps running on lab, and Chord picks it up when it opens again.");
    await expect(page.getByTestId("close-window-confirm")).toHaveText("Quit");
    await expect(page.getByTestId("close-window-stop-remote")).toHaveText("Stop them and quit");
    await page.getByTestId("close-window-stop-remote").click();
    expect(await remoteCalls(page)).toContain(`stop selected ${HOST} ${H}`);
    await expect.poll(() => controls(page)).toEqual(["quit"]);
  });

  test("stays and says so where the machine does not stop them", async ({ page }) => {
    await working(page);
    await page.evaluate(() => ((window as unknown as { __stopFails: boolean }).__stopFails = true));
    await quit(page);
    await page.getByTestId("close-window-stop-remote").click();
    await expect(page.getByTestId("close-window")).toContainText("It could not be stopped on lab.");
    expect(await controls(page)).toEqual([]);
    await page.getByTestId("close-window-confirm").click();
    await expect.poll(() => controls(page)).toEqual(["quit"]);
  });

  test("offers no stop for a machine out of reach, and says why", async ({ page }) => {
    await working(page);
    await tellRemote(page, dropped(HOST));
    await quit(page);
    const sheet = page.getByTestId("close-window");
    await expect(sheet).toContainText("lab is out of reach, so nothing there can be stopped from here.");
    await expect(page.getByTestId("close-window-stop-remote")).toHaveCount(0);
  });

  test("says which stop here and which go on there, and offers to stop all", async ({ page }) => {
    const here = "/home/ada/dev/here";
    await working(page, [PROJECT, here]);
    await page.locator(`[data-row="project:${here}"]`).hover();
    await page.locator(`[data-row="project:${here}"]`).getByTestId("project-new-session").click();
    await startNew(page);
    await page.getByTestId("composer-input").filter({ visible: true }).fill("Build it");
    await page.keyboard.press("Enter");
    await agent(page, `f.startTurn("int-2");`);
    await quit(page);
    const sheet = page.getByTestId("close-window");
    await expect(sheet).toContainText("Quit with 2 sessions running?");
    await expect(sheet).toContainText("1 here is working and stops with the app. 1 on lab keeps running there");
    await expect(page.getByTestId("close-window-stop-remote")).toHaveText("Stop all and quit");
  });

  test("asks nothing when what runs there is idle", async ({ page }) => {
    await conversation(page);
    await quit(page);
    await expect.poll(() => controls(page)).toEqual(["quit"]);
    await expect(page.getByTestId("close-window")).toHaveCount(0);
  });
});

test.describe("a window that starts while a machine is away", () => {
  test("shows it out of reach from the first moment, with Connect", async ({ page }) => {
    await conversation(page);
    await page.evaluate((host) => localStorage.setItem("fake.remoteStates", JSON.stringify([{ host, state: "disconnected" }])), HOST);
    await page.reload();
    await expect(page.getByTestId("reach-line")).toContainText("Disconnected from lab. Its sessions keep running there.");
    await expect(page.getByTestId("reach-action")).toHaveText("Connect");
    await expect(page.getByTestId("session-off")).toHaveText("Disconnected");
    await expect(page.getByTestId("composer-input")).toHaveAttribute("readonly", "");
  });
});

test.describe("a window loaded while a machine is away, then back", () => {
  const starts = (page: Page) =>
    agent(page, `return f.calls.filter((call) => call.method === "start").length;`) as Promise<number>;

  test("takes up the conversation the machine ran all along, and starts no second agent meanwhile", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] }, keepIntegrated: true });
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await page.getByTestId("composer-input").fill("Run the suite");
    await page.keyboard.press("Enter");
    await agent(page, `f.startTurn("${H}");`);
    await tellRemote(page, dropped(HOST));
    await page.reload();
    await expect(page.getByTestId("session-row")).toHaveCount(1);
    await expect(page.getByTestId("session-off")).toHaveText("Reconnecting");
    // On screen while the machine is away, it waits and starts nothing.
    await page.getByTestId("session-row").click();
    await expect(page.getByTestId("composer-input")).toHaveAttribute("readonly", "");
    expect(await starts(page)).toBe(0);
    // The machine is back: the same session is the row's again.
    await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [] });
    await expect(page.getByTestId("session-off")).toHaveCount(0);
    await expect(page.getByTestId("thread")).toContainText("Run the suite");
    await expect(page.getByTestId("now")).toBeVisible();
    await expect(page.getByTestId("stop")).toBeVisible();
    await agent(page, `f.endTurn("${H}");`);
    await expect(page.getByTestId("now")).toHaveCount(0);
    expect(await starts(page)).toBe(0);
  });

  test("a machine out of reach as the app starts reads Reconnecting, with the composer off", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] }, keepIntegrated: true });
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await page.getByTestId("composer-input").fill("Run the suite");
    await page.keyboard.press("Enter");
    await agent(page, `f.startTurn("${H}");`);
    // The app starts again with the machine out of reach and unknown to it.
    await page.evaluate((host) => localStorage.setItem("fake.unreachable", host), HOST);
    await page.reload();
    await page.getByTestId("session-row").click();
    await expect(page.getByTestId("session-off")).toHaveText("Reconnecting");
    await expect(page.getByTestId("composer-input")).toHaveAttribute("readonly", "");
    await expect(page.getByTestId("composer-input")).toHaveAttribute(
      "placeholder",
      "Reconnecting to lab. You can write once it is back.",
    );
    await expect(page.getByText("Can't reach lab. Its sessions keep running there.").first()).toBeVisible();
    expect(await starts(page)).toBe(0);
    // Back, the conversation it ran all along is the row's.
    await page.evaluate(() => localStorage.removeItem("fake.unreachable"));
    await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [] });
    await expect(page.getByTestId("session-off")).toHaveCount(0);
    await expect(page.getByTestId("stop")).toBeVisible();
    expect(await starts(page)).toBe(0);
  });

  test("a shell waits, saying so, and is shown again once the machine is back", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    await expect(page.locator("section[data-pane='agent']")).toBeVisible();
    await page.keyboard.press("ControlOrMeta+j");
    await expect(page.locator("[data-testid='terminal-row']")).toHaveCount(1);
    await tellRemote(page, dropped(HOST));
    // The panel comes back open, as it was left.
    await page.reload();
    await expect(page.getByTestId("hide-terminal")).toBeVisible();
    const status = page.locator("section[data-pane='terminal'] [data-testid='terminal-status']");
    await expect(status).toContainText("Reconnecting to lab. The shell keeps running there.");
    await expect(status.getByTestId("start-terminal")).toHaveCount(0);
    await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [] });
    await expect(page.locator("section[data-pane='terminal'] .xterm-rows").first()).toContainText(
      `kept on the machine: ${HOST}#pty-1`,
    );
    await expect(status).toHaveCount(0);
  });

  test("a terminal session waits and is shown again once the machine is back, not started again", async ({ page }) => {
    await terminal(page);
    await tellRemote(page, dropped(HOST));
    await page.reload();
    await expect(page.getByTestId("session-row")).toHaveCount(1);
    await expect(page.locator("section[data-pane='agent'] .message")).toHaveText(
      "Reconnecting to lab. The session keeps running there.",
    );
    await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [] });
    await expect(page.locator(".xterm-rows").first()).toContainText(`kept on the machine: ${HOST}#pty-1`);
    expect(await page.evaluate(() => ((window as unknown as { __spawns?: unknown[] }).__spawns ?? []).length)).toBe(0);
  });
});

test.describe("terminals on a machine across a restart", () => {
  const spawns = (page: Page) =>
    page.evaluate(() => ((window as unknown as { __spawns?: unknown[] }).__spawns ?? []).length);
  const reattached = (page: Page) =>
    page.evaluate(() => (window as unknown as { __reattached?: string[] }).__reattached ?? []);

  test("a terminal session is shown again with what the machine still keeps, not started again", async ({ page }) => {
    await terminal(page);
    expect(await spawns(page)).toBe(1);
    await page.reload();
    await expect(page.getByTestId("session-row")).toHaveCount(1);
    await expect.poll(() => reattached(page)).toEqual([`${HOST}#pty-1`]);
    await expect(page.locator(".xterm-rows").first()).toContainText(`kept on the machine: ${HOST}#pty-1`);
    expect(await spawns(page)).toBe(0);
  });

  test("a shell that ended there meanwhile ends here too", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    await expect(page.locator("section[data-pane='agent']")).toBeVisible();
    await page.keyboard.press("ControlOrMeta+j");
    await expect(page.locator("[data-testid='terminal-row']")).toHaveCount(1);
    await page.evaluate(
      (id) => localStorage.setItem("fake.endedPtys", JSON.stringify({ [id]: { code: 1, clean: false } })),
      `${HOST}#pty-1`,
    );
    // The panel comes back open, as it was left.
    await page.reload();
    await expect(page.getByTestId("hide-terminal")).toBeVisible();
    await expect(page.locator("section[data-pane='terminal'] [data-testid='terminal-status']")).toContainText(
      "The shell exited with code 1.",
    );
  });

  test("a shell is shown again in its panel", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    const pane = page.locator("section[data-pane='agent']");
    await expect(pane).toBeVisible();
    await page.keyboard.press("ControlOrMeta+j");
    const rows = page.locator("[data-testid='terminal-row']");
    await expect(rows).toHaveCount(1);
    // The panel comes back open, as it was left.
    await page.reload();
    await expect(page.getByTestId("hide-terminal")).toBeVisible();
    await expect(rows).toHaveCount(1);
    await expect.poll(() => reattached(page)).toEqual([`${HOST}#pty-1`]);
    await expect(page.locator("section[data-pane='terminal'] .xterm-rows").first()).toContainText(
      `kept on the machine: ${HOST}#pty-1`,
    );
  });
});

test.describe("another computer connected to the machine", () => {
  const STUDIO = { client: "c-studio", label: "studio", since: 2 };
  const LAPTOP = { client: "c-laptop", label: "laptop", since: 1 };

  async function studioJoins(page: Page) {
    await page.waitForFunction(() => (window as unknown as { __clients?: unknown }).__clients !== undefined);
    await page.evaluate(
      ({ host, clients }) => (window as unknown as { __clients: (news: unknown) => void }).__clients({ host, clients }),
      { host: HOST, clients: [LAPTOP, STUDIO] },
    );
  }

  test("is said at the top of the host's menu and in the Stop sessions sheet", async ({ page }) => {
    await terminal(page);
    await menu(page);
    await expect(page.getByTestId("project-menu-also")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await studioJoins(page);
    await menu(page);
    await expect(page.getByTestId("project-menu-also")).toHaveText("Also connected from studio");
    await expect(page.getByTestId("project-menu-stop-sessions")).toContainText("End all sessions in every project, for studio too.");
    await page.getByTestId("project-menu-stop-sessions").click();
    await expect(page.getByTestId("stop-sessions")).toContainText("studio is following it too.");
  });

  test("whose window a terminal is sized for draws it at that size, says so, and Fit here sizes it here", async ({ page }) => {
    await terminal(page);
    await studioJoins(page);
    const id = `${HOST}#pty-1`;
    const grid = () =>
      page.evaluate(
        () => {
          const t = (window as unknown as { __CHORD_TERMINALS__: Record<string, { cols: number; rows: number }> })
            .__CHORD_TERMINALS__;
          const one = Object.values(t)[0];
          return [one.cols, one.rows];
        },
      );
    const own = await grid();
    const sized = (by: typeof STUDIO | typeof LAPTOP, cols: number, rows: number) =>
      page.evaluate(
        (one) => (window as unknown as { __ptySized: (sized: unknown) => void }).__ptySized(one),
        { id, cols, rows, by: { client: by.client, label: by.label } },
      );
    // Studio typed in it, at a size of its own.
    await sized(STUDIO, 60, 12);
    const strip = page.getByTestId("terminal-sized");
    await expect(strip).toHaveText("Sized for the window on studio.Fit here");
    await expect(strip).toHaveAccessibleName("Sized for the window on studio. Fit here");
    await expect.poll(grid).toEqual([60, 12]);
    // Fit here tells the machine this window's size, as used here.
    await strip.getByText("Fit here").click();
    const here = () =>
      page.evaluate(() => (window as unknown as { __sizedHere?: { cols: number; rows: number }[] }).__sizedHere ?? []);
    await expect.poll(async () => (await here()).map((one) => [one.cols, one.rows])).toEqual([own]);
    await sized(LAPTOP, own[0], own[1]);
    await expect(strip).toHaveCount(0);
    await expect.poll(grid).toEqual(own);
    // Sized for studio again, a key typed here sizes it here too.
    await sized(STUDIO, 60, 12);
    await expect(strip).toBeVisible();
    await page.locator(".xterm").first().click();
    await expect.poll(async () => (await here()).length).toBe(2);
    await page.keyboard.type("l");
    await expect.poll(async () => (await here()).length).toBe(3);
  });

  test("taller on studio than this pane, keeps the cursor's row in sight above the strip", async ({ page }) => {
    await terminal(page);
    await studioJoins(page);
    const id = `${HOST}#pty-1`;
    const rows = await page.evaluate(
      () =>
        Object.values(
          (window as unknown as { __CHORD_TERMINALS__: Record<string, { rows: number }> }).__CHORD_TERMINALS__,
        )[0].rows,
    );
    await page.evaluate(
      ({ id, rows }) =>
        (window as unknown as { __ptySized: (sized: unknown) => void }).__ptySized({
          id,
          cols: 80,
          rows: rows + 30,
          by: { client: "c-studio", label: "studio" },
        }),
      { id, rows },
    );
    await expect(page.getByTestId("terminal-sized")).toBeVisible();
    await expect(page.getByTestId("terminal-sized")).toHaveAccessibleName("Sized for the window on studio. Fit here");
    const lines = Array.from({ length: rows + 28 }, (_, at) => `line ${at + 1}`).join("\r\n");
    await page.evaluate(
      ({ id, text }) => (window as unknown as { __say: (id: string, text: string) => void }).__say(id, text),
      { id, text: `${lines}\r\n$ ` },
    );
    const inSight = () =>
      page.evaluate(() => {
        const t = Object.values(
          (
            window as unknown as {
              __CHORD_TERMINALS__: Record<string, { rows: number; buffer: { active: { cursorY: number } } }>;
            }
          ).__CHORD_TERMINALS__,
        )[0];
        const screen = document.querySelector(".xterm-screen")!.getBoundingClientRect();
        const row = screen.height / t.rows;
        const bottom = screen.top + (t.buffer.active.cursorY + 1) * row;
        const strip = document.querySelector("[data-testid='terminal-sized']")!.getBoundingClientRect();
        const pane = document.querySelector("[data-testid='terminal']")!.getBoundingClientRect();
        return t.buffer.active.cursorY > 20 && bottom <= strip.top + 1 && bottom - row >= pane.top;
      });
    await expect.poll(inSight).toBe(true);
  });

  test("a window that only measured learns from the machine it is sized for another", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT] });
    await page.addInitScript(
      ({ id, studio }) => {
        (window as unknown as { __ptyRuns: Record<string, unknown> }).__ptyRuns = {
          [id]: { cols: 50, rows: 10, by: studio },
        };
      },
      { id: `${HOST}#pty-1`, studio: { client: STUDIO.client, label: STUDIO.label } },
    );
    await page.goto("/");
    await page.getByTestId("new-session").click();
    await startNew(page);
    await expect(page.getByTestId("terminal-sized")).toContainText("Sized for the window on studio.");
    // Measuring alone never takes the size from studio.
    expect(
      await page.evaluate(() => (window as unknown as { __sizedHere?: unknown[] }).__sizedHere ?? []),
    ).toEqual([]);
  });
});
