/**
 * Which row a session's run, or word of the session, belongs to. A token
 * names a session, but a row the user opened by hand on an earlier
 * conversation has the same one as the session's own row.
 */
import { predecessorOf } from "$lib/goingOn.svelte";
import { handleOf } from "$lib/integrated.svelte";
import { isDetached, sessions, type Session } from "$lib/sessions.svelte";

/** A run, or a row another device tells of. */
export interface Held {
  /** The run it has, by the core's id for it. */
  run?: string | null;
  project: string;
  token: string;
  conversation: string | null;
  /** The conversation it was started from. */
  from?: string | null;
  /** Whether it was opened by hand, where that is said. */
  byHand?: boolean;
}

/** The row of `held`, among those `fits` takes: the one that has the run,
    else the nearest one back from its conversation, else the one on the
    conversation it was started from. One no row has is a
    conversation the session's own row went on to, or that of the row opened
    by hand where it says it is that. */
export function holderOf(held: Held, fits: (row: Session) => boolean = () => true): Session | undefined {
  const { run = null, project, token, conversation, from = null, byHand } = held;
  const rows = sessions.all.filter((row) => row.token === token && row.project === project && fits(row));
  const on = (id: string | null) => (id === null ? undefined : rows.find((row) => row.id === id));
  if (rows.length === 0) return undefined;
  if (run !== null) {
    const running = rows.find((row) => handleOf(row.key) === run || row.ptyId === run);
    if (running) return running;
  }
  const sameKind = (row: Session) => isDetached(row) === (byHand === true);
  const seen = new Set<string>();
  let id = conversation;
  while (id !== null && !seen.has(id)) {
    const row = on(id);
    // A row opened by hand has only what went on from it by hand.
    if (row && (id === conversation || sameKind(row))) return row;
    seen.add(id);
    id = predecessorOf(project, id) ?? null;
  }
  // An explicit start can identify a row before there are links. It
  // cannot claim an earlier row we already passed over.
  const source = on(from);
  if (source && from !== null && !seen.has(from) && (byHand === undefined || sameKind(source))) return source;
  return rows.find(sameKind);
}
