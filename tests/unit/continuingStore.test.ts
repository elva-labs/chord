import { windowStorage } from "$lib/windowStorage";
import { flushSync, tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  ContinueCheckLine,
  ContinueChecks,
  ContinueChoice,
  ContinueOutcome,
  ContinueProgress,
  ContinueUndone,
  ContinueWaitingRun,
  Continued,
  ElsewhereSession,
  MovedBack,
  MovedHere,
} from "$lib/core";
import { checkSetup, setup } from "$lib/setup.svelte";
import { machineLists } from "$lib/machineLists.svelte";
import { moveCommand } from "$lib/moveCommands";
import { accounts } from "$lib/accounts.svelte";
import { chordAccount } from "$lib/chordAccount.svelte";
import {
  answerMove,
  ask,
  nextMoveQuestion,
  waitForSetup,
  cancelMove,
  continuing,
  dismissMove,
  followContinuing,
  forgetMove,
  moveHere,
  moveNow,
  onItsWay,
  onResumeRun,
  refreshArrived,
  refreshWaiting,
  resetContinuing,
  settleUnsure,
  startReturning,
  stayHere,
  undoMove,
} from "$lib/continuing.svelte";
import { lineFor, rereadLines } from "$lib/continuedLines";
import { elsewhere, closeElsewhere, showElsewhere } from "$lib/elsewhere.svelte";
import { flash, resetFlash } from "$lib/flash.svelte";
import { harnesses } from "$lib/harness.svelte";
import { readLoginStore, sessionDir } from "$lib/logins.svelte";
import { heldAway, heldHere, movedAwayOf } from "$lib/movedAway.svelte";
import { relay } from "$lib/relay.svelte";
import { reopen } from "$lib/reopen.svelte";
import { resetSessionKinds } from "$lib/sessionKind.svelte";
import { close, create, keepTokenFor, reset as resetSessions, sessions } from "$lib/sessions.svelte";
import { startup } from "$lib/startup.svelte";
import { workspace } from "$lib/workspace.svelte";

vi.mock("$lib/persist", () => ({ persist: () => {} }));

const PROJECT = "/u/sam/chord";

const ONE: ElsewhereSession = {
  token: "t1",
  project: PROJECT,
  title: "Tide times",
  harness: "claude-code",
  harnessAccount: null,
  started: null,
  lastTurn: 1000,
  machineId: "m2",
  machine: "Juniper",
  turn: "idle",

};

const CONTINUED: Continued = {
  token: "t1",
  harness: "claude-code",
  harnessAccount: null,
  placed: { conversation: {}, session: "abc", receipt: {} },
  folder: PROJECT,
  project: PROJECT,
  checkout: PROJECT,
  worktree: false,
  branch: "feat",
  head: "4c1e9a2f00112233",
  kept: null,
  machineId: "m2",
  machine: "Juniper",
  unpushed: 0,
  changed: 0,
  workAt: null,
  leftOut: [],
  leftOutMore: 0,
  workNotCarried: null,
  fromPlatform: "macos",
  projectRootThere: PROJECT,
};
const DONE: ContinueOutcome = { outcome: "continued", ...CONTINUED };
const WAITING = {
  reason: "The account did not answer.",
  checkout: PROJECT,
  kept: null,
  whole: true,
  onlyForget: false,
  worktree: false,
  backOn: "main",
};
const RUN: ContinueWaitingRun = {
  token: "t1",
  project: PROJECT,
  title: "Tide times",
  harness: "claude-code",
  harnessAccount: null,
  machineId: "m2",
  machine: "Juniper",
  waiting: WAITING,
};
const ARRIVED: MovedHere = { token: "t1", machineId: "m2", machine: "Juniper", at: 5, checkout: PROJECT, worktree: false, branch: "feat", kept: null, returning: false, undo: true, title: "Tide times", continued: CONTINUED };
const BACK: MovedBack = { outcome: "back", machine: null, left: null, conversation: false, files: false };

function checks(lines: ContinueCheckLine[] = []): ContinueChecks {
  return {
    token: "t1",
    machineId: "m2",
    machine: "Juniper",
    harness: "claude-code",
    harnessAccount: null,
    project: PROJECT, trustFolder: PROJECT, trustConfig: "",
    into: "checkout",
    places: [],
    lines,
    canContinue: true,
    warned: false,
  };
}
const TOO_LARGE: ContinueCheckLine = {
  kind: "leftOut",
  files: [{ path: "a.mov", reason: "tooLarge", size: 5e7 } as never],
  more: 0,
  level: "warn",
  text: "a.mov stays.",
  id: "left:a.mov",
};
const NO_ACCOUNT: ContinueCheckLine = { kind: "noAccount", account: "Side projects", level: "refuse", text: "Not here.", id: "account" };

let progress: ((said: ContinueProgress) => void) | null = null;
const heldAs: { state: string }[] = [];
const fake = {
  integratedTrustStatus: vi.fn(async () => ({ trusted: true, resolved: PROJECT, target: PROJECT, foreign: null })),
  integratedTrust: vi.fn(async () => {}),
  accountContinueChecks: vi.fn(async (_token: string, _folders: string[], _into: null, _account: string | null, _now?: boolean) => checks()),
  accountContinue: vi.fn(async (_choice: ContinueChoice, _attempt: string): Promise<ContinueOutcome> => DONE),
  accountContinueCancel: vi.fn(async () => {}),
  accountContinueClaim: vi.fn(async (): Promise<ContinueOutcome> => DONE),
  accountContinueUndo: vi.fn(async (): Promise<ContinueUndone> => ({ left: null, worktree: false, backOn: null })),
  accountContinueForget: vi.fn(async () => {}),
  accountContinueWaiting: vi.fn(async (): Promise<ContinueWaitingRun[]> => []),
  accountMovedHere: vi.fn(async (): Promise<MovedHere[]> => [ARRIVED]),
  accountMoveBack: vi.fn(async (): Promise<MovedBack> => BACK),
  accountMovedBackTold: vi.fn(async () => {}),
  accountStayHere: vi.fn(async () => {}),
  sessionStartHereAnyway: vi.fn(async () => ({ state: "released" })),
  onAccountContinueProgress: async (handler: (said: ContinueProgress) => void) => {
    progress = handler;
    return () => {};
  },
  relayOpen: vi.fn(async () => ({ host: "chord://juniper" })),
  sessionHold: vi.fn(async (_host: string, request: { cancel?: boolean; now?: boolean }) =>
    request.cancel ? { state: "released" } : request.now ? { state: "held" } : (heldAs.shift() ?? { state: "held" }),
  ),
  sessionsHeld: vi.fn(async () => ({ rows: [] })),
  integratedStop: vi.fn(async () => {}),
  projectInfo: async (path: string) => ({ path, name: "chord", repository: path, isGit: true }),
  setWindowTitle: async () => {},
};

/** Its machine is there and may be opened, or asleep. */
function reachable(state: "online" | "asleep" = "online") {
  relay.standing = { state: "connected" } as never;
  relay.machines = [{ device: "d2", machine: "m2", name: "Juniper", state, choosable: state === "online", looking: false, lastSeen: 0 } as never];
}

const move = () => continuing.moves.t1;

beforeEach(() => {
  vi.clearAllMocks();
  heldAs.length = 0;
  progress = null;
  startup.settled = true;
  resetContinuing();
  closeElsewhere();
  localStorage.removeItem("chord.continuedLines");
  rereadLines();
  resetSessions();
  harnesses.integrable = ["claude-code"];
  resetSessionKinds();
  elsewhere.listed = { session: ONE, project: PROJECT };
  workspace.open = [{ path: PROJECT, name: "chord", repository: PROJECT, identity: { remote: "github.com/example/chord" }, isGit: true } as never];
  workspace.active = PROJECT;
  reachable();
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = fake;
});

afterEach(() => {
  resetContinuing();
  startup.settled = false;
  vi.useRealTimers();
  vi.restoreAllMocks();
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
  workspace.open = [];
  workspace.active = null;
  relay.machines = [];
  harnesses.integrable = [];
  accounts.list = {};
  elsewhere.listed = null;
  chordAccount.overview.movedAway = [];
});

describe("moving a session here", () => {
  it("reads the arrival from Default before the first run captures its login", async () => {
    const login = { harness: "claude-code", directory: "/old", folder: "/old", defaultFolder: "/own", account: "Work" };
    const sessionLogins = { "claude-code:abc": login, "token:t1": login };
    Object.assign(window, { __CHORD_CORE__: { ...fake, sessionStoreGet: async () => ({ data: { sessionLogins } }) } });
    await readLoginStore(PROJECT);
    fake.accountContinue.mockResolvedValueOnce({ ...DONE, switchFromNotes: false });
    const row = (await moveHere("t1"))!;
    expect(sessionDir(row)).toBeUndefined();
  });

  it("holds its machine, reads what it sent, and goes on under its token with nothing asked", async () => {
    showElsewhere("t1");
    const session = (await moveHere("t1"))!;
    expect(fake.sessionHold.mock.invocationCallOrder[0]).toBeLessThan(fake.accountContinueChecks.mock.invocationCallOrder[1]);
    expect(fake.accountContinueChecks.mock.invocationCallOrder[0]).toBeLessThan(fake.sessionHold.mock.invocationCallOrder[0]);
    expect(fake.accountContinueChecks.mock.calls[0][4]).toBe(true);
    const choice = fake.accountContinue.mock.calls[0][0];
    expect(choice).toMatchObject({ token: "t1", into: null, account: null });
    expect(choice.claim).toBeTruthy();
    expect(session).toMatchObject({ token: "t1", kind: "integrated", resumedFrom: "abc", title: "Tide times" });
    expect(lineFor("t1")).toContain("moved from Juniper");
    expect(move()).toBeUndefined();
    expect(sessions.active).toBe(session.key);
    expect(elsewhere.open).toBeNull();
    // The hold ends with the claim, not by taking it back.
    expect(fake.sessionHold.mock.calls.some(([, request]) => request.cancel)).toBe(false);
  });

  it("leaves what is on screen there when the session that moved is not", async () => {
    const front = create(PROJECT, null, "claude-code");
    await moveHere("t1");
    expect(sessions.active).toBe(front.key);
    expect(sessions.all).toHaveLength(2);
  });

  it("requires a reachable machine even with an account copy", async () => {
    reachable("asleep");
    expect(await moveHere("t1")).toBeNull();
    expect(move()).toMatchObject({ phase: "failed", text: expect.stringContaining("awake") });
    expect(fake.sessionHold).not.toHaveBeenCalled();
    expect(fake.accountContinue).not.toHaveBeenCalled();
  });

  it("waits for the turn there while the session can still be written to, until Move now", async () => {
    heldAs.push(...Array.from({ length: 50 }, () => ({ state: "waiting" })));
    const going = moveHere("t1");
    await vi.waitFor(() => expect(fake.sessionHold).toHaveBeenCalled());
    await vi.waitFor(() => expect(onItsWay("t1")).toBe(false));
    moveNow("t1");
    expect(await going).not.toBeNull();
    expect(fake.sessionHold.mock.calls.some(([, request]) => request.now)).toBe(true);
  });

  it("shows questions in the order they arrive and drops answered ones", async () => {
    const question = { text: "Missing agent", tip: null, way: null, other: null, missing: null, ids: [] };
    const first = ask("2", question);
    const second = ask("1", question);
    expect(nextMoveQuestion()?.token).toBe("2");
    cancelMove("2");
    expect(await first).toBe("cancel");
    expect(nextMoveQuestion()?.token).toBe("1");
    cancelMove("1");
    expect(await second).toBe("cancel");
    expect(nextMoveQuestion()).toBeNull();
  });

  it("asks the local core to map the working folder before an offer", async () => {
    vi.spyOn(machineLists, "machines", "get").mockReturnValue([{
      machine: ONE.machineId, platform: "linux", rows: [{ ...ONE, project: "/there", cwd: "/there/pkg", identity: workspace.open[0].identity }],
    } as never]);
    fake.accountContinueChecks.mockRejectedValueOnce("That session is not on another machine");
    await moveHere("t1");
    expect(fake.integratedTrustStatus).toHaveBeenNthCalledWith(1, expect.objectContaining({
      project: PROJECT, moveFrom: { projectRoot: "/there", folder: "/there/pkg", platform: "linux" },
    }));
  });

  it("pins the active checkout through both checks and the move", async () => {
    workspace.open.unshift({ ...workspace.open[0], path: "/inactive", repository: "/inactive" });
    fake.accountContinueChecks.mockRejectedValueOnce("That session is not on another machine");
    await moveHere("t1");
    expect(fake.integratedTrustStatus).toHaveBeenCalledWith(expect.objectContaining({ project: PROJECT }));
    expect(fake.accountContinueChecks.mock.calls.map(call => call[1])).toEqual([[PROJECT], [PROJECT]]);
    expect(fake.accountContinue.mock.calls[0][0].folders).toEqual([PROJECT]);
  });

  it("cancels a trust question before any source hold or grant", async () => {
    fake.accountContinueChecks.mockRejectedValueOnce("That session is not on another machine");
    fake.integratedTrustStatus.mockResolvedValueOnce({ trusted: false, target: "/shown", resolved: "/shown", foreign: null });
    const going = moveHere("t1");
    await vi.waitFor(() => expect(move()?.phase).toBe("asking"));
    answerMove("t1", "cancel");
    expect(await going).toBeNull();
    expect(fake.sessionHold).not.toHaveBeenCalled();
    expect(fake.integratedTrust).not.toHaveBeenCalled();
    expect(fake.accountContinue).not.toHaveBeenCalled();
  });

  it("keeps the source running while asking to trust the destination and checks again", async () => {
    fake.integratedTrustStatus.mockResolvedValueOnce({ trusted: false, target: "/real", resolved: "/real", foreign: null });
    const going = moveHere("t1");
    await vi.waitFor(() => expect(move()?.phase).toBe("asking"));
    expect(fake.sessionHold).not.toHaveBeenCalled();
    expect(fake.integratedTrust).not.toHaveBeenCalled();
    answerMove("t1", "go");
    expect(await going).not.toBeNull();
    expect(fake.integratedTrust).toHaveBeenCalledWith(expect.objectContaining({ expected: "/real" }));
    expect(fake.integratedTrustStatus).toHaveBeenCalledTimes(3);
  });

  it("asks about a file left behind before holding the machine, and goes on past it", async () => {
    fake.accountContinueChecks.mockResolvedValue(checks([TOO_LARGE]));
    const going = moveHere("t1");
    await vi.waitFor(() => expect(move()?.phase).toBe("asking"));
    expect(fake.sessionHold).not.toHaveBeenCalled();
    answerMove("t1", "go");
    expect(await going).not.toBeNull();
    expect(fake.accountContinue.mock.calls[0][0].warnings).toContain(TOO_LARGE.id);
    fake.accountContinueChecks.mockResolvedValue(checks());
  });

  it("omits Move here in the palette for a session another one started", () => {
    showElsewhere(ONE.token);
    expect(moveCommand()).toMatchObject({ command: "moveHere" });
    vi.spyOn(machineLists, "machines", "get").mockReturnValue([{
      machine: ONE.machineId, rows: [{ token: ONE.token, starter: "parent" }],
    } as never]);
    expect(moveCommand()).toBeNull();
  });

  it("keeps the session and source on the question after the live listing goes", async () => {
    fake.accountContinueChecks.mockResolvedValue(checks([TOO_LARGE]));
    const going = moveHere("t1");
    await vi.waitFor(() => expect(nextMoveQuestion()?.token).toBe("t1"));
    closeElsewhere();
    relay.machines = [];
    expect(nextMoveQuestion()).toMatchObject({ name: ONE.title, project: PROJECT, source: "Juniper" });
    cancelMove("t1");
    expect(await going).toBeNull();
    fake.accountContinueChecks.mockResolvedValue(checks());
  });

  it("lets the machine go while it asks about what only its latest showed", async () => {
    fake.accountContinueChecks.mockResolvedValueOnce(checks()).mockResolvedValue(checks([TOO_LARGE]));
    const going = moveHere("t1");
    await vi.waitFor(() => expect(move()?.phase).toBe("asking"));
    expect(fake.sessionHold.mock.calls.at(-1)?.[1].cancel).toBe(true);
    answerMove("t1", "cancel");
    expect(await going).toBeNull();
    fake.accountContinueChecks.mockResolvedValue(checks());
  });

  it("asks nothing once it was cancelled as its machine was let go", async () => {
    fake.accountContinueChecks.mockResolvedValueOnce(checks()).mockResolvedValue(checks([TOO_LARGE]));
    fake.sessionHold.mockImplementation(async (_host, request) => {
      if (request.cancel) cancelMove("t1");
      return { state: request.cancel ? "released" : "held" };
    });
    expect(await moveHere("t1")).toBeNull();
    expect(move()).toBeUndefined();
    // Nor starts another round where what changed is nothing to ask about.
    fake.accountContinueChecks.mockResolvedValue(checks());
    fake.accountContinue.mockResolvedValueOnce({ outcome: "refused", lines: [] });
    expect(await moveHere("t1")).toBeNull();
    expect(move()).toBeUndefined();
    expect(fake.accountContinue).toHaveBeenCalledTimes(1);
    fake.sessionHold.mockImplementation(async (_host, request) =>
      request.cancel ? { state: "released" } : request.now ? { state: "held" } : (heldAs.shift() ?? { state: "held" }),
    );
    fake.accountContinueChecks.mockResolvedValue(checks());
  });

  it.each(["Setup", "detect"])("resumes when %s finds the missing agent and stops checking", async (via) => {
    const id = "claude-code";
    const path = "/bin/claude";
    const detect = vi.fn(async () => ({ id, path, fromLoginShell: true, caps: { integrated: true } }));
    const setupChecks = async () => ({ checks: [{ id, path, agent: true }] });
    Object.assign(window, { __CHORD_CORE__: { ...fake, detect, setupChecks } });
    harnesses.installed = [];
    fake.accountContinueChecks.mockResolvedValueOnce(checks([
      { kind: "noHarness", harness: id, level: "refuse", id: "agent", text: "Install it." },
    ]));
    const stop = followContinuing();
    try {
      const going = moveHere("t1");
      await vi.waitFor(() => expect(move()?.phase).toBe("asking"));
      vi.useFakeTimers();
      waitForSetup("t1", true);
      flushSync();
      if (via === "Setup") await checkSetup(true);
      else await vi.advanceTimersByTimeAsync(5000);
      flushSync();
      expect(await going).not.toBeNull();
      expect(harnesses.paths[id]).toBe(path);
      await vi.advanceTimersByTimeAsync(10000);
      expect(detect).toHaveBeenCalledTimes(via === "Setup" ? 0 : 1);
    } finally {
      stop();
      setup.found = null;
      harnesses.installed = [];
      delete harnesses.paths[id];
    }
  });

  it.each(["online", "offline", "unlisted"])("checks the source before cancelling a setup wait (%s)", async state => {
    vi.spyOn(machineLists, "ready", "get").mockReturnValue(true);
    vi.spyOn(machineLists, "machines", "get").mockReturnValue(state === "unlisted" ? [] : [
      { machine: ONE.machineId, state, rows: [] } as never,
    ]);
    fake.accountContinueChecks.mockResolvedValueOnce(checks([NO_ACCOUNT]));
    const stop = followContinuing();
    try {
      const going = moveHere("t1");
      await vi.waitFor(() => expect(move()?.phase).toBe("asking"));
      closeElsewhere();
      waitForSetup("t1", true);
      flushSync();
      if (state !== "online") {
        await tick();
        expect(move()).toMatchObject({ phase: "asking", waitingForSetup: true });
        cancelMove("t1");
      }
      expect(await going).toBeNull();
      expect(move()).toBeUndefined();
      expect(fake.accountContinue).not.toHaveBeenCalled();
    } finally {
      stop();
    }
  });

  it.each(["failed", "cancelled"])("keeps another dialog open when the hold after setup is %s", async (result) => {
    harnesses.installed = ["claude-code"];
    fake.accountContinueChecks.mockResolvedValueOnce(checks([NO_ACCOUNT]));
    const stop = followContinuing();
    try {
      const going = moveHere("t1");
      await vi.waitFor(() => expect(nextMoveQuestion()?.token).toBe("t1"));
      waitForSetup("t1", true);
      const other = ask("t2", { text: "Missing agent", tip: null, way: null, other: null, missing: null, ids: [] });
      expect(nextMoveQuestion()?.token).toBe("t2");
      fake.sessionHold.mockImplementationOnce(async () => {
        if (result === "cancelled") cancelMove("t1");
        return { state: "failed", reason: "Account full." };
      });
      accounts.list = { "Side projects": { "claude-code": "/a" } };
      flushSync();
      expect(await going).toBeNull();
      expect(fake.sessionHold.mock.calls.at(-1)?.[1].cancel).toBe(true);
      expect(fake.accountContinue).not.toHaveBeenCalled();
      if (result === "cancelled") expect(move()).toBeUndefined();
      else expect(move()).toMatchObject({
        phase: "failed", text: "It could not move here, so it is still on Juniper. Account full.",
      });
      expect(nextMoveQuestion()?.token).toBe("t2");
      cancelMove("t2");
      expect(await other).toBe("cancel");
      expect(nextMoveQuestion()).toBeNull();
    } finally {
      stop();
    }
  });

  it("goes on by itself once the missing account is here, or under the one picked", async () => {
    harnesses.installed = ["claude-code"];
    fake.accountContinueChecks.mockImplementation(async (_t, _f, _i, account) =>
      checks(account === null && accounts.list["Side projects"] === undefined ? [NO_ACCOUNT] : []),
    );
    const stop = followContinuing();
    const going = moveHere("t1");
    await vi.waitFor(() => expect(move()?.phase).toBe("asking"));
    answerMove("t1", { account: "Default" });
    expect(await going).not.toBeNull();
    expect(fake.accountContinue.mock.calls[0][0].account).toBe("Default");
    stop();
    fake.accountContinueChecks.mockImplementation(async () => checks());
  });

  it("shows the bytes that came, and cannot be cancelled once its home moves", async () => {
    let finish!: (outcome: ContinueOutcome) => void;
    fake.accountContinue.mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
    const going = moveHere("t1");
    await vi.waitFor(() => expect(fake.accountContinue).toHaveBeenCalled());
    const said = { token: "t1", remote: null, count: null } as const;
    progress!({ ...said, step: "conversation", state: "loading", count: 6, total: 18 });
    expect(move()).toMatchObject({ count: 6, total: 18, late: false });
    progress!({ ...said, step: "home", state: "started" });
    expect(move()).toMatchObject({ count: null, total: null, late: true });
    cancelMove("t1");
    expect(fake.accountContinueCancel).not.toHaveBeenCalled();
    finish(DONE);
    await going;
  });

  it("cancels its own attempt, and says nothing once all is put back", async () => {
    let finish!: (outcome: ContinueOutcome) => void;
    fake.accountContinue.mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
    const going = moveHere("t1");
    await vi.waitFor(() => expect(fake.accountContinue).toHaveBeenCalled());
    cancelMove("t1");
    expect(fake.accountContinueCancel).toHaveBeenCalledWith(fake.accountContinue.mock.calls[0][1]);
    finish({ outcome: "cancelled", step: "files", left: null });
    expect(await going).toBeNull();
    expect(move()).toBeUndefined();
    expect(fake.sessionHold.mock.calls.at(-1)?.[1].cancel).toBe(true);
  });

  it("says where the session is after a failure, and is tried again from there", async () => {
    fake.accountContinue.mockResolvedValueOnce({ outcome: "failed", step: "files", reason: "The disk is full", left: null });
    await moveHere("t1");
    expect(move()).toMatchObject({ phase: "failed", text: "It could not move here, so it is still on Juniper.", again: true });
    expect((move() as { tip: string }).tip).toContain("The disk is full.");
    expect(await moveHere("t1")).not.toBeNull();
    expect(move()).toBeUndefined();
  });

  it("does not move twice at once", async () => {
    const both = await Promise.all([moveHere("t1"), moveHere("t1")]);
    expect(both[1]).toBeNull();
    expect(fake.accountContinue).toHaveBeenCalledTimes(1);
  });

  it("takes the place of this machine's own row, which takes input at once", async () => {
    create(PROJECT, null, "claude-code");
    keepTokenFor("old", "t1", PROJECT);
    const before = create(PROJECT, "old", "claude-code");
    create(PROJECT, null, "claude-code");
    chordAccount.overview.movedAway = [
      { token: "t1", machineId: "m2", machine: "Juniper", at: 1, stage: "done", kept: null,  },
    ];
    const session = (await moveHere("t1"))!;
    expect(session.key).not.toBe(before.key);
    expect(sessions.all.findIndex((one) => one.token === "t1")).toBe(1);
    expect(sessions.all).toHaveLength(3);
    expect(movedAwayOf("t1")).toBeNull();
    expect(heldHere(session)).toBeNull();
    expect(heldAway("t1")).toBe(false);
  });

  it("opens in a terminal for an agent Chord cannot drive in messages, with no way back", async () => {
    harnesses.integrable = [];
    resetSessionKinds();
    expect((await moveHere("t1"))?.kind).toBe("terminal");
    expect(fake.accountStayHere).toHaveBeenCalledWith("t1");
    expect(continuing.arrived.t1.undo).toBe(false);
  });
});

describe("moving it back", () => {
  it("is offered until the first message, and moves the session out of this window", async () => {
    showElsewhere("t1");
    await moveHere("t1");
    await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
    await undoMove("t1");
    expect(fake.accountMoveBack).toHaveBeenCalledWith("t1");
    expect(sessions.all).toHaveLength(0);
    expect(elsewhere.open).toBe("t1");
    expect(continuing.arrived.t1).toBeUndefined();
    expect(move()).toBeUndefined();
  });

  it("says what stays here", async () => {
    for (const [files, conversation, said] of [
      [true, false, "Moved back to Juniper. Files changed here stay."],
      [false, true, "Moved back to Juniper. A copy of its conversation stays here."],
      [true, true, "Moved back to Juniper. Files changed here and its conversation stay here too."],
    ] as const) {
      await moveHere("t1");
      await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
      fake.accountMoveBack.mockResolvedValueOnce({ ...BACK, left: "map.ts changed", files, conversation });
      await undoMove("t1");
      expect(move()).toMatchObject({ text: said, tip: "What stays: map.ts changed" });
      dismissMove("t1");
      expect(move()).toBeUndefined();
    }
  });

  it("names the machine it is on where another one took it meanwhile", async () => {
    await moveHere("t1");
    await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
    fake.accountMoveBack.mockResolvedValueOnce({ ...BACK, machine: "Willow" });
    await undoMove("t1");
    expect(move()).toMatchObject({ text: "It is on Willow now.", tip: null });
  });

  it("goes on nowhere here while the account has not answered, and is asked again until it has", async () => {
    await moveHere("t1");
    await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
    vi.useFakeTimers();
    fake.accountMoveBack.mockResolvedValue({ outcome: "unsure", reason: "offline", anyway: null });
    fake.accountMovedHere.mockResolvedValue([{ ...ARRIVED, returning: true, undo: false }]);
    await undoMove("t1");
    expect(move()).toMatchObject({ phase: "returning", reason: "offline" });
    expect(onItsWay("t1")).toBe(true);
    expect(sessions.all).toHaveLength(1);
    // A listing does not end it, nor ask twice.
    await refreshArrived();
    await vi.advanceTimersByTimeAsync(6_000);
    expect(fake.accountMoveBack).toHaveBeenCalledTimes(2);
    fake.accountMoveBack.mockResolvedValue(BACK);
    fake.accountMovedHere.mockResolvedValue([ARRIVED]);
    await vi.advanceTimersByTimeAsync(12_000);
    expect(sessions.all).toHaveLength(0);
    expect(move()).toBeUndefined();
  });

  it("is asked again after a restart where the core still has it on its way back", async () => {
    vi.useFakeTimers();
    fake.accountMovedHere.mockResolvedValue([{ ...ARRIVED, returning: true, undo: false }]);
    await refreshArrived(true);
    expect(move()).toMatchObject({ phase: "returning" });
    expect(sessions.all).toHaveLength(0);
    fake.accountMovedHere.mockResolvedValue([]);
    await vi.advanceTimersByTimeAsync(3_000);
    expect(fake.accountMoveBack).toHaveBeenCalledWith("t1");
    expect(move()).toBeUndefined();
    fake.accountMovedHere.mockResolvedValue([ARRIVED]);
  });

  it("asks and tells nothing before the rows from before the start are back, and asks at once then", async () => {
    vi.useFakeTimers();
    startup.settled = false;
    fake.accountMovedHere.mockResolvedValue([{ ...ARRIVED, returning: true, undo: false }]);
    const stop = followContinuing();
    flushSync();
    await vi.advanceTimersByTimeAsync(3_000);
    expect(move()).toMatchObject({ phase: "returning" });
    expect(sessions.all).toHaveLength(0);
    expect(fake.accountMoveBack).not.toHaveBeenCalled();
    expect(fake.accountMovedBackTold).not.toHaveBeenCalled();

    // The row is restored, and closes once the account says it went.
    keepTokenFor("abc", "t1", PROJECT);
    create(PROJECT, "abc", "claude-code");
    expect(sessions.all[0].token).toBe("t1");
    fake.accountMovedHere.mockResolvedValue([]);
    startup.settled = true;
    flushSync();
    await vi.advanceTimersByTimeAsync(0);
    expect(fake.accountMoveBack).toHaveBeenCalledTimes(1);
    expect(fake.accountMovedBackTold).toHaveBeenCalledWith("t1");
    expect(sessions.all).toHaveLength(0);
    stop();
    fake.accountMovedHere.mockResolvedValue([ARRIVED]);
  });

  it("is asked about at once when the account changes, and not at other news of it", async () => {
    vi.useFakeTimers();
    fake.accountMoveBack.mockResolvedValue({ outcome: "unsure", reason: "signed out", anyway: "signedOut" });
    fake.accountMovedHere.mockResolvedValue([{ ...ARRIVED, returning: true, undo: false }]);
    const before = chordAccount.overview;
    const stop = followContinuing();
    flushSync();
    await vi.advanceTimersByTimeAsync(3_000);
    let times = fake.accountMoveBack.mock.calls.length;
    const tell = async (change: Partial<typeof before>) => {
      chordAccount.overview = { ...chordAccount.overview, ...change };
      flushSync();
      await vi.advanceTimersByTimeAsync(0);
    };
    await tell({ lastSynced: 1 });
    expect(fake.accountMoveBack).toHaveBeenCalledTimes(times);
    for (const change of [
      { signedIn: true, login: "sam", sync: { state: "running" } },
      { login: "ada" },
      { signedIn: false, login: null, sync: { state: "off" } },
    ] as const) {
      await tell(change);
      expect(fake.accountMoveBack).toHaveBeenCalledTimes((times += 1));
    }
    // An account that changes while the core is asked is asked after it.
    let answer!: (back: MovedBack) => void;
    fake.accountMoveBack.mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)));
    await tell({ signedIn: true, login: "sam" });
    await tell({ login: "ada" });
    expect(fake.accountMoveBack).toHaveBeenCalledTimes(times + 1);
    answer({ outcome: "unsure", reason: "signed out", anyway: "signedOut" });
    await vi.advanceTimersByTimeAsync(0);
    expect(fake.accountMoveBack).toHaveBeenCalledTimes(times + 2);
    stop();
    chordAccount.overview = before;
    fake.accountMoveBack.mockResolvedValue(BACK);
    fake.accountMovedHere.mockResolvedValue([ARRIVED]);
  });

  it("tells the core that its row is closed, once it is", async () => {
    await moveHere("t1");
    await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
    let rows = -1;
    fake.accountMovedBackTold.mockImplementationOnce(async () => void (rows = sessions.all.length));
    await undoMove("t1");
    expect(fake.accountMovedBackTold).toHaveBeenCalledWith("t1");
    expect(rows).toBe(0);
  });

  it("closes its row and starts nothing where it was archived there since", async () => {
    showElsewhere("t1");
    await moveHere("t1");
    await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
    fake.accountMoveBack.mockResolvedValueOnce({ outcome: "gone" });
    const resumed = vi.fn();
    onResumeRun(resumed);
    await undoMove("t1");
    onResumeRun(() => {});
    expect(resumed).not.toHaveBeenCalled();
    expect(sessions.all).toHaveLength(0);
    expect(elsewhere.open).toBeNull();
    expect(move()).toBeUndefined();
    expect(flash.text).toBe("Tide times went back to Juniper and is no longer in your account. Its conversation here is under Earlier.");
    expect(fake.accountMovedBackTold).toHaveBeenCalledWith("t1");
    resetFlash();
  });

  it("does not resume while the core has it on its way back, and asks less and less often", async () => {
    await moveHere("t1");
    await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
    vi.useFakeTimers();
    fake.accountMoveBack.mockRejectedValue(new Error("not syncing"));
    fake.accountMovedHere.mockResolvedValue([{ ...ARRIVED, returning: true, undo: false }]);
    const resumed = vi.fn();
    onResumeRun(resumed);
    await undoMove("t1");
    expect(move()).toMatchObject({ phase: "returning", reason: "not syncing" });
    // At 6, 18, 48 and 108 seconds, whatever is listed in between.
    for (const [seconds, times] of [[6, 2], [12, 3], [30, 4], [59, 4], [1, 5]] as const) {
      await refreshArrived();
      await vi.advanceTimersByTimeAsync(seconds * 1000);
      expect(fake.accountMoveBack).toHaveBeenCalledTimes(times);
    }
    expect(resumed).not.toHaveBeenCalled();
    onResumeRun(() => {});
    fake.accountMoveBack.mockResolvedValue(BACK);
    fake.accountMovedHere.mockResolvedValue([ARRIVED]);
  });

  it("starts here on the user's word where the account cannot be asked", async () => {
    await moveHere("t1");
    await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
    vi.useFakeTimers();
    const resumed = vi.fn();
    onResumeRun(resumed);
    fake.accountMoveBack.mockResolvedValue({ outcome: "unsure", reason: "offline", anyway: null });
    await undoMove("t1");
    await startReturning("t1");
    expect(fake.sessionStartHereAnyway).not.toHaveBeenCalled();

    fake.accountMoveBack.mockResolvedValue({ outcome: "unsure", reason: "signed out", anyway: "signedOut" });
    await vi.advanceTimersByTimeAsync(6_000);
    expect(move()).toMatchObject({ phase: "returning", anyway: "signedOut" });
    fake.sessionStartHereAnyway.mockRejectedValueOnce(new Error("Your account can be asked again."));
    await startReturning("t1");
    expect(move()).toMatchObject({ phase: "returning", reason: "Your account can be asked again.", anyway: null });
    expect(resumed).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(12_000);
    await startReturning("t1");
    expect(fake.sessionStartHereAnyway).toHaveBeenLastCalledWith("t1");
    expect(move()).toBeUndefined();
    expect(resumed).toHaveBeenCalledWith(sessions.all[0].key);
    expect(continuing.arrived.t1.undo).toBe(false);
    const asked = fake.accountMoveBack.mock.calls.length;
    await vi.advanceTimersByTimeAsync(120_000);
    expect(fake.accountMoveBack).toHaveBeenCalledTimes(asked);
    onResumeRun(() => {});
    fake.accountMoveBack.mockResolvedValue(BACK);
  });

  it("counts no listing read before it went back", async () => {
    await moveHere("t1");
    await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
    let answer!: (list: MovedHere[]) => void;
    fake.accountMovedHere.mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)));
    const reading = refreshArrived(true);
    fake.accountMovedHere.mockResolvedValue([]);
    await undoMove("t1");
    answer([ARRIVED]);
    await reading;
    expect(continuing.arrived.t1).toBeUndefined();
    expect(sessions.all).toHaveLength(0);
    fake.accountMovedHere.mockResolvedValue([ARRIVED]);
  });

  it("keeps the session here when the account does not move it back", async () => {
    await moveHere("t1");
    await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
    fake.accountMoveBack.mockRejectedValueOnce(new Error("It runs in a terminal here."));
    const resumed = vi.fn();
    onResumeRun(resumed);
    await undoMove("t1");
    // The core may have ended its run before the account said no.
    expect(resumed).toHaveBeenCalledWith(sessions.all[0].key);
    onResumeRun(() => {});
    expect(sessions.all).toHaveLength(1);
    expect(move()).toMatchObject({ phase: "failed", text: "It could not move back to Juniper, so it is still here." });
    expect(continuing.arrived.t1.undo).toBe(true);
  });

  it("is over once a message goes, whatever a listing read before says", async () => {
    await moveHere("t1");
    await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
    stayHere("t1");
    expect(fake.accountStayHere).toHaveBeenCalledTimes(1);
    await refreshArrived();
    expect(continuing.arrived.t1.undo).toBe(false);
    // Moved here once more, it can go back once more.
    await moveHere("t1");
    await vi.waitFor(() => expect(continuing.arrived.t1.undo).toBe(true));
    stayHere("t1");
    expect(fake.accountStayHere).toHaveBeenCalledTimes(2);
  });

  it("is not offered after a message that went before the list was read", async () => {
    stayHere("t1");
    await refreshArrived();
    expect(continuing.arrived.t1).toBeUndefined();
  });

  it("is not offered where the core lists none, or once queued messages came along", async () => {
    for (const list of [[], [{ ...ARRIVED, undo: false }]]) {
      fake.accountMovedHere.mockResolvedValue(list);
      await moveHere("t1");
      await refreshArrived();
      expect(continuing.arrived.t1).toMatchObject({ machine: "Juniper", undo: false });
    }
    fake.accountMovedHere.mockResolvedValue([ARRIVED]);
  });

  it("is offered again after a restart", async () => {
    await refreshArrived();
    expect(continuing.arrived.t1).toMatchObject({ machine: "Juniper", at: 5, undo: true });
    expect(sessions.all).toHaveLength(0);
  });
});

describe("a session that moved here while the window reloaded", () => {
  it("a restored question yields to an arrival and a gone session loses its line", async () => {
    const question = { phase: "asking", question: { text: "Use Default?", missing: null, tip: null } };
    localStorage.setItem("chord.moveLines", JSON.stringify([
      ["t1", question, { device: "d2", name: "Juniper" }],
      ["gone", question, { device: "d2", name: "Juniper" }],
    ]));
    const stop = followContinuing();
    try {
      flushSync();
      await vi.waitFor(() => expect(sessions.all.map(row => row.token)).toEqual(["t1"]));
      expect(continuing.moves).toEqual({});
      expect(continuing.to).toEqual({});
      expect(JSON.parse(localStorage.getItem("chord.moveLines")!)).toEqual([]);
    } finally {
      stop();
      localStorage.removeItem("chord.moveLines");
    }
  });

  it("gets its row when it brought messages, which its start sends, and is not offered to go back", async () => {
    fake.accountMovedHere.mockResolvedValue([{ ...ARRIVED, undo: false }]);
    await refreshArrived(true);
    await vi.waitFor(() => expect(sessions.all).toHaveLength(1));
    expect(sessions.all[0]).toMatchObject({ token: "t1", resumedFrom: "abc", status: "starting" });
    expect(continuing.arrived.t1).toMatchObject({ undo: false, queued: true });
    close(sessions.all[0].key);
    await refreshArrived(true);
    expect(sessions.all).toHaveLength(0);
    fake.accountMovedHere.mockResolvedValue([ARRIVED]);
  });

  it("gets its row once those from before the reload are back", async () => {
    const front = create(PROJECT, null, "claude-code");
    await refreshArrived(true);
    await vi.waitFor(() => expect(sessions.all).toHaveLength(2));
    expect(sessions.all.find((one) => one.token === "t1")).toMatchObject({ resumedFrom: "abc", title: "Tide times", project: PROJECT });
    expect(sessions.active).toBe(front.key);
    expect(lineFor("t1")).toContain("moved from Juniper");
    expect(continuing.arrived.t1.undo).toBe(true);
    await refreshArrived(true);
    expect(sessions.all).toHaveLength(2);
  });

  it("gets none where the user closed it since", async () => {
    keepTokenFor("abc", "t1", PROJECT);
    await refreshArrived(true);
    await Promise.resolve();
    expect(sessions.all).toHaveLength(0);
  });
});

describe("an arrival under a claim", () => {
  const arrival = (token: string, claim: string, fields: Partial<MovedHere> = {}): MovedHere => ({
    ...ARRIVED,
    token,
    undo: false,
    continued: { ...CONTINUED, token, placed: { ...CONTINUED.placed, session: `conv-${token}` }, transfer: { id: claim, queue: [{}] } as never },
    ...fields,
  });
  const listed = (...all: MovedHere[]) => fake.accountMovedHere.mockResolvedValue(all);
  const settled = () => new Promise((resolve) => setTimeout(resolve, 0));
  const rows = () => sessions.all.map((one) => one.token);
  /** The window goes away and comes back, with only what it stored. */
  const restarts = () => {
    resetContinuing();
    resetSessions();
  };
  let stop = () => {};
  afterEach(() => {
    stop();
    stop = () => {};
    localStorage.clear();
    fake.accountMovedHere.mockResolvedValue([ARRIVED]);
  });

  it("keeps a failed onward move after restarting with the original arrival", async () => {
    listed({ ...ARRIVED, continued: { ...CONTINUED, transfer: { id: "c1", queue: [] } as never } });
    const failed = { phase: "failed", text: "The third machine is offline.", again: true, tip: null };
    const to = { device: "d3", name: "Third" };
    localStorage.setItem("chord.arrivals", JSON.stringify({ t1: "c1" }));
    localStorage.setItem("chord.moveLines", JSON.stringify([["t1", failed, to]]));
    restarts();
    keepTokenFor("abc", "t1", PROJECT);
    create(PROJECT, "abc", "claude-code", null, null, null, null, null, "integrated");
    stop = followContinuing();
    flushSync();
    await vi.waitFor(() => expect(continuing.arrived.t1?.undo).toBe(true));
    expect(continuing.moves.t1).toMatchObject(failed);
    expect(continuing.to.t1).toEqual(to);
  });

  it("gets its row at the next start when it was cut off before the row was on record", async () => {
    listed(arrival("t1", "c1"));
    await refreshArrived(true);
    await settled();
    expect(rows()).toEqual(["t1"]);
    // Nothing recorded the row.
    expect(localStorage.getItem("chord.open")).toBeNull();
    restarts();
    await refreshArrived(true);
    await settled();
    expect(rows()).toEqual(["t1"]);
  });

  it("records the claim with the failed row only after the open list can be written", async () => {
    listed(arrival("t1", "c1"));
    await refreshArrived(true);
    await vi.waitFor(() => expect(rows()).toEqual(["t1"]));
    const row = sessions.all[0];
    row.status = "failed";
    row.error = "The folder is not trusted yet.";
    const write = windowStorage.setItem.bind(windowStorage);
    const blocked = vi.spyOn(windowStorage, "setItem").mockImplementation((key, value) => {
      if (key === "chord.open") throw new Error("storage full");
      write(key, value);
    });
    try {
      stop = reopen();
      flushSync();
      expect(blocked).toHaveBeenCalledWith("chord.open", expect.stringContaining(row.error));
      expect(localStorage.getItem("chord.arrivals")).toBeNull();
    } finally {
      blocked.mockRestore();
    }
    row.error = "The agent could not start.";
    flushSync();
    expect(localStorage.getItem("chord.open")).toContain(row.error);
    expect(JSON.parse(localStorage.getItem("chord.arrivals")!)).toEqual({ t1: "c1" });
  });

  it("keeps a closed arrival in the row snapshot without the separate claim store", async () => {
    stop = reopen();
    listed(arrival("t1", "c1"));
    await refreshArrived(true);
    await vi.waitFor(() => expect(rows()).toEqual(["t1"]));
    close(sessions.all[0].key);
    flushSync();
    expect(JSON.parse(localStorage.getItem("chord.open")!).arrivals).toEqual({ t1: "c1" });
    stop();
    localStorage.removeItem("chord.arrivals");
    restarts();
    stop = reopen();
    await refreshArrived(true);
    flushSync();
    expect(rows()).toEqual([]);
  });

  it("gets none once its row was on record, or was closed before it got there", async () => {
    stop = reopen();
    listed(arrival("t1", "c1"), arrival("t2", "c2"));
    await refreshArrived(true);
    close(sessions.all.find((one) => one.token === "t2")!.key);
    await settled();
    expect(localStorage.getItem("chord.open")).toContain("conv-t1");
    stop();
    restarts();
    await refreshArrived(true);
    await settled();
    expect(rows()).toEqual([]);
  });

  it("stays closed for as long as the core keeps it, however many came since", async () => {
    stop = reopen();
    const all = Array.from({ length: 250 }, (_, i) => arrival(`t${i}`, `c${i}`));
    listed(...all);
    await refreshArrived(true);
    await settled();
    expect(sessions.all).toHaveLength(250);
    for (const { key } of [...sessions.all]) close(key);
    await settled();
    restarts();
    const quiet = async () => {
      await refreshArrived(true);
      await settled();
      expect(rows()).toEqual([]);
    };
    await quiet();
    // Signed out, or with a list that does not read, it is kept all the same.
    listed(...all.map((one) => ({ ...one, here: false })));
    await quiet();
    fake.accountMovedHere.mockRejectedValueOnce(new Error("damaged"));
    await quiet();
    listed(...all);
    await quiet();
    // Its claim goes with the arrival.
    listed(all[7]);
    await quiet();
    expect(JSON.parse(localStorage.getItem("chord.arrivals")!)).toEqual({ t7: "c7" });
    // So many rows take a loaded machine longer than a test usually has.
  }, 30_000);
});

describe("a move whose home is not known", () => {
  it("asks the account again by itself until it is", async () => {
    vi.useFakeTimers();
    fake.accountContinueWaiting.mockResolvedValue([RUN]);
    await refreshWaiting();
    expect(move()?.phase).toBe("unsure");
    fake.accountContinueClaim.mockResolvedValueOnce({ outcome: "unsure", ...WAITING });
    await vi.advanceTimersByTimeAsync(3000);
    expect(fake.accountContinueClaim).toHaveBeenCalledTimes(1);
    expect(move()?.phase).toBe("unsure");
    fake.accountContinueWaiting.mockResolvedValue([]);
    await vi.advanceTimersByTimeAsync(6000);
    expect(sessions.all.map((one) => one.token)).toEqual(["t1"]);
    expect(move()).toBeUndefined();
  });

  it("waits for its project where that is not open and the session is not on screen", async () => {
    workspace.open = [];
    fake.accountContinueWaiting.mockResolvedValue([RUN]);
    await refreshWaiting();
    await settleUnsure("t1");
    expect(fake.accountContinueClaim).not.toHaveBeenCalled();
    fake.accountContinueWaiting.mockResolvedValue([]);
  });

  it("goes into its project once it is here, also where that is not open", async () => {
    workspace.open = [];
    fake.accountContinueWaiting.mockResolvedValue([{ ...RUN, takenIn: true }]);
    await refreshWaiting();
    await settleUnsure("t1");
    expect(workspace.open.map((one) => one.path)).toEqual([PROJECT]);
    expect(fake.accountContinueClaim).toHaveBeenCalled();
    fake.accountContinueWaiting.mockResolvedValue([]);
  });

  it("takes back the rest where an undo stopped partway", async () => {
    fake.accountContinueWaiting.mockResolvedValueOnce([{ ...RUN, waiting: { ...WAITING, whole: false } }]).mockResolvedValue([]);
    await refreshWaiting();
    await settleUnsure("t1");
    expect(fake.accountContinueUndo).toHaveBeenCalled();
    expect(move()).toBeUndefined();
  });

  it("leaves one that could not be read back to the user", async () => {
    fake.accountContinueWaiting.mockResolvedValueOnce([{ ...RUN, waiting: { ...WAITING, onlyForget: true } }]).mockResolvedValue([]);
    await refreshWaiting();
    await settleUnsure("t1");
    expect(fake.accountContinueClaim).not.toHaveBeenCalled();
    await forgetMove("t1");
    expect(fake.accountContinueForget).toHaveBeenCalledWith("t1");
    expect(move()).toBeUndefined();
  });

  it("goes on by itself once the missing account is added", async () => {
    harnesses.installed = ["claude-code"];
    fake.accountContinueChecks.mockResolvedValueOnce(checks([NO_ACCOUNT]));
    const stop = followContinuing();
    const going = moveHere("t1");
    await vi.waitFor(() => expect(move()?.phase).toBe("asking"));
    waitForSetup("t1", true);
    expect(nextMoveQuestion()).toBeNull();
    accounts.list = { "Side projects": { "claude-code": "/a" } };
    flushSync();
    expect(await going).not.toBeNull();
    stop();
  });
});
