import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Core, RunState } from "$lib/core";
import { allowRound, endRun, followRun, readRun, rereading, runs, unread, waive } from "$lib/runs.svelte";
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

describe("another round", () => {
  const SEEN = { plan: null, changes: [{ folder: A, change: "c", base: "a" }] };

  it("is asked of the core for what the window showed, and the run read again", async () => {
    const asked: unknown[] = [];
    let reads = 0;
    window.__CHORD_CORE__ = {
      runState: async () => {
        reads += 1;
        return RUN;
      },
      runAllowRound: async (...args: unknown[]) => {
        asked.push(args);
        return [];
      },
    } as unknown as Core;
    const { key, stop } = await followed();
    const before = reads;
    expect(await allowRound(key, 2, SEEN)).toEqual({ answered: false });
    expect(asked).toEqual([[A, expect.any(String), 2, SEEN]]);
    expect(reads).toBe(before + 1);
    stop();
  });

  it("answers why the core refused, having read the run again", async () => {
    let reads = 0;
    window.__CHORD_CORE__ = {
      runState: async () => {
        reads += 1;
        return RUN;
      },
      runAllowRound: async () => {
        throw new Error("The work changed since the approvals were read, so no round is allowed.");
      },
    } as unknown as Core;
    const { key, stop } = await followed();
    const before = reads;
    expect(await allowRound(key, 2, SEEN)).toEqual({ error: "The work changed since the approvals were read, so no round is allowed." });
    expect(reads).toBe(before + 1);
    stop();
  });
});

/** A promise that settles when the test says. */
function held<T>() {
  let settle!: (value: T) => void;
  let fail!: (error: Error) => void;
  const promise = new Promise<T>((done, no) => {
    settle = done;
    fail = no;
  });
  return { promise, settle, fail };
}

const SEEN = { plan: null, changes: [{ folder: A, change: "c", base: "a" }] };
const gateRun = (standing: string, waiver: unknown = null) =>
  ({
    run: { lead: "lead" },
    gates: [
      {
        gate: { id: 1, who: "Reviewer", when: "change" },
        standing,
        atLimit: standing === "waiting",
        reason: "Reviewer has not approved",
        waiver,
        folders: [{ folder: A, standing, reason: "", asks: 0, atLimit: false }],
      },
    ],
  }) as unknown as RunState;

describe("reads of one run", () => {
  it("do not pile up: one is on its way and the asks meanwhile share the one after it", async () => {
    const answers: ReturnType<typeof held<RunState | null>>[] = [];
    window.__CHORD_CORE__ = {
      runState: () => {
        const one = held<RunState | null>();
        answers.push(one);
        return one.promise;
      },
    } as unknown as Core;
    const { key, stop } = await followed();
    expect(answers).toHaveLength(1);

    const first = readRun(key);
    const second = readRun(key);
    const third = readRun(key);
    expect(answers).toHaveLength(1);
    expect(rereading.of[key]).toBe(true);

    answers[0].settle(null);
    await vi.waitFor(() => expect(answers).toHaveLength(2));
    answers[1].settle(RUN);
    await Promise.all([first, second, third]);
    expect(answers).toHaveLength(2);
    expect(runs.of[key]).toEqual(RUN);
    expect(rereading.of[key]).toBeUndefined();
    stop();
  });

  it("never let an older answer replace a newer one", async () => {
    const OLD = { run: { lead: "old" }, gates: [] } as unknown as RunState;
    const NEW = { run: { lead: "new" }, gates: [] } as unknown as RunState;
    const answers: ReturnType<typeof held<RunState | null>>[] = [];
    window.__CHORD_CORE__ = {
      runState: () => {
        const one = held<RunState | null>();
        answers.push(one);
        return one.promise;
      },
    } as unknown as Core;
    const { key, stop } = await followed();
    const next = readRun(key);
    // The newer read is not started before the older one answers, so its
    // answer is the last to land.
    expect(answers).toHaveLength(1);
    answers[0].settle(OLD);
    await vi.waitFor(() => expect(answers).toHaveLength(2));
    expect(runs.of[key]).toEqual(OLD);
    answers[1].settle(NEW);
    await next;
    expect(runs.of[key]).toEqual(NEW);
    stop();
  });

  it("start another when the one before has ended", async () => {
    let reads = 0;
    window.__CHORD_CORE__ = {
      runState: async () => {
        reads += 1;
        return RUN;
      },
    } as unknown as Core;
    const { key, stop } = await followed();
    await readRun(key);
    const before = reads;
    await readRun(key);
    expect(reads).toBe(before + 1);
    stop();
  });
});

describe("a waiver", () => {
  it("is answered when the core has recorded it, shows the gate waived, and reads the run behind", async () => {
    const read = held<RunState | null>();
    let reading = false;
    window.__CHORD_CORE__ = {
      runState: () => {
        if (!reading) return Promise.resolve(gateRun("waiting"));
        return read.promise;
      },
      runWaive: async (_project: string, _token: string, gate: number, reason: string) => ({ gate, reason, at: 7 }),
    } as unknown as Core;
    const { key, stop } = await followed();
    await readRun(key);
    expect(runs.of[key]!.gates[0].standing).toBe("waiting");

    reading = true;
    expect(await waive(key, 1, "Docs only", SEEN)).toBeNull();
    const gate = runs.of[key]!.gates[0];
    expect(gate.standing).toBe("waived");
    expect(gate.atLimit).toBe(false);
    expect(gate.waiver).toEqual({ gate: 1, reason: "Docs only", at: 7 });
    expect(gate.folders[0].standing).toBe("waived");
    expect(rereading.of[key]).toBe(true);

    // What the next read says takes its place.
    read.settle(gateRun("waived", { gate: 1, reason: "Docs only", at: 7 }));
    await vi.waitFor(() => expect(rereading.of[key]).toBeUndefined());
    expect(runs.of[key]!.gates[0].reason).toBe("Reviewer has not approved");
    stop();
  });

  it("is not undone by a read that began before it was recorded", async () => {
    const answers: ReturnType<typeof held<RunState | null>>[] = [];
    window.__CHORD_CORE__ = {
      runState: () => {
        const one = held<RunState | null>();
        answers.push(one);
        return one.promise;
      },
      runWaive: async (_project: string, _token: string, gate: number, reason: string) => ({ gate, reason, at: 7 }),
    } as unknown as Core;
    const { key, stop } = await followed();
    answers[0].settle(gateRun("waiting"));
    await vi.waitFor(() => expect(runs.of[key]).toBeDefined());
    const early = readRun(key);
    await vi.waitFor(() => expect(answers).toHaveLength(2));

    await waive(key, 1, "Docs only", SEEN);
    answers[1].settle(gateRun("waiting"));
    await vi.waitFor(() => expect(answers).toHaveLength(3));
    expect(runs.of[key]!.gates[0].standing).toBe("waived");
    answers[2].settle(gateRun("waived", { gate: 1, reason: "Docs only", at: 7 }));
    await early;
    await vi.waitFor(() => expect(rereading.of[key]).toBeUndefined());
    expect(runs.of[key]!.gates[0].standing).toBe("waived");
    stop();
  });

  it("answers a refusal without waiting on the read that follows it", async () => {
    window.__CHORD_CORE__ = {
      runState: () => new Promise<RunState | null>(() => {}),
      runWaive: async () => {
        throw new Error("The work changed since the approvals were read.");
      },
    } as unknown as Core;
    const { key, stop } = await followed();
    expect(await waive(key, 1, "Docs only", SEEN)).toBe("The work changed since the approvals were read.");
    expect(rereading.of[key]).toBe(true);
    stop();
  });

  it("answers another round and the end of a run without waiting on the read", async () => {
    window.__CHORD_CORE__ = {
      runState: () => new Promise<RunState | null>(() => {}),
      runAllowRound: async () => [],
      runEnd: async () => true,
    } as unknown as Core;
    const { key, stop } = await followed();
    runs.of[key] = gateRun("waiting");
    expect(await allowRound(key, 1, SEEN)).toEqual({ answered: false });
    expect(await endRun(key)).toBeNull();
    stop();
  });
});
