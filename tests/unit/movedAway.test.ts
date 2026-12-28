import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { chordAccount } from "$lib/chordAccount.svelte";
import type { MovedAway } from "$lib/core";
import {
  heldAway,
  movingHere,
  takeBack,
  movedAway,
  movedAwayOf,
  movedNote,
  startHereAnyway,
  stripTip,
} from "$lib/movedAway.svelte";

const AT = new Date(2026, 11, 7, 14, 52).getTime();

function moved(fields: Partial<MovedAway> = {}): MovedAway {
  return {
    token: "t1",
    machineId: "d2",
    machine: "Studio MacBook",
    at: AT,
    stage: "done",
    kept: null,

    ...fields,
  };
}

beforeEach(() => {
  movedAway.failed = {};
  chordAccount.overview.movedAway = [];
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {};
});

afterEach(() => {
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
});

describe("a session whose record its machine deleted", () => {
  it("says it is no longer in the account", () => {
    expect(movedNote(moved({ deleted: true }))).toBe("No longer in the account");
  });

  it("is free here once the core let it go, and stays as it was when it did not", async () => {
    const overview = chordAccount.overview;
    overview.movedAway = [moved({ deleted: true })];
    overview.moving = ["t1", "t2"];
    const bridge = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    bridge.sessionStartHereAnyway = async () => {
      throw new Error("The account did not answer.");
    };
    expect(await startHereAnyway("t1")).toBe(false);
    expect(movedAway.failed.t1).toBe("The account did not answer.");
    expect(heldAway("t1")).toBe(true);
    bridge.sessionStartHereAnyway = async () => ({ state: "released" });
    expect(await startHereAnyway("t1")).toBe(true);
    expect(movedAway.failed.t1).toBeUndefined();
    expect(heldAway("t1")).toBe(false);
    expect(chordAccount.overview.moving).toEqual(["t2"]);
    chordAccount.overview.moving = [];
  });
});

describe("a session that went on on another machine", () => {
  it("is found by its token, and no row without one is", () => {
    chordAccount.overview.movedAway = [moved()];
    expect(movedAwayOf("t1")?.machine).toBe("Studio MacBook");
    expect(movedAwayOf("t2")).toBeNull();
    expect(movedAwayOf("")).toBeNull();
  });

  it("names the branch in the copy's tip", () => {
    expect(stripTip(moved({ kept: "chord/kept/local" }))).toContain("chord/kept/local");
  });

  it("says on its row how its work here stands", () => {
    expect(movedNote(moved({ stage: "turn" }))).toBe("Its turn here is finishing");
    expect(movedNote(moved({ stage: "keeping" }))).toBe("Keeping its work here");
    expect(movedNote(moved({ kept: "chord/kept/feat-mac-mini-20261207-1412" }))).toBe(
      "Later work kept on a branch",
    );
    expect(movedNote(moved())).toBe("Continued on Studio MacBook");
  });

});

describe("what of it here takes input", () => {
  it("nothing once no turn of it runs here, all while one does", () => {
    chordAccount.overview.movedAway = [moved({ stage: "turn" })];
    expect(heldAway("t1")).toBe(false);
    chordAccount.overview.movedAway = [moved({ stage: "keeping" })];
    expect(heldAway("t1")).toBe(true);
    chordAccount.overview.movedAway = [moved()];
    expect(heldAway("t1")).toBe(true);
    expect(heldAway("t2")).toBe(false);
  });
});

it("waits for the account before enabling a held session, even after Take back", async () => {
  chordAccount.overview.moving = ["t1"];
  try {
    Object.assign((window as unknown as { __CHORD_CORE__: object }).__CHORD_CORE__, {
      sessionTakeBack: async () => { throw new Error("Cannot reach the account."); },
    });
    expect(movingHere("t1")).toBe(true);
    expect(heldAway("t2")).toBe(false);
    await takeBack("t1");
    expect(movedAway.failed.t1).toBe("Cannot reach the account.");
    expect(heldAway("t1")).toBe(true);
  } finally {
    chordAccount.overview.moving = [];
  }
  expect(heldAway("t1")).toBe(false);
});
