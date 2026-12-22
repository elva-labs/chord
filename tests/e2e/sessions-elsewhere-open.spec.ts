import { expect, test, type Page } from "@playwright/test";
import type { FakeIntegrated } from "../fakeIntegrated";
import type { SessionHereRow } from "../../src/lib/core";
import { installFakeCore, remoteCalls, startNew } from "./fake";

const CHORD = "/home/ada/chord";
const IDENTITY = { remote: "github.com/elva-labs/chord" };
const STUDIO = "chord://m-studio";
const THERE = `${STUDIO}/Users/ada/chord`;
const NOW = Date.now();
const SEEN = Math.floor(NOW / 1000) - 40 * 60;

const relayOn = {
  token: "t-relay",
  project: "p-chord",
  title: "Relay frame queue limits",
  harness: "claude-code",
  harnessAccount: null,
  started: NOW - 3_600_000,
  lastTurn: NOW - 12 * 60_000,
  machineId: "m-studio",
  machine: "Studio",
  turn: "idle",
  turnAt: null,
  work: null,
  workAt: null,
  worktree: null,
  notes: { brief: null, notes: [], items: [] },
};
const think = { ...relayOn, token: "t-think", title: "Linux keyring fallback", machineId: "m-think", machine: "ThinkPad" };

function studio(state: string, choosable: boolean) {
  return {
    relay: { state: "connected" },
    machines: [
      { device: "d-studio", machine: "m-studio", name: "Studio", platform: "macos", state, choosable, chordVersion: "1.0.0", lastSeen: SEEN },
    ],
  };
}

type StudioWindow = {
  __integrated: FakeIntegrated;
  __heldRows?: SessionHereRow[];
};

const heldSession: SessionHereRow = {
  token: relayOn.token, project: THERE, title: relayOn.title, harness: relayOn.harness,
  conversation: "conv-relay", harnessAccount: null, started: relayOn.started, lastTurn: relayOn.lastTurn,
  running: false, cwd: null, starter: null, run: null, model: null, mode: null, unread: false,
  terminal: false, waits: null, effort: null, profile: null, readsOnly: false,
};

async function setup(page: Page, relay: unknown, held: string[] = []) {
  await installFakeCore(page, {
    open: [CHORD],
    keepIntegrated: true,
    keepWorkspace: true,
    held,
    projectIdentities: { [CHORD]: { identity: IDENTITY } },
    settings: { integrated: ["claude-code"] },
  });
  await page.addInitScript(({ relay, heldSession }) => {
    localStorage.setItem("fake.relay", JSON.stringify(relay));
    (window as unknown as StudioWindow).__heldRows = [heldSession];
  }, { relay, heldSession });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.evaluate(
    (overview) => (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview(overview),
    {
      signedIn: true,
      login: "ada",
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now(),
      projects: [{ id: "p-chord", identity: IDENTITY, name: "chord", sync: true, never: [] }],
      elsewhere: [relayOn, think],
    },
  );
  await page.getByTestId("elsewhere-fold").click();
  return page.getByTestId("elsewhere-row").filter({ hasText: relayOn.title });
}

const filled = (page: Page, testid: string) =>
  page.getByTestId(testid).evaluate((button) => getComputedStyle(button).backgroundColor);

test("Take over here opens the card, which can still open the live session", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await row.click({ button: "right" });
  const move = page.getByTestId("session-menu-move-here");
  await expect(move).toHaveText("Take over here…");
  await move.click();
  await expect(page.getByTestId("session-menu")).toHaveCount(0);
  expect(await remoteCalls(page)).not.toContain("relay open d-studio");
  const ways = page.getByTestId("elsewhere-card").locator(".ways button");
  await expect(ways).toHaveText(["Open on Studio", "Continue here", "Go on from its notes"]);
  await expect(page.getByTestId("open-on")).toHaveClass(/\bpri\b/);
  await expect(page.getByTestId("continue-here")).not.toHaveClass(/\bpri\b/);
  expect(await filled(page, "open-on")).not.toBe(await filled(page, "continue-here"));
  await expect(page.getByTestId("open-on-line")).toHaveCount(0);

  await page.getByTestId("open-on").click();
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
});

async function noChecks(page: Page) {
  const calls = await page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
  expect(calls.some(([name]) => name === "continueChecks")).toBe(false);
}

test("a press opens the picked conversation without continuing checks", async ({ page }) => {
  const pick = await setup(page, studio("online", true));
  await pick.click();
  // Studio's project is listed as any opened project is, with the session
  // selected in it.
  const heads = page.getByTestId("project-head");
  await expect(heads).toHaveCount(2);
  await expect(heads.getByTestId("project-host")).toHaveText("Studio");
  const row = page.getByTestId("session-row").filter({ hasText: "Relay frame queue limits" });
  await expect(row).toHaveCount(1);
  await expect(page.locator(".session.on [data-testid=session-row]")).toHaveText(/Relay frame queue limits/);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await noChecks(page);
  expect(await remoteCalls(page)).toContain("relay open d-studio");
  expect(await remoteCalls(page)).toContain("sessions_held_resume t-relay");
  expect(await page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls.filter(c => c.method === "start")))
    .toMatchObject([{ options: { project: THERE, session: "conv-relay" } }]);
  // The fold keeps only what is not on screen as a live row.
  await expect(page.getByTestId("elsewhere-fold")).toContainText("On other machines · 1");
  await expect(page.getByTestId("elsewhere-row")).toHaveCount(1);
  await expect(page.getByTestId("elsewhere-row")).toHaveText(/Linux keyring fallback/);
});

test("a failed opening shows the card and says why", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => localStorage.setItem("fake.relayOpenFails", "it stopped answering"));
  await row.click();
  await expect(page.getByTestId("open-on-failed")).toHaveText(
    "Couldn't open Studio: it stopped answering. Try again, or continue here.",
  );
  await expect(page.getByTestId("elsewhere-card")).toBeVisible();
  await expect(page.getByTestId("open-on")).toBeEnabled();
  await expect(page.getByTestId("project-head")).toHaveCount(1);
});

test("a machine closed to others has no Open on, only the quiet line", async ({ page }) => {
  const row = await setup(page, studio("closed", false));
  await row.click();
  await expect(page.getByTestId("open-on")).toHaveCount(0);
  await expect(page.getByTestId("continue-here")).toHaveClass(/\bpri\b/);
  await expect(page.getByTestId("open-on-line")).toHaveText(
    "Studio doesn't let other machines open it. To open it from here, turn it on there: Settings › Remote machines › Let your other machines open this one.",
  );
});

test("an asleep machine keeps Open on off beside Continue here, saying when it was last seen", async ({ page }) => {
  const row = await setup(page, studio("asleep", false));
  await row.click();
  const ways = page.getByTestId("elsewhere-card").locator(".ways button");
  await expect(ways).toHaveText(["Continue here", "Open on Studio", "Go on from its notes"]);
  await expect(page.getByTestId("open-on")).toBeDisabled();
  await expect(page.getByTestId("continue-here")).toHaveClass(/\bpri\b/);
  await expect(page.getByTestId("open-on-line")).toHaveText(/^Studio is asleep, last seen .+\. Open on Studio comes back when it wakes\.$/);
  // The line stands in line with the buttons above it.
  const left = async (testid: string) => (await page.getByTestId(testid).boundingBox())!.x;
  expect(await left("open-on-line")).toBe(await left("continue-here"));
});

function looking() {
  const read = studio("offline", false);
  return { ...read, machines: [{ ...read.machines[0], looking: true }] };
}

async function found(page: Page) {
  await page.evaluate(
    (read) => (window as unknown as { __setRelay: (read: unknown) => void }).__setRelay(read),
    studio("online", true),
  );
}

test("a pick waits quietly for discovery and opens when the machine answers", async ({ page }) => {
  const row = await setup(page, looking());
  await row.click();
  await expect(page.getByTestId("elsewhere-opening").getByRole("status")).toHaveText("Opening on Studio…");
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await found(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await noChecks(page);
});

test("Cancel returns to the previous view and ignores discovery", async ({ page }) => {
  const row = await setup(page, looking());
  await row.click();
  await page.getByTestId("elsewhere-cancel").click();
  await found(page);
  await expect(page.getByTestId("start-agent")).toBeVisible();
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  expect(await remoteCalls(page)).not.toContain("relay open d-studio");
});

test("returning to a local session while the project opens leaves it in front", async ({ page }) => {
  const row = await setup(page, studio("online", true), [THERE]);
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const local = page.getByTestId("composer-input");
  await local.fill("Keep this draft");
  await row.click();
  await page.waitForFunction((path) => (window as unknown as { __describing: (path: string) => boolean }).__describing(path), THERE);
  await expect(page.getByTestId("elsewhere-opening")).toBeVisible();
  await expect(local).toBeHidden();
  await expect(page.getByTestId("elsewhere-opening")).toBeFocused();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await page.getByTestId("session-row").click();
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  await page.evaluate((path) => (window as unknown as { __describe: (path: string) => void }).__describe(path), THERE);
  // The background project has no recent history or active row.
  await expect(page.getByTestId("inactive-fold")).toContainText("1 project");
  await expect(local).toBeFocused();
  await expect(local).toHaveValue("Keep this draft");
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
  await noChecks(page);
});

test("the keyboard opens the row menu or the session itself", async ({ page }) => {
  await setup(page, studio("online", true));
  await page.getByTestId("sessions-nav").focus();
  await page.keyboard.press("End");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Shift+F10");
  await expect(page.getByTestId("session-menu-move-here")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await noChecks(page);
});

test("a session mid-turn in Studio's own window shares its run, questions and messages", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  const run = await page.evaluate((host) => {
    const { __integrated: agent, __heldRows } = window as unknown as StudioWindow;
    const held = __heldRows![0];
    const { id } = agent.start({
      project: held.project, agent: held.harness, token: held.token, session: held.conversation!,
    }, host);
    held.run = id;
    held.running = true;
    const at = Date.now() - 60000;
    agent.transcript(held.conversation!, [
      { at, event: { type: "turnStarted", messages: [] } },
      { at, event: { type: "text", block: "early", parent: null, text: "The first check passed.", done: true } },
      { at, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 1000, usage: null } },
    ]);
    agent.startTurn(id);
    return id;
  }, STUDIO);
  await row.click();
  const thread = page.getByTestId("conversation");
  await expect(thread).toContainText("The first check passed.");
  await expect(page.getByTestId("stop")).toBeVisible();
  await page.evaluate((id) => {
    (window as unknown as StudioWindow).__integrated.question(id, [{
      header: null, question: "Keep checking?", multiple: false,
      options: [{ label: "Keep going", description: null }, { label: "Finish", description: null }],
    }]);
  }, run);
  await expect(page.getByTestId("question-dock")).toContainText("Keep checking?");
  await page.getByTestId("question-option").first().click();
  await expect(page.getByTestId("question-dock")).toHaveCount(0);
  await page.getByTestId("stop").click();
  await expect(page.getByTestId("stop")).toHaveCount(0);
  const field = page.getByTestId("composer-input");
  await field.fill("Check the queue");
  await field.press("Enter");
  await expect(page.getByTestId("user-message").filter({ hasText: "Check the queue" })).toHaveCount(1);
  await expect(page.getByTestId("stop")).toBeVisible();
  await page.evaluate((id) => {
    const agent = (window as unknown as StudioWindow).__integrated;
    agent.turn(id, "The queue is empty.");
    agent.end(id);
  }, run);
  await expect(thread).toContainText("The queue is empty.");
  await expect(page.getByTestId("resume-session")).toBeVisible();
  const calls = await page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls);
  expect(calls.filter(c => c.method === "start")).toMatchObject([{ id: run }]);
  expect(calls.filter(c => c.method === "reply")).toMatchObject([{ id: run, answers: [["Keep going"]] }]);
  expect(calls.filter(c => c.method === "interrupt")).toMatchObject([{ id: run }]);
  expect(calls.filter(c => c.method === "send")).toMatchObject([{ id: run, text: "Check the queue" }]);
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
  await noChecks(page);
});

test("a host without sessions_held needs an update and never starts a copy", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => { delete (window as unknown as StudioWindow).__heldRows; });
  await row.click();
  await expect(page.getByTestId("open-on-failed")).toContainText("Studio needs Chord updated");
  await expect(page.getByTestId("elsewhere-card")).toBeVisible();
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
  expect(await page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls.some(c => c.method === "start"))).toBe(false);
});

test("a stopped terminal stays on its card without starting a conversation", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => { (window as unknown as StudioWindow).__heldRows![0].terminal = true; });
  await row.click();
  await expect(page.getByTestId("open-on-failed")).toContainText("terminal session");
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
  await expect(page.getByTestId("composer-input")).toHaveCount(0);
});

test("a missing terminal falls back to the card and retry attaches to the original pty", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  const run = `${STUDIO}#pty-1`;
  await page.evaluate((run) => {
    const held = (window as unknown as StudioWindow).__heldRows![0];
    held.terminal = true;
    held.run = run;
  }, run);
  await row.click();
  await expect(page.getByTestId("open-on-failed")).toContainText("the terminal could not be opened");
  await page.evaluate((run) => localStorage.setItem("fake.remotePtys", JSON.stringify([run])), run);
  await page.getByTestId("open-on").click();
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  await expect(page.getByTestId("terminal").locator(".xterm-rows")).toContainText(`kept on the machine: ${run}`);
  expect(await page.evaluate(() => (window as unknown as { __spawns?: unknown[] }).__spawns ?? [])).toEqual([]);
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
});

test("Close here leaves a live terminal available in Earlier even with an integrated default", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  const run = STUDIO + "#pty-7";
  await page.evaluate((run) => {
    const held = (window as unknown as StudioWindow).__heldRows![0];
    held.terminal = true;
    held.run = run;
    localStorage.setItem("fake.remotePtys", JSON.stringify([run]));
    localStorage.setItem("fake.past", JSON.stringify({
      [held.project]: [{ id: held.conversation, title: held.title, modified: Date.now(), size: 900 }],
    }));
  }, run);
  await row.click();
  const screen = page.getByTestId("terminal").locator(".xterm-rows");
  await expect(screen).toContainText(run);
  await page.getByTestId("session-row").click({ button: "right" });
  await page.getByTestId("session-menu-close-here").click();
  await expect(screen).toHaveCount(0);
  await page.getByTestId("earlier-fold").click();
  await page.getByTestId("resume-row").or(page.getByTestId("past-session")).first().click();
  await expect(screen).toContainText(run);
  await expect(page.getByTestId("session-row")).toHaveCount(1);
  await page.getByTestId("session-row").click({ button: "right" });
  await expect(page.getByTestId("session-menu-close-here")).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls.some(c => c.method === "start"))).toBe(false);
});

async function studioTurn(page: Page, permission = false) {
  const row = await setup(page, studio("online", true));
  const run = await page.evaluate(({ host, permission }) => {
    const { __integrated: agent, __heldRows } = window as unknown as StudioWindow;
    const held = __heldRows![0];
    const { id } = agent.start({
      project: held.project, agent: held.harness, token: held.token, session: held.conversation!,
    }, host);
    held.run = id;
    held.running = true;
    agent.startTurn(id);
    if (permission) agent.ask(id, "Bash", { command: "ls src" });
    return id;
  }, { host: STUDIO, permission });
  await row.click();
  return run;
}

test("after a restart the same run keeps a pending permission and takes one queued message", async ({ page }) => {
  const run = await studioTurn(page, true);
  const dock = page.getByTestId("permission-dock");
  await expect(dock).toContainText("ls src");
  await page.reload();
  await expect(dock).toContainText("ls src");
  await page.getByTestId("choice-allow").click();
  await expect(dock).toHaveCount(0);
  const input = page.getByTestId("composer-input");
  await input.fill("Check tests too");
  await input.press("Enter");
  const waiting = page.getByTestId("user-message").filter({ hasText: "Check tests too" });
  await expect(waiting).toHaveAttribute("data-state", "queued");
  await page.evaluate((id) => {
    const agent = (window as unknown as StudioWindow).__integrated;
    agent.endTurn(id);
    agent.turn(id, "All done.");
  }, run);
  await expect(waiting).toHaveAttribute("data-state", "taken");
  await page.getByTestId("session-row").click({ button: "right" });
  await page.getByTestId("session-menu-close-here").click();
  await expect(page.getByTestId("session-row")).toHaveCount(0);
  const calls = await page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls);
  expect(calls.filter(c => c.method === "answer")).toMatchObject([{ id: run, choice: "allow" }]);
  expect(calls.filter(c => c.method === "send")).toMatchObject([{ id: run, text: "Check tests too" }]);
  expect(calls.filter(c => c.method === "stop" || c.method === "start")).toEqual([]);
});

test("stopping a followed session explicitly stops it on Studio", async ({ page }) => {
  const run = await studioTurn(page);
  await expect(page.getByTestId("stop")).toBeVisible();
  await page.getByTestId("session-row").click({ button: "right" });
  await expect(page.getByTestId("session-menu-stop")).toHaveText("Stop on Studio");
  await page.getByTestId("session-menu-stop").click();
  await expect(page.getByTestId("session-row")).toHaveCount(0);
  const calls = await page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls);
  expect(calls.filter(c => c.method === "stop")).toMatchObject([{ id: run }]);
});

test("Enter twice keeps the opening in front and Escape cancels it", async ({ page }) => {
  await setup(page, looking());
  await page.getByTestId("sessions-nav").focus();
  await page.keyboard.press("End");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("elsewhere-cancel")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("elsewhere-opening")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("start-agent")).toBeFocused();
  await found(page);
  expect(await remoteCalls(page)).not.toContain("relay open d-studio");
});

test("switching panes while opening leaves the keyboard in the other pane", async ({ page }) => {
  const row = await setup(page, studio("online", true), [THERE]);
  await row.click();
  await expect(page.getByTestId("elsewhere-cancel")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+1");
  const nav = page.getByTestId("sessions-nav");
  await expect(nav).toBeFocused();
  await page.evaluate((path) => (window as unknown as { __describe: (path: string) => void }).__describe(path), THERE);
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  await expect(page.getByTestId("inactive-fold")).toContainText("1 project");
  await expect(nav).toBeFocused();
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
});

test("one deadline includes discovery and opening, with no flash on a quick pick", async ({ page }) => {
  await page.clock.install();
  const row = await setup(page, looking(), [THERE]);
  await page.clock.pauseAt(new Date(Date.now() + 60_000));
  await row.click();
  const opening = page.getByTestId("elsewhere-opening");
  await expect(opening).toBeFocused();
  await page.clock.fastForward(299);
  await expect(opening.getByRole("status")).toHaveCount(0);
  await expect(page.getByTestId("elsewhere-cancel")).toHaveCount(0);
  await page.clock.fastForward(1);
  await expect(opening.getByRole("status")).toHaveText("Opening on Studio…");
  await page.clock.fastForward(19_000);
  await found(page);
  await expect.poll(() => page.evaluate((path) => (window as unknown as {
    __describing: (path: string) => boolean;
  }).__describing(path), THERE)).toBe(true);
  await noChecks(page);
  await page.clock.fastForward(700);
  await expect(page.getByTestId("open-on-failed")).toContainText("timed out");
  await page.evaluate((path) => (window as unknown as { __describe: (path: string) => void }).__describe(path), THERE);
  await expect(page.getByTestId("inactive-fold")).toContainText("1 project");
  await expect(page.getByTestId("elsewhere-card")).toBeVisible();
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
});
