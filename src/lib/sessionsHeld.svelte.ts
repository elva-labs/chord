/**
 * What the window tells its core of each session it holds for another
 * device of the account that follows it, such as a phone: the account's
 * sync row, with the session's run, model, mode, whether it is unread, a
 * terminal, what it waits on, and the effort, Codex profile and reading
 * only another device starts it again on. Read marks are shared: a session another
 * device read is marked read here, unless it had a turn after the one the
 * mark names, and a session of a project on another machine read here is
 * marked read there.
 */

import { core, type SessionHereRow } from "$lib/core";
import { hostOf } from "$lib/remotePath";
import { rowOf } from "$lib/elsewhere.svelte";
import { effortNow, modeNow, readsOnlyNext, runIdOf, waitsOn } from "$lib/integrated.svelte";
import { lastActive, markRead, sessions, type Session } from "$lib/sessions.svelte";

/** The tokens of sessions of projects on other machines marked read here
    because their machine said so, which are not sent back to it. */
const heard = new Set<string>();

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
    effort: effortNow(session),
    profile: session.profile,
    readsOnly: readsOnlyNext(session),
  };
}

/** Marks read each session another device read, as the core says, unless
    it had a turn after the one the mark names. Answers the way to stop. */
export async function followReadMarks(): Promise<() => void> {
  try {
    return await core().onSessionsHeldRead(({ token, turn }) => {
      const session = sessions.all.find((candidate) => candidate.token === token);
      if (session === undefined) return;
      if (turn !== null && turn !== undefined && lastActive(session) > turn) return;
      if (session.unread && hostOf(session.project) !== null) heard.add(token);
      markRead(session.key);
    });
  } catch {
    return () => {};
  }
}

/** Sends the machine a session runs on the read mark when a session of a
    project on another machine is read here, naming the last turn the
    window saw by when it was. A mark that machine sent is not sent back.
    Answers the way to stop. */
export function shareReadMarks(): () => void {
  const unread = new Set<string>();
  return $effect.root(() => {
    $effect(() => {
      for (const session of sessions.all) {
        if (hostOf(session.project) === null) continue;
        if (session.unread) {
          unread.add(session.key);
          continue;
        }
        if (!unread.delete(session.key) || heard.delete(session.token)) continue;
        core()
          .sessionsHeldRead(session.project, session.token, lastActive(session))
          .catch(() => {});
      }
    });
  });
}
