import { beforeEach, describe, expect, it } from "vitest";
import {
  MOST_KEPT,
  earlier,
  earlierIdChanged,
  earlierRowGone,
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

  it("follows the row to a new id, and lets the old one go", () => {
    moveToEarlier(row, 200);
    earlierIdChanged("k1", "sid-1", "sid-9");
    expect(earlier.ids).toEqual([["sid-9", 200]]);
    expect(inEarlier({ key: "k1", id: "sid-9" }, 100)).toBe(true);
    expect(inEarlier(row, 100)).toBe(false);
    // Kept across a restart under the new id.
    resetEarlier();
    loadEarlier();
    expect(inEarlier({ key: "k1", id: "sid-9" }, 100)).toBe(true);
  });

  it("moves a row's move held by key to its id, and back to the key when the id goes", () => {
    moveToEarlier({ key: "k5", id: null }, 300);
    earlierIdChanged("k5", null, "sid-5");
    expect(earlier.rows).toEqual({});
    expect(earlier.ids).toEqual([["sid-5", 300]]);
    earlierIdChanged("k5", "sid-5", null);
    expect(earlier.ids).toEqual([]);
    expect(earlier.rows).toEqual({ k5: 300 });
    earlierRowGone("k5");
    expect(earlier.rows).toEqual({});
  });

  it("leaves a row that was never moved alone when its id changes", () => {
    earlierIdChanged("k7", null, "sid-7");
    earlierIdChanged("k7", "sid-7", "sid-8");
    expect(earlier.ids).toEqual([]);
    expect(earlier.rows).toEqual({});
  });

  it("takes up another window's moves as they are written", () => {
    localStorage.setItem("chord.earlierSessions", JSON.stringify([["sid-2", 400]]));
    window.dispatchEvent(new StorageEvent("storage", { key: "chord.earlierSessions" }));
    expect(inEarlier({ key: "k2", id: "sid-2" }, 100)).toBe(true);
  });
});
