import type { Page } from "@playwright/test";
import type { Core } from "../../src/core";
import type { GateState, GateView, Insets, Phone, SessionsList, Stage, Unlocked } from "../../src/phone";

/** What a spec sets of the fake phone before the page loads. */
export interface FakePhone {
  stage?: Stage;
  insets?: Insets;
  /** Where the lock stands when the page loads; open unless set. */
  gate?: GateState;
  /** The answers to the unlocks in turn; each one after them opens. An
      unlock that opens tells the page the lock is open. */
  unlocks?: Unlocked[];
  /** The lock's settings refuse to open. */
  settingsFail?: boolean;
  /** The sessions list; a phone that follows no account without it. */
  sessions?: SessionsList;
}

/** What the page did through the fakes, read back by a spec. */
export interface Heard {
  bars: boolean[];
  opened: string[];
  unlocks: number;
  settings: number;
  /** Calls refused because the lock was not open. */
  refused: number;
  /** How often Try now was pressed. */
  tried: number;
}

/**
 * Puts a fake behind both of the phone's seams before the app loads: the
 * core it shares with the desktop, as `__CHORD_PHONE_CORE__`, and what
 * only a phone does, as `__CHORD_PHONE__`. The insets can be moved later
 * with `moveInsets`, as Android moves them.
 *
 * The function is serialised into the page, so it refers to nothing outside
 * itself.
 */
export async function installFakePhone(page: Page, options: FakePhone = {}) {
  await page.addInitScript((options: FakePhone) => {
    const heard: Heard = { bars: [], opened: [], unlocks: 0, settings: 0, refused: 0, tried: 0 };
    let insets: Insets = options.insets ?? { top: 0, right: 0, bottom: 0, left: 0 };
    const listeners = new Set<(insets: Insets) => void>();
    let gate: GateState = options.gate ?? "open";
    const unlocks = [...(options.unlocks ?? [])];
    const gateListeners = new Set<(view: GateView) => void>();
    const tell = (view: GateView) => {
      gate = view.state;
      for (const listener of gateListeners) listener(view);
    };
    let sessions: SessionsList = options.sessions ?? { inAccount: false, relay: { state: "signed_out" }, machines: [], sessions: [] };
    const sessionListeners = new Set<(list: SessionsList) => void>();
    const core: Core = {
      async openUrl(url) {
        heard.opened.push(url);
      },
    };
    const phone: Phone = {
      async gate() {
        return { state: gate, ask: false };
      },
      async onGate(listener) {
        gateListeners.add(listener);
        return () => gateListeners.delete(listener);
      },
      async unlock() {
        heard.unlocks += 1;
        if (gate !== "locked") return "not-locked";
        const answer = unlocks.shift() ?? "opened";
        if (answer === "opened") tell({ state: "open", ask: false });
        return answer;
      },
      async openLockSettings() {
        heard.settings += 1;
        if (options.settingsFail) throw new Error("no settings");
      },
      async stage() {
        if (gate !== "open") {
          heard.refused += 1;
          throw { message: "Chord is locked." };
        }
        return options.stage ?? { issuer: "https://chord.elva.land/", production: true };
      },
      async sessions() {
        if (gate !== "open") {
          heard.refused += 1;
          throw { message: "Chord is locked." };
        }
        return sessions;
      },
      async onSessions(listener) {
        sessionListeners.add(listener);
        return () => sessionListeners.delete(listener);
      },
      async tryNow() {
        heard.tried += 1;
      },
      insets: () => insets,
      onInsets(listener) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      systemBars(dark) {
        heard.bars.push(dark);
      },
    };
    const page = window as unknown as Record<string, unknown>;
    page.__CHORD_PHONE_CORE__ = core;
    page.__CHORD_PHONE__ = phone;
    page.__HEARD__ = heard;
    page.__TELL_GATE__ = tell;
    page.__SET_SESSIONS__ = (next: SessionsList) => {
      sessions = next;
      if (gate !== "open") return;
      for (const listener of sessionListeners) listener(next);
    };
    page.__MOVE_INSETS__ = (next: Insets) => {
      insets = next;
      for (const listener of listeners) listener(next);
    };
  }, options);
}

export async function heard(page: Page): Promise<Heard> {
  return page.evaluate(() => (window as unknown as { __HEARD__: Heard }).__HEARD__);
}

export async function moveInsets(page: Page, insets: Insets) {
  await page.evaluate((insets) => (window as unknown as { __MOVE_INSETS__: (i: Insets) => void }).__MOVE_INSETS__(insets), insets);
}

/** Tells the page the lock moved, as the app's Rust does. */
export async function tellGate(page: Page, view: GateView) {
  await page.evaluate((view) => (window as unknown as { __TELL_GATE__: (v: GateView) => void }).__TELL_GATE__(view), view);
}

/** Gives the page a new sessions list, as the app's Rust does when it
    changes. A locked page is told nothing. */
export async function setSessions(page: Page, list: SessionsList) {
  await page.evaluate(
    (list) => (window as unknown as { __SET_SESSIONS__: (l: SessionsList) => void }).__SET_SESSIONS__(list),
    list,
  );
}
