import { demoPhone } from "./phone";

let current = $state.raw<ReturnType<typeof demoPhone> | null>(null);

export function demo() {
  return current;
}

export function enter() {
  current ??= demoPhone();
}

export function leave() {
  current?.dispose();
  current = null;
}

/** A modal dialog makes everything outside it inert, including Leave. */
export const strip = $state({ inDialog: false });
