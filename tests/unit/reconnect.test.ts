import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: string[] = [];
const handles: Record<string, string> = {};
/** Where the app says each machine stands as the window starts. */
const standing: unknown[] = [];
/** What the window listens with, and the app's answer when a test holds it. */
const listening: { state: ((news: never) => void) | null; seed: Promise<unknown[]> | null } = {
  state: null,
  seed: null,
};
/** The machines with a conversation still to take up. */
const keptHosts: string[] = [];

vi.mock("$lib/core", () => ({
  core: () => ({
    remoteRetry: async (host: string) => void calls.push(`retry ${host}`),
    remoteDisconnect: async (host: string) => void calls.push(`disconnect ${host}`),
    remoteStopSessions: async (host: string) => void calls.push(`stop ${host}`),
    gitStatus: async () => [],
    projectInfo: async (path: string) => ({ path, name: "demo", repository: path, isGit: true }),
    remoteStates: async () => listening.seed ?? standing,
    onRemoteState: async (handler: (news: never) => void) => {
      listening.state = handler;
      return () => {};
    },
    onIdleStopped: async () => () => {},
    onPtyTruncated: async () => () => {},
  }),
}));

vi.mock("$lib/integrated.svelte", () => ({
  handleOf: (key: string) => handles[key] ?? null,
  readAgain: async (key: string, handle: string, line: string | null) => {
    calls.push(`read ${key} ${handle} ${line ?? "-"}`);
    return "up";
  },
  endedAway: (key: string) => void calls.push(`ended ${key}`),
  keptConversationHosts: () => keptHosts,
  retakeConversations: (host: string) => void calls.push(`retake ${host}`),
}));

import {
  askStopSessions,
  awayFoot,
  awayNote,
  composerOff,
  heardIdleStopped,
  heardState,
  heardTruncated,
  followReconnect,
  keptRead,
  offFor,
  reachOf,
  reconnect,
  resetReconnect,
  RETAKE_EVERY,
  stopLine,
  stopQuestion,
  stopSessions,
  terminalOff,
  truncatedFor,
} from "$lib/reconnect.svelte";
import { sessions, type Session } from "$lib/sessions.svelte";
import { create, reset as resetShells, started, terminals } from "$lib/terminals.svelte";
import { workspace } from "$lib/workspace.svelte";

const HOST = "ada@box";
const PROJECT = `ssh://${HOST}/home/ada/api`;
const HERE = "/home/ada/site";

let now = 1_000_000;

function row(key: string, extra: Partial<Session> = {}): Session {
  return {
    key,
    project: PROJECT,
    kind: "integrated",
    status: "running",
    working: false,
    needs: null,
    ptyId: null,
    ...extra,
  } as unknown as Session;
}

function dropped(extra: Record<string, unknown> = {}) {
  heardState({
    host: HOST,
    state: "reconnecting",
    kept: true,
    tries: 0,
    trying: true,
    nextIn: null,
    offline: false,
    ...extra,
  } as Parameters<typeof heardState>[0]);
}

beforeEach(() => {
  calls.length = 0;
  standing.length = 0;
  keptHosts.length = 0;
  listening.state = null;
  listening.seed = null;
  for (const key of Object.keys(handles)) delete handles[key];
  now = 1_000_000;
  resetReconnect(() => now);
  resetShells();
  sessions.all = [];
  sessions.active = null;
  workspace.open = [];
  workspace.active = null;
});

describe("a machine whose connection went away", () => {
  it("puts its things out of reach and leaves the ones here alone", () => {
    dropped();
    expect(offFor(PROJECT)).toBe("reconnecting");
    expect(offFor(`ssh://${HOST}#pty-3`)).toBe("reconnecting");
    expect(offFor(HERE)).toBeNull();
    expect(offFor("ssh://ada@other/srv")).toBeNull();
    expect(composerOff(PROJECT)).toBe("Reconnecting to box. You can write once it is back.");
    expect(terminalOff(`ssh://${HOST}#pty-3`)).toBe("Reconnecting to box. Typing is off until it is back.");
    expect(composerOff(HERE)).toBeNull();
  });

  it("says nothing under its projects while the first try runs", () => {
    dropped();
    expect(reachOf(PROJECT)).toBeNull();
  });

  it("says why and counts down to the next try once one has failed", () => {
    dropped({ tries: 1, trying: false, nextIn: 20_000 });
    expect(reachOf(PROJECT)).toMatchObject({
      text: "Can't reach box. Its sessions keep running there.",
      status: "Next try in 20 s",
      action: "try",
      resting: false,
    });
    now += 4_200;
    reconnect.now = now;
    expect(reachOf(PROJECT)?.status).toBe("Next try in 16 s");
  });

  it("rests Try now while a try runs", () => {
    dropped({ tries: 2, trying: true });
    expect(reachOf(PROJECT)).toMatchObject({ status: "Trying now", turning: true, resting: true });
  });

  it("says when this machine has no network", () => {
    dropped({ tries: 1, trying: false, offline: true });
    expect(reachOf(PROJECT)?.text).toBe("No network. Trying again when it is back.");
    expect(reachOf(PROJECT)?.status).toBeNull();
  });

  it("offers Connect once let go of, and no countdown", () => {
    heardState({ host: HOST, state: "disconnected" });
    expect(offFor(PROJECT)).toBe("disconnected");
    expect(reachOf(PROJECT)).toMatchObject({
      text: "Disconnected from box. Its sessions keep running there.",
      action: "connect",
      status: null,
    });
    expect(composerOff(PROJECT)).toBe("Disconnected from box. Connect to write here.");
    expect(terminalOff(`ssh://${HOST}#pty-1`)).toBe("Disconnected from box. Typing is off.");
  });

  it("asks the app for each of the line's and the menu's actions", async () => {
    const { tryNow, disconnect } = await import("$lib/reconnect.svelte");
    await tryNow(HOST);
    await disconnect(HOST);
    expect(calls).toEqual([`retry ${HOST}`, `disconnect ${HOST}`]);
  });
});

describe("a machine that is back", () => {
  it("carries on after a tail, reading nothing again", () => {
    sessions.all = [row("a")];
    handles.a = `ssh://${HOST}#int-1`;
    dropped();
    heardState({ host: HOST, state: "connected", resumed: true, ended: [] });
    expect(offFor(PROJECT)).toBeNull();
    expect(calls).toEqual([`retake ${HOST}`]);
  });

  it("reads each running session again after a resync, with a line only for the one on screen", () => {
    sessions.all = [row("a"), row("b"), row("c"), row("here", { project: HERE })];
    sessions.active = "a";
    workspace.active = PROJECT;
    workspace.open = [{ path: PROJECT, name: "api" } as (typeof workspace.open)[number]];
    handles.a = `ssh://${HOST}#int-1`;
    handles.b = `ssh://${HOST}#int-2`;
    handles.c = `ssh://${HOST}#int-3`;
    handles.here = "int-9";
    dropped();
    heardState({
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: {
        integrated: [
          { id: `ssh://${HOST}#int-1`, sessionId: "s1" },
          { id: `ssh://${HOST}#int-2`, sessionId: "s2" },
        ],
        stopped: [],
      },
      ended: [],
    });
    expect(calls).toEqual([
      `read a ssh://${HOST}#int-1 Read again from box`,
      `read b ssh://${HOST}#int-2 -`,
      "ended c",
      `retake ${HOST}`,
    ]);
    expect(awayNote("c")).toBe("Ended while disconnected");
    expect(awayFoot("c", PROJECT)).toBe("Ended on box while Chord was away.");
    expect(awayNote("a")).toBeNull();
  });

  it("says a session the idle limit stopped was stopped, and for how long it waited", () => {
    sessions.all = [row("a")];
    handles.a = `ssh://${HOST}#int-1`;
    dropped();
    heardState({
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: { integrated: [], stopped: [{ id: `ssh://${HOST}#int-1`, kind: "integrated", limit: 43_200 }] },
      ended: [],
    });
    expect(awayNote("a")).toBe("Stopped after 12 h idle");
    expect(awayFoot("a", PROJECT)).toBe("Stopped on box after 12 h with no window open.");
  });

  it("hears of an idle stop on the tail too", () => {
    sessions.all = [row("t", { kind: "terminal", ptyId: `ssh://${HOST}#pty-4` })];
    heardIdleStopped({ id: `ssh://${HOST}#pty-4`, kind: "pty", limit: 600 });
    expect(awayNote("t")).toBe("Stopped after 10 min idle");
  });

  it("ends the terminals that are gone, saying where they went", () => {
    sessions.all = [row("t", { kind: "terminal", ptyId: `ssh://${HOST}#pty-4` })];
    dropped();
    heardState({ host: HOST, state: "connected", resumed: true, ended: [`ssh://${HOST}#pty-4`] });
    expect(sessions.all[0].status).toBe("crashed");
    expect(awayNote("t")).toBe("Ended while disconnected");
  });

  it("marks a terminal whose earlier output the machine no longer keeps", () => {
    heardTruncated(`ssh://${HOST}#pty-2`);
    expect(truncatedFor(`ssh://${HOST}#pty-2`)).toBe(true);
    expect(truncatedFor(`ssh://${HOST}#pty-3`)).toBe(false);
    keptRead(`ssh://${HOST}#pty-2`);
    expect(truncatedFor(`ssh://${HOST}#pty-2`)).toBe(false);
  });

  it("says nothing of a terminal that fell behind its own output while connected", () => {
    const id = `ssh://${HOST}#pty-5`;
    sessions.all = [row("t", { kind: "terminal", ptyId: id })];
    heardTruncated(id);
    expect(truncatedFor(id)).toBe(false);
    dropped();
    heardTruncated(id);
    expect(truncatedFor(id)).toBe(true);
  });
});

describe("a window that starts while a machine is away", () => {
  it("hears where it stands from the app before anything moves", async () => {
    standing.push({ host: HOST, state: "disconnected" });
    const stop = await followReconnect();
    expect(offFor(PROJECT)).toBe("disconnected");
    expect(reachOf(PROJECT)?.action).toBe("connect");
    stop();
  });

  it("takes what it hears while it asks as newer than the answer", async () => {
    let answer: (states: unknown[]) => void = () => {};
    listening.seed = new Promise((resolve) => (answer = resolve));
    const following = followReconnect();
    await vi.waitFor(() => expect(listening.state).not.toBeNull());
    listening.state!({ host: HOST, state: "connected", resumed: true, ended: [] } as never);
    answer([{ host: HOST, state: "reconnecting", kept: true, tries: 1, trying: true, nextIn: null, offline: false }]);
    const stop = await following;
    expect(offFor(PROJECT)).toBeNull();
    stop();
  });

  it("tries again what waits on a machine the app is not trying, and leaves one it is", async () => {
    vi.useFakeTimers();
    try {
      keptHosts.push(HOST);
      const stop = await followReconnect();
      vi.advanceTimersByTime(RETAKE_EVERY);
      expect(calls).toContain(`retake ${HOST}`);
      calls.length = 0;
      heardState({ host: HOST, state: "disconnected" });
      vi.advanceTimersByTime(RETAKE_EVERY);
      expect(calls).not.toContain(`retake ${HOST}`);
      stop();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("stopping a machine's sessions", () => {
  it("counts what stops, what works and what waits", () => {
    sessions.all = [
      row("a", { working: true }),
      row("b", { needs: "permission" }),
      row("c"),
      row("d", { status: "exited" }),
      row("here", { project: HERE, working: true }),
    ];
    const one = create({ project: PROJECT, session: null });
    started(one.key, `ssh://${HOST}#pty-1`);
    const two = create({ project: PROJECT, session: null });
    started(two.key, `ssh://${HOST}#pty-2`);
    expect(terminals.all).toHaveLength(2);
    expect(stopLine(HOST)).toBe("End its 3 sessions and 2 shells there.");
    expect(stopQuestion(HOST)).toEqual({
      title: "Stop 3 sessions on box?",
      fact: "1 is working and 1 is waiting on you. 2 shells close with them. Their conversations stay here to resume.",
    });
  });

  it("asks first, and stops only on yes", async () => {
    sessions.all = [row("a")];
    askStopSessions(HOST);
    expect(reconnect.stopping).toBe(HOST);
    await stopSessions(false);
    expect(calls).toEqual([]);
    askStopSessions(HOST);
    await stopSessions(true);
    expect(calls).toEqual([`stop ${HOST}`]);
    expect(reconnect.stopping).toBeNull();
  });

  it("stops without asking where nothing runs", () => {
    askStopSessions(HOST);
    expect(reconnect.stopping).toBeNull();
    expect(calls).toEqual([`stop ${HOST}`]);
  });
});
