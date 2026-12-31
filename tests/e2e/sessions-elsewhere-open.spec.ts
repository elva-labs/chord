import { listMachines } from "./machineFixtures";
import { expect, test, type Page } from "@playwright/test";
import type { FakeIntegrated } from "../fakeIntegrated";
import type { MachineList, SessionHereRow } from "../../src/lib/core";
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
  __onScreen?: string[];
};

const onScreen = (page: Page) => page.evaluate(() => (window as unknown as StudioWindow).__onScreen);

const heldSession: SessionHereRow = {
  token: relayOn.token, project: THERE, title: relayOn.title, harness: relayOn.harness,
  conversation: "conv-relay", harnessAccount: null, started: relayOn.started, lastTurn: relayOn.lastTurn,
  running: false, cwd: null, starter: null, run: null, model: null, mode: null, unread: false,
  terminal: false, waits: null, effort: null, profile: null, readsOnly: false,
};

/** Publish the same raw paths and ids as the machine's watch. */
async function publish(page: Page) {
  await page.evaluate(() => {
    const w = window as unknown as StudioWindow & { __setMachineLists: (machines: MachineList[]) => void };
    const machines: MachineList[] = JSON.parse(localStorage.getItem("fake.machineLists")!);
    const machine = machines.find(m => m.machine === "m-studio")!;
    machine.rows = w.__heldRows!.map(row => ({
      ...row, project: row.project.replace(/^chord:\/\/[^/]+/, ""), run: row.run?.split("#").at(-1) ?? null,
    }));
    w.__setMachineLists(machines);
  });
}

async function holdRelay(page: Page) {
  await page.evaluate(() => {
    const w = window as unknown as { __relayOpenHold: Promise<void>; releaseRelay: () => void };
    w.__relayOpenHold = new Promise(resolve => { w.releaseRelay = resolve; });
  });
}

const releaseRelay = (page: Page) => page.evaluate(() => (window as unknown as { releaseRelay(): void }).releaseRelay());

async function tellOverview(page: Page) {
  await page.evaluate(
    (overview) => (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview(overview),
    {
      signedIn: true,
      login: "ada",
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now(),
    },
  );
}

async function setup(page: Page, relay: unknown, held: string[] = [], other = think) {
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
  await tellOverview(page);
  await listMachines(page, [relayOn, other], IDENTITY);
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
  await expect(page.getByTestId("elsewhere-row")).toHaveCount(2);
});

test("a failed opening says why on its line, and another press tries again", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => localStorage.setItem("fake.relayOpenFails", "it stopped answering"));
  await row.click();
  await expect(page.getByTestId("move-text")).toContainText("Couldn't open Studio: it stopped answering");
  await expect(page.getByTestId("move-here")).toBeEnabled();
  await expect(page.getByTestId("project-head")).toHaveCount(1);
  await page.evaluate(() => localStorage.removeItem("fake.relayOpenFails"));
  await row.click();
  await expect(page.getByTestId("composer-input")).toBeFocused();
});

test("a machine closed to others says so, with where to change it", async ({ page }) => {
  const row = await setup(page, studio("closed", false));
  await row.click();
  await expect(page.getByText(/On Studio, turn on/)).toBeVisible();
});

test("a sleeping machine leaves the conversation closed", async ({ page }) => {
  const row = await setup(page, studio("asleep", false));
  await row.click();
  await expect(page.getByText("Studio is asleep.", {exact:true})).toBeVisible();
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

test("returning to a local session while connecting leaves it in front", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await holdRelay(page);
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const local = page.getByTestId("composer-input");
  await local.fill("Keep this draft");
  await row.click();
  await expect(page.getByTestId("opening-input")).toBeFocused();
  await expect(page.getByTestId("elsewhere-opening")).toBeVisible();
  await expect(local).toBeHidden();
  await expect(page.getByTestId("away-view")).toHaveCount(0);
  await page.getByTestId("session-row").click();
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  await releaseRelay(page);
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
  await publish(page);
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
  await expect.poll(() => onScreen(page)).toEqual([run]);
  await page.evaluate(() => {
    Object.defineProperty(document, "hidden", { configurable: true, value: true });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await expect.poll(() => onScreen(page)).toEqual([]);
  await page.evaluate(() => {
    Reflect.deleteProperty(document, "hidden");
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await expect.poll(() => onScreen(page)).toEqual([run]);
  await expect(field).toHaveValue("Check the queue");
  await expect(thread).toContainText("The first check passed.");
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
  await page.evaluate(() => {
    const w = window as unknown as StudioWindow;
    w.__heldRows![0].conversation = null;
  });
  await publish(page);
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
  await publish(page);
  await row.click();
  await expect(page.getByTestId("move-text")).toContainText("terminal session");
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
  await expect(page.getByTestId("composer-input")).toHaveCount(0);
});

test("a missing terminal says so and another press attaches to the original pty", async ({ page }) => {
  // The text assertion reads the terminal's DOM rows, including on WebKit.
  await page.addInitScript(() => localStorage.setItem("chord.renderer", "dom"));
  const row = await setup(page, studio("online", true));
  const run = `${STUDIO}#pty-1`;
  await page.evaluate((run) => {
    const held = (window as unknown as StudioWindow).__heldRows![0];
    held.terminal = true;
    held.run = run;
  }, run);
  await publish(page);
  await row.click();
  await expect(page.getByTestId("move-text")).toContainText("the terminal could not be opened");
  await page.evaluate((run) => localStorage.setItem("fake.remotePtys", JSON.stringify([run])), run);
  await page.getByTestId("elsewhere-row").filter({ hasText: relayOn.title }).click();
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  await expect(page.getByTestId("terminal").locator(".xterm-rows")).toContainText(`kept on the machine: ${run}`);
  expect(await page.evaluate(() => (window as unknown as { __spawns?: unknown[] }).__spawns ?? [])).toEqual([]);
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
});

test("a session whose stop fails on its machine keeps its row and says so", async ({ page }) => {
  const run = await studioTurn(page);
  await page.evaluate(() => {
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.integratedStop = async () => { throw "the machine did not answer"; };
  });
  await page.locator(".away-row.on").getByTestId("elsewhere-row").click({ button: "right" });
  await page.getByTestId("session-menu-stop").click();
  await expect(page.getByTestId("reopen-error")).toContainText("did not stop. It goes on as it was.");
  await expect(page.getByTestId("stop")).toBeVisible();
  await page.evaluate(id => (window as unknown as StudioWindow).__integrated.turn(id, "Still at it."), run);
  await expect(page.getByTestId("conversation")).toContainText("Still at it.");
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
  await publish(page);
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
  await expect(page.getByTestId("session-menu-stop")).toHaveText("Stop session");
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
  const row = await setup(page, studio("online", true));
  await holdRelay(page);
  await row.click();
  await expect(page.getByTestId("elsewhere-cancel")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+1");
  const nav = page.getByTestId("sessions-nav");
  await expect(nav).toBeFocused();
  await releaseRelay(page);
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  // The project opened for the session alone goes with the pick.
  await expect.poll(() => openProjects(page)).toEqual([CHORD]);
  await expect(nav).toBeFocused();
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
});

test("one deadline includes discovery and opening, with no flash on a quick pick", async ({ page }) => {
  await page.clock.install();
  const row = await setup(page, looking());
  await holdRelay(page);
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
  await expect(opening.getByRole("status")).toHaveText("Connecting to Studio…");
  await noChecks(page);
  await page.clock.fastForward(700);
  await expect(page.getByTestId("move-text")).toContainText("timed out");
  await releaseRelay(page);
  // The project opened for the session alone goes with the pick.
  await expect.poll(() => openProjects(page)).toEqual([CHORD]);
  await expect(page.getByTestId("away-view")).toBeVisible();
  expect(await remoteCalls(page)).not.toContain("sessions_held_resume t-relay");
});

test("a hosted session picked from go to marks the collapsed project where its card stands", async ({ page }) => {
  const card = await setup(page, studio("online", true));
  await card.click();
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await page.getByTestId("project-fold").click();
  await expect(card).toHaveCount(0);
  await page.getByTestId("go-to").click();
  await page.keyboard.type("Relay frame queue limits");
  await page.locator('[data-testid="palette-row"][data-kind="session"]').filter({ hasText: "Relay frame queue limits" }).click();
  await expect(page.getByTestId("project-head")).toHaveClass(/\bmarked\b/);
  await page.getByTestId("project-fold").click();
  await expect(page.locator(".session.on").filter({ has: card })).toHaveCount(1);
});

test("cycling hosted sessions marks the collapsed project displaying their cards", async ({ page }) => {
  const first = await setup(page, studio("online", true), [], { ...think, machineId: relayOn.machineId, machine: relayOn.machine });
  await page.evaluate(held => {
    (window as unknown as StudioWindow).__heldRows!.push(held);
  }, { ...heldSession, token: think.token, title: think.title, conversation: "conv-other" });
  await first.click();
  await expect(page.getByTestId("composer-input")).toBeFocused();
  const second = page.getByTestId("elsewhere-row").filter({ hasText: think.title });
  await second.click();
  await expect(page.locator(".session.on")).toContainText(think.title);
  await expect(page.getByTestId("project-head")).toHaveCount(1);
  await page.getByTestId("project-fold").click();
  await page.keyboard.press("ControlOrMeta+Shift+ArrowDown");
  await expect(page.getByTestId("project-head")).toHaveClass(/\bmarked\b/);
  await page.getByTestId("project-fold").click();
  await expect(page.locator(".session.on")).toContainText(relayOn.title);
});

test("answers Studio's start question in the open conversation", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  const run = await page.evaluate(host => {
    const w = window as unknown as StudioWindow & {
      __CHORD_CORE__: { integratedAnswer: (...args: unknown[]) => Promise<void> };
      __sessionsHeld: (change: object) => void;
      given?: unknown[];
    };
    const held = w.__heldRows![0];
    const { id } = w.__integrated.start({
      project: held.project, agent: held.harness, token: held.token, session: held.conversation!,
    }, host);
    held.run = id;
    held.running = true;
    held.conduct = [{
      call: "start-1", request: "conduct-1", session: held.token, mark: "showing-1",
      from: "/p", project: "/p", prompt: "Check the queue", worktree: false, account: null,
      harness: "claude-code", kind: "start", caller: "Claude", title: "Claude wants to start a session",
      fact: "In /p.", line: "Claude wants to start a session", choices: [
        { choice: "allow", label: "Allow once", message: false, remembers: null },
        { choice: "deny", label: "Don't allow", message: false, remembers: null },
      ],
    }];
    w.__CHORD_CORE__.integratedAnswer = async (...args) => {
      w.given = args;
      held.conduct = [];
      w.__sessionsHeld({ host, rows: [held], gone: [] });
    };
    return id;
  }, STUDIO);
  await publish(page);
  await row.click();
  const card = page.getByTestId("conduct-ask");
  await expect(card).toBeInViewport();
  await expect(card).toContainText("Check the queue");
  await expect(card.getByText("Don't allow", { exact: true })).toBeVisible();
  await card.getByTestId("conduct-once").click();
  await expect(card).toBeHidden();
  expect(await page.evaluate(() => (window as unknown as { given: unknown[] }).given))
    .toEqual([run, "conduct-1", "allow", undefined, "showing-1"]);
});

for (const kind of ["folder", "settings"] as const) {
  test(`names Studio on a remote ${kind} card`, async ({ page }) => {
    const row = await setup(page, studio("online", true));
    await page.evaluate(({ host, kind }) => {
      const w = window as unknown as StudioWindow;
      const held = w.__heldRows![0];
      if (kind === "settings") {
        held.run = w.__integrated.start({ project: held.project, agent: held.harness,
          token: held.token, session: held.conversation! }, host).id;
        held.running = true;
      } else {
        held.needsTrust = true;
        held.startError = "Trust required";
      }
      held.desktopQuestions = [{
        call: "desktop-1", request: "conduct-1", session: held.token, mark: "showing-1",
        from: "/p", project: "/p", prompt: "", worktree: false, account: null,
        harness: "claude-code", kind, title: "", fact: "", line: "", choices: [],
        card: kind === "folder" ? { folder: { session: "/p", folder: "/p", target: "/p", resolved: "/p" } }
          : { settings: { caller: "Claude", changes: [], theme: null, css: null, ground: null, harness: null, reason: null } },
      }];
    }, { host: STUDIO, kind });
    await publish(page);
    await row.click();
    const card = page.getByTestId(kind === "folder" ? "trust-gate" : "settings-ask");
    await expect(card).toBeInViewport();
    await expect(card).toContainText(kind === "folder" ? "MCP servers on Studio" : "Undo is available on Studio");
    const answer = card.getByTestId(kind === "folder" ? "trust-folder" : "settings-allow");
    await expect(answer).toBeEnabled();
    await answer.focus();
    await page.evaluate(async host => {
      const w = window as unknown as StudioWindow & { __sessionsHeld: (change: object) => void };
      const held = structuredClone(w.__heldRows![0]);
      held.lastLine = "Updated";
      w.__sessionsHeld({ host, rows: [held], gone: [] });
      await new Promise(requestAnimationFrame);
    }, STUDIO);
    await expect(answer).toBeFocused();
    await expect(answer).toBeEnabled();
  });
}

test("messages written during opening go in order before project and history finish", async ({ page }) => {
  const row = await setup(page, studio("online", true), [THERE]);
  await page.evaluate(() => {
    const w = window as unknown as {
      __CHORD_CORE__: {
        sessionsHeldResume: (...args: string[]) => Promise<unknown>;
        integratedHistory: () => Promise<unknown>;
      };
      releaseStart(): void;
      releaseHistory(): void;
    };
    (window as unknown as StudioWindow).__integrated.holdReady = true;
    const resume = w.__CHORD_CORE__.sessionsHeldResume;
    w.__CHORD_CORE__.sessionsHeldResume = async (...args) => {
      await new Promise<void>(resolve => { w.releaseStart = resolve; });
      return resume(...args);
    };
    w.__CHORD_CORE__.integratedHistory = () => new Promise(resolve => {
      w.releaseHistory = () => resolve({ items: [{ at: 1, event: { type: "text", block: "old", text: "Earlier reply", parent: null, done: true } }], cut: false });
    });
  });
  await row.click();
  const field = page.getByTestId("opening-input");
  await expect(field).toBeFocused();
  await expect(page.getByRole("status").filter({ hasText: "Starting the agent on Studio" })).toBeVisible();
  for (const text of ["First", "Second"]) {
    await field.fill(text);
    await field.press("Enter");
  }
  await expect(page.getByTestId("opening-queued")).toHaveText("2 waiting to send");
  const sends = () => page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls.filter(c => c.method === "send"));
  expect(await sends()).toEqual([]);
  await page.evaluate(() => (window as unknown as { releaseStart(): void }).releaseStart());
  await expect(page.getByTestId("composer-held")).toBeVisible();
  expect(await sends()).toEqual([]);
  await page.evaluate(() => {
    const w = window as unknown as StudioWindow;
    w.__integrated.ready(w.__heldRows![0].run!);
  });
  await expect(page.getByTestId("user-message")).toHaveCount(2);
  expect(await sends()).toMatchObject([{ text: "First" }, { text: "Second" }]);
  await page.waitForFunction(() => "releaseHistory" in window);
  await page.evaluate(path => {
    const w = window as unknown as { releaseHistory(): void; __describe(path: string): void };
    w.releaseHistory();
    w.__describe(path);
  }, THERE);
  await expect(page.getByTestId("conversation")).toContainText("Earlier reply");
  await expect(page.getByTestId("user-message")).toHaveCount(2);
  expect(await sends()).toHaveLength(2);
});

test("a failed connection returns queued words as a draft on retry", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await holdRelay(page);
  await row.click();
  const field = page.getByTestId("opening-input");
  await field.fill("Keep this");
  await field.press("Enter");
  await page.evaluate(() => localStorage.setItem("fake.relayOpenFails", "not reachable"));
  await releaseRelay(page);
  await expect(page.getByTestId("move-text")).toContainText("not reachable");
  await page.evaluate(() => localStorage.removeItem("fake.relayOpenFails"));
  await row.click();
  await expect(page.getByTestId("composer-input")).toHaveValue("Keep this");
  await expect(page.getByTestId("user-message")).toHaveCount(0);
});

test("a watched conversation opens at its tail and prepends the preceding page", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => {
    const w = window as unknown as { __CHORD_CORE__: { integratedHistory(options: { part?: { before?: string } }): Promise<unknown> } };
    w.__CHORD_CORE__.integratedHistory = async ({ part }) => {
      const first = part?.before === "tail";
      const block = first ? "head" : "tail";
      const text = first ? "Earlier page" : part ? "Current page" : "Unbounded read";
      return {
        items: [{ at: first ? 1 : 2, event: { type: "text", block, text, parent: null, done: true } }],
        cut: !first,
        part: { ids: [block], before: !first, missing: false, shortened: false },
      };
    };
  });
  await row.click();
  const thread = page.getByTestId("conversation");
  await expect(thread.getByText("Current page", { exact: true })).toBeInViewport();
  await expect(thread).not.toContainText("Earlier page");
  await thread.getByTestId("show-earlier-messages").click();
  await expect(thread).toContainText(/Earlier page[\s\S]*Current page/);
  await expect(thread.getByTestId("show-earlier-messages")).toHaveCount(0);
});

test("Find reads earlier pages only while open and counts the whole conversation", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => {
    const w = window as unknown as {
      __CHORD_CORE__: { integratedHistory(o: { part?: { before?: string } }): Promise<unknown> };
      releaseMiddle(): void;
    };
    w.__CHORD_CORE__.integratedHistory = async ({ part }) => {
      const block = !part?.before ? "tail" : part.before === "tail" ? "middle" : "head";
      if (block === "middle") await new Promise<void>(resolve => { w.releaseMiddle = resolve; });
      const text = { head: "Needle early", middle: "Between", tail: "Current page" }[block];
      return {
        items: [{ at: 1, event: { type: "text", block, text, parent: null, done: true } }],
        cut: block !== "head",
        part: { ids: [block], before: block !== "head", missing: false, shortened: false },
      };
    };
  });
  await row.click();
  const thread = page.getByTestId("conversation");
  await expect(thread).toContainText("Current page");
  const input = page.getByTestId("conversation-find-input");
  const count = page.getByTestId("conversation-find-count");
  await page.keyboard.press("ControlOrMeta+f");
  await input.fill("Needle");
  await expect(count).toHaveText("Looking…");
  await page.waitForFunction(() => "releaseMiddle" in window);
  await input.press("Escape");
  await expect(input).toBeHidden();
  await page.evaluate(() => (window as unknown as { releaseMiddle(): void }).releaseMiddle());
  await expect(thread).toContainText("Between");
  await expect(thread.getByTestId("show-earlier-messages")).toBeEnabled();
  await expect(thread).not.toContainText("Needle early");
  await page.keyboard.press("ControlOrMeta+f");
  await input.fill("Needle");
  await expect(count).toHaveText("1 of 1");
  await expect(thread).toContainText("Needle early");
  await input.fill("Missing");
  await expect(count).toHaveText("No matches");
});

for (const queued of [false, true]) {
  test(`Enter sends an image ${queued ? "after the waiting message" : "while the agent starts"}`, async ({ page }) => {
    const row = await setup(page, studio("online", true));
    await page.evaluate(() => { (window as unknown as StudioWindow).__integrated.holdReady = true; });
    await row.click();
    const field = page.getByTestId("composer-input");
    await expect(field).toBeFocused();
    if (queued) {
      await field.fill("First");
      await field.press("Enter");
      await expect(page.getByTestId("opening-message")).toHaveText("First");
    }
    await page.evaluate(async () => {
      const { sessions } = await import("/src/lib/sessions.svelte.ts" as string);
      const { linkFor } = await import("/src/lib/integrated.svelte.ts" as string);
      linkFor(sessions.active).images = [{ mediaType: "image/png", data: "iVBORw0KGgo=" }];
    });
    await field.fill("Look at this picture");
    await field.press("Enter");
    const sends = () => page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls.filter(c => c.method === "send"));
    if (queued) {
      await expect(page.getByTestId("composer-held")).toContainText("after the waiting messages");
      expect(await sends()).toEqual([]);
    } else await expect.poll(sends).toHaveLength(1);
    await page.evaluate(() => {
      const w = window as unknown as StudioWindow;
      w.__integrated.ready(w.__heldRows![0].run!);
    });
    await expect(field).toHaveValue("");
    await expect.poll(sends).toMatchObject([
      ...(queued ? [{ text: "First" }] : []),
      { text: "Look at this picture", images: [{ mediaType: "image/png" }] },
    ]);
  });
}

test("shows the words waiting for the agent to start", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => { (window as unknown as StudioWindow).__integrated.holdReady = true; });
  await row.click();
  const field = page.getByTestId("composer-input");
  await expect(field).toBeFocused();
  await field.fill("Words that wait");
  await field.press("Enter");
  await expect(page.getByTestId("opening-message")).toHaveText("Words that wait");
  await expect(page.getByTestId("composer-held")).toBeVisible();
});

test("a tail with earlier pages does not say the start cannot be shown", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => {
    const w = window as unknown as { __CHORD_CORE__: { integratedHistory(o: unknown): Promise<unknown> } };
    w.__CHORD_CORE__.integratedHistory = async () => ({ items: [{ at: 2, event: { type: "text", block: "tail", text: "Current page", parent: null, done: true } }],
      cut: true, part: { ids: ["tail"], before: true, missing: false, shortened: false } });
  });
  await row.click();
  await expect(page.getByTestId("show-earlier-messages")).toBeVisible();
  await expect(page.getByTestId("earlier-cut")).toHaveCount(0);
});

for (const withFind of [true, false]) {
  test(`loading earlier pages with ${withFind ? "Find" : "the button"} keeps the reader's place`, async ({ page }) => {
    const row = await setup(page, studio("online", true));
    await page.evaluate(() => {
      const w = window as unknown as { __CHORD_CORE__: { integratedHistory(o: { part?: { before?: string } }): Promise<unknown> }; go: () => void };
      const pages = 4;
      w.__CHORD_CORE__.integratedHistory = async ({ part }) => {
        const n = part?.before ? Number(part.before) - 1 : pages;
        if (part?.before) await new Promise<void>(r => { w.go = r; });
        const items = [];
        for (let i = 0; i < 12; i++) {
          const at = n * 100000 + i * 1000;
          items.push({ at, event: { type: "message", message: `m${n}-${i}`, text: `Ask ${n}-${i}`, images: [], state: "taken", error: null } });
          items.push({ at: at + 1, event: { type: "turnStarted", messages: [`m${n}-${i}`] } });
          items.push({ at: at + 2, event: { type: "text", block: `b${n}-${i}`, text: `Reply ${n}-${i} ` + "word ".repeat(120) + (n === pages && i === 6 ? "Needle" : ""), parent: null, done: true } });
          items.push({ at: at + 3, event: { type: "turnEnded", outcome: "completed", durationMs: 1, usage: null, error: null } });
        }
        return { items, cut: n > 1, part: { ids: [String(n)], before: n > 1, missing: false, shortened: false } };
      };
    });
    await row.click();
    const thread = page.getByTestId("thread");
    await expect(thread).toContainText("Reply 4-11");
    const spot = page.getByText("Reply 4-6 ");
    if (withFind) {
      await page.keyboard.press("ControlOrMeta+f");
      await page.getByTestId("conversation-find-input").fill("Needle");
      await expect(spot).toBeInViewport();
    }
    await page.mouse.move(700, 500);
    await spot.evaluate(n => n.scrollIntoView({ block: "center" }));
    await expect(spot).toBeInViewport();
    const top = () => spot.evaluate(node => Math.round(node.getBoundingClientRect().top));
    const initial = await top();
    const earlier = page.getByTestId("show-earlier-messages");
    for (let i = 3; i >= 1; i--) {
      if (!withFind) await earlier.evaluate(n => (n as HTMLElement).click());
      await page.waitForFunction(() => "go" in window);
      await page.evaluate(() => {
        const w = window as unknown as { go?: () => void };
        w.go!();
        delete w.go;
      });
      if (i === 1) await expect(earlier).toHaveCount(0);
      else if (withFind) await page.waitForFunction(() => "go" in window);
      else await expect(earlier).toBeEnabled();
      await expect.poll(async () => Math.abs(await top() - initial)).toBeLessThan(5);
    }
  });
}

const sends = (page: Page) => page.evaluate(() => (window as unknown as StudioWindow).__integrated.calls.filter(c => c.method === "send").map(c => c.text));
test("unfinished words are not sent by an earlier held image", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => { (window as unknown as StudioWindow).__integrated.holdReady = true; });
  await row.click();
  const field = page.getByTestId("composer-input");
  await expect(field).toBeFocused();
  await field.fill("First");
  await field.press("Enter");
  const images = (on: boolean) => page.evaluate(async (on) => {
    const { sessions } = await import("/src/lib/sessions.svelte.ts" as string);
    const { linkFor } = await import("/src/lib/integrated.svelte.ts" as string);
    linkFor(sessions.active).images = on ? [{ mediaType: "image/png", data: "iVBORw0KGgo=" }] : [];
  }, on);
  await images(true);
  await field.fill("Second");
  await field.press("Enter");
  await expect(page.getByTestId("composer-held")).toContainText("after the waiting messages");
  await images(false);
  await field.press("Enter");
  await expect(page.getByTestId("opening-message")).toHaveCount(2);
  await field.fill("not finis");
  await page.evaluate(() => { const w = window as unknown as StudioWindow; w.__integrated.ready(w.__heldRows![0].run!); });
  await expect(page.getByTestId("composer-held")).toHaveCount(0);
  await expect(field).toHaveValue("not finis");
  expect(await sends(page)).toEqual(["First", "Second"]);
});

for (const pending of [true, false]) {
  test(`shows a question before Enter can answer it ${pending ? "during" : "after"} history loading`, async ({ page }) => {
    const row = await setup(page, studio("online", true));
    if (pending) await page.evaluate(() => (window as unknown as StudioWindow).__integrated.holdHistory());
    await row.click();
    const field = page.getByTestId("composer-input");
    await expect(field).toBeFocused();
    const reading = page.getByTestId("earlier-reading");
    if (pending) await expect(reading).toBeVisible();
    else await expect(reading).toHaveCount(0);
    await page.evaluate(() => {
      const w = window as unknown as StudioWindow;
      const run = w.__heldRows![0].run!;
      w.__integrated.startTurn(run);
      w.__integrated.question(run, [{
        question: "Drop the table?", header: "Drop", options: [{ label: "Yes", description: "" }], multiple: false,
      }]);
    });
    const question = page.getByTestId("question").getByText("Drop the table?");
    await expect(question).toBeInViewport();
    await field.fill("1");
    await field.press("Enter");
    await expect(page.getByTestId("composer-digit")).toBeVisible();
    expect(await sends(page)).toEqual([]);
    if (pending) {
      await page.evaluate(() => (window as unknown as StudioWindow).__integrated.releaseHistory());
      await expect(reading).toHaveCount(0);
    }
    await expect(question).toHaveCount(1);
  });
}
