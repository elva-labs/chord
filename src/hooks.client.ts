// Runs before any part of the app is loaded, so the window's stored state
// is under Chord's names before a store reads it, and the harnesses the
// core describes are known before anything lists or names one.
import type { ClientInit } from "@sveltejs/kit/hooks";
import { core } from "$lib/core";
import { loadHarnesses } from "$lib/harness.svelte";
import { migrateStorage } from "$lib/migrate";

export const init: ClientInit = async () => {
  await Promise.all([migrateStorage(localStorage, () => core().orchestratorDir()), loadHarnesses()]);
};
