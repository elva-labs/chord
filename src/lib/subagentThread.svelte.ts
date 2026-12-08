import { getContext, setContext } from "svelte";

/**
 * A subagent's own conversation open in the agent pane, for a harness
 * whose subagents are conversations of their own. It stands over its
 * session's conversation, read from the agent's records and read only:
 * the agent directs its subagents, and the user writes to the session
 * that started them. One is open at a time, and only while its session is
 * the one on screen.
 */

export interface OpenThread {
  /** The key of the session whose subagent it is. */
  key: string;
  /** The call that started the subagent. */
  call: string;
  /** The subagent's conversation, by the id the agent keeps it under. */
  thread: string;
}

export const subagentThread = $state<{ open: OpenThread | null }>({ open: null });

/** Opens a subagent's conversation over its session's. */
export function openSubagentThread(open: OpenThread) {
  subagentThread.open = { ...open };
}

/** Goes back from a subagent's conversation to its session's. */
export function closeSubagentThread() {
  subagentThread.open = null;
}

/** The subagent's conversation open over the session with this key, if
    one is. */
export function openThreadOf(key: string | null): OpenThread | null {
  const open = subagentThread.open;
  return open !== null && open.key === key ? open : null;
}

const OPENER = Symbol("subagent-thread-opener");

/** Opens the conversation of the subagent a call in this thread started,
    by its id. */
export type ThreadOpener = (call: string, thread: string) => void;

/** Gives the steps of a thread the way to their subagents' conversations,
    for a harness whose subagents have conversations of their own. */
export function provideThreadOpener(opener: ThreadOpener | null) {
  setContext(OPENER, opener);
}

/** The way to a subagent's conversation from a step, or null where its
    subagents have none. */
export function threadOpener(): ThreadOpener | null {
  return getContext<ThreadOpener | null | undefined>(OPENER) ?? null;
}
