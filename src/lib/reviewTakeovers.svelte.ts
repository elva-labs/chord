import { SvelteSet } from "svelte/reactivity";

/** Attempts whose limit is continued by the gate, rather than by their conversation. */
export const reviewTakeovers = new SvelteSet<string>();
