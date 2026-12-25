import { demo } from "./demo/demo.svelte";
import { invoke } from "@tauri-apps/api/core";
import type { Core as DesktopCore } from "$lib/coreTypes";
import { accountPhone, phone } from "./phone";
import { onceOpen } from "./gate.svelte";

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

/** The calls a phone has, each with the desktop's own signature.
    `historyImages` is given a history named by the machine, as its
    project, and the token of the session the phone follows: the app's
    Rust reads the images where that session's row says it is kept. */
export type Core = Pick<DesktopCore, "openUrl" | "copyText" | "historyImages">;

const tauriCore: Core = {
  openUrl: (url) => invoke("plugin:opener|open_url", { url }),
  copyText: (text) => navigator.clipboard.writeText(text),
  historyImages: (of, refs) => {
    const scoped = accountPhone(phone());
    return onceOpen(() => scoped.conversationCall(of.project, of.session, "history_images", { refs }));
  },
};

/** A page outside the app, with no core behind it. */
const detachedCore: Core = {
  async openUrl() {},
  async copyText() {},
  async historyImages(_of, refs) {
    return refs.map(() => null);
  },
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
  const device = window.__CHORD_PHONE_CORE__ ?? (window.__TAURI_INTERNALS__ ? tauriCore : detachedCore);
  return demo() ? { ...detachedCore, copyText: text => device.copyText(text) } : device;
}
