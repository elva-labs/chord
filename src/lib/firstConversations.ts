/**
 * The first conversations of somebody new to Chord. They are counted on
 * the machine, one at the first message of each. A machine that already
 * had sessions when the count began is past them.
 */

import { hintStorage } from "$lib/hintStorage";

export const FIRST_CONVERSATIONS = 5;
const KEY = "chord.firstConversations";

function count(): number | null {
  try {
    const raw = hintStorage().getItem(KEY);
    const kept = raw === null ? NaN : Number(raw);
    return Number.isInteger(kept) && kept >= 0 ? kept : null;
  } catch {
    return null;
  }
}

function keep(value: number) {
  try {
    hintStorage().setItem(KEY, String(value));
  } catch {
    // Non-fatal: the count stands where it was.
  }
}

/** Begins the count, once the machine's sessions are known. */
export function countConversations(hasSessions: boolean) {
  if (count() === null) keep(hasSessions ? FIRST_CONVERSATIONS : 0);
}

/** A conversation got its first message. */
export function conversationBegan() {
  const now = count();
  if (now !== null && now < FIRST_CONVERSATIONS) keep(now + 1);
}

/** Whether the first conversations are over. Not while nothing is known. */
export function firstConversationsOver(): boolean {
  return (count() ?? 0) >= FIRST_CONVERSATIONS;
}
