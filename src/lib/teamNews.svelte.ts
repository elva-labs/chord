import { windowStorage } from "$lib/windowStorage";
import { untrack } from "svelte";
import { core } from "$lib/core";
import { onRunMoved } from "$lib/runs.svelte";
import { byToken, isLive, sessions, type Session } from "$lib/sessions.svelte";
import { switches } from "$lib/switches.svelte";
import { teamByName, teams } from "$lib/teams.svelte";

/**
 * What the lead of a team's run has not heard of the agents its run may
 * start.
 *
 * A run takes its agents from its team as the settings have it, so the user
 * may add and remove some while the run goes. What each lead knows is kept
 * by its token: the agents its run had when the window first read it, and
 * from then on those it was last told of. The news is how the run's agents
 * differ from that, so an agent added and taken out again before the lead
 * hears is none. The conductor tells it, with the news of the sessions the
 * lead started.
 *
 * The settings are read first, and the run only where they differ from
 * what the lead knows: the core's word on the run is what is told, so a
 * lead never hears of an agent the core would refuse it.
 */

/** What a lead knows, or may start now, of its run's agents. */
interface Agents {
  team: string;
  agents: string[];
}

export interface TeamNews extends Agents {
  added: string[];
  removed: string[];
  /** When the window saw the change. */
  at: number;
  /** The run stands handed over, so the lead is not woken for it. */
  quiet: boolean;
}

const KEY = "chord.leadAgents";

const leads = $state({
  known: {} as Record<string, Agents>,
  now: {} as Record<string, { agents: string[]; at: number; quiet: boolean }>,
});

/** The last read asked for each lead: an older answer is dropped. */
const latest = new Map<string, number>();
let reads = 0;

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();
const without = (list: string[], others: string[]) => list.filter((one) => !others.some((other) => same(one, other)));
const differ = (a: string[], b: string[]) => without(a, b).length > 0 || without(b, a).length > 0;

function save() {
  try {
    windowStorage.setItem(KEY, JSON.stringify(leads.known));
  } catch {
    // Non-fatal: a window that comes back takes the agents as they are then
    // for known.
  }
}

/** Reads what each lead knew when the window before went. A record that
    does not read is none. */
export function loadTeamNews() {
  leads.known = {};
  leads.now = {};
  try {
    const stored: unknown = JSON.parse(windowStorage.getItem(KEY) ?? "{}");
    if (typeof stored !== "object" || stored === null) return;
    for (const [token, entry] of Object.entries(stored)) {
      const { team, agents } = (entry ?? {}) as Record<string, unknown>;
      if (typeof team === "string" && Array.isArray(agents) && agents.every((agent) => typeof agent === "string"))
        leads.known[token] = { team, agents };
    }
  } catch {
    // Nothing known, then.
  }
}

/** A lead gone from the window, or from its project, has no one to tell. */
export function forgetTeamNews(token: string) {
  latest.delete(token);
  delete leads.now[token];
  if (leads.known[token] === undefined) return;
  delete leads.known[token];
  save();
}

/** Reads whether the run a session leads has other agents than the lead
    knows of. */
async function look(session: Session) {
  const { token, project, team } = session;
  if (team === null) {
    forgetTeamNews(token);
    return;
  }
  const read = ++reads;
  latest.set(token, read);
  const stale = () => latest.get(token) !== read || byToken(token)?.team !== team;
  try {
    const before = leads.known[token];
    if (before !== undefined && same(before.team, team)) {
      const current = teamByName(team, await core().teamsInUse(project));
      if (stale()) return;
      // A team gone from the settings leaves its run the agents it has, so
      // only whether the run still stands is left to ask, for news waiting.
      if (current === undefined && leads.now[token] === undefined) return;
      if (current !== undefined && !differ(current.members.map((member) => member.agent), before.agents)) {
        delete leads.now[token];
        return;
      }
    }
    const state = await core().runState(project, token);
    if (stale()) return;
    if (state == null || state.run.lead !== token) {
      delete leads.now[token];
      return;
    }
    const agents = state.run.team.members.map((member) => member.agent);
    const known = leads.known[token];
    if (known === undefined || !same(known.team, team)) {
      leads.known[token] = { team, agents };
      delete leads.now[token];
      save();
      return;
    }
    const was = leads.now[token];
    const at = was !== undefined && !differ(was.agents, agents) ? was.at : Date.now();
    leads.now[token] = { agents, at, quiet: state.handedOver != null };
  } catch {
    // Not known now: the next change or turn looks again.
  }
}

/** Looks at each running lead's agents again when the teams change, when a
    turn of the lead's begins or ends, and when a row begins or stops
    leading. Runs inside the caller's effect root. */
export function watchTeamNews() {
  void teams.inUse;
  const rows = sessions.all.filter((session) => {
    void session.working;
    void session.team;
    return isLive(session);
  });
  untrack(() => {
    for (const row of rows) if (row.team !== null || leads.known[row.token] !== undefined) void look(row);
  });
}

/** How the agents the run led under `token` may start differ from those its
    lead knows; null where they do not, and while agents are switched off. */
export function teamNews(token: string): TeamNews | null {
  const known = leads.known[token];
  const now = leads.now[token];
  if (!switches.agents || known === undefined || now === undefined || !differ(known.agents, now.agents)) return null;
  return {
    team: known.team,
    agents: [...now.agents],
    added: without(now.agents, known.agents),
    removed: without(known.agents, now.agents),
    at: now.at,
    quiet: now.quiet,
  };
}

/** The lead was told the news. Answers with what takes that back, should it
    never reach the lead. */
export function toldTeamNews(token: string, news: TeamNews): () => void {
  const before = leads.known[token];
  if (before === undefined || !same(before.team, news.team)) return () => {};
  const told: Agents = { team: before.team, agents: news.agents };
  leads.known[token] = told;
  save();
  return () => {
    const known = leads.known[token];
    if (known === undefined || !same(known.team, told.team) || differ(known.agents, told.agents)) return;
    leads.known[token] = { team: before.team, agents: [...before.agents] };
    leads.now[token] ??= { agents: [...told.agents], at: news.at, quiet: news.quiet };
    save();
  };
}

// The run of a lead just started is known once the core says it began, and
// news waiting for a lead goes with its run when the core says it moved.
onRunMoved((lead) => {
  const row = byToken(lead);
  if (row !== null && (leads.known[lead] === undefined || leads.now[lead] !== undefined)) void look(row);
});

/** Test seam. */
export function resetTeamNews() {
  leads.known = {};
  leads.now = {};
  latest.clear();
}
