import { SvelteMap } from "svelte/reactivity";
import type { SessionFork } from "$lib/core";

/**
 * Where each conversation forked in Chord was forked from, by machine and
 * conversation id, as the core keeps it in each machine's session store.
 * The window takes them from every snapshot of the store. The core keeps
 * a fork once something is said in it; a fork started here is kept here
 * meanwhile, until a snapshot holds it.
 */

const stored = new SvelteMap<string, SvelteMap<string, SessionFork>>();
/** The forks started here that no snapshot holds yet, by machine. */
const started = new SvelteMap<string, SvelteMap<string, SessionFork>>();

/** Takes the forks of one machine's session store snapshot. */
export function takeStoredForks(host: string | null, forks: Record<string, SessionFork> | undefined) {
  const all = new SvelteMap(Object.entries(forks ?? {}));
  stored.set(host ?? "", all);
  const here = started.get(host ?? "");
  if (here !== undefined) for (const conversation of all.keys()) here.delete(conversation);
}

/** The forks kept on a machine, by conversation id. */
export function storedForks(host: string | null): ReadonlyMap<string, SessionFork> | null {
  return stored.get(host ?? "") ?? null;
}

/** The forks started here on a machine that its store does not hold yet,
    by conversation id. */
export function startedForks(host: string | null): ReadonlyMap<string, SessionFork> | null {
  return started.get(host ?? "") ?? null;
}

/** Keeps a fork started here until the store's snapshot holds it. */
export function keepFork(host: string | null, conversation: string, fork: SessionFork) {
  if (stored.get(host ?? "")?.has(conversation)) return;
  let all = started.get(host ?? "");
  if (all === undefined) {
    all = new SvelteMap();
    started.set(host ?? "", all);
  }
  if (!all.has(conversation)) all.set(conversation, fork);
}

/** Lets go of a fork started here that is no longer a fork, or no longer
    under this conversation. */
export function forgetFork(host: string | null, conversation: string) {
  started.get(host ?? "")?.delete(conversation);
}

/** Test seam. */
export function resetForkStore() {
  stored.clear();
  started.clear();
}
