import type { IntegratedEventBody, IntegratedSnapshot } from "$lib/core";
import type { Run } from "$lib/conversation.svelte";

/**
 * Where a snapshot of a running session stands among its events, for a
 * viewer that comes to the session late: a window after a reload, another
 * window, or a phone.
 *
 * The viewer starts hearing the session's events before it asks for the
 * snapshot, so nothing said meanwhile is lost. A core that numbers the
 * session's events gives each a `seq`, and the snapshot the `seq` of the
 * last event that went out before it: the events heard up to there are
 * laid under the snapshot and those after it are played over it, as they
 * came. From a core that numbers none, all of them come before it.
 */

/** Where an event came among its session's events, from a core that says. */
export function seqOf(event: IntegratedEventBody): number | undefined {
  const seq = (event as { seq?: unknown }).seq;
  return typeof seq === "number" ? seq : undefined;
}

/** The place of the snapshot among the events, from a core that says. */
export function snapshotSeq(snapshot: IntegratedSnapshot): number | undefined {
  const seq = (snapshot as { seq?: unknown }).seq;
  return typeof seq === "number" ? seq : undefined;
}

export interface AroundSnapshot<T> {
  /** Played before the snapshot is laid. */
  before: T[];
  /** Played after it, in the order they came. */
  after: T[];
  /** The core marked the snapshot's place, and every event heard. */
  marked: boolean;
}

/** Parts the events heard while a snapshot was asked for into those
    before it and those after it. */
export function aroundSnapshot<T extends IntegratedEventBody>(
  heard: readonly T[],
  snapshot: IntegratedSnapshot,
): AroundSnapshot<T> {
  const at = snapshotSeq(snapshot);
  const marked = at !== undefined && heard.every((event) => seqOf(event) !== undefined);
  if (!marked) return { before: [...heard], after: [], marked: false };
  return {
    before: heard.filter((event) => seqOf(event)! <= at),
    after: heard.filter((event) => seqOf(event)! > at),
    marked: true,
  };
}

/** Where the run a snapshot is of began, for a conversation it resumed. */
export function runOf(snapshot: IntegratedSnapshot): Run | null {
  const at = snapshot.resumedAt;
  return typeof at === "number" ? { at, since: at } : null;
}
