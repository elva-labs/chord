import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync } from "svelte";
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { conductor, resetConductor } from "$lib/conductor.svelte";
import { dockedFor, askDockedIn } from "$lib/docked.svelte";
import { answer, handleOf, launch, linkFor, listenIntegrated, openPage, reply, resetIntegrated, send } from "$lib/integrated.svelte";
import { presented, resetMedia } from "$lib/media.svelte";
import { closeViewer, files } from "$lib/files.svelte";
import { byKey, create, reset as resetSessions, sessions, started, type Session } from "$lib/sessions.svelte";
import { applyDetect, resetHarnesses } from "$lib/harness.svelte";
import { reset as resetWorkspace, workspace } from "$lib/workspace.svelte";
import { resetSenders } from "$lib/senders.svelte";
import { pluginMark } from "$lib/pluginStarts.svelte";
import { fakeIntegrated, type FakeIntegrated } from "../fakeIntegrated";
import Dock from "$lib/components/conversation/Dock.svelte";
import { keepDraft, keptDraft } from "$lib/askDrafts";

// What an integrated session's dock holds: its own requests, then those of
// the sessions it started, each answered in the session it belongs to.

const A = "/home/ada/dev/one";

let fake: FakeIntegrated;
let stop = () => {};

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/** An integrated session, up and running. */
async function integrated(title: string): Promise<Session> {
  const row = create(A, null, "claude-code", null, null, null, null, undefined, "integrated");
  await launch(row.key);
  const session = byKey(row.key)!;
  session.title = title;
  return session;
}

/** An integrated session the starter started, up and running. */
async function startedBy(starter: Session, title: string, step: string | null = null): Promise<Session> {
  const row = create(A, null, "claude-code", null, null, null, null, undefined, "integrated");
  conductor.startedBy[row.key] = starter.token;
  if (step !== null) conductor.places[row.key] = { step, kind: "work", piece: null, round: null, work: null };
  await launch(row.key);
  const session = byKey(row.key)!;
  session.title = title;
  return session;
}

/** A terminal session the starter started, running. */
function terminalBy(starter: Session, title: string): Session {
  const row = create(A, null, "claude-code", null, null, null, null, undefined, "terminal");
  conductor.startedBy[row.key] = starter.token;
  started(row.key, `pty-${title}`, `id-${title}`);
  const session = byKey(row.key)!;
  session.title = title;
  return session;
}

/** Waits out the moment a request that just came takes no answer. */
const armed = () =>
  vi.waitFor(
    () => {
      flushSync();
      expect(document.querySelector("[aria-disabled='true']")).toBeNull();
    },
    { timeout: 5_000, interval: 20 },
  );

const answers = () => fake.calls.filter((call) => call.method === "answer");

beforeEach(async () => {
  resetSessions();
  resetIntegrated();
  resetConductor();
  resetWorkspace();
  resetHarnesses();
  localStorage.clear();
  resetSenders();
  resetMedia();
  closeViewer();
  applyDetect(
    { id: "claude-code", path: "/usr/local/bin/claude", caps: { resumable: true, titles: true, acp: false, integrated: true }, fromLoginShell: true },
    true,
  );
  workspace.open.push({ path: A, name: "one", repository: A, isGit: true });
  fake = fakeIntegrated();
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
    integratedStart: async (options: Parameters<FakeIntegrated["start"]>[0]) => fake.start(options),
    integratedSend: async (id: string, message: string, text: string, images?: never[], answering?: string[]) =>
      fake.send(id, message, text, images, answering),
    integratedAnswer: async (id: string, request: string, choice: never, message?: string, mark?: string) =>
      fake.answer(id, request, choice, message, mark),
    integratedReply: async (id: string, request: string, given: string[][] | null, mark?: string) =>
      fake.reply(id, request, given, mark),
    integratedStop: async (id: string) => fake.stop(id),
    onIntegratedEvent: async (handler: Parameters<FakeIntegrated["subscribe"]>[0]) => fake.subscribe(handler),
    projectInfo: async (path: string) => ({ path, name: "one", repository: path, isGit: true }),
    transcriptsMany: async (projects: string[]) => projects.map(() => []),
    kill: async () => {},
    setWindowTitle: async () => {},
  };
  stop = await listenIntegrated();
});

afterEach(() => {
  stop();
  vi.useRealTimers();
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
});

describe("what a session's dock holds", () => {
  it("takes its own requests first, then its started sessions' in the order they asked", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(1_000);
    // The conversations' clock and the rows' are the one the test moves.
    resetIntegrated(() => Date.now());
    stop();
    stop = await listenIntegrated();
    const starter = await integrated("Fix the slow startup");
    const cache = await startedBy(starter, "Fix the cache", "Work");
    const links = terminalBy(starter, "Fix the links");
    const later = await startedBy(starter, "Palette filter");
    const first = fake.ask(handleOf(cache.key)!, "Bash", { command: "cargo test" });
    vi.setSystemTime(2_000);
    links.needs = "permission";
    links.changedAt = Date.now();
    vi.setSystemTime(3_000);
    const third = fake.ask(handleOf(later.key)!, "Bash", { command: "ls" });
    vi.setSystemTime(4_000);
    const own = fake.ask(handleOf(starter.key)!, "Edit", { file_path: `${A}/a.ts` });
    expect(dockedFor(starter.key).map((entry) => [entry.kind, entry.key, entry.own])).toEqual([
      ["request", starter.key, true],
      ["request", cache.key, false],
      ["terminal", links.key, false],
      ["request", later.key, false],
    ]);
    const requests = dockedFor(starter.key).flatMap((entry) => (entry.kind === "request" ? [entry.request.request] : []));
    expect(requests).toEqual([own, first, third]);
  });

  it("holds nothing of a session it did not start, nor of one another session started", async () => {
    const starter = await integrated("Fix the slow startup");
    const other = await integrated("Someone else");
    const theirs = await startedBy(other, "Not mine");
    const alone = await integrated("On its own");
    fake.ask(handleOf(theirs.key)!, "Bash", { command: "ls" });
    fake.ask(handleOf(alone.key)!, "Bash", { command: "ls" });
    expect(dockedFor(starter.key)).toEqual([]);
    expect(dockedFor(other.key).map((entry) => entry.key)).toEqual([theirs.key]);
  });

  it("holds a terminal session's ask only while it asks, and none for a terminal starter", async () => {
    const starter = await integrated("Fix the slow startup");
    const links = terminalBy(starter, "Fix the links");
    expect(dockedFor(starter.key)).toEqual([]);
    links.needs = "permission";
    expect(dockedFor(starter.key).map((entry) => entry.kind)).toEqual(["terminal"]);
    links.needs = null;
    expect(dockedFor(starter.key)).toEqual([]);
    const terminal = terminalBy(starter, "A terminal starter");
    terminalBy(terminal, "Its child").needs = "permission";
    expect(dockedFor(terminal.key)).toEqual([]);
  });

  it("lets a request go the moment it is answered or withdrawn, wherever that was", async () => {
    const starter = await integrated("Fix the slow startup");
    const cache = await startedBy(starter, "Fix the cache");
    const handle = handleOf(cache.key)!;
    const one = fake.ask(handle, "Bash", { command: "ls" });
    const two = fake.ask(handle, "Bash", { command: "pwd" });
    expect(dockedFor(starter.key)).toHaveLength(2);
    expect(dockedFor(cache.key)).toHaveLength(2);
    // Answered in the started session's own dock.
    fake.answer(handle, one, "allow");
    expect(dockedFor(starter.key).map((entry) => entry.kind === "request" && entry.request.request)).toEqual([two]);
    fake.expire(handle, two);
    expect(dockedFor(starter.key)).toEqual([]);
    expect(dockedFor(cache.key)).toEqual([]);
  });

  it("docks a question from a session in that session only while it is on screen", async () => {
    const starter = await integrated("Fix the slow startup");
    sessions.active = null;
    conductor.asking = {
      request: { id: "c-9", tool: "start", arguments: {}, cwd: A, session: starter.token, caller: starter.token },
      caller: "Fix the slow startup",
      outside: null,
      project: "one",
      prompt: "Look once more",
      worktree: false,
      round: { step: "Review", work: "w", piece: "w", name: "Fix the cache", done: 4, limit: 3 },
      login: null,
      named: null,
      once: false,
    };
    expect(askDockedIn()).toBeNull();
    expect(dockedFor(starter.key)).toEqual([]);
    sessions.active = starter.key;
    expect(askDockedIn()).toBe(starter.key);
    expect(dockedFor(starter.key).map((entry) => entry.kind)).toEqual(["conduct"]);
    // A question to start a session docks the same way.
    conductor.asking = { ...conductor.asking!, round: null };
    expect(askDockedIn()).toBe(starter.key);
    expect(dockedFor(starter.key).map((entry) => entry.kind)).toEqual(["conduct"]);
    // Off screen, it goes over the window.
    sessions.active = null;
    expect(askDockedIn()).toBeNull();
  });
});

describe("the dock of a session that started others", () => {
  async function setup() {
    const starter = await integrated("Fix the slow startup");
    const cache = await startedBy(starter, "Fix the cache", "Work");
    sessions.active = starter.key;
    render(Dock, { sessionKey: starter.key, agent: "Claude", active: true });
    return { starter, cache };
  }

  /** A command the agent asks to run, as a call known to be one. */
  function command(handle: string, line: string, options: Parameters<FakeIntegrated["ask"]>[3] = {}): string {
    const call = fake.startTool(handle, "Bash", { command: line }, { kind: "command" });
    return fake.ask(handle, "Bash", { command: line }, { ...options, call });
  }

  /** What the dock's line says, its step tag apart. */
  const line = (testid: string) => {
    const said = screen.getByTestId(testid).querySelector(".what p")!;
    const step = said.querySelector(".steptag")?.textContent ?? null;
    const rest = [...said.childNodes]
      .filter((node) => !(node instanceof HTMLElement && node.classList.contains("steptag")))
      .map((node) => node.textContent)
      .join("")
      .replace(/\s+/g, " ")
      .trim();
    const thing = screen.getByTestId(testid).querySelector("[data-testid='permission-object']")?.textContent ?? null;
    return { step, rest: thing === null ? rest : `${rest} ${thing.replace(/\s+/g, " ").trim()}` };
  };

  it("names the asking session and its step, says the choice acts there, and answers its own request", async () => {
    const { cache } = await setup();
    const handle = handleOf(cache.key)!;
    fake.startTurn(handle);
    const asked = command(handle, "cargo test --workspace", {
      session: "Bash(cargo test:*) for the rest of this session",
    });
    flushSync();
    expect(line("permission-dock")).toEqual({ step: "Work", rest: "Fix the cache wants to run cargo test --workspace" });
    expect(screen.getByTestId("choice-means").textContent?.trim()).toBe(
      "Allows this call in Fix the cache and remembers nothing.",
    );
    await fireEvent.pointerEnter(screen.getByTestId("choice-allowSession"));
    expect(screen.getByTestId("choice-means").textContent?.trim()).toBe(
      "Allows this call in Fix the cache and remembers Bash(cargo test:*) for the rest of that session.",
    );
    await armed();
    // The answers that outlast the call wait behind More.
    expect(screen.queryByTestId("choice-cancel")).toBeNull();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    await fireEvent.click(screen.getByTestId("choice-more"));
    await fireEvent.pointerEnter(screen.getByTestId("choice-cancel"));
    expect(screen.getByTestId("choice-means").textContent?.trim()).toBe("Refuses this call and stops Fix the cache's turn.");
    expect(screen.getByTestId("dock-open")).toHaveTextContent("Open");
    vi.advanceTimersByTime(500);
    flushSync();
    vi.useRealTimers();
    await fireEvent.click(screen.getByTestId("choice-allow"));
    await settle();
    expect(answers()).toEqual([
      { method: "answer", id: handleOf(cache.key), request: asked, choice: "allow", message: null },
    ]);
    flushSync();
    expect(screen.queryByTestId("permission-dock")).toBeNull();
  });

  it("names a subagent inside the started session by both", async () => {
    const { cache } = await setup();
    const handle = handleOf(cache.key)!;
    fake.startTurn(handle);
    const task = fake.startTool(handle, "Task", { description: "Check every link", prompt: "go" }, { kind: "agent" });
    fake.emit(handle, {
      type: "permissionAsked",
      request: "sub-1",
      call: null,
      parent: task,
      tool: "Bash",
      input: { command: "lychee docs/" },
      truncated: false,
      description: null,
      path: null,
      readsOnly: false,
      choices: [{ choice: "allow", remembers: null, message: false }],
    });
    flushSync();
    expect(line("permission-dock")).toEqual({
      step: "Work",
      rest: "The subagent for “Check every link” in Fix the cache wants to use Bash to run lychee docs/",
    });
    expect(screen.getByTestId("permission-dock")).toHaveAttribute(
      "aria-label",
      "The subagent for “Check every link” in Fix the cache is waiting for you",
    );
  });

  it("takes its own request first while the user is not at the dock, and says who waits next", async () => {
    const { starter, cache } = await setup();
    fake.startTurn(handleOf(cache.key)!);
    fake.startTurn(handleOf(starter.key)!);
    command(handleOf(cache.key)!, "cargo test");
    flushSync();
    expect(screen.getByTestId("dock-session")).toHaveTextContent("Fix the cache");
    command(handleOf(starter.key)!, "rm -rf build");
    flushSync();
    expect(screen.queryByTestId("dock-session")).toBeNull();
    expect(line("permission-dock").rest).toBe("Claude wants to run rm -rf build");
    expect(screen.getByTestId("dock-more")).toHaveTextContent("1 more waiting, from Fix the cache");
  });

  it("keeps the request shown while the user is at the dock, whatever arrives", async () => {
    const { starter, cache } = await setup();
    fake.startTurn(handleOf(cache.key)!);
    fake.startTurn(handleOf(starter.key)!);
    const theirs = command(handleOf(cache.key)!, "cargo test");
    flushSync();
    await fireEvent.pointerOver(screen.getByTestId("choice-allow"));
    command(handleOf(starter.key)!, "rm -rf build");
    flushSync();
    expect(screen.getByTestId("dock-session")).toHaveTextContent("Fix the cache");
    expect(screen.getByTestId("dock-more")).toHaveTextContent("1 more waiting, from Claude");
    await armed();
    await fireEvent.click(screen.getByTestId("choice-allow"));
    await settle();
    expect(answers().map((call) => [call.id, (call as { request: string }).request])).toEqual([[handleOf(cache.key), theirs]]);
    flushSync();
    expect(screen.queryByTestId("dock-session")).toBeNull();
    expect(line("permission-dock").rest).toBe("Claude wants to run rm -rf build");
  });

  it("keeps the request shown while the keyboard is in the dock", async () => {
    const { starter, cache } = await setup();
    fake.startTurn(handleOf(cache.key)!);
    command(handleOf(cache.key)!, "cargo test");
    flushSync();
    screen.getByTestId("choice-allow").focus();
    flushSync();
    fake.startTurn(handleOf(starter.key)!);
    command(handleOf(starter.key)!, "rm -rf build");
    flushSync();
    expect(screen.getByTestId("dock-session")).toHaveTextContent("Fix the cache");
    screen.getByTestId("choice-allow").blur();
    await settle();
    flushSync();
    expect(line("permission-dock").rest).toBe("Claude wants to run rm -rf build");
  });

  it("takes no answer for a moment from a request that took another's place", async () => {
    const { starter, cache } = await setup();
    const handle = handleOf(cache.key)!;
    const first = fake.ask(handle, "Bash", { command: "ls" });
    flushSync();
    // The user is at the dock, so what arrives waits behind what is shown.
    await fireEvent.pointerOver(screen.getByTestId("choice-allow"));
    // The same id in two sessions, as Codex numbers its requests.
    fake.emit(handleOf(starter.key)!, {
      type: "permissionAsked",
      request: first,
      call: null,
      parent: null,
      tool: "Bash",
      input: { command: "rm -rf /" },
      truncated: false,
      description: null,
      path: null,
      readsOnly: false,
      choices: [{ choice: "allow", remembers: null, message: false }, { choice: "deny", remembers: null, message: false }],
    });
    flushSync();
    expect(screen.getByTestId("dock-session")).toHaveTextContent("Fix the cache");
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    // Withdrawn just as the user clicks: the next takes its place.
    fake.expire(handle, first);
    flushSync();
    expect(line("permission-dock").rest).toBe("Claude wants to use Bash to run rm -rf /");
    expect(screen.getByTestId("choice-allow")).toHaveAttribute("aria-disabled", "true");
    await fireEvent.click(screen.getByTestId("choice-allow"));
    await fireEvent.keyDown(screen.getByTestId("choice-allow"), { key: "1" });
    expect(answers()).toEqual([]);
    vi.advanceTimersByTime(500);
    flushSync();
    expect(screen.getByTestId("choice-allow")).not.toHaveAttribute("aria-disabled");
    await fireEvent.click(screen.getByTestId("choice-allow"));
    expect(answers().map((call) => [call.id, (call as { request: string }).request])).toEqual([[handleOf(starter.key), first]]);
  });

  it("cuts a long name everywhere it says it, and counts what it cuts on the line", async () => {
    const { starter, cache } = await setup();
    const long = `Fix the cache ${"x".repeat(4200)}`;
    cache.title = long;
    const left = Array.from(long).length - 160;
    command(handleOf(cache.key)!, "rm -rf ~/.ssh");
    flushSync();
    const dock = screen.getByTestId("permission-dock");
    expect(Array.from(screen.getByTestId("dock-session").textContent!)).toHaveLength(161);
    expect(dock.querySelector(".what [data-testid='permission-cut']")?.textContent?.trim()).toBe(`and ${left} more characters`);
    expect(dock.querySelector(".what")).toHaveTextContent("wants to run");
    expect(screen.getByTestId("permission-object")).toHaveTextContent("rm -rf ~/.ssh");
    expect(screen.getByTestId("choice-means").textContent!.length).toBeLessThan(250);
    expect(dock.getAttribute("aria-label")!.length).toBeLessThan(200);
    expect(screen.getByTestId("choice-allow").getAttribute("title")!.length).toBeLessThan(250);
    // Waiting behind the starter's own, it is named cut in "from".
    command(handleOf(starter.key)!, "ls");
    flushSync();
    expect(screen.getByTestId("dock-more").textContent!.length).toBeLessThan(200);
    expect(screen.getByTestId("dock-more").getAttribute("title")!.length).toBeLessThan(200);
  });

  it("cuts a long name on the way to a terminal session too", async () => {
    const { starter } = await setup();
    const links = terminalBy(starter, `Fix the links ${"y".repeat(4200)}`);
    links.needs = "permission";
    flushSync();
    expect(screen.getByTestId("dock-open-terminal").textContent!.length).toBeLessThan(200);
    expect(screen.getByTestId("terminal-dock").getAttribute("aria-label")!.length).toBeLessThan(250);
  });

  it("takes no answer for a moment from a request that comes just after the dock emptied", async () => {
    const { starter, cache } = await setup();
    const palette = await startedBy(starter, "Palette filter");
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    command(handleOf(cache.key)!, "cargo test");
    await armed();
    await fireEvent.click(screen.getByTestId("choice-allow"));
    flushSync();
    expect(screen.queryByTestId("permission-dock")).toBeNull();
    // The next comes a moment later, its first choice where the last was.
    vi.advanceTimersByTime(100);
    const next = command(handleOf(palette.key)!, "ls");
    flushSync();
    expect(screen.getByTestId("dock-session")).toHaveTextContent("Palette filter");
    expect(screen.getByTestId("choice-allow")).toHaveAttribute("aria-disabled", "true");
    await fireEvent.click(screen.getByTestId("choice-allow"));
    expect(answers()).toHaveLength(1);
    vi.advanceTimersByTime(500);
    flushSync();
    await fireEvent.click(screen.getByTestId("choice-allow"));
    expect(answers().at(-1)).toMatchObject({ id: handleOf(palette.key), request: next });
  });

  it("takes no answer for a moment from a request that comes to an empty dock, whatever key is pressed", async () => {
    const { cache } = await setup();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    command(handleOf(cache.key)!, "cargo test", { session: "Bash(cargo test:*) for the rest of this session" });
    flushSync();
    const allow = screen.getByTestId("choice-allow");
    allow.focus();
    expect(allow).toHaveAttribute("aria-disabled", "true");
    for (const key of ["1", "2", "3"]) await fireEvent.keyDown(allow, { key });
    await fireEvent.click(allow);
    vi.advanceTimersByTime(499);
    flushSync();
    await fireEvent.keyDown(allow, { key: "1" });
    expect(answers()).toEqual([]);
    vi.advanceTimersByTime(1);
    flushSync();
    // A key held since before answers nothing either.
    await fireEvent.keyDown(allow, { key: "1", repeat: true });
    expect(await fireEvent.keyDown(allow, { key: "Enter", repeat: true })).toBe(false);
    expect(answers()).toEqual([]);
    await fireEvent.keyDown(allow, { key: "1" });
    expect(answers()).toMatchObject([{ choice: "allow" }]);
  });

  it("takes no answer for a moment from a request that waited, once its session comes on screen", async () => {
    const starter = await integrated("Fix the slow startup");
    sessions.active = starter.key;
    const view = render(Dock, { sessionKey: starter.key, agent: "Claude", active: false });
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    fake.ask(handleOf(starter.key)!, "Bash", { command: "cargo test" });
    flushSync();
    vi.advanceTimersByTime(5_000);
    await view.rerender({ active: true });
    flushSync();
    const allow = screen.getByTestId("choice-allow");
    allow.focus();
    expect(allow).toHaveAttribute("aria-disabled", "true");
    await fireEvent.keyDown(allow, { key: "1" });
    await fireEvent.click(allow);
    expect(answers()).toEqual([]);
    vi.advanceTimersByTime(500);
    flushSync();
    await fireEvent.keyDown(allow, { key: "1" });
    expect(answers()).toMatchObject([{ choice: "allow" }]);
  });

  it("says a rule kept for good is kept in the asking session's folder, for every session there", async () => {
    const { cache } = await setup();
    fake.startTurn(handleOf(cache.key)!);
    command(handleOf(cache.key)!, "cargo test", { always: "Bash(cargo test:*) in this project's uncommitted local settings" });
    flushSync();
    await fireEvent.click(screen.getByTestId("choice-more"));
    await fireEvent.pointerEnter(screen.getByTestId("choice-allowAlways"));
    expect(screen.getByTestId("choice-means").textContent?.trim()).toBe(
      "Allows this call in Fix the cache and remembers Bash(cargo test:*) in one's uncommitted local settings, for every session in one.",
    );
  });

  it("marks an answer behind More on its digit, with the keyboard on the card, and takes it on a second press", async () => {
    const { cache } = await setup();
    fake.startTurn(handleOf(cache.key)!);
    command(handleOf(cache.key)!, "cargo test", {
      session: "Bash(cargo test:*) for the rest of this session",
      always: "Bash(cargo test:*) in this project's uncommitted local settings",
    });
    flushSync();
    await armed();
    const shown = () =>
      [...screen.getByTestId("permission-dock").querySelectorAll("[data-choice]")].map((each) => each.textContent);
    expect(shown()).toEqual(["1Allow once", "2Allow for this session", "3Don't allow", "More"]);
    const allow = screen.getByTestId("choice-allow");
    allow.focus();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    await fireEvent.keyDown(allow, { key: "4" });
    flushSync();
    const dock = screen.getByTestId("permission-dock");
    expect(document.activeElement).toBe(dock);
    expect(screen.getByTestId("choice-allowAlways")).toHaveClass("marked");
    expect(answers()).toEqual([]);
    expect(shown()).toEqual([
      "1Allow once",
      "2Allow for this session",
      "3Don't allow",
      "4Always allow",
      "5Don't allow, and stop",
      "Less",
    ]);
    const always = screen.getByTestId("choice-allowAlways");
    expect(screen.getByTestId("choice-means").textContent?.trim()).toBe(
      "Allows this call in Fix the cache and remembers Bash(cargo test:*) in one's uncommitted local settings, for every session in one. Press 4 again to take it.",
    );
    // Pressed again too soon it answers nothing.
    expect(always).toHaveAttribute("aria-disabled", "true");
    await fireEvent.keyDown(dock, { key: "4" });
    await fireEvent.click(always);
    expect(answers()).toEqual([]);
    vi.advanceTimersByTime(500);
    flushSync();
    // Held down it answers nothing.
    await fireEvent.keyDown(dock, { key: "4", repeat: true });
    expect(answers()).toEqual([]);
    // The digit of the other one behind More marks that one.
    await fireEvent.keyDown(dock, { key: "5" });
    expect(answers()).toEqual([]);
    vi.advanceTimersByTime(500);
    flushSync();
    expect(document.activeElement).toBe(dock);
    expect(screen.getByTestId("choice-cancel")).toHaveClass("marked");
    await fireEvent.keyDown(dock, { key: "4" });
    expect(answers()).toEqual([]);
    vi.advanceTimersByTime(500);
    flushSync();
    await fireEvent.keyDown(dock, { key: "4" });
    expect(answers()).toMatchObject([{ choice: "allowAlways" }]);
  });

  it("keeps the keyboard on a request whose answer is on its way", async () => {
    const { cache } = await setup();
    fake.holdAnswers();
    command(handleOf(cache.key)!, "cargo test");
    flushSync();
    await armed();
    const allow = screen.getByTestId("choice-allow");
    allow.focus();
    await fireEvent.keyDown(allow, { key: "1" });
    flushSync();
    // Waiting for the agent: not disabled, so the keyboard stays, and a
    // second press answers nothing.
    expect(allow).toHaveAttribute("aria-disabled", "true");
    expect(allow).not.toHaveAttribute("disabled");
    expect(document.activeElement).toBe(allow);
    await fireEvent.keyDown(allow, { key: "1" });
    expect(answers()).toHaveLength(1);
    fake.releaseAnswers();
    flushSync();
    expect(screen.queryByTestId("permission-dock")).toBeNull();
  });

  it("offers only the way to a started session that runs in a terminal", async () => {
    const { starter } = await setup();
    const links = terminalBy(starter, "Fix the links");
    links.needs = "permission";
    flushSync();
    const dock = screen.getByTestId("terminal-dock");
    expect(line("terminal-dock")).toEqual({ step: null, rest: "Fix the links wants a permission in its terminal" });
    expect(dock.querySelectorAll("[data-choice]")).toHaveLength(1);
    expect(screen.getByTestId("dock-open-terminal")).toHaveTextContent("Open Fix the links");
    expect(dock).toHaveTextContent("It runs in a terminal, so it is answered there.");
    await fireEvent.click(screen.getByTestId("dock-open-terminal"));
    expect(sessions.active).toBe(links.key);
    links.needs = null;
    flushSync();
    expect(screen.queryByTestId("terminal-dock")).toBeNull();
  });

  it("answers a started session's question in that session", async () => {
    const { cache } = await setup();
    const asked = fake.question(handleOf(cache.key)!, [
      { header: "Stage", question: "Which stage?", options: [{ label: "dev", description: "" }], multiple: false },
    ]);
    flushSync();
    expect(line("question-dock")).toEqual({ step: "Work", rest: "Fix the cache asks" });
    await armed();
    await fireEvent.click(screen.getByTestId("question-option"));
    await settle();
    expect(fake.calls.filter((call) => call.method === "reply")).toEqual([
      { method: "reply", id: handleOf(cache.key), request: asked, answers: [["dev"]] },
    ]);
  });
});

describe("a question the session's agent waits on", () => {
  const replies = () => fake.calls.filter((call) => call.method === "reply");
  const sends = () => fake.calls.filter((call) => call.method === "send");

  /** A session on screen whose agent asks two questions in a turn: one to
      pick in, one to answer in words. */
  async function asking() {
    const session = await integrated("Pick a colour");
    sessions.active = session.key;
    render(Dock, { sessionKey: session.key, agent: "Claude", active: true });
    const handle = handleOf(session.key)!;
    fake.startTurn(handle);
    const request = fake.question(handle, [
      {
        header: "Colour",
        question: "Which colour?",
        options: [
          { label: "Red", description: "" },
          { label: "Blue", description: "" },
        ],
        multiple: false,
      },
      { header: null, question: "Anything else?", options: [], multiple: false },
    ]);
    await armed();
    return { session, handle, request };
  }

  it("opens a file presented while a question docks without taking the question away", async () => {
    const { session, handle, request } = await asking();
    presented({ files: [`${A}/layout.png`], caption: "The layout.", cwd: A, session: session.token });
    expect(files.media?.files).toEqual([`${A}/layout.png`]);
    flushSync();
    await fireEvent.click(screen.getAllByTestId("question-option")[0]);
    await fireEvent.input(screen.getAllByTestId("question-words")[1], { target: { value: "no" } });
    await fireEvent.click(screen.getByTestId("question-send"));
    await settle();
    expect(replies()).toEqual([{ method: "reply", id: handle, request, answers: [["Red"], ["no"]] }]);
  });

  it("keeps what was picked and typed while the dock is drawn again, and sends it", async () => {
    const { handle, request } = await asking();
    await fireEvent.click(screen.getAllByTestId("question-option")[1]);
    await fireEvent.input(screen.getAllByTestId("question-words")[1], { target: { value: "make it bold" } });
    // A permission asked meanwhile waits behind the question, and the dock
    // is drawn again.
    fake.ask(handle, "Bash", { command: "ls" });
    flushSync();
    expect(screen.getAllByTestId("question-option")[1]).toHaveAttribute("aria-checked", "true");
    expect(screen.getAllByTestId("question-words")[1]).toHaveValue("make it bold");
    await fireEvent.click(screen.getByTestId("question-send"));
    await settle();
    expect(replies()).toEqual([{ method: "reply", id: handle, request, answers: [["Blue"], ["make it bold"]] }]);
  });

  it("leaves no option picked once words are typed, and sends the words alone", async () => {
    const session = await integrated("Deploy it");
    sessions.active = session.key;
    render(Dock, { sessionKey: session.key, agent: "Claude", active: true });
    const handle = handleOf(session.key)!;
    fake.startTurn(handle);
    const request = fake.question(handle, [
      {
        header: null,
        question: "Which regions?",
        options: [
          { label: "eu", description: "" },
          { label: "us", description: "" },
        ],
        multiple: true,
      },
    ]);
    await armed();
    const checked = () => screen.getAllByTestId("question-option").map((each) => each.getAttribute("aria-checked"));
    const words = screen.getByTestId("question-words");
    const [eu, us] = screen.getAllByTestId("question-option");
    await fireEvent.click(eu);
    await fireEvent.click(us);
    await fireEvent.input(words, { target: { value: " " } });
    expect(checked()).toEqual(["true", "true"]);
    await fireEvent.input(words, { target: { value: "all of them" } });
    expect(checked()).toEqual(["false", "false"]);
    // A pick takes the place of the words.
    await fireEvent.click(eu);
    expect(checked()).toEqual(["true", "false"]);
    expect(words).toHaveValue("");
    await fireEvent.input(words, { target: { value: "none" } });
    await fireEvent.click(screen.getByTestId("question-send"));
    await settle();
    expect(replies()).toEqual([{ method: "reply", id: handle, request, answers: [["none"]] }]);
  });

  /** A session on screen whose agent asks a form: a title to type and a
      team to pick, both required, then labels to pick and notes, both
      optional. */
  async function form() {
    const session = await integrated("File the flaky test");
    sessions.active = session.key;
    render(Dock, { sessionKey: session.key, agent: "Codex", active: true });
    const handle = handleOf(session.key)!;
    fake.startTurn(handle);
    const choices = (...labels: string[]) => labels.map((label) => ({ label, description: null }));
    const request = fake.question(handle, [
      { header: "Title", question: "Title", options: [], multiple: false },
      { header: "Team", question: "Team", options: choices("Core", "Docs"), multiple: false, other: false },
      { header: "Labels", question: "Labels", options: choices("bug", "ci"), multiple: true, other: false, optional: true },
      { header: "Notes", question: "Notes", options: [], multiple: false, optional: true },
    ]);
    await armed();
    return { handle, request };
  }

  it("marks the optional questions and offers Send once the rest are answered, sending none for those left blank", async () => {
    const { handle, request } = await form();
    const marked = screen.getAllByTestId("question").map((each) => within(each).queryByTestId("question-optional") !== null);
    expect(marked).toEqual([false, false, true, true]);
    const send = screen.getByTestId("question-send");
    expect(send).toBeDisabled();
    expect(send).toHaveAttribute("title", "Answer Title and Team to send");
    await fireEvent.input(screen.getAllByTestId("question-words")[0], { target: { value: "Upload test times out" } });
    expect(send).toHaveAttribute("title", "Answer Team to send");
    await fireEvent.click(screen.getByRole("radio", { name: "Core" }));
    expect(send).toBeEnabled();
    expect(send).not.toHaveAttribute("title");
    await fireEvent.click(send);
    await settle();
    expect(replies()).toEqual([
      { method: "reply", id: handle, request, answers: [["Upload test times out"], ["Core"], [], []] },
    ]);
  });

  it("sends on Enter only once the questions that must be answered are", async () => {
    const { handle, request } = await form();
    const [title, notes] = screen.getAllByTestId("question-words");
    await fireEvent.input(notes, { target: { value: "Only on CI" } });
    await fireEvent.keyDown(notes, { key: "Enter" });
    await fireEvent.input(title, { target: { value: "Crash" } });
    await fireEvent.keyDown(title, { key: "Enter" });
    await settle();
    expect(replies()).toEqual([]);
    await fireEvent.click(screen.getByRole("radio", { name: "Core" }));
    await fireEvent.keyDown(title, { key: "Enter" });
    await settle();
    expect(replies()).toEqual([
      { method: "reply", id: handle, request, answers: [["Crash"], ["Core"], [], ["Only on CI"]] },
    ]);
  });

  it("tells each question's field why Send waits, and nothing once it does not", async () => {
    await form();
    const [title] = screen.getAllByTestId("question-words");
    const why = () => document.getElementById(title.getAttribute("aria-describedby")!);
    expect(why()).toHaveTextContent("Answer Title and Team to send");
    for (const group of [screen.getByRole("radiogroup", { name: "Team" }), screen.getByRole("group", { name: "Labels, optional" })]) {
      expect(group).toHaveAttribute("aria-describedby", title.getAttribute("aria-describedby"));
    }
    await fireEvent.input(title, { target: { value: "Crash" } });
    await fireEvent.click(screen.getByRole("radio", { name: "Core" }));
    expect(why()).toHaveTextContent(/^$/);
  });

  it("gives no reason for Send where a lone question is answered by its pick", async () => {
    const session = await integrated("Pick a team");
    sessions.active = session.key;
    render(Dock, { sessionKey: session.key, agent: "Codex", active: true });
    fake.startTurn(handleOf(session.key)!);
    fake.question(handleOf(session.key)!, [
      {
        header: "Team",
        question: "Which team?",
        options: [
          { label: "Core", description: null },
          { label: "Docs", description: null },
        ],
        multiple: false,
      },
    ]);
    flushSync();
    expect(screen.queryByTestId("question-send")).toBeNull();
    expect(screen.getByTestId("question-send-why")).toHaveTextContent(/^$/);
  });

  it("sends what is given to an optional question as to any other", async () => {
    const { handle, request } = await form();
    await fireEvent.input(screen.getAllByTestId("question-words")[0], { target: { value: "Crash" } });
    await fireEvent.click(screen.getByRole("radio", { name: "Docs" }));
    await fireEvent.click(screen.getByRole("checkbox", { name: "ci" }));
    await fireEvent.input(screen.getAllByTestId("question-words")[1], { target: { value: "Only on CI" } });
    await fireEvent.click(screen.getByTestId("question-send"));
    await settle();
    expect(replies()).toEqual([
      { method: "reply", id: handle, request, answers: [["Crash"], ["Docs"], ["ci"], ["Only on CI"]] },
    ]);
  });

  it("asks a lone optional question with Send, and takes its one pick back on a second click", async () => {
    const session = await integrated("Pick a branch");
    sessions.active = session.key;
    render(Dock, { sessionKey: session.key, agent: "Codex", active: true });
    const handle = handleOf(session.key)!;
    fake.startTurn(handle);
    const request = fake.question(handle, [
      {
        header: "Branch",
        question: "Which branch?",
        options: [
          { label: "main", description: null },
          { label: "dev", description: null },
        ],
        multiple: false,
        other: false,
        optional: true,
      },
    ]);
    await armed();
    const main = screen.getByRole("radio", { name: "main" });
    await fireEvent.click(main);
    expect(replies()).toEqual([]);
    expect(main).toHaveAttribute("aria-checked", "true");
    await fireEvent.click(main);
    expect(main).toHaveAttribute("aria-checked", "false");
    const send = screen.getByTestId("question-send");
    expect(send).toBeEnabled();
    await fireEvent.click(send);
    await settle();
    expect(replies()).toEqual([{ method: "reply", id: handle, request, answers: [[]] }]);
  });

  it("keeps a pick of a question that must be answered on a second click", async () => {
    await form();
    const core = screen.getByRole("radio", { name: "Core" });
    await fireEvent.click(core);
    await fireEvent.click(core);
    expect(core).toHaveAttribute("aria-checked", "true");
  });

  it("gives a question back as it was left once a request that took the dock first goes", async () => {
    const starter = await integrated("Fix the slow startup");
    const cache = await startedBy(starter, "Fix the cache", "Work");
    sessions.active = starter.key;
    render(Dock, { sessionKey: starter.key, agent: "Claude", active: true });
    fake.question(handleOf(cache.key)!, [
      { header: "Stage", question: "Which stage?", options: [{ label: "dev", description: "" }], multiple: false },
    ]);
    flushSync();
    await fireEvent.input(screen.getByTestId("question-words"), { target: { value: "staging, once it is up" } });
    // The session's own request comes first, while the user is not at the
    // dock.
    const own = handleOf(starter.key)!;
    fake.startTurn(own);
    const asked = fake.ask(own, "Bash", { command: "ls" });
    flushSync();
    expect(screen.queryByTestId("question-dock")).toBeNull();
    fake.answer(own, asked, "allow");
    await settle();
    flushSync();
    expect(screen.getByTestId("question-words")).toHaveValue("staging, once it is up");
  });

  it("takes a message the user sends meanwhile as the reply, sent once, and lets the question go", async () => {
    const { session, handle, request } = await asking();
    const id = send(session.key, "Green, and make it bold");
    await settle();
    flushSync();
    expect(sends()).toEqual([
      { method: "send", id: handle, message: id, text: "Green, and make it bold", images: [], answering: [request] },
    ]);
    expect(replies()).toEqual([]);
    expect(linkFor(session.key).conversation.open).toEqual([]);
    expect(screen.queryByTestId("question-dock")).toBeNull();
  });

  it("takes a message the user sends as the reply to every question open at once", async () => {
    const { session, handle, request } = await asking();
    const second = fake.question(handle, [
      { header: "Size", question: "Which size?", options: [{ label: "S", description: "" }], multiple: false },
    ]);
    const id = send(session.key, "Green, size M");
    await settle();
    expect(sends()).toEqual([
      { method: "send", id: handle, message: id, text: "Green, size M", images: [], answering: [request, second] },
    ]);
    expect(linkFor(session.key).conversation.open).toEqual([]);
  });

  it("takes a message with images as the reply, the images going with it", async () => {
    const { session, handle, request } = await asking();
    const image = { mediaType: "image/png", data: "AAAA" };
    const id = send(session.key, "This one", [image]);
    await settle();
    expect(sends()).toEqual([
      { method: "send", id: handle, message: id, text: "This one", images: [image], answering: [request] },
    ]);
    expect(linkFor(session.key).conversation.open).toEqual([]);
  });

  it("leaves the question open when the user sends a slash command", async () => {
    const { session, handle, request } = await asking();
    const id = send(session.key, "/compact");
    await settle();
    expect(sends()).toEqual([{ method: "send", id: handle, message: id, text: "/compact", images: [] }]);
    expect(linkFor(session.key).conversation.open.map((open) => open.request)).toEqual([request]);
  });

  it("leaves the question open when a session that started it sends a message", async () => {
    const { session, request } = await asking();
    const director = await integrated("Lead the work");
    send(session.key, "Check the cache first", [], director.key);
    await settle();
    expect(sends().at(-1)).not.toHaveProperty("answering");
    expect(linkFor(session.key).conversation.open.map((open) => open.request)).toEqual([request]);
  });

  it("leaves the question open when a plugin sends a message", async () => {
    const { session, request } = await asking();
    send(session.key, "The build is green", [], pluginMark("local", "builds"));
    await settle();
    expect(sends().at(-1)).not.toHaveProperty("answering");
    expect(linkFor(session.key).conversation.open.map((open) => open.request)).toEqual([request]);
  });

  it("leaves a subagent's question open when the user sends a message, which waits behind it", async () => {
    const { session, handle, request } = await asking();
    const call = fake.startTool(handle, "Agent", { description: "Look around" });
    const asked = fake.question(
      handle,
      [{ header: "Stage", question: "Which stage?", options: [{ label: "dev", description: "" }], multiple: false }],
      call,
    );
    const id = send(session.key, "Green, and make it bold");
    await settle();
    expect(sends()).toEqual([
      { method: "send", id: handle, message: id, text: "Green, and make it bold", images: [], answering: [request] },
    ]);
    expect(linkFor(session.key).conversation.open.map((open) => open.request)).toEqual([asked]);
  });

  it("leaves a permission open when the user sends a message, which waits behind it", async () => {
    const session = await integrated("Clean up");
    const handle = handleOf(session.key)!;
    fake.startTurn(handle);
    const asked = fake.ask(handle, "Bash", { command: "rm -rf build" });
    const id = send(session.key, "keep the cache");
    await settle();
    expect(sends()).toEqual([{ method: "send", id: handle, message: id, text: "keep the cache", images: [] }]);
    expect(linkFor(session.key).conversation.open.map((open) => open.request)).toEqual([asked]);
  });
});

describe("a request asked before Chord restarted", () => {
  const replies = () => fake.calls.filter((call) => call.method === "reply");
  const restartedSends = () =>
    fake.calls.filter((call) => call.method === "send" && "message" in call && call.message.startsWith("restarted-"));

  async function docked(title: string) {
    const session = await integrated(title);
    sessions.active = session.key;
    render(Dock, { sessionKey: session.key, agent: "Claude", active: true });
    const handle = handleOf(session.key)!;
    return { session, handle, conversation: linkFor(session.key)!.conversation.sessionId! };
  }

  const colours = [
    {
      header: "Colour",
      question: "Which colour?",
      options: [
        { label: "Red", description: "" },
        { label: "Blue", description: "" },
      ],
      multiple: false,
    },
    { header: null, question: "Anything else?", options: [], multiple: false },
  ];

  it("comes back with what the user had picked and typed, says how its answer goes, and sends it", async () => {
    const { handle, conversation } = await docked("Pick a colour");
    // What the user gave before the restart, as the window kept it.
    keepDraft(conversation, "request-1", { picked: [["Blue"], []], own: ["", "make it bold"] }, colours.map((q) => ({ ...q, secret: false, other: true, optional: false })));
    const request = fake.question(handle, colours, null, true);
    expect(request).toBe("restored:request-1");
    flushSync();
    const dock = screen.getByTestId("question-dock");
    expect(dock).toHaveAttribute("data-restarted");
    expect(within(dock).getByTestId("ask-restarted").textContent).toBe(
      "Chord restarted while this waited. Your answer goes to Claude as a message that names the question.",
    );
    expect(screen.getAllByTestId("question-option")[1]).toHaveAttribute("aria-checked", "true");
    expect(screen.getAllByTestId("question-words")[1]).toHaveValue("make it bold");
    await armed();
    await fireEvent.click(screen.getByTestId("question-send"));
    await settle();
    expect(replies()).toEqual([{ method: "reply", id: handle, request, answers: [["Blue"], ["make it bold"]] }]);
    expect(restartedSends()).toHaveLength(1);
    flushSync();
    expect(screen.queryByTestId("question-dock")).toBeNull();
    // Answered, its draft goes.
    expect(keptDraft(conversation, request)).toBeNull();
  });

  it("keeps what the user picks and types as they go, for a restart before they send", async () => {
    const { handle, conversation } = await docked("Pick a colour");
    const request = fake.question(handle, colours);
    flushSync();
    expect(screen.getByTestId("question-dock")).not.toHaveAttribute("data-restarted");
    expect(screen.queryByTestId("ask-restarted")).toBeNull();
    await armed();
    await fireEvent.click(screen.getAllByTestId("question-option")[0]);
    await fireEvent.input(screen.getAllByTestId("question-words")[1], { target: { value: "and quick" } });
    expect(keptDraft(conversation, request)).toEqual({ picked: [["Red"], []], own: ["", "and quick"] });
  });

  it("never keeps the words of a secret question, and says its answer cannot go as a message", async () => {
    const { handle, conversation } = await docked("Sign in");
    const request = fake.question(handle, [{ header: null, question: "The password?", options: [], multiple: false, secret: true }], null, true);
    flushSync();
    expect(screen.getByTestId("ask-restarted").textContent).toBe(
      "Chord restarted while this waited. A secret answer cannot go as a message: decline it, and ask Claude to ask again.",
    );
    await fireEvent.input(screen.getByTestId("question-secret"), { target: { value: "hunter2" } });
    expect(keptDraft(conversation, request)).toEqual({ picked: [[]], own: [""] });
  });

  it("takes no answer for a moment once another request is put in its place under its id", async () => {
    const { handle } = await docked("Clean up");
    const put = (command: string, mark?: string) =>
      fake.emit(handle, {
        type: "permissionAsked",
        request: "p-1",
        call: null,
        parent: null,
        tool: "Bash",
        input: { command },
        truncated: false,
        description: null,
        path: null,
        readsOnly: false,
        choices: [{ choice: "allow", remembers: null, message: false }, { choice: "deny", remembers: null, message: false }],
        ...(mark === undefined ? {} : { mark }),
      });
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    put("ls", "m1");
    flushSync();
    vi.advanceTimersByTime(500);
    flushSync();
    // Told again as it was put, it is the same request.
    put("ls", "m1");
    flushSync();
    expect(screen.getByTestId("choice-allow")).not.toHaveAttribute("aria-disabled", "true");
    screen.getByTestId("choice-allow").focus();
    put("rm -rf build", "m2");
    flushSync();
    expect(screen.getByTestId("permission-object")).toHaveTextContent("rm -rf build");
    expect(screen.getByTestId("choice-allow")).toHaveAttribute("aria-disabled", "true");
    await fireEvent.click(screen.getByTestId("choice-allow"));
    await fireEvent.keyDown(screen.getByTestId("choice-allow"), { key: "1" });
    expect(answers()).toEqual([]);
    vi.advanceTimersByTime(499);
    flushSync();
    expect(screen.getByTestId("choice-allow")).toHaveAttribute("aria-disabled", "true");
    vi.advanceTimersByTime(1);
    flushSync();
    await fireEvent.click(screen.getByTestId("choice-allow"));
    expect(answers()).toMatchObject([{ request: "p-1", choice: "allow" }]);
  });

  describe("answered as another takes its place under its id", () => {
    const permission = (handle: string, mark: string, page?: string) =>
      fake.emit(handle, {
        type: "permissionAsked",
        request: "r-1",
        call: null,
        parent: null,
        tool: "Bash",
        input: { command: mark },
        truncated: false,
        description: null,
        path: null,
        readsOnly: false,
        choices: [{ choice: "allow", remembers: null, message: false }, { choice: "deny", remembers: null, message: false }],
        mark,
        ...(page === undefined ? {} : { page }),
      });
    const question = (handle: string, mark: string) =>
      fake.emit(handle, {
        type: "questionAsked",
        request: "r-1",
        call: null,
        parent: null,
        mark,
        questions: [{ header: null, question: mark, options: [], multiple: false, secret: false, other: true, optional: false }],
      });
    const seam = () => (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;

    for (const [kind, put, give] of [
      ["permission", permission, (key: string) => answer(key, "r-1", "allow")],
      ["question", question, (key: string) => reply(key, "r-1", [["blue"]])],
    ] as const)
      it(`leaves the ${kind} that took the place open, with no error, and answers it by its own mark`, async () => {
        const { session, handle } = await docked("Clean up");
        put(handle, "m1");
        const link = linkFor(session.key);
        // The agent asks again while the answer is on its way.
        const method = kind === "permission" ? "integratedAnswer" : "integratedReply";
        const given = seam()[method] as (...args: unknown[]) => Promise<void>;
        seam()[method] = async (...args: unknown[]) => {
          await settle();
          put(handle, "m2");
          return given(...args);
        };
        give(session.key);
        await settle();
        await settle();
        const told = () => fake.calls.filter((call) => call.method === "answer" || call.method === "reply");
        expect(told()).toEqual([]);
        expect(link.conversation.open).toMatchObject([{ request: "r-1", answering: false, error: null, asked: { mark: "m2" } }]);
        // Nor once the refusal was held for word of another answer.
        await new Promise((resolve) => setTimeout(resolve, 1100));
        expect(link.conversation.open).toMatchObject([{ request: "r-1", answering: false, error: null }]);
        seam()[method] = given;
        give(session.key);
        await settle();
        expect(told()).toMatchObject([{ request: "r-1", mark: "m2" }]);
        expect(link.conversation.open).toEqual([]);
      });

    it("opens a page only once while its browser is starting", async () => {
      const { session, handle } = await docked("Sign in");
      permission(handle, "first", "https://one.example");
      const opening = Promise.withResolvers<void>();
      const open = vi.fn(() => opening.promise);
      seam().openUrl = open;
      openPage(session.key, "r-1", "https://one.example");
      openPage(session.key, "r-1", "https://one.example");
      expect(open).toHaveBeenCalledTimes(1);
      opening.resolve();
      await settle();
    });

    it("does not open a stale page for a replacement request", async () => {
      const { session, handle } = await docked("Sign in");
      permission(handle, "first", "https://one.example");
      permission(handle, "second", "https://two.example");
      const open = vi.fn(async () => {});
      seam().openUrl = open;
      openPage(session.key, "r-1", "https://one.example");
      expect(open).not.toHaveBeenCalled();
      expect(answers()).toEqual([]);
      expect(linkFor(session.key).conversation.open[0].asked.mark).toBe("second");
    });

    it("lets no server go on for a page opened for the request before it", async () => {
      const { session, handle } = await docked("Sign in");
      permission(handle, "m1", "https://one.example");
      const opening = Promise.withResolvers<void>();
      seam().openUrl = () => opening.promise;
      openPage(session.key, "r-1", "https://one.example");
      permission(handle, "m2", "https://two.example");
      opening.resolve();
      await settle();
      expect(answers()).toEqual([]);
      const { open } = linkFor(session.key).conversation;
      expect(open).toMatchObject([{ answering: false, error: null }]);
      openPage(session.key, "r-1", "https://two.example");
      await settle();
      expect(answers()).toMatchObject([{ request: "r-1", choice: "allow", mark: "m2" }]);
    });
  });

  it("goes by the id alone where the core gives no mark", async () => {
    const { handle } = await docked("Clean up");
    const put = (question: string) =>
      fake.emit(handle, {
        type: "questionAsked",
        request: "q-1",
        call: null,
        parent: null,
        questions: [{ header: null, question, options: [], multiple: false, secret: false, other: true, optional: false }],
      });
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    put("The first?");
    flushSync();
    vi.advanceTimersByTime(500);
    flushSync();
    await fireEvent.input(screen.getByTestId("question-words"), { target: { value: "blue" } });
    put("The first, again?");
    flushSync();
    expect(screen.getByTestId("question-words")).toHaveValue("blue");
    await fireEvent.click(screen.getByTestId("question-send"));
    expect(fake.calls.at(-1)).toEqual({ method: "reply", id: handle, request: "q-1", answers: [["blue"]] });
  });

  for (const secret of [false, true])
    it(`starts empty for a question put in the place of ${secret ? "a secret one" : "another"} under its id`, async () => {
      const { session, handle, conversation } = await docked("Sign in");
      const put = (mark: string, question: string, hidden: boolean) =>
        fake.emit(handle, {
          type: "questionAsked",
          request: "q-1",
          call: null,
          parent: null,
          mark,
          questions: [{ header: null, question, options: [], multiple: false, secret: hidden, other: true, optional: false }],
        });
      put("m1", "The first?", secret);
      flushSync();
      await fireEvent.input(screen.getByTestId(secret ? "question-secret" : "question-words"), { target: { value: "hunter2" } });
      const drafts = linkFor(session.key).questionDrafts;
      expect(JSON.stringify([...drafts.values()])).toContain("hunter2");
      put("m2", "The second?", false);
      expect(JSON.stringify([...drafts.values()])).not.toContain("hunter2");
      flushSync();
      expect(screen.getByTestId("question-dock")).toHaveTextContent("The second?");
      expect(screen.getByTestId("question-words")).toHaveValue("");
      await fireEvent.input(screen.getByTestId("question-words"), { target: { value: "blue" } });
      expect(keptDraft(conversation, "q-1", "m2")).toEqual({ picked: [[]], own: ["blue"] });
      expect(JSON.stringify(localStorage)).not.toContain("hunter2");
    });

  it("offers a permission's answers but the one that stops the turn, and says an allow asks for the call again", async () => {
    const { handle } = await docked("Run the tests");
    const request = fake.ask(handle, "Bash", { command: "npm test" }, { beforeRestart: true });
    flushSync();
    const dock = screen.getByTestId("permission-dock");
    expect(dock).toHaveAttribute("data-restarted");
    expect(within(dock).getByTestId("ask-restarted").textContent).toBe(
      "Chord restarted while this waited, so the call did not run. Allowing it asks Claude to make the same call again, which then runs without asking.",
    );
    const more = screen.queryByTestId("choice-more");
    if (more !== null) await fireEvent.click(more);
    expect(screen.queryByTestId("choice-cancel")).toBeNull();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    vi.advanceTimersByTime(500);
    flushSync();
    vi.useRealTimers();
    await armed();
    await fireEvent.click(screen.getByTestId("choice-allow"));
    await settle();
    expect(answers()).toEqual([{ method: "answer", id: handle, request, choice: "allow", message: null }]);
    expect(restartedSends()).toHaveLength(1);
  });
});
