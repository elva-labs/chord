/**
 * The mode each conversation last ran in where the window knows it, by the
 * conversation's id, so that one resumed or reopened, after a restart too,
 * starts in it again.
 *
 * Where Chord judges permissions, the mode is the selected policy, even
 * while reading only holds the session in Plan.
 *
 * An integrated run keeps its conversation's record as the agent says it
 * runs: a mode is kept only while it is one the agent offers, and one
 * taken from the agent's own settings that a session cannot switch to is
 * left to those settings again.
 *
 * A terminal run started in the kept mode holds the record, since the
 * window cannot see the mode a terminal runs in, and Claude Code writes
 * down the mode its terminal ran in only as it shuts down, having written
 * the one it resumed in as it started. A run that shut down by itself, on
 * a quit or a hang-up, has written its own, and the record is let go: the
 * agent decides the next start as for any resume. A run that was killed
 * wrote nothing, and the record is kept, no longer held. A record
 * still held when the window starts belongs to a run whose end the window
 * never heard, as when the app quit under it, which hangs up on it: it is
 * let go then.
 *
 * A session whose row moved to a conversation the window knows no mode of
 * goes no further there than the mode the row ran in: that mode is kept for
 * the conversation, marked as such, until a run of it says its own. A
 * terminal run started under it holds it as it would a mode, and so lets it
 * go once it has shut down by itself. A terminal run that was not, as on a
 * machine whose Chord does not know of it, leaves it as it is.
 *
 * Each conversation's record is its own and is never taken for another's.
 * The newest few hundred are kept.
 */

import type { SessionStoreData } from "$lib/coreTypes";
import { describedHere } from "$lib/harness.svelte";
import { knownWithin, modeGoesOn } from "$lib/modeFit";
import { harnessSeen } from "$lib/sessionModels";
import { limitsChanged } from "$lib/limitsChange";
import { windowStorage } from "$lib/windowStorage";

const KEY = "chord.modes";
const MOST = 500;
/** How a record a terminal run holds is marked where it is stored. */
const HELD = "terminal";
/** How a record is marked that only says how far the conversation goes. */
const MOST_IT_GOES = "most";

interface Kept {
  mode: string;
  held: boolean;
  most?: boolean;
}

let kept: Map<string, Kept> | null = null;

function read(): Map<string, Kept> {
  if (kept !== null) return kept;
  kept = new Map();
  let lapsed = false;
  try {
    const raw = windowStorage.getItem(KEY);
    const stored: unknown = raw === null ? null : JSON.parse(raw);
    if (Array.isArray(stored))
      for (const entry of stored) {
        if (!Array.isArray(entry) || typeof entry[0] !== "string" || typeof entry[1] !== "string") continue;
        // Held by a terminal run when the window last went: that run's
        // agent wrote down its own mode as it was hung up on.
        if (entry[2] === HELD) lapsed = true;
        else kept.set(entry[0], { mode: entry[1], held: false, ...(entry[2] === MOST_IT_GOES ? { most: true } : {}) });
      }
  } catch {
    // No mode is kept, then: each conversation starts as its agent's
    // settings say.
  }
  if (lapsed) store(kept);
  return kept;
}

function write(modes: Map<string, Kept>) {
  store(modes);
  limitsChanged();
}

function store(modes: Map<string, Kept>) {
  try {
    windowStorage.setItem(
      KEY,
      JSON.stringify([...modes].map(([id, { mode, held, most }]) => (held ? [id, mode, HELD] : most ? [id, mode, MOST_IT_GOES] : [id, mode]))),
    );
  } catch {
    // Non-fatal: the modes do not outlast the window.
  }
}

/** A choice made with this window away supersedes what it had already
    written. Other limits of unknown age can only narrow it. A repeated
    snapshot says nothing about a choice made in the window since. */
export function takeRunModes(incoming: SessionStoreData["runModes"], previous: SessionStoreData["runModes"], remote = false) {
  if (!incoming) return;
  const modes = read();
  // On first load, unfamiliar conversations are older than all the
  // window's choices, so they fall out first when the record is full. Those
  // of another machine always do, as that machine keeps them itself.
  const older: [string, Kept][] = [];
  let changed = false;
  for (const [id, run] of Object.entries(incoming)) {
    const seen = previous?.[id];
    if (seen?.mode === run.mode && seen.harness === run.harness && seen.window === run.window && seen.most === run.most) continue;
    const local = modes.get(id);
    if (local?.held) continue;
    // Another machine can only narrow what is kept here. The harness it
    // names is the one this window saw the conversation run in, or where it
    // saw none, one this computer describes: a machine could describe one
    // of its own where the widest mode stands lowest.
    if (remote && local) {
      const seenIn = harnessSeen(id);
      if (seenIn === undefined ? !describedHere(run.harness) : seenIn !== run.harness) continue;
      if (!knownWithin(run.harness, run.mode, local.mode)) continue;
    }
    const limit = local && local.mode !== (local.most ? run.most : run.window) ? local.mode : null;
    const { mode } = modeGoesOn(run.harness, limit, run.harness, run.mode);
    if (!mode || (mode === local?.mode && !local.most)) continue;
    if (!local && (!previous || remote)) {
      older.push([id, { mode, held: false }]);
      continue;
    }
    modes.delete(id);
    modes.set(id, { mode, held: false });
    changed = true;
  }
  const room = MOST - modes.size;
  if (older.length && room > 0) {
    kept = new Map([...older.slice(-room), ...modes]);
    write(kept);
  } else if (changed) {
    while (modes.size > MOST) modes.delete(modes.keys().next().value!);
    write(modes);
  }
}

/** The mode the conversation last ran in where the window knows it. */
export function modeOf(id: string): string | null {
  const known = read().get(id);
  return known === undefined || known.most ? null : known.mode;
}

/** The mode the conversation goes no further than, where the one it ran in
    is not known. */
export function mostOf(id: string): string | null {
  const known = read().get(id);
  return known?.most ? known.mode : null;
}

/** The conversations a mode is kept for. */
export function modesKept(): Iterable<string> {
  return read().keys();
}

/** The conversation now runs integrated in `mode`: kept when it is one the
    agent offers, and let go otherwise. */
export function keepMode(id: string, mode: string | null, offered: boolean) {
  const modes = read();
  if (mode === null || !offered) {
    if (modes.delete(id)) write(modes);
    return;
  }
  const was = modes.get(id);
  if (was?.mode === mode && !was.held && !was.most) return;
  put(modes, id, { mode, held: false });
}

/** The session goes no further than `mode` on the conversation, whose own
    mode is not known. */
export function keepMost(id: string, mode: string) {
  if (mostOf(id) !== mode) put(read(), id, { mode, held: false, most: true });
}

function put(modes: Map<string, Kept>, id: string, record: Kept) {
  // The newest last, so the oldest go first.
  modes.delete(id);
  modes.set(id, record);
  while (modes.size > MOST) modes.delete(modes.keys().next().value!);
  write(modes);
}

/** A terminal run of the conversation is up, in the mode kept for it where
    there is one: that run holds the record until it ends. A record that only
    says how far the conversation goes is held by a run started under it,
    which `under` names, and by no other. */
export function holdMode(id: string, under: string | null = null) {
  const modes = read();
  const was = modes.get(id);
  if (was === undefined || was.held || (was.most && was.mode !== under)) return;
  was.held = true;
  write(modes);
}

/** The terminal run that holds the conversation's record has ended: by a
    shutdown of its own, which wrote the mode it ran in down, or killed. */
export function terminalEnded(id: string, shutDown: boolean) {
  const modes = read();
  const was = modes.get(id);
  if (was === undefined || !was.held) return;
  if (shutDown) modes.delete(id);
  else was.held = false;
  write(modes);
}

/** Test seam: reads the record again on next use, as a window starting
    does. */
export function resetModes() {
  kept = null;
}
