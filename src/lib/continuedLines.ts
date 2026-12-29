/**
 * The line a session continued from another machine is told ahead of the
 * first message the user sends it: where it moved from, what came and what
 * was left out. It is kept by the session's token, which stays the same
 * across restarts, until a message carrying it reaches the agent.
 *
 * A message takes the line under its own id while it is on its way, so a
 * second message sent meanwhile goes without it. Once the agent takes that
 * message the line is kept as told, under that message's id, so that a
 * conversation going back on the message gives the line to the next one;
 * where the message fails or is dropped the line waits for the next
 * message again. A line still on its way when the window closed waits
 * again after a restart, since whether its message arrived is not known
 * then: told twice is better than not told at all. A line told stays told
 * after a restart.
 *
 * Nothing here knows how a message is sent, so a session of any kind can
 * take the line ahead of its first message.
 */

import { windowStorage } from "$lib/windowStorage";

const KEY = "chord.continuedLines";

interface Held {
  line: string;
  /** The id of the message carrying it while that is on its way, or
      that carried it to the agent. */
  sending: string | null;
  /** The message `sending` reached the agent. */
  told: boolean;
}

let held: Record<string, Held> | null = null;

function all(): Record<string, Held> {
  if (held !== null) return held;
  held = {};
  try {
    const raw = windowStorage.getItem(KEY);
    const read: unknown = raw === null ? null : JSON.parse(raw);
    if (read !== null && typeof read === "object") {
      for (const [token, one] of Object.entries(read as Record<string, unknown>)) {
        const { line, sending, told } = (one ?? {}) as { line?: unknown; sending?: unknown; told?: unknown };
        if (typeof line !== "string") continue;
        held[token] =
          told === true && typeof sending === "string"
            ? { line, sending, told: true }
            : { line, sending: null, told: false };
      }
    }
  } catch {
    // A store that cannot be read holds no line.
  }
  return held;
}

function save() {
  try {
    windowStorage.setItem(KEY, JSON.stringify(all()));
  } catch {
    // Non-fatal: the line lasts while the window does.
  }
}

/** Keeps `line` to go ahead of the next message the user sends the
    session `token`. */
export function keepLine(token: string, line: string) {
  all()[token] = { line, sending: null, told: false };
  save();
}

/** The line waiting for the session `token`, whether or not a message is
    carrying it now; null once a message told it. */
export function lineFor(token: string): string | null {
  const one = all()[token];
  return one === undefined || one.told ? null : one.line;
}

/** Takes the line of the session `token` for the message `id`: null when
    there is none, or another message carries it now. */
export function takeLine(token: string, id: string): string | null {
  const one = all()[token];
  if (one === undefined || one.sending !== null) return null;
  one.sending = id;
  save();
  return one.line;
}

/** The message `id` that carried the line of `token` reached the agent. */
export function lineDelivered(token: string, id: string) {
  const one = all()[token];
  if (one === undefined || one.sending !== id) return;
  one.told = true;
  save();
}

/** The message `id` that carried the line of `token` never reached the
    agent, or the conversation went back on it, told or not: the next
    message carries it. */
export function lineBack(token: string, id: string) {
  const one = all()[token];
  if (one === undefined || one.sending !== id) return;
  one.sending = null;
  one.told = false;
  save();
}

/** Test seam: forgets what was read, so the next call reads the store
    again, as a restart would. */
export function rereadLines() {
  held = null;
}
