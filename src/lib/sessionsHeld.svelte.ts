/**
 * What the window tells its core of each session it holds for another
 * device of the account that follows it, such as a phone: the account's
 * sync row, with the session's run, model, mode, whether it is unread, a
 * terminal, and what it waits on. Read marks are shared: a session another
 * device read is marked read here.
 */

import { core, type SessionHereRow } from "$lib/core";
import { rowOf } from "$lib/elsewhere.svelte";
import { modeNow, runIdOf, waitsOn } from "$lib/integrated.svelte";
import { markRead, sessions, type Session } from "$lib/sessions.svelte";

/** What the core is told of a session this window holds. */
export function heldRowOf(session: Session): SessionHereRow {
  return {
    ...rowOf(session),
    run: runIdOf(session),
    model: session.runsOn ?? session.model,
    mode: modeNow(session),
    unread: session.unread,
    terminal: session.kind !== "integrated",
    waits: waitsOn(session),
  };
}

/** Marks read each session another device read, as the core says. Answers
    the way to stop. */
export async function followReadMarks(): Promise<() => void> {
  try {
    return await core().onSessionsHeldRead(({ token }) => {
      const session = sessions.all.find((candidate) => candidate.token === token);
      if (session !== undefined) markRead(session.key);
    });
  } catch {
    return () => {};
  }
}
