import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { conductor, loadStarted, resetConductor } from "$lib/conductor.svelte";
import {
  HARNESSES,
  describeHarnesses,
  forgetHarnesses,
  harnessLoad,
  isHarness,
  loadHarnesses,
  unavailableReason,
} from "$lib/harness.svelte";
import { reopen } from "$lib/reopen.svelte";
import { loadRemembered, reset as resetSessions, sessions } from "$lib/sessions.svelte";
import { workspace, restore, reset as resetWorkspace } from "$lib/workspace.svelte";
import { fakeIntegrated } from "../fakeIntegrated";

const answers = vi.hoisted(() => ({
  harnesses: (): Promise<unknown[]> => Promise.resolve([]),
  asked: 0,
}));

// The window's core, which the harness store reaches through `core()`.
const window_ = window as unknown as { __CHORD_CORE__?: unknown };

const A = "/work/a";

const open = [
  { project: A, id: "one", agent: "claude-code", startIn: null, model: null },
  { project: A, id: "two", agent: "codex", startIn: null, model: "gpt" },
  { project: A, id: "three", agent: "gemini", startIn: null, model: null },
];

beforeEach(() => {
  answers.asked = 0;
  window_.__CHORD_CORE__ = {
    harnesses: () => {
      answers.asked += 1;
      return answers.harnesses();
    },
  };
  forgetHarnesses();
  resetSessions();
  resetConductor();
  resetWorkspace();
});

afterEach(() => {
  delete window_.__CHORD_CORE__;
  forgetHarnesses();
  describeHarnesses(fakeIntegrated().harnesses());
});

describe("while no harness is described", () => {
  it("keeps every stored open session through a start and a write", () => {
    localStorage.setItem("chord.open", JSON.stringify({ open, active: null }));
    // A project that is not open yet holds its sessions on record.
    const stop = reopen(new Map([[A, new Promise<void>(() => {})]]));
    flushSync();
    stop();
    expect(JSON.parse(localStorage.getItem("chord.open")!).open).toEqual(open);
  });

  it("drops a stored open session of an unknown harness once harnesses are known", () => {
    describeHarnesses(fakeIntegrated().harnesses());
    localStorage.setItem("chord.open", JSON.stringify({ open, active: null }));
    const stop = reopen(new Map([[A, new Promise<void>(() => {})]]));
    flushSync();
    stop();
    expect(JSON.parse(localStorage.getItem("chord.open")!).open.map((entry: { id: string }) => entry.id)).toEqual([
      "one",
      "two",
    ]);
  });

  it("keeps the sessions a conductor started and the preferred harness of a project", () => {
    const started = {
      "caller-1": [
        { id: "ok", project: A, worktree: null, agent: "codex", name: null },
        { id: "other", project: A, worktree: null, agent: "gemini", name: null },
        { id: 7, project: A, worktree: null, agent: "codex", name: null },
      ],
    };
    localStorage.setItem("chord.started", JSON.stringify(started));
    loadStarted();
    expect(conductor.started["caller-1"]?.map((entry) => entry.id)).toEqual(["ok", "other"]);

    localStorage.setItem("chord.harnesses", JSON.stringify({ [A]: "gemini" }));
    loadRemembered();
    expect(sessions.preferred).toEqual({ [A]: "gemini" });
  });

  it("says why instead of looking for agents for ever", () => {
    expect(unavailableReason()).not.toContain("Looking for");
    harnessLoad.error = "no answer";
    expect(unavailableReason()).toBe("no answer");
  });
});

describe("loading the descriptors", () => {
  it("asks again once when the first answer fails", async () => {
    let calls = 0;
    answers.harnesses = () =>
      ++calls === 1 ? Promise.reject(new Error("not ready")) : Promise.resolve(fakeIntegrated().harnesses());
    await loadHarnesses();
    expect(answers.asked).toBe(2);
    expect(HARNESSES).toEqual(["claude-code", "codex", "antigravity"]);
    expect(isHarness("codex")).toBe(true);
    expect(harnessLoad.error).toBeNull();
  });

  it("logs a second failure and the window shows it where it shows a project's", async () => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    answers.harnesses = () => Promise.reject(new Error("no such command"));
    await loadHarnesses();
    expect(answers.asked).toBe(2);
    expect(logged).toHaveBeenCalledOnce();
    expect(HARNESSES).toEqual([]);
    expect(harnessLoad.error).toContain("no such command");

    await restore();
    expect(workspace.error).toContain("no such command");
  });
});
