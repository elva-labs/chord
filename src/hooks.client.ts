// Runs before any part of the app is loaded, so the window's stored state
// is under Chord's names before a store reads it, and the harnesses the
// core describes are known before anything lists or names one.
import { invoke } from "@tauri-apps/api/core";
import type { ClientInit } from "@sveltejs/kit";
import { core } from "$lib/core";
import { loadHarnesses } from "$lib/harness.svelte";
import { migrateStorage } from "$lib/migrate";

async function watchInput() {
  if (await invoke<boolean>("needs_notification_input")) {
    // The host uses this only where the system cannot report idle time.
    let last = -Infinity;
    const input = (event: Event) => {
      const now = performance.now();
      if (!event.isTrusted || now - last < 1000) return;
      last = now;
      void invoke("notification_input");
    };
    for (const type of ["keydown", "pointerdown", "pointermove", "wheel"]) {
      window.addEventListener(type, input, { capture: true, passive: true });
    }
  }
}

export const init: ClientInit = async () => {
  if (window.__TAURI_INTERNALS__) void watchInput().catch(console.error);
  await Promise.all([migrateStorage(localStorage, () => core().orchestratorDir()), loadHarnesses()]);
};
