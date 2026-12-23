import { expect, test } from "vitest";
import { keepSpot, readsAt, takeSpot, type Spot } from "../../src/lib/spot";

const spot: Spot = { kind: "agent", at: 1000, nth: 0, offset: -12 };

test("where the reader is is kept once, for the session it is of", () => {
  const stop = readsAt("t-1", () => spot);
  keepSpot("t-1");
  expect(takeSpot("t-2")).toBeNull();
  expect(takeSpot("t-1")).toEqual(spot);
  expect(takeSpot("t-1")).toBeNull();
  stop();
  keepSpot("t-1");
  expect(takeSpot("t-1")).toBeNull();
});

test("a reader at the foot leaves no place behind", () => {
  let at: Spot | null = spot;
  const stop = readsAt("t-1", () => at);
  keepSpot("t-1");
  at = null;
  keepSpot("t-1");
  expect(takeSpot("t-1")).toBeNull();
  stop();
});
