import { describe, expect, it } from "vitest";
import type { RunGateState, RunState } from "$lib/core";
import { approvals, memberWords, rowStep, saying, stepOf, type Working } from "$lib/runSteps";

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

  it("hands over, then is done, once every approval stands", () => {
    const gates = [...passed, approved(3, "Reviewer", "change")];
    const now = run({ plan, gates, places: [place(["a.ts"])] });
    expect(stepOf(now, at("lead"))).toBe("handOver");
    expect(stepOf(now, at())).toBe("done");
    expect(rowStep(now, "done")).toEqual({ name: "Done · handed over", approvals: null });
    expect(stepOf(run({ plan, gates, places: [place(["a.ts"], true)] }), at("lead"))).toBe("done");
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
