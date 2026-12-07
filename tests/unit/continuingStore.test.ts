import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  ContinueChecks,
  ContinueChoice,
  ContinueOutcome,
  ContinueProgress,
  ContinueUndone,
  ContinueWaiting,
  ContinueWaitingRun,
  Continued,
} from "$lib/core";
import {
  cancelContinuing,
  checksReady,
  continueHere,
  continuing,
  readChecks,
  refreshWaiting,
  switchPlace,
  undoContinuing,
} from "$lib/continuing.svelte";
import { lineFor, rereadLines } from "$lib/continuedLines";
import { reset as resetSessions } from "$lib/sessions.svelte";

vi.mock("$lib/persist", () => ({ persist: () => {} }));

const PROJECT = "/u/sam/chord";

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (error: Error) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

/** A core whose every answer the test gives when it chooses. */
const fake = {
  checks: [] as { into: string | null; answer: Deferred<ContinueChecks> }[],
  listens: [] as Deferred<() => void>[],
  runs: [] as { choice: ContinueChoice; answer: Deferred<ContinueOutcome> }[],
  cancels: [] as string[],
  undos: [] as Deferred<ContinueUndone>[],
  listings: [] as Deferred<ContinueWaitingRun[]>[],
  progress: null as ((progress: ContinueProgress) => void) | null,
};

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

function checks(fields: Partial<ContinueChecks> = {}): ContinueChecks {
  return {
    token: "t1",
    machineId: "d2",
    machine: "Mac mini",
    harness: "claude",
    harnessAccount: null,
    project: PROJECT,
    into: "checkout",
    places: [],
    lines: [],
    canContinue: true,
    warned: false,
    unsure: null,
    ...fields,
  };
}

function continued(fields: Partial<Continued> = {}): ContinueOutcome {
  return {
    outcome: "continued",
    token: "t1",
    harness: "claude",
    harnessAccount: null,
    placed: { conversation: {}, session: "abc", receipt: {} },
    folder: PROJECT,
    project: PROJECT,
    checkout: PROJECT,
    worktree: false,
    branch: "feat",
    head: "4c1e9a2f00112233",
    kept: null,
    machineId: "d2",
    machine: "Mac mini",
    unpushed: 0,
    changed: 0,
    workAt: null,
    leftOut: [],
    leftOutMore: 0,
    workNotCarried: null,
    fromPlatform: "macos",
    projectRootThere: PROJECT,
    ...fields,
  };
}

const WAITING: ContinueWaiting = {
  reason: "The account did not answer.",
  checkout: PROJECT,
  kept: null,
  whole: true,
  onlyForget: false,
  worktree: false,
  backOn: "main",
};

function waitingRun(token = "t1"): ContinueWaitingRun {
  return {
    token,
    project: PROJECT,
    title: "Storage meter",
    harness: "claude",
    harnessAccount: null,
    machineId: "d2",
    machine: "Mac mini",
    waiting: WAITING,
  };
}

/** Reads the checks and answers them, so Continue can go. */
async function shown(fields: Partial<ContinueChecks> = {}) {
  const reading = readChecks("t1");
  fake.checks.at(-1)!.answer.resolve(checks(fields));
  await reading;
}

beforeEach(() => {
  fake.checks = [];
  fake.listens = [];
  fake.runs = [];
  fake.cancels = [];
  fake.undos = [];
  fake.listings = [];
  fake.progress = null;
  for (const key of Object.keys(continuing.runs)) delete continuing.runs[key];
  for (const key of Object.keys(continuing.checks)) delete continuing.checks[key];
  for (const key of Object.keys(continuing.into)) delete continuing.into[key];
  for (const key of Object.keys(continuing.checking)) delete continuing.checking[key];
  for (const key of Object.keys(continuing.failedChecks)) delete continuing.failedChecks[key];
  continuing.waiting = [];
  localStorage.removeItem("chord.continuedLines");
  rereadLines();
  resetSessions();
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
    accountContinueChecks: (_token: string, _folders: string[], into: string | null) => {
      const answer = deferred<ContinueChecks>();
      fake.checks.push({ into, answer });
      return answer.promise;
    },
    onAccountContinueProgress: (handler: (progress: ContinueProgress) => void) => {
      fake.progress = handler;
      const answer = deferred<() => void>();
      fake.listens.push(answer);
      return answer.promise;
    },
    accountContinue: (choice: ContinueChoice) => {
      const answer = deferred<ContinueOutcome>();
      fake.runs.push({ choice, answer });
      return answer.promise;
    },
    accountContinueCancel: async (token: string) => {
      fake.cancels.push(token);
    },
    accountContinueUndo: () => {
      const answer = deferred<ContinueUndone>();
      fake.undos.push(answer);
      return answer.promise;
    },
    accountContinueWaiting: () => {
      const answer = deferred<ContinueWaitingRun[]>();
      fake.listings.push(answer);
      return answer.promise;
    },
  };
});

afterEach(() => {
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
});

describe("reading the checks", () => {
  it("keeps only the latest read, whichever answers last", async () => {
    const first = readChecks("t1");
    const second = readChecks("t1");
    fake.checks[1].answer.resolve(checks({ into: "worktree" }));
    await second;
    fake.checks[0].answer.resolve(checks({ into: "checkout" }));
    await first;
    expect(continuing.checks.t1.into).toBe("worktree");
    expect(continuing.checking.t1).toBeUndefined();
  });

  it("drops a read that fails after a newer one answered", async () => {
    const first = readChecks("t1");
    const second = readChecks("t1");
    fake.checks[1].answer.resolve(checks());
    await second;
    fake.checks[0].answer.reject(new Error("offline"));
    await first;
    expect(continuing.failedChecks.t1).toBeUndefined();
    expect(continuing.checks.t1).toBeDefined();
  });

  it("asks where the user switched the work, and holds Continue until that read answers", async () => {
    await shown({ into: "checkout" });
    expect(checksReady("t1")).toBe(true);
    switchPlace("t1");
    expect(fake.checks.at(-1)!.into).toBe("worktree");
    expect(checksReady("t1")).toBe(false);
    expect(await continueHere("t1", PROJECT, null)).toBeNull();
    expect(fake.runs).toHaveLength(0);
    fake.checks.at(-1)!.answer.resolve(checks({ into: "worktree" }));
    await flush();
    expect(checksReady("t1")).toBe(true);
  });

  it("holds Continue while the shown checks are for the other place", async () => {
    await shown({ into: "checkout" });
    continuing.into.t1 = "worktree";
    expect(checksReady("t1")).toBe(false);
    expect(await continueHere("t1", PROJECT, null)).toBeNull();
    expect(fake.runs).toHaveLength(0);
  });
});

describe("a run of continuing", () => {
  it("sends where the shown checks put the work and whether their warning was seen", async () => {
    await shown({ into: "worktree", warned: true });
    continuing.into.t1 = "worktree";
    const going = continueHere("t1", PROJECT, null);
    fake.listens[0].resolve(() => {});
    await flush();
    expect(fake.runs[0].choice).toMatchObject({
      into: "worktree",
      warned: true,
      account: null,
    });
    fake.runs[0].answer.resolve({
      outcome: "cancelled",
      step: "conversation",
      left: null,
    });
    await going;
  });

  it("stops in the window alone when cancelled before its request goes", async () => {
    await shown();
    const going = continueHere("t1", PROJECT, null);
    cancelContinuing("t1");
    fake.listens[0].resolve(() => {});
    expect(await going).toBeNull();
    expect(fake.runs).toHaveLength(0);
    expect(fake.cancels).toEqual([]);
    expect(continuing.runs.t1).toMatchObject({
      phase: "ended",
      title: "Cancelled.",
      detail: "Nothing was done here.",
    });
  });

  it("asks the core to stop once its request went", async () => {
    await shown();
    const going = continueHere("t1", PROJECT, null);
    fake.listens[0].resolve(() => {});
    await flush();
    cancelContinuing("t1");
    expect(fake.cancels).toEqual(["t1"]);
    fake.runs[0].answer.resolve({
      outcome: "cancelled",
      step: "commits",
      left: null,
    });
    expect(await going).toBeNull();
    expect(continuing.runs.t1).toMatchObject({
      phase: "ended",
      title: "Cancelled.",
    });
  });

  it("ends without running when its progress cannot be heard", async () => {
    await shown();
    const going = continueHere("t1", PROJECT, null);
    fake.listens[0].reject(new Error("no events"));
    expect(await going).toBeNull();
    expect(fake.runs).toHaveLength(0);
    expect(continuing.runs.t1).toMatchObject({
      phase: "ended",
      detail: "no events",
    });
  });

  it("shows only its own progress, and refuses a second run while one goes", async () => {
    await shown();
    const going = continueHere("t1", PROJECT, null);
    fake.listens[0].resolve(() => {});
    await flush();
    expect(await continueHere("t1", PROJECT, null)).toBeNull();
    expect(fake.runs).toHaveLength(1);
    fake.progress!({
      token: "t2",
      step: "commits",
      state: "done",
      count: 9,
      remote: null,
    });
    fake.progress!({
      token: "t1",
      step: "commits",
      state: "fetching",
      count: 2,
      remote: "origin",
    });
    const run = continuing.runs.t1;
    expect(run.phase === "running" && run.steps.commits).toEqual({
      state: "fetching",
      count: 2,
      remote: "origin",
    });
    fake.runs[0].answer.resolve({
      outcome: "cancelled",
      step: "commits",
      left: null,
    });
    await going;
  });

  it("resumes under the account the conversation was placed in, none for the agent's own", async () => {
    await shown();
    const going = continueHere("t1", PROJECT, "Storage meter");
    fake.listens[0].resolve(() => {});
    await flush();
    fake.runs[0].answer.resolve(continued({ harnessAccount: null }));
    const session = await going;
    expect(session?.account).toBeNull();
    expect(session?.token).toBe("t1");
    expect(lineFor("t1")).toContain("moved from Mac mini");

    await shown();
    const again = continueHere("t1", PROJECT, null);
    fake.listens[1].resolve(() => {});
    await flush();
    fake.runs[1].answer.resolve(continued({ harnessAccount: "work" }));
    expect((await again)?.account).toBe("work");
  });

  it("keeps the line to tell across a restart", async () => {
    await shown();
    const going = continueHere("t1", PROJECT, null);
    fake.listens[0].resolve(() => {});
    await flush();
    fake.runs[0].answer.resolve(continued());
    await going;
    rereadLines();
    expect(lineFor("t1")).toContain("moved from Mac mini");
  });
});

describe("a run that waits on the user", () => {
  it("shows a run the core lists, with no account and no card read", async () => {
    const listing = refreshWaiting();
    fake.listings[0].resolve([waitingRun()]);
    await listing;
    expect(continuing.waiting).toHaveLength(1);
    expect(continuing.runs.t1).toMatchObject({
      phase: "unsure",
      acting: null,
      checkout: PROJECT,
      backOn: "main",
    });
  });

  it("drops a run the core no longer lists", async () => {
    const first = refreshWaiting();
    fake.listings[0].resolve([waitingRun()]);
    await first;
    const second = refreshWaiting();
    fake.listings[1].resolve([]);
    await second;
    expect(continuing.runs.t1).toBeUndefined();
  });

  it("does not count a listing read before an undo began", async () => {
    const seed = refreshWaiting();
    fake.listings[0].resolve([waitingRun()]);
    await seed;
    const stale = refreshWaiting();
    const undoing = undoContinuing("t1");
    expect(continuing.runs.t1).toMatchObject({
      phase: "unsure",
      acting: "undo",
    });
    fake.undos[0].resolve({ left: null, worktree: false, backOn: "main" });
    await undoing;
    expect(continuing.runs.t1).toMatchObject({
      phase: "ended",
      title: "Undone.",
    });
    // The listing read before the undo still names the run as waiting.
    fake.listings[1].resolve([waitingRun()]);
    await stale;
    expect(continuing.runs.t1).toMatchObject({ phase: "ended" });
    // The listing the undo asked for counts.
    fake.listings[2].resolve([]);
    await flush();
    // Its row stays while the card says how it ended.
    expect(continuing.waiting.map((one) => one.token)).toEqual(["t1"]);
  });

  it("waits on with what is left when an undo stops partway", async () => {
    const seed = refreshWaiting();
    fake.listings[0].resolve([waitingRun()]);
    await seed;
    const undoing = undoContinuing("t1");
    fake.undos[0].resolve({
      left: "the branch feat could not be removed",
      worktree: false,
      backOn: "main",
    });
    await undoing;
    expect(continuing.runs.t1).toMatchObject({
      phase: "unsure",
      acting: null,
      whole: false,
      left: "the branch feat could not be removed",
    });
  });

  it("refuses to continue again while a run waits", async () => {
    const seed = refreshWaiting();
    fake.listings[0].resolve([waitingRun()]);
    await seed;
    await shown();
    expect(await continueHere("t1", PROJECT, null)).toBeNull();
    expect(fake.listens).toHaveLength(0);
  });
});
