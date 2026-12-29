/**
 * Whether a session the user moved into Earlier stands there now, which the
 * sessions list and go to both ask here, so a row the list draws among the
 * active ones is one go to lists.
 *
 * One moved there stands out of it while it or a session it started asks
 * or is unread, and goes back once that is over unless it was active since
 * the move. A session it started that only works does not hold it.
 */

import { continuing } from "$lib/continuing.svelte";
import { inEarlier } from "$lib/earlier.svelte";
import { activeAt, needs, running, type Listed } from "$lib/machineGroups";
import { movedAwayOf, movedHost } from "$lib/movedAway.svelte";
import { childrenOf, isAsking, isPutAway, parentOf } from "$lib/orchestrator.svelte";
import { hostOf } from "$lib/remotePath";
import { isLive, knownActive, removedHere, rowStarter, sessions, type Session } from "$lib/sessions.svelte";

/** Whether a session is unread or waits on the user. */
export function asksForUser(session: Session): boolean {
  return session.unread || session.needs !== null || isAsking(session);
}

/** A read failure stays listed but lets its row and starter fold. */
export function staysVisible(session: Session): boolean {
  if (asksForUser(session) || (continuing.to[session.token] && continuing.moves[session.token])) return true;
  if (session.status === "failed" || session.status === "crashed") return false;
  return rowStarter(session) !== null && (isLive(session) || session.key === sessions.active);
}

/** The sessions that went on on another machine and are listed there. */
export function destinationsOf(listed: Iterable<Listed>): Set<string> {
  return new Set([...listed].filter((item) => {
    const move = movedAwayOf(item.row.token);
    return move && !move.deleted && move.stage === "done" && hostOf(item.path) === movedHost(move);
  }).map((item) => item.row.token));
}

/** Whether a session has a row of its own here. With every machine listed,
    one that went on on another is drawn there instead. */
export function drawnHere(session: Session, everywhere: boolean, destinations: Set<string>): boolean {
  return !removedHere(session) && !(everywhere && !hostOf(session.project) && destinations.has(session.token));
}

/** The sessions drawn under the one that started them, without those put
    away in its Done. */
export function drawnUnder(starter: Session, everywhere: boolean, destinations: Set<string>): Session[] {
  return childrenOf(starter).filter((session) => drawnHere(session, everywhere, destinations) && !isPutAway(session));
}

/** Whether a watched machine's session is drawn as the window's own row of
    it: a run started in this window keeps its own controls, and a child
    drawn under a starter here has no second row on its host. */
export function asWindowRow(held: Session | undefined, drawn: (path: string) => boolean): held is Session {
  if (!held) return false;
  const starter = parentOf(held);
  return starter ? drawn(starter.project) : isLive(held) && !held.fromMachineList && !held.following;
}

/** Whether a session has one it started that is live, asks or waits to be
    read, of the `kids` drawn under it. */
export function holdsOne(kids: Session[]): boolean {
  return kids.some(staysVisible);
}

/** The same of a session on another machine. */
export function listedHoldsOne(item: Listed): boolean {
  return item.children.some(({ row }) => needs(row) || running(row));
}

/** Whether a session stands in Earlier because the user moved it there,
    with the `kids` drawn under it. One with no activity known stays there:
    the time it is placed by is only when the row was made. */
export function standsInEarlier(session: Session, kids: Session[]): boolean {
  // One another session started, standing without its starter, folds while
  // it runs, as any other does.
  return inEarlier(session, knownActive(session) ?? 0) && !asksForUser(session) && !kids.some(asksForUser);
}

/** The same of a session on another machine, with the window's own row of
    it where it `held` one. */
export function listedInEarlier(item: Listed, held: Session | undefined): boolean {
  const moved = item.row.earlier === true || (held !== undefined && inEarlier(held, activeAt(item.row)));
  return moved && !needs(item.row) && !item.children.some(({ row }) => needs(row));
}
