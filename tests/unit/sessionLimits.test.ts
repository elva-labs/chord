import { beforeEach, describe, expect, it } from "vitest";
import { resetGoingOn, takeStoredContinuations } from "$lib/goingOn.svelte";
import { readsOnlyNext } from "$lib/integrated.svelte";
import { modeGoesOn } from "$lib/modeFit";
import { readsOnlyByHand, resetReadsOnly, tellReadsOnly, turnedByHand } from "$lib/readsOnly.svelte";
import { agentOfRow, pickAgent, resetSessionAgents } from "$lib/sessionAgents.svelte";
import { limitRecords, limitsGoOn, takeStoredReadsOnly } from "$lib/sessionLimits";
import { keepMode, modeOf, modesKept, mostOf, resetModes, takeRunModes } from "$lib/sessionModes";
import { emptySessionStore } from "$lib/sessionStore";
import { movedForward, reopened, reset as resetSessions, sessions } from "$lib/sessions.svelte";
import { describeMadeUp } from "../madeUpHarness";

// What limits a session goes with its row to another conversation, and is
// never less than what either of the two was held by.

const A = "/work/one";
const claude = "claude-code" as const;
const agent = (title: string, readsOnly: boolean) => ({ key: title, title, readsOnly, text: "Work." });
/** Keeps how a conversation was turned, with no row left on it. */
const turned = (id: string, on: boolean) => turnedByHand(`gone-${id}`, id, on, false);
const rowOn = (id: string) => reopened(A, id, claude, null, null, null, "integrated");
const moveOn = (from: string, to: string) => {
  const row = rowOn(from);
  movedForward(row, { id: to, agent: claude, account: null });
  return row;
};

beforeEach(() => {
  localStorage.clear();
  resetSessions();
  resetGoingOn();
  resetReadsOnly();
  resetSessionAgents();
  resetModes();
  takeStoredReadsOnly(null, undefined);
});

describe("reading only as a row moves on", () => {
  it("is kept where the conversation it moves to read only, though the row may write", () => {
    turned("a", false);
    turned("b", true);
    const row = moveOn("a", "b");
    expect(readsOnlyNext(row)).toBe(true);
    expect(readsOnlyByHand("another", "b")).toBe(true);
  });

  it("is kept where the row was turned to it itself, while it was open", () => {
    turned("b", false);
    const row = rowOn("a");
    turnedByHand(row.key, "a", true, false);
    movedForward(row, { id: "b", agent: claude, account: null });
    expect(readsOnlyNext(row)).toBe(true);
    turned("d", true);
    const writes = rowOn("c");
    turnedByHand(writes.key, "c", false, false);
    movedForward(writes, { id: "d", agent: claude, account: null });
    expect(readsOnlyNext(writes)).toBe(true);
  });

  it("is kept where only the row's conversation read only, and its agent is told", () => {
    turned("a", true);
    turned("b", false);
    tellReadsOnly("gone-b", "b", false, null, false);
    const row = moveOn("a", "b");
    expect(readsOnlyNext(row)).toBe(true);
    expect(tellReadsOnly(row.key, "b", true, null, false)?.line).toBe(true);
  });

  it("goes by the agent of either", () => {
    pickAgent("x", "a", agent("Explorer", true));
    pickAgent("y", "b", agent("Developer", false));
    pickAgent("z", "c", agent("Developer", false));
    const row = moveOn("a", "b");
    expect(agentOfRow(row.key, "b")?.title).toBe("Developer");
    expect(readsOnlyNext(row)).toBe(true);
    // One the conversation says nothing of goes with the row.
    pickAgent("w", "e", agent("Explorer", true));
    expect(readsOnlyNext(moveOn("c", "e"))).toBe(true);
    pickAgent("v", "f", agent("Explorer", true));
    const kept = moveOn("f", "g");
    expect(agentOfRow(kept.key, "g")?.title).toBe("Explorer");
    expect(readsOnlyNext(kept)).toBe(true);
  });

  it("goes by what the core kept where the window knows nothing", () => {
    takeStoredReadsOnly(null, { b: true });
    turned("a", false);
    expect(readsOnlyNext(moveOn("a", "b"))).toBe(true);
    takeStoredReadsOnly(null, { c: true, d: false });
    expect(readsOnlyNext(moveOn("c", "d"))).toBe(true);
    takeStoredReadsOnly("lab", { f: true });
    expect(readsOnlyNext(moveOn("e", "f"))).toBeNull();
  });

  it("is kept where nothing says it of the conversation and one between read only", () => {
    const store = (ids: string[]) => takeStoredContinuations(null, {
      ...emptySessionStore(),
      mine: { [A]: ids },
      tokens: Object.fromEntries(ids.map((id) => [id, { token: "one", project: A }])),
      continuations: Object.fromEntries(ids.slice(1).map((id, at) => [id, { from: ids[at], back: null, took: ids[at] }])),
    });
    store(["a", "b", "c"]);
    turned("a", false);
    turned("b", true);
    expect(readsOnlyNext(moveOn("a", "c"))).toBe(true);
    // Turned off since on the row's own conversation.
    store(["d", "e", "f"]);
    turned("d", true);
    turned("e", false);
    expect(readsOnlyNext(moveOn("e", "f"))).toBe(false);
  });

  it("is not made up for an ordinary session", () => {
    expect(readsOnlyNext(moveOn("a", "b"))).toBeNull();
    turned("c", false);
    expect(readsOnlyNext(moveOn("c", "d"))).toBe(false);
  });
});

describe("the mode as a row moves on", () => {
  it("is the narrower of the two", () => {
    for (const [from, to, then] of [
      ["acceptEdits", "plan", "plan"],
      ["plan", "acceptEdits", "plan"],
      ["default", "auto", "default"],
      ["auto", "auto", "auto"],
      ["plan", null, "plan"],
      ["default", null, "default"],
      [null, "auto", "auto"],
    ] as const)
      expect(modeGoesOn(claude, from, claude, to), `${from} to ${to}`).toEqual({ mode: then, readsOnly: false });
  });

  it("is how far the agent may go where that of the other is not known", () => {
    expect(modeGoesOn(claude, "auto", claude, null)).toEqual({ mode: null, readsOnly: false, most: "auto" });
    expect(modeGoesOn(claude, "acceptEdits", "codex", null)).toEqual({ mode: null, readsOnly: false, most: "read-only" });
    keepMode("a", "acceptEdits", true);
    moveOn("a", "b");
    expect([modeOf("b"), mostOf("b")]).toEqual([null, "acceptEdits"]);
    // It goes on with the row, after a restart too, and never widens.
    resetModes();
    moveOn("b", "c");
    keepMode("d", "auto", true);
    moveOn("d", "c");
    expect(mostOf("c")).toBe("acceptEdits");
    expect(limitRecords()).toMatchObject({ b: { most: "acceptEdits" } });
    // A run says its own.
    keepMode("c", "acceptEdits", true);
    expect([modeOf("c"), mostOf("c")]).toEqual(["acceptEdits", null]);
  });

  it("is fitted to another harness, and reads only where that has none as narrow", () => {
    expect(modeGoesOn(claude, "plan", "codex", "full-access")).toEqual({ mode: "read-only", readsOnly: true });
    expect(modeGoesOn(claude, "default", "codex", "full-access")).toEqual({ mode: "read-only", readsOnly: false });
    expect(modeGoesOn("codex", "read-only", claude, null)).toEqual({ mode: "default", readsOnly: false });
  });

  it("is a policy where Chord judges for the harness", () => {
    describeMadeUp("judged", {}, { conversationPolicies: [
      { id: "plan", label: "Plan", description: "", standing: 0 },
      { id: "askFirst", label: "Ask first", description: "", standing: 1 },
      { id: "auto", label: "Auto", description: "", standing: 4 },
    ] });
    expect(modeGoesOn(claude, "default", "judged", null)).toEqual({ mode: "askFirst", readsOnly: false });
    expect(modeGoesOn(claude, "plan", "judged", null)).toEqual({ mode: "plan", readsOnly: false });
    expect(modeGoesOn("judged", "auto", "judged", null)).toEqual({ mode: "auto", readsOnly: false });
    expect(modeGoesOn("judged", "askFirst", claude, "auto")).toEqual({ mode: "default", readsOnly: false });
  });

  it("is kept for the conversation the row moves to", () => {
    keepMode("a", "plan", true);
    keepMode("b", "auto", true);
    moveOn("a", "b");
    expect(modeOf("b")).toBe("plan");
    keepMode("c", "plan", true);
    const row = rowOn("c");
    movedForward(row, { id: "d", agent: "codex", account: "Work" });
    expect(modeOf("d")).toBe("read-only");
    expect(readsOnlyNext(row)).toBe(true);
    expect(row.account).toBe("Work");
  });
});

it("a row goes on leading the team its session leads", () => {
  sessions.tokens.b = { token: "one", project: A, team: "Build" };
  const row = rowOn("a");
  row.token = "one";
  movedForward(row, { id: "b", agent: claude, account: null });
  expect(row.team).toBe("Build");
});

it("the core is told what limits each conversation", () => {
  turned("a", true);
  pickAgent("x", "b", agent("Developer", false));
  keepMode("b", "auto", true);
  keepMode("c", "plan", true);
  expect(limitRecords()).toEqual({ a: { readsOnly: true }, b: { readsOnly: false, mode: "auto" }, c: { mode: "plan" } });
});

it("a precaution of a run the row takes up counts for nothing, and what is known does", () => {
  const move = (from: string, to: string) =>
    limitsGoOn({ key: null, project: A, from: { id: from, agent: claude }, to: { id: to, agent: claude }, running: null });
  move("a", "b");
  expect(readsOnlyByHand("r", "b")).toBeNull();
  turned("c", true);
  move("c", "d");
  expect(readsOnlyByHand("r", "d")).toBe(true);
  takeStoredReadsOnly(null, { f: true });
  move("e", "f");
  expect(readsOnlyByHand("r", "f")).toBe(true);
});

it("limitsGoOn keeps what a run the row takes up reads", () => {
  const move = (from: string, to: string, running: boolean) =>
    limitsGoOn({ key: "r", project: A, from: { id: from, agent: claude }, to: { id: to, agent: claude }, running });
  move("a", "b", true);
  expect(readsOnlyByHand("r", "b")).toBe(true);
  // Its agent was told in that run.
  expect(tellReadsOnly("r", "b", true, null, false)).toBeNull();
});

it("keeps the window's choices ahead of a large first batch of unknown conversations", () => {
  const own = Array.from({ length: 20 }, (_, i) => `mine-${i}`);
  for (const id of own) keepMode(id, "plan", true);
  const run = { harness: claude, mode: "bypassPermissions", window: null, most: null };
  const incoming = Object.fromEntries(Array.from({ length: 600 }, (_, i) => [`other-${i}`, run]));
  takeRunModes(incoming, undefined);
  resetModes();
  expect([...modesKept()]).toHaveLength(500);
  for (const id of own) expect(modeOf(id)).toBe("plan");
  expect(modeOf("other-599")).toBe("bypassPermissions");
});
