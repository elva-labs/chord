import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/**
 * What only a phone does, beside the core it shares with the desktop.
 *
 * The app's Rust answers the calls that reach the account; the Android
 * activity answers what the page needs of the screen, the system bars'
 * insets and their appearance, through a small bridge it puts on the
 * window as `ChordSystem`. Neither ever hands the page a key or a token.
 *
 * The app's lock is Rust's: until it is open, every call that answers with
 * data is refused, and the page shows the lock's own screens.
 */

/** The account service a build talks to. A debug build talks to a
    development stage, and names none when it was built without one. */
export interface Stage {
  issuer: string | null;
  production: boolean;
}

/** Where the app's lock stands: its stores opening, its stores that did not
    open, a phone with no screen lock, locked, or open. */
export type GateState = "starting" | "unavailable" | "no-screen-lock" | "locked" | "open";

export interface GateView {
  state: GateState;
  /** The app has just started locked, or the phone was just unlocked: the
      page asks for the prompt. */
  ask: boolean;
}

/** How an unlock ended. */
export type Unlocked = "opened" | "failed" | "cancelled" | "unavailable" | "not-locked";

/** The event the app's Rust sends each change of the lock in. */
export const GATE_CHANGED = "chord-gate";

/** Where the system's bars and the display's cutout cover the page, in CSS
    pixels. The page is drawn under them, edge to edge. */
export interface Insets {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export const NO_INSETS: Insets = { top: 0, right: 0, bottom: 0, left: 0 };

export interface Phone {
  gate(): Promise<GateView>;
  /** Calls `heard` with each change of the lock, until the function it
      resolves to is called. It resolves once it is listening. */
  onGate(heard: (view: GateView) => void): Promise<() => void>;
  /** Shows the prompt for a fingerprint, face or the phone's code, and
      opens the app when it is passed. */
  unlock(): Promise<Unlocked>;
  /** Opens the system's settings where a screen lock is set. */
  openLockSettings(): Promise<void>;
  stage(): Promise<Stage>;
  /** The insets as the system reports them now. */
  insets(): Insets;
  /** Calls `heard` each time the insets change, until the returned
      function is called. */
  onInsets(heard: (insets: Insets) => void): () => void;
  /** Draws the bars' icons light over a dark page, or dark over a light
      one. */
  systemBars(dark: boolean): void;
}

/** The bridge the Android activity puts on the window. */
interface ChordSystem {
  insets(): string;
  bars(dark: boolean): void;
}

/** The event the activity sends when the insets change. */
export const INSETS_CHANGED = "chord-insets";

export function readInsets(raw: unknown): Insets {
  if (typeof raw !== "string") return NO_INSETS;
  try {
    const parsed = JSON.parse(raw) as Partial<Record<keyof Insets, unknown>>;
    const side = (value: unknown) => (typeof value === "number" && Number.isFinite(value) && value > 0 ? value : 0);
    return { top: side(parsed.top), right: side(parsed.right), bottom: side(parsed.bottom), left: side(parsed.left) };
  } catch {
    return NO_INSETS;
  }
}

function bridge(): ChordSystem | undefined {
  return window.ChordSystem;
}

const tauriPhone: Phone = {
  gate: () => invoke<GateView>("gate"),
  onGate: (heard) => listen<GateView>(GATE_CHANGED, (event) => heard(event.payload)),
  unlock: () => invoke<Unlocked>("unlock"),
  openLockSettings: () => invoke<void>("open_lock_settings"),
  stage: () => invoke<Stage>("stage"),
  insets: () => readInsets(bridge()?.insets()),
  onInsets(heard) {
    const listener = () => heard(tauriPhone.insets());
    window.addEventListener(INSETS_CHANGED, listener);
    return () => window.removeEventListener(INSETS_CHANGED, listener);
  },
  systemBars(dark) {
    bridge()?.bars(dark);
  },
};

/** A page outside the app: open, with no bars and no account service. */
const detachedPhone: Phone = {
  async gate() {
    return { state: "open", ask: false };
  },
  onGate: async () => () => {},
  async unlock() {
    return "not-locked";
  },
  async openLockSettings() {},
  async stage() {
    return { issuer: null, production: false };
  },
  insets: () => NO_INSETS,
  onInsets: () => () => {},
  systemBars() {},
};

declare global {
  interface Window {
    ChordSystem?: ChordSystem;
    /** Set by the browser tests before the app loads. */
    __CHORD_PHONE__?: Phone;
  }
}

export function phone(): Phone {
  if (typeof window === "undefined") return detachedPhone;
  if (window.__CHORD_PHONE__) return window.__CHORD_PHONE__;
  if (window.__TAURI_INTERNALS__) return tauriPhone;
  return detachedPhone;
}
