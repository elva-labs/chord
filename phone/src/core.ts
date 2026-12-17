import { invoke } from "@tauri-apps/api/core";
import type { Core as DesktopCore } from "$lib/coreTypes";

/**
 * The phone's core, which the phone build serves as `$lib/core`.
 *
 * Components shared with the desktop import `$lib/core` and call `core()`.
 * Here that name is this module: it states what `$lib/coreTypes` holds,
 * the desktop's types and the constants that need no window, as the
 * desktop's core does, and a `Core` that holds only the calls a phone has.
 * A shared component that calls anything else fails the phone's type
 * check. The phone's bundle carries nothing of the desktop's core itself.
 *
 * What only a phone does is a second interface, in `phone.ts`.
 */

export * from "$lib/coreTypes";

/** The calls a phone has, each with the desktop's own signature. */
export type Core = Pick<DesktopCore, "openUrl">;

const tauriCore: Core = {
  openUrl: (url) => invoke("plugin:opener|open_url", { url }),
};

/** A page outside the app, with no core behind it. */
const detachedCore: Core = {
  async openUrl() {},
};

declare global {
  interface Window {
    /** Set by the browser tests before the app loads. The desktop's fake
        is `__CHORD_CORE__`. */
    __CHORD_PHONE_CORE__?: Core;
    /** Set by Tauri in the app's own WebView. */
    __TAURI_INTERNALS__?: unknown;
  }
}

export function core(): Core {
  if (typeof window === "undefined") return detachedCore;
  if (window.__CHORD_PHONE_CORE__) return window.__CHORD_PHONE_CORE__;
  if (window.__TAURI_INTERNALS__) return tauriCore;
  return detachedCore;
}
