import { withLoginCore } from "../fakeLogins";
import { afterEach, describe, expect, it, vi } from "vitest";
import { flushSync } from "svelte";
import { cleanup, render } from "@testing-library/svelte";

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    // Continuing another machine's session: nothing waits, nothing is elsewhere.
    accountContinueChecks: async () => {
      throw new Error("That session is not on another machine");
    },
    accountContinue: async () => ({ outcome: "refused", lines: [] }),
    accountContinueCancel: async () => {},
    onAccountContinueProgress: async () => () => {},
    accountContinueClaim: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountContinueUndo: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountContinueForget: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountTakeNewerWork: async () => {
      throw new Error("That session did not go on on another machine");
    },
    accountContinueWaiting: async () => [],
    accountSessionsHere: async () => {},
    accountSessionsGone: async () => {},
    transcripts: async () => [],
    kill: async () => {},
    projectInfo: async (path: string) => ({ path, name: path, repository: path, isGit: true }),
    setWindowTitle: async () => {},
    hookStatus: async () => ({ installed: false, settings: "", events: "" }),
  }),
}));

import SessionsPane from "$lib/panes/SessionsPane.svelte";
import { create, reopened, reset as resetSessions, sessions, started } from "$lib/sessions.svelte";
import { reset as resetWorkspace, workspace } from "$lib/workspace.svelte";
import { conductor, resetConductor } from "$lib/conductor.svelte";
import { applyDetect, resetHarnesses } from "$lib/harness.svelte";
import { resetProjects } from "$lib/projects.svelte";

/** A window of the given number of projects, each with three live rows and
    two left from the last quit, and one session in each started by the
    first row of all. */
function stage(projects: number) {
  resetSessions();
  resetWorkspace();
  resetConductor();
  resetProjects();
  for (let p = 0; p < projects; p++) {
    const path = `/work/project-${p}`;
    workspace.open.push({ path, name: path, repository: path, isGit: true });
    for (let s = 0; s < 3; s++) {
      const live = create(path, null, "claude-code", null, null, "claude-opus-4-1");
      started(live.key, `pty-${p}-${s}`, `sid-${p}-${s}`);
    }
    for (let s = 0; s < 2; s++) reopened(path, `t-${p}-${s}`, "claude-code", null, null, null);
  }
  workspace.active = "/work/project-0";
  const starter = sessions.all[0];
  for (let p = 0; p < projects; p++) {
    const kid = create(`/work/project-${p}`, null, "claude-code", null, null, "sonnet");
    started(kid.key, `pty-kid-${p}`, `kid-${p}`);
    conductor.startedBy[kid.key] = starter.token;
  }
}

const SCANNERS = ["filter", "find", "findIndex", "findLast", "findLastIndex", "some", "every", "map", "forEach", "reduce", "indexOf", "includes"] as const;

/** The work the pane does to follow one row starting or ending a turn: the
    elements the array methods visit and the elements measured, summed over a
    few turns. Counting work instead of time gives the same number on a busy
    machine as on an idle one. */
function turn(): number {
  render(SessionsPane);
  flushSync();
  const row = sessions.all[sessions.all.length - 4];
  let work = 0;
  const original = new Map<string, unknown>();
  for (const name of SCANNERS) {
    const method = Array.prototype[name] as (...args: unknown[]) => unknown;
    original.set(name, method);
    Object.defineProperty(Array.prototype, name, {
      configurable: true,
      writable: true,
      value: function (this: unknown[], ...args: unknown[]) {
        work += this.length;
        return method.apply(this, args);
      },
    });
  }
  const measured = vi.spyOn(Element.prototype, "getBoundingClientRect");
  try {
    for (let i = 0; i < 5; i++) {
      row.working = !row.working;
      row.changedAt = Date.now() + i;
      row.activeAt = row.changedAt;
      flushSync();
    }
    work += measured.mock.calls.length;
  } finally {
    measured.mockRestore();
    for (const name of SCANNERS) {
      Object.defineProperty(Array.prototype, name, { configurable: true, writable: true, value: original.get(name) });
    }
    cleanup();
  }
  return work;
}

afterEach(() => {
  cleanup();
  resetSessions();
  resetWorkspace();
  resetConductor();
  resetHarnesses();
});

describe("the sessions pane's cost", () => {
  // A row in one project changing moves rows in that project alone: the
  // others keep the very rows they were drawn with, and none of them is
  // measured to be moved.
  it("measures the rows of the project that changed, and no others", () => {
    applyDetect({ id: "claude-code", path: "/usr/local/bin/claude", caps: null, fromLoginShell: true }, true);
    stage(24);
    render(SessionsPane);
    flushSync();
    const row = sessions.all.find((session) => session.project === "/work/project-17" && session.status !== "dormant")!;
    const measured = vi.spyOn(Element.prototype, "getBoundingClientRect");
    for (let i = 0; i < 3; i++) {
      measured.mockClear();
      row.working = !row.working;
      row.changedAt = Date.now() + 1000 * (i + 1);
      row.activeAt = row.changedAt;
      flushSync();
      const rows = measured.mock.contexts.filter((element) => (element as Element).classList.contains("row-slot"));
      expect(rows.length).toBeGreaterThan(0);
      expect(rows.length).toBeLessThanOrEqual(2 * 5);
    }
    measured.mockRestore();
  });

  // A row changing redraws what it changes, and works out where each row
  // stands once for all of them: four times the rows cost at most about four
  // times the work, not sixteen. The work is counted, so the bound does not
  // depend on how busy the machine is: it measures about 3 and a quadratic
  // step in the pane measures about 12.
  it("grows with the rows, not with their square", () => {
    applyDetect({ id: "claude-code", path: "/usr/local/bin/claude", caps: null, fromLoginShell: true }, true);
    stage(12);
    const few = turn();
    stage(48);
    const many = turn();
    expect(many / few).toBeLessThan(6);
  }, 300_000);
});
