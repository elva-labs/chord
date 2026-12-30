import { describe, expect, it } from "vitest";
import shipped from "../fixtures/shipped-teams.json";
import { STARTERS } from "$lib/teamStarters";
import { teamSummary } from "$lib/teams.svelte";

describe("the starters", () => {
  it("are the teams the core ships, smallest first", () => {
    expect(STARTERS).toEqual(shipped);
    expect(STARTERS.map((team) => team.members.length)).toEqual([1, 2, 6]);
  });

  it("each read as one line", () => {
    expect(STARTERS.map(teamSummary)).toEqual([
      "Lead builds, Reviewer approves",
      "Developer builds, Reviewer approves",
      "Developer builds, up to 3 agents approve",
    ]);
  });
});
