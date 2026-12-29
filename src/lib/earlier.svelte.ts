/**
 * The sessions the user moved into Earlier by hand, kept by session id with
 * when each was moved, in the app's local storage, which every window of
 * the app shares, so the pane looks the same after a restart or a reload
 * and in each window. A session stays in Earlier until it is active again
 * after that moment, or until the user opens it. A session with no id yet
 * is held by row key until its id arrives, and the move follows the row
 * when it takes another id. Only the `MOST_KEPT` moved most recently are
 * kept.
 */

import { forgetSeen } from "$lib/seen.svelte";

const KEY = "chord.earlierSessions";
/** How many moved sessions the storage keeps. */
export const MOST_KEPT = 500;

export const earlier = $state({
  /** Each moved session's id and when it was moved, the earliest first. */
  ids: [] as [string, number][],
  /** Sessions with no id yet, by row key. */
  rows: {} as Record<string, number>,
});

/** Reads what was kept. Anything unreadable reads as nothing moved. */
export function loadEarlier() {
  earlier.ids = [];
  try {
    const raw = localStorage.getItem(KEY);
    if (raw === null) return;
    const stored: unknown = JSON.parse(raw);
    if (!Array.isArray(stored)) return;
    earlier.ids = stored
      .filter(
        (pair): pair is [string, number] =>
          Array.isArray(pair) && typeof pair[0] === "string" && typeof pair[1] === "number",
      )
      .slice(-MOST_KEPT);
  } catch {
    // Nothing kept reads as every session in its own place.
  }
}

function save() {
  try {
    localStorage.setItem(KEY, JSON.stringify(earlier.ids));
  } catch {
    // Non-fatal: the move holds for this run.
  }
}

type Row = { key: string; id: string | null; token?: string };

function movedAt(session: Row): number | undefined {
  if (session.id === null) return earlier.rows[session.key];
  return earlier.ids.find(([id]) => id === session.id)?.[1];
}

/** Whether a session last active at `active` stands in Earlier by hand:
    it was moved there, and has not been active since. */
export function inEarlier(session: Row, active: number): boolean {
  const at = movedAt(session);
  return at !== undefined && active <= at;
}

/** Whether a session was moved into Earlier and not taken back since,
    whether or not it has been active after. */
export function wasMoved(session: Row): boolean {
  return movedAt(session) !== undefined;
}

/** Moves a session into Earlier as of `now`. Go to passes it over until it
    is on screen again. */
export function moveToEarlier(session: Row, now = Date.now()) {
  if (session.token) forgetSeen(session.token);
  if (session.id === null) {
    earlier.rows[session.key] = now;
    return;
  }
  const rest = earlier.ids.filter(([id]) => id !== session.id);
  earlier.ids = [...rest, [session.id, now] as [string, number]].slice(-MOST_KEPT);
  save();
}

/** Puts a session moved into Earlier back in its own place. */
export function takeFromEarlier(session: Row) {
  if (session.key in earlier.rows) delete earlier.rows[session.key];
  if (session.id === null || !earlier.ids.some(([id]) => id === session.id)) return;
  earlier.ids = earlier.ids.filter(([id]) => id !== session.id);
  save();
}

/** A row's id changed from `before` to `after`: a move held under the
    old id, or by row key while it had none, goes on under the new one, or
    by row key while the row has no id. */
export function earlierIdChanged(key: string, before: string | null, after: string | null) {
  if (before === after) return;
  let at: number | undefined = earlier.rows[key];
  if (key in earlier.rows) delete earlier.rows[key];
  if (before !== null) {
    const kept = earlier.ids.find(([id]) => id === before);
    if (kept !== undefined) {
      at = at === undefined ? kept[1] : Math.max(at, kept[1]);
      earlier.ids = earlier.ids.filter(([id]) => id !== before);
      save();
    }
  }
  if (at === undefined) return;
  if (after === null) earlier.rows[key] = at;
  else moveToEarlier({ key, id: after }, at);
}

/** A row that closes lets go of a move held by its key. A move kept under
    its id stays, for the session resumed later. */
export function earlierRowGone(key: string) {
  if (key in earlier.rows) delete earlier.rows[key];
}

// Another window's move reaches this one as it is made, so neither
// writes over the other's from a stale copy.
if (typeof window !== "undefined")
  window.addEventListener("storage", (event) => {
    if (event.key === KEY || event.key === null) loadEarlier();
  });

/** Test seam. */
export function resetEarlier() {
  earlier.ids = [];
  earlier.rows = {};
}
