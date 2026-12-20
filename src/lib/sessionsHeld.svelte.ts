/**
 * What the window tells its core of each session it holds for another
 * device of the account that follows it, such as a phone: the account's
 * sync row, with the session's run, model, mode, whether it is unread, a
 * terminal, what it waits on and for, and the effort, Codex profile and reading
 * only another device starts it again on.
 *
 * Read marks are shared. A session another device read is marked read
 * here, unless it had a turn after the one the mark names. A session of a
 * project on another machine read here is marked read there, the mark
 * naming its last turn as that machine last told it, by that machine's
 * clock; and one that machine says was read there is marked read here.
 */

import { core, type SessionHereRow, type SessionsHeldChanges } from "$lib/core";
import { hostOf } from "$lib/remotePath";
import { rowOf } from "$lib/elsewhere.svelte";
import { effortNow, modeNow, readsOnlyNext, runIdOf, waitsFor, waitsOn } from "$lib/integrated.svelte";
import { checkRestoredWaiting, lastActive, markRead, markUnread, sessions, type Session } from "$lib/sessions.svelte";

/** The tokens of sessions of projects on other machines marked read here
    because their machine said so, which are not sent back to it. */
const heard = new Set<string>();

/** Each session of another machine as that machine last told it, by
    `theirKey`: when it last had a turn, by that machine's clock or null where it
    did not say, and whether it was unread there. */
const theirs = new Map<string, { lastTurn: number | null; unread: boolean }>();

function theirKey(host: string, token: string): string {
  return `${host} ${token}`;
}

/** What the core is told of a session this window holds. */
export function heldRowOf(session: Session): SessionHereRow {
  return {
    ...rowOf(session),
    run: runIdOf(session),
    model: session.runsOn ?? session.model,
    mode: modeNow(session),
    unread: session.unread,
    ...(session.unread ? {} : { seenTurn: session.seenTurn }),
    terminal: session.kind !== "integrated",
    waits: waitsOn(session),
    waitsFor: waitsFor(session),
    effort: effortNow(session),
    profile: session.profile,
    readsOnly: readsOnlyNext(session),
  };
}

/** Marks read each session another device read, as the core of the
    machine it runs on says, unless it had a turn after the one the mark
    names by that machine's clock, and each session of another machine
    that machine says was read there. Answers the way to stop. */
export async function followReadMarks(): Promise<() => void> {
  const stops: (() => void)[] = [];
  try {
    stops.push(
      await core().onSessionsHeldRead(({ token, turn, host }) => {
        const session = sessions.all.find(
          (candidate) => candidate.token === token && hostOf(candidate.project) === (host ?? null),
        );
        if (session === undefined) return;
        if (turn !== null && turn !== undefined && (lastTurnOf(session, host) ?? turn) > turn) return;
        readHere(session);
      }),
    );
    stops.push(await core().onSessionsHeldUnread(({ token, host }) => {
      const session = sessions.all.find((candidate) => candidate.token === token && hostOf(candidate.project) === (host ?? null));
      if (session) markUnread(session.key);
    }));
    stops.push(await core().onSessionsHeld(heardFrom));
    stops.push(
      await core().onRemoteState((news) => {
        if (news.state === "connected" && !news.resumed) forget(news.host);
      }),
    );
  } catch {
    // A core that cannot tell leaves the marks unshared.
  }
  return () => stops.forEach((stop) => stop());
}

/** When a session last had a turn, by the clock of the machine it runs on:
    this one's, or as `host` last told it, null where it did not. */
function lastTurnOf(session: Session, host: string | undefined): number | null {
  if (host === undefined) return lastActive(session);
  return theirs.get(theirKey(host, session.token))?.lastTurn ?? null;
}

/** Drops what `host` told of its sessions, where what it said while this
    window was away was not all sent, so a turn it did not tell is never
    taken for the last. */
function forget(host: string) {
  for (const key of theirs.keys()) if (key.startsWith(theirKey(host, ""))) theirs.delete(key);
}

/** Takes what another machine says of the sessions it holds: when each
    last had a turn, and which were read there since they were unread. A
    machine that keeps no unread, such as one with no window, never marks
    one read this way. */
function heardFrom({ rows, gone, host }: SessionsHeldChanges) {
  // A stored row defaults to read before a window reports its marks.
  // Only an observed transition or an explicit read carries a read here.
  for (const row of rows) {
    if (row.seenTurn == null || row.unread || row.waits != null) continue;
    const session = sessions.all.find((candidate) =>
      candidate.token === row.token && hostOf(candidate.project) === (host ?? null));
    if (session?.unread && (row.lastTurn ?? 0) <= row.seenTurn)
      checkRestoredWaiting(session, row.seenTurn, false, false, readHere);
  }
  if (host === undefined) return;
  for (const token of gone) theirs.delete(theirKey(host, token));
  for (const row of rows) {
    const key = theirKey(host, row.token);
    const was = theirs.get(key);
    theirs.set(key, { lastTurn: row.lastTurn, unread: row.unread });
    if (row.seenTurn != null || row.unread || was?.unread !== true) continue;
    const session = sessions.all.find(
      (candidate) => candidate.token === row.token && hostOf(candidate.project) === host,
    );
    if (session?.unread && row.waits == null && session.needs === null)
      checkRestoredWaiting(session, row.lastTurn, row.unread, false, readHere);
  }
}

/** Marks a session read here as another device said, not sending the mark
    back to the machine it runs on. */
function readHere(session: Session) {
  if (session.unread && hostOf(session.project) !== null) heard.add(session.token);
  markRead(session.key);
}

/** Sends the machine a session runs on the read mark when a session of a
    project on another machine is read here, naming its last turn as that
    machine last told it, or none where it told none: it tells each turn
    that ends while this window listens, so one it did not tell ended
    before. A mark that machine sent is not sent back. Answers the way to
    stop. */
export function shareReadMarks(): () => void {
  const unread = new Set<string>();
  return $effect.root(() => {
    $effect(() => {
      for (const session of sessions.all) {
        const host = hostOf(session.project);
        if (host === null) continue;
        if (session.unread) {
          unread.add(session.key);
          continue;
        }
        if (!unread.delete(session.key) || heard.delete(session.token)) continue;
        core()
          .sessionsHeldRead(session.project, session.token, theirs.get(theirKey(host, session.token))?.lastTurn ?? null)
          .catch(() => {});
      }
    });
  });
}
