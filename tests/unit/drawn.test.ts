import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync } from "svelte";
import { toStore } from "svelte/store";
import { browser, coversBrowser, resetBrowser } from "$lib/browser.svelte";
import { overlayHoldsKeyboard } from "$lib/layout.svelte";
import { windowDialog, windowDialogs } from "$lib/windowDialogs.svelte";

// What is on the page and out of layout, as a sheet of a conversation that
// is not in front, holds nothing. jsdom lays nothing out, so the test says
// when sizes changed.

let observers: { callback: () => void }[] = [];
const laidOut = () => {
  for (const one of observers) one.callback();
  flushSync();
};

let conversation: HTMLElement;
let sheet: HTMLElement;

beforeEach(() => {
  observers = [];
  vi.stubGlobal(
    "ResizeObserver",
    class {
      one: { callback: () => void };
      constructor(callback: () => void) {
        this.one = { callback };
      }
      observe() {
        observers.push(this.one);
      }
      unobserve() {}
      disconnect() {
        observers = observers.filter((one) => one !== this.one);
      }
    },
  );
  conversation = document.createElement("div");
  sheet = document.createElement("div");
  sheet.setAttribute("aria-modal", "true");
  sheet.tabIndex = -1;
  conversation.append(sheet);
  document.body.append(conversation);
});

afterEach(() => {
  conversation.remove();
  resetBrowser();
  vi.unstubAllGlobals();
});

describe("a dialog in a conversation that goes out of sight", () => {
  it("leaves the window's dialogs until it is drawn again, and says so to what follows them", () => {
    const seen: number[] = [];
    const stop = toStore(() => windowDialogs().length).subscribe((up) => seen.push(up));
    const off = windowDialog(() => {})(sheet);
    flushSync();
    conversation.style.display = "none";
    // Asked before anything was laid out, as a key pressed at once does.
    expect(windowDialogs()).toEqual([]);
    laidOut();
    conversation.style.display = "";
    laidOut();
    expect(seen).toEqual([0, 1, 0, 1]);
    off?.();
    flushSync();
    expect(seen.at(-1)).toBe(0);
    expect(observers).toEqual([]);
    stop();
  });

  it("is told of when it is put on the page before it is drawn", () => {
    conversation.style.display = "none";
    const seen: number[] = [];
    const stop = toStore(() => windowDialogs().length).subscribe((up) => seen.push(up));
    const off = windowDialog(() => {})(sheet);
    flushSync();
    conversation.style.display = "";
    laidOut();
    expect(seen.at(-1)).toBe(1);
    off?.();
    stop();
  });

  it("uncovers the browser's page until it is drawn again", () => {
    const covering = coversBrowser(sheet);
    expect(browser.covered).toBe(true);
    conversation.style.display = "none";
    laidOut();
    expect(browser.covered).toBe(false);
    conversation.style.display = "";
    laidOut();
    expect(browser.covered).toBe(true);
    conversation.style.display = "none";
    laidOut();
    covering.destroy();
    expect(browser.covered).toBe(false);
  });

  it("does not hold the keyboard it had", () => {
    sheet.focus();
    expect(overlayHoldsKeyboard()).toBe(true);
    conversation.style.display = "none";
    expect(overlayHoldsKeyboard()).toBe(false);
  });
});
