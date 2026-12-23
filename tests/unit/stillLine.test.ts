import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { ElsewhereSession } from "../../src/lib/core";
import { stillLine } from "../../src/lib/moveWords";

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

test("the copy's own time is said, with its day when that is not today", () => {
  const asleep = { ...off("Juniper is asleep.", "Last seen"), word: "Asleep" as const };
  const today = stillLine(one(), asleep, null, null, again);
  expect(today.text).toMatch(/^Juniper is asleep, and this is its copy from \d/);
  expect(today).toMatchObject({ tip: null, move: true, copy: true, again: null });
  expect(stillLine(one({ copy: { head: "h", at: at(12) } }), asleep, null, null, again).text).toMatch(/copy from Mon /);
});

test("what the user is asked to do stands as a sentence of its own", () => {
  const { text } = stillLine(one(), off("Update Chord on this machine to open Juniper."), null, null, again);
  expect(text).toMatch(/^Update Chord on this machine to open Juniper\. This is its copy from /);
});

test("a closed machine is said to be closed even with a turn running there", () => {
  const closed = { kind: "closed" as const, name: "Juniper", line: "Juniper is not open to your other machines.", tip: "Turn it on" };
  const line = stillLine(one({ turn: "running" }), closed, null, null, again);
  expect(line.text).toMatch(/^Juniper is not open to your other machines, and this is its copy/);
  expect(line.tip).toBe("Turn it on");
});

test("a session whose machine can be reached moves from there, copy or not", () => {
  const open = { kind: "open" as const, name: "Juniper", device: "d" };
  const none = { why: "notSynced" as const, reason: null };
  expect(stillLine(one(), open, "Couldn't open Juniper.", none, again)).toMatchObject({
    text: "Couldn't open Juniper.", copy: false, move: true, again: null,
  });
  expect(stillLine(one(), open, null, null, again)).toMatchObject({ text: "Opening on Juniper…", move: false });
});
