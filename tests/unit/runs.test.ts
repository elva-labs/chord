import { beforeEach, describe, expect, it } from "vitest";
import type { Core, RunState } from "$lib/core";
import { followRun, readRun, runs, unread } from "$lib/runs.svelte";
import { create, reset as resetSessions } from "$lib/sessions.svelte";

// A run the core cannot read keeps why, for the window to say, and keeps
// what was read of it before.

const A = "/home/ada/dev/one";

let answer: () => Promise<RunState | null>;

const RUN = { run: { lead: "lead" }, gates: [] } as unknown as RunState;

beforeEach(() => {
  resetSessions();
  answer = async () => null;
  window.__CHORD_CORE__ = { runState: () => answer() } as unknown as Core;
});

async function followed(): Promise<{ key: string; stop: () => void }> {
  const key = create(A, null, "claude-code", null, null, null, null, undefined, "integrated").key;
  const stop = followRun(key);
  await Promise.resolve();
  await Promise.resolve();
  return { key, stop };
}

describe("reading a session's run", () => {
  it("keeps why the core could not read it, and drops it once a read succeeds", async () => {
    answer = async () => {
      throw new Error("no such column: w.run_at");
    };
    const { key, stop } = await followed();
    await readRun(key);
    expect(unread.of[key]).toBe("no such column: w.run_at");
    expect(key in runs.of).toBe(false);

    answer = async () => RUN;
    await readRun(key);
    expect(unread.of[key]).toBeUndefined();
    expect(runs.of[key]).toEqual(RUN);
    stop();
  });

  it("keeps the run read before when a later read fails", async () => {
    answer = async () => RUN;
    const { key, stop } = await followed();
    await readRun(key);
    answer = async () => {
      throw "the store is locked";
    };
    await readRun(key);
    expect(runs.of[key]).toEqual(RUN);
    expect(unread.of[key]).toBe("the store is locked");
    stop();
    expect(key in unread.of).toBe(false);
  });
});
