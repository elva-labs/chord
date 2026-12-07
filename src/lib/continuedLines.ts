/**
 * The line a session continued from another machine is told ahead of the
 * first message the user sends it: where it moved from, what came and what
 * was left out. It is kept by the session's token, which stays the same
 * across restarts, until a message carrying it reaches the agent.
 *
 * A message takes the line under its own id while it is on its way, so a
 * second message sent meanwhile goes without it. Once the agent takes that
 * message the line is gone; where the message fails, is dropped or the
 * conversation goes back on it, the line waits for the next message
 * again. A line still on its way when the window closed waits again after
 * a restart, since whether its message arrived is not known then: told
 * twice is better than not told at all.
 *
 * Nothing here knows how a message is sent, so a session of any kind can
 * take the line ahead of its first message.
 */

const KEY = "chord.continuedLines";

interface Held {
  line: string;
  /** The id of the message carrying it while that is on its way. */
  sending: string | null;
}

let held: Record<string, Held> | null = null;

function all(): Record<string, Held> {
  if (held !== null) return held;
  held = {};
  try {
    const raw = localStorage.getItem(KEY);
    const read: unknown = raw === null ? null : JSON.parse(raw);
    if (read !== null && typeof read === "object") {
      for (const [token, one] of Object.entries(read as Record<string, unknown>)) {
        const line = (one as { line?: unknown } | null)?.line;
        if (typeof line === "string") held[token] = { line, sending: null };
      }
    }
  } catch {
    // A store that cannot be read holds no line.
  }
  return held;
}

function save() {
  try {
    localStorage.setItem(KEY, JSON.stringify(all()));
  } catch {
    // Non-fatal: the line lasts while the window does.
  }
}

/** Keeps `line` to go ahead of the next message the user sends the
    session `token`. */
export function keepLine(token: string, line: string) {
  all()[token] = { line, sending: null };
  save();
}

/** The line waiting for the session `token`, whether or not a message is
    carrying it now. */
export function lineFor(token: string): string | null {
  return all()[token]?.line ?? null;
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
  delete all()[token];
  save();
}

/** The message `id` that carried the line of `token` never reached the
    agent, or the conversation went back on it: the next message carries
    it. */
export function lineBack(token: string, id: string) {
  const one = all()[token];
  if (one === undefined || one.sending !== id) return;
  one.sending = null;
  save();
}

/** Test seam: forgets what was read, so the next call reads the store
    again, as a restart would. */
export function rereadLines() {
  held = null;
}
