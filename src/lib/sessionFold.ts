/** The age at which a quiet row leaves the project's current sessions. */
export const YELLOW_FOR = 14 * 86_400_000;
const QUIET_SHOWN = 2;

export function earlierLabel(count: number): string {
  return `Earlier · ${count}`;
}

/** Preserve the pane's order. Unread rows and quiet starters with active
    children take their places before the remaining quiet rows. */
export function splitEarlier<T>(
  rows: T[],
  now: number,
  state: (row: T) => { at: number; live: boolean; keep: boolean; moved?: boolean },
): { entries: T[]; tail: T[] } {
  const states = rows.map(state);
  const quiet = states.filter(row => !row.live && !row.moved);
  let places = quiet.length > QUIET_SHOWN + 1
    ? QUIET_SHOWN - quiet.filter(row => row.keep).length
    : Infinity;
  const entries: T[] = [];
  const tail: T[] = [];
  rows.forEach((row, i) => {
    const { at, live, keep, moved } = states[i];
    if (moved) tail.push(row);
    else if (live || keep) entries.push(row);
    else if (now - at > YELLOW_FOR || places <= 0) tail.push(row);
    else {
      entries.push(row);
      places--;
    }
  });
  return { entries, tail };
}
