import type { GateWhen, Settings, Team, TeamGate, TeamProblem } from "$lib/core";
import { core } from "$lib/core";
import { persist, recovering } from "$lib/persist";
import { workflows } from "$lib/workflows.svelte";

/**
 * The teams a session can lead: a name, the agents it calls, and who
 * approves the plan and each change. The core says which teams are in use: the settings
 * file's own, or for a file with none, those its workflows give. The
 * window lists those and never works them out. The first change made here
 * writes the whole list as the file's own, and leaves the workflows as
 * they are.
 *
 * A team keeps whatever its entries hold that the window does not know,
 * as the file has it, so a change here writes it back unchanged.
 *
 * The core checks a team being edited and says every rule it breaks; the
 * window says only that a team needs a name.
 */

export const teams = $state({
  /** The settings file's own, or undefined for a file that has none. */
  file: undefined as Team[] | undefined,
  /** The teams in use on this machine, as the core last said. */
  inUse: [] as Team[],
  /** The teams in use where a project is, by project, once read. */
  byProject: {} as Record<string, Team[]>,
  /** Why the last change on the settings page was not kept, while it
      matters. */
  refused: null as string | null,
});

const clone = <T>(value: T): T => JSON.parse(JSON.stringify(value)) as T;

/** The teams' part of the settings: the file's own, where it has them. */
export function teamsSettings(): Pick<Settings, "teams"> {
  return teams.file === undefined ? {} : { teams: clone($state.snapshot(teams.file)) };
}

/** Takes the core's word for the file's teams, and asks it again which
    are in use. */
export function adoptTeams(settings: Settings["teams"] | undefined) {
  teams.file = Array.isArray(settings) ? clone(settings) : undefined;
  if (teams.file !== undefined) teams.inUse = clone(teams.file);
  teams.byProject = {};
  void loadTeams();
}

/** Reads the teams in use on this machine. */
export async function loadTeams() {
  try {
    teams.inUse = await core().teamsInUse("");
  } catch {
    teams.inUse = teams.file === undefined ? [] : clone(teams.file);
  }
}

/** Reads the teams in use where a project is. */
export async function loadProjectTeams(project: string) {
  try {
    teams.byProject[project] = await core().teamsInUse(project);
  } catch {
    teams.byProject[project] = [];
  }
}

/** The teams a lead of the project may be started with, once read. */
export function teamsFor(project: string | null): Team[] {
  return project === null ? teams.inUse : (teams.byProject[project] ?? []);
}

export function teamByName(name: string, list: Team[] = teams.inUse): Team | undefined {
  const wanted = name.trim().toLowerCase();
  return list.find((team) => team.name.trim().toLowerCase() === wanted);
}

/** Who builds and who approves, each agent once: "Developer builds, Reviewer
    approves". Two approvers are named and more are counted, with "up to"
    where one of them is asked only for some paths. An agent that approves
    both the plan and the change is described by its approval of the change,
    and where nobody approves the change, the line says it is the plan that
    is approved. Where nobody approves, it says who plans when that is not
    the lead. */
export function teamSummary(team: Team): string {
  const planner = team.plan?.trim() || "Lead";
  const builder = team.build?.trim() || "Lead";
  /** By agent, whether it is always asked for each kind of approval; null
      for a kind it does not give. */
  const approvers = new Map<string, { who: string; plan: boolean | null; change: boolean | null }>();
  for (const gate of [...team.gates.filter(({ when }) => when === "plan"), ...team.gates.filter(({ when }) => when !== "plan")]) {
    const who = gate.who.trim();
    const approver = approvers.get(who.toLowerCase()) ?? { who, plan: null, change: null };
    const kind = gate.when === "plan" ? "plan" : "change";
    approver[kind] = approver[kind] === true || !gate.touches?.length;
    approvers.set(who.toLowerCase(), approver);
  }
  const all = [...approvers.values()];
  if (all.length === 0) {
    if (planner === "Lead") return `${builder} builds`;
    return planner.toLowerCase() === builder.toLowerCase() ? `${builder} plans and builds` : `${planner} plans, ${builder} builds`;
  }
  const builds = `${builder} builds, `;
  const some = all.some(({ plan, change }) => !(change ?? plan));
  const planOnly = all.every(({ change }) => change === null);
  if (all.length === 1 && some) return `${builds}${all[0].who} approves some ${planOnly ? "plans" : "changes"}`;
  const what = planOnly ? " the plan" : "";
  if (all.length === 1) return `${builds}${all[0].who} approves${what}`;
  if (some) return `${builds}up to ${all.length} agents approve${what}`;
  return `${builds}${all.length === 2 ? `${all[0].who} and ${all[1].who}` : `${all.length} agents`} approve${what}`;
}

/** Whether what is typed finds a team: each word of it in the team's name
    or the start of the word "team", in any order. */
export function teamMatches(name: string, query: string): boolean {
  const own = name.toLowerCase();
  return query
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .every((word) => own.includes(word) || "teams".startsWith(word));
}

/** How many times a gate asks for changes before it waits for the user
    where neither it nor its team sets it, and the most either may set. */
export const ROUNDS = 3;
export const MOST_ROUNDS = 10;

/** Rounds as a team or a gate sets them: a whole number from 1 to 10.
    Anything else, kept from a file, is not used. */
export function roundsIn(value: unknown): number | null {
  return typeof value === "number" && Number.isInteger(value) && value >= 1 && value <= MOST_ROUNDS ? value : null;
}

/** How many times a gate that sets none asks for changes before it waits
    for the user. */
export const teamRounds = (team: Team): number => roundsIn(team.rounds) ?? ROUNDS;

/** How many times the gate asks for changes before it waits for the
    user: its own rounds, else its team's. */
export const gateRounds = (team: Team, gate: TeamGate): number => roundsIn(gate.rounds) ?? teamRounds(team);

/** "1 round", "5 rounds". */
export const roundsText = (rounds: number): string => `${rounds} ${rounds === 1 ? "round" : "rounds"}`;

/** Where a team still made from a workflow took its rounds from: the
    workflow and the most times its reviews could send the work back.
    Null once the teams are the file's own, or where the team's rounds are
    not those the workflow gives. */
export function roundsFromWorkflow(team: Team): { workflow: string; limit: number } | null {
  if (teams.file !== undefined) return null;
  const wanted = team.name.trim().toLowerCase();
  const source = workflows.list.find((workflow) => workflow.name.trim().toLowerCase() === wanted);
  const limits = (source?.steps ?? []).flatMap((step) => (step.kind === "review" ? [step.limit] : []));
  if (source === undefined || limits.length === 0) return null;
  const limit = Math.max(...limits);
  if (teamRounds(team) !== Math.min(limit + 1, MOST_ROUNDS)) return null;
  return { workflow: source.name, limit };
}

export function newTeam(): Team {
  return { name: "", members: [], gates: [] };
}

export function newGate(who: string, when: GateWhen = "change"): TeamGate {
  return { who, when };
}

/** Whether the draft has an agent of this title, in any case. */
export function hasMember(team: Team, title: string): boolean {
  const wanted = title.trim().toLowerCase();
  return team.members.some((member) => member.agent.trim().toLowerCase() === wanted);
}

/** The globs a "touches" field holds, split on commas and spaces. */
export function globsOf(text: string): string[] {
  return text
    .split(/[\s,]+/)
    .map((glob) => glob.trim())
    .filter((glob) => glob !== "");
}

const NO_NAME: TeamProblem = { text: "A team needs a name.", quiet: false };

/**
 * What the core finds with a draft, most important first, the hints that
 * do not keep it from being saved last. `editing` names the team it
 * replaces, or null for a new one; `folders` are where the open projects
 * are, which a gate's paths are matched against. A draft with no name is
 * not sent. A check that cannot be made is itself the problem, so nothing
 * is saved unchecked.
 */
export async function checkTeam(draft: Team, editing: string | null, folders: string[]): Promise<TeamProblem[]> {
  if (draft.name.trim() === "") return [NO_NAME];
  try {
    return await core().teamCheck("", $state.snapshot(draft) as Team, editing, folders);
  } catch (error) {
    const why = error instanceof Error ? error.message : String(error);
    return [{ text: `The team could not be checked: ${why}`, quiet: false }];
  }
}

/** Whether a problem keeps a draft from being saved. */
export function refuses(problems: TeamProblem[]): boolean {
  return problems.some((problem) => !problem.quiet);
}

/** Keeps the draft in place of `editing`, or as a new team last, once the
    core finds nothing that keeps it from being saved. Answers with what it
    found. */
export async function saveTeam(draft: Team, editing: string | null, folders: string[] = []): Promise<TeamProblem[]> {
  const problems = await checkTeam(draft, editing, folders);
  if (refuses(problems)) return problems;
  const kept = { ...clone(draft), name: draft.name.trim() };
  const list = clone($state.snapshot(teams.inUse));
  const at = editing === null ? -1 : list.findIndex((team) => team.name === editing);
  if (at === -1) list.push(kept);
  else list[at] = kept;
  keep(list);
  return problems;
}

export function removeTeam(name: string) {
  keep(clone($state.snapshot(teams.inUse)).filter((team) => team.name !== name));
}

let kept = 0;

/**
 * Makes the list the file's own and sends it, showing it at once. When the
 * core refuses the latest list sent, it goes back to what it was and the
 * window says the change was not kept and why; a later change that is
 * kept clears that. A refused list a later one has taken the place of
 * says nothing. Where the settings go back to what is stored on a
 * refusal, that brings the teams back with them.
 */
function keep(list: Team[]) {
  const before = {
    file: teams.file === undefined ? undefined : clone($state.snapshot(teams.file)),
    inUse: clone($state.snapshot(teams.inUse)),
  };
  const mine = ++kept;
  teams.file = list;
  teams.inUse = clone(list);
  teams.refused = null;
  void Promise.resolve(persist({ teams: clone(list) }, { quiet: true })).then((refused) => {
    if (refused === null || refused === undefined || mine !== kept) return;
    teams.refused = `Not kept: ${refused}`;
    if (recovering()) return;
    teams.file = before.file;
    teams.inUse = before.inUse;
  });
}

/** Test seam. */
export function reset() {
  teams.file = undefined;
  teams.inUse = [];
  teams.byProject = {};
  teams.refused = null;
}
