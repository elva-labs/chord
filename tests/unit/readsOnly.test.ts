import { beforeEach, describe, expect, it, vi } from "vitest";

// Reading only turned on or off by hand: kept for each session, and told to
// its agent once.

async function fresh() {
  vi.resetModules();
  return import("$lib/readsOnly.svelte");
}

beforeEach(() => localStorage.clear());

describe("reading only turned by hand", () => {
  it("is kept by the conversation, after a restart too, and follows it to a new id", async () => {
    let store = await fresh();
    expect(store.readsOnlyByHand("row-1", null)).toBeNull();
    store.turnedByHand("row-1", null, true, false);
    expect(store.readsOnlyByHand("row-1", null)).toBe(true);
    store.readsOnlyIdentified("row-1", "conv-1", null);
    store.forgetReadsOnlyRow("row-1");

    store = await fresh();
    expect(store.readsOnlyByHand("another-row", "conv-1")).toBe(true);
    expect(store.readsOnlyByHand("another-row", "conv-2")).toBeNull();
    store.readsOnlyIdentified("another-row", "conv-2", "conv-1");
    expect(store.readsOnlyByHand("third-row", "conv-2")).toBe(true);

    store.turnedByHand("another-row", "conv-2", false, false);
    store = await fresh();
    expect(store.readsOnlyByHand("another-row", "conv-2")).toBe(false);
  });

  it("is told once, and not at all when turned back before a message went", async () => {
    const store = await fresh();
    store.turnedByHand("row", null, true, false);
    expect(store.tellReadsOnly("row", null, true, null, false)?.line).toBe(true);
    expect(store.tellReadsOnly("row", null, true, null, false)).toBeNull();
    store.turnedByHand("row", null, false, false);
    store.turnedByHand("row", null, true, false);
    expect(store.tellReadsOnly("row", null, true, null, false)).toBeNull();
    store.turnedByHand("row", null, false, false);
    expect(store.tellReadsOnly("row", null, false, null, false)?.line).toBe(true);
  });

  it("is told again where the message never reached the agent, or the conversation starts anew", async () => {
    const store = await fresh();
    store.turnedByHand("row", null, true, false);
    store.tellReadsOnly("row", null, true, null, false)!.back();
    expect(store.tellReadsOnly("row", null, true, null, false)?.line).toBe(true);
    expect(store.tellReadsOnly("row", null, true, null, true)?.line).toBe(true);
  });

  it("is left to an agent's note that says it, and ends with another agent picked", async () => {
    const store = await fresh();
    // Turned while the agent's note waits, the note says it either way.
    store.turnedByHand("row", null, true, true);
    expect(store.tellReadsOnly("row", null, true, true, false)?.line).toBe(false);
    // An agent that changes files says nothing of it, so a line does.
    store.goesByAgent("row", null);
    expect(store.readsOnlyByHand("row", null)).toBeNull();
    expect(store.tellReadsOnly("row", null, false, false, false)?.line).toBe(true);
    expect(store.tellReadsOnly("row", null, false, null, false)).toBeNull();
    store.turnedByHand("other", null, false, true);
    expect(store.tellReadsOnly("other", null, false, false, false)?.line).toBe(false);
  });

  it("drops what does not read", async () => {
    localStorage.setItem("chord.readsOnly", JSON.stringify([["a", { hand: "yes", told: true }], ["b", { hand: true, told: true }], 3]));
    let store = await fresh();
    expect(store.readsOnlyByHand("row", "a")).toBeNull();
    expect(store.readsOnlyByHand("row", "b")).toBe(true);
    localStorage.setItem("chord.readsOnly", "{");
    store = await fresh();
    expect(store.readsOnlyByHand("row", "b")).toBeNull();
  });
});
