import { getContext, setContext } from "svelte";

/**
 * The token of the session whose thread is drawn, shared with its steps,
 * so the step of a call on a conductor's tool can say where the call was
 * carried out.
 */

const CALLER = Symbol("caller");

export function shareCaller(token: () => string | null) {
  setContext(CALLER, token);
}

/** The token of the session the thread this is drawn in is of; null
    outside one, or for a session with none. */
export function callerToken(): () => string | null {
  return getContext<(() => string | null) | undefined>(CALLER) ?? (() => null);
}
