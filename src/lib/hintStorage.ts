/**
 * What a device keeps of the one-time hints by itself, beside the settings
 * or the account: which hints it knows as shown, and the day it last
 * showed one. The list holds names of hints and nothing else, and is never
 * cleared, so a write that fails or a sign-out brings no hint back.
 */

import { windowStorage } from "$lib/windowStorage";

export const hintStorage = (): Pick<Storage, "getItem" | "setItem"> => windowStorage;

const SHOWN_KEY = "chord.hintsShown";
const DAY_KEY = "chord.hintDay";
const NAME = /^[A-Za-z0-9]{1,64}$/;

/** The hints this device knows as shown. */
export function shownHere(): string[] {
  try {
    const kept = JSON.parse(hintStorage().getItem(SHOWN_KEY) ?? "[]") as unknown;
    return Array.isArray(kept) ? kept.filter((id): id is string => typeof id === "string" && NAME.test(id)) : [];
  } catch {
    return [];
  }
}

/** Adds to the hints this device knows as shown. */
export function keepShownHere(ids: Iterable<string>) {
  const kept = shownHere();
  const all = new Set([...kept, ...[...ids].filter((id) => NAME.test(id))]);
  if (all.size === kept.length) return;
  try {
    hintStorage().setItem(SHOWN_KEY, JSON.stringify([...all]));
  } catch {
    // Non-fatal: the settings or the account keep them too.
  }
}

/** The day this device last showed a hint, or null for none yet. */
export function lastHintDay(): string | null {
  try {
    return hintStorage().getItem(DAY_KEY);
  } catch {
    return null;
  }
}

export function keepHintDay(day: string) {
  try {
    hintStorage().setItem(DAY_KEY, day);
  } catch {
    // Non-fatal: another hint may show that day.
  }
}
