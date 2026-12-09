import { describe, expect, it } from "vitest";
import type { RunGateState, RunState, Team } from "$lib/core";
import { endAskWords, pickNotes, stillOpen } from "$lib/teamSwitch.svelte";

const SHIP: Team = {
  name: "Ship with checks",
  build: "Developer",
  members: [{ agent: "Developer" }, { agent: "Security reviewer" }, { agent: "Reviewer" }],
  gates: [
    { who: "Security reviewer", when: "plan" },
    { who: "Reviewer", when: "change" },
  ],
};
const SOLO: Team = { name: "Solo with a review", members: [{ agent: "Reviewer" }], gates: [{ who: "Reviewer", when: "change" }] };

function gate(id: number, who: string, when: "plan" | "change", standing: RunGateState["standing"]): RunGateState {
  return {
    gate: { id, who, when, touches: null, rounds: 3, added: false },
    standing,
    asks: 0,
    atLimit: false,
    reason: null,
    verdict: null,
    waiver: null,
    kept: null,
    folders: [],
  } as unknown as RunGateState;
}

const run = (...gates: RunGateState[]) => ({ run: { team: SHIP }, gates }) as unknown as RunState;

describe("picking a team partway through a session", () => {
  it("says where the run begins and what the uncommitted work becomes, and who builds", () => {
    expect(pickNotes(SHIP, 3, null)).toEqual([
      "Begins here. The 3 uncommitted files count as its change.",
      "This session then reads only; Developer builds.",
    ]);
    expect(pickNotes(SHIP, 1, null)[0]).toBe("Begins here. The 1 uncommitted file counts as its change.");
    expect(pickNotes(SOLO, 0, null)).toEqual(["Begins here."]);
    expect(pickNotes(SOLO, null, null)).toEqual(["Begins here."]);
  });

  it("while another team's run is on, says it ends first with what is still open there", () => {
    const on = run(gate(1, "Security reviewer", "plan", "approved"), gate(2, "Reviewer", "change", "waiting"));
    expect(pickNotes(SOLO, 3, on)).toEqual([
      "Ends the run of Ship with checks first. Reviewer has not approved its change.",
      "Then begins here, with what is not committed as its change.",
    ]);
    expect(pickNotes(SOLO, 3, run(gate(1, "Reviewer", "change", "approved")))[0]).toBe("Ends the run of Ship with checks first.");
  });

  it("names everyone who has not approved, the plan before the change", () => {
    const open = run(
      gate(1, "Security reviewer", "plan", "outOfDate"),
      gate(2, "Reviewer", "change", "waiting"),
      gate(3, "Tester", "change", "waiting"),
      gate(4, "Cloud architect", "change", "waived"),
    );
    expect(stillOpen(open, "the")).toBe(
      "Security reviewer has not approved the plan, and Reviewer and Tester have not approved the change",
    );
  });

  it("asks before ending a run in the words of what was picked", () => {
    const on = run(gate(2, "Reviewer", "change", "waiting"));
    expect(endAskWords(on, "Solo with a review begins here.")).toBe(
      "Reviewer has not approved the change, and its gates stop holding. Solo with a review begins here.",
    );
    expect(endAskWords(run(), "")).toBe("Its gates stop holding.");
  });
});
