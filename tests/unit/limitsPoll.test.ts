import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AccountLimitsOptions, HarnessId, LimitsState, LimitsTold, RefreshLimitsOptions } from "$lib/core";
import { adoptAccounts, reset as resetAccounts } from "$lib/accounts.svelte";
import { isReadingByHand, limitsOf, readStateOf, resetLimits, type LimitsReport } from "$lib/limits.svelte";
import {
  ASK_EVERY,
  IDLE_AFTER,
  accountsInUse,
  askForSession,
  followLimits,
  lookAtWork,
  noteWork,
  REREAD_EVERY,
  refreshFor,
  resetLimitsPoll,
  used,
} from "$lib/limitsPoll";
import { sessions, type Session } from "$lib/sessions.svelte";

const LOCAL = "/home/ada/dev/demo";
const REMOTE = "chord://build#/srv/demo";
const AGY = "antigravity" as HarnessId;

function session(key: string, fields: Partial<Session>): Session {
  return {
    key,
    project: LOCAL,
    agent: "claude-code",
    account: null,
    status: "running",
    ...fields,
  } as unknown as Session;
}

function report(percent: number, readAt: number): LimitsReport {
  return {
    type: "limits",
    agent: "claude-code",
    plan: "max",
    windows: [{ kind: "session", model: null, percent, resetsAt: null, severity: null }],
    readAt,
    takenAt: readAt,
  };
}

/** What each machine holds and has read, by agent and directory, and what
    it was asked. A question can be held open until the test answers it. */
let asked: AccountLimitsOptions[];
let held: Record<string, LimitsReport>;
let fresh: Record<string, LimitsReport>;
let hold: Promise<void> | null;
let failing: boolean;
/** Where each machine's reads stand, by agent and directory, told only to
    a question that asks for it. */
let states: Record<string, LimitsState>;
/** What a read by hand comes to, and what was asked of one. */
let refreshed: Record<string, LimitsTold>;
let refreshAsked: RefreshLimitsOptions[];

function install() {
  asked = [];
  held = {};
  fresh = {};
  hold = null;
  failing = false;
  states = {};
  refreshed = {};
  refreshAsked = [];
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
    sessionLogin: async (_project: string, request: import("$lib/core").SessionLoginRequest) => ({ harness: request.harness, directory: request.directory ?? "", folder: request.directory ?? "", defaultFolder: "", account: request.account ?? null }),
    sessionLoginsCapture: async () => {},
    sessionStoreGet: async () => ({ stored: false, data: {} }),
    accountLimits: async (options: AccountLimitsOptions) => {
      asked.push(options);
      if (hold !== null) await hold;
      if (failing) throw new Error("not connected");
      const key = `${options.agent} ${options.configDir ?? ""}`;
      const limits = (options.read ? (fresh[key] ?? held[key]) : held[key]) ?? null;
      const state = states[key];
      return options.state && state !== undefined ? { limits, state } : limits;
    },
    refreshLimits: async (options: RefreshLimitsOptions) => {
      refreshAsked.push(options);
      if (hold !== null) await hold;
      if (failing) throw new Error("no such method");
      return refreshed[`${options.agent} ${options.configDir ?? ""}`] ?? null;
    },
  };
}

/** Lets every question out be answered and taken. */
async function settle() {
  for (let i = 0; i < 10; i++) await Promise.resolve();
}

let stop = () => {};

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2030-01-01T09:00:00Z"));
  install();
  resetLimits();
  resetLimitsPoll();
  resetAccounts();
  sessions.all = [];
  sessions.active = null;
});

afterEach(() => {
  stop();
  vi.useRealTimers();
});

describe("the accounts in use", () => {
  it("are those of the sessions that run and of the one on screen, each once, on its own machine", () => {
    const dirs = { directories: {} };
    adoptAccounts({ list: { Work: dirs, Home: dirs, Old: dirs }, everywhere: null, overrides: {} });
    sessions.all = [
      session("a", { account: "Work" }),
      session("b", { account: "Work", status: "starting" }),
      session("c", { account: "Home", status: "exited" }),
      session("d", { account: "Old", status: "dormant" }),
      session("e", { agent: "codex", account: "Work" }),
      session("f", { project: REMOTE, account: "Work" }),
      session("g", { account: null }),
      // An account taken out of the list: its directories are not known.
      session("h", { account: "Removed" }),
    ];
    sessions.active = "d";
    expect(accountsInUse().map((use) => [use.host, use.agent, use.account])).toEqual([
      [null, "claude-code", "Work"],
      [null, "claude-code", "Old"],
      [null, "codex", "Work"],
      ["chord://build", "claude-code", "Work"],
      [null, "claude-code", null],
    ]);
  });
});

describe("asking for the figures", () => {
  beforeEach(() => {
    adoptAccounts({
      list: { Work: { directories: { "claude-code": "~/.claude-work", codex: "~/.codex-work" } } },
      everywhere: null,
      overrides: {},
    });
  });

  it("takes what the machine kept first, then asks it to read, and asks again every minute while in use", async () => {
    const now = Math.floor(Date.now() / 1000);
    held["claude-code ~/.claude-work"] = report(10, now - 3 * 3600);
    sessions.all = [session("a", { account: "Work" })];
    stop = followLimits();
    await settle();
    expect(asked).toEqual([
      { project: LOCAL, agent: "claude-code", configDir: "~/.claude-work", read: false, worked: false, state: true },
      { project: LOCAL, agent: "claude-code", configDir: "~/.claude-work", read: true, worked: false, state: true },
    ]);
    expect(limitsOf(null, "claude-code", "Work")?.windows[0].percent).toBe(10);

    fresh["claude-code ~/.claude-work"] = report(20, now);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(asked.map((options) => options.read)).toEqual([false, true, true]);
    expect(limitsOf(null, "claude-code", "Work")?.windows[0].percent).toBe(20);
  });

  it("says whether a session of the account worked since its figures were read", async () => {
    const start = Math.floor(Date.now() / 1000);
    const key = "claude-code ~/.claude-work";
    held[key] = report(10, start - 3 * 3600);
    sessions.all = [session("a", { account: "Work", working: true })];
    const worked = () => asked.filter((options) => options.read).map((options) => options.worked);
    // At work now.
    stop = followLimits();
    await settle();
    expect(worked()).toEqual([true]);
    // Gone quiet, with nothing seen at work since the read.
    sessions.all[0].working = false;
    fresh[key] = report(20, start + 30);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(worked()).toEqual([true, false]);
    // Seen at work after the read, though quiet by the next question.
    noteWork(sessions.all[0]);
    fresh[key] = report(30, start + 2 * 60);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(worked()).toEqual([true, false, true]);
    // A read since that work.
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(worked()).toEqual([true, false, true, false]);
    // Another account's work is not this one's.
    noteWork(session("b", { agent: "codex", account: "Work" }));
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(worked()).toEqual([true, false, true, false, false]);
  });

  it("counts a turn that runs on past a read as work since it, up to when it stops", async () => {
    const start = Math.floor(Date.now() / 1000);
    const key = "claude-code ~/.claude-work";
    held[key] = report(10, start - 3 * 3600);
    fresh[key] = report(20, start + 30);
    sessions.all = [session("a", { account: "Work", working: true })];
    lookAtWork(sessions.all);
    const worked = () => asked.filter((options) => options.read).map((options) => options.worked);
    // Read while the turn runs, after it began.
    stop = followLimits();
    await settle();
    expect(worked()).toEqual([true]);
    // The turn runs on past that read and stops two minutes in.
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(2 * ASK_EVERY);
    sessions.all[0].working = false;
    lookAtWork(sessions.all);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(worked().at(-1)).toBe(true);
    // A read after it stopped: nothing has worked since.
    fresh[key] = report(30, start + 4 * 60);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(worked().at(-1)).toBe(false);
  });

  it("counts the turns of the account that ended in this run, and says nothing before one has", async () => {
    sessions.all = [session("a", { account: "Work", working: false, exact: true })];
    lookAtWork(sessions.all);
    const ended = () => asked.filter((options) => options.read).map((options) => options.turnEnds);
    stop = followLimits();
    await settle();
    // Never at work: no turn has ended.
    expect(ended()).toEqual([undefined]);
    sessions.all[0].working = true;
    lookAtWork(sessions.all);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    // At work: the turn has not ended yet.
    expect(ended().at(-1)).toBeUndefined();
    sessions.all[0].working = false;
    lookAtWork(sessions.all);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(ended().at(-1)).toBe(1);
    // Another turn is another count, whatever the clock says.
    sessions.all[0].working = true;
    lookAtWork(sessions.all);
    sessions.all[0].working = false;
    lookAtWork(sessions.all, Date.now() - 3_600_000);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(ended().at(-1)).toBe(2);
    // The run's id comes with every count, and is the same each time.
    const runs = new Set(asked.filter((options) => options.turnEnds !== undefined).map((options) => options.turnRun));
    expect(runs.size).toBe(1);
    expect([...runs][0]).toEqual(expect.any(String));
    expect(asked.find((options) => options.turnEnds === undefined)?.turnRun).toBeUndefined();
  });

  // Antigravity CLI's limits are read only once a turn of the account has
  // ended, since the read asks the user to sign in where there is no login.
  // Its hooks tell the turn's end, and the read follows. A terminal whose
  // hooks have not spoken going still after drawing is no turn's end.
  it("says a turn ended only where the session's hooks said so", async () => {
    sessions.all = [session("a", { agent: AGY, working: false, exact: false })];
    lookAtWork(sessions.all);
    const ended = () =>
      asked.filter((options) => options.read && options.agent === AGY).map((options) => options.turnEnds);
    stop = followLimits();
    await settle();
    expect(ended()).toEqual([undefined]);
    // Drawn work, guessed from the screen, comes and goes.
    sessions.all[0].working = true;
    lookAtWork(sessions.all);
    sessions.all[0].working = false;
    lookAtWork(sessions.all);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(ended().at(-1)).toBeUndefined();
    // The hooks say a turn began and then stopped.
    sessions.all[0].exact = true;
    sessions.all[0].working = true;
    lookAtWork(sessions.all);
    sessions.all[0].working = false;
    lookAtWork(sessions.all);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(ended().at(-1)).toBe(1);
    // Another turn is another count, whatever the clock says.
    sessions.all[0].working = true;
    lookAtWork(sessions.all);
    sessions.all[0].working = false;
    lookAtWork(sessions.all, Date.now() - 3_600_000);
    window.dispatchEvent(new Event("pointermove"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(ended().at(-1)).toBe(2);
  });

  it("asks for nothing once the window has been left alone a long while, and at once when it is used again", async () => {
    sessions.all = [session("a", { account: "Work" })];
    stop = followLimits();
    await settle();
    const before = asked.length;
    await vi.advanceTimersByTimeAsync(IDLE_AFTER - ASK_EVERY);
    const whileUsed = asked.length;
    expect(whileUsed).toBeGreaterThan(before);
    await vi.advanceTimersByTimeAsync(10 * ASK_EVERY);
    expect(asked.length).toBe(whileUsed);
    await vi.advanceTimersByTimeAsync(60 * ASK_EVERY);
    expect(asked.length).toBe(whileUsed);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "a" }));
    await settle();
    expect(asked.length).toBe(whileUsed + 1);
  });

  it("asks nothing while the window is hidden", async () => {
    sessions.all = [session("a", { account: "Work" })];
    stop = followLimits();
    await settle();
    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    const before = asked.length;
    await vi.advanceTimersByTimeAsync(3 * ASK_EVERY);
    expect(asked.length).toBe(before);
    visibility.mockReturnValue("visible");
    document.dispatchEvent(new Event("visibilitychange"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(asked.length).toBeGreaterThan(before);
  });

  it("keeps one question out for an account, however often it is asked for", async () => {
    sessions.all = [session("a", { account: "Work" }), session("b", { account: "Work" })];
    let answer = () => {};
    hold = new Promise((resolve) => (answer = resolve));
    stop = followLimits();
    await settle();
    expect(asked.length).toBe(1);
    void askForSession("a");
    void askForSession("b");
    window.dispatchEvent(new Event("pointerdown"));
    await vi.advanceTimersByTimeAsync(3 * ASK_EVERY);
    expect(asked.length).toBe(1);
    hold = null;
    answer();
    await settle();
    expect(asked.length).toBe(2);
  });

  it("asks for a session's account as the session comes on screen, and nothing for one with no session", async () => {
    sessions.all = [session("a", { account: "Work", status: "exited", agent: "codex" })];
    used();
    await askForSession("a");
    expect(asked.map((options) => [options.agent, options.configDir])).toEqual([
      ["codex", "~/.codex-work"],
      ["codex", "~/.codex-work"],
    ]);
    await askForSession("gone");
    expect(asked.length).toBe(2);
  });

  it("asks nothing for a session the app puts on screen in a window left alone, and asks at the first act", async () => {
    sessions.all = [session("a", { account: "Work" }), session("b", { agent: "codex", account: "Work", status: "exited" })];
    stop = followLimits();
    await settle();
    await vi.advanceTimersByTimeAsync(IDLE_AFTER + ASK_EVERY);
    const before = asked.length;
    sessions.active = "b";
    await askForSession("b");
    expect(asked.length).toBe(before);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "a" }));
    await settle();
    expect(asked.slice(before).map((options) => [options.agent, options.read])).toEqual([
      ["claude-code", true],
      ["codex", false],
      ["codex", true],
    ]);
  });

  it("counts the window brought forward as use, and not an element of it focused", async () => {
    sessions.all = [session("a", { account: "Work" })];
    stop = followLimits();
    await settle();
    await vi.advanceTimersByTimeAsync(IDLE_AFTER + ASK_EVERY);
    const before = asked.length;
    const terminal = document.createElement("textarea");
    document.body.append(terminal);
    terminal.focus();
    terminal.dispatchEvent(new FocusEvent("focus"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(asked.length).toBe(before);
    window.dispatchEvent(new FocusEvent("focus"));
    await settle();
    expect(asked.length).toBe(before + 1);
    terminal.remove();
  });

  it("says nothing of a question that fails, and asks again the next minute", async () => {
    const now = Math.floor(Date.now() / 1000);
    held["claude-code ~/.claude-work"] = report(10, now);
    sessions.all = [session("a", { account: "Work" })];
    stop = followLimits();
    await settle();
    failing = true;
    window.dispatchEvent(new Event("wheel"));
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(limitsOf(null, "claude-code", "Work")?.windows[0].percent).toBe(10);
    const before = asked.length;
    failing = false;
    await vi.advanceTimersByTimeAsync(ASK_EVERY);
    expect(asked.length).toBe(before + 1);
  });

  it("stops asking once stopped", async () => {
    sessions.all = [session("a", { account: "Work" })];
    stop();
    stop = followLimits();
    await settle();
    stop();
    stop = () => {};
    const before = asked.length;
    window.dispatchEvent(new Event("pointerdown"));
    await vi.advanceTimersByTimeAsync(5 * ASK_EVERY);
    expect(asked.length).toBe(before);
  });
});

describe("where the reads stand, and a read by hand", () => {
  const STATE: LimitsState = { reading: false, failure: null, nextReadAt: null, refreshAt: null, waits: null };

  beforeEach(() => {
    adoptAccounts({
      list: { Work: { directories: { codex: "~/.codex-work" } } },
      everywhere: null,
      overrides: {},
    });
  });

  it("takes where the reads stand beside the figures, and figures alone from an older machine", async () => {
    const failure = { kind: "signedOut" as const, at: 100 };
    states["codex ~/.codex-work"] = { ...STATE, failure, nextReadAt: 160 };
    sessions.all = [session("a", { agent: "codex", account: "Work" })];
    stop = followLimits();
    await settle();
    expect(asked.every((options) => options.state === true)).toBe(true);
    expect(readStateOf(null, "codex", "Work")?.failure).toEqual(failure);
    expect(limitsOf(null, "codex", "Work")).toBeNull();
    // An older machine answers the figures alone: they are taken, and the
    // state told before stands.
    delete states["codex ~/.codex-work"];
    fresh["codex ~/.codex-work"] = { ...report(30, Math.floor(Date.now() / 1000)), agent: "codex" };
    vi.advanceTimersByTime(ASK_EVERY);
    await settle();
    expect(limitsOf(null, "codex", "Work")?.windows[0].percent).toBe(30);
  });

  it("asks the session's machine to read now, marks the account as reading meanwhile, and takes the answer", async () => {
    const now = Math.floor(Date.now() / 1000);
    refreshed["codex ~/.codex-work"] = {
      limits: { ...report(40, now), agent: "codex" },
      state: { ...STATE, refreshAt: now + 60 },
    };
    let release = () => {};
    hold = new Promise((done) => (release = done));
    const one = session("a", { agent: "codex", account: "Work" });
    const out = refreshFor(one);
    await settle();
    expect(refreshAsked).toEqual([{ project: LOCAL, agent: "codex", configDir: "~/.codex-work", turnEnds: undefined }]);
    expect(isReadingByHand(null, "codex", "Work")).toBe(true);
    release();
    await out;
    expect(isReadingByHand(null, "codex", "Work")).toBe(false);
    expect(limitsOf(null, "codex", "Work")?.windows[0].percent).toBe(40);
    expect(readStateOf(null, "codex", "Work")?.refreshAt).toBe(now + 60);
  });

  it("asks again where a read was under way, until that read's answer lands", async () => {
    const now = Math.floor(Date.now() / 1000);
    const key = "codex ~/.codex-work";
    refreshed[key] = { limits: null, state: { ...STATE, reading: true }, refused: "reading" };
    states[key] = { ...STATE, reading: true };
    const out = refreshFor(session("a", { agent: "codex", account: "Work" }));
    await settle();
    expect(isReadingByHand(null, "codex", "Work")).toBe(true);
    await vi.advanceTimersByTimeAsync(REREAD_EVERY);
    expect(asked.at(-1)).toMatchObject({ read: false, state: true });
    expect(isReadingByHand(null, "codex", "Work")).toBe(true);
    // The other read ends: the next question takes its answer, and Reading
    // ends with it, with no read by hand made again.
    held[key] = { ...report(55, now), agent: "codex" };
    states[key] = { ...STATE, refreshAt: now + 60 };
    await vi.advanceTimersByTimeAsync(REREAD_EVERY);
    await out;
    expect(isReadingByHand(null, "codex", "Work")).toBe(false);
    expect(limitsOf(null, "codex", "Work")?.windows[0].percent).toBe(55);
    expect(refreshAsked).toHaveLength(1);
  });

  it("tells the machine how many turns of the account ended, so it keeps a read that waits on one waiting", async () => {
    const agy = session("a", { agent: AGY, account: null, exact: true, working: true } as Partial<Session>);
    sessions.all = [agy];
    lookAtWork(sessions.all, Date.now());
    await refreshFor(agy);
    expect(refreshAsked.at(-1)?.turnEnds).toBeUndefined();
    const rested = { ...agy, working: false } as Session;
    lookAtWork([rested], Date.now());
    await refreshFor(rested);
    expect(refreshAsked.at(-1)?.turnEnds).toBe(1);
  });

  it("is quiet where the machine has no read by hand, and the figures stay", async () => {
    failing = true;
    const one = session("a", { agent: "codex", account: "Work" });
    await expect(refreshFor(one)).resolves.toBeUndefined();
    expect(isReadingByHand(null, "codex", "Work")).toBe(false);
  });
});
