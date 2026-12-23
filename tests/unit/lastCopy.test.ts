import { beforeEach, describe, expect, it } from "vitest";
import type { ElsewhereSession, RelayMachine, RelayStanding } from "$lib/core";
import { canMoveHere, lastCopy, resetLastCopy } from "$lib/lastCopy.svelte";
import { openOn, resetOpenOn } from "$lib/openOn.svelte";
import { relay, resetRelay } from "$lib/relay.svelte";

const NOW = new Date(2026, 11, 15, 15, 0, 0).getTime();
const SEEN = Math.floor(NOW / 1000) - 3600;
const CONNECTED: RelayStanding = { state: "connected" };

function one(fields: Partial<ElsewhereSession> = {}): ElsewhereSession {
  return {
    token: "t-relay",
    project: "p-chord",
    title: "Relay frame queue limits",
    harness: "claude-code",
    harnessAccount: null,
    started: NOW - 3_600_000,
    lastTurn: NOW - 12 * 60_000,
    machineId: "m-studio",
    machine: "Studio",
    turn: "idle",
    turnAt: null,
    work: null,
    workAt: null,
    worktree: null,
    notes: { brief: null, notes: [], items: [] },
    ...fields,
  };
}

function machine(fields: Partial<RelayMachine> = {}): RelayMachine {
  return {
    device: "d-studio",
    machine: "m-studio",
    name: "Studio",
    platform: "macos",
    state: "online",
    choosable: true,
    chordVersion: "1.0.0",
    lastSeen: SEEN,
    ...fields,
  };
}

describe("whether a session can move here", () => {
  const copy = { head: "h-1", at: NOW };
  const asleep = () => Object.assign(relay, { standing: CONNECTED, machines: [machine({ state: "asleep", choosable: false })] });
  beforeEach(() => {
    resetLastCopy();
    resetOpenOn();
    resetRelay();
  });

  it("moves from a machine that can be opened, whatever the account holds", () => {
    Object.assign(relay, { standing: CONNECTED, machines: [machine()] });
    expect(canMoveHere(one())).toBe(true);
    // Opening it failed, so the move would go on from the copy.
    openOn.failed["t-relay"] = "Couldn't open Studio.";
    expect(canMoveHere(one())).toBe(false);
    expect(canMoveHere(one({ copy }))).toBe(true);
    // The same while it waits to be tried again.
    openOn.failed = {};
    openOn.lost["t-relay"] = { why: "Couldn't open Studio.", waits: true, said: false };
    expect(canMoveHere(one())).toBe(false);
    openOn.lost["t-relay"].waits = false;
    expect(canMoveHere(one())).toBe(true);
  });

  it("needs a copy that is not known to be lost, until the account holds another", () => {
    asleep();
    expect(canMoveHere(one())).toBe(false);
    for (const why of ["removed", "damaged", "newer"] as const) {
      lastCopy.unread["t-relay"] = { head: "h-1", why };
      expect(canMoveHere(one({ copy }))).toBe(false);
      expect(canMoveHere(one({ copy: { head: "h-2", at: NOW } }))).toBe(true);
    }
    for (const why of ["changing", "agent", "unreached", "failed"] as const) {
      lastCopy.unread["t-relay"] = { head: "h-1", why };
      expect(canMoveHere(one({ copy }))).toBe(true);
    }
  });

  it("starts from its notes where its agent carries no conversation", () => {
    asleep();
    const notes = { brief: { text: "The brief", at: 1 }, notes: [], items: [] };
    expect(canMoveHere(one({ harness: "made-up", notes }))).toBe(true);
    expect(canMoveHere(one({ harness: "made-up" }))).toBe(false);
    expect(canMoveHere(one({ notes }))).toBe(false);
  });
});
