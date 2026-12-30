/**
 * The sessions in the order they were last on screen, the latest first,
 * which go to lists them by. Kept by token, which a session keeps through a
 * restart and on every machine, among the window's records.
 *
 * A session stepped to counts once it stays on screen for `STOPS_AFTER`, or
 * once anything but another step takes its place. One stepped past does not.
 * A session put away or closed is let go of, until it is on screen again.
 * One put away while on screen counts again once the user writes in it,
 * answers what it asks, or opens it from Earlier, where it stays.
 * Only the `MOST_KEPT` seen most recently are kept.
 */

import { windowStorage } from "$lib/windowStorage";

const KEY = "chord.seenSessions";
/** How many sessions the storage keeps. */
export const MOST_KEPT = 500;
/** How long a session stepped to stays on screen before it counts, in ms. */
export const STOPS_AFTER = 1000;

export const seen = $state({
  /** The tokens, the one on screen latest first. */
  tokens: [] as string[],
  /** The sessions left open by a version that kept no order. They were on
      screen at some time, which nothing says, so they come after the rest. */
  before: [] as string[],
});

/** Nothing was kept when the window opened, so what comes back from the last
    quit is from before the order was kept. */
let first = false;

/** Where the order is kept. Nothing else here reads or writes it. */
const kept = {
  read: () => windowStorage.getItem(KEY),
  write: (text: string) => windowStorage.setItem(KEY, text),
};

/** The session on screen in this window, counted or not. */
let current: string | null = null;

/** The session stepped to that does not count yet. */
let passing: string | null = null;
let timer: ReturnType<typeof setTimeout> | null = null;

const strings = (value: unknown) =>
  Array.isArray(value) ? value.filter((one): one is string => typeof one === "string").slice(0, MOST_KEPT) : [];

/** Reads what was kept. Anything unreadable reads as nothing seen. */
export function loadSeen() {
  seen.tokens = [];
  seen.before = [];
  first = false;
  try {
    const raw = kept.read();
    first = raw === null;
    if (raw === null) return;
    const stored = JSON.parse(raw) as { tokens?: unknown; before?: unknown } | null;
    seen.tokens = strings(stored?.tokens);
    seen.before = strings(stored?.before);
  } catch {
    // Nothing kept reads as no session seen.
  }
}

function save() {
  try {
    kept.write(JSON.stringify({ tokens: seen.tokens, before: seen.before }));
  } catch {
    // Non-fatal: the order holds for this run.
  }
}

function count(token: string) {
  if (seen.tokens[0] === token) return;
  seen.tokens = [token, ...seen.tokens.filter((one) => one !== token)].slice(0, MOST_KEPT);
  seen.before = seen.before.filter((one) => one !== token);
  save();
}

function stopWaiting() {
  if (timer !== null) clearTimeout(timer);
  timer = null;
  passing = null;
}

/** The session stepped to is where the stepping stopped. */
function stopped() {
  const token = passing;
  stopWaiting();
  if (token !== null) count(token);
}

/** A session came on screen by a step from the one beside it. The one
    stepped from does not count, if it was itself only stepped to. */
export function steppedTo(token: string) {
  stopWaiting();
  passing = token;
  timer = setTimeout(stopped, STOPS_AFTER);
}

/** What is on screen is now this session, or none. */
export function cameOnScreen(token: string | null) {
  current = token;
  if (token !== null && token === passing) return;
  stopped();
  if (token !== null) count(token);
}

/** The user wrote in the session, answered it, or opened it from Earlier.
    While it is on screen that counts it, put away or only stepped to as it
    may be. */
export function usedOnScreen(token: string) {
  if (token !== current) return;
  if (passing === token) stopWaiting();
  count(token);
}

/** The session was put away or closed, and counts again once it is on
    screen again or used there. */
export function forgetSeen(token: string) {
  if (passing === token) stopWaiting();
  if (!seen.tokens.includes(token) && !seen.before.includes(token)) return;
  seen.tokens = seen.tokens.filter((one) => one !== token);
  seen.before = seen.before.filter((one) => one !== token);
  save();
}

/** Where a session stands now, as what puts it back there: just ahead of
    the one that followed it, under its own token or the one its row has
    `now`. One not seen stays unseen. */
export function seenPlace(token: string): (now?: string) => void {
  const list = seen.tokens.includes(token) ? "tokens" : seen.before.includes(token) ? "before" : null;
  const after = list === null ? [] : seen[list].slice(seen[list].indexOf(token) + 1);
  return (now = token) => {
    if (passing === now) stopWaiting();
    seen.tokens = seen.tokens.filter((one) => one !== now);
    seen.before = seen.before.filter((one) => one !== now);
    if (list !== null) {
      const next = seen[list].findIndex((one) => after.includes(one));
      const at = next < 0 ? seen[list].length : next;
      seen[list] = [...seen[list].slice(0, at), now, ...seen[list].slice(at)].slice(0, MOST_KEPT);
    }
    save();
  };
}

/** A row came back from the last quit. */
export function cameBack(token: string) {
  if (!first || seen.tokens.includes(token) || seen.before.includes(token)) return;
  seen.before = [...seen.before, token].slice(0, MOST_KEPT);
  save();
}

/** Where a session stands in the order: a lower number was on screen later,
    those from before the order was kept share the last place, and null is
    one not seen. */
export function seenAt(token: string): number | null {
  const at = seen.tokens.indexOf(token);
  if (at >= 0) return at;
  return seen.before.includes(token) ? MOST_KEPT : null;
}

// What another window shows reaches this one as it is kept, so neither
// writes over the other's from a stale copy.
if (typeof window !== "undefined")
  window.addEventListener("storage", (event) => {
    if (event.key === KEY || event.key === null) loadSeen();
  });

/** Test seam. */
export function resetSeen() {
  stopWaiting();
  current = null;
  first = false;
  seen.tokens = [];
  seen.before = [];
}
