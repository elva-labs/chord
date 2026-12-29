import { beforeEach, describe, expect, it } from "vitest";
import type { MachineList, MachineRow } from "$lib/core";
import { conductor, resetConductor } from "$lib/conductor.svelte";
import { moveToEarlier, resetEarlier } from "$lib/earlier.svelte";
import { ALL, machineGroups } from "$lib/machineGroups";
import { asWindowRow, drawnUnder, listedInEarlier, setAside, standsInEarlier } from "$lib/putAway.svelte";
import { cameOnScreen, resetSeen, seen } from "$lib/seen.svelte";
import { create, reset, sessions, started, type Session } from "$lib/sessions.svelte";
import "$lib/orchestrator.svelte";

const A = "/one";
const NOW = Date.now();
const away = (session: Session) => standsInEarlier(session, drawnUnder(session, false, new Set()));

beforeEach(() => {
  reset();
  resetEarlier();
  resetSeen();
  resetConductor();
});

describe("a session here the user moved into Earlier", () => {
  function moved(): Session {
    const session = create(A);
    started(session.key, "pty-1", "sid-1");
    session.activeAt = NOW;
    moveToEarlier(session, NOW);
    return session;
  }

  it("stands there until it asks, is unread or is active again", () => {
    const session = moved();
    expect(away(session)).toBe(true);
    session.needs = "permission";
    expect(away(session)).toBe(false);
    session.needs = null;
    session.unread = true;
    expect(away(session)).toBe(false);
    session.unread = false;
    expect(away(session)).toBe(true);
    session.activeAt = NOW + 1;
    expect(away(session)).toBe(false);
  });

  it("stands out of it while one it started asks or is unread, not while it only works", () => {
    const session = moved();
    const kid = create(A);
    started(kid.key, "pty-2", "sid-2");
    conductor.startedBy[kid.key] = session.token;
    expect(away(session)).toBe(true);
    kid.needs = "permission";
    expect(away(session)).toBe(false);
    kid.needs = null;
    expect(away(session)).toBe(true);
    kid.unread = true;
    expect(away(session)).toBe(false);
  });
});

describe("a session on another machine moved into Earlier", () => {
  const row = (token: string, extra: Partial<MachineRow> = {}) =>
    ({ token, project: A, title: token, started: NOW, lastTurn: NOW, unread: false, running: false, run: null, waits: null, ...extra }) as MachineRow;
  function listed(...rows: MachineRow[]) {
    const machine = { device: "d", machine: "m", name: "Attic", state: "online", projects: [{ path: A, name: "one", identity: null }], rows } as unknown as MachineList;
    return [...machineGroups(ALL, [machine], [], new Set(), () => null).listed.values()].find(({ row }) => row.token === "one")!;
  }

  it("stands there until it asks, is unread or one it started does", () => {
    const one = row("one", { earlier: true });
    expect(listedInEarlier(listed(one), undefined)).toBe(true);
    expect(listedInEarlier(listed(row("one")), undefined)).toBe(false);
    expect(listedInEarlier(listed({ ...one, waits: "permission" }), undefined)).toBe(false);
    expect(listedInEarlier(listed({ ...one, unread: true }), undefined)).toBe(false);
    const kid = (extra: Partial<MachineRow>) => row("kid", { starter: "one", ...extra });
    expect(listedInEarlier(listed(one, kid({ waits: "permission" })), undefined)).toBe(false);
    expect(listedInEarlier(listed(one, kid({ running: true })), undefined)).toBe(true);
    expect(listedInEarlier(listed(one, kid({})), undefined)).toBe(true);
  });

  it("comes out as soon as the window's own row of it asks, before the list says so", () => {
    const held = create(A);
    started(held.key, "pty-1", "sid-1");
    const one = listed(row("one", { earlier: true }));
    expect(listedInEarlier(one, held)).toBe(true);
    held.needs = "permission";
    expect(listedInEarlier(one, held)).toBe(false);
  });

  it("is judged by the window's own row where the window started it", () => {
    const held = create(A);
    started(held.key, "pty-1", "sid-1");
    expect(asWindowRow(held, () => true)).toBe(true);
    held.status = "dormant";
    expect(asWindowRow(held, () => true)).toBe(false);
    expect(asWindowRow(undefined, () => true)).toBe(false);
  });
});

describe("setting a session aside", () => {
  it("comes back unread and in its place among those last seen", () => {
    const [one, two, three] = [create(A), create(A), create(A)];
    for (const session of [one, two, three]) cameOnScreen(session.token);
    cameOnScreen(null);
    two.unread = true;
    const back = setAside(two);
    expect(two.unread).toBe(false);
    expect(seen.tokens).toEqual([three.token, one.token]);
    expect(away(two)).toBe(true);
    back();
    expect(two.unread).toBe(true);
    expect(away(two)).toBe(false);
    expect(seen.tokens).toEqual([three.token, two.token, one.token]);
  });
});
