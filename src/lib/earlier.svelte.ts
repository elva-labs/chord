/**
 * The sessions the user moved into Earlier by hand, kept by session id in
 * the window's storage with when each was moved, so the pane looks the same
 * after a restart or a reload. A session stays in Earlier until it is active
 * again after that moment, or until the user opens it. A session with no id
 * yet is held for the run only, by row key. Only the `MOST_KEPT` moved most
 * recently are kept.
 */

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

type Row = { key: string; id: string | null };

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

/** Moves a session into Earlier as of `now`. */
export function moveToEarlier(session: Row, now = Date.now()) {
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

/** Test seam. */
export function resetEarlier() {
  earlier.ids = [];
  earlier.rows = {};
}
