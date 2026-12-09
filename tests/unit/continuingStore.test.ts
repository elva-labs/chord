import { flushSync } from "svelte";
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
  claimAgain,
  continueHere,
  continuing,
  dismissRun,
  keepAsItIs,
  readChecks,
  refreshWaiting,
  resetWaiting,
  runGone,
  switchPlace,
  undoContinuing,
  followContinuing,
  toggleWatch,
  watchEnded,
  type Watch,
} from "$lib/continuing.svelte";
import { chordAccount } from "$lib/chordAccount.svelte";
import type { ElsewhereSession } from "$lib/core";
import { lineFor, rereadLines } from "$lib/continuedLines";
import { harnesses } from "$lib/harness.svelte";
import { heldAway, heldHere, movedAwayOf } from "$lib/movedAway.svelte";
import { canSend } from "$lib/orchestrator.svelte";
import { resetSessionKinds } from "$lib/sessionKind.svelte";
import { create, keepTokenFor, reopenOtherWay, reset as resetSessions, sessions } from "$lib/sessions.svelte";
import { workspace } from "$lib/workspace.svelte";

vi.mock("$lib/persist", () => ({ persist: () => {} }));
const told = vi.hoisted(() => [] as { title: string; body: string }[]);
vi.mock("$lib/notify.svelte", () => ({
  tell: (_name: string, title: string, body: string) => told.push({ title, body }),
}));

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
  runs: [] as { choice: ContinueChoice; attempt: string; answer: Deferred<ContinueOutcome> }[],
  cancels: [] as string[],
  undos: [] as Deferred<ContinueUndone>[],
  forgets: [] as string[],
  claims: [] as Deferred<ContinueOutcome>[],
  unreadable: [] as string[],
  canonical: {} as Record<string, string>,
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
  fake.forgets = [];
  fake.claims = [];
  fake.unreadable = [];
  fake.canonical = {};
  fake.listings = [];
  fake.progress = null;
  for (const key of Object.keys(continuing.runs)) delete continuing.runs[key];
  for (const key of Object.keys(continuing.checks)) delete continuing.checks[key];
  for (const key of Object.keys(continuing.into)) delete continuing.into[key];
  for (const key of Object.keys(continuing.checking)) delete continuing.checking[key];
  for (const key of Object.keys(continuing.failedChecks)) delete continuing.failedChecks[key];
  resetWaiting();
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
    accountContinue: (choice: ContinueChoice, attempt: string) => {
      const answer = deferred<ContinueOutcome>();
      fake.runs.push({ choice, attempt, answer });
      return answer.promise;
    },
    accountContinueCancel: async (attempt: string) => {
      fake.cancels.push(attempt);
    },
    accountContinueForget: async (token: string) => {
      fake.forgets.push(token);
    },
    accountContinueUndo: () => {
      const answer = deferred<ContinueUndone>();
      fake.undos.push(answer);
      return answer.promise;
    },
    accountContinueClaim: () => {
      const answer = deferred<ContinueOutcome>();
      fake.claims.push(answer);
      return answer.promise;
    },
    projectInfo: async (path: string) => {
      if (fake.unreadable.includes(path)) throw new Error(`No such folder: ${path}`);
      const at = fake.canonical[path] ?? path;
      return { path: at, name: at.split("/").pop()!, repository: at, isGit: true };
    },
    setWindowTitle: async () => {},
    accountContinueWaiting: () => {
      const answer = deferred<ContinueWaitingRun[]>();
      fake.listings.push(answer);
      return answer.promise;
    },
  };
});

afterEach(() => {
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
  workspace.open = [];
  workspace.active = null;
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
  it("sends where the shown checks put the work and the warnings it showed", async () => {
    await shown({
      into: "worktree",
      warned: true,
      lines: [
        { kind: "version", from: "1.0.0", here: "1.1.0", level: "warn", text: "It ran on 1.0.0.", id: "version:1.0.0" },
        { kind: "runningThere", since: 5, level: "warn", text: "A turn is running there.", id: "runningThere:5" },
        { kind: "noProject", level: "info", text: "Info.", id: "info" } as never,
      ],
    });
    continuing.into.t1 = "worktree";
    const going = continueHere("t1", PROJECT, null);
    fake.listens[0].resolve(() => {});
    await flush();
    expect(fake.runs[0].choice).toMatchObject({
      into: "worktree",
      warnings: ["version:1.0.0", "runningThere:5"],
      account: null,
    });
    fake.runs[0].answer.resolve({
      outcome: "cancelled",
      step: "conversation",
      left: null,
    });
    await going;
  });

  it("says a warning came once the conversation was read, and nothing was done", async () => {
    await shown();
    const going = continueHere("t1", PROJECT, null);
    fake.listens[0].resolve(() => {});
    await flush();
    const text = "Codex here deletes its copy.";
    fake.runs[0].answer.resolve({
      outcome: "refused",
      lines: [{ kind: "placing", harness: "codex", level: "warn", text, id: "cost" }],
    });
    expect(await going).toBeNull();
    expect(continuing.runs.t1).toEqual({
      phase: "ended",
      title: "A warning came up once its conversation was read. Nothing was done here.",
      detail: text,
    });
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
    expect(fake.cancels).toEqual([fake.runs[0].attempt]);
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

  it("cancels only its own attempt, and a later run goes under a new one", async () => {
    await shown();
    const first = continueHere("t1", PROJECT, null);
    fake.listens[0].resolve(() => {});
    await flush();
    cancelContinuing("t1");
    fake.runs[0].answer.resolve({ outcome: "cancelled", step: "commits", left: null });
    await first;
    await shown();
    const second = continueHere("t1", PROJECT, null);
    fake.listens[1].resolve(() => {});
    await flush();
    expect(fake.runs[1].attempt).not.toBe(fake.runs[0].attempt);
    cancelContinuing("t1");
    expect(fake.cancels).toEqual([fake.runs[0].attempt, fake.runs[1].attempt]);
    fake.runs[1].answer.resolve({ outcome: "cancelled", step: "commits", left: null });
    await second;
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

  it("takes the place of this machine's own row when a session that went on elsewhere comes back", async () => {
    create(PROJECT, null, "claude");
    keepTokenFor("old", "t1", PROJECT);
    const before = create(PROJECT, "old", "claude");
    create(PROJECT, null, "claude");
    expect(before.token).toBe("t1");

    await shown();
    const going = continueHere("t1", PROJECT, "Storage meter");
    fake.listens[0].resolve(() => {});
    await flush();
    fake.runs[0].answer.resolve(continued());
    const session = await going;

    const held = sessions.all.filter((one) => one.token === "t1");
    expect(held).toHaveLength(1);
    expect(held[0].key).toBe(session?.key);
    expect(held[0].key).not.toBe(before.key);
    expect(sessions.all.indexOf(held[0])).toBe(1);
    expect(sessions.all).toHaveLength(3);
    expect(held[0].resumedFrom).toBe("abc");
  });

  it("takes input at once when a session listed as gone on elsewhere comes back, before the overview's next pass", async () => {
    keepTokenFor("old", "t1", PROJECT);
    create(PROJECT, "old", "claude");
    chordAccount.overview.movedAway = [
      {
        token: "t1",
        machineId: "d2",
        machine: "Mac mini",
        at: Date.now(),
        stage: "done",
        kept: null,
        laid: false,
        laidThere: false,
        offer: false,
        why: null,
      },
    ];

    await shown();
    const going = continueHere("t1", PROJECT, "Storage meter");
    fake.listens[0].resolve(() => {});
    await flush();
    fake.runs[0].answer.resolve(continued());
    const session = (await going)!;

    expect(movedAwayOf("t1")).toBeNull();
    expect(heldHere(session)).toBeNull();
    expect(heldAway("t1")).toBe(false);
    session.status = "running";
    session.ptyId = "pty-1";
    expect(canSend(session)).toBe(true);
  });

  it("opens in the conversation view for an agent whose sessions run in a terminal, and keeps the line across a reopen", async () => {
    harnesses.integrable = ["claude-code"];
    resetSessionKinds();
    try {
      await shown({ harness: "claude-code" });
      const going = continueHere("t1", PROJECT, null);
      fake.listens[0].resolve(() => {});
      await flush();
      fake.runs[0].answer.resolve(continued({ harness: "claude-code" }));
      const session = (await going)!;
      expect(session.kind).toBe("integrated");
      expect(session.ownWay).toBe(true);

      // Reopened in a terminal before any message, the line waits for the
      // conversation view, and goes with its first message there.
      session.status = "dormant";
      expect(await reopenOtherWay(session.key)).toBe(true);
      expect(session.kind).toBe("terminal");
      expect(session.token).toBe("t1");
      expect(lineFor("t1")).toContain("moved from Mac mini");
      session.status = "dormant";
      expect(await reopenOtherWay(session.key)).toBe(true);
      expect(session.kind).toBe("integrated");
      expect(lineFor("t1")).toContain("moved from Mac mini");
    } finally {
      harnesses.integrable = [];
    }
  });

  it("resumes a Codex session as Codex, on the thread placed here, in the conversation view", async () => {
    harnesses.integrable = ["codex"];
    resetSessionKinds();
    try {
      await shown({ harness: "codex" });
      const going = continueHere("t1", PROJECT, null);
      fake.listens[0].resolve(() => {});
      await flush();
      fake.runs[0].answer.resolve(
        continued({ harness: "codex", placed: { conversation: {}, session: "thread-1", receipt: {} } }),
      );
      const session = (await going)!;
      expect(session.agent).toBe("codex");
      expect(session.kind).toBe("integrated");
      expect(session.token).toBe("t1");
      expect(lineFor("t1")).toContain("moved from Mac mini");
    } finally {
      harnesses.integrable = [];
    }
  });

  it("opens in a terminal for an agent Chord cannot drive in messages", async () => {
    await shown();
    const going = continueHere("t1", PROJECT, null);
    fake.listens[0].resolve(() => {});
    await flush();
    fake.runs[0].answer.resolve(continued());
    expect((await going)?.kind).toBe("terminal");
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

  it("offers only letting go once the core refused an undo before it changed anything", async () => {
    const seed = refreshWaiting();
    fake.listings[0].resolve([waitingRun()]);
    await seed;
    const undoing = undoContinuing("t1");
    const refused = "The checkout has staged changes since; look it over, then let it go.";
    fake.undos[0].resolve({ left: refused, worktree: false, backOn: "main" });
    await undoing;
    // The core lists it as only to be let go, and that is what shows.
    fake.listings[1].resolve([
      { ...waitingRun(), waiting: { ...WAITING, whole: false, onlyForget: true, reason: refused } },
    ]);
    await flush();
    expect(continuing.runs.t1).toMatchObject({ phase: "unsure", onlyForget: true, whole: false, reason: refused });
    // Undo is not offered; letting go is, and clears it.
    await undoContinuing("t1");
    expect(fake.undos).toHaveLength(1);
    const letting = keepAsItIs("t1");
    await letting;
    expect(fake.forgets).toEqual(["t1"]);
    expect(continuing.runs.t1).toMatchObject({ phase: "ended", title: "Kept as it is." });
  });

  it("has no row for a run let go at once, though the listing after fails, and forgets it as its card is left", async () => {
    const seed = refreshWaiting();
    fake.listings[0].resolve([waitingRun(), waitingRun("t2")]);
    await seed;
    await keepAsItIs("t1");
    expect(runGone("t1")).toBe(true);
    expect(runGone("t2")).toBe(false);
    fake.listings[1].reject(new Error("offline"));
    await flush();
    expect(runGone("t1")).toBe(true);
    // The card still has the run to say how it ended, until it is left.
    expect(continuing.waiting.map((one) => one.token)).toEqual(["t1", "t2"]);
    dismissRun("t1");
    expect(continuing.waiting.map((one) => one.token)).toEqual(["t2"]);
    expect(continuing.runs.t1).toBeUndefined();
    // A run still waiting has no ending to let go, and keeps its row.
    dismissRun("t2");
    expect(continuing.waiting.map((one) => one.token)).toEqual(["t2"]);
  });

  it("keeps the row of a run that ended while the core still lists it", async () => {
    const seed = refreshWaiting();
    fake.listings[0].resolve([waitingRun()]);
    await seed;
    const claiming = claimAgain("t1", "", null);
    await flush();
    fake.claims[0].resolve({ outcome: "refused", lines: [{ level: "refuse", text: "Moved on." }] } as unknown as ContinueOutcome);
    await claiming;
    expect(continuing.runs.t1).toMatchObject({ phase: "ended" });
    expect(runGone("t1")).toBe(false);
  });

  it("opens the run's project before claiming into it, so the session is drawn under it", async () => {
    const seed = refreshWaiting();
    fake.listings[0].resolve([waitingRun()]);
    await seed;
    expect(workspace.open).toEqual([]);
    const claiming = claimAgain("t1", PROJECT, "Storage meter");
    await flush();
    expect(workspace.open.map((one) => one.path)).toEqual([PROJECT]);
    fake.claims[0].resolve(continued());
    const session = await claiming;
    expect(workspace.active).toBe(PROJECT);
    expect(session?.project).toBe(PROJECT);
  });

  it("claims into the path its project opened under, when the core writes it otherwise", async () => {
    const seed = refreshWaiting();
    fake.listings[0].resolve([waitingRun()]);
    await seed;
    fake.canonical[PROJECT] = `/private${PROJECT}`;
    const claiming = claimAgain("t1", PROJECT, "Storage meter");
    await flush();
    fake.claims[0].resolve(continued());
    const session = await claiming;
    expect(workspace.open.map((one) => one.path)).toEqual([`/private${PROJECT}`]);
    expect(session?.project).toBe(`/private${PROJECT}`);
  });

  it("claims nothing when the run's project cannot be opened, and waits on with why", async () => {
    const seed = refreshWaiting();
    fake.listings[0].resolve([waitingRun()]);
    await seed;
    fake.unreadable = [PROJECT];
    expect(await claimAgain("t1", PROJECT, "Storage meter")).toBeNull();
    expect(fake.claims).toHaveLength(0);
    expect(workspace.open).toEqual([]);
    expect(continuing.runs.t1).toMatchObject({ phase: "unsure", acting: null });
    expect((continuing.runs.t1 as { left: string | null }).left).toContain(`No such folder: ${PROJECT}`);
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

describe("a watch on a warning", () => {
  const one = (fields: Partial<ElsewhereSession> = {}): ElsewhereSession =>
    ({
      token: "t1",
      project: "p",
      title: "Storage meter",
      machineId: "d2",
      machine: "Mac mini",
      turn: "running",
      turnAt: 1,
      workAt: 100,
      workSince: 150,
      snapshot: { stream: "s", at: 120, size: 1, tooLarge: false },
      ...fields,
    }) as unknown as ElsewhereSession;

  it("ends for a turn once the account says it is idle, not once it is cut off", () => {
    const watch: Watch = { kind: "stops", from: null };
    expect(watchEnded(watch, one({ turn: "running" }))).toBe(false);
    expect(watchEnded(watch, one({ turn: "cutOff" }))).toBe(false);
    expect(watchEnded(watch, one({ turn: "idle" }))).toBe(true);
  });

  it("ends for newer work only on a snapshot newer than the watched one that covers the changes", () => {
    const watch: Watch = { kind: "arrives", from: 120 };
    // Newer status with no newer snapshot that carries does not count.
    expect(watchEnded(watch, one({ workAt: 400, workSince: null }))).toBe(false);
    expect(watchEnded(watch, one({ workSince: null, snapshot: { stream: null, at: 400, size: 1, tooLarge: false } as never }))).toBe(false);
    expect(watchEnded(watch, one({ workSince: null, snapshot: { stream: "s", at: 400, size: 1, tooLarge: true } as never }))).toBe(false);
    expect(watchEnded(watch, one({ workSince: null, snapshot: { stream: "s", at: 400, size: 1, tooLarge: false } as never, snapshotRemoved: true }))).toBe(false);
    // A newer snapshot from before the first change still pending does not.
    expect(watchEnded(watch, one({ workSince: 500, snapshot: { stream: "s", at: 400, size: 1, tooLarge: false } as never }))).toBe(false);
    expect(watchEnded(watch, one({ workSince: 300, snapshot: { stream: "s", at: 400, size: 1, tooLarge: false } as never }))).toBe(true);
    expect(watchEnded(watch, one({ workSince: null, snapshot: { stream: "s", at: 400, size: 1, tooLarge: false } as never }))).toBe(true);
  });

  it("tells the user once for each watch that ends, and nothing while the session is cut off or unlisted", () => {
    for (const key of Object.keys(continuing.watching)) delete continuing.watching[key];
    told.length = 0;
    const listed = (...elsewhere: ElsewhereSession[]) => {
      chordAccount.overview = { ...chordAccount.overview, elsewhere };
      flushSync();
    };
    listed(one(), one({ token: "t2", title: "Meter tests" }));
    const stop = followContinuing();
    toggleWatch(one(), "stops");
    toggleWatch(one({ token: "t2", title: "Meter tests" }), "arrives");
    flushSync();
    listed(one({ turn: "cutOff" }), one({ token: "t2", title: "Meter tests", workAt: 900, workSince: null }));
    listed();
    expect(told).toEqual([]);
    listed(one({ turn: "idle" }), one({ token: "t2", title: "Meter tests" }));
    expect(told).toEqual([{ title: "Storage meter", body: "Its turn on Mac mini stopped. It can be continued here." }]);
    listed(one({ turn: "idle" }), one({ token: "t2", title: "Meter tests", workSince: null, snapshot: { stream: "s", at: 400, size: 1, tooLarge: false } as never }));
    expect(told.at(-1)).toEqual({ title: "Meter tests", body: "Its newer work from Mac mini reached the account." });
    expect(told).toHaveLength(2);
    expect(continuing.watching).toEqual({});
    stop();
  });

  it("waits through a gap in the listing", () => {
    expect(watchEnded({ kind: "stops", from: null }, undefined)).toBe(false);
    expect(watchEnded({ kind: "arrives", from: null }, undefined)).toBe(false);
  });
});
