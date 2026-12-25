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
  copy: { head: "h-1", at: NOW - 12 * 60_000 },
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

async function tellOverview(page: Page, other = think) {
  await page.evaluate(
    (overview) => (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview(overview),
    {
      signedIn: true,
      login: "ada",
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now(),
      projects: [{ id: "p-chord", identity: IDENTITY, name: "chord", sync: true, never: [] }],
      elsewhere: [relayOn, other],
    },
  );
}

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
    Object.assign(window, { __lastCopy: { [heldSession.token]: {
      state: "here", agent: "claude-code", project: "/home/ada/chord", cwd: "/home/ada/chord",
      session: "copy-relay", configDir: "/tmp/copy", head: "h-1",
    } } });
  }, { relay, heldSession });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.evaluate(() => {
    const at = Date.now() - 720_000;
    (window as unknown as StudioWindow).__integrated.transcript("copy-relay", [
      { at, event: { type: "turnStarted", messages: [] } },
      { at, event: { type: "text", block: "copied", parent: null, text: "Copied.", done: true } },
    ]);
  });
  await tellOverview(page);
  await page.getByTestId("elsewhere-fold").click();
  return page.getByTestId("elsewhere-row").filter({ hasText: relayOn.title });
}

/** The projects the window has open, listed or not. */
const openProjects = (page: Page) =>
  page.evaluate(async () => {
    const { workspace } = await import("/src/lib/workspace.svelte.ts" as string);
    return workspace.open.map((project: { path: string }) => project.path);
  });

async function noChecks(page: Page) {
  const calls = await page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
  expect(calls.some(([name]) => name === "continueChecks")).toBe(false);
}

test("a press opens the picked conversation without continuing checks", async ({ page }) => {
  const pick = await setup(page, studio("online", true));
  await pick.click();
  // The session keeps its row, and its machine's project is not listed.
  await expect(page.getByTestId("project-head")).toHaveCount(1);
  await expect(page.getByTestId("session-row")).toHaveCount(0);
  await expect(page.locator(".session.on [data-testid=elsewhere-row]")).toHaveText(/Relay frame queue limits/);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("away-view")).toHaveCount(0);
  await noChecks(page);
  expect(await remoteCalls(page)).toContain("relay open d-studio");
  expect(await remoteCalls(page)).toContain("sessions_held_resume t-relay");
  expect(await page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls.filter(c => c.method === "start")))
    .toMatchObject([{ options: { project: THERE, session: "conv-relay" } }]);
  await expect(page.getByTestId("elsewhere-fold")).toContainText("On other machines · 2");
});

test("a failed opening says why on its line, and another press tries again", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => localStorage.setItem("fake.relayOpenFails", "it stopped answering"));
  await row.click();
  await expect(page.getByTestId("move-text")).toContainText("Couldn't open Studio: it stopped answering. This is its copy from");
  await expect(page.getByTestId("move-here")).toBeEnabled();
  await expect(page.getByTestId("project-head")).toHaveCount(1);
  await page.evaluate(() => localStorage.removeItem("fake.relayOpenFails"));
  await row.click();
  await expect(page.getByTestId("composer-input")).toBeFocused();
});

test("a machine closed to others says so, with where to change it", async ({ page }) => {
  const row = await setup(page, studio("closed", false));
  await row.click();
  await expect(page.getByTestId("move-text")).toHaveText(/^Studio is not open to your other machines, and this is its copy from .+\.$/);
  await page.getByTestId("move-info").hover();
  await expect(page.getByRole("tooltip")).toContainText("Settings › Remote machines › Let your other machines open this one.");
});

test("a session of a machine that was asleep opens live by itself once it is back", async ({ page }) => {
  const row = await setup(page, studio("asleep", false));
  await expect(row.getByTestId("elsewhere-row-state")).toHaveText("Asleep");
  await row.click();
  await expect(page.getByTestId("move-text")).toContainText("Studio is asleep, and this is its copy from");
  await found(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("away-view")).toHaveCount(0);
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
  await expect(page.getByTestId("away-view")).toHaveCount(0);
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
  await expect(page.getByTestId("away-view")).toHaveCount(0);
  await page.getByTestId("session-row").click();
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  await page.evaluate((path) => (window as unknown as { __describe: (path: string) => void }).__describe(path), THERE);
  // The project opened for the session alone goes with the pick.
  await expect.poll(() => openProjects(page)).toEqual([CHORD]);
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
  await expect(page.getByTestId("move-text")).toContainText("Studio needs Chord updated");
  await expect(page.getByTestId("away-view")).toBeVisible();
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
  expect(await page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls.some(c => c.method === "start"))).toBe(false);
});

test("a stopped terminal stays where it is without starting a conversation", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => { (window as unknown as StudioWindow).__heldRows![0].terminal = true; });
  await row.click();
  await expect(page.getByTestId("move-text")).toContainText("terminal session");
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
  await expect(page.getByTestId("composer-input")).toHaveCount(0);
});

test("a missing terminal says so and another press attaches to the original pty", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  const run = `${STUDIO}#pty-1`;
  await page.evaluate((run) => {
    const held = (window as unknown as StudioWindow).__heldRows![0];
    held.terminal = true;
    held.run = run;
  }, run);
  await row.click();
  await expect(page.getByTestId("move-text")).toContainText("the terminal could not be opened");
  await page.evaluate((run) => localStorage.setItem("fake.remotePtys", JSON.stringify([run])), run);
  await page.getByTestId("elsewhere-row").filter({ hasText: relayOn.title }).click();
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  await expect(page.getByTestId("terminal").locator(".xterm-rows")).toContainText(`kept on the machine: ${run}`);
  expect(await page.evaluate(() => (window as unknown as { __spawns?: unknown[] }).__spawns ?? [])).toEqual([]);
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
});

test("Close here leaves a live terminal running, and its row opens it again", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  const run = STUDIO + "#pty-7";
  await page.evaluate((run) => {
    const held = (window as unknown as StudioWindow).__heldRows![0];
    held.terminal = true;
    held.run = run;
    localStorage.setItem("fake.remotePtys", JSON.stringify([run]));
  }, run);
  await row.click();
  const screen = page.getByTestId("terminal").locator(".xterm-rows");
  await expect(screen).toContainText(run);
  await row.click({ button: "right" });
  await page.getByTestId("session-menu-close-here").click();
  await expect(screen).toHaveCount(0);
  await expect.poll(() => openProjects(page)).toEqual([CHORD]);
  await row.click();
  await expect(screen).toContainText(run);
  await row.click({ button: "right" });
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
  await tellOverview(page);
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
  await expect(page.getByTestId("project-head")).toHaveCount(1);
  const calls = await page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls);
  expect(calls.filter(c => c.method === "answer")).toMatchObject([{ id: run, choice: "allow" }]);
  expect(calls.filter(c => c.method === "send")).toMatchObject([{ id: run, text: "Check tests too" }]);
  expect(calls.filter(c => c.method === "stop" || c.method === "start")).toEqual([]);
});

test("stopping a followed session explicitly stops it on Studio", async ({ page }) => {
  const run = await studioTurn(page);
  await expect(page.getByTestId("stop")).toBeVisible();
  await page.locator(".away-row.on").getByTestId("elsewhere-row").click({ button: "right" });
  await expect(page.getByTestId("session-menu-stop")).toHaveText("Stop on Studio");
  await page.getByTestId("session-menu-stop").click();
  await expect(page.getByTestId("stop")).toHaveCount(0);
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
  // The project opened for the session alone goes with the pick.
  await expect.poll(() => openProjects(page)).toEqual([CHORD]);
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
  await expect(page.getByTestId("move-text")).toContainText("timed out");
  await page.evaluate((path) => (window as unknown as { __describe: (path: string) => void }).__describe(path), THERE);
  // The project opened for the session alone goes with the pick.
  await expect.poll(() => openProjects(page)).toEqual([CHORD]);
  await expect(page.getByTestId("away-view")).toBeVisible();
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
});

test("a hosted session opens the project and the other machines group where its card stands", async ({ page }) => {
  const card = await setup(page, studio("online", true));
  await card.click();
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await page.getByTestId("elsewhere-fold").click();
  await page.getByTestId("project-fold").click();
  await expect(card).toHaveCount(0);
  await page.getByTestId("go-to").click();
  await page.keyboard.type("Relay frame queue limits");
  await page.locator('[data-testid="palette-row"][data-kind="session"]').filter({ hasText: "Relay frame queue limits" }).click();
  await expect(card).toBeVisible();
});

test("cycling hosted sessions reveals the project displaying their cards", async ({ page }) => {
  const first = await setup(page, studio("online", true));
  await page.evaluate(held => {
    (window as unknown as StudioWindow).__heldRows!.push(held);
  }, { ...heldSession, token: think.token, title: think.title, conversation: "conv-other" });
  await tellOverview(page, { ...think, machineId: relayOn.machineId, machine: relayOn.machine });
  await first.click();
  await expect(page.getByTestId("composer-input")).toBeFocused();
  const second = page.getByTestId("elsewhere-row").filter({ hasText: think.title });
  await second.click();
  await expect(page.locator(".session.on")).toContainText(think.title);
  await expect(page.getByTestId("project-head")).toHaveCount(1);
  await page.getByTestId("elsewhere-fold").click();
  await page.getByTestId("project-fold").click();
  await page.keyboard.press("ControlOrMeta+Shift+ArrowDown");
  await expect(first).toBeVisible();
  await expect(page.locator(".session.on")).toContainText(relayOn.title);
});
