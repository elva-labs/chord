import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import type { Team } from "$lib/core";

const persisted: unknown[] = [];
/** What the core says is in use: the list last adopted. */
let inUse: Team[] = [];

vi.mock("$lib/persist", () => ({
  persist: (change: unknown) => {
    persisted.push(change);
    return Promise.resolve(null);
  },
  recovering: () => false,
}));

vi.mock("$lib/core", async (original) => ({
  ...(await original<typeof import("$lib/core")>()),
  core: () => withLoginCore({
    teamsInUse: async () => structuredClone(inUse),
    teamCheck: async () => [],
  }),
}));

import TeamEditor from "$lib/components/TeamEditor.svelte";
import { adoptTeams as adopt, reset, teams } from "$lib/teams.svelte";

function adoptTeams(list: Team[]) {
  inUse = list;
  adopt(structuredClone(list));
}

/**
 * The rounds of a team and of each approval in the team editor: Review
 * rounds under the flow, and a picker on each approval's row, muted while
 * it follows the team.
 */

const SHIP: Team = {
  name: "Ship with checks",
  build: "Developer",
  members: [{ agent: "Researcher" }, { agent: "Developer" }, { agent: "Reviewer" }],
  gates: [
    { who: "Researcher", when: "plan" },
    { who: "Reviewer", when: "change" },
  ],
};

const gateRounds = (at: number) =>
  screen.getAllByTestId("team-gate-rounds").find((button) => button.dataset.gate === String(at))!;

async function pick(opener: HTMLElement, name: string) {
  await fireEvent.click(opener);
  const menu = await screen.findByTestId("team-rounds-menu");
  await fireEvent.click(within(menu).getAllByTestId("team-rounds-option").find((option) => option.textContent?.trim().startsWith(name))!);
}

describe("the team editor's rounds", () => {
  beforeEach(() => {
    reset();
    persisted.length = 0;
    adoptTeams([structuredClone(SHIP)]);
  });

  it("show the team's three on the field and on every approval, muted while they follow it", () => {
    render(TeamEditor, { editing: SHIP.name, project: null, onclose: () => {} });
    expect(screen.getByTestId("team-rounds").textContent?.trim()).toBe("3 rounds");
    for (const at of [0, 1]) {
      expect(gateRounds(at).textContent?.trim()).toBe("3 rounds");
      expect(gateRounds(at).classList.contains("m")).toBe(true);
      expect(gateRounds(at).dataset.own).toBe("false");
    }
    expect(gateRounds(1).getAttribute("aria-label")).toBe("Rounds of Reviewer's approval of the change: 3 rounds, as the team");
  });

  it("set one approval's own, which reads in full weight and is saved on the gate", async () => {
    let kept: string | null = null;
    render(TeamEditor, { editing: SHIP.name, project: null, onclose: (name: string | null) => (kept = name) });
    await pick(gateRounds(1), "5 rounds");
    expect(gateRounds(1).textContent?.trim()).toBe("5 rounds");
    expect(gateRounds(1).classList.contains("m")).toBe(false);
    expect(gateRounds(0).textContent?.trim()).toBe("3 rounds");
    // The team's rounds move the approvals that follow them only.
    await pick(screen.getByTestId("team-rounds"), "4 rounds");
    expect(gateRounds(0).textContent?.trim()).toBe("4 rounds");
    expect(gateRounds(1).textContent?.trim()).toBe("5 rounds");
    await fireEvent.click(screen.getByTestId("team-save"));
    await waitFor(() => expect(kept).toBe(SHIP.name));
    expect(teams.file![0].rounds).toBe(4);
    expect(teams.file![0].gates.map((gate) => gate.rounds)).toEqual([undefined, 5]);
  });

  it("follow the team again from As the team, and write nothing for the team's default", async () => {
    adoptTeams([{ ...structuredClone(SHIP), rounds: 6, gates: [SHIP.gates[0], { ...SHIP.gates[1], rounds: 2 }] }]);
    let kept: string | null = null;
    render(TeamEditor, { editing: SHIP.name, project: null, onclose: (name: string | null) => (kept = name) });
    expect(gateRounds(1).textContent?.trim()).toBe("2 rounds");
    await pick(gateRounds(1), "As the team");
    expect(gateRounds(1).textContent?.trim()).toBe("6 rounds");
    expect(gateRounds(1).classList.contains("m")).toBe(true);
    await pick(screen.getByTestId("team-rounds"), "3 rounds");
    await fireEvent.click(screen.getByTestId("team-save"));
    await waitFor(() => expect(kept).toBe(SHIP.name));
    expect("rounds" in teams.file![0]).toBe(false);
    expect("rounds" in teams.file![0].gates[1]).toBe(false);
  });
});
