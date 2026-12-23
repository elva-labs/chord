import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { chordAccount } from "$lib/chordAccount.svelte";
import type { MovedAway } from "$lib/core";
import { clock } from "$lib/elsewhere.svelte";
import {
  heldAway,
  movingHere,
  takeBack,
  movedAway,
  movedAwayOf,
  movedComposer,
  movedNote,
  stripTip,
  startHereAnyway,
  stripTitle,
  takeNewerWork,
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
    laid: false,
    laidThere: false,
    offer: false,
    why: null,
    ...fields,
  };
}

let takes: string[] = [];
let answer: () => Promise<MovedAway> = async () => moved({ laid: true });

beforeEach(() => {
  takes = [];
  answer = async () => moved({ laid: true });
  movedAway.taking = null;
  movedAway.failed = {};
  chordAccount.overview.movedAway = [];
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
    accountTakeNewerWork: (token: string) => {
      takes.push(token);
      return answer();
    },
  };
});

afterEach(() => {
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
});

describe("a session whose record its machine deleted", () => {
  it("says it is no longer in the account", () => {
    expect(movedNote(moved({ deleted: true }))).toBe("No longer in the account");
    expect(movedComposer(moved({ deleted: true }))).toBe("This session is no longer in the account");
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

  it("says where and when it went on, and that the composer is off", () => {
    expect(stripTitle(moved())).toBe(`Continued on Studio MacBook · ${clock(AT)}`);
    expect(movedComposer(moved())).toBe("This session continues on Studio MacBook");
    expect(movedComposer(moved({ machine: null }))).toBe("This session continues on another machine");
  });

  it("says on its row how its work here stands", () => {
    expect(movedNote(moved({ stage: "turn" }))).toBe("Its turn here is finishing");
    expect(movedNote(moved({ stage: "keeping" }))).toBe("Keeping its work here");
    expect(movedNote(moved({ kept: "chord/kept/feat-mac-mini-20261207-1412", laid: true }))).toBe(
      "Later work kept on a branch",
    );
    expect(movedNote(moved({ offer: true, kept: "chord/kept/x" }))).toBe("Newer work to take");
    expect(movedNote(moved({ laid: true, laidThere: true }))).toBe("Newer work is here");
    expect(movedNote(moved({ laid: true }))).toBe("Matches Studio MacBook");
    expect(movedNote(moved())).toBe("Continued on Studio MacBook");
  });

  it("names the kept branch in the strip's tip, and why the newer work waits", () => {
    expect(
      stripTip(
        moved({
          laid: true,
          laidThere: true,
          kept: "chord/kept/storage-meter-mac-mini-20261207-1412",
        }),
      ),
    ).toBe(
      "Newer work is here. No other session used this checkout. Local work is kept on chord/kept/storage-meter-mac-mini-20261207-1412.",
    );
    // What was laid is what the other machine took, not newer work.
    expect(stripTip(moved({ laid: true, kept: "chord/kept/x" }))).toBe(
      "This checkout matches what Studio MacBook took. Local work is kept on chord/kept/x.",
    );
    const why = "Another session here used this checkout since, so its files stay as they are.";
    expect(stripTip(moved({ offer: true, why }))).toBe(why);
    expect(stripTip(moved())).toBe("Nothing here was newer than what went there.");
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

describe("taking the newer work", () => {
  it("asks the core once and shows its answer at once", async () => {
    chordAccount.overview.movedAway = [moved({ offer: true, why: "Another session here used it." })];
    const one = takeNewerWork("t1");
    const two = takeNewerWork("t1");
    expect(movedAway.taking).toBe("t1");
    await Promise.all([one, two]);
    expect(takes).toEqual(["t1"]);
    expect(movedAway.taking).toBeNull();
    expect(movedAwayOf("t1")).toMatchObject({ laid: true, offer: false });
    expect(movedAway.failed.t1).toBeUndefined();
  });

  it("says why when it fails, and leaves the offer standing", async () => {
    chordAccount.overview.movedAway = [moved({ offer: true })];
    answer = async () => {
      throw new Error("This checkout is in the middle of a rebase.");
    };
    await takeNewerWork("t1");
    expect(movedAway.failed.t1).toBe("This checkout is in the middle of a rebase.");
    expect(movedAwayOf("t1")?.offer).toBe(true);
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
