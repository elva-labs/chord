/**
 * How the harnesses' new sessions run in each project where the user picked
 * it under Change: in Chord or in a terminal, by project and harness.
 *
 * A pick is the window's own memory, kept between runs on this machine. It
 * is kept with the setting it was made under and holds only while that is
 * the setting still, so a changed setting always takes effect, one changed
 * in the file while the app was closed too. A setting switched while the
 * window is open drops every pick made for that harness, so switching it
 * back brings none of them back.
 */

import type { HarnessId } from "$lib/core";
import { canIntegrate, kindFor, onKindSwitched, type SessionKind } from "$lib/sessionKind.svelte";
import { windowStorage } from "$lib/windowStorage";

const KEY = "chord.pickedWays";

interface Pick {
  way: SessionKind;
  /** The harness's setting when it was picked. */
  setting: SessionKind;
}

const picks = $state({ byProject: {} as Record<string, Record<HarnessId, Pick>> });

function keep() {
  try {
    windowStorage.setItem(KEY, JSON.stringify(picks.byProject));
  } catch {
    // Non-fatal: the picks do not survive a restart.
  }
}

/** The way last picked for a harness in a project, or null where none was
    or its setting was switched since. */
export function wayPickedIn(project: string, id: HarnessId): SessionKind | null {
  const pick = picks.byProject[project]?.[id];
  return pick !== undefined && canIntegrate(id) && pick.setting === kindFor(id) ? pick.way : null;
}

/** How a new session of a harness runs in a project unless another way is
    picked: the way last picked there, else as its setting says. */
export function wayToStart(project: string, id: HarnessId): SessionKind {
  return wayPickedIn(project, id) ?? kindFor(id);
}

/** Remembers the way picked for a harness's new session in a project. */
export function pickWay(project: string, id: HarnessId, way: SessionKind) {
  if (!canIntegrate(id)) return;
  picks.byProject[project] = { ...picks.byProject[project], [id]: { way, setting: kindFor(id) } };
  keep();
}

onKindSwitched((id) => {
  let dropped = false;
  for (const made of Object.values(picks.byProject)) {
    if (made[id] === undefined) continue;
    delete made[id];
    dropped = true;
  }
  if (dropped) keep();
});

const isWay = (value: unknown): value is SessionKind => value === "terminal" || value === "integrated";

/** The picks kept from the last run. One that does not read is dropped. */
export function loadPickedWays() {
  try {
    const stored: unknown = JSON.parse(windowStorage.getItem(KEY) ?? "null");
    if (typeof stored !== "object" || stored === null || Array.isArray(stored)) return;
    const kept: Record<string, Record<HarnessId, Pick>> = {};
    for (const [project, made] of Object.entries(stored)) {
      if (typeof made !== "object" || made === null || Array.isArray(made)) continue;
      for (const [id, pick] of Object.entries(made as Record<string, Partial<Pick> | null>))
        if (isWay(pick?.way) && isWay(pick.setting))
          (kept[project] ??= {})[id] = { way: pick.way, setting: pick.setting };
    }
    picks.byProject = kept;
  } catch {
    // Nothing picked, then.
  }
}

/** Test seam. */
export function resetPickedWays() {
  picks.byProject = {};
}
