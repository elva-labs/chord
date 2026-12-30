/**
 * What limits a session as its row moves from one conversation to another:
 * reading only, and the permission mode. The session keeps the narrower of
 * what is known for each of the two, so moving on never lets it do more.
 *
 * Reading only is known by the window's own record, where it was turned by
 * hand or goes by the session's agent, and by what the core of the project's
 * machine keeps of its own runs.
 */
import type { HarnessId } from "$lib/core";
import { wholeLineageOf } from "$lib/goingOn.svelte";
import { followLimits } from "$lib/limitsChange";
import { modeGoesOn, narrowerOf } from "$lib/modeFit";
import { holdReadsOnly, readsOnlyByHand, readsOnlyGoesOn, turnedConversations } from "$lib/readsOnly.svelte";
import { hostOf } from "$lib/remotePath";
import { agentConversations, agentGoesOn, agentOfRow } from "$lib/sessionAgents.svelte";
import { keepMode, keepMost, modeOf, modesKept, mostOf } from "$lib/sessionModes";
import { switches } from "$lib/switches.svelte";

/** Whether each conversation last ran reading only, as each machine's core
    keeps it. */
const ranReading = new Map<string | null, Readonly<Record<string, boolean>>>();

export function takeStoredReadsOnly(host: string | null, kept: Record<string, boolean> | undefined) {
  ranReading.set(host, kept ?? {});
}

/** Whether a session starts reading only by the window's own record, or
    undefined where that says nothing. No row has the empty key. */
function reads(id: string, key = ""): boolean | undefined {
  return readsOnlyByHand(key, id) ?? (switches.agents ? agentOfRow(key, id)?.readsOnly : undefined);
}

interface Moving {
  /** The row that moves, or null for one still to be made. */
  key: string | null;
  project: string;
  from: { id: string; agent: HarnessId; mode?: string | null };
  to: { id: string; agent: HarnessId };
  /** Whether the run the row takes up reads only, or null where it does
      only as a precaution. The mode is then that run's own. */
  running?: boolean | null;
  /** Keep the row's own agent and switches when only comparing limits. */
  comparing?: boolean;
}

/** Keeps for `to` the limits of the session that moves to it from `from`. */
export function limitsGoOn({ key, project, from, to, running, comparing }: Moving) {
  if (from.id === to.id) return;
  const known = (id: string) => reads(id) ?? ranReading.get(hostOf(project))?.[id];
  const before = comparing ? known(from.id) : reads(from.id, key ?? "") ?? known(from.id);
  const own = running ?? known(to.id);
  let limited = before === true || own === true;
  if (!limited && own === undefined) {
    // Nothing says it of this one: what went between the two does.
    const passed = new Set(before === undefined ? [] : wholeLineageOf(from.id, project));
    limited = wholeLineageOf(to.id, project).some((id) => !passed.has(id) && known(id) === true);
  }
  if (running === undefined) {
    const kept = modeOf(to.id);
    const next = modeGoesOn(from.agent, from.mode ?? modeOf(from.id) ?? mostOf(from.id), to.agent, kept);
    if (next.mode !== kept) keepMode(to.id, next.mode, true);
    else if (next.most !== undefined) keepMost(to.id, narrowerOf(to.agent, next.most, mostOf(to.id)) ?? next.most);
    limited ||= next.readsOnly;
  }
  if (!comparing) {
    agentGoesOn(key, from.id, to.id);
    readsOnlyGoesOn(key, from.id, to.id);
  }
  if (limited && reads(to.id, key ?? "") !== true) holdReadsOnly(key, to.id, running === true);
}

/** What limits each conversation, for the core, which starts one without
    this window when another device asks. */
export function limitRecords(): Record<string, { readsOnly?: boolean; mode?: string; most?: string }> {
  followLimits();
  const ids = new Set([...turnedConversations(), ...agentConversations(), ...modesKept()]);
  return Object.fromEntries(
    [...ids].flatMap((id) => {
      const readsOnly = reads(id), mode = modeOf(id), most = mostOf(id);
      if (readsOnly === undefined && mode === null && most === null) return [];
      return [[id, { ...(readsOnly === undefined ? {} : { readsOnly }), ...(mode === null ? {} : { mode }), ...(most === null ? {} : { most }) }]];
    }),
  );
}
