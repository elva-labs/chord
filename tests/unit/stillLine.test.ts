import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { ElsewhereSession, NoCopy } from "../../src/lib/core";
import { stillLine, type CopySeen } from "../../src/lib/moveWords";

const NOW = new Date(2026, 9, 14, 15, 0);
const at = (day: number) => new Date(2026, 9, day, 14, 20).getTime();
const one = (more: Partial<ElsewhereSession> = {}): ElsewhereSession => ({
  token: "t-1", project: "p", title: null, harness: "claude-code", harnessAccount: null, started: null,
  lastTurn: at(1), machineId: "m-1", machine: "Juniper", turn: "idle", turnAt: null, work: null, workAt: null,
  worktree: null, notes: { brief: null, notes: [], items: [] }, copy: { head: "h", at: at(14) }, ...more,
});
const off = (line: string, tip: string | null = null) => ({ kind: "off" as const, name: "Juniper", line, tip });
const again = () => {};

beforeEach(() => void vi.useFakeTimers({ now: NOW }));
afterEach(() => void vi.useRealTimers());

const reading: CopySeen = { shown: null, none: null };
const shown = (head = "h", from = at(14)): CopySeen => ({ shown: { head, at: from }, none: null });
const noCopy = (why: NoCopy, reason: string | null = null): CopySeen => ({ shown: null, none: { why, reason } });
const asleep = { ...off("Juniper is asleep.", "Last seen"), word: "Asleep" as const };
const open = { kind: "open" as const, name: "Juniper", device: "d" };
const closed = { kind: "closed" as const, name: "Juniper", line: "Juniper is not open to your other machines.", tip: "Turn it on" };

test("the copy's own time is said, with its day when that is not today", () => {
  const today = stillLine(one(), asleep, null, reading, true, again);
  expect(today.text).toMatch(/^Juniper is asleep, and this is its copy from \d/);
  expect(today).toMatchObject({ tip: null, move: true, again: null });
  expect(stillLine(one({ copy: { head: "h", at: at(12) } }), asleep, null, reading, true, again).text).toMatch(/copy from Mon /);
});

test("the time is that of the copy on screen while a newer one is read", () => {
  const { text } = stillLine(one({ turn: "running" }), asleep, null, shown("older", at(12)), true, again);
  expect(text).toMatch(/^Juniper is asleep, and this is its copy from Mon /);
  expect(stillLine(one(), asleep, null, { shown: { head: "older", at: null }, none: null }, true, again).text).toBe(
    "Juniper is asleep, and this is its last copy.",
  );
});

test("a newer copy that cannot be read is said beside the one on screen, with a retry", () => {
  for (const [there, failed] of [[asleep, null], [closed, null], [open, "Couldn't open Juniper."]] as const) {
    const line = stillLine(one({ turn: "cutOff" }), there, failed, { ...shown("older", at(12)), none: { why: "damaged", reason: null } }, false, again);
    expect(line.text).toMatch(/copy from Mon .+\. A newer copy could not be read\.$/);
    expect(line).toMatchObject({ tip: "Its copy in your account is damaged.", copy: false, move: false, again });
  }
});

test("a copy that did not match its record can be read again", () => {
  const line = stillLine(one(), asleep, null, noCopy("changing"), true, again);
  expect(line).toMatchObject({ text: "Juniper is asleep, and its copy in your account did not match its record.", move: true, again });
});

test("what the user is asked to do stands as a sentence of its own", () => {
  const { text } = stillLine(one(), off("Update Chord on this machine to open Juniper."), null, reading, true, again);
  expect(text).toMatch(/^Update Chord on this machine to open Juniper\. This is its copy from /);
});

test("a closed machine is said to be closed even with a turn running there", () => {
  const line = stillLine(one({ turn: "running" }), closed, null, reading, true, again);
  expect(line.text).toMatch(/^Juniper is not open to your other machines, and this is its copy/);
  expect(line.tip).toBe("Turn it on");
});

test("only a line that says how far the copy goes keeps the move from asking", () => {
  const cut = one({ turn: "cutOff" });
  expect(stillLine(cut, asleep, null, shown(), true, again)).toMatchObject({ text: expect.stringContaining("so this goes on from"), copy: true });
  expect(stillLine(one({ turn: "running" }), closed, null, shown(), true, again).copy).toBe(false);
  expect(stillLine(one({ workSince: at(14) }), closed, null, shown(), true, again).copy).toBe(false);
  expect(stillLine(one(), asleep, null, shown(), true, again).copy).toBe(false);
  expect(stillLine(cut, asleep, null, shown("older", at(12)), true, again).copy).toBe(false);
  expect(stillLine(cut, open, "Couldn't open Juniper.", shown(), true, again).copy).toBe(false);
});

test("an opening and a copy that both failed are both said", () => {
  expect(stillLine(one(), open, "Couldn't open Juniper: it stopped answering.", noCopy("unreached", "The network is down"), true, again)).toMatchObject({
    text: "Couldn't open Juniper: it stopped answering. Your account cannot be reached to read its copy.",
    tip: "The network is down",
    again,
  });
});

test("Move here is on the line only where the session can move", () => {
  const none = noCopy("notSynced");
  expect(stillLine(one(), open, "Couldn't open Juniper.", none, false, again)).toMatchObject({
    text: "Couldn't open Juniper. Its conversation has not reached your account.", copy: false, move: false, again: null,
  });
  expect(stillLine(one(), asleep, null, none, false, again).move).toBe(false);
  expect(stillLine(one(), open, null, reading, true, again)).toMatchObject({ text: "Opening on Juniper…", move: false });
});
