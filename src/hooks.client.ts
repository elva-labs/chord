// Runs before any part of the app is loaded, so the window's stored state
// is under Chord's names and read from the core before a store reads it, and
// the harnesses the core describes are known before anything lists or names
// one.
import type { ClientInit } from "@sveltejs/kit/hooks";
import { core } from "$lib/core";
import { loadHarnesses } from "$lib/harness.svelte";
import { installedWindow, smallWindow } from "$lib/desktopSnapshot";
import { migrateStorage } from "$lib/migrate";
import { openWindowStorage } from "$lib/windowStorage";

async function openStorage() {
  await migrateStorage(localStorage, () => core().orchestratorDir());
  const { windowRecordsRead: read, windowRecordsWrite: write } = core();
  // A development window has storage of its own and shares the core's
  // records with the installed app, so it leaves them alone. The records
  // are the main window's: with two windows taking them in at once, one
  // could remove what the other has yet to read.
  if (read && write && !smallWindow(location.pathname) && installedWindow(import.meta.env.DEV, !!window.__CHORD_CORE__))
    await openWindowStorage({ read, write });
}

export const init: ClientInit = async () => {
  await Promise.all([openStorage(), loadHarnesses()]);
};
