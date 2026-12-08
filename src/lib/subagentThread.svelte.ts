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

/** What a read of a subagent's conversation came to. */
export type ThreadRead<T> = { ok: true; value: T } | { ok: false; error: unknown };

/**
 * Reads a subagent's conversation one read at a time. A read asked for
 * while another is out waits as the one that follows it: a poll does not
 * wait, and is dropped, while a read that must see the latest records does,
 * and its answer replaces that of the read it follows. An answer lands
 * only for the thread last asked for, and never once the reader is
 * disposed.
 */
export function threadReader<T>(read: (thread: string) => Promise<T>, apply: (outcome: ThreadRead<T>) => void) {
  let current: string | null = null;
  let running = false;
  let pending: string | null = null;
  let disposed = false;

  async function run(thread: string) {
    running = true;
    let outcome: ThreadRead<T>;
    try {
      outcome = { ok: true, value: await read(thread) };
    } catch (error) {
      outcome = { ok: false, error };
    }
    running = false;
    if (disposed) return;
    if (pending !== null) {
      const next = pending;
      pending = null;
      void run(next);
      return;
    }
    if (thread === current) apply(outcome);
  }

  return {
    /** Asks for a read of the thread: `follow` has it wait for the read
        out now, where a poll is dropped. */
    request(thread: string, follow = false) {
      if (disposed) return;
      const switched = thread !== current;
      current = thread;
      if (!running) void run(thread);
      else if (follow || switched) pending = thread;
    },
    /** Lets no answer land from now on. */
    dispose() {
      disposed = true;
      pending = null;
    },
  };
}
