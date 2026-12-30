/**
 * Whether the user turned reading only on or off by hand, for each
 * session: by the row's key while the row is open, and by the
 * conversation's id once it is known, so that a session resumed or
 * reopened, after a restart too, reads only or not as it was left. Turned
 * by hand it goes before what the session's agent says, until another
 * agent is picked. The newest few hundred are kept.
 *
 * Beside it is kept what the agent was last told of it. Where the session
 * now does otherwise, a line ahead of the user's next message says so,
 * once; turned on and off again before one is sent, nothing is said.
 */

import { limitsChanged } from "$lib/limitsChange";
import { windowStorage } from "$lib/windowStorage";

/** What is kept for a session: how it was turned by hand, or null where it
    goes by its agent, and whether the agent was last told that it reads
    only. */
interface Kept {
  hand: boolean | null;
  told: boolean;
}

const KEY = "chord.readsOnly";
const MOST = 500;

const byRow = $state<Record<string, Kept | null>>({});
let byId: Map<string, Kept> | null = null;

function isKept(value: unknown): value is Kept {
  if (typeof value !== "object" || value === null) return false;
  const kept = value as Record<string, unknown>;
  return (kept.hand === null || typeof kept.hand === "boolean") && typeof kept.told === "boolean";
}

function read(): Map<string, Kept> {
  if (byId !== null) return byId;
  byId = new Map();
  try {
    const raw = windowStorage.getItem(KEY);
    const stored: unknown = raw === null ? null : JSON.parse(raw);
    if (Array.isArray(stored))
      for (const entry of stored)
        if (Array.isArray(entry) && typeof entry[0] === "string" && isKept(entry[1])) byId.set(entry[0], entry[1]);
  } catch {
    // None is kept, then: each session goes by its agent.
  }
  return byId;
}

function keepById(id: string, kept: Kept | null) {
  const all = read();
  if (kept === null && !all.has(id)) return;
  all.delete(id);
  if (kept !== null) all.set(id, kept);
  while (all.size > MOST) all.delete(all.keys().next().value as string);
  limitsChanged();
  try {
    windowStorage.setItem(KEY, JSON.stringify([...all]));
  } catch {
    // Non-fatal: the switch does not outlast the window.
  }
}

function keptFor(key: string, id: string | null): Kept | null {
  if (key in byRow) return byRow[key];
  return id === null ? null : (read().get(id) ?? null);
}

function keep(key: string, id: string | null, kept: Kept | null) {
  // Going by its agent, and told of nothing else, there is nothing to keep.
  const next = kept !== null && kept.hand === null && !kept.told ? null : kept;
  byRow[key] = next;
  if (id !== null) keepById(id, next);
}

/** How the row's session was turned by hand, or null where it goes by its
    agent. */
export function readsOnlyByHand(key: string, id: string | null): boolean | null {
  return keptFor(key, id)?.hand ?? null;
}

/** The user turned reading only on or off, and the session took it. With
    `agentWaits` its agent is still to be told of, and so has been told
    nothing of this either. */
export function turnedByHand(key: string, id: string | null, on: boolean, agentWaits: boolean) {
  const told = keptFor(key, id)?.told ?? (agentWaits ? false : !on);
  keep(key, id, { hand: on, told });
}

/** An agent was picked for the row's session, which goes by it from now. */
export function goesByAgent(key: string, id: string | null) {
  const kept = keptFor(key, id);
  if (kept !== null) keep(key, id, { hand: null, told: kept.told });
}

/**
 * What a message of the user's has to tell the agent of reading only,
 * which the session does or not as `now` says: whether a line of its own
 * says it, or null for nothing, and the way to count it as never told.
 * `agentSays` is what an agent's note going with the message says of it,
 * null where none goes. With `afresh` the conversation starts anew and
 * holds nothing of what was told before.
 */
export function tellReadsOnly(
  key: string,
  id: string | null,
  now: boolean,
  agentSays: boolean | null,
  afresh: boolean,
): { line: boolean; back: () => void } | null {
  const kept = keptFor(key, id);
  if (kept === null) return null;
  const told = agentSays === true || (kept.told && !afresh);
  if (now !== kept.told) keep(key, id, { hand: kept.hand, told: now });
  if (told === now && agentSays === null) return null;
  return {
    line: told !== now,
    back: () => {
      const since = keptFor(key, id);
      if (since !== null) keep(key, id, { hand: since.hand, told: kept.told });
      else if (kept.told) keep(key, id, { hand: null, told: true });
    },
  };
}

/** The row's conversation is now known by `id`, where it was known by
    `before`, or by none. */
export function readsOnlyIdentified(key: string, id: string, before: string | null) {
  if (key in byRow) keepById(id, byRow[key]);
  else if (before !== null) {
    const kept = read().get(before);
    if (kept !== undefined) keepById(id, kept);
  }
}

/** The row at `from`, null for one still to be made, moves to the
    conversation `to`: what was turned on the row goes with it, else what is
    kept for `to`, else for `from`. */
export function readsOnlyGoesOn(key: string | null, from: string, to: string) {
  const next = key !== null && key in byRow ? byRow[key] : (read().get(to) ?? read().get(from) ?? null);
  if (key !== null && next !== null) byRow[key] = next;
  keepById(to, next);
}

/** The session at `id` reads only from its next start, as if turned on by
    hand. `told` is whether its agent knows. */
export function holdReadsOnly(key: string | null, id: string, told: boolean) {
  const next = { hand: true, told: told || (keptFor(key ?? "", id)?.told ?? false) };
  if (key !== null) byRow[key] = next;
  keepById(id, next);
}

/** The conversations something is kept for. */
export function turnedConversations(): Iterable<string> {
  return read().keys();
}

/** The row is closed: what was turned stays kept by its conversation. */
export function forgetReadsOnlyRow(key: string) {
  delete byRow[key];
}

/** Test seam: everything forgotten, and read again from the storage. */
export function resetReadsOnly() {
  for (const key of Object.keys(byRow)) delete byRow[key];
  byId = null;
}
