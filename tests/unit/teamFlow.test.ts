import { describe, expect, it } from "vitest";
import type { Team } from "$lib/core";
import { flowOf, leadWords, trackOf } from "$lib/teamFlow";

const SHIP: Team = {
  name: "Ship with checks",
  lead: { models: [{ harness: "claude-code", model: "opus" }] },
  build: "Developer",
  members: [
    { agent: "Security reviewer" },
    { agent: "Developer", models: [{ harness: "claude-code", model: "sonnet" }] },
    { agent: "Reviewer" },
    { agent: "Researcher" },
    { agent: "Tester" },
  ],
  gates: [
    { who: "Reviewer", when: "change" },
    { who: "Security reviewer", when: "plan", touches: ["infra/**"] },
  ],
};

describe("a team's flow", () => {
  it("reads top to bottom, each approval under the step whose result it approves", () => {
    const flow = flowOf(SHIP);
    expect(flow.rows.map((row) => [row.step, row.who, row.model])).toEqual([
      ["lead", "This session", "Opus"],
      ["plan", "Lead", null],
      ["approves", "Security reviewer", null],
      ["build", "Developer", "Sonnet"],
      ["approves", "Reviewer", null],
      ["hand", "", null],
    ]);
    expect(flow.rows[2].touches).toEqual(["infra/**"]);
  });

  it("names this session on the Lead row where no agent leads", () => {
    expect(flowOf(SHIP).rows[0].who).toBe("This session");
    expect(flowOf({ ...SHIP, lead: { agent: "Developer" } }).rows[0].who).toBe("Developer");
  });

  it("says whom the person talks to, and that it hands over only where somebody approves", () => {
    expect(leadWords(SHIP)).toBe("You talk to the lead. It hands over when everyone has approved.");
    expect(leadWords({ ...SHIP, gates: [] })).toBe("You talk to the lead.");
  });

  it("names the members with no step as the ones the lead can also call", () => {
    expect(flowOf(SHIP).also).toEqual(["Researcher", "Tester"]);
  });

  it("leaves planning and building to the lead where the team names no one", () => {
    const solo: Team = {
      name: "Solo with a review",
      lead: { agent: "Developer" },
      members: [{ agent: "reviewer" }],
      gates: [{ who: "Reviewer", when: "change" }],
    };
    expect(flowOf(solo).rows.map((row) => row.who)).toEqual(["Developer", "Lead", "Lead", "Reviewer", ""]);
    expect(flowOf(solo).also).toEqual([]);
  });

  it("is one line of steps and counts of approvals", () => {
    expect(trackOf(SHIP)).toEqual([
      { kind: "step", name: "Plan", who: "Lead" },
      { kind: "approves", when: "plan", count: 1 },
      { kind: "step", name: "Build", who: "Developer" },
      { kind: "approves", when: "change", count: 1 },
      { kind: "step", name: "Hand over", who: null },
    ]);
    expect(trackOf({ name: "Bare", members: [], gates: [] }).map((stop) => stop.kind)).toEqual(["step", "step", "step"]);
  });
});
