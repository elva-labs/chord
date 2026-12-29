/**
 * When a one-time hint may show. A hint is a line about something Chord
 * can do, shown once ever, at most one a day on each device, and only
 * after the first conversations of somebody new to Chord.
 */

export const HINTS = ["team", "browser", "phoneNotifications"] as const;
export type HintId = (typeof HINTS)[number];

/** How long nothing may happen before a hint comes. */
export const QUIET_MS = 3000;
/** How long a hint is on screen, with nothing over it, to count as shown. */
export const SHOWN_MS = 5000;

/** The day of a moment where the device is, as "2026-12-29". */
export function dayOf(at: number): string {
  const day = new Date(at);
  const two = (part: number) => String(part).padStart(2, "0");
  return `${day.getFullYear()}-${two(day.getMonth() + 1)}-${two(day.getDate())}`;
}

export interface HintStanding {
  /** The switch in Settings. */
  on: boolean;
  /** The hints that were shown, or whose feature was used, on any device. */
  shown: ReadonlySet<string>;
  /** The day this device last showed a hint, or null for none yet. */
  day: string | null;
  /** Whether the first conversations of somebody new are over. */
  firstOver: boolean;
}

/** Whether the hint may show on this device now. */
export function mayShow(hint: HintId, standing: HintStanding, now: number): boolean {
  return standing.on && standing.firstOver && !standing.shown.has(hint) && standing.day !== dayOf(now);
}

/**
 * Counts how long a hint is on screen with Chord in front, and calls
 * `shown` once when that comes to `SHOWN_MS`. Time behind another app or
 * under something open does not count. It is measured on a clock that
 * setting the device's time does not move.
 */
export class OnScreen {
  #left = SHOWN_MS;
  #since: number | null = null;
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly shown: () => void) {}

  front(is: boolean) {
    if (is === (this.#since !== null) || this.#left <= 0) return;
    if (is) {
      this.#since = performance.now();
      this.#timer = setTimeout(() => {
        this.#left = 0;
        this.#since = null;
        this.shown();
      }, this.#left);
      return;
    }
    clearTimeout(this.#timer);
    this.#left = Math.max(1, this.#left - (performance.now() - this.#since!));
    this.#since = null;
  }

  /** The hint left the screen: nothing more is counted. */
  leave() {
    clearTimeout(this.#timer);
    this.#left = 0;
    this.#since = null;
  }
}
