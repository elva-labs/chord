import type { Team } from "$lib/core";

/**
 * The teams Chord ships, as the core gives them to a fresh install,
 * smallest first. With no teams in use, the Agents tab offers each to add
 * in place of an empty form.
 */
export const STARTERS: readonly Team[] = [
  {
    name: "Solo with a review",
    members: [{ agent: "Reviewer" }],
    gates: [{ who: "Reviewer", when: "change" }],
  },
  {
    name: "Quick fix",
    build: "Developer",
    members: [{ agent: "Developer" }, { agent: "Reviewer" }],
    gates: [{ who: "Reviewer", when: "change" }],
  },
  {
    name: "Ship with checks",
    build: "Developer",
    members: [
      { agent: "Researcher" },
      { agent: "Developer" },
      { agent: "Tester" },
      { agent: "Security reviewer" },
      { agent: "Reviewer" },
      { agent: "Cloud architect" },
    ],
    gates: [
      { who: "Security reviewer", when: "plan" },
      { who: "Cloud architect", when: "plan", touches: ["infra/**"] },
      { who: "Security reviewer", when: "change" },
      { who: "Reviewer", when: "change" },
    ],
  },
];
