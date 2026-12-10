import { SvelteMap } from "svelte/reactivity";
import type { SessionFork } from "$lib/core";

/**
 * Where each conversation forked in Chord was forked from, by machine and
 * conversation id, as the core keeps it in each machine's session store.
 * The window takes them from every snapshot of the store, and keeps a
 * fork it started at once, ahead of the next snapshot.
 */

const stored = new SvelteMap<string, SvelteMap<string, SessionFork>>();

/** Takes the forks of one machine's session store snapshot. */
export function takeStoredForks(host: string | null, forks: Record<string, SessionFork> | undefined) {
  stored.set(host ?? "", new SvelteMap(Object.entries(forks ?? {})));
}

/** The forks kept on a machine, by conversation id. */
export function storedForks(host: string | null): ReadonlyMap<string, SessionFork> | null {
  return stored.get(host ?? "") ?? null;
}

/** Keeps a fork started here until the store's next snapshot says it. */
export function keepFork(host: string | null, conversation: string, fork: SessionFork) {
  let all = stored.get(host ?? "");
  if (all === undefined) {
    all = new SvelteMap();
    stored.set(host ?? "", all);
  }
  if (!all.has(conversation)) all.set(conversation, fork);
}

/** Test seam. */
export function resetForkStore() {
  stored.clear();
}
