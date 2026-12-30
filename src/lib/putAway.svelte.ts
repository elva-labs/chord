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
import { core } from "$lib/core";
import { inEarlier, moveToEarlier, takeFromEarlier } from "$lib/earlier.svelte";
import { waitsOn } from "$lib/integrated.svelte";
import { activeAt, needs, running, type Listed } from "$lib/machineGroups";
import { movedAwayOf, movedHost } from "$lib/movedAway.svelte";
import { childrenOf, isAsking, isDone, isPutAway, parentOf } from "$lib/orchestrator.svelte";
import { hostOf } from "$lib/remotePath";
import { seenPlace, usedOnScreen } from "$lib/seen.svelte";
import { isLive, isStopping, knownActive, lastActive, readForNow, removedHere, rowStarter, sessions, type Session } from "$lib/sessions.svelte";
import { openedWith } from "$lib/workspace.svelte";

/** Whether a session is unread or waits on the user. */
export function asksForUser(session: Session): boolean {
  return session.unread || session.needs !== null || isAsking(session);
}

/** Whether a session waits on an answer from the user. */
export function awaitsAnswer(session: Session): boolean {
  return session.needs !== null || isAsking(session) || waitsOn(session) !== null;
}

/** Whether a session can be put in its starter's Done: it is finished,
    running or not, and nothing of it waits on the user. */
export function goesToDone(session: Session): boolean {
  return (
    parentOf(session) !== null && isDone(session) && !isStopping(session.key) &&
    !awaitsAnswer(session) && !childrenOf(session).some(awaitsAnswer)
  );
}

/** Puts a session away, in Earlier or under its starter's Done, and hands
    back what brings it back just as it was. Doing so counts as having read
    it, and the sessions it started with it. Nothing stops. */
export function setAside(session: Session): () => void {
  delete cameOut[session.token];
  const seen = seenPlace(session.token);
  const unread = [session, ...childrenOf(session)].filter((row) => row.unread).map((row) => ({ row, back: readForNow(row.key) }));
  moveToEarlier(session);
  return () => {
    takeFromEarlier(session);
    seen();
    for (const { row, back } of unread) {
      back();
      // Its machine was told it was read.
      if (hostOf(row.project)) void core().sessionsHeldUnread(row.project, row.token).catch(() => {});
    }
  };
}

/** Rows opened while nothing ran behind them, with when each was last
    active then, and whether it stood because it called for the user. By row
    key, or by token for one its machine lists. */
const opened = $state<Record<string, { at: number; stands: boolean }>>({});

/** The user opens a session, which leaves its row where it is drawn. It
    stays in Earlier. One that came out because it or one it started called
    for the user stays out, though it is read now. To be called before the
    session is read and before its agent starts. */
export function opening(session: Session) {
  for (const row of [session, parentOf(session)]) {
    if (row === null || !inEarlier(row, knownActive(row) ?? 0)) continue;
    if (!isPutAway(row) && !standsInEarlier(row, childrenOf(row))) takeFromEarlier(row);
  }
  if (session.status === "dormant") opened[session.key] = { at: lastActive(session), stands: asksForUser(session) };
  usedOnScreen(session.token);
}

openedWith(opening);

/** Sessions a machine lists in Earlier that called for the user and were
    then opened, by token. Each stands out of it until it is put away. */
const cameOut = $state<Record<string, true>>({});

/** The same of a session on another machine. */
export function openingListed(item: Listed) {
  if (item.row.earlier && (needs(item.row) || item.children.some(({ row }) => needs(row)))) cameOut[item.row.token] = true;
  if (!running(item.row)) opened[item.row.token] = { at: activeAt(item.row), stands: needs(item.row) };
}

/** Whether a row that was at rest was opened and nothing was said or done
    in it since, and then whether it stood for calling the user. */
export function onlyOpened(session: Pick<Session, "key" | "token"> | { key?: undefined; token: string }, at: number) {
  const then = (session.key === undefined ? undefined : opened[session.key]) ?? opened[session.token];
  return then !== undefined && at <= then.at ? then : null;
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

/** Whether a session on another machine, or one it started, asks or is
    unread, with the window's own row of it where it `held` one. What a live
    one asks counts before the machine's list says it. */
export function listedCalls(item: Listed, held: Session | undefined): boolean {
  const asks = held !== undefined && isLive(held) && [held, ...childrenOf(held)].some(asksForUser);
  return asks || needs(item.row) || item.children.some(({ row }) => needs(row));
}

/** Whether a session on another machine stands in Earlier because the user
    moved it there, with the window's own row of it where it `held` one. */
export function listedInEarlier(item: Listed, held: Session | undefined): boolean {
  const moved = (item.row.earlier === true && !cameOut[item.row.token]) || (held !== undefined && inEarlier(held, activeAt(item.row)));
  return moved && !listedCalls(item, held);
}
