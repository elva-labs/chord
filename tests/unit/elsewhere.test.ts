import { wentOn, resetGoingOn } from "$lib/goingOn.svelte";
import { afterEach, describe, expect, it } from "vitest";
import type { AccountOverview, ContinueWaitingRun, ElsewhereSession, ProjectInfo, WorkState } from "$lib/core";
import { chordAccount } from "$lib/chordAccount.svelte";
import { continuing, resetWaiting } from "$lib/continuing.svelte";
import {
  agoWords,
  awayWords,
  goOnOff,
  goOnFromNotes,
  stillRunningWords,
  closeElsewhereIfMoved,
  composerWords,
  elsewhere,
  elsewhereFor,
  elsewhereName,
  kicker,
  newerWorkTip,
  openElsewhere,
  opensByItself,
  rowOf,
  rowParts,
  showElsewhere,
  snapshotLines,
  unpushedThere,
  waitingAlone,
  workAsOf,
  workLines,
} from "$lib/elsewhere.svelte";
import { startersFrom } from "$lib/senders.svelte";
import { sessions, type Session } from "$lib/sessions.svelte";
import { workspace } from "$lib/workspace.svelte";

const NOW = Date.UTC(2026, 11, 6, 12, 0, 0);

function work(fields: Partial<WorkState> = {}): WorkState {
  return {
    branch: "feat/list",
    head: "0123456789abcdef",
    upstream: "fedcba9876543210",
    remote: true,
    fetched: true,
    unavailable: false,
    unpushed: 0,
    changed: { count: 0, files: [] },
    ...fields,
  };
}

function one(fields: Partial<ElsewhereSession> = {}): ElsewhereSession {
  return {
    token: "t1",
    project: "p1",
    title: "Fix the sync",
    harness: "claude",
    harnessAccount: null,
    started: NOW - 3 * 3_600_000,
    lastTurn: NOW - 40 * 60_000,
    machineId: "d2",
    machine: "Mac mini",
    turn: "idle",
    turnAt: null,
    work: null,
    workAt: null,
    worktree: null,
    notes: { brief: null, notes: [], items: [] },
    ...fields,
  };
}

const files = (...paths: string[]) => ({
  count: paths.length,
  files: paths.map((path) => ({ path, mark: "changed" as const })),
});

describe("where a run that waits on the user is shown", () => {
  const CHORD = "/u/sam/chord";
  const PORTAL = "/u/sam/portal";
  const project = (path: string) => ({ path, name: path.split("/").pop()!, repository: path, isGit: true });

  function run(token: string, fields: Partial<ContinueWaitingRun> = {}, onlyForget = true, checkout = ""): ContinueWaitingRun {
    return {
      token,
      project: null,
      title: "Storage meter",
      harness: "claude",
      harnessAccount: null,
      machineId: "d2",
      machine: "Mac mini",
      waiting: { reason: "Its record could not be read.", checkout, kept: null, whole: false, onlyForget, worktree: false, backOn: null },
      ...fields,
    };
  }

  const tokens = (list: { token: string }[]) => list.map((one) => one.token);
  /** Opens the projects at `paths`, each drawn in use. */
  const inUse = (...paths: string[]) => {
    workspace.open = paths.map(project);
    elsewhere.inUse = paths;
  };
  const alone = () => waitingAlone().map((one) => [one.session.token, one.project]);

  afterEach(() => {
    resetWaiting();
    workspace.open = [];
    workspace.active = null;
    elsewhere.open = null;
    elsewhere.at = null;
    elsewhere.inUse = [];
  });

  it("puts a broken run with no project in a fold of its own while no project is open, and opens its card there", () => {
    workspace.open = [];
    continuing.waiting = [run("broken", {}, true, "/elsewhere/checkout")];
    expect(alone()).toEqual([["broken", ""]]);
    showElsewhere("broken");
    expect(openElsewhere()?.session.token).toBe("broken");
    expect(openElsewhere()?.project).toBe("");
  });

  it("puts a broken run with no project in its own fold, not the first open project, while projects are open", () => {
    inUse(PORTAL, CHORD);
    continuing.waiting = [run("broken", {}, true, "/elsewhere/checkout")];
    expect(tokens(elsewhereFor(PORTAL))).toEqual([]);
    expect(tokens(elsewhereFor(CHORD))).toEqual([]);
    expect(alone()).toEqual([["broken", ""]]);
  });

  it("keeps a run under its own open project", () => {
    inUse(PORTAL, CHORD);
    continuing.waiting = [run("own", { project: CHORD }, false, `${CHORD}-wt`)];
    expect(tokens(elsewhereFor(CHORD))).toEqual(["own"]);
    expect(tokens(elsewhereFor(PORTAL))).toEqual([]);
    expect(waitingAlone()).toEqual([]);
  });

  it("keeps a run under the open project its checkout lies in", () => {
    inUse(PORTAL, CHORD);
    continuing.waiting = [run("inside", {}, true, `${CHORD}/packages/app`), run("same", { project: "/gone" }, true, `${CHORD}/`)];
    expect(tokens(elsewhereFor(CHORD))).toEqual(["inside", "same"]);
    expect(waitingAlone()).toEqual([]);
  });

  it("puts a run whose project is known but not open in the fold, with its project for the card", () => {
    inUse(PORTAL);
    continuing.waiting = [run("closed", { project: CHORD }, false, CHORD)];
    expect(tokens(elsewhereFor(PORTAL))).toEqual([]);
    expect(alone()).toEqual([["closed", CHORD]]);
  });

  it("leaves the fold empty, and so not drawn, when every run has an open project", () => {
    inUse(CHORD);
    continuing.waiting = [run("own", { project: CHORD }, false, CHORD)];
    expect(waitingAlone()).toEqual([]);
    continuing.waiting = [];
    workspace.open = [];
    expect(waitingAlone()).toEqual([]);
  });

  it("moves a run from the fold to its project once that project opens", () => {
    workspace.open = [];
    continuing.waiting = [run("closed", { project: CHORD }, false, CHORD)];
    expect(tokens(waitingAlone().map((one) => one.session))).toEqual(["closed"]);
    inUse(CHORD);
    expect(waitingAlone()).toEqual([]);
    expect(tokens(elsewhereFor(CHORD))).toEqual(["closed"]);
  });

  it("puts a run of a project open under Inactive, or not yet drawn in use, in the fold", () => {
    inUse(PORTAL);
    workspace.open = [project(PORTAL), project(CHORD)];
    continuing.waiting = [
      run("own", { project: CHORD }, false, CHORD),
      run("inside", {}, true, `${CHORD}/packages/app`),
    ];
    expect(tokens(elsewhereFor(CHORD))).toEqual([]);
    expect(alone()).toEqual([
      ["own", CHORD],
      ["inside", ""],
    ]);
    elsewhere.inUse = [PORTAL, CHORD];
    expect(waitingAlone()).toEqual([]);
    expect(tokens(elsewhereFor(CHORD))).toEqual(["own", "inside"]);
  });
});

describe("rows of other machines' sessions", () => {
  it("say a running turn first and keep at most two parts", () => {
    const parts = rowParts(
      one({
        turn: "running",
        work: work({ unpushed: 2, changed: files("a.ts") }),
      }),
    );
    expect(parts).toEqual([
      { text: "Running there", tone: "live" },
      { text: "1 not committed", tone: "warm" },
    ]);
  });

  it("say a cut-off turn and the commits not pushed", () => {
    expect(
      rowParts(one({ turn: "cutOff", work: work({ unpushed: 3 }) })),
    ).toEqual([
      { text: "Cut off mid-turn", tone: "warm" },
      { text: "3 not pushed", tone: "warm" },
    ]);
  });

  it("say all pushed, or that no work state reached the account yet", () => {
    expect(rowParts(one({ work: work() }))).toEqual([
      { text: "All pushed", tone: null },
    ]);
    expect(rowParts(one())).toEqual([
      { text: "No work state yet", tone: null },
    ]);
  });

  it("open the fold by itself only while one runs or has work not pushed", () => {
    expect(opensByItself([one(), one({ work: work() })])).toBe(false);
    expect(opensByItself([one(), one({ turn: "running" })])).toBe(true);
    expect(opensByItself([one({ work: work({ changed: files("x") }) })])).toBe(
      true,
    );
    expect(unpushedThere(one({ work: work({ unpushed: 1 }) }))).toBe(true);
  });

  it("name an untitled session as such", () => {
    expect(elsewhereName(one({ title: "  " }))).toBe("Untitled session");
    expect(elsewhereName(one({ title: null }))).toBe("Untitled session");
  });
});

describe("the card of another machine's session", () => {
  it("says where it is and how its turn stands", () => {
    expect(kicker(one({ turn: "running" }), NOW)).toBe(
      "Running on Mac mini now",
    );
    expect(kicker(one(), NOW)).toBe("On Mac mini · last turn 40 minutes ago");
    expect(
      kicker(one({ machine: null, lastTurn: null, started: null }), NOW),
    ).toBe("On another machine");
    expect(kicker(one({ turn: "cutOff", turnAt: null }), NOW)).toBe(
      "On Mac mini · cut off",
    );
  });

  it("says how long ago in minutes, hours or days", () => {
    expect(agoWords(NOW - 20_000, NOW)).toBe("just now");
    expect(agoWords(NOW - 60_000, NOW)).toBe("1 minute ago");
    expect(agoWords(NOW - 2 * 3_600_000, NOW)).toBe("2 hours ago");
    expect(agoWords(NOW - 3 * 86_400_000, NOW)).toBe("3 days ago");
  });

  it("has its composer say where it runs or that it continues here", () => {
    expect(composerWords(one({ turn: "running" }))).toBe("Running on Mac mini");
    expect(composerWords(one())).toBe("Continue to write here");
  });

  it("tells commits not pushed and files not committed on lines of their own", () => {
    const lines = workLines(
      work({
        unpushed: 2,
        changed: files("src/a.ts", "src/b.ts", "c.ts", "d.ts"),
      }),
    );
    expect(lines).toEqual([
      {
        icon: "branch",
        text: "Branch feat/list, 2 commits not pushed",
        tip: "At 0123456.",
      },
      {
        icon: "files",
        text: "4 files not committed",
        tip: "src/a.ts, src/b.ts, c.ts and 1 more.",
      },
    ]);
  });

  it("tells a branch with no upstream and a detached commit", () => {
    expect(workLines(work({ unpushed: 1, upstream: null }))[0].tip).toBe(
      "At 0123456. It has no upstream.",
    );
    expect(
      workLines(work({ branch: null, changed: files("a.ts", "b.ts") })),
    ).toEqual([
      {
        icon: "files",
        text: "A detached commit, 2 files not committed",
        tip: "Everything is pushed but these: a.ts and b.ts.",
      },
    ]);
  });

  it("tells all pushed when nothing is left", () => {
    expect(workLines(work())).toEqual([
      {
        icon: "ok",
        text: "Branch feat/list, all pushed",
        tip: "At 0123456. Nothing is left to commit.",
      },
    ]);
  });

  it("gives way once the session or project in front changes", () => {
    workspace.active = "/p";
    sessions.active = null;
    showElsewhere("t1");
    closeElsewhereIfMoved();
    expect(elsewhere.open).toBe("t1");
    workspace.active = "/q";
    closeElsewhereIfMoved();
    expect(elsewhere.open).toBeNull();
    expect(elsewhere.at).toBeNull();
  });

  it("tells a branch before its first commit and a repository with no remote", () => {
    expect(workLines(work({ head: null, branch: "main" }))[0].text).toBe(
      "Branch main, no commits yet",
    );
    expect(
      workLines(work({ remote: false, changed: files("a.ts") })).map(
        (line) => line.text,
      ),
    ).toEqual(["Branch feat/list, no remote", "1 file not committed"]);
    expect(rowParts(one({ work: work({ remote: false }) }))).toEqual([
      { text: "No remote", tone: null },
    ]);
  });

  it("reads the core's cap on commits not pushed as more", () => {
    expect(workLines(work({ unpushed: 999 }))[0].text).toBe(
      "Branch feat/list, 999+ commits not pushed",
    );
    expect(rowParts(one({ work: work({ unpushed: 999 }) }))[0].text).toBe(
      "999+ not pushed",
    );
  });

  it("turns going on from its notes off when it kept none", () => {
    expect(goOnOff(one())).toBe("It kept no notes");
    const briefOnly = one({
      notes: { brief: { text: "b", at: 1 }, notes: [], items: [] },
    });
    expect(goOnOff(briefOnly)).toBeNull();
  });

  it("asks first while it runs there, and says whose session the changes pane stands for", () => {
    expect(stillRunningWords(one({ turn: "running" }))).toBe(
      "It's still running on Mac mini. Start here anyway?",
    );
    expect(awayWords(one({ work: work() }))).toBe(
      "This is Mac mini's session. Its work is on the card.",
    );
    expect(awayWords(one({ machine: null, work: work() }))).toBe(
      "This is another machine's session. Its work is on the card.",
    );
  });

  it("never says all pushed when git failed there, and says when nothing was fetched", () => {
    const failed = work({ unavailable: true });
    expect(workLines(failed).map((line) => line.text)).toEqual([
      "Work state unavailable",
    ]);
    expect(rowParts(one({ work: failed }))).toEqual([
      { text: "Work state unavailable", tone: null },
    ]);
    expect(
      unpushedThere(one({ work: work({ unavailable: true, unpushed: 3 }) })),
    ).toBe(false);
    const unfetched = work({ fetched: false });
    expect(workLines(unfetched)[0].text).toBe("Branch feat/list, not fetched");
    expect(rowParts(one({ work: unfetched }))).toEqual([
      { text: "Not fetched", tone: null },
    ]);
  });

  it("says the work is not known when no work state reached here", () => {
    expect(awayWords(one({ work: null }))).toBe(
      "This is Mac mini's session. Its work is not known here yet.",
    );
    expect(awayWords(one({ work: work() }))).toBe(
      "This is Mac mini's session. Its work is on the card.",
    );
  });

  it("reports work snapshots, left-out files, too-large snapshots, and removed copies", () => {
    const snapAt = NOW - 15 * 60_000;
    const withSnap = one({
      work: work({ unpushed: 1, changed: files("src/a.ts") }),
      workAt: NOW - 5 * 60_000,
      snapshot: {
        stream: "st-1",
        at: snapAt,
        size: 1200 * 1024,
        head: "0123456789abcdef",
        tooLarge: false,
        leftOut: [
          { path: ".env.local", reason: "neverCarry", pattern: ".env.*" },
          { path: "keys/dev.secret", reason: "projectNever", pattern: "*.secret" },
          { path: "fixtures/trust.sqlite", reason: "tooLarge", size: 48 * 1024 * 1024 },
        ],
        leftOutMore: 0,
      },
    });
    expect(workAsOf(withSnap)).toBe(snapAt);
    const lines = snapshotLines(withSnap);
    expect(lines.map((l) => l.text)).toEqual([
      "In your account · 1.2 MB",
      "Left out: .env.local",
      "Left out: keys/dev.secret",
      "Left out: fixtures/trust.sqlite, 48 MB",
    ]);
    expect(lines[1].code).toBe(".env.local");
    expect(lines[1].tip).toContain(".env.*");
    expect(lines[2].tip).toContain("*.secret");
    expect(lines[3].tip).toContain("10 MB");

    const overflow = one({
      snapshot: {
        stream: "st-2",
        at: snapAt,
        size: 400 * 1024,
        head: null,
        tooLarge: false,
        leftOut: [
          { path: "a.env", reason: "neverCarry", pattern: ".env" },
          { path: "b.bin", reason: "snapshotLimit", size: 8 * 1024 * 1024 },
          { path: "c.lfs", reason: "lfs" },
          { path: "d.sock", reason: "unreadable" },
        ],
        leftOutMore: 2,
      },
    });
    const overLines = snapshotLines(overflow);
    expect(overLines.map((l) => l.text)).toEqual([
      "In your account · 400 KB",
      "Left out: a.env",
      "Left out: b.bin, 8 MB",
      "Left out: 4 more files",
    ]);

    const tooLarge = one({
      work: work({ unpushed: 4 }),
      workAt: NOW - 60_000,
      snapshot: {
        stream: "st-3",
        at: snapAt,
        size: 82 * 1024 * 1024,
        head: "0123456789abcdef",
        tooLarge: true,
        leftOut: [],
        leftOutMore: 0,
      },
    });
    expect(workAsOf(tooLarge)).toBe(NOW - 60_000);
    expect(snapshotLines(tooLarge)).toEqual([
      expect.objectContaining({
        icon: "warn",
        text: "Too large to carry · 82 MB",
        action: "Push the commits",
      }),
    ]);
    expect(rowParts(tooLarge)[0]).toEqual({ text: "Too large to carry", tone: "warm" });

    const removed = one({
      workAt: NOW - 60_000,
      snapshot: {
        stream: "st-4",
        at: snapAt,
        size: 512 * 1024,
        head: "0123456789abcdef",
        tooLarge: false,
        leftOut: [],
        leftOutMore: 0,
      },
      snapshotRemoved: true,
    });
    expect(workAsOf(removed)).toBe(NOW - 60_000);
    expect(snapshotLines(removed)[0].text).toBe("Its work is no longer in the account");

    const pending = one({ work: work({ changed: files("a.ts") }) });
    expect(snapshotLines(pending)[0].text).toBe("Not in the account yet");

    const inCommit = one({
      work: work({ unpushed: 1 }),
      workAt: NOW - 60_000,
      snapshot: {
        stream: null,
        head: null,
        at: snapAt,
        size: 0,
        tooLarge: false,
        leftOut: [{ path: ".env", reason: "inCommit", pattern: ".env" }],
        leftOutMore: 0,
      },
    });
    expect(workAsOf(inCommit)).toBe(NOW - 60_000);
    expect(rowParts(inCommit)[0]).toEqual({ text: "Nothing in account", tone: "warm" });
    const inCommitLines = snapshotLines(inCommit);
    expect(inCommitLines).toHaveLength(1);
    expect(inCommitLines[0].text).toBe(
      "Nothing from this checkout is in the account: .env is in its unpushed commits.",
    );
    expect(inCommitLines[0].code).toBe(".env");
    expect(inCommitLines[0].tip).toContain("not file contents");

    const scanLimit = one({
      work: work({ unpushed: 999 }),
      workAt: NOW - 60_000,
      snapshot: {
        stream: null,
        head: null,
        at: snapAt,
        size: 0,
        tooLarge: false,
        leftOut: [{ path: "chord", reason: "scanLimit" }],
        leftOutMore: 0,
      },
    });
    expect(rowParts(scanLimit)[0]).toEqual({ text: "Nothing in account", tone: "warm" });
    expect(snapshotLines(scanLimit)[0].text).toBe(
      "Too many commits not pushed to check. Push them.",
    );

    const scanLimitNoRemote = one({
      work: work({ remote: false }),
      workAt: NOW - 60_000,
      snapshot: {
        stream: null,
        head: null,
        at: snapAt,
        size: 0,
        tooLarge: false,
        leftOut: [{ path: "scratch", reason: "scanLimit", pattern: "noRemote" }],
        leftOutMore: 0,
      },
    });
    expect(rowParts(scanLimitNoRemote)[0]).toEqual({ text: "Nothing in account", tone: "warm" });
    expect(snapshotLines(scanLimitNoRemote)[0].text).toBe(
      "No remote to compare with, so its commits can't be checked.",
    );

    const ignoredAndNested = one({
      snapshot: {
        stream: "st-5",
        at: snapAt,
        size: 120 * 1024,
        head: "0123456789abcdef",
        tooLarge: false,
        leftOut: [
          { path: "secrets/token.txt", reason: "ignored" },
          { path: "vendor/sub-repo", reason: "nestedRepo" },
        ],
        leftOutMore: 0,
      },
    });
    const extraLines = snapshotLines(ignoredAndNested);
    expect(extraLines[0].tip).toContain("file contents are not scanned");
    expect(extraLines[1].tip).toContain("force-staged");
    expect(extraLines[2].tip).toContain("Nested git repository");
  });

  it("opens the fold and shows newer-work details when workSince is set", () => {
    const stale = one({
      turn: "cutOff",
      work: work(),
      workAt: NOW - 30 * 60_000,
      workSince: NOW - 10 * 60_000,
    });
    expect(opensByItself([stale])).toBe(true);
    expect(rowParts(stale)).toEqual([
      { text: "Cut off mid-turn", tone: "warm" },
      { text: "Newer work there", tone: "warm" },
    ]);
    expect(newerWorkTip(stale)).toContain("slept or quit during a turn");
    expect(newerWorkTip(stale)).toContain("have not reached the account");
  });
});

describe("which of another machine's sessions this window holds", () => {
  const CHORD = "/u/sam/chord";
  const IDENTITY = { remote: "github.com/elva-labs/chord", subpath: null };
  /** The same project opened on the other machine through the relay. */
  const THERE = "chord://d2/u/sam/chord";

  function row(token: string, project: string, status: Session["status"]): Session {
    return { key: `k-${token}`, token, project, status } as Session;
  }

  const listed = () => elsewhereFor(CHORD).map((one) => one.token);

  const before = chordAccount.overview;

  afterEach(() => {
    chordAccount.overview = before;
    sessions.all = [];
    workspace.open = [];
  });

  function signedIn() {
    chordAccount.overview = {
      ...before,
      signedIn: true,
      keys: "held",
      switches: { ...before.switches, sessions: true },
      projects: [{ id: "p1", identity: IDENTITY, sync: true } as AccountOverview["projects"][number]],
      elsewhere: [one({ token: "a" }), one({ token: "b" }), one({ token: "c" })],
    };
    workspace.open = [{ path: CHORD, name: "chord", repository: CHORD, isGit: true, identity: IDENTITY } as ProjectInfo];
  }

  it("records a notes-only fresh start's source id when the account supplies one", async () => {
    signedIn();
    const w = window as unknown as { __CHORD_CORE__?: unknown };
    const previous = w.__CHORD_CORE__;
    w.__CHORD_CORE__ = { accountElsewhereBriefing: async () => "Briefing from notes." };
    chordAccount.overview.elsewhere = [one({ token: "a", conversation: "source-id", notes: { brief: { text: "Continue this work", at: 1 }, notes: [], items: [] } })];
    try {
      const fresh = await goOnFromNotes("a", CHORD);
      expect(fresh).not.toBeNull();
      expect(wentOn(fresh!.key)).toMatchObject({ from: "source-id", briefing: null, spoken: true });
    } finally {
      w.__CHORD_CORE__ = previous;
      resetGoingOn();
    }
  });

  it("keeps listing the other machine's sessions while that machine's project is open here but not live", () => {
    signedIn();
    // The other machine lets this one open it: its project reconnects and
    // brings its sessions back as rows, none of them running here.
    sessions.all = [row("a", THERE, "dormant"), row("b", THERE, "exited")];
    expect(listed()).toEqual(["a", "b", "c"]);
  });

  it("leaves out a session of the other machine only while it is live in this window", () => {
    signedIn();
    sessions.all = [row("a", THERE, "running"), row("b", THERE, "dormant")];
    expect(listed()).toEqual(["b", "c"]);
  });

  it("leaves the other machine's own rows out of the fold of its project opened here through the relay", () => {
    signedIn();
    workspace.open = [
      ...workspace.open,
      { path: THERE, name: "chord", repository: THERE, isGit: true, identity: IDENTITY } as ProjectInfo,
    ];
    sessions.all = [row("a", THERE, "dormant")];
    expect(elsewhereFor(THERE).map((one) => one.token)).toEqual(["b", "c"]);
    expect(listed()).toEqual(["a", "b", "c"]);
  });

  it("leaves out a session continued here, live or not", () => {
    signedIn();
    sessions.all = [row("a", CHORD, "exited"), row("b", CHORD, "running")];
    expect(listed()).toEqual(["c"]);
  });
});

describe("what the core is told of a session this window holds", () => {
  function held(key: string, token: string): Session {
    return {
      key,
      token,
      title: token,
      resumedFrom: null,
      project: "/u/sam/chord",
      agent: "claude-code",
      id: null,
      account: null,
      status: "exited",
      startedAt: NOW,
      changedAt: NOW,
      cwd: "/u/sam/chord",
      working: false,
      needs: null,
    } as unknown as Session;
  }

  afterEach(() => {
    sessions.all = [];
    startersFrom(() => null);
  });

  it("names the token of the session that started it, and none for one the user started", () => {
    const starter = { ...held("k-lead", "lead"), id: "agent-lead" } as Session;
    const byToken = held("k-review", "review");
    const byAgent = held("k-check", "check");
    sessions.all = [starter, byToken, byAgent];
    // A starter is kept by its token, or by its agent id until the token
    // is known.
    startersFrom((key) => ({ "k-review": "lead", "k-check": "agent-lead" })[key] ?? null);
    expect(rowOf(starter).starter).toBeNull();
    expect(rowOf(byToken).starter).toBe("lead");
    expect(rowOf(byAgent).starter).toBe("lead");
  });

  it("names no starter for one an agent the workbench did not start started", () => {
    const outside = held("k-outside", "outside");
    sessions.all = [outside];
    startersFrom((key) => (key === "k-outside" ? "outside:/u/sam/chord" : null));
    expect(rowOf(outside).starter).toBeNull();
  });
});
