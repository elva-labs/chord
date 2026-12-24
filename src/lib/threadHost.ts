import { getContext, setContext, type Component } from "svelte";

/**
 * What a thread knows of the window it is drawn in, beyond the
 * conversation: what the window kept of the messages sent from it, the
 * names of its sessions, and the ways to them. The window sets it once
 * over everything it draws; a thread drawn under none says only what its
 * conversation holds and offers no way to another session.
 */

/** Who sent a message to a session other than the user. */
export interface Sender {
  /** The sending session's id, as the tools name it, where the window
      knows it. */
  id: string | null;
  name: string;
  /** Its row, when the window has one to go to. */
  key: string | null;
  /** The workbench itself sent it, with what the sessions this one
      started did, and no session did. */
  workbench?: boolean;
  /** A plugin sent it, which the thread shows as it was sent. */
  plugin?: boolean;
  /** It is what the session that started a subagent asked it, drawn as
      that session's ask in a box of its own. */
  asked?: boolean;
}

export interface ThreadHost {
  /** When a message sent from this window was sent, in milliseconds since
      the epoch, for one whose events do not say. */
  timeOf(message: string): number | null;
  /** How many of a message's images did not reach the agent, or null when
      all did. */
  leftOutOf(message: string): number | null;
  /** A session's name by its id, or null for one the window does not know. */
  sessionName(id: string): string | null;
  /** A harness's name as a product by its id, or null for one the window
      does not know. */
  harnessLabel(id: string): string | null;
  /** Opens the session with this row key. Null where a thread offers no
      way to another session. */
  goTo: ((key: string) => void) | null;
  /** What stands under a run for the sessions it started, by their ids.
      Null where nothing does. */
  started: Component<{ ids: string[] }> | null;
}

const HOST = Symbol("threadHost");

const NONE: ThreadHost = {
  timeOf: () => null,
  leftOutOf: () => null,
  sessionName: () => null,
  harnessLabel: () => null,
  goTo: null,
  started: null,
};

/** Sets what the threads drawn under the calling component are given. */
export function hostThreads(host: ThreadHost) {
  setContext(HOST, host);
}

/** What the thread being drawn is given by its window. */
export function threadHost(): ThreadHost {
  return getContext<ThreadHost | undefined>(HOST) ?? NONE;
}
