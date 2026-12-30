/** Says when what limits a session changed, by its conversation: whoever
    keeps the record of all of them follows it. */
import { createSubscriber } from "svelte/reactivity";

let changed: (() => void) | undefined;

export const followLimits = createSubscriber((update) => {
  changed = update;
  return () => { changed = undefined; };
});

export function limitsChanged() {
  changed?.();
}
