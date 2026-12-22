import { describe, expect, it } from "vitest";
import { fitRow, type Row } from "$lib/chipRow";

const chip = (key: string, width: number, set = true) => ({ key, width, set });

/** A row with a switch of the harness's own, at the widths the app draws. */
const row = (room: number, more: Partial<Row> = {}): Row => ({
  room,
  gap: 6,
  always: [26, 28],
  chips: [chip("agent", 90), chip("effort", 62), chip("mode", 94), chip("resume", 98), chip("fast", 70)],
  model: { width: 113, least: 50 },
  plus: { bare: 25, counting: 36, digit: 8 },
  offers: true,
  context: 36,
  after: null,
  ...more,
});

/** What the row takes as it was fitted, the model's name as short as it
    may be where it is cut. */
function taken(of: Row) {
  const fitted = fitRow(of);
  const parts = [
    ...of.always,
    ...(of.account == null ? [] : [of.account]),
    fitted.short ? of.model.least : of.model.width,
    ...of.chips.filter((one) => !fitted.behind.includes(one.key)).map((one) => one.width),
    ...(fitted.count > 0 ? [of.plus.counting] : of.offers ? [of.plus.bare] : []),
    ...(fitted.context ? [of.context!] : []),
    ...(fitted.after ? [of.after!] : []),
  ];
  return parts.reduce((sum, width) => sum + width, 0) + of.gap * (parts.length - 1);
}

describe("what the composer's row has room for", () => {
  it("is all of it where it fits, and while the row is not drawn", () => {
    for (const room of [900, 0])
      expect(fitRow(row(room))).toEqual({ behind: [], count: 0, context: true, after: false, short: false, brief: false, cut: false });
  });

  it("leaves a switch first, then auto-resume, the context, the effort and the agent, then cuts the model's name, and the mode last", () => {
    const seen: string[] = [];
    let was = fitRow(row(900));
    for (let room = 900; room > 120; room -= 1) {
      const now = fitRow(row(room));
      for (const key of now.behind) if (!was.behind.includes(key)) seen.push(key);
      if (was.context && !now.context && !seen.includes("context")) seen.push("context");
      if (now.short && !seen.includes("short")) seen.push("short");
      was = now;
    }
    expect(seen).toEqual(["fast", "resume", "context", "effort", "agent", "short", "mode"]);
  });

  it("never takes more than the row, down to the model and the plus", () => {
    for (let room = 900; room >= 166; room -= 1) expect(taken(row(room)), `${room}`).toBeLessThanOrEqual(room + 0.1);
  });

  it("keeps the mode while the session reads only: without its first words before anything else leaves, then cut short with the model's name", () => {
    const reads = (room: number) =>
      fitRow(row(room, { chips: [chip("agent", 90), chip("effort", 62), { ...chip("mode", 160), stays: { brief: 70 } }] }));
    expect(reads(900)).toMatchObject({ behind: [], brief: false, short: false, cut: false });
    const seen: string[] = [];
    for (let room = 900; room > 120; room -= 1) {
      const now = reads(room);
      expect(now.behind).not.toContain("mode");
      const steps = [...(now.brief ? ["brief"] : []), ...now.behind, ...(now.short ? ["short"] : []), ...(now.cut ? ["cut"] : [])];
      for (const step of steps) if (!seen.includes(step)) seen.push(step);
    }
    expect(seen).toEqual(["brief", "effort", "agent", "short", "cut"]);
  });

  it("reserves the whole account and its gap without changing which settings leave first", () => {
    const whole = taken(row(900));
    const room = whole + 80 + 6;
    expect(fitRow(row(room, { account: 80 })).behind).toEqual([]);
    expect(fitRow(row(room - 1, { account: 80 })).behind).toEqual(["fast"]);
    expect(fitRow(row(room - 1, { account: null })).behind).toEqual([]);
    for (let width = 300; width <= room; width += 20) {
      const expected = fitRow(row(width - 86));
      expect(fitRow(row(width, { account: 80 }))).toMatchObject({
        behind: expected.behind, count: expected.count, context: expected.context,
      });
    }
  });

  it("cuts the account only when the shortest model and the fixed controls need room", () => {
    const options = { account: 280, chips: [chip("mode", 94)], context: null, always: [26, 28, 28] };
    const least = 280 + 50 + 26 + 28 + 28 + 36 + 5 * 6;
    expect(fitRow(row(least, options))).toMatchObject({ short: true, cut: false, behind: ["mode"] });
    expect(fitRow(row(least - 1, options))).toMatchObject({ cut: true, behind: ["mode"], count: 1 });
  });

  it("allows for the second digit when ten settings leave", () => {
    const chips = Array.from({ length: 10 }, (_, i) => chip(String(i), 90));
    const whole = 26 + 28 + 113 + 36 + 8 + 3 * 6;
    expect(fitRow(row(whole, { chips, context: null }))).toMatchObject({ count: 10, short: false });
    expect(fitRow(row(whole - 1, { chips, context: null }))).toMatchObject({ count: 10, short: true });
  });

  it("counts the settings behind the plus, and not the context", () => {
    const fitted = fitRow(row(308, { chips: [chip("effort", 62), chip("mode", 94), chip("resume", 98)] }));
    expect(fitted.behind).toEqual(["resume", "effort"]);
    expect(fitted.count).toBe(2);
    expect(fitted.context).toBe(false);
  });

  it("brings the context back into the room a chip that left after it made", () => {
    const chips = [chip("effort", 62), chip("mode", 94), chip("resume", 98)];
    // Auto-resume and the context leave, then the effort, which leaves
    // more room than the context takes: the row takes 363 of 370.
    const fitted = fitRow(row(370, { chips }));
    expect(fitted.behind).toEqual(["resume", "effort"]);
    expect(fitted.context).toBe(true);
    expect(taken(row(370, { chips }))).toBe(363);
  });

  it("brings back the words on the next turn's model where they fit", () => {
    const chips = [chip("effort", 62), chip("mode", 94)];
    // Without the words the effort has no room either; once it has gone,
    // the row takes 367 of 370 with the words back.
    const fitted = fitRow(row(370, { chips, context: null, after: 40 }));
    expect(fitted.behind).toEqual(["effort"]);
    expect(fitted.after).toBe(true);
  });

  it("gives up a chip kept only while the row is in use before one that is set, uncounted", () => {
    const fitted = fitRow(row(400, { chips: [chip("effort", 62), chip("mode", 90, false), chip("resume", 60)] }));
    expect(fitted.behind).toEqual(["mode"]);
    expect(fitted.count).toBe(0);
  });

  it("lets the last switch go before the first", () => {
    const chips = [chip("mode", 94), chip("fast", 70), chip("search", 70)];
    expect(fitRow(row(440, { chips })).behind).toEqual(["search"]);
  });

  it("makes room first by taking the words on the next turn's model elsewhere", () => {
    const fitted = fitRow(row(700, { after: 160 }));
    expect(fitted.after).toBe(false);
    expect(fitted.behind).toEqual([]);
  });

  it("has no plus where nothing is offered and all of it fits", () => {
    const chips = [chip("mode", 94)];
    const whole = 26 + 28 + 113 + 94 + 36 + 4 * 6;
    expect(fitRow(row(whole, { chips, offers: false })).context).toBe(true);
    expect(fitRow(row(whole, { chips, offers: true })).context).toBe(false);
  });
});
