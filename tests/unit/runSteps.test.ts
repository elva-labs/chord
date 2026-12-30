import { describe, expect, it } from "vitest";
import type { RunGateState, RunState } from "$lib/core";
import { shortLinks, allowedRound, approvals, forYou, inAllowedRound, memberWords, ordinal, roundLine, roundOf, rowStep, saying, stepOf, type Working } from "$lib/runSteps";
import reasons from "../../src-tauri/crates/core/fixtures/gate-reasons.json";

const gate = (id: number, who: string, when: "plan" | "change", over: Partial<RunGateState> = {}): RunGateState => ({
  gate: { id, who, when, touches: null, rounds: 3, added: false },
  standing: "waiting",
  asks: 0,
  atLimit: false,
  reason: `${who} has not reviewed the ${when}`,
  verdict: null,
  waiver: null,
  kept: null,
  folders: [],
  ...over,
});

const approved = (id: number, who: string, when: "plan" | "change", token = `${who}-token`) =>
  gate(id, who, when, { standing: "approved", verdict: { token, approved: true, at: id } as RunGateState["verdict"] });

const place = (files: string[], merged = false) => ({
  folder: "/p",
  base: "a",
  start: "a",
  head: "b",
  tree: { ok: "t" },
  change: { ok: "c" },
  changed: { ok: files },
  merged,
});

function run(over: Partial<RunState> = {}, team: Record<string, unknown> = { build: "Developer" }): RunState {
  return {
    run: { lead: "lead", team: { name: "T", members: [], gates: [], ...team }, folder: "/p", base: "a", at: 0 },
    plan: null,
    places: [place([])],
    gone: [],
    paths: [],
    gates: [gate(1, "Security", "plan"), gate(2, "Architect", "plan"), gate(3, "Reviewer", "change")],
    members: [],
    line: "",
    buildingHeld: null,
    handingOverHeld: null,
    uncommittedHeld: null,
    waitsForTheUser: false,
    reasonMost: 500,
    ...over,
  };
}

const at = (...working: string[]): Working => ({
  lead: working.includes("lead"),
  member: (agent) => working.includes(agent),
});

const plan = { version: 1, text: "Plan", paths: [], hash: "h", at: 0 };
const passed = [approved(1, "Security", "plan"), approved(2, "Architect", "plan")];

describe("stepOf", () => {
  it("is Plan until a plan is recorded", () => {
    const now = run();
    expect(stepOf(now, at("lead"))).toBe("plan");
    expect(saying(now, "plan", at("lead"))).toEqual({ who: "Lead", what: "is writing the plan" });
  });

  it("is the plan's approvals while one holds, naming who reads", () => {
    const now = run({ plan, gates: [passed[0], gate(2, "Architect", "plan"), gate(3, "Reviewer", "change")] });
    const working = at("lead", "Architect");
    expect(stepOf(now, working)).toBe("planGates");
    expect(saying(now, "planGates", working)).toEqual({ who: "Architect", what: "is reading the plan" });
    expect(rowStep(now, "planGates")).toEqual({ name: "Plan", approvals: "1 of 2" });
  });

  it("is Build once the plan passed, while the builder works", () => {
    const now = run({ plan, gates: [...passed, gate(3, "Reviewer", "change")], places: [place(["a.ts"])] });
    expect(stepOf(now, at("lead", "Developer"))).toBe("build");
    expect(saying(now, "build", at("Developer"))).toEqual({ who: "Developer", what: "is building" });
  });

  it("is the change's approvals once there is a change and the builder rests", () => {
    const now = run({ plan, gates: [...passed, gate(3, "Reviewer", "change")], places: [place(["a.ts"])] });
    expect(stepOf(now, at())).toBe("changeGates");
    expect(saying(now, "changeGates", at())).toEqual({ who: "", what: "Reviewer has not reviewed the change" });
  });

  it("keeps a lead that builds on Build while it works", () => {
    const now = run({ plan, gates: [gate(1, "Reviewer", "change")], places: [place(["a.ts"])] }, {});
    expect(stepOf(now, at("lead"))).toBe("build");
    expect(stepOf(now, at("lead", "Reviewer"))).toBe("changeGates");
  });

  it("rests at Hand over once every approval stands, and is done once merged", () => {
    const gates = [...passed, approved(3, "Reviewer", "change")];
    const now = run({ plan, gates, places: [place(["a.ts"])] });
    expect(stepOf(now, at("lead"))).toBe("handOver");
    expect(stepOf(now, at())).toBe("handOver");
    expect(saying(now, "handOver", at())).toEqual({ who: "Lead", what: "hands over" });
    expect(rowStep(now, "done")).toEqual({ name: "Done · handed over", approvals: null });
    expect(stepOf(run({ plan, gates, places: [place(["a.ts"], true)] }), at("lead"))).toBe("done");
  });

  it("is done once the lead recorded the hand-over, unless the builder works again", () => {
    const gates = [...passed, approved(3, "Reviewer", "change")];
    const handedOver = { line: "Opened PR #12", at: 5 };
    const now = run({ plan, gates, places: [place(["a.ts"])], handedOver });
    expect(stepOf(now, at("lead"))).toBe("done");
    expect(stepOf(now, at())).toBe("done");
    expect(saying(now, "done", at())).toEqual({ who: "", what: "Done · handed over" });
    expect(rowStep(now, "done")).toEqual({ name: "Done · handed over", approvals: null });
    expect(stepOf(now, at("Developer"))).toBe("build");
    const reopened = run({ plan, gates: [...passed, gate(3, "Reviewer", "change")], places: [place(["a.ts"])], handedOver });
    expect(stepOf(reopened, at())).toBe("changeGates");
    expect(stepOf(run({ plan, gates, places: [place([])], handedOver }), at())).toBe("done");
  });

  it("hands over while an approver finishes its turn after the last approval", () => {
    const now = run({ plan, gates: [...passed, approved(3, "Reviewer", "change")], places: [place(["a.ts"])] });
    expect(stepOf(now, at("Reviewer"))).toBe("handOver");
  });

  it("stays on Plan in a folder that already differed, while a plan is owed", () => {
    expect(stepOf(run({ places: [place(["old.ts"])] }), at())).toBe("plan");
  });

  it("builds next until there is a change, whoever still reads the plan", () => {
    const now = run({ plan, gates: [approved(1, "Reviewer", "plan"), gate(2, "Reviewer", "change")] });
    expect(stepOf(now, at("Reviewer"))).toBe("build");
    expect(saying(now, "build", at("Reviewer"))).toEqual({ who: "Developer", what: "builds next" });
  });

  it("says who revises a plan that was sent back", () => {
    const asked = gate(1, "Security", "plan", { verdict: { token: "s", approved: false, at: 1 } as RunGateState["verdict"] });
    const now = run({ plan, gates: [asked] });
    expect(saying(now, "planGates", at("lead"))).toEqual({ who: "Lead", what: "is revising the plan" });
  });

  it("says why a folder cannot be read", () => {
    const broken = { ...place([]), change: { error: "the change in /p cannot be read: gone" } };
    const now = run({ plan, gates: passed, places: [broken] });
    expect(saying(now, stepOf(now, at()), at())).toEqual({ who: "", what: "The change in /p cannot be read: gone" });
  });

  it("has no step to name while the lead is not running", () => {
    expect(saying(run(), null, at())).toEqual({ who: "", what: "Security has not reviewed the plan" });
    expect(saying(run({ gates: [] }), null, at())).toEqual({ who: "Lead", what: "is not running" });
  });

  it("names the approval that waits for the user", () => {
    const now = run({ plan, gates: [...passed, gate(3, "Reviewer", "change", { atLimit: true, asks: 3 })], places: [place(["a.ts"])] });
    expect(saying(now, stepOf(now, at()), at())).toEqual({ who: "Reviewer", what: "asked for changes 3 times" });
  });

  it("leaves approvals that are not needed out of the count", () => {
    const now = run({ gates: [gate(1, "Security", "plan", { standing: "notNeeded" })] });
    expect(approvals(now, "plan")).toBeNull();
  });
});

describe("memberWords", () => {
  const members = [
    { token: "s", agent: "Security" },
    { token: "a", agent: "Architect" },
    { token: "d", agent: "Developer" },
  ];

  it("drops an approval that is out of date", () => {
    const stale = { ...approved(1, "Security", "plan", "s"), standing: "outOfDate" as const };
    expect(memberWords(run({ plan, members, gates: [stale] }), "planGates", "s", false)).toBeNull();
  });

  it("reads only the stretch the run is on", () => {
    const now = run({ plan, members, gates: [gate(1, "Security", "change")] });
    expect(memberWords(now, "build", "s", true)).toBeNull();
    expect(memberWords(now, "changeGates", "s", true)).toBe("reading the change");
  });

  it("says what each member does while the plan is read", () => {
    const now = run({ plan, members, gates: [approved(1, "Security", "plan", "s"), gate(2, "Architect", "plan")] });
    expect(memberWords(now, "planGates", "s", false)).toBe("approved the plan");
    expect(memberWords(now, "planGates", "a", true)).toBe("reading the plan");
    expect(memberWords(now, "planGates", "d", false)).toBe("builds next");
    expect(memberWords(now, "build", "d", true)).toBe("building");
    expect(memberWords(now, "changeGates", "d", false)).toBe("built");
    expect(memberWords(now, "planGates", "other", true)).toBeNull();
  });
});

describe("the round a gate is in", () => {
  const ofFive = (over: Partial<RunGateState>) =>
    gate(3, "Reviewer", "change", { ...over, gate: { id: 3, who: "Reviewer", when: "change", touches: null, rounds: 5, added: false } });

  it("is said against the gate's own rounds once it asked for changes, until its limit", () => {
    expect(roundOf(ofFive({ asks: 0 }))).toBeNull();
    expect(roundOf(ofFive({ asks: 1 }))).toBe("Round 2 of 5");
    expect(roundOf(ofFive({ asks: 2 }))).toBe("Round 3 of 5");
    expect(roundOf(ofFive({ asks: 4 }))).toBe("Round 5 of 5");
    expect(roundOf(ofFive({ asks: 5, atLimit: true }))).toBeNull();
    // A gate of the default three says so too.
    expect(roundOf(gate(3, "Reviewer", "change", { asks: 1 }))).toBe("Round 2 of 3");
  });

  it("is not said once the gate passes, nor in a round the user allowed", () => {
    expect(roundOf(ofFive({ asks: 2, standing: "approved" }))).toBeNull();
    expect(roundOf(ofFive({ asks: 5, allowed: 1 }))).toBeNull();
  });
});

describe("a round the user allowed", () => {
  const asked = { token: "Reviewer-token", approved: false, at: 4 } as RunGateState["verdict"];
  const limit =
    "Reviewer asked for changes to the change 3 times; the gate waits for the user, who may allow another round or waive it";

  it("counts places in a series", () => {
    expect([1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 101, 111].map(ordinal)).toEqual([
      "1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "23rd", "101st", "111th",
    ]);
  });

  it("is the gate's rounds and those allowed past them, and none where none was allowed", () => {
    expect(allowedRound(gate(3, "Reviewer", "change", { asks: 3 }))).toBeNull();
    const allowed = gate(3, "Reviewer", "change", { asks: 3, allowed: 1 });
    expect(allowedRound(allowed)).toBe(4);
    expect(inAllowedRound(allowed)).toBe(true);
    expect(inAllowedRound({ ...allowed, atLimit: true, asks: 4 })).toBe(false);
    // A core from before allowances sends none.
    expect(allowedRound({ ...allowed, allowed: undefined })).toBeNull();
  });

  it("is said in the user's words", () => {
    expect(forYou(limit)).toBe(
      "Reviewer asked for changes to the change 3 times; the approval waits for you: allow another round or waive it",
    );
    expect(forYou("the user allowed Reviewer a 4th round on the change")).toBe(
      "you allowed Reviewer a 4th round on the change",
    );
    expect(roundLine(gate(3, "Reviewer", "change"))).toBe("I allowed Reviewer another round on the change.");
  });

  it("rewords each reason the core gives, as the core's fixture pins them, into the user's words alone", () => {
    expect(forYou(reasons.atLimit)).toBe(
      "Reviewer asked for changes to the change 3 times; the approval waits for you: allow another round or waive it",
    );
    expect(forYou(reasons.allowedNext)).toBe("you allowed Reviewer a 4th round on the change");
    expect(forYou(reasons.raisedOnce)).toBe(
      "Reviewer asked for changes to the change 4 times, once in a round you allowed; the approval waits for you: allow another round or waive it",
    );
    expect(forYou(reasons.raisedTwice)).toBe(
      "Reviewer asked for changes to the change 5 times, twice in rounds you allowed; the approval waits for you: allow another round or waive it",
    );
    expect(forYou(reasons.raisedThrice)).toBe(
      "Reviewer asked for changes to the change 6 times, 3 times in rounds you allowed; the approval waits for you: allow another round or waive it",
    );
    expect(forYou(reasons.atLimitOnce)).toBe(
      "Reviewer asked for changes to the plan once; the approval waits for you: allow another round or waive it",
    );
    expect(forYou(reasons.atLimitTwice)).toBe(
      "Reviewer asked for changes to the plan twice; the approval waits for you: allow another round or waive it",
    );
    for (const said of Object.values(reasons)) {
      expect(forYou(said)).not.toContain("the user");
      expect(forYou(said)).not.toContain("gate");
    }
  });

  it("calls a waived gate an approval, and leaves the user's own reason and an agent's name as written", () => {
    expect(forYou("the user waived Gate keeper's gate: the gate waits for the user, who may allow another round or waive it")).toBe(
      "you waived Gate keeper's approval: the gate waits for the user, who may allow another round or waive it",
    );
    expect(forYou(`the user waived Reviewer's gate for an earlier plan, and ${reasons.allowedNext}`)).toBe(
      "you waived Reviewer's approval for an earlier plan, and you allowed Reviewer a 4th round on the change",
    );
  });

  it("is said on the line while its reviewer reads, and as the user's own while none does", () => {
    const allowed = gate(3, "Reviewer", "change", {
      asks: 3,
      allowed: 1,
      verdict: asked,
      reason: "the user allowed Reviewer a 4th round on the change",
    });
    const now = run({ plan, places: [place(["a.ts"])], gates: [...passed, allowed] });
    expect(saying(now, "changeGates", at("Reviewer"))).toEqual({
      who: "Reviewer",
      what: "is reading the change in a 4th round you allowed",
    });
    expect(saying(now, "changeGates", at("lead"))).toEqual({
      who: "",
      what: "You allowed Reviewer a 4th round on the change",
    });
    const waits = run({
      plan,
      places: [place(["a.ts"])],
      gates: [...passed, { ...allowed, asks: 4, atLimit: true, reason: limit }],
    });
    expect(saying(waits, "changeGates", at())).toEqual({ who: "Reviewer", what: "asked for changes 4 times" });
  });
});

it("shortens links only for the closed strip", () => {
  expect(shortLinks("See https://github.com/a/chord/issues/42?x=1 and https://github.com/a/chord/pull/991."))
    .toBe("See chord #42 and chord #991.");
  expect(shortLinks("See https://example.org/a/long/path/to/a/report?x=1")).toBe("See example.org/a/…");
});
