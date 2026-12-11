import { beforeEach, describe, expect, it } from "vitest";
import {
  MOST_KEPT,
  earlier,
  inEarlier,
  loadEarlier,
  moveToEarlier,
  resetEarlier,
  takeFromEarlier,
} from "$lib/earlier.svelte";

describe("a session moved into Earlier by hand", () => {
  const row = { key: "k1", id: "sid-1" };

  beforeEach(() => {
    localStorage.clear();
    resetEarlier();
  });

  it("stands in Earlier until it is active again", () => {
    expect(inEarlier(row, 100)).toBe(false);
    moveToEarlier(row, 200);
    expect(inEarlier(row, 100)).toBe(true);
    expect(inEarlier(row, 200)).toBe(true);
    expect(inEarlier(row, 201)).toBe(false);
  });

  it("is kept by its id across a restart", () => {
    moveToEarlier(row, 200);
    resetEarlier();
    expect(inEarlier({ key: "k2", id: "sid-1" }, 100)).toBe(false);
    loadEarlier();
    expect(inEarlier({ key: "k2", id: "sid-1" }, 100)).toBe(true);
    expect(inEarlier({ key: "k3", id: "sid-2" }, 100)).toBe(false);
  });

  it("comes back once opened, and stays back after a restart", () => {
    moveToEarlier(row, 200);
    takeFromEarlier(row);
    expect(inEarlier(row, 100)).toBe(false);
    resetEarlier();
    loadEarlier();
    expect(inEarlier(row, 100)).toBe(false);
  });

  it("moved again, counts from the later move", () => {
    moveToEarlier(row, 200);
    moveToEarlier(row, 300);
    expect(earlier.ids).toEqual([["sid-1", 300]]);
    expect(inEarlier(row, 250)).toBe(true);
  });

  it("holds a session with no id for the run only", () => {
    const fresh = { key: "k9", id: null };
    moveToEarlier(fresh, 200);
    expect(inEarlier(fresh, 100)).toBe(true);
    expect(localStorage.getItem("chord.earlierSessions")).toBeNull();
    takeFromEarlier(fresh);
    expect(inEarlier(fresh, 100)).toBe(false);
  });

  it("reads anything unreadable as nothing moved", () => {
    localStorage.setItem("chord.earlierSessions", "{not json");
    loadEarlier();
    expect(earlier.ids).toEqual([]);
    localStorage.setItem("chord.earlierSessions", JSON.stringify([["sid-1", 5], ["sid-2"], 7, ["sid-3", "x"]]));
    loadEarlier();
    expect(earlier.ids).toEqual([["sid-1", 5]]);
  });

  it("keeps only the latest moves", () => {
    for (let i = 0; i < MOST_KEPT + 3; i++) moveToEarlier({ key: `k${i}`, id: `sid-${i}` }, i);
    expect(earlier.ids).toHaveLength(MOST_KEPT);
    expect(earlier.ids[0][0]).toBe("sid-3");
  });
});
