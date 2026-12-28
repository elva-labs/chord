import { describe, expect, it } from "vitest";
import type { IntegratedEventBody, IntegratedSnapshot } from "$lib/core";
import { Conversation } from "$lib/conversation.svelte";
import { aroundSnapshot, runOf } from "$lib/snapshotPlace";

const snapshot = (extra: Record<string, unknown> = {}): IntegratedSnapshot =>
  ({
    state: "working",
    turn: true,
    settings: { model: null, mode: null, effort: null },
    efforts: [],
    ready: null,
    requests: [],
    messages: [],
    limits: null,
    ...extra,
  }) as IntegratedSnapshot;

const text = (said: string, seq?: number) =>
  ({ type: "text", block: "b", text: said, ...(seq === undefined ? {} : { seq }) }) as unknown as IntegratedEventBody;

describe("aroundSnapshot", () => {
  it("lays the events up to the snapshot's place under it and plays the rest after it", () => {
    const heard = [text("a", 4), text("b", 5), text("c", 6), text("d", 7)];
    const placed = aroundSnapshot(heard, snapshot({ seq: 5 }));
    expect(placed.marked).toBe(true);
    expect(placed.before).toEqual([heard[0], heard[1]]);
    expect(placed.after).toEqual([heard[2], heard[3]]);
  });

  it("appends only command output after the snapshot mark", () => {
    const conversation = new Conversation();
    const at = snapshot({
      seq: 4, agentSettings: [], tasks: [], plan: null, resumedAt: null,
      commands: [{ command: "k", state: "running", text: "make", output: "abc", exitCode: null, error: null, truncated: false }],
    });
    const piece = (seq: number, delta: string) => ({ type: "commandOutput", command: "k", delta, seq } as const);
    const { before, after } = aroundSnapshot([piece(2, "a"), piece(3, "b"), piece(4, "c"), piece(5, "d")], at);
    for (const event of before) conversation.apply(event);
    conversation.restore(at, []);
    for (const event of after) conversation.apply(event);
    expect(conversation.commands.k.output).toBe("abcd");
  });

  it("puts every event before a snapshot from a core that numbers none", () => {
    const heard = [text("a"), text("b")];
    expect(aroundSnapshot(heard, snapshot())).toEqual({ before: heard, after: [], marked: false });
  });

  it("puts every event before where one of them has no number", () => {
    const heard = [text("a", 4), text("b")];
    expect(aroundSnapshot(heard, snapshot({ seq: 3 }))).toEqual({ before: heard, after: [], marked: false });
  });

  it("takes a snapshot before any event as the place before all of them", () => {
    const heard = [text("a", 1)];
    expect(aroundSnapshot(heard, snapshot({ seq: 0 })).after).toEqual(heard);
  });
});

describe("runOf", () => {
  it("is where a resumed run began, and none for one that did not resume", () => {
    expect(runOf(snapshot({ resumedAt: 40 }))).toEqual({ at: 40, since: 40 });
    expect(runOf(snapshot())).toBeNull();
  });
});
