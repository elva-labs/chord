/**
 * What waits to be said to a session whose live run is a terminal.
 *
 * A row can ask for a conversation and find its session already running in
 * a terminal, which it then shows. Its first prompt and the messages sent
 * to it meanwhile are typed in there, each once a turn of the agent has
 * ended, since a line typed into a menu could answer it. Until then the
 * pane says they wait, and the user can send or drop them. A line the
 * agent would run as a command waits for the user. What waits is on record
 * with the row, so it outlives a reload of the window.
 */
import { SvelteMap } from "svelte/reactivity";
import { idle, oneLine, runsShell, slashLed, typeLine } from "$lib/conductor.svelte";
import { send as sendIntegrated } from "$lib/integrated.svelte";
import { byKey, drafting, onTerminalRun, type Session } from "$lib/sessions.svelte";

/** The words that wait, oldest first, by the row's key. */
const waiting = new SvelteMap<string, string[]>();
/** What stops watching each row that has words waiting. */
const watching = new Map<string, () => void>();
/** The rows a line is being typed into from here. */
const typing = new Set<string>();

export function waitingFor(key: string): string[] {
  return waiting.get(key) ?? [];
}

/** Lets go of all that waits for a row. */
export function dropWaiting(key: string) {
  waiting.delete(key);
  watching.get(key)?.();
  watching.delete(key);
}

const needsUser = (words: string) => runsShell(words) || slashLed(words);

/** Whether the row can be sent words now, at rest or not. */
export function reachable(row: Session): boolean {
  return row.status === "running" && (row.kind === "integrated" || row.ptyId !== null);
}

/** What the pane says of the words that wait, or null for none. */
export function waitingLine(key: string): string | null {
  const [next, ...rest] = waitingFor(key);
  if (next === undefined) return null;
  const when = needsUser(next) ? "Waits for you to send it" : "Goes to the agent once its turn ends";
  const more = rest.length === 0 ? "" : ` (and ${rest.length} more)`;
  return `${when}: “${oneLine(next)}”${more}`;
}

/** Sends a row the words that have waited longest. `held` stops a line
    short of its Enter. */
async function deliver(key: string, held?: () => boolean) {
  const row = byKey(key);
  const next = waitingFor(key)[0];
  if (row === null || next === undefined || typing.has(key) || !reachable(row)) return;
  typing.add(key);
  try {
    if (row.kind === "integrated") {
      if (sendIntegrated(key, next) === null) return;
    } else await typeLine(key, row.ptyId!, oneLine(next), held, "user");
    sent(key, next);
  } catch (error) {
    // The words stand on the terminal's line, for the user to send.
    if (error instanceof Error && error.message === "held before Enter" && drafting(key)) sent(key, next);
  } finally {
    typing.delete(key);
  }
}

function sent(key: string, words: string) {
  const left = waitingFor(key);
  if (left[0] !== words) return;
  if (left.length === 1) dropWaiting(key);
  else waiting.set(key, left.slice(1));
}

/** The user sends the words that have waited longest, whatever the agent
    is at. */
export function sendWaitingNow(key: string): Promise<void> {
  return deliver(key);
}

/** Holds words for a row until they are sent, dropped or the row closes.
    The record of the open rows keeps them with it. */
export function holdWaiting(key: string, words: string[]) {
  waiting.set(key, [...waitingFor(key), ...words]);
  if (watching.has(key)) return;
  const stop = $effect.root(() => {
    $effect(() => {
      const row = byKey(key);
      if (row === null) {
        queueMicrotask(() => dropWaiting(key));
        return;
      }
      const next = waitingFor(key)[0];
      if (next === undefined || needsUser(next) || !idle(row)) return;
      queueMicrotask(() => void deliver(key, () => {
        const now = byKey(key);
        return now === null || !idle(now) || waitingFor(key)[0] !== next;
      }));
    });
  });
  watching.set(key, stop);
}

onTerminalRun(holdWaiting);

/** Test seam. */
export function resetTerminalWork() {
  for (const key of [...watching.keys()]) dropWaiting(key);
  waiting.clear();
}
