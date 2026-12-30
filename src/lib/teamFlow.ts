import type { HarnessId, Team, TeamGate, TeamModel } from "$lib/core";
import { modelLabel } from "$lib/models";

/**
 * A team read as its flow, in the order the work happens: Lead, Plan, the
 * approvals of the plan, Build, the approvals of the change, Hand over.
 * The same rows preview a team before it is picked and stand for it before
 * the first message; "Can also call" names the members with no step.
 */

export type FlowStep = "lead" | "plan" | "build" | "approves" | "hand";

export interface FlowRow {
  step: FlowStep;
  /** Who does it, as the row says it; empty for Hand over. */
  who: string;
  /** The model it starts on, as a person says it, where the team gives one. */
  model: string | null;
  /** The paths an approval is limited to, where it is. */
  touches: string[];
}

export interface Flow {
  rows: FlowRow[];
  /** Members the lead may call that have no step. */
  also: string[];
}

/** One stop on the one-line track: a step with who does it, or a number of
    approvals. */
export type TrackStop = { kind: "step"; name: string; who: string | null } | { kind: "approves"; when: TeamGate["when"]; count: number };

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

function firstModel(models: TeamModel[] | undefined): string | null {
  const first = models?.find((model) => model.model.trim() !== "");
  return first === undefined ? null : modelLabel(first.harness as HarnessId, first.model);
}

function memberModel(team: Team, title: string): string | null {
  return firstModel(team.members.find((member) => same(member.agent, title))?.models);
}

function approves(gate: TeamGate): FlowRow {
  return { step: "approves", who: gate.who, model: null, touches: gate.touches ?? [] };
}

/** Whom the person talks to while the team works, and when it is done. */
export function leadWords(team: Team): string {
  return team.gates.length === 0 ? "You talk to the lead." : "You talk to the lead. It hands over when everyone has approved.";
}

/** The team's flow, top to bottom. The session it is picked for leads it,
    which the Lead row says where no agent leads. */
export function flowOf(team: Team): Flow {
  const leadAgent = team.lead?.agent?.trim() || null;
  const planner = team.plan?.trim() || null;
  const builder = team.build?.trim() || null;
  const rows: FlowRow[] = [
    { step: "lead", who: leadAgent ?? "This session", model: firstModel(team.lead?.models), touches: [] },
    { step: "plan", who: planner ?? "Lead", model: planner === null ? null : memberModel(team, planner), touches: [] },
    ...team.gates.filter((gate) => gate.when === "plan").map(approves),
    { step: "build", who: builder ?? "Lead", model: builder === null ? null : memberModel(team, builder), touches: [] },
    ...team.gates.filter((gate) => gate.when === "change").map(approves),
    { step: "hand", who: "", model: null, touches: [] },
  ];
  const named = [planner, builder, ...team.gates.map((gate) => gate.who)].filter((who): who is string => who !== null);
  const also = team.members.map((member) => member.agent).filter((agent) => !named.some((who) => same(who, agent)));
  return { rows, also };
}

/** The flow as one line: Plan with who plans, the approvals of the plan,
    Build with who builds, the approvals of the change, Hand over. */
export function trackOf(team: Team): TrackStop[] {
  const count = (when: TeamGate["when"]) => team.gates.filter((gate) => gate.when === when).length;
  const stops: TrackStop[] = [{ kind: "step", name: "Plan", who: team.plan?.trim() || "Lead" }];
  if (count("plan") > 0) stops.push({ kind: "approves", when: "plan", count: count("plan") });
  stops.push({ kind: "step", name: "Build", who: team.build?.trim() || "Lead" });
  if (count("change") > 0) stops.push({ kind: "approves", when: "change", count: count("change") });
  stops.push({ kind: "step", name: "Hand over", who: null });
  return stops;
}

/** What a step is called on its row. */
export const STEP_NAMES: Record<FlowStep, string> = {
  lead: "Lead",
  plan: "Plan",
  build: "Build",
  approves: "Approves",
  hand: "Hand over",
};
