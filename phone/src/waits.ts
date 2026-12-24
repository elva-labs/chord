/**
 * How long what the user wrote may wait to get to its computer, and when the
 * phone says so.
 *
 * It counts from when the words were written. Where the account holds them it
 * says when it drops them, by its own clock, and that counts instead.
 */

import { clock } from "$lib/thread";

const HOUR = 60 * 60_000;

/** How long a message waits. The account and the computers go by the same. */
export const WAITS = 72 * HOUR;

/** How long it has waited before its line says when it is dropped. */
export const SAYS_AFTER = 24 * HOUR;

/** How long the account knows at least how a message ended. */
const KNOWN = 30 * 24 * HOUR;

/** What waits: when it was written, in milliseconds, and what the account
    said of it. */
export interface Waiting { at?: number; mail?: { expires?: number } }

/** When it is dropped, by the phone's clock; null for one that does not say
    when it was written. */
export function runsOut({ at, mail }: Waiting): number | null {
  return mail?.expires ?? (at === undefined ? null : at + WAITS);
}

/** Whether it waited too long to go anywhere. */
export function ranOut(waiting: Waiting, now = Date.now()): boolean {
  const out = runsOut(waiting);
  return out !== null && now >= out;
}

/** Whether the account may have forgotten how it ended, so that one not
    known there may have been taken. */
export function forgotten({ at }: Waiting, now = Date.now()): boolean {
  return at !== undefined && now >= at + KNOWN;
}

/** When it is dropped, in words, such as "tomorrow at 14:20", once it has
    waited for a day; null before that and once it ran out. */
export function dropsAt(waiting: Waiting, now = Date.now()): string | null {
  const out = runsOut(waiting);
  if (out === null || waiting.at === undefined || now < waiting.at + SAYS_AFTER || now >= out) return null;
  return `${dayOf(out, now)} at ${clock(out)}`;
}

function dayOf(at: number, now: number): string {
  const day = new Date(at);
  const on = (ahead: number) => {
    const date = new Date(now);
    // By the calendar, as a day may have 23 or 25 hours.
    return new Date(date.getFullYear(), date.getMonth(), date.getDate() + ahead).toDateString() === day.toDateString();
  };
  return on(0) ? "today" : on(1) ? "tomorrow" : day.toLocaleDateString([], { weekday: "long" });
}
