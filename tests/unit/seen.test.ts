import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  MOST_KEPT,
  STOPS_AFTER,
  cameBack,
  cameOnScreen,
  forgetSeen,
  loadSeen,
  resetSeen,
  seen,
  seenAt,
  steppedTo,
  usedOnScreen,
} from "$lib/seen.svelte";

const KEY = "chord.seenSessions";

beforeEach(() => {
  vi.useFakeTimers();
  localStorage.clear();
  resetSeen();
});
afterEach(() => vi.useRealTimers());

describe("the order sessions were last on screen in", () => {
  it("has the latest first, each once", () => {
    for (const token of ["a", "b", "c", "a"]) cameOnScreen(token);
    expect(seen.tokens).toEqual(["a", "c", "b"]);
    expect(seenAt("c")).toBe(1);
    expect(seenAt("d")).toBeNull();
  });

  it("stands while no session is on screen", () => {
    cameOnScreen("a");
    cameOnScreen(null);
    expect(seen.tokens).toEqual(["a"]);
  });

  it("is kept over a restart, and only so many", () => {
    for (let i = 0; i < MOST_KEPT + 3; i++) cameOnScreen(`s${i}`);
    resetSeen();
    loadSeen();
    expect(seen.tokens).toHaveLength(MOST_KEPT);
    expect(seen.tokens[0]).toBe(`s${MOST_KEPT + 2}`);
  });

  it("reads anything unreadable as nothing seen", () => {
    for (const kept of ["{", "null", '{"tokens":"a"}', "[1]"]) {
      localStorage.setItem(KEY, kept);
      loadSeen();
      expect(seen.tokens).toEqual([]);
    }
    localStorage.setItem(KEY, '{"tokens":["a",1,"b"]}');
    loadSeen();
    expect(seen.tokens).toEqual(["a", "b"]);
  });

  it("follows what another window shows", () => {
    cameOnScreen("a");
    localStorage.setItem(KEY, JSON.stringify({ tokens: ["b", "a"], before: [] }));
    window.dispatchEvent(new StorageEvent("storage", { key: KEY }));
    expect(seen.tokens).toEqual(["b", "a"]);
  });
});

describe("stepping", () => {
  it("counts where it stops, not what it passes", () => {
    cameOnScreen("a");
    for (const token of ["b", "c", "d"]) {
      steppedTo(token);
      cameOnScreen(token);
    }
    expect(seen.tokens).toEqual(["a"]);
    vi.advanceTimersByTime(STOPS_AFTER);
    expect(seen.tokens).toEqual(["d", "a"]);
  });

  it("counts the one it stopped at when another is picked before the wait is over", () => {
    cameOnScreen("a");
    steppedTo("b");
    cameOnScreen("b");
    cameOnScreen("c");
    expect(seen.tokens).toEqual(["c", "b", "a"]);
    vi.advanceTimersByTime(STOPS_AFTER);
    expect(seen.tokens).toEqual(["c", "b", "a"]);
  });
});

describe("a session stepped to and used at once", () => {
  it("counts without the wait", () => {
    cameOnScreen("a");
    steppedTo("b");
    cameOnScreen("b");
    usedOnScreen("b");
    expect(seen.tokens).toEqual(["b", "a"]);
  });
});

describe("a session put away or closed", () => {
  it("has no place until it is on screen again", () => {
    cameOnScreen("a");
    cameOnScreen("b");
    forgetSeen("a");
    expect(seenAt("a")).toBeNull();
    cameOnScreen("a");
    expect(seenAt("a")).toBe(0);
  });

  it("counts again once it is used where it was left, on screen", () => {
    cameOnScreen("a");
    cameOnScreen("b");
    forgetSeen("b");
    usedOnScreen("b");
    expect(seen.tokens).toEqual(["b", "a"]);
  });

  it("does not count from being used while another is on screen", () => {
    cameOnScreen("a");
    cameOnScreen("b");
    forgetSeen("a");
    usedOnScreen("a");
    expect(seen.tokens).toEqual(["b"]);
  });

  it("does not count from a step that was still waiting", () => {
    steppedTo("a");
    forgetSeen("a");
    vi.advanceTimersByTime(STOPS_AFTER);
    expect(seen.tokens).toEqual([]);
  });
});

describe("sessions left open before the order was kept", () => {
  it("come after the ones on screen since, in one place", () => {
    loadSeen();
    cameBack("a");
    cameBack("b");
    cameOnScreen("c");
    expect(seenAt("c")).toBe(0);
    expect(seenAt("a")).toBe(MOST_KEPT);
    expect(seenAt("b")).toBe(MOST_KEPT);
    cameOnScreen("b");
    expect(seen.before).toEqual(["a"]);
  });

  it("are only those: one that comes back later and was not seen has no place", () => {
    localStorage.setItem(KEY, JSON.stringify({ tokens: ["a"], before: [] }));
    loadSeen();
    cameBack("b");
    expect(seenAt("b")).toBeNull();
  });
});
