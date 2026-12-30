import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Team, TeamProblem } from "$lib/core";

const sent: unknown[] = [];
/** What the core answers the next change with: null keeps it. */
let refusal: string | null = null;
/** While set, the answers to changes wait here, in order, to be given. */
let held: ((refusal: string | null) => void)[] | null = null;
/** Whether settings going back to what is stored bring the teams back. */
let recovers = false;
/** What the core says is in use, by project, and what it was asked. */
let inUse: Record<string, Team[]> = {};
const asked: string[] = [];
/** What the core finds with the next draft, and what it was asked. */
let found: TeamProblem[] | "unreachable" = [];
const checked: { draft: Team; editing: string | null; folders: string[] }[] = [];

vi.mock("$lib/persist", () => ({
  persist: (change: unknown) => {
    sent.push(change);
    if (held !== null) return new Promise((answer) => held?.push(answer));
    return Promise.resolve(refusal);
  },
  recovering: () => recovers,
}));

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    teamsInUse: async (project: string) => {
      asked.push(project);
      if (!(project in inUse)) throw new Error("not read");
      return inUse[project];
    },
    teamCheck: async (_project: string, draft: Team, editing: string | null, folders: string[]) => {
      checked.push({ draft, editing, folders });
      if (found === "unreachable") throw new Error("no core");
      return found;
    },
  }),
}));

import {
  adoptTeams,
  checkTeam,
  globsOf,
  loadProjectTeams,
  loadTeams,
  refuses,
  removeTeam,
  reset,
  saveTeam,
  teamByName,
  teams,
  teamsFor,
  teamsSettings,
  teamMatches,
  teamSummary,
  gateRounds,
  roundsFromWorkflow,
  roundsIn,
  roundsText,
  teamRounds,
} from "$lib/teams.svelte";
import { workflows } from "$lib/workflows.svelte";
import type { Workflow } from "$lib/core";

const ship: Team = {
  name: "Ship with checks",
  build: "Builder",
  members: [{ agent: "Planner" }, { agent: "Builder" }, { agent: "Reviewer" }],
  gates: [
    { who: "Planner", when: "plan" },
    { who: "Reviewer", when: "change" },
  ],
};

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  reset();
  sent.length = 0;
  asked.length = 0;
  refusal = null;
  held = null;
  recovers = false;
  inUse = {};
  found = [];
  checked.length = 0;
});

describe("the teams in use", () => {
  it("are the core's word, never worked out here", async () => {
    inUse[""] = [ship];
    adoptTeams(undefined);
    await flush();
    expect(asked).toEqual([""]);
    expect(teams.file).toBeUndefined();
    expect(teams.inUse.map((team) => team.name)).toEqual(["Ship with checks"]);
    expect(teamsSettings()).toEqual({});
  });

  it("fall back to the file's own where the core cannot say", async () => {
    adoptTeams([ship]);
    await flush();
    expect(teams.inUse).toEqual([ship]);
    expect(teamsSettings()).toEqual({ teams: [ship] });
  });

  it("are read for a project on their own", async () => {
    inUse["/p"] = [ship];
    expect(teamsFor("/p")).toEqual([]);
    await loadProjectTeams("/p");
    expect(teamsFor("/p")).toEqual([ship]);
    await loadProjectTeams("/gone");
    expect(teamsFor("/gone")).toEqual([]);
  });

  it("are found by name in any case", async () => {
    inUse[""] = [ship];
    await loadTeams();
    expect(teamByName(" ship WITH checks")?.name).toBe("Ship with checks");
    expect(teamByName("Other")).toBeUndefined();
  });

  const line = (over: Partial<Team>) => teamSummary({ name: "T", members: [], gates: [], ...over });

  it("say who builds and who approves, each agent once", () => {
    expect(line({ build: "Developer", gates: [{ who: "Reviewer", when: "change" }] })).toBe("Developer builds, Reviewer approves");
    expect(
      line({
        gates: [
          { who: "Reviewer", when: "change" },
          { who: "Security reviewer", when: "plan" },
          { who: "security reviewer", when: "change" },
        ],
      }),
    ).toBe("Lead builds, Security reviewer and Reviewer approve");
    expect(line({ build: "Developer", gates: ["A", "B", "C"].map((who) => ({ who, when: "change" })) })).toBe(
      "Developer builds, 3 agents approve",
    );
  });

  it("say that not everyone always approves, where one is asked only for some paths", () => {
    const some = { who: "Cloud architect", when: "change", touches: ["infra/**"] } as const;
    const team = (...gates: Team["gates"]) => line({ build: "Developer", gates });
    expect(team({ ...some, touches: [...some.touches] }, { who: "A", when: "plan" }, { who: "B", when: "change" })).toBe(
      "Developer builds, up to 3 agents approve",
    );
    expect(team({ ...some, touches: [...some.touches] })).toBe("Developer builds, Cloud architect approves some changes");
    expect(team({ ...some, when: "plan", touches: [...some.touches] })).toBe("Developer builds, Cloud architect approves some plans");
    // Two approvals of the change by one agent: the one of every change
    // counts, whichever comes first.
    for (const gates of [
      [{ ...some, touches: [...some.touches] }, { who: "Cloud architect", when: "change" }],
      [{ who: "Cloud architect", when: "change" }, { ...some, touches: [...some.touches] }],
    ] as Team["gates"][])
      expect(team(...gates)).toBe("Developer builds, Cloud architect approves");
    // Asked about every plan, but only some changes: the line is of the change.
    for (const gates of [
      [{ who: "cloud architect", when: "plan" }, { ...some, touches: [...some.touches] }],
      [{ ...some, touches: [...some.touches] }, { who: "cloud architect", when: "plan" }],
    ] as Team["gates"][])
      expect(team(...gates)).toBe("Developer builds, cloud architect approves some changes");
    expect(team({ who: "Cloud architect", when: "plan" }, { ...some, touches: [...some.touches] }, { who: "B", when: "change" })).toBe(
      "Developer builds, up to 2 agents approve",
    );
    // Asked about every change as well, the agent always approves.
    expect(team({ ...some, when: "plan", touches: [...some.touches] }, { who: "Cloud architect", when: "change" })).toBe(
      "Developer builds, Cloud architect approves",
    );
  });

  it("say it is the plan that is approved, where nobody approves the change", () => {
    const team = (...gates: Team["gates"]) => line({ build: "Developer", gates });
    const plan = (who: string, touches?: string[]) => ({ who, when: "plan", ...(touches ? { touches } : {}) }) as Team["gates"][number];
    expect(team(plan("Reviewer"))).toBe("Developer builds, Reviewer approves the plan");
    expect(team(plan("A"), plan("B"))).toBe("Developer builds, A and B approve the plan");
    expect(team(plan("A"), plan("B"), plan("C"))).toBe("Developer builds, 3 agents approve the plan");
    expect(team(plan("A"), plan("B", ["infra/**"]))).toBe("Developer builds, up to 2 agents approve the plan");
    for (const gates of [[plan("A"), plan("A", ["infra/**"])], [plan("A", ["infra/**"]), plan("A")]])
      expect(team(...gates)).toBe("Developer builds, A approves the plan");
    expect(team(plan("Reviewer"), { who: "Reviewer", when: "change" })).toBe("Developer builds, Reviewer approves");
  });

  it("say who plans where nobody approves and it is not the lead", () => {
    expect(line({ plan: "Researcher", build: "Developer" })).toBe("Researcher plans, Developer builds");
    expect(line({ plan: "Developer", build: "Developer" })).toBe("Developer plans and builds");
    expect(line({ build: "Developer" })).toBe("Developer builds");
    expect(line({})).toBe("Lead builds");
  });

  it("are found by name, and all of them by the word team", () => {
    for (const typed of ["te", "team", "Teams ", "quick fix team", "quick team", "team quick", "fix  quick", "fix"]) expect(teamMatches("Quick fix", typed)).toBe(true);
    for (const typed of ["am", "steam", "team ship", "ship"]) expect(teamMatches("Quick fix", typed)).toBe(false);
  });
});

describe("a team kept", () => {
  it("writes the whole list as the file's own the first time", async () => {
    inUse[""] = [ship];
    await loadTeams();
    const said = await saveTeam({ name: " Quick ", members: [{ agent: "Builder" }], gates: [] }, null);
    expect(said).toEqual([]);
    expect(sent).toEqual([{ teams: [ship, { name: "Quick", members: [{ agent: "Builder" }], gates: [] }] }]);
    expect(teams.file?.map((team) => team.name)).toEqual(["Ship with checks", "Quick"]);
  });

  it("replaces the one edited in its place, keeping what the window does not know", async () => {
    const odd = { ...ship, lead: { agent: "Lead" }, later: 1 } as Team;
    inUse[""] = [odd, { name: "B", members: [{ agent: "X" }], gates: [] }];
    await loadTeams();
    const draft = JSON.parse(JSON.stringify(odd)) as Team;
    draft.name = "Ship";
    draft.gates.pop();
    expect(await saveTeam(draft, "Ship with checks")).toEqual([]);
    const kept = (sent[0] as { teams: Team[] }).teams;
    expect(kept.map((team) => team.name)).toEqual(["Ship", "B"]);
    expect(kept[0]).toMatchObject({ lead: { agent: "Lead" }, later: 1, gates: [{ who: "Planner", when: "plan" }] });
  });

  it("is removed by name", async () => {
    inUse[""] = [ship];
    await loadTeams();
    removeTeam("Ship with checks");
    expect(sent).toEqual([{ teams: [] }]);
    expect(teamsSettings()).toEqual({ teams: [] });
  });

  it("goes back, and says why, when the core refuses to keep it", async () => {
    inUse[""] = [ship];
    await loadTeams();
    refusal = "The settings file is read only.";
    await saveTeam({ name: "A", members: [{ agent: "X" }], gates: [] }, null);
    await flush();
    expect(teams.refused).toBe("Not kept: The settings file is read only.");
    expect(teams.inUse).toEqual([ship]);
    expect(teams.file).toBeUndefined();
    refusal = null;
    removeTeam("Ship with checks");
    expect(teams.refused).toBeNull();
  });

  it("says nothing of a refused change a later kept one has taken the place of", async () => {
    const answers: ((refusal: string | null) => void)[] = [];
    held = answers;
    await saveTeam({ name: "A", members: [{ agent: "X" }], gates: [] }, null);
    await saveTeam({ name: "B", members: [{ agent: "X" }], gates: [] }, null);
    answers[1](null);
    answers[0]("No.");
    await flush();
    expect(teams.refused).toBeNull();
    expect(teams.inUse.map((team) => team.name)).toEqual(["A", "B"]);
  });

  it("is left to the settings going back when they do", async () => {
    recovers = true;
    refusal = "No.";
    await saveTeam({ name: "A", members: [{ agent: "X" }], gates: [] }, null);
    await flush();
    expect(teams.refused).toBe("Not kept: No.");
    expect(teams.inUse.map((team) => team.name)).toEqual(["A"]);
  });
});

describe("what a team is held to", () => {
  const one = (change: Partial<Team> = {}): Team => ({ name: "T", members: [{ agent: "A" }], gates: [], ...change });

  it("is the core's word, asked with the team it replaces and the open folders", async () => {
    found = [
      { text: "A team needs an agent.", quiet: false },
      { text: "No file in the open projects matches infra/** yet.", quiet: true },
    ];
    expect(await checkTeam(one({ members: [] }), "T", ["/p"])).toEqual(found);
    expect(checked).toEqual([{ draft: one({ members: [] }), editing: "T", folders: ["/p"] }]);
  });

  it("needs a name before the core is asked", async () => {
    expect(await checkTeam(one({ name: "  " }), null, [])).toEqual([{ text: "A team needs a name.", quiet: false }]);
    expect(checked).toEqual([]);
  });

  it("is not saved while the core finds what keeps it from being", async () => {
    found = [{ text: "There is already a team called Ship with checks.", quiet: false }];
    expect(await saveTeam(one(), null)).toEqual(found);
    expect(sent).toEqual([]);
  });

  it("is saved with only hints", async () => {
    found = [{ text: "No file in the open projects matches a/** yet.", quiet: true }];
    expect(refuses(found)).toBe(false);
    expect(await saveTeam(one(), null, ["/p"])).toEqual(found);
    expect(sent).toEqual([{ teams: [one()] }]);
  });

  it("is not saved when it cannot be checked, which says so", async () => {
    found = "unreachable";
    const said = await saveTeam(one(), null);
    expect(said).toEqual([{ text: "The team could not be checked: no core", quiet: false }]);
    expect(refuses(said)).toBe(true);
    expect(sent).toEqual([]);
  });

  it("splits a gate's paths on commas and spaces", () => {
    expect(globsOf(" infra/**, docs/*.md  src/a ")).toEqual(["infra/**", "docs/*.md", "src/a"]);
  });
});

describe("a team's rounds", () => {
  beforeEach(() => reset());

  it("are a gate's own, else its team's, else three", () => {
    expect(teamRounds(ship)).toBe(3);
    expect(gateRounds(ship, ship.gates[1])).toBe(3);
    const set: Team = { ...ship, rounds: 5, gates: [ship.gates[0], { ...ship.gates[1], rounds: 1 }] };
    expect(teamRounds(set)).toBe(5);
    expect(gateRounds(set, set.gates[0])).toBe(5);
    expect(gateRounds(set, set.gates[1])).toBe(1);
  });

  it("use only a whole number from one to ten, which a file may not hold", () => {
    expect([1, 10, 0, 11, 2.5, "3", null, undefined].map(roundsIn)).toEqual([1, 10, null, null, null, null, null, null]);
    expect(teamRounds({ ...ship, rounds: 40 })).toBe(3);
    expect(roundsText(1)).toBe("1 round");
    expect(roundsText(4)).toBe("4 rounds");
  });

  it("say where they came from while the team is still made from a workflow", () => {
    const review = (limit: number) => ({ kind: "review", name: `Look ${limit}`, models: [], reviewerApproves: true, orchestratorAgrees: false, backTo: "Work", limit });
    const before = workflows.list;
    workflows.list = [
      { name: "Build and review", steps: [{ kind: "work", name: "Work", models: [], parallel: 1 }, review(3), review(1)] } as unknown as Workflow,
    ];
    const made: Team = { name: "Build and review", members: [], gates: [{ who: "Reviewer", when: "change" }], rounds: 4 };
    expect(roundsFromWorkflow(made)).toEqual({ workflow: "Build and review", limit: 3 });
    // Rounds the user changed since, a team of another name, or teams that
    // are the file's own say nothing.
    expect(roundsFromWorkflow({ ...made, rounds: 6 })).toBeNull();
    expect(roundsFromWorkflow({ ...made, name: "Other" })).toBeNull();
    adoptTeams([made]);
    expect(roundsFromWorkflow(made)).toBeNull();
    workflows.list = before;
  });
});
