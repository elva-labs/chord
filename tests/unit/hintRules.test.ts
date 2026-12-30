import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { amongFirstConversations, conversationBegan, countConversations, FIRST_CONVERSATIONS, firstConversationsOver } from "$lib/firstConversations";
import { dayOf, mayShow, OnScreen, SHOWN_MS, type HintStanding } from "$lib/hintRules";

const NOON = new Date(2026, 11, 29, 12).getTime();
const standing = (over: Partial<HintStanding> = {}): HintStanding => ({
  on: true,
  shown: new Set(),
  day: null,
  firstOver: true,
  ...over,
});

describe("whether a hint may show", () => {
  it("shows one that was never shown", () => {
    expect(mayShow("team", standing(), NOON)).toBe(true);
  });

  it("shows none twice, with hints off, or in the first conversations", () => {
    expect(mayShow("team", standing({ shown: new Set(["team"]) }), NOON)).toBe(false);
    expect(mayShow("team", standing({ on: false }), NOON)).toBe(false);
    expect(mayShow("team", standing({ firstOver: false }), NOON)).toBe(false);
  });

  it("shows one a day, by the device's own date", () => {
    const late = new Date(2026, 11, 29, 23, 59).getTime();
    const next = new Date(2026, 11, 30, 0, 1).getTime();
    const shown = standing({ shown: new Set(["browser"]), day: dayOf(NOON) });
    expect(dayOf(NOON)).toBe("2026-12-29");
    expect(mayShow("team", shown, late)).toBe(false);
    expect(mayShow("team", shown, next)).toBe(true);
  });
});

describe("the time on screen", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("counts as shown after five seconds, once", () => {
    const shown = vi.fn();
    const clock = new OnScreen(shown);
    clock.front(true);
    vi.advanceTimersByTime(SHOWN_MS - 1);
    expect(shown).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(shown).toHaveBeenCalledOnce();
    clock.front(false);
    clock.front(true);
    vi.advanceTimersByTime(SHOWN_MS * 2);
    expect(shown).toHaveBeenCalledOnce();
  });

  it("leaves out the time behind another app", () => {
    const shown = vi.fn();
    const clock = new OnScreen(shown);
    clock.front(true);
    vi.advanceTimersByTime(3000);
    clock.front(false);
    vi.advanceTimersByTime(60_000);
    clock.front(true);
    vi.advanceTimersByTime(1999);
    expect(shown).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(shown).toHaveBeenCalledOnce();
  });

  it("does not follow the device's time", () => {
    const shown = vi.fn();
    const clock = new OnScreen(shown);
    clock.front(true);
    vi.advanceTimersByTime(1000);
    vi.setSystemTime(Date.now() + 3_600_000);
    clock.front(false);
    clock.front(true);
    vi.advanceTimersByTime(3999);
    expect(shown).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(shown).toHaveBeenCalledOnce();
  });

  it("does not count one that left sooner", () => {
    const shown = vi.fn();
    const clock = new OnScreen(shown);
    clock.front(true);
    vi.advanceTimersByTime(SHOWN_MS - 1);
    clock.leave();
    clock.front(true);
    vi.advanceTimersByTime(SHOWN_MS);
    expect(shown).not.toHaveBeenCalled();
  });
});

describe("the first conversations", () => {
  beforeEach(() => localStorage.clear());

  it("are over after five", () => {
    expect(firstConversationsOver()).toBe(false);
    countConversations(false);
    for (let one = 1; one < FIRST_CONVERSATIONS; one++) conversationBegan();
    expect(firstConversationsOver()).toBe(false);
    conversationBegan();
    expect(firstConversationsOver()).toBe(true);
  });

  it("are over for a machine that already had sessions", () => {
    countConversations(true);
    expect(firstConversationsOver()).toBe(true);
  });

  it("say what to ask for only until a hint may show", () => {
    // Neither speaks while nothing is known.
    expect([amongFirstConversations(), firstConversationsOver()]).toEqual([false, false]);
    countConversations(false);
    for (let one = 0; one < FIRST_CONVERSATIONS; one++) {
      expect([amongFirstConversations(), firstConversationsOver()]).toEqual([true, false]);
      conversationBegan();
    }
    expect([amongFirstConversations(), firstConversationsOver()]).toEqual([false, true]);
  });

  it("are counted on when the window opens again with sessions", () => {
    countConversations(false);
    conversationBegan();
    countConversations(true);
    expect(firstConversationsOver()).toBe(false);
  });
});
