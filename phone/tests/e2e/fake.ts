import type { Page } from "@playwright/test";
import type { Core } from "../../src/core";
import type { Insets, Phone, Stage } from "../../src/phone";

/** What a spec sets of the fake phone before the page loads. */
export interface FakePhone {
  stage?: Stage;
  insets?: Insets;
}

/** What the page did through the fakes, read back by a spec. */
export interface Heard {
  bars: boolean[];
  opened: string[];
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
    const heard: Heard = { bars: [], opened: [] };
    let insets: Insets = options.insets ?? { top: 0, right: 0, bottom: 0, left: 0 };
    const listeners = new Set<(insets: Insets) => void>();
    const core: Core = {
      async openUrl(url) {
        heard.opened.push(url);
      },
    };
    const phone: Phone = {
      async stage() {
        return options.stage ?? { issuer: "https://chord.elva.land/", production: true };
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
