/**
 * How the user left each project's fold of its other machines' sessions,
 * open or closed, kept by project path in the window's storage so the pane
 * looks the same after a restart. A project with nothing kept has no choice
 * on record.
 */

const KEY = "chord.elsewhereFolds";

export const elsewhereFolds = $state({
  /** Whether the fold is open, by project path. */
  open: {} as Record<string, boolean>,
});

/** Reads what was kept. Anything unreadable reads as no choice made. */
export function loadElsewhereFolds() {
  elsewhereFolds.open = {};
  try {
    const raw = localStorage.getItem(KEY);
    if (raw === null) return;
    const stored: unknown = JSON.parse(raw);
    if (typeof stored !== "object" || stored === null || Array.isArray(stored)) return;
    elsewhereFolds.open = Object.fromEntries(
      Object.entries(stored).filter((entry): entry is [string, boolean] => typeof entry[1] === "boolean"),
    );
  } catch {
    // Nothing kept reads as no choice made.
  }
}

/** The choice made for a project's fold, if one was. */
export function keptElsewhereFold(path: string): boolean | undefined {
  return elsewhereFolds.open[path];
}

/** Keeps the fold of a project open or closed. */
export function setElsewhereFold(path: string, open: boolean) {
  elsewhereFolds.open[path] = open;
  try {
    localStorage.setItem(KEY, JSON.stringify(elsewhereFolds.open));
  } catch {
    // Non-fatal: the choice holds for this run only.
  }
}

/** Test seam. */
export function resetElsewhereFolds() {
  elsewhereFolds.open = {};
}
