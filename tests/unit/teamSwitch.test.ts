import { describe, expect, it, vi } from "vitest";
import type { RunGateState, RunState, Team } from "$lib/core";
import {
  beganHere,
  endAskWords,
  heldBefore,
  keepOwedTeamLine,
  keepTeamLine,
  owesNoTeamLine,
  owesTeamLine,
  rereadOwedLines,
  pickNotes,
  putBack,
  rereadTeamLines,
  spokeTo,
  startedFromHere,
  startsFromHere,
  stillOpen,
  takenUpOf,
  teamLinesOf,
  tookUpHere,
} from "$lib/teamSwitch.svelte";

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
      "Reviewer has not approved the change, and the run no longer waits for it. Solo with a review begins here.",
    );
    expect(endAskWords(run(gate(2, "Reviewer", "change", "waiting"), gate(3, "Tester", "change", "waiting")), "")).toBe(
      "Reviewer and Tester have not approved the change, and the run no longer waits for them.",
    );
    expect(endAskWords(run(gate(1, "Reviewer", "plan", "waiting"), gate(2, "Reviewer", "change", "waiting")), "")).toBe(
      "Reviewer has not approved the plan, and Reviewer has not approved the change, and the run no longer waits for them.",
    );
    expect(endAskWords(run(), "")).toBe("Its approvals no longer hold.");
  });
});

describe("a team taken up partway through, kept for the session", () => {
  it("begins from here until a start of it goes through, a message sent meanwhile included", () => {
    const token = crypto.randomUUID();
    tookUpHere(token, 0);
    expect(startsFromHere(token)).toBe(true);
    expect(JSON.parse(localStorage.getItem("chord.teamTakenUp")!)[token]).toMatchObject({ fromHere: true });
    // A message waiting for the start does not drop what the start needs.
    spokeTo(token);
    expect(startsFromHere(token)).toBe(true);
    expect(beganHere(token)).toBe(false);
    startedFromHere(token);
    expect(startsFromHere(token)).toBe(false);
    expect(takenUpOf(token)).toBeNull();
  });

  it("keeps what its Build row says once begun", () => {
    const token = crypto.randomUUID();
    tookUpHere(token, 3);
    startedFromHere(token);
    expect(takenUpOf(token)).toMatchObject({ begun: true, held: 3, fromHere: false });
    expect(heldBefore(token)).toBe(3);
  });

  it("reads a record kept with no word of where it begins as one already begun", async () => {
    localStorage.setItem("chord.teamTakenUp", JSON.stringify({ older: { begun: true, held: 3, at: 1 } }));
    vi.resetModules();
    const fresh = await import("$lib/teamSwitch.svelte");
    expect(fresh.startsFromHere("older")).toBe(false);
    expect(fresh.heldBefore("older")).toBe(3);
  });

  it("puts back what was kept of it, or nothing", () => {
    const token = crypto.randomUUID();
    tookUpHere(token, 2);
    startedFromHere(token);
    const kept = takenUpOf(token);
    tookUpHere(token, 5);
    putBack(token, kept);
    expect(takenUpOf(token)).toEqual(kept);
    expect(startsFromHere(token)).toBe(false);
    putBack(token, null);
    expect(takenUpOf(token)).toBeNull();
  });
});

describe("the thread's team lines, kept for the session", () => {
  it("are kept by token across a window opening again, oldest first", () => {
    const token = crypto.randomUUID();
    keepTeamLine(token, { text: "Leads Quick fix from here", at: 1_000 });
    keepTeamLine(token, { text: "Left Quick fix here", at: 2_000 });
    rereadTeamLines();
    expect(teamLinesOf(token)).toEqual([
      { text: "Leads Quick fix from here", at: 1_000 },
      { text: "Left Quick fix here", at: 2_000 },
    ]);
    expect(teamLinesOf(crypto.randomUUID())).toEqual([]);
  });

  it("are kept for the hundred sessions whose latest line is newest, and pass over what cannot be read", () => {
    const first = crypto.randomUUID();
    keepTeamLine(first, { text: "Leads Quick fix from here", at: 1 });
    for (let at = 2; at <= 101; at++) keepTeamLine(crypto.randomUUID(), { text: "Leads Quick fix from here", at });
    rereadTeamLines();
    expect(teamLinesOf(first)).toEqual([]);
    const kept = JSON.parse(localStorage.getItem("chord.teamLines")!);
    expect(Object.keys(kept)).toHaveLength(100);
    localStorage.setItem("chord.teamLines", JSON.stringify({ a: [{ text: 1, at: 2 }, { text: "Left Quick fix here", at: 3 }], b: "x" }));
    rereadTeamLines();
    expect(teamLinesOf("a")).toEqual([{ text: "Left Quick fix here", at: 3 }]);
    expect(teamLinesOf("b")).toEqual([]);
  });
});

describe("the line of a switch that left a run, owed until it is kept", () => {
  it("is kept once, by the next start, after a window opening again", () => {
    const token = crypto.randomUUID();
    owesTeamLine(token, { text: "Left Ship with checks, leads Solo from here", at: 5_000 });
    rereadOwedLines();
    expect(keepOwedTeamLine(token)).toEqual({ text: "Left Ship with checks, leads Solo from here", at: 5_000 });
    expect(teamLinesOf(token)).toEqual([{ text: "Left Ship with checks, leads Solo from here", at: 5_000 }]);
    expect(keepOwedTeamLine(token)).toBeNull();
    rereadOwedLines();
    expect(keepOwedTeamLine(token)).toBeNull();
    expect(teamLinesOf(token)).toHaveLength(1);
  });

  it("is not kept once the switch kept it itself or did not go", () => {
    const token = crypto.randomUUID();
    owesTeamLine(token, { text: "Left Ship with checks, leads Solo from here", at: 5_000 });
    owesNoTeamLine(token);
    rereadOwedLines();
    expect(keepOwedTeamLine(token)).toBeNull();
    expect(teamLinesOf(token)).toEqual([]);
  });

  it("passes over what cannot be read", () => {
    localStorage.setItem("chord.teamLineOwed", JSON.stringify({ a: { text: 1, at: 2 }, b: "x" }));
    rereadOwedLines();
    expect(keepOwedTeamLine("a")).toBeNull();
    expect(keepOwedTeamLine("b")).toBeNull();
  });
});
