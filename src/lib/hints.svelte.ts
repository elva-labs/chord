/**
 * The one-time hints: which were shown, the switch, and the day this
 * device last showed one. The first two are settings the account joins
 * across devices; the day is this device's own.
 *
 * Using what a hint is about ends the hint, so whoever knows a feature
 * never sees a line about it.
 */

import { SvelteSet } from "svelte/reactivity";
import type { Settings } from "$lib/core";
import { firstConversationsOver } from "$lib/firstConversations";
import { dayOf, mayShow, type HintId } from "$lib/hintRules";
import { hintStorage } from "$lib/hintStorage";
import { persist } from "$lib/persist";

const DAY_KEY = "chord.hintDay";

export const hints = $state({
  /** Whether hints may show, or null where the user never chose. */
  chosen: null as boolean | null,
});
const shown = new SvelteSet<string>();
/** Whether the core has told which hints were shown. */
let known = $state(false);

export const hintsOn = (): boolean => hints.chosen !== false;
export const wasShown = (hint: HintId): boolean => shown.has(hint);

/** The hints' part of the settings. */
export function hintsSettings(): Pick<Settings, "hints" | "hintsShown"> {
  return {
    ...(hints.chosen === null ? {} : { hints: hints.chosen }),
    ...(shown.size === 0 ? {} : { hintsShown: [...shown] }),
  };
}

/** Takes the core's word for the machine. What was shown only grows. */
export function adoptHints(on: unknown, ids: unknown) {
  hints.chosen = typeof on === "boolean" ? on : null;
  for (const id of Array.isArray(ids) ? ids : []) if (typeof id === "string") shown.add(id);
  known = true;
}

export function setHintsOn(on: boolean) {
  hints.chosen = on;
  persist({ hints: on });
}

function lastDay(): string | null {
  try {
    return hintStorage().getItem(DAY_KEY);
  } catch {
    return null;
  }
}

/** Whether the hint may show in this window now. */
export function hintMayShow(hint: HintId): boolean {
  if (!known) return false;
  const standing = { on: hintsOn(), shown, day: lastDay(), firstOver: firstConversationsOver() };
  return mayShow(hint, standing, Date.now());
}

/** The feature was used, so its hint has nothing to say on any device. */
export function hintSettled(hint: HintId) {
  if (shown.has(hint)) return;
  shown.add(hint);
  void persist({ hintsShown: [...shown] }, { quiet: true });
}

/** The hint counts as shown: it never shows again on any device, and this
    device shows no other today. */
export function hintShown(hint: HintId) {
  try {
    hintStorage().setItem(DAY_KEY, dayOf(Date.now()));
  } catch {
    // Non-fatal: another hint may show today.
  }
  hintSettled(hint);
}

export function resetHints() {
  hints.chosen = null;
  shown.clear();
  known = false;
}
