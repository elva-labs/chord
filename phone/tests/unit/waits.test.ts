import { afterAll, expect, test, vi } from "vitest";
import { dropsAt, forgotten, ranOut, runsOut } from "../../src/waits";

/** A zone whose clocks change, set before the code under test makes its
    formatter of times, which keeps the zone it began with. */
const zone = vi.hoisted(() => {
  const before = process.env.TZ;
  process.env.TZ = "Europe/Stockholm";
  return before;
});
afterAll(() => { if (zone === undefined) delete process.env.TZ; else process.env.TZ = zone; });

const HOUR = 60 * 60_000;
const DAY = 24 * HOUR;
/** A Wednesday, by the clock where the phone is. */
const WROTE = new Date(2026, 11, 23, 14, 20).getTime();
const time = (at: number) => new Intl.DateTimeFormat([], { hour: "2-digit", minute: "2-digit" }).format(at);

test("what waits says nothing for a day, then when it is dropped, until three days after it was written", () => {
  const waiting = { at: WROTE };
  expect(dropsAt(waiting, WROTE + DAY - 1)).toBeNull();
  const friday = new Date(WROTE + 3 * DAY).toLocaleDateString([], { weekday: "long" });
  expect(dropsAt(waiting, WROTE + DAY)).toBe(`${friday} at ${time(WROTE)}`);
  expect(dropsAt(waiting, WROTE + 2 * DAY)).toBe(`tomorrow at ${time(WROTE)}`);
  expect(dropsAt(waiting, WROTE + 3 * DAY - 14 * HOUR)).toBe(`today at ${time(WROTE)}`);
  expect(ranOut(waiting, WROTE + 3 * DAY - 1)).toBe(false);
  expect(dropsAt(waiting, WROTE + 3 * DAY)).toBeNull();
  expect(ranOut(waiting, WROTE + 3 * DAY)).toBe(true);
});

test("what the account says counts over the phone's own time, as where that is ahead", () => {
  // Written by a clock two hours ahead, which was put right since.
  const expires = WROTE - 2 * HOUR + 3 * DAY;
  const waiting = { at: WROTE, mail: { expires } };
  expect(runsOut(waiting)).toBe(expires);
  expect(dropsAt(waiting, WROTE + 2 * DAY)).toBe(`tomorrow at ${time(expires)}`);
  expect(ranOut(waiting, expires)).toBe(true);
  // Put right by more than it waited, the clock is before it was written.
  expect(ranOut({ at: WROTE }, WROTE - 5 * DAY)).toBe(false);
  expect(dropsAt({ at: WROTE }, WROTE - 5 * DAY)).toBeNull();
});

test("one that does not say when it was written never runs out", () => {
  expect(runsOut({})).toBeNull();
  expect(ranOut({}, WROTE + 90 * DAY)).toBe(false);
  expect(dropsAt({}, WROTE)).toBeNull();
});

test("the account may have forgotten one only a month after it was written", () => {
  expect(forgotten({ at: WROTE }, WROTE + 30 * DAY - 1)).toBe(false);
  expect(forgotten({ at: WROTE }, WROTE + 30 * DAY)).toBe(true);
});

test.each([
  // Clocks go forward in the night to Sunday 28 March, and back on 25 October.
  ["2027-03-27T00:30:00+01:00", "2027-03-30T01:30:00+02:00", "2027-03-29T00:10:00+02:00"],
  ["2026-10-24T00:30:00+02:00", "2026-10-26T23:30:00+01:00", "2026-10-25T23:50:00+01:00"],
])("three days across a change of the clocks are 72 hours, and tomorrow is by the calendar: %s", (wrote, drops, dayBefore) => {
  const waiting = { at: Date.parse(wrote) };
  expect(runsOut(waiting)).toBe(Date.parse(drops));
  expect(dropsAt(waiting, Date.parse(dayBefore))).toBe(`tomorrow at ${time(Date.parse(drops))}`);
  expect(dropsAt(waiting, Date.parse(drops) - 60_000)).toBe(`today at ${time(Date.parse(drops))}`);
});
