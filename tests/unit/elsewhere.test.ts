import { afterEach, describe, expect, it } from "vitest";
import type { ContinueWaitingRun, ElsewhereSession, RelayMachine } from "$lib/core";
import { chordAccount } from "$lib/chordAccount.svelte";
import { continuing, resetContinuing } from "$lib/continuing.svelte";
import {
  agoWords,
  leftOutTip,
  closeElsewhereIfMoved,
  elsewhere,
  elsewhereFor,
  elsewhereName,
  openElsewhere,
  rowOf,
  rowParts,
  showElsewhere,
  waitingAlone,
} from "$lib/elsewhere.svelte";
import { relay, resetRelay } from "$lib/relay.svelte";
import { startersFrom } from "$lib/senders.svelte";
import { sessions, type Session } from "$lib/sessions.svelte";
import { workspace } from "$lib/workspace.svelte";

const NOW = Date.UTC(2026, 11, 6, 12, 0, 0);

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
    resetContinuing();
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
  it("say the last thing an open session said in place of how it stands", () => {
    expect(rowParts(one({ turn: "running" }), "Tests pass")).toEqual([{ text: "Tests pass", tone: null }]);
  });

  it("say a sleeping machine in one word, when it cannot be reached", () => {
    relay.standing = { state: "connected" };
    relay.machines = [
      { device: "d", machine: "d2", name: "Mac mini", platform: "macos", state: "asleep", choosable: false, chordVersion: null, lastSeen: null } as unknown as RelayMachine,
    ];
    expect(rowParts(one())).toEqual([{ text: "Asleep", tone: null }]);
    expect(rowParts(one({ turn: "cutOff" }))).toEqual([
      { text: "Cut off mid-turn", tone: "warm" },
      { text: "Asleep", tone: null },
    ]);
    resetRelay();
  });

  it("name an untitled session as such", () => {
    expect(elsewhereName(one({ title: "  " }))).toBe("Untitled session");
    expect(elsewhereName(one({ title: null }))).toBe("Untitled session");
  });
});

describe("what is said of another machine's session", () => {
  it("says how long ago in minutes, hours or days", () => {
    expect(agoWords(NOW - 20_000, NOW)).toBe("just now");
    expect(agoWords(NOW - 60_000, NOW)).toBe("1 minute ago");
    expect(agoWords(NOW - 2 * 3_600_000, NOW)).toBe("2 hours ago");
    expect(agoWords(NOW - 3 * 86_400_000, NOW)).toBe("3 days ago");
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

  it("says why a file stayed on its machine", () => {
    expect(leftOutTip({ path: "a", reason: "tooLarge", size: 1 }, "Mac mini")).toContain("10 MB");
    expect(leftOutTip({ path: ".env", reason: "neverCarry", pattern: ".env.*" }, "Mac mini")).toContain(".env.*");
    expect(leftOutTip({ path: ".env", reason: "inCommit", pattern: ".env" }, "Mac mini")).toContain("not file contents");
    expect(leftOutTip({ path: "t", reason: "ignored" }, "Mac mini")).toContain("force-staged");
  });

  it("says on the row how its move here stands, in place of its work", () => {
    const row = one();
    const says = () => rowParts(row);
    const step = { phase: "moving", count: null, total: null, cancelling: false, late: false } as const;
    continuing.moves.t1 = { ...step };
    expect(says()).toEqual([{ text: "Moving here", tone: "live" }]);
    continuing.moves.t1 = { phase: "asking", question: { text: "", tip: null, way: null, other: null, missing: null, ids: [] } };
    expect(says()).toEqual([{ text: "Its move needs an answer", tone: "warm" }]);
    continuing.moves.t1 = { phase: "failed", text: "", tip: null, again: true };
    expect(says()).toEqual([{ text: "Could not move here", tone: "warm" }]);
    continuing.moves.t1 = { phase: "failed", text: "", tip: null, again: false };
    expect(says()).toEqual([]);
    continuing.moves.t1 = { phase: "returning", reason: null, tries: 0, anyway: null };
    expect(says()).toEqual([{ text: "Moving back", tone: "live" }]);
    resetContinuing();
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
