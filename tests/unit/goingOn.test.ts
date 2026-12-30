import { keepRun, resetModels } from "$lib/sessionModels";
import { onContinuationWrite } from "$lib/continuationStore";
import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { GoingOn, GoingOnOptions } from "$lib/core";
import type { Session } from "$lib/sessions.svelte";

let answer: GoingOn = { context: null, idle: null, goesOn: false, briefing: null };
/** Answers by conversation id, ahead of `answer`. */
const answers: Record<string, GoingOn> = {};
const asked: GoingOnOptions[] = [];
/** The conversations whose judgement fails. */
const failing = new Set<string>();
/** What the session keeps of its notes. */
let notes = { brief: true, standing: 1, open: 0, page: null };
/** The answer to a judging with `always`, ahead of the others, where set. */
let always: GoingOn | null = null;

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    async notesKept() {
      return notes;
    },
    async goingOn(options: GoingOnOptions) {
      asked.push(options);
      if (failing.has(options.session)) throw new Error("core restarted");
      if ((options as { always?: boolean }).always === true && always !== null) return always;
      return answers[options.session] ?? answer;
    },
  }),
}));
/** The accounts the window adopted. */
const adopted = new Set<string>();
vi.mock("$lib/accounts.svelte", async (importOriginal) => ({
  ...await importOriginal<typeof import("$lib/accounts.svelte")>(),
  dirFor: () => undefined,
  known: (account: string | null) => account === null || adopted.has(account),
}));

const {
  askWhole,
  forgetWent,
  briefingBack,
  briefingGone,
  briefingKept,
  going,
  briefingFor,
  identified,
  leftBy,
  lineage,
  lineageOf,
  lostAt,
  neverAnswered,
  onWentOn,
  pendingBriefingFrom,
  rejoinedRun,
  replacedBy,
  resetGoingOn,
  spoke,
  takeUp,
  takeStoredContinuations,
  takeListedTranscripts,
  goOnAtFigure,
  goOnFromElsewhere,
  tokensText,
  wentOn,
  wentOnFrom,
  wentOnTo,
  wholeLineageOf,
  wholeOf,
} = await import("$lib/goingOn.svelte");

function row(fields: Partial<Session> = {}): Session {
  return {
    key: "row-1",
    agent: "claude-code",
    project: "/p",
    startIn: null,
    account: null,
    token: "token-1",
    resumedFrom: "old-id",
    ...fields,
  } as Session;
}

const COLD: GoingOn = { context: 967_000, idle: 10_800, goesOn: true, briefing: "BRIEFING" };

beforeEach(() => {
  resetGoingOn();
  onContinuationWrite(() => {});
  localStorage.clear();
  asked.length = 0;
  failing.clear();
  adopted.clear();
  for (const id of Object.keys(answers)) delete answers[id];
  answer = { context: 40_000, idle: 60, goesOn: false, briefing: null };
  notes = { brief: true, standing: 1, open: 0, page: null };
  always = null;
  onWentOn(null);
});

describe("moving to another login", () => {
  it("uses the briefing on the first run even while the old login is warm", async () => {
    const session = row({ switchFromNotes: true });
    always = { ...COLD, idle: 0, context: 100_000 };
    expect(await takeUp(session)).toBeNull();
    expect(session.switchFromNotes).toBeUndefined();
    expect(wentOn(session.key)).toMatchObject({ from: "old-id", briefing: "BRIEFING" });
    identified(session.key, "new-id");
    expect(lineageOf("new-id")).toEqual(["old-id", "new-id"]);
  });

  it("takes the arrival whole when notes are turned off before starting", async () => {
    const { switches } = await import("$lib/switches.svelte");
    const session = row({ switchFromNotes: true });
    switches.notes = false;
    try {
      expect(await takeUp(session)).toBe("old-id");
      expect(wentOn(session.key)).toBeNull();
      expect(session.switchFromNotes).toBeUndefined();
    } finally {
      switches.notes = true;
    }
  });

  it("retains a pending switch when its briefing cannot be read", async () => {
    const session = row({ switchFromNotes: true });
    failing.add("old-id");
    await expect(takeUp(session)).rejects.toThrow();
    expect(session.switchFromNotes).toBe(true);
    failing.clear();
    always = COLD;
    expect(await takeUp(session)).toBeNull();
  });

  it("resumes whole when the receiver chose the whole conversation", async () => {
    const session = row({ switchFromNotes: false });
    expect(await takeUp(session)).toBe("old-id");
    expect(wentOn(session.key)).toBeNull();
    expect(session.switchFromNotes).toBeUndefined();
  });
});

describe("core lineage", () => {
  it("keeps more than 500 links in memory while bounding only the legacy copy", async () => {
    for (let i = 0; i < 700; i++) going.lineage[`new-${i}`] = `old-${i}`;
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    expect(Object.keys(lineage())).toHaveLength(701);
    expect(Object.keys(JSON.parse(localStorage.getItem("chord.wentOn")!))).toHaveLength(500);
  });

  it("imports the legacy record once and sends explicit changes for going back and undo", () => {
    localStorage.setItem("chord.wentOn", JSON.stringify({ new: "old" }));
    const writes: unknown[] = [];
    onContinuationWrite((_project, change) => writes.push(change));
    const snapshot = { mine: { "/p": ["old", "new"] }, names: {}, ownNames: [], placeholderNames: [], tokens: {}, continuations: {} };
    takeStoredContinuations(null, snapshot);
    expect(lineageOf("new", "/p")).toEqual(["old", "new"]);
    takeStoredContinuations(null, snapshot);
    expect(lineageOf("new", "/p")).toEqual(["old", "new"]);
    expect(writes).toEqual([{ op: "continuation", id: "new", from: "old", back: null, took: null, legacy: true }]);
    expect(localStorage.getItem("chord.wentOn")).not.toBeNull();
    replacedBy("row-1", "new", "replacement");
    expect(writes).toContainEqual({ op: "continuation", id: "new", from: null, back: null, took: null, also: { replacement: { from: "old", back: "new", took: "new" } } });
    replacedBy("row-1", "replacement", "new");
    expect(lineageOf("new")).toEqual(["old", "new"]);
  });

  it("persists a live conversation going on at its compaction figure before its membership snapshot arrives", () => {
    const writes: unknown[] = [];
    onContinuationWrite((project, change) => writes.push({ project, change }));
    takeStoredContinuations(null, { mine: {}, names: {}, ownNames: [], placeholderNames: [], tokens: {}, continuations: {} });
    goOnAtFigure(row({ resumedFrom: null }), "live-id", COLD);
    identified("row-1", "fresh-id");
    expect(writes).toEqual([{ project: "/p", change: { op: "continuation", id: "fresh-id", from: "live-id", back: null, took: "live-id" } }]);
  });

  it("writes a source link when a notes-only conversation from another machine starts locally", async () => {
    const writes: unknown[] = [];
    onContinuationWrite((_project, change) => writes.push(change));
    takeStoredContinuations(null, { mine: {}, names: {}, ownNames: [], placeholderNames: [], tokens: {}, continuations: {} });
    const session = row({ resumedFrom: null });
    goOnFromElsewhere(session, "source-on-other-machine", "SOURCE BRIEFING");
    expect(await takeUp(session)).toBeNull();
    identified(session.key, "fresh-local-id");
    expect(writes).toEqual([{ op: "continuation", id: "fresh-local-id", from: "source-on-other-machine", back: null, took: "source-on-other-machine" }]);
    expect(briefingFor(session.key)).toBeNull();
    replacedBy(session.key, "fresh-local-id", "back-id");
    expect(wentOn(session.key)?.briefing).toBe("SOURCE BRIEFING");
    replacedBy(session.key, "back-id", "fresh-local-id");
    expect(briefingFor(session.key)).toBeNull();
  });

  it("routes a continuation on another machine to that machine's store", async () => {
    const writes: { project: string; change: unknown }[] = [];
    onContinuationWrite((project, change) => writes.push({ project, change }));
    const project = "chord://lab/p";
    takeStoredContinuations("chord://lab", { mine: { [project]: ["old-id"] }, names: {}, ownNames: [], placeholderNames: [], tokens: {}, continuations: {} });
    answer = COLD;
    await takeUp(row({ project }));
    identified("row-1", "fresh-id");
    expect(writes).toEqual([{ project, change: { op: "continuation", id: "fresh-id", from: "old-id", back: null, took: "old-id" } }]);
  });

  it("keeps the window fallback for an older daemon without sending an unknown op", async () => {
    const writes: unknown[] = [];
    onContinuationWrite((_project, change) => writes.push(change));
    takeStoredContinuations(null, { mine: {}, names: {}, ownNames: [], placeholderNames: [], tokens: {} });
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    expect(writes).toEqual([]);
    expect(JSON.parse(localStorage.getItem("chord.wentOn")!)["new-id"]).toBe("old-id");
  });

  it("restores ancestry and undo state from another window without its localStorage", () => {
    takeStoredContinuations(null, { mine: { "/p": ["old", "new"] }, names: {}, ownNames: [], placeholderNames: [], tokens: {},
      continuations: { new: { from: "old", back: null, took: "old" } } });
    expect(lineageOf("new")).toEqual(["old", "new"]);
    takeStoredContinuations(null, { mine: { "/p": ["old", "new"] }, names: {}, ownNames: [], placeholderNames: [], tokens: {},
      continuations: { new: { from: null, back: null, took: "old" }, old: { from: null, back: "new", took: "new" } } });
  });
});

it("respects a chosen default after restart even when the transcript names a model", async () => {
  keepRun("own", "claude-code", null, null);
  resetModels();
  answer = { ...COLD, model: "claude-opus" };
  const session = row({ resumedFrom: "own", model: null, workflow: null, profile: null });
  await takeUp(session);
  expect(session.model).toBeNull();
});

it("takes a missing model from the transcript without overriding a choice", async () => {
  answer = { ...COLD, model: "claude-opus" };
  for (const model of [null, "chosen"]) {
    const session = row({ model, workflow: null, profile: null });
    expect(await takeUp(session)).toBeNull();
    expect(session.model).toBe(model ?? "claude-opus");
  }
});

describe("a started conversation taken up at its figure", () => {
  const WARM: GoingOn = { context: 310_000, idle: 60, goesOn: false, briefing: null };

  it("goes on from its notes however warm once its context has reached the figure", async () => {
    answer = WARM;
    // Asked again with always, the core writes the briefing.
    always = { ...WARM, goesOn: true, briefing: "BRIEFING" };
    expect(await takeUp(row(), { figure: 300_000 })).toBeNull();
    expect(asked.map((options) => (options as { always?: boolean }).always === true)).toEqual([false, true]);
    expect(wentOn("row-1")).toMatchObject({ from: "old-id", briefing: "BRIEFING" });
  });

  it("resumes whole one below the figure, or whose session keeps no notes", async () => {
    answer = { ...WARM, context: 290_000 };
    expect(await takeUp(row(), { figure: 300_000 })).toBe("old-id");
    expect(asked).toHaveLength(1);
    answer = WARM;
    always = { ...WARM, goesOn: true, briefing: "BRIEFING" };
    notes = { brief: false, standing: 0, open: 0, page: null };
    expect(await takeUp(row(), { figure: 300_000 })).toBe("old-id");
    expect(wentOn("row-1")).toBeNull();
  });
});

describe("a briefing on its way", () => {
  it("is kept by the fresh run's id until the message carrying it has gone, and taken up again after a reload", async () => {
    answer = COLD;
    expect(await takeUp(row())).toBeNull();
    expect(briefingFor("row-1", true, true)).toBe("BRIEFING");
    identified("row-1", "fresh-id");
    const stored = () => JSON.parse(localStorage.getItem("chord.briefings") ?? "{}");
    expect(stored()).toMatchObject({ "fresh-id": { from: "old-id", briefing: "BRIEFING", spoken: true } });
    // A reload: the run is taken up again under the fresh id.
    delete going.runs["row-1"];
    briefingKept("row-1", "fresh-id");
    expect(wentOn("row-1")).toMatchObject({ briefing: "BRIEFING", id: "fresh-id" });
    expect(briefingFor("row-1", true, true)).toBe("BRIEFING");
    briefingGone("row-1", "BRIEFING");
    expect(stored()).toEqual({});
    expect(wentOn("row-1")?.sending).toBeUndefined();
  });
});

describe("taking a conversation up again", () => {
  it("resumes a warm or small one whole, and starts a cold and large one fresh from its briefing, once", async () => {
    expect(await takeUp(row())).toBe("old-id");
    expect(wentOn("row-1")).toBeNull();
    expect(asked[0]).toMatchObject({ agent: "claude-code", project: "/p", session: "old-id", token: "token-1" });

    answer = COLD;
    expect(await takeUp(row())).toBeNull();
    expect(wentOn("row-1")).toEqual({ from: "old-id", context: 967_000, briefing: "BRIEFING", spoken: false });
    expect(briefingFor("row-1")).toBe("BRIEFING");
    expect(briefingFor("row-1")).toBeNull();
    // A first message that never reached the agent takes it back.
    briefingBack("row-1", "BRIEFING");
    expect(briefingFor("row-1")).toBe("BRIEFING");
  });

  it("asks for the notes whatever the size and rest for a conversation that goes on by itself, the user's ask for the whole left for later", async () => {
    // Small and warm as the core judges it, it is still briefed.
    answer = { context: 40_000, idle: 60, goesOn: true, briefing: "BRIEFING" };
    askWhole("row-1");
    expect(await takeUp(row(), { always: true })).toBeNull();
    expect(asked[0]).toMatchObject({ session: "old-id", always: true });
    expect(briefingFor("row-1")).toBe("BRIEFING");
    // Where the core writes no briefing, the id comes back and nothing went on.
    answer = { context: null, idle: null, goesOn: false, briefing: null };
    expect(await takeUp(row({ key: "row-2" }), { always: true })).toBe("old-id");
    expect(wentOn("row-2")).toBeNull();
    // Asked without it, nothing of it is sent.
    await takeUp(row({ key: "row-3" }));
    expect(asked.at(-1)).not.toHaveProperty("always");
  });

  it("judges a Codex conversation as a Claude Code one, from the notes after a limit too", async () => {
    answer = COLD;
    expect(await takeUp(row({ agent: "codex" }))).toBeNull();
    expect(asked[0]).toMatchObject({ agent: "codex", session: "old-id", token: "token-1" });
    expect(briefingFor("row-1")).toBe("BRIEFING");
    expect(await takeUp(row({ agent: "codex" }), { always: true })).toBeNull();
    expect(asked[1]).toMatchObject({ agent: "codex", always: true });
    askWhole("row-1");
    expect(await takeUp(row({ agent: "codex" }))).toBe("old-id");
    expect(asked).toHaveLength(2);
  });

  it("asks nothing for a new conversation, and resumes whole once the user asks", async () => {
    answer = COLD;
    expect(await takeUp(row({ resumedFrom: null }))).toBeNull();
    expect(asked).toHaveLength(0);
    askWhole("row-1");
    expect(await takeUp(row())).toBe("old-id");
    expect(asked).toHaveLength(0);
    // Only the next start: the one after is judged again.
    expect(await takeUp(row())).toBeNull();
  });

  it("keeps the fresh conversation as going on from the old one, for its messages and its old id", async () => {
    const moved: [string, string][] = [];
    onWentOn((from, to) => moved.push([from, to]));
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    expect(moved).toEqual([["old-id", "new-id"]]);
    expect(lineageOf("new-id")).toEqual(["old-id", "new-id"]);
    expect(JSON.parse(localStorage.getItem("chord.wentOn") ?? "{}")).toEqual({ "new-id": "old-id" });
    // Again, from the fresh one, once it was briefed.
    briefingFor("row-1");
    await takeUp(row({ resumedFrom: "new-id" }));
    identified("row-1", "newer-id");
    expect(lineageOf("newer-id")).toEqual(["old-id", "new-id", "newer-id"]);
    expect(wentOnFrom("old-id")).toBe("newer-id");
    expect(wentOnFrom("old-i")).toBe("newer-id");
    expect(wentOnFrom("other")).toBeNull();
  });

  it("goes on with the newest stored conversation of the chain where nothing is stored under the id, without losing that id’s ancestry", async () => {
    const moved: [string, string][] = [];
    onWentOn((from, to) => moved.push([from, to]));
    // old-id went on as new-id, never spoken to, so nothing is stored
    // under new-id, which the row kept.
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    moved.length = 0;
    answers["new-id"] = { context: null, idle: null, goesOn: false, briefing: "NOTES ALONE", missing: true };
    answer = { context: 40_000, idle: 60, goesOn: false, briefing: null };
    expect(await takeUp(row({ resumedFrom: "new-id" }))).toBe("old-id");
    expect(asked.map((one) => one.session).slice(-2)).toEqual(["new-id", "old-id"]);
    expect(wentOn("row-1")).toBeNull();
    expect(lostAt("row-1")).toEqual({ id: "new-id", to: "old-id", earlier: true, notes: false });
    expect(lostAt("row-1")).toBeNull();
    expect(lineage()).toEqual({ "new-id": "old-id" });
    expect(moved).toEqual([["new-id", "old-id"]]);
    // Cold and large, the stored one goes on from its notes as its own would.
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    briefingFor("row-1");
    expect(await takeUp(row({ resumedFrom: "new-id" }))).toBeNull();
    expect(wentOn("row-1")).toMatchObject({ from: "old-id", briefing: "BRIEFING" });
    identified("row-1", "newer-id");
    expect(lineage()).toEqual({ "new-id": "old-id", "newer-id": "old-id" });
    expect(wentOnFrom("old-id")).toBe("newer-id");
  });

  it("redirects to the continuation made after restarting a fallback until the missing successor returns", async () => {
    answer = COLD;
    await takeUp(row());
    identified("row-1", "missing");
    answers.missing = { context: null, idle: null, goesOn: false, briefing: null, missing: true };
    answer = WARM;
    expect(await takeUp(row({ resumedFrom: "missing" }))).toBe("old-id");

    resetGoingOn();
    answer = COLD;
    await takeUp(row());
    identified("row-1", "current");
    expect(wentOnFrom("old-id")).toBe("current");
    expect(lineageOf("missing")).toEqual(["old-id", "missing"]);

    takeListedTranscripts("/p", ["missing"]);
    resetGoingOn();
    expect(wentOnTo("old-id").sort()).toEqual(["current", "missing"]);
  });

  it("goes on fresh from the notes alone where nothing of the chain is stored, and keeps the chain", async () => {
    const moved: [string, string][] = [];
    onWentOn((from, to) => moved.push([from, to]));
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    moved.length = 0;
    const nothing = { context: null, idle: null, goesOn: false, briefing: "NOTES ALONE", missing: true };
    answers["new-id"] = nothing;
    answers["old-id"] = { ...nothing, briefing: null };
    expect(await takeUp(row({ resumedFrom: "new-id" }))).toBeNull();
    expect(wentOn("row-1")).toEqual({ from: "new-id", context: null, briefing: "NOTES ALONE", spoken: false, lost: true });
    expect(lostAt("row-1")).toEqual({ id: "new-id", to: null, earlier: true, notes: true });
    // Nothing whole is there to resume.
    expect(wholeOf({ key: "row-1" })).toBeNull();
    expect(lineage()).toEqual({ "new-id": "old-id" });
    identified("row-1", "fresh-id");
    expect(lineageOf("fresh-id")).toEqual(["old-id", "new-id", "fresh-id"]);
    expect(moved).toEqual([["new-id", "fresh-id"]]);
  });

  it("keeps ancestry when transcript lookup says missing but the earlier conversation is listed", async () => {
    going.lineage["new-id"] = "old-id";
    takeStoredContinuations(null, { mine: { "/p": ["old-id", "new-id"] }, names: {}, ownNames: [], placeholderNames: [], tokens: {} });
    const nothing = { context: null, idle: null, goesOn: false, briefing: "NOTES", missing: true };
    answers["new-id"] = nothing;
    answers["old-id"] = nothing;
    await takeUp(row({ resumedFrom: "new-id" }));
    expect(lineage()["new-id"]).toBe("old-id");
    identified("row-1", "fresh-id");
    expect(lineage()["fresh-id"]).toBe("new-id");
  });

  it("does not erase a stored link when a limit resume falls back to a readable ancestor", async () => {
    const writes: unknown[] = [];
    onContinuationWrite((_, change) => writes.push(change));
    takeStoredContinuations(null, {
      mine: { "/p": ["old-id", "new-id"] }, names: {}, ownNames: [], placeholderNames: [], tokens: {},
      continuations: { "new-id": { from: "old-id", back: null, took: "old-id" } },
    });
    answers["new-id"] = { context: null, idle: null, goesOn: false, briefing: null, missing: true };
    answers["old-id"] = WARM;
    expect(await takeUp(row({ resumedFrom: "new-id" }), { always: true })).toBe("old-id");
    expect(lineageOf("new-id", "/p")).toEqual(["old-id", "new-id"]);
    expect(wentOnFrom("old-id")).toBeNull();
    takeListedTranscripts("/p", ["old-id", "new-id"]);
    expect(wentOnFrom("old-id")).toBe("new-id");
    expect(writes).toEqual([]);
  });

  it("walks a chain of several ids that hold nothing back to the stored one", async () => {
    going.lineage["c"] = "b";
    going.lineage["b"] = "a";
    going.lineage["a"] = "stored";
    const nothing = { context: null, idle: null, goesOn: false, briefing: null, missing: true };
    answers["c"] = nothing;
    answers["b"] = nothing;
    answers["a"] = nothing;
    expect(await takeUp(row({ resumedFrom: "c" }))).toBe("stored");
    expect(asked.map((one) => one.session)).toEqual(["c", "b", "a", "stored"]);
    expect(lineageOf("c")).toEqual(["stored", "a", "b", "c"]);
    expect(lostAt("row-1")).toEqual({ id: "c", to: "stored", earlier: true, notes: false });
  });

  it("resumes whole an earlier conversation whose judgement fails in the walk", async () => {
    const moved: [string, string][] = [];
    onWentOn((from, to) => moved.push([from, to]));
    going.lineage["new-id"] = "old-id";
    answers["new-id"] = { context: null, idle: null, goesOn: false, briefing: "NOTES ALONE", missing: true };
    failing.add("old-id");
    expect(await takeUp(row({ resumedFrom: "new-id" }))).toBe("old-id");
    expect(wentOn("row-1")).toBeNull();
    expect(lineage()).toEqual({ "new-id": "old-id" });
    expect(moved).toEqual([["new-id", "old-id"]]);
    expect(lostAt("row-1")).toEqual({ id: "new-id", to: "old-id", earlier: true, notes: false });
  });

  it("starts a row fresh whose only id holds nothing, and says so only where there are notes", async () => {
    const moved: [string, string][] = [];
    onWentOn((from, to) => moved.push([from, to]));
    const nothing = { context: null, idle: null, goesOn: false, briefing: null, missing: true };
    answers["lonely"] = nothing;
    // A brand-new row closed before its first message, brought back after
    // a restart, lost nothing: it starts fresh and says nothing.
    expect(await takeUp(row({ resumedFrom: "lonely" }))).toBeNull();
    expect(wentOn("row-1")).toBeNull();
    expect(lostAt("row-1")).toBeNull();
    expect(lineage()).toEqual({});
    // With notes, it goes on from them and says so, and the dead id stays
    // out of the chain with nothing kept under it moved.
    answers["lonely"] = { ...nothing, briefing: "NOTES ALONE" };
    expect(await takeUp(row({ resumedFrom: "lonely" }))).toBeNull();
    expect(wentOn("row-1")).toMatchObject({ from: "lonely", briefing: "NOTES ALONE", lost: true, alone: true });
    expect(wholeOf({ key: "row-1" })).toBeNull();
    expect(lostAt("row-1")).toEqual({ id: "lonely", to: null, earlier: false, notes: true });
    identified("row-1", "fresh-id");
    expect(lineage()).toEqual({});
    expect(moved).toEqual([]);
  });

  it("never takes a running row's id as holding nothing", async () => {
    const moved: [string, string][] = [];
    onWentOn((from, to) => moved.push([from, to]));
    going.lineage["new-id"] = "old-id";
    answers["new-id"] = { context: null, idle: null, goesOn: false, briefing: "NOTES ALONE", missing: true };
    for (const how of [{ running: true }, { running: true, always: true }]) {
      expect(await takeUp(row({ resumedFrom: "new-id" }), how)).toBe("new-id");
      expect(asked.map((one) => one.session)).not.toContain("old-id");
      expect(wentOn("row-1")).toBeNull();
      expect(lostAt("row-1")).toBeNull();
      expect(lineage()).toEqual({ "new-id": "old-id" });
      expect(moved).toEqual([]);
    }
  });

  it("resumes whole a missing id of a row under an account the window does not know", async () => {
    const moved: [string, string][] = [];
    onWentOn((from, to) => moved.push([from, to]));
    going.lineage["new-id"] = "old-id";
    answers["new-id"] = { context: null, idle: null, goesOn: false, briefing: "NOTES ALONE", missing: true };
    expect(await takeUp(row({ resumedFrom: "new-id", account: "Work" }))).toBe("new-id");
    expect(asked.map((one) => one.session)).not.toContain("old-id");
    expect(wentOn("row-1")).toBeNull();
    expect(lostAt("row-1")).toBeNull();
    expect(lineage()).toEqual({ "new-id": "old-id" });
    expect(moved).toEqual([]);
    // Once adopted, the account's answer is acted on.
    adopted.add("Work");
    answers["old-id"] = { context: 40_000, idle: 60, goesOn: false, briefing: null };
    expect(await takeUp(row({ resumedFrom: "new-id", account: "Work" }))).toBe("old-id");
    expect(lostAt("row-1")).toMatchObject({ id: "new-id", to: "old-id" });
  });

  it("never loses an earlier conversation under an account the window does not know", async () => {
    going.lineage["new-id"] = "old-id";
    neverAnswered("row-1", "new-id");
    const nothing = { context: null, idle: null, goesOn: false, briefing: null, missing: true };
    answers["new-id"] = nothing;
    answers["old-id"] = nothing;
    expect(await takeUp(row({ resumedFrom: "new-id", account: "Work" }))).toBe("old-id");
    // Once adopted, the account's answer is acted on, and said.
    going.lineage["new-id"] = "old-id";
    adopted.add("Work");
    expect(await takeUp(row({ resumedFrom: "new-id", account: "Work" }))).toBeNull();
    expect(lostAt("row-1")).toMatchObject({ id: "new-id", to: null, earlier: true });
  });

  describe("after several runs of one token were never answered", () => {
    const joined = (ids: string[]) =>
      takeStoredContinuations(null, { mine: { "/p": ids }, names: {}, ownNames: [], placeholderNames: [], tokens: Object.fromEntries(ids.map((id) => [id, { token: "token-1", project: "/p" }])), continuations: {} });

    it("starts fresh, without a word, where the core cannot say they hold nothing", async () => {
      joined(["first", "second"]);
      expect(lineageOf("second", "/p")).toEqual(["first", "second"]);
      neverAnswered("row-1", "first");
      neverAnswered("row-1", "second");
      expect(await takeUp(row({ resumedFrom: "second" }))).toBeNull();
      expect(asked.map((one) => one.session)).not.toContain("first");
      expect(lostAt("row-1")).toBeNull();
    });

    it("goes on, without a word, with the answered one before them", async () => {
      joined(["answered", "first", "second"]);
      neverAnswered("row-1", "first");
      neverAnswered("row-1", "second");
      expect(await takeUp(row({ resumedFrom: "second" }))).toBe("answered");
      expect(lostAt("row-1")).toBeNull();
    });

    it("says so where an answered one before them is gone", async () => {
      joined(["answered", "first", "second"]);
      neverAnswered("row-1", "first");
      neverAnswered("row-1", "second");
      answers.answered = { context: null, idle: null, goesOn: false, briefing: null, missing: true };
      expect(await takeUp(row({ resumedFrom: "second" }))).toBeNull();
      expect(lostAt("row-1")).toMatchObject({ id: "second", to: null, earlier: true });
    });

    it("passes over none for a row whose own runs did not leave them", async () => {
      joined(["first", "second"]);
      neverAnswered("row-2", "first");
      neverAnswered("row-1", "second");
      expect(await takeUp(row({ resumedFrom: "second" }))).toBe("first");
    });
  });

  it("takes a core that does not say what is missing as finding it", async () => {
    expect(await takeUp(row())).toBe("old-id");
    expect(lostAt("row-1")).toBeNull();
  });

  it("offers to resume whole only until anything is said to the fresh run", async () => {
    answer = COLD;
    await takeUp(row());
    expect(wholeOf({ key: "row-1" })).toMatchObject({ from: "old-id", context: 967_000 });
    // The first message takes the briefing, and with it the choice.
    expect(briefingFor("row-1")).toBe("BRIEFING");
    expect(wholeOf({ key: "row-1" })).toBeNull();
    // One that never reached the agent gives it back.
    briefingBack("row-1", "BRIEFING");
    expect(wholeOf({ key: "row-1" })).not.toBeNull();
    // A terminal row's briefing goes as its first prompt with nothing
    // said; a line typed after it is.
    await takeUp(row());
    expect(briefingFor("row-1", false)).toBe("BRIEFING");
    expect(wholeOf({ key: "row-1" })).not.toBeNull();
    spoke("row-1");
    expect(wholeOf({ key: "row-1" })).toBeNull();
    // After a restart, with no run that went on in this window, there is
    // nothing to offer.
    resetGoingOn();
    identified("row-1", "new-id");
    expect(wholeOf({ key: "row-1" })).toBeNull();
  });

  it("leaves the old conversation off the list from the moment the row goes on, before its new id", async () => {
    expect(leftBy(["row-1"]).size).toBe(0);
    answer = COLD;
    await takeUp(row());
    expect([...leftBy(["row-1", "row-2"])]).toEqual(["old-id"]);
    // A closed row no longer holds it.
    expect(leftBy(["row-2"]).size).toBe(0);
  });

  it("keeps offering an id that held nothing while the fresh run that dropped it lasts", async () => {
    going.lineage["new-id"] = "old-id";
    answers["new-id"] = { context: null, idle: null, goesOn: false, briefing: "NOTES", missing: true };
    answers["old-id"] = { context: null, idle: null, goesOn: false, briefing: null, missing: true };
    expect(await takeUp(row({ resumedFrom: "new-id" }))).toBeNull();
    // The run still names what it dropped, and the list offers it should
    // it turn up where the core did not look.
    expect(wentOn("row-1")).toMatchObject({ from: "new-id", lost: true });
    expect(lostAt("row-1")).toMatchObject({ id: "new-id", to: null });
    expect(leftBy(["row-1"]).size).toBe(0);
  });

  const heldNow = () => JSON.parse(localStorage.getItem("chord.briefings") ?? "{}");
  const WARM: GoingOn = { context: 1_000, idle: 60, goesOn: false, briefing: null };

  it("keeps a briefing that has not gone by the fresh run's id, and takes it up again from there", async () => {
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    expect(heldNow()).toEqual({
      "new-id": { from: "old-id", context: 967_000, briefing: "BRIEFING", spoken: false, at: expect.any(Number) },
    });
    // After a restart the fresh run is resumed, still to be briefed, and
    // the old conversation is still on offer whole.
    resetGoingOn();
    answers["new-id"] = WARM;
    expect(await takeUp(row({ resumedFrom: "new-id" }))).toBe("new-id");
    expect(wentOn("row-1")).toMatchObject({ from: "old-id", briefing: "BRIEFING", spoken: false, id: "new-id" });
    expect(wholeOf({ key: "row-1" })).toMatchObject({ from: "old-id", context: 967_000 });
    expect(briefingFor("row-1")).toBe("BRIEFING");
    expect(heldNow()).toEqual({});
  });

  it("keeps a run a command made answer as spoken to, through a briefing given back", async () => {
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    spoke("row-1");
    expect(heldNow()["new-id"]).toMatchObject({ briefing: "BRIEFING", spoken: true, heard: true });
    expect(briefingFor("row-1")).toBe("BRIEFING");
    briefingBack("row-1", "BRIEFING");
    expect(wentOn("row-1")).toMatchObject({ briefing: "BRIEFING", spoken: true });
    expect(wholeOf({ key: "row-1" })).toBeNull();
    // A briefing given back where nothing was heard leaves the choice.
    resetGoingOn();
    await takeUp(row());
    briefingFor("row-1");
    briefingBack("row-1", "BRIEFING");
    expect(wentOn("row-1")?.spoken).toBe(false);
  });

  it("lets a kept briefing go where the run is forgotten, resumed whole, or its id holds nothing", async () => {
    const kept = { from: "old-id", context: 967_000, briefing: "BRIEFING", spoken: false };
    answers["new-id"] = WARM;
    for (const leave of [forgetWent, askWhole]) {
      localStorage.setItem("chord.briefings", JSON.stringify({ "new-id": kept }));
      resetGoingOn();
      await takeUp(row({ resumedFrom: "new-id" }));
      leave("row-1");
      expect(heldNow()).toEqual({});
    }
    localStorage.setItem("chord.briefings", JSON.stringify({ "new-id": kept }));
    resetGoingOn();
    going.lineage["new-id"] = "old-id";
    answers["new-id"] = { context: null, idle: null, goesOn: false, briefing: null, missing: true };
    answers["old-id"] = WARM;
    expect(await takeUp(row({ resumedFrom: "new-id" }))).toBe("old-id");
    expect(heldNow()).toEqual({});
  });

  it("drops a kept briefing written more than 30 days ago as it loads, and keeps one with no time", async () => {
    const kept = { from: "old-id", context: 967_000, briefing: "BRIEFING", spoken: false };
    const day = 86_400_000;
    localStorage.setItem(
      "chord.briefings",
      JSON.stringify({
        stale: { ...kept, at: Date.now() - 31 * day },
        recent: { ...kept, at: Date.now() - 29 * day },
        timeless: kept,
      }),
    );
    resetGoingOn();
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    expect(Object.keys(heldNow()).sort()).toEqual(["new-id", "recent", "timeless"]);
    expect(heldNow().recent.at).toBeLessThan(Date.now() - 28 * day);
    expect(heldNow().timeless).toEqual(kept);
    for (const id of ["stale", "recent", "timeless"]) answers[id] = WARM;
    expect(await takeUp(row({ key: "row-2", resumedFrom: "stale" }))).toBe("stale");
    expect(wentOn("row-2")).toBeNull();
    expect(await takeUp(row({ key: "row-3", resumedFrom: "timeless" }))).toBe("timeless");
    expect(wentOn("row-3")).toMatchObject({ briefing: "BRIEFING" });
  });

  it.each([["{not json"], ["[]"], [JSON.stringify({ "new-id": { from: 3, briefing: "B", spoken: false } })]])(
    "ignores a kept record that is not one: %s",
    async (kept) => {
      localStorage.setItem("chord.briefings", kept);
      answers["new-id"] = WARM;
      expect(await takeUp(row({ resumedFrom: "new-id" }))).toBe("new-id");
      expect(wentOn("row-1")).toBeNull();
    },
  );

  it("says a context in tokens as the menu does", () => {
    expect(tokensText(412_345)).toBe("412k tokens");
    expect(tokensText(1_000_000)).toBe("1M tokens");
    expect(tokensText(1_250_000)).toBe("1.3M tokens");
  });
});

const keptBriefings = () => JSON.parse(localStorage.getItem("chord.briefings") ?? "{}");

describe("a conversation replaced by going back to before its first message", () => {
  /** old-id went on from its notes as new-id, which was briefed. */
  async function wentOnAndBriefed(moved: [string, string][] = []) {
    onWentOn((from, to) => moved.push([from, to]));
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    expect(briefingFor("row-1")).toBe("BRIEFING");
    moved.length = 0;
    return moved;
  }

  it("takes the gone-back-from conversation's place in the lineage, hidden and never listed", async () => {
    const moved = await wentOnAndBriefed();
    replacedBy("row-1", "new-id", "back-id");
    identified("row-1", "back-id");
    expect(lineage()).toEqual({ "back-id": "old-id" });
    // The row's earlier messages are old-id's alone, not what was cut.
    expect(lineageOf("back-id")).toEqual(["old-id", "back-id"]);
    expect(moved).toEqual([["new-id", "back-id"]]);
    expect(wentOnFrom("old-id")).toBe("back-id");
    expect(wentOnFrom("new-id")).toBe("back-id");
    // What belongs to the session for as long as it exists keeps new-id.
    expect(wholeLineageOf("back-id")).toEqual(["old-id", "new-id", "back-id"]);
    expect(JSON.parse(localStorage.getItem("chord.goneBack") ?? "{}")).toEqual({ "back-id": "new-id" });
  });

  it("hides the first conversation of a row that never went on from notes", () => {
    const moved: [string, string][] = [];
    onWentOn((from, to) => moved.push([from, to]));
    replacedBy("row-1", "first-id", "back-id");
    identified("row-1", "back-id");
    expect(lineage()).toEqual({});
    expect(lineageOf("back-id")).toEqual(["back-id"]);
    expect(moved).toEqual([["first-id", "back-id"]]);
    // Read again after a restart.
    resetGoingOn();
  });

  it("replaces the conversation whether or not the row's run is still known", async () => {
    await wentOnAndBriefed();
    // A reload, or a run forgotten, leaves no run in this window.
    forgetWent("row-1");
    replacedBy("row-1", "new-id", "back-id");
    identified("row-1", "back-id");
    expect(lineage()).toEqual({ "back-id": "old-id" });
  });

  it("gives the briefing back with what was cut, and takes it again on undo", async () => {
    await wentOnAndBriefed();
    expect(wentOn("row-1")).toMatchObject({ briefing: null, spoken: true });
    replacedBy("row-1", "new-id", "back-id");
    expect(wentOn("row-1")).toMatchObject({ id: "back-id", briefing: "BRIEFING", spoken: false });
    expect(Object.keys(keptBriefings())).toEqual(["back-id"]);
    replacedBy("row-1", "back-id", "new-id");
    expect(wentOn("row-1")).toMatchObject({ id: "new-id", briefing: null, spoken: true });
    expect(keptBriefings()).toEqual({});
  });

  it("undoes it as it was, with no cycle, however often it goes back", async () => {
    const moved = await wentOnAndBriefed();
    replacedBy("row-1", "new-id", "back-id");
    identified("row-1", "back-id");
    replacedBy("row-1", "back-id", "new-id");
    identified("row-1", "new-id");
    expect(lineage()).toEqual({ "new-id": "old-id" });
    expect(JSON.parse(localStorage.getItem("chord.goneBack") ?? "{}")).toEqual({});
    expect(lineageOf("new-id")).toEqual(["old-id", "new-id"]);
    expect(moved).toEqual([
      ["new-id", "back-id"],
      ["back-id", "new-id"],
    ]);
    // Going back again and again never lengthens the chain.
    let at = "new-id";
    for (let step = 0; step < 10; step += 1) {
      replacedBy("row-1", at, `back-${step}`);
      identified("row-1", `back-${step}`);
      at = `back-${step}`;
    }
    expect(lineageOf(at)).toEqual(["old-id", at]);
    expect(wentOnFrom("old-id")).toBe(at);
  });

  it("never writes a conversation as going on from one that went on from it", async () => {
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    going.lineage["old-id"] = "older-id";
    // A run going on from old-id named by an id already behind it.
    wentOn("row-1")!.id = undefined;
    identified("row-1", "older-id");
    expect(lineage()).toEqual({ "new-id": "old-id", "old-id": "older-id" });
  });
});

describe("a fresh run taken up again after a reload", () => {
  it("holds its briefing again where it has not gone", async () => {
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    resetGoingOn();
    rejoinedRun("row-1", "new-id");
    expect(wentOn("row-1")).toMatchObject({ from: "old-id", briefing: "BRIEFING", spoken: false, id: "new-id" });
    expect(wholeOf({ key: "row-1" })).toMatchObject({ from: "old-id" });
    expect(briefingFor("row-1")).toBe("BRIEFING");
    expect(keptBriefings()).toEqual({});
    // One with nothing held stays as it is.
    resetGoingOn();
    rejoinedRun("row-1", "new-id");
    expect(wentOn("row-1")).toBeNull();
  });
});

describe("resuming whole", () => {
  it("lets the fresh run left go of the lineage, hides it, and moves what it kept back", async () => {
    const moved: [string, string][] = [];
    onWentOn((from, to) => moved.push([from, to]));
    answer = COLD;
    await takeUp(row());
    identified("row-1", "new-id");
    moved.length = 0;
    askWhole("row-1");
    expect(lineage()).toEqual({});
    expect(wentOnFrom("old-id")).toBeNull();
    expect(wentOnFrom("new-id")).toBe("old-id");
    expect(moved).toEqual([["new-id", "old-id"]]);
  });
});

describe("safe machine-local visibility", () => {
  it("does not hide behind missing transcripts, another machine, or a mixed back cycle", async () => {
    const { hiddenConversations } = await import("$lib/goingOn.svelte");
    const data = { mine: {}, names: {}, ownNames: [], placeholderNames: [], tokens: {}, continuations: { new: { from: "old", back: null, took: null } } };
    takeStoredContinuations(null, data);
    expect(hiddenConversations("/p", new Set(["old"]))).toEqual(new Set());
    expect(hiddenConversations("chord://lab/p", new Set(["old", "new"]))).toEqual(new Set());
    expect(hiddenConversations("/p", new Set(["old", "new"]))).toEqual(new Set(["old"]));
    takeStoredContinuations(null, { ...data, continuations: { ...data.continuations, old: { from: null, back: "new", took: null } } });
    expect(hiddenConversations("/p", new Set(["old", "new"]))).toEqual(new Set());
  });
});

it("hands missed links to a daemon upgraded while the window remains open", async () => {
  const writes: unknown[] = [];
  onContinuationWrite((_project, change) => writes.push(change));
  const data = { mine: { "/p": ["old-id"] }, names: {}, ownNames: [], placeholderNames: [], tokens: {} };
  takeStoredContinuations(null, { ...data, continuations: {} });
  answer = COLD;
  await takeUp(row()); identified("row-1", "new-id");
  writes.length = 0;
  takeStoredContinuations(null, data);
  takeStoredContinuations(null, { ...data, continuations: {} });
  expect(writes).toContainEqual({ op: "continuation", id: "new-id", from: "old-id", back: null, took: "old-id", legacy: true });
});

it("keeps the newest dated 500 conversations in the compatibility copy", async () => {
  const { takeListedTranscripts } = await import("$lib/goingOn.svelte");
  const ids = Array.from({length: 700}, (_, i) => `new-${i}`);
  for (const id of [...ids].reverse()) going.lineage[id] = `old-${id}`;
  takeListedTranscripts("/p", ids, Object.fromEntries(ids.map((id, i) => [id, i + 1])));
  answer = COLD; await takeUp(row()); identified("row-1", "fresh");
  const copy = JSON.parse(localStorage.getItem("chord.wentOn")!);
  expect(copy["new-699"]).toBeDefined();
  expect(copy["new-0"]).toBeUndefined();
});


it("imports 500 legacy links as one change and leaves identical snapshots alone", () => {
 resetGoingOn();
 const links=Object.fromEntries(Array.from({length:500},(_,i)=>[`child-${i}`,`parent-${i}`]));
 localStorage.setItem("chord.wentOn",JSON.stringify(links));
 const writes:unknown[]=[];onContinuationWrite((_project,change)=>writes.push(change));
 const data={mine:{"/p":Object.keys(links)},names:{},ownNames:[],placeholderNames:[],tokens:{},continuations:{}};
 takeStoredContinuations(null,data);
 expect(writes).toHaveLength(1);
 expect(Object.keys((writes[0] as {also:object}).also)).toHaveLength(499);
});

it("does not invalidate visibility or rewrite mirrors for unchanged links", async () => {
 const {render}=await import("@testing-library/svelte");
 const {flushSync}=await import("svelte");
 const {default:Probe}=await import("./VisibilityProbe.svelte");
 const {takeListedTranscripts}=await import("$lib/goingOn.svelte");
 const data={mine:{"/p":["parent","child"]},names:{},ownNames:[],placeholderNames:[],tokens:{},continuations:{child:{from:"parent",back:null,took:"parent"}}};
 takeStoredContinuations(null,data);
 const read=vi.fn();const view=render(Probe,{read});flushSync();
 const count=read.mock.calls.length;
 const write=vi.spyOn(Storage.prototype,"setItem");
 try {
  takeStoredContinuations(null,{...data,names:{child:"renamed"}});
  takeListedTranscripts("/p",["parent","child"],{parent:1,child:2});flushSync();
  expect(read).toHaveBeenCalledTimes(count);expect(write).not.toHaveBeenCalled();
 } finally {write.mockRestore();view.unmount();}
});

it("reports a window-only briefing after a command until the first message", async () => {
  const session = row({ id: "fresh" });
  answer = COLD;
  await takeUp(session);
  identified(session.key, "fresh");
  expect(pendingBriefingFrom(session)).toBe("old-id");
  briefingFor(session.key);
  expect(pendingBriefingFrom(session)).toBeUndefined();
});

it("does not report the row's own id before the fresh run is identified", async () => {
  const session = row({ id: "old-id" });
  answer = COLD;
  await takeUp(session);
  expect(pendingBriefingFrom(session)).toBeUndefined();
});
