import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  ContinueCheckLine,
  ContinueChecks,
  ContinueOutcome,
  ElsewhereSession,
  MovedAway,
  MovedBack,
  MovedHere,
  RelayMachine,
  TakeInRequest,
  TakenIn,
} from "$lib/core";
import { chordAccount } from "$lib/chordAccount.svelte";
import { followContinuing, nextMoveQuestion, dismissMove, answerMove, cancelMove, continuing, moveHere, moveNow, onItsWay, onResumeRun, refreshArrived, resetContinuing, stayHere } from "$lib/continuing.svelte";
import { elsewhere, closeElsewhere, isHosted, projectShowing, rowParts } from "$lib/elsewhere.svelte";
import { harnesses } from "$lib/harness.svelte";
import { bringUnsent, linkFor, resetIntegrated, run, send } from "$lib/integrated.svelte";
import { outgoing } from "$lib/mention";
import { mentionedIn } from "$lib/mentioned.svelte";
import { sentBy, WORKBENCH } from "$lib/senders.svelte";
import { relay } from "$lib/relay.svelte";
import { reopen } from "$lib/reopen.svelte";
import { askTargets, followSent, moveTo, opensThere, resetSending, sending, sendingAway, sentOf, targetsFor, undoSent, wentOnThere } from "$lib/sending.svelte";
import { close, create, lastActive, reset as resetSessions, sessions, type Session } from "$lib/sessions.svelte";
import { workspace } from "$lib/workspace.svelte";

vi.mock("$lib/persist", () => ({ persist: () => {} }));

const PROJECT = "/u/sam/chord";
const T0 = 1_000_000;

let row: Session;
let token = "";

const there = () =>
  ({
    token, project: "p", title: "Search by berth", harness: "claude-code", harnessAccount: null, started: null,
    lastTurn: 1, machineId: "m2", machine: "Juniper", turn: "idle",
  }) as ElsewhereSession;
const away = (fields: Partial<MovedAway> = {}): MovedAway => ({
  token, machineId: "m2", machine: "Juniper", at: T0, stage: "done", kept: null,  ...fields,
});
const checks = (lines: ContinueCheckLine[] = []) => ({ token, lines }) as unknown as ContinueChecks;
const asked = (lines: ContinueCheckLine[] = []): TakenIn => ({ state: "checks", device: "d2-id", checks: checks(lines) });
const ended = (outcome: Partial<ContinueOutcome> & { outcome: string }): TakenIn => ({ state: "ended", outcome: outcome as ContinueOutcome });
const DONE = ended({ outcome: "continued", checkout: "/u/jo/chord", worktree: false, branch: "berths", kept: null } as never);
const working = (late = false, count: number | null = null): TakenIn => ({
  state: "working",
  late,
  progress: count === null ? null : { token, step: "conversation", state: "loading", count, total: 11, remote: null },
});
const TOO_LARGE = { kind: "leftOut", files: [{ path: "a.mov", reason: "tooLarge", size: 5e7 }], more: 0, level: "warn", text: "a.mov stays.", id: "left:a.mov" } as unknown as ContinueCheckLine;
const NO_ACCOUNT: ContinueCheckLine = { kind: "noAccount", account: "Work", level: "refuse", text: "Not here.", id: "account" };

/** What the other machine answers to its checks, and to each poll of a
    claim; the last one stays. */
let lines: ContinueCheckLine[] = [];
let answers: (TakenIn | Error)[] = [];
/** How the account answers where the session is once the hold ends. */
let where: ("moved" | "released" | Error)[] = [];
let holds: { state: string }[] = [];
/** How the other machine keeps the move: none once the session went on. */
let kept: { undo: boolean } | null | Error = { undo: true };
const arrival = (): TakenIn => {
  if (kept instanceof Error) throw kept;
  const moved = kept && { token, checkout: "/u/jo/chord", worktree: false, branch: "berths", kept: null, returning: false, ...kept };
  return { state: "arrival", moved: moved as MovedHere | null };
};
/** What this machine lists as moved here. */
let listed: MovedHere[] = [];

const calls = () => fake.sessionTakeIn.mock.calls.map(([, request]) => request);
const claimed = () => calls().filter((request) => request.claim !== undefined && !request.arrival);
const cancels = () => fake.sessionHold.mock.calls.filter(([, request]) => request.cancel);

const fake = {
  goingOn: vi.fn(async () => ({ context: 100_000 as number | null, idle: 0, goesOn: false, briefing: null })),
  setupChecks: async () => ({ checks: [{ id: row.agent, agent: true, path: "/bin/agent", version: "2.0.0" }] }),
  sessionsHeld: vi.fn(async () => ({ rows: [], projects: [] as import("$lib/core").HeldProject[] })),
  projectInfo: vi.fn(async (path: string) => ({ ...workspace.open[0], path })),
  cloneAvailable: vi.fn(async () => ({ supported: false })),
  relayOpen: vi.fn(async () => ({ host: "chord://m2" })),
  relayMachines: vi.fn(async () => ({ relay: relay.standing, machines: relay.machines })),
  sessionTakeIn: vi.fn(async (_host: string, request: TakeInRequest): Promise<TakenIn> => {
    if (request.arrival) return arrival();
    if (request.claim === undefined) return asked(lines);
    const next = answers.length > 1 ? answers.shift()! : answers[0];
    if (next instanceof Error) throw next;
    return next;
  }),
  sessionHold: vi.fn(async (_project: string, request: { cancel?: boolean; now?: boolean; target?: string }) => {
    if (request.cancel) {
      const next = where.length > 1 ? where.shift()! : where[0];
      if (next instanceof Error) throw next;
      if (next === "moved") chordAccount.overview.movedAway = [away()];
      return { state: next };
    }
    return request.now ? { state: "held" } : (holds.shift() ?? { state: "held" });
  }),
  sessionMoveBack: vi.fn(async (): Promise<MovedBack> => {
    chordAccount.overview.movedAway = [];
    return { outcome: "back", machine: null, left: null, conversation: false, files: false };
  }),
  accountStayHere: async () => {},
  integratedTrustStatus: vi.fn(async () => ({ trusted: true, resolved: PROJECT, target: PROJECT, foreign: null })),
  integratedTrust: vi.fn(async () => {}),
  accountContinueChecks: async () => ({ ...checks(), project: PROJECT }),
  onAccountContinueProgress: async () => () => {},
  accountMovedHere: vi.fn(async () => listed),
  accountContinue: async () => ({
    outcome: "continued", token, harness: "claude-code", harnessAccount: null, placed: { conversation: {}, session: "new", receipt: {} },
    folder: PROJECT, project: PROJECT, checkout: PROJECT, worktree: false, branch: null, head: null, kept: null, machineId: "m2",
    machine: "Juniper", unpushed: 0, changed: 0, workAt: null, leftOut: [], leftOutMore: 0, workNotCarried: null, fromPlatform: "macos", projectRootThere: null,
  }),
  integratedStop: vi.fn(async () => {}),
  integratedSend: vi.fn(async () => {}),
  integratedRun: vi.fn(async () => {}),
  setWindowTitle: async () => {},
};

const machine = (fields: Partial<RelayMachine> = {}) =>
  ({ device: "d2", machine: "m2", name: "Juniper", platform: "macos", state: "online", choosable: true, chordVersion: "1", lastSeen: 0, ...fields }) as RelayMachine;
const move = () => continuing.moves[token];
const resumed = vi.fn();
/** Long enough for every wait of a move to be over. */
const settled = () => vi.advanceTimersByTimeAsync(120_000);

beforeEach(() => {
  vi.useFakeTimers({ now: T0 });
  vi.clearAllMocks();
  lines = [];
  answers = [DONE];
  where = ["moved"];
  holds = [];
  kept = { undo: true };
  listed = [];
  localStorage.clear();
  resetContinuing();
  resetSending();
  resetIntegrated();
  resetSessions();
  closeElsewhere();
  harnesses.integrable = ["claude-code"];
  onResumeRun(resumed);
  chordAccount.overview.moving = [];
  chordAccount.overview.movedAway = [];
  workspace.open = [{ path: PROJECT, name: "chord", repository: PROJECT, isGit: true, identity: { remote: "github.com/example/chord" } } as never];
  workspace.active = PROJECT;
  relay.standing = { state: "connected" } as never;
  relay.machines = [machine()];
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = fake;
  row = create(PROJECT, "conv", "claude-code", null, null, null, null, undefined, "integrated");
  row.status = "running";
  token = row.token;
});

afterEach(() => {
  resetContinuing();
  vi.useRealTimers();
});

describe("sending a session to another machine", () => {
  it("leaves a checkout without a known folder to its arrival card", async () => {
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "checks", device: "d2-id", checks: { ...checks(), project: PROJECT, trustConfig: "" } });
    await moveTo(token, "d2");
    expect(fake.integratedTrustStatus).not.toHaveBeenCalled();
  });

  it("does not send a login directory to an older destination", async () => {
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "checks", device: "d2-id", checks: { ...checks(), project: PROJECT, trustFolder: PROJECT } });
    await moveTo(token, "d2");
    expect(fake.integratedTrustStatus).not.toHaveBeenCalled();
  });

  it.each(["go", "cancel"] as const)("asks before holding and binds trust to the shown folder: %s", async answer => {
    const target = "chord://m2/real";
    const project = "/checkout";
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "checks", device: "d2-id", checks: { ...checks(), project, trustConfig: "/there/login", trustFolder: project } });
    fake.integratedTrustStatus.mockResolvedValueOnce({ trusted: false, resolved: target, target, foreign: null });
    const went = moveTo(token, "d2");
    await settled();
    expect(move()).toMatchObject({ phase: "asking", question: { target: "/real", text: expect.stringContaining("Default") } });
    expect(fake.integratedTrust).not.toHaveBeenCalled();
    expect(fake.sessionHold).not.toHaveBeenCalled();
    answerMove(token, answer);
    await settled();
    expect(await went).toBe(answer === "go");
    if (answer === "go") expect(fake.integratedTrust).toHaveBeenCalledWith(expect.objectContaining({ expected: target, configDir: "/there/login", project: "chord://m2/checkout" }));
    else expect(fake.integratedTrust).not.toHaveBeenCalled();
  });

  it("pins the checkout returned by the destination through the hold and move", async () => {
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "checks", device: "d2-id",
      checks: { ...checks(), project: "/chosen", trustFolder: "/chosen", trustConfig: "" } });
    await moveTo(token, "d2");
    const requests = fake.sessionTakeIn.mock.calls.map(([, request]) => request).filter(request => !request.arrival);
    expect(requests.slice(1).map(request => request.folder)).toEqual(["/chosen", "/chosen"]);
  });

  it("checks the existing destination checkout and login before an offer exists", async () => {
    row.startIn = PROJECT + "/pkg";
    const folder = "/work/checkout";
    fake.sessionsHeld.mockResolvedValueOnce({ rows: [], projects: [
      { path: folder, name: "checkout", identity: workspace.open[0].identity!, inactive: true },
    ] });
    const preview = { state: "checks" as const, device: "d2-id", checks: null, prerequisites: [], trustConfig: "/remote/login" };
    fake.sessionTakeIn.mockResolvedValueOnce(preview).mockResolvedValueOnce(preview);
    const target = "chord://m2" + folder;
    const mapped = target + "/pkg";
    fake.integratedTrustStatus.mockResolvedValueOnce({ trusted: false, target: mapped, resolved: mapped, moveFolder: mapped, foreign: null } as never);
    const went = moveTo(token, "d2");
    await settled();
    expect(fake.integratedTrustStatus).toHaveBeenCalledWith(expect.objectContaining({ project: target, moveFrom: expect.objectContaining({ projectRoot: PROJECT, folder: row.startIn }), configDir: preview.trustConfig }));
    expect(move()).toMatchObject({ question: { target: folder + "/pkg" } });
    expect(fake.sessionHold.mock.calls.map(([, request]) => request)).toEqual([expect.objectContaining({ check: true })]);
    answerMove(token, "cancel");
    expect(await went).toBe(false);
    expect(fake.integratedTrust).not.toHaveBeenCalled();
  });

  it("uses the destination's open checkout before cloning when the machine list is missing", async () => {
    const folder = "/work/checkout";
    fake.sessionsHeld.mockResolvedValueOnce({ rows: [], projects: [
      { path: folder, name: "checkout", identity: workspace.open[0].identity!, inactive: true },
    ] });
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "checks", device: "d2-id", checks: null, prerequisites: [] });
    const went = moveTo(token, "d2");
    await settled();
    expect(fake.cloneAvailable).not.toHaveBeenCalled();
    expect(await went).toBe(true);
    expect(claimed()[0].folder).toBe(folder);
  });

  it("stops on a connection failure without trying another checkout or cloning", async () => {
    fake.sessionsHeld.mockResolvedValueOnce({ rows: [], projects: [
      { path: "/work/first", name: "first", identity: workspace.open[0].identity!, inactive: false },
      { path: "/work/second", name: "second", identity: workspace.open[0].identity!, inactive: false },
    ] });
    fake.projectInfo.mockRejectedValueOnce("Connection lost");
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "checks", device: "d2-id", checks: null, prerequisites: [] });
    await moveTo(token, "d2");
    await settled();
    expect(fake.projectInfo).toHaveBeenCalledTimes(1);
    expect(fake.cloneAvailable).not.toHaveBeenCalled();
    expect(JSON.stringify(move())).toContain("Connection lost");
  });

  it("clones when the listed checkout's folder is gone", async () => {
    fake.sessionsHeld.mockResolvedValueOnce({ rows: [], projects: [
      { path: "/work/gone", name: "gone", identity: workspace.open[0].identity!, inactive: false },
    ] });
    fake.projectInfo.mockRejectedValueOnce("No such folder");
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "checks", device: "d2-id", checks: null, prerequisites: [] });
    await moveTo(token, "d2");
    await settled();
    expect(fake.cloneAvailable).toHaveBeenCalled();
  });

  it("opens the second checkout when the first one's folder is gone", async () => {
    fake.sessionsHeld.mockResolvedValueOnce({ rows: [], projects: [
      { path: "/work/gone", name: "gone", identity: workspace.open[0].identity!, inactive: false },
      { path: "/work/there", name: "there", identity: workspace.open[0].identity!, inactive: true },
    ] });
    fake.projectInfo.mockRejectedValueOnce("No such folder");
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "checks", device: "d2-id", checks: null, prerequisites: [] });
    const went = moveTo(token, "d2");
    await settled();
    expect(claimed()[0]?.folder).toBe("/work/there");
    await went;
  });

  it.each([true, false])("asks about the missing account before cloning (listed %s)", async (listed) => {
    row.account = NO_ACCOUNT.account;
    const reply: TakenIn = listed
      ? asked([NO_ACCOUNT, { kind: "noProject", level: "refuse", text: "", id: "project" }])
      : { state: "checks", device: "d2-id", checks: null, prerequisites: [NO_ACCOUNT] };
    if (reply.state === "checks") reply.notesOn = listed;
    fake.sessionTakeIn.mockResolvedValueOnce(reply).mockResolvedValueOnce(reply);
    askTargets(row);
    await settled();
    const went = moveTo(token, "d2");
    await settled();
    expect(calls()).toEqual(Array(2).fill(expect.objectContaining({
      harness: row.agent, harnessAccount: row.account, version: { release: "2.0.0" },
    })));
    expect(fake.cloneAvailable).not.toHaveBeenCalled();
    expect(targetsFor(token)[0]).toMatchObject({ why: null, hint: expect.stringContaining(NO_ACCOUNT.account) });
    expect(move()).toMatchObject({ phase: "asking", question: {
      other: "Default", consequence: expect.stringContaining(listed ? "from its notes" : "whole conversation"),
    } });
    expect(fake.sessionHold).not.toHaveBeenCalled();
    answerMove(token, "cancel");
    expect(await went).toBe(false);
  });

  it.each(["checking", "asking"])("drops the question when the local row closes while %s", async phase => {
    const stop = followContinuing();
    try {
      lines = [NO_ACCOUNT];
      const went = moveTo(token, "d2");
      if (phase === "asking") {
        await settled();
        expect(nextMoveQuestion()?.token).toBe(token);
      }
      close(row.key);
      await settled();
      expect(nextMoveQuestion()).toBeNull();
      expect(move()).toBeUndefined();
      expect(await went).toBe(false);
      expect(fake.sessionHold).not.toHaveBeenCalled();
      expect(claimed()).toHaveLength(0);
    } finally {
      stop();
    }
  });

  it("reports a signed-out login without cloning or stopping the session", async () => {
    row.account = "Work";
    const reply: TakenIn = { state: "checks", device: "d2-id", checks: null, prerequisites: [], signedOut: true };
    fake.sessionTakeIn.mockResolvedValueOnce(reply).mockResolvedValueOnce(reply);
    askTargets(row);
    await settled();
    expect(targetsFor(token)[0]).toMatchObject({ why: null, hint: "Claude Code is signed out of Work" });
    const went = moveTo(token, "d2");
    await settled();
    expect(move()).toMatchObject({ phase: "asking", question: { other: "Default", text: expect.stringContaining("signed out"),
      title: "Move to Juniper with the Default account?", consequence: expect.stringMatching(/^With Default, /) } });
    expect(fake.cloneAvailable).not.toHaveBeenCalled();
    expect(fake.sessionHold).not.toHaveBeenCalled();
    expect(move()).toMatchObject({ question: { way: { kind: "accept" } } });
    answerMove(token, "go");
    expect(await went).toBe(true);
  });

  it("promises readable history when the source has no measured size", async () => {
    fake.goingOn.mockResolvedValueOnce({ context: null, idle: 0, goesOn: false, briefing: null });
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "checks", device: "d2-id", checks: checks([NO_ACCOUNT]), notesOn: true });
    const went = moveTo(token, "d2");
    await settled();
    expect(move()).toMatchObject({ question: { consequence: expect.stringContaining("read the earlier messages") } });
    cancelMove(token);
    await went;
  });

  it("does not promise a switch rule to an older destination", async () => {
    lines = [NO_ACCOUNT];
    const went = moveTo(token, "d2");
    await settled();
    expect(move()).toMatchObject({ question: { consequence: expect.not.stringContaining("from its notes") } });
    cancelMove(token);
    await went;
  });

  it("restores a question and its destination, then keeps a failure until dismissed", async () => {
    let stop = followContinuing();
    lines = [NO_ACCOUNT];
    void moveTo(token, "d2");
    await settled();
    const question = move();
    const reload = async () => {
      stop();
      resetContinuing();
      stop = followContinuing();
      await settled();
    };
    try {
      await reload();
      expect(move()).toMatchObject({ phase: "failed", again: true, text: expect.stringContaining("Work") });
      expect(continuing.to[token].device).toBe("d2");
      void moveTo(token, "d2");
      await settled();
      expect(move()).toEqual(question);
      lines = [];
      answers = [new Error("No room")];
      where = ["released"];
      answerMove(token, { account: "Default" });
      await settled();
      expect(claimed()[0]).toMatchObject({ account: "Default" });
      expect(move()?.phase).toBe("failed");
      await reload();
      expect(move()?.phase).toBe("failed");
      dismissMove(token);
      await settled();
      await reload();
      expect(move()).toBeUndefined();
    } finally { stop(); }
  });

  it.each([true, undefined])("holds the session for what that machine says of phone messages: %s", async (takesMessages) => {
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "checks", device: "d2-id", checks: checks(), takesMessages });
    const went = moveTo(token, "d2");
    await settled();
    await went;
    expect((fake.sessionHold.mock.calls[0][1] as { takesMessages?: boolean }).takesMessages).toBe(takesMessages);
  });

  it.each([true, undefined])("holds the session for what that machine says of command results: %s", async (takesCommandResults) => {
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "checks", device: "d2-id", checks: checks(), takesCommandResults });
    const went = moveTo(token, "d2");
    await settled();
    await went;
    expect((fake.sessionHold.mock.calls[0][1] as { takesCommandResults?: boolean }).takesCommandResults).toBe(takesCommandResults === true);
  });

  it("holds it here for that machine, has it taken in, and keeps its row", async () => {
    answers = [working(false, 3), working(true), DONE];
    const went = moveTo(token, "d2");
    await vi.advanceTimersByTimeAsync(0);
    expect(continuing.to[token]).toEqual({ device: "d2", name: "Juniper" });
    expect(move()).toMatchObject({ phase: "moving", count: 3, total: 11, late: false });
    expect([sendingAway(token), onItsWay(token)]).toEqual([true, true]);
    await vi.advanceTimersByTimeAsync(500);
    expect(move()).toMatchObject({ late: true, count: null });
    await settled();
    expect(await went).toBe(true);
    const held = fake.sessionHold.mock.calls[0];
    expect(held[0]).toBe(PROJECT);
    expect(held[1]).toMatchObject({ token, target: "d2-id" });
    // Every ask is made under the one claim, and the account has the last word.
    expect(new Set(claimed().map((request) => request.claim)).size).toBe(1);
    expect(cancels()).toEqual([[PROJECT, expect.objectContaining({ target: "d2-id", claim: claimed()[0].claim })]]);
    expect(move()).toBeUndefined();
    expect(sessions.all).toEqual([row]);
    expect(resumed).not.toHaveBeenCalled();
    expect(sentOf(token)).toMatchObject({ machine: "Juniper", checkout: "/u/jo/chord", undo: true });
  });

  it("waits for a turn, and Move now interrupts it", async () => {
    holds = [{ state: "waiting" }, { state: "waiting" }, { state: "waiting" }];
    const went = moveTo(token, "d2");
    await vi.advanceTimersByTimeAsync(600);
    expect(onItsWay(token)).toBe(false);
    expect(rowParts({ ...there() })[0].text).toBe("Moves to Juniper when it is done");
    moveNow(token);
    await settled();
    expect(await went).toBe(true);
    expect(fake.sessionHold.mock.calls.some(([, request]) => request.now)).toBe(true);
  });

  it("goes on here when it did not move, says why, and tries again", async () => {
    answers = [ended({ outcome: "failed", step: "files", reason: "No space left", left: null } as never)];
    where = ["released"];
    const went = moveTo(token, "d2");
    await settled();
    expect(await went).toBe(false);
    expect(move()).toEqual({
      phase: "failed",
      text: "It could not move to Juniper, so it is still here.",
      tip: "Juniper stopped while placing the files: No space left.",
      again: true,
    });
    expect(resumed).toHaveBeenCalledWith(row.key);
    expect(sentOf(token)).toBeNull();
    answers = [DONE];
    where = ["moved"];
    const again = moveTo(token, continuing.to[token].device);
    await settled();
    expect(await again).toBe(true);
  });

  it("leaves a session that did not run at rest", async () => {
    row.status = "dormant";
    answers = [{ state: "failed", reason: "cut off" }];
    where = ["released"];
    void moveTo(token, "d2");
    await settled();
    expect(move()?.phase).toBe("failed");
    expect(resumed).not.toHaveBeenCalled();
  });

  it("brings along what was being written when the account lists the move late", async () => {
    const stop = followSent();
    linkFor(row.key).draft = "half a thought";
    fake.sessionHold.mockImplementationOnce(async () => ({ state: "held" })).mockImplementationOnce(async () => ({ state: "moved" }));
    const went = moveTo(token, "d2");
    await settled();
    expect(await went).toBe(true);
    // Nothing says yet that it is there, so nothing of it is shown.
    expect(sentOf(token)).toBeNull();
    chordAccount.overview.movedAway = [away()];
    await vi.advanceTimersByTimeAsync(0);
    expect(sentOf(token)).toMatchObject({ at: T0, machine: "Juniper", checkout: "/u/jo/chord", undo: true });
    const live = create("chord://m2/u/jo/chord", "conv", "claude-code", null, null, null, null, undefined, "integrated");
    live.token = token;
    bringUnsent(live);
    expect(linkFor(live.key).draft).toBe("half a thought");
    // It is that move, and no later one.
    chordAccount.overview.movedAway = [away({ at: T0 + 5 })];
    expect(sentOf(token)).toBeNull();
    stop();
  });

  it("goes nowhere until the account says where it is", async () => {
    where = [new Error("offline"), new Error("offline"), "moved"];
    const went = moveTo(token, "d2");
    await vi.advanceTimersByTimeAsync(100);
    expect(move()).toMatchObject({ phase: "moving", late: true, reason: "offline" });
    expect(resumed).not.toHaveBeenCalled();
    cancelMove(token);
    expect(move()).toMatchObject({ cancelling: false });
    await settled();
    expect(await went).toBe(true);
    expect(cancels()).toHaveLength(3);
  });

  it("asks on through a lost connection, and then leaves it to the account", async () => {
    answers = [new Error("closed"), new Error("closed"), DONE];
    const went = moveTo(token, "d2");
    await settled();
    expect(await went).toBe(true);

    chordAccount.overview.movedAway = [];
    answers = [new Error("closed")];
    where = ["moved"];
    const lost = moveTo(token, "d2");
    await settled();
    expect(await lost).toBe(true);
    expect(sentOf(token)).toMatchObject({ checkout: "/u/jo/chord", undo: true });
  });

  it("offers Undo as the other machine keeps the move, once it says so", async () => {
    // The answer to the claim is lost, and with it that messages came along.
    answers = [new Error("closed")];
    kept = new Error("closed");
    void moveTo(token, "d2");
    await vi.advanceTimersByTimeAsync(31_000);
    expect(sentOf(token)).toMatchObject({ undo: null, checkout: null });
    kept = { undo: false };
    await settled();
    expect(sentOf(token)).toMatchObject({ undo: false, queued: true, checkout: "/u/jo/chord" });
    const { claim } = claimed()[0];
    expect(calls().filter((request) => request.arrival).every((request) => request.claim === claim)).toBe(true);
  });

  it("offers no Undo of one that went on there before it was asked", async () => {
    kept = null;
    void moveTo(token, "d2");
    await settled();
    expect(sentOf(token)).toMatchObject({ undo: false, queued: false });
  });

  it("asks before it stops anything when work would stay here, and goes on past it", async () => {
    lines = [TOO_LARGE];
    const went = moveTo(token, "d2");
    await settled();
    expect(fake.sessionHold).not.toHaveBeenCalled();
    expect(move()).toMatchObject({
      phase: "asking",
      question: { text: "a.mov is too large to move and stays here.", way: { label: "Move without it" } },
    });
    answerMove(token, "go");
    await settled();
    expect(await went).toBe(true);
    expect(claimed()[0].warnings).toContain(TOO_LARGE.id);
  });

  it("offers the agent's own account where its account is missing there", async () => {
    lines = [NO_ACCOUNT];
    const went = moveTo(token, "d2");
    await settled();
    expect(move()).toMatchObject({ question: { way: null, missing: null, other: "Default" } });
    lines = [];
    answerMove(token, { account: "Default" });
    await settled();
    expect(await went).toBe(true);
    expect(claimed()[0].account).toBe("Default");
  });

  it("is let go when what the other machine finds once it is held needs an answer", async () => {
    fake.sessionTakeIn.mockResolvedValueOnce(asked()).mockResolvedValueOnce(asked([TOO_LARGE]));
    where = ["released"];
    void moveTo(token, "d2");
    await settled();
    expect(cancels()).toHaveLength(1);
    expect(resumed).toHaveBeenCalledWith(row.key);
    expect(move()?.phase).toBe("asking");
    cancelMove(token);
    await settled();
    expect(move()).toBeUndefined();
    expect(claimed()).toHaveLength(0);
  });

  it("keeps a running terminal in place when a move fails off screen", async () => {
    row.kind = "terminal";
    row.id = "conv";
    row.activeAt = null;
    row.changedAt = T0 - 5000;
    sessions.active = null;
    where = ["released"];
    answers = [working(), ended({ outcome: "failed", step: "files", reason: "No space left", left: null } as never)];
    const went = moveTo(token, "d2");
    await vi.advanceTimersByTimeAsync(0);
    expect(claimed()).toHaveLength(1);
    row.status = "exited";
    row.changedAt = T0;
    await settled();
    expect(await went).toBe(false);
    expect(row.status).toBe("starting");
    expect(lastActive(row)).toBe(T0 - 5000);
    expect(move()?.phase).toBe("failed");
  });

  it("cancels on its way, and is here once the account said so", async () => {
    answers = [working()];
    where = ["released"];
    const went = moveTo(token, "d2");
    await vi.advanceTimersByTimeAsync(100);
    cancelMove(token);
    answers = [ended({ outcome: "cancelled", step: "files", left: null } as never)];
    await settled();
    expect(await went).toBe(false);
    expect(claimed().at(-1)?.cancel).toBe(true);
    expect(move()).toBeUndefined();
    expect(resumed).toHaveBeenCalledTimes(1);
  });

  it("refuses an older Chord and a server before it holds anything", async () => {
    for (const [state, tip] of [["older", "Juniper needs a newer Chord before it can take sessions."], ["server", "Juniper is a server, which cannot take sessions yet."]] as const) {
      fake.sessionTakeIn.mockResolvedValueOnce({ state });
      void moveTo(token, "d2");
      await settled();
      expect(move()).toMatchObject({ phase: "failed", tip });
    }
    expect(fake.sessionHold).not.toHaveBeenCalled();
    expect(resumed).not.toHaveBeenCalled();
  });
});

describe("the machines a session can go to", () => {
  it("says why under each that cannot take it, and puts them last", async () => {
    const at = new Date(2026, 11, 23, 13, 5).getTime();
    relay.machines = [
      machine({ device: "a", name: "Willow", state: "asleep", lastSeen: at / 1000 }),
      machine({ device: "b", name: "Attic" }),
      machine({ device: "c", name: "Fern", state: "update" }),
      machine({ device: "d", name: "Oak", state: "closed", choosable: false }),
      machine(),
    ];
    fake.relayOpen.mockImplementation((async (device: string) => ({ host: device })) as never);
    fake.sessionTakeIn.mockImplementation(async (host) =>
      asked(host === "b" ? [{ kind: "noHarness", harness: "claude-code", level: "refuse", text: "", id: "h" } as ContinueCheckLine] : [NO_ACCOUNT]),
    );
    askTargets(row);
    await settled();
    const targets = targetsFor(token, [], at + 3_600_000);
    expect(targets.map(({ name, why }) => [name, why?.replace(/\d\d.\d\d( [AP]M)?/, "13:05") ?? null])).toEqual([
      ["Juniper", null],
      ["Willow", "Asleep since 13:05"],
      ["Attic", "Claude Code is not installed there"],
      ["Fern", "Needs a newer Chord"],
      ["Oak", "Not open to your other machines"],
    ]);
  });
});

describe("the machines while the menu is open", () => {
  beforeEach(() => {
    relay.machines = [machine({ device: "a", name: "Attic" }), machine({ device: "b", name: "Birch" })];
    fake.relayOpen.mockImplementation((async (device: string) => ({ host: device })) as never);
  });

  it("keep their places when one turns out unable", async () => {
    fake.sessionTakeIn.mockImplementation(async (host) => (host === "a" ? { state: "older" } : asked()));
    askTargets(row);
    const order = targetsFor(token).map((one) => one.device);
    await settled();
    expect(targetsFor(token, order).map(({ device, why }) => [device, why])).toEqual([["a", "Needs a newer Chord"], ["b", null]]);
  });

  it("are not judged by what they answered for an earlier menu", async () => {
    fake.sessionTakeIn.mockResolvedValueOnce({ state: "older" }).mockResolvedValueOnce(asked());
    askTargets(row);
    await settled();
    expect(sending.cannot[`a ${token}`]).not.toBeUndefined();
    let late: (answer: TakenIn) => void = () => {};
    fake.sessionTakeIn.mockImplementation(() => new Promise((resolve) => (late = resolve)));
    askTargets(row);
    await vi.advanceTimersByTimeAsync(0);
    expect(targetsFor(token).every((one) => one.why === null)).toBe(true);
    fake.sessionTakeIn.mockRejectedValue(new Error("closed"));
    askTargets(row);
    late({ state: "older" });
    await settled();
    expect(targetsFor(token).every((one) => one.why === null)).toBe(true);
  });
});

describe("a session that went", () => {
  beforeEach(async () => {
    fake.relayOpen.mockImplementation(async () => ({ host: "chord://m2" }));
    fake.sessionTakeIn.mockImplementation(async (_host, request) =>
      request.arrival ? arrival() : request.claim === undefined ? asked() : DONE);
    void moveTo(token, "d2");
    await settled();
  });

  it("opens there from the row it kept, which stands for the one open there", () => {
    expect(opensThere(row)?.token).toBe(token);
    expect(projectShowing(token)).toBe(PROJECT);
    expect(isHosted("chord://m2/u/jo/chord")).toBe(false);
    relay.machines = [machine({ state: "asleep" })];
    expect(opensThere(row)).toBeNull();
    chordAccount.overview.movedAway = [away({ stage: "keeping" })];
    expect(opensThere(row)).toBeNull();
  });

  it("opens the account device even without a cached session on the relay machine", () => {
    chordAccount.overview.movedAway = [away({ machineId: "d2" })];
    expect(opensThere(row)?.machineId).toBe("m2");
  });

  it("follows a later home even while the old machine's pick is still listed", () => {
    elsewhere.listed = { session: there(), project: PROJECT };
    chordAccount.overview.movedAway = [away({ machineId: "m3", machine: "Elm" })];
    relay.machines = [machine({ machine: "m3", device: "d3" })];
    expect(opensThere(row)?.machineId).toBe("m3");
  });

  it.each(["before startup", "before the rows"])("follows a return known %s", async (when) => {
    const before = chordAccount.overview;
    const restored = when === "before startup";
    if (!restored) resetSending();
    chordAccount.overview = { ...before, loaded: false, signedIn: false, movedAway: [] };
    const stop = followSent();
    try {
      await vi.advanceTimersByTimeAsync(0);
      chordAccount.overview = {
        ...before, loaded: true, signedIn: true, sync: { state: "running" }, movedAway: restored ? [] : [away()],
      };
      await vi.advanceTimersByTimeAsync(0);
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      expect(resumed).not.toHaveBeenCalled();
      const live = create("chord://m2/u/jo/chord", "conv", "claude-code", null, null, null, null, undefined, "integrated");
      live.token = token;
      sessions.active = live.key;
      await vi.advanceTimersByTimeAsync(0);
      expect(sessions.all.map(one => one.key)).toEqual([row.key]);
      expect(sessions.active).toBe(row.key);
      expect(resumed).toHaveBeenCalledExactlyOnceWith(row.key);
    } finally {
      stop();
      chordAccount.overview = before;
    }
  });

  describe("with the session open live on Juniper", () => {
    let live: Session;
    beforeEach(async () => {
      live = create("chord://m2/u/jo/chord", "conv", "claude-code", null, null, null, null, undefined, "integrated");
      live.token = token;
      sessions.active = live.key;
      linkFor(live.key).draft = "still writing";
      const before = chordAccount.overview;
      chordAccount.overview = { ...before, signedIn: true, sync: { state: "running" } };
      const stop = followSent();
      await vi.advanceTimersByTimeAsync(0);
      return () => {
        stop();
        chordAccount.overview = before;
      };
    });

    it.each([true, false])("follows Undo on Juniper with the session in front (%s)", async (shown) => {
      const other = create(PROJECT, "other", "claude-code");
      sessions.active = shown ? live.key : other.key;
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      expect(sessions.all.filter(one => one.token === token)).toEqual([row]);
      expect(sessions.active).toBe(shown ? row.key : other.key);
      expect(linkFor(row.key).draft).toBe("still writing");
      expect(sending.sent[token]).toBeUndefined();
      expect(resumed).toHaveBeenCalledExactlyOnceWith(row.key);
      expect(fake.sessionMoveBack).not.toHaveBeenCalled();
    });

    it("keeps the live draft when the account leaves the session on Juniper", async () => {
      chordAccount.overview.moving = [token];
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      expect(resumed).not.toHaveBeenCalled();
      chordAccount.overview.moving = [];
      chordAccount.overview.movedAway = [away()];
      await vi.advanceTimersByTimeAsync(0);
      expect(sessions.active).toBe(live.key);
      expect(linkFor(live.key).draft).toBe("still writing");
      expect(resumed).not.toHaveBeenCalled();
    });

    it("waits for sync before treating a missing move as a return", async () => {
      chordAccount.overview.sync = { state: "off" };
      chordAccount.overview.movedAway = [];
      await settled();
      expect(fake.accountMovedHere).not.toHaveBeenCalled();
      expect(sessions.active).toBe(live.key);
      expect(resumed).not.toHaveBeenCalled();
      chordAccount.overview.sync = { state: "running" };
      await vi.advanceTimersByTimeAsync(0);
      expect(resumed).toHaveBeenCalledExactlyOnceWith(row.key);
    });

    it("retries a failed arrival check without waiting for another overview", async () => {
      fake.accountMovedHere.mockRejectedValueOnce(new Error("unavailable"));
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      expect(fake.accountMovedHere).toHaveBeenCalledOnce();
      expect(sessions.active).toBe(live.key);
      await vi.advanceTimersByTimeAsync(3_000);
      expect(resumed).toHaveBeenCalledExactlyOnceWith(row.key);
      expect(linkFor(row.key).draft).toBe("still writing");
      await settled();
      expect(fake.accountMovedHere).toHaveBeenCalledTimes(2);
    });

    it("stops retrying when the account lists the move again", async () => {
      const error = new Error("unavailable");
      fake.accountMovedHere.mockRejectedValueOnce(error).mockRejectedValueOnce(error);
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(3_000);
      expect(fake.accountMovedHere).toHaveBeenCalledTimes(2);
      chordAccount.overview.movedAway = [away()];
      await settled();
      expect(fake.accountMovedHere).toHaveBeenCalledTimes(2);
      expect(sessions.active).toBe(live.key);
      expect(resumed).not.toHaveBeenCalled();
    });

    it("ignores a late answer after the account names another home", async () => {
      const read = Promise.withResolvers<MovedHere[]>();
      fake.accountMovedHere.mockReturnValueOnce(read.promise);
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      expect(fake.accountMovedHere).toHaveBeenCalledOnce();
      chordAccount.overview.movedAway = [away({ machineId: "m3", machine: "Elm" })];
      await vi.advanceTimersByTimeAsync(0);
      read.resolve([]);
      await vi.advanceTimersByTimeAsync(0);
      expect(sessions.active).toBe(live.key);
      expect(linkFor(live.key).draft).toBe("still writing");
      expect(resumed).not.toHaveBeenCalled();
    });

    it("does not pull a new live view home while the next departure waits to be listed", async () => {
      close(live.key);
      await vi.advanceTimersByTimeAsync(0);
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      fake.sessionHold.mockImplementationOnce(async () => ({ state: "held" }))
        .mockImplementationOnce(async () => ({ state: "moved" }));
      const next = moveTo(token, "d2");
      await settled();
      expect(await next).toBe(true);
      expect(sending.sent[token].at).toBeNull();
      const opened = create(live.project, "conv", "claude-code", null, null, null, null, undefined, "integrated");
      opened.token = token;
      sessions.active = opened.key;
      await vi.advanceTimersByTimeAsync(0);
      expect(sessions.active).toBe(opened.key);
      expect(resumed).not.toHaveBeenCalled();

      chordAccount.overview.movedAway = [away({ at: T0 + 500 })];
      await vi.advanceTimersByTimeAsync(0);
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      expect(resumed).toHaveBeenCalledExactlyOnceWith(row.key);
    });

    it("forgets a pending return when its live row closes", async () => {
      fake.accountMovedHere.mockRejectedValueOnce(new Error("unavailable"));
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      close(live.key);
      await vi.advanceTimersByTimeAsync(0);
      const opened = create(live.project, "conv", "claude-code", null, null, null, null, undefined, "integrated");
      opened.token = token;
      sessions.active = opened.key;
      await settled();
      expect(fake.accountMovedHere).toHaveBeenCalledOnce();
      expect(sessions.active).toBe(opened.key);
      expect(resumed).not.toHaveBeenCalled();
    });

    it("leaves a fresh transfer to open the placed conversation", async () => {
      listed = [{ token, here: true } as MovedHere];
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      expect(resumed).not.toHaveBeenCalled();
      expect(linkFor(live.key).draft).toBe("still writing");
    });

    it.each(["here", "Juniper"])("recovers refused messages ahead of the draft on Undo from %s", async (from) => {
      const { conversation } = linkFor(live.key);
      const image = (data: string) => ({ mediaType: "image/png", data });
      const first = outgoing("Check @a.ts", ["a.ts"], ["notes.md"]);
      mentionedIn("first", first.mentions);
      conversation.sending("first", first.text, [image("AAAA")]);
      conversation.sending("other", "Not mine");
      sentBy("other", WORKBENCH);
      conversation.sending("second", "Then test", [image("BBBB")]);
      for (const id of ["second", "other", "first"]) conversation.sendFailed(id, "no such session");
      linkFor(live.key).images = [image("CCCC")];
      if (from === "here") await undoSent(token);
      else chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      const { draft, mentions, images } = linkFor(row.key);
      expect({ draft, mentions, images }).toEqual({
        draft: "Check @a.ts\n\n@notes.md\n\nThen test\n\nstill writing",
        mentions: ["a.ts", "notes.md"],
        images: [image("AAAA"), image("BBBB"), image("CCCC")],
      });
    });

    it.each(["accepted", "refused"])("settles a send %s after the live row closes", async (answer) => {
      const result = Promise.withResolvers<void>();
      fake.integratedSend.mockReturnValueOnce(result.promise);
      linkFor(live.key).handle = "remote";
      const image = { mediaType: "image/png", data: "AAAA" };
      const first = outgoing("Check @a.ts", ["a.ts"], []);
      const id = send(live.key, first.text, [image], null, first.mentions)!;
      expect(fake.integratedSend).toHaveBeenCalledOnce();
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      expect(sessions.all.map(one => one.key)).toEqual([row.key]);
      const home = linkFor(row.key);
      expect(home.draft).toBe("still writing");
      home.draft = "edited here";
      if (answer === "refused") result.reject(new Error("no such session"));
      else result.resolve();
      await vi.advanceTimersByTimeAsync(0);
      expect(home.draft).toBe(answer === "refused" ? "Check @a.ts\n\nedited here" : "edited here");
      expect(home.images).toEqual(answer === "refused" ? [image] : []);
      expect(home.mentions).toEqual(answer === "refused" ? ["a.ts"] : []);
      expect(home.conversation.messages[id]).toBeUndefined();
      expect(fake.integratedSend).toHaveBeenCalledOnce();
    });

    it("restores late refusals in send order even when the first reply arrives first", async () => {
      const first = Promise.withResolvers<void>();
      const second = Promise.withResolvers<void>();
      fake.integratedSend.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
      linkFor(live.key).handle = "remote";
      send(live.key, "First");
      send(live.key, "Second");
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      first.reject(new Error("no such session"));
      await vi.advanceTimersByTimeAsync(0);
      second.reject(new Error("no such session"));
      await vi.advanceTimersByTimeAsync(0);
      expect(linkFor(row.key).draft).toBe("First\n\nSecond\n\nstill writing");
    });

    it.each(["before", "after"])("recovers a command refused %s the return without running it again", async (when) => {
      const result = Promise.withResolvers<void>();
      fake.integratedRun.mockReturnValueOnce(result.promise);
      linkFor(live.key).handle = "remote";
      run(live.key, "pwd");
      run(live.key, "ls");
      if (when === "before") result.reject(new Error("no such session"));
      await vi.advanceTimersByTimeAsync(0);
      chordAccount.overview.movedAway = [];
      await vi.advanceTimersByTimeAsync(0);
      if (when === "after") result.reject(new Error("no such session"));
      await vi.advanceTimersByTimeAsync(0);
      expect(linkFor(row.key).draft).toBe("still writing\n\n!pwd");
      expect(fake.integratedRun).toHaveBeenCalledTimes(2);
    });

    it("resumes only once when this window starts Undo", async () => {
      const undone = undoSent(token);
      expect(move()).toMatchObject({ phase: "moving", late: true });
      await settled();
      await undone;
      expect(fake.sessionMoveBack).toHaveBeenCalledWith("chord://m2", token, claimed()[0].claim);
      expect(sessions.all.map((one) => one.key)).toEqual([row.key]);
      expect(sessions.active).toBe(row.key);
      expect(resumed).toHaveBeenCalledExactlyOnceWith(row.key);
      expect([move(), sentOf(token)]).toEqual([undefined, null]);
    });
  });

  it("asks again until the account answers, and says what stays there", async () => {
    fake.sessionMoveBack.mockResolvedValueOnce({ outcome: "unsure", reason: "offline", anyway: null }).mockImplementationOnce(async () => {
      chordAccount.overview.movedAway = [];
      return { outcome: "back", machine: null, left: "a.ts", conversation: false, files: true };
    });
    void undoSent(token);
    await vi.advanceTimersByTimeAsync(0);
    expect(move()).toMatchObject({ phase: "moving", reason: "offline" });
    expect(resumed).not.toHaveBeenCalled();
    await settled();
    expect(move()).toMatchObject({ phase: "failed", text: "Moved back here. Files changed on Juniper stay there.", tip: "What stays: a.ts" });
    expect(resumed).toHaveBeenCalled();
  });

  it("stays there when that machine cannot be asked", async () => {
    fake.sessionMoveBack.mockRejectedValue(new Error("not reached"));
    void undoSent(token);
    await settled();
    expect(move()).toMatchObject({ phase: "failed", text: "It could not move back, so it is still on Juniper.", tip: "not reached" });
    expect(resumed).not.toHaveBeenCalled();
    fake.sessionMoveBack.mockReset();
  });

  it("is here when it was given back and the answer was lost", async () => {
    fake.sessionMoveBack.mockImplementation(async () => {
      chordAccount.overview.movedAway = [];
      throw new Error("lost");
    });
    where = [new Error("offline"), "released"];
    void undoSent(token);
    await settled();
    expect(move()).toBeUndefined();
    expect(resumed).toHaveBeenCalledWith(row.key);
    expect(cancels().at(-1)?.[1]).toMatchObject({ claim: claimed()[0].claim, target: "d2-id" });
    // Asked again, that machine knows only that it left.
    fake.sessionMoveBack.mockReset();
  });

  it("is not said to be anywhere until the account answers", async () => {
    fake.sessionMoveBack.mockRejectedValue(new Error("lost"));
    where = [new Error("offline")];
    void undoSent(token);
    await settled();
    expect(move()).toMatchObject({ phase: "moving", reason: "offline" });
    fake.sessionMoveBack.mockReset();
  });

  it("brings along what was being written, and back again on Undo", async () => {
    const image = { mediaType: "image/png", data: "AAAA" };
    const file = (path: string, from: string | null) => ({ path, name: path.split("/").at(-1)!, size: 1, dir: false, from });
    Object.assign(linkFor(row.key), {
      draft: "keep @a.ts",
      images: [image],
      mentions: ["a.ts"],
      files: [file("notes.md", null), file("/u/sam/plan.pdf", "sam")],
    });
    const live = create("chord://m2/u/jo/chord", "conv", "claude-code", null, null, null, null, undefined, "integrated");
    live.token = token;
    bringUnsent(live);
    const there = linkFor(live.key);
    expect(there).toMatchObject({ draft: "keep @a.ts", images: [image], mentions: ["a.ts"], files: [{ path: "notes.md" }] });
    expect(there.backSaid).toContain("Not brought along: plan.pdf.");
    expect(linkFor(row.key)).toMatchObject({ draft: "", images: [], files: [{ path: "/u/sam/plan.pdf" }] });
    there.draft = "keep @a.ts, and more";
    fake.sessionMoveBack.mockImplementation(async () => {
      chordAccount.overview.movedAway = [];
      return { outcome: "back", machine: null, left: null, conversation: false, files: false };
    });
    void undoSent(token);
    await settled();
    expect(sessions.all).toEqual([row]);
    expect(linkFor(row.key)).toMatchObject({ draft: "keep @a.ts, and more", images: [image], mentions: ["a.ts"] });
    expect(linkFor(row.key).files.map((one) => one.path)).toEqual(["/u/sam/plan.pdf", "notes.md"]);
  });

  describe("and is sent back here", () => {
    const back = async (claim: string, at = T0 + 1000, undo = true) => {
      chordAccount.overview.movedAway = [];
      const { outcome: _, ...continued } = await fake.accountContinue();
      const placed = { ...continued, placed: { ...continued.placed, session: "conv" }, folder: "/wt", worktree: true, transfer: { id: claim, queue: [] } };
      listed = [{ token, at, undo, returning: false, machineId: "m2", machine: "Juniper", checkout: "/wt", worktree: true, branch: null, kept: null, title: null, continued: placed } as unknown as MovedHere];
      await refreshArrived(true);
      await vi.advanceTimersByTimeAsync(0);
    };

    it("starts where its work was placed, in place of the row it kept", async () => {
      const stop = reopen();
      row.status = "exited";
      linkFor(row.key).draft = "half a thought";
      continuing.moves[token] = { phase: "failed", text: "", tip: null, again: false };
      await back("c1");
      expect(sessions.all.map((one) => [one.startIn, one.token])).toEqual([["/wt", token]]);
      expect(move()).toBeUndefined();
      expect(linkFor(sessions.all[0].key).draft).toBe("half a thought");
      // Once for each claim, also after a reload and once the user closed it.
      const { key } = sessions.all[0];
      await back("c1");
      expect(sessions.all.map((one) => one.key)).toEqual([key]);
      close(key);
      const stored = localStorage.getItem("chord.arrivals");
      resetContinuing();
      expect(stored).toContain("c1");
      await back("c1");
      expect(sessions.all).toEqual([]);
      stop();
    });

    it("comes in again under each new claim, also after it went on here", async () => {
      await back("c1");
      stayHere(token);
      await back("c1");
      expect(continuing.arrived[token].undo).toBe(false);
      const { key } = sessions.all[0];
      await back("c2", T0 + 2000);
      expect(sessions.all).toHaveLength(1);
      expect(sessions.all[0].key).not.toBe(key);
      expect(continuing.arrived[token].undo).toBe(true);
    });
  });

  it("is not undone once it went on there, nor by an earlier move's Undo", async () => {
    wentOnThere(token);
    await undoSent(token);
    expect(fake.sessionMoveBack).not.toHaveBeenCalled();
    chordAccount.overview.movedAway = [away({ at: T0 + 5 })];
    expect(sentOf(token)).toBeNull();
    expect(sending.sent[token].undo).toBe(false);
  });

  it("closes both of its rows when it moves here again", async () => {
    const live = create("chord://m2/u/jo/chord", "conv", "claude-code", null, null, null, null, undefined, "integrated");
    live.token = token;
    const here = moveHere(token);
    await vi.advanceTimersByTimeAsync(1000);
    const back = await here;
    expect([back === null, move()]).toEqual([false, undefined]);
    expect(sessions.all.filter((one) => one.token === token)).toEqual([back]);
    close(back!.key);
  });
});

it("offers a clone before a hold and refuses a project without a remote", async () => {
  fake.sessionTakeIn.mockResolvedValue(asked([{ kind: "noProject", level: "refuse", text: "", id: "p" }]));
  askTargets(row);
  await settled();
  expect(targetsFor(token)[0]).toMatchObject({ why: null, hint: "Clones chord there first" });
  workspace.open[0].identity = null;
  askTargets(row);
  await settled();
  expect(targetsFor(token)[0].why).toContain("no git remote");
  expect(fake.sessionHold).not.toHaveBeenCalled();
});
