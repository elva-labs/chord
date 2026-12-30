import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: string[] = [];
const preview = { run: "daemon", integrated: ["int-1"], agents: ["pty-1"], terminals: ["pty-2"] };
const checked = vi.fn();
const handles: Record<string, string> = {};
/** The handles rows were kept under while their machine was out of reach
    or refused this app. */
const keptHandles: Record<string, string> = {};
/** What the machine runs as the restart question asks it, and whether a
    restart is refused. */
const there: { running: unknown[]; restartFails: boolean } = { running: [], restartFails: false };
/** Where the app says each machine stands as the window starts. */
const standing: unknown[] = [];
/** What the window listens with, and the app's answer when a test holds it. */
const listening: { state: ((news: never) => void) | null; seed: Promise<unknown[]> | null } = {
  state: null,
  seed: null,
};
/** The machines with a conversation still to take up. */

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    remoteRetry: async (host: string) => void calls.push(`retry ${host}`),
    remoteDisconnect: async (host: string) => void calls.push(`disconnect ${host}`),
    remoteStopChecked: checked,
    remoteStopSessions: async (host: string) => void calls.push(`stop ${host}`),
    remoteRestart: async (host: string) => {
      calls.push(`restart ${host}`);
      if (there.restartFails) throw new Error(`${host} is not connected.`);
    },
    remoteRunning: async () => there.running,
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
  keptHandle: (key: string) => keptHandles[key] ?? null,
  dropKept: (key: string) => {
    calls.push(`unkept ${key}`);
    delete keptHandles[key];
  },
  readAgain: async (key: string, handle: string, line: string | null) => {
    calls.push(`read ${key} ${handle} ${line ?? "-"}`);
    return "up";
  },
  endedAway: (key: string, stopped = false) => void calls.push(`${stopped ? "stopped" : "ended"} ${key}`),
  resume: async (key: string) => void calls.push(`resume ${key}`),
  updateLine: (key: string, text: string) => void calls.push(`line ${key} ${text}`),
  retakeConversations: (host: string) => void calls.push(`retake ${host}`),
}));

/** What hears how each row's turn went on, by the row's key. */
const going: Record<string, (how: { on: true } | { on: false; why: string }) => void> = {};

vi.mock("$lib/cutTurn.svelte", () => ({
  turnGoesOn: (session: { working: boolean; needs: string | null }) => session.working && session.needs === null,
  turnDone: (session: { working: boolean; turnEnd?: string }) => !session.working && session.turnEnd === "done",
  goOnWithTurn: (key: string, told: (typeof going)[string]) => {
    calls.push(`go on ${key}`);
    going[key] = told;
  },
  goOnInTerminal: async (key: string, told: (typeof going)[string]) => {
    calls.push(`go on in terminal ${key}`);
    going[key] = told;
  },
}));

import {
  answerRestart,
  askRestart,
  askStopSessions,
  blockedFoot,
  idleOn,
  offTurns,
  offWord,
  restartQuestion,
  RESTART_HOLD,
  shellClosedNote,
  updateNote,
  updatingThere,
  whatRuns,
  awayFoot,
  awayNote,
  closeReach,
  composerOff,
  forgetSeenOnline,
  heardIdleStopped,
  heardState,
  heardTruncated,
  followReconnect,
  keptRead,
  offFor,
  reachOf,
  reconnect,
  resetReconnect,
  stopLine,
  stopQuestion,
  stopSessions,
  terminalOff,
  truncatedFor,
} from "$lib/reconnect.svelte";
import { sessions, type Session } from "$lib/sessions.svelte";
import { create, reset as resetShells, started } from "$lib/terminals.svelte";
import { workspace } from "$lib/workspace.svelte";
import { heardDaemon, machines, resetMachines } from "$lib/machines.svelte";
import type { RelayMachine, RemoteDaemon } from "$lib/core";
import { relay, resetRelay } from "$lib/relay.svelte";
import { settings } from "$lib/settings.svelte";
import { chordAccount } from "$lib/chordAccount.svelte";

const HOST = "chord://box";
const PROJECT = `${HOST}/home/ada/api`;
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
    note: null,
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
  listening.state = null;
  listening.seed = null;
  for (const key of Object.keys(handles)) delete handles[key];
  for (const key of Object.keys(keptHandles)) delete keptHandles[key];
  there.running = [];
  there.restartFails = false;
  now = 1_000_000;
  resetReconnect(() => now);
  resetMachines();
  resetRelay();
  relay.names.box = "box";
  settings.open = settings.machines = settings.chordAccount = false;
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
    expect(offFor(`${HOST}#pty-3`)).toBe("reconnecting");
    expect(offFor(HERE)).toBeNull();
    expect(offFor("chord://other/srv")).toBeNull();
    expect(composerOff(PROJECT)).toBe("Reconnecting to box. You can write once it is back.");
    expect(terminalOff(`${HOST}#pty-3`)).toBe("Reconnecting to box. Typing is off until it is back.");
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
    expect(terminalOff(`${HOST}#pty-1`)).toBe("Disconnected from box. Typing is off.");
  });

  it("asks the app for each of the line's and the menu's actions", async () => {
    const { tryNow, disconnect } = await import("$lib/reconnect.svelte");
    await tryNow(HOST);
    await disconnect(HOST);
    expect(calls).toEqual([`retry ${HOST}`, `disconnect ${HOST}`]);
  });
});

describe("one of the account's machines out of reach", () => {
  const STUDIO = "chord://m-studio";
  const ON_STUDIO = `${STUDIO}/home/ada/notes`;
  const at = (hour: number, minute: number) => new Date(2026, 11, 13, hour, minute).getTime();

  function listed(over: Partial<RelayMachine>) {
    relay.standing = { state: "connected" };
    relay.names["m-studio"] = "studio";
    relay.machines = [
      {
        device: "d-studio",
        machine: "m-studio",
        name: "studio",
        platform: "macos",
        state: "online",
        choosable: true,
        chordVersion: "1.0.0",
        lastSeen: at(14, 2) / 1000,
        ...over,
      },
    ];
  }

  function droppedStudio(extra: Record<string, unknown> = {}) {
    heardState({
      host: STUDIO,
      state: "reconnecting",
      kept: true,
      tries: 0,
      trying: false,
      nextIn: null,
      offline: false,
      ...extra,
    } as Parameters<typeof heardState>[0]);
  }

  beforeEach(() => {
    now = at(14, 40);
    resetReconnect(() => now);
  });

  it("says it is asleep from the first try, with when it was last seen and Try now", () => {
    listed({ state: "asleep", choosable: false });
    droppedStudio();
    expect(reachOf(ON_STUDIO)).toMatchObject({
      text: "studio is asleep. Its sessions wait there and come back when it wakes.",
      action: "try",
      turning: false,
      resting: false,
    });
    const clock = new Date(at(14, 2)).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    expect(reachOf(ON_STUDIO)?.status).toBe(`Last seen ${clock}`);
    expect(offWord("reconnecting", ON_STUDIO)).toBe("Asleep");
    expect(offTurns("reconnecting", ON_STUDIO)).toBe(false);
    expect(composerOff(ON_STUDIO)).toBe("studio is asleep. You can write once it wakes.");
    expect(terminalOff(`${STUDIO}#pty-2`)).toBe("studio is asleep. Typing is off until it wakes.");
  });

  it("starts a sentence with The other for a machine named as this one", () => {
    const here = chordAccount.overview.machineName;
    chordAccount.overview.machineName = "studio";
    try {
      listed({ state: "asleep", choosable: false });
      droppedStudio();
      expect(reachOf(ON_STUDIO)?.text).toBe("The other studio is asleep. Its sessions wait there and come back when it wakes.");
      expect(composerOff(ON_STUDIO)).toBe("The other studio is asleep. You can write once it wakes.");
      expect(terminalOff(`${STUDIO}#pty-2`)).toBe("The other studio is asleep. Typing is off until it wakes.");
    } finally {
      chordAccount.overview.machineName = here;
    }
  });

  it("says a try is running in place of when it was seen", () => {
    listed({ state: "asleep", choosable: false });
    droppedStudio({ tries: 1, trying: true });
    expect(reachOf(ON_STUDIO)).toMatchObject({ status: "Trying now", turning: true, resting: true });
  });

  it("says offline apart from asleep, and how long ago where it was not today", () => {
    listed({ state: "offline", choosable: false, lastSeen: (at(14, 40) - 3 * 86_400_000) / 1000 });
    droppedStudio();
    expect(reachOf(ON_STUDIO)).toMatchObject({
      text: "studio is offline. Once it is on and Chord runs there, its sessions come back here.",
      status: "Last seen 3 days ago",
    });
    expect(offWord("reconnecting", ON_STUDIO)).toBe("Offline");
    expect(composerOff(ON_STUDIO)).toBe("studio is offline. You can write once it is back.");
  });

  it("says how to let a machine be opened that does not", () => {
    listed({ state: "closed", choosable: false });
    droppedStudio();
    expect(reachOf(ON_STUDIO)).toMatchObject({
      text: "studio doesn't let other machines open it. To open it from here, turn it on there: Settings › Your machines › Use this machine from my others.",
      status: null,
      action: "try",
    });
    expect(offWord("reconnecting", ON_STUDIO)).toBe("Not open");
  });

  describe("its asleep or offline line put away", () => {
    const KEY = "chord.machines.awayCardsClosed";
    const seen = at(14, 2) / 1000;

    beforeEach(() => localStorage.removeItem(KEY));

    it("stays away while the machine is away, asleep or offline", () => {
      listed({ state: "offline", choosable: false });
      droppedStudio();
      const reach = reachOf(ON_STUDIO)!;
      expect(reach.closable).toBe(true);
      closeReach(reach);
      expect(reachOf(ON_STUDIO)).toBeNull();
      // The rows still say why.
      expect(offWord("reconnecting", ON_STUDIO)).toBe("Offline");
      // Gone to sleep from offline, without being seen, it is the same
      // spell away.
      listed({ state: "asleep", choosable: false });
      expect(reachOf(ON_STUDIO)).toBeNull();
      expect(JSON.parse(localStorage.getItem(KEY)!)).toEqual({ [STUDIO]: seen });
    });

    it("comes back once the machine is seen online and goes away again", () => {
      listed({ state: "asleep", choosable: false });
      droppedStudio();
      closeReach(reachOf(ON_STUDIO)!);
      listed({ state: "online" });
      forgetSeenOnline();
      expect(reconnect.putAway).toEqual({});
      expect(JSON.parse(localStorage.getItem(KEY)!)).toEqual({});
      listed({ state: "asleep", choosable: false });
      expect(reachOf(ON_STUDIO)?.closable).toBe(true);
    });

    it("comes back for a later spell away the window did not see begin", () => {
      listed({ state: "offline", choosable: false });
      droppedStudio();
      closeReach(reachOf(ON_STUDIO)!);
      listed({ state: "offline", choosable: false, lastSeen: seen + 3600 });
      expect(reachOf(ON_STUDIO)?.text).toContain("studio is offline.");
    });

    it("stays away while the relay does not list the machine", () => {
      listed({ state: "offline", choosable: false });
      droppedStudio();
      closeReach(reachOf(ON_STUDIO)!);
      relay.machines = [];
      forgetSeenOnline();
      listed({ state: "offline", choosable: false });
      expect(reachOf(ON_STUDIO)).toBeNull();
    });

    it("holds across app starts, and keeps what it does not know", async () => {
      localStorage.setItem(KEY, JSON.stringify({ [STUDIO]: seen, "chord://m-later": { since: 1, how: "later" } }));
      listed({ state: "offline", choosable: false });
      droppedStudio();
      const stop = await followReconnect();
      expect(reconnect.putAway).toEqual({ [STUDIO]: seen });
      expect(reachOf(ON_STUDIO)).toBeNull();
      listed({ state: "online" });
      await vi.waitFor(() => expect(reconnect.putAway).toEqual({}));
      expect(JSON.parse(localStorage.getItem(KEY)!)).toEqual({ "chord://m-later": { since: 1, how: "later" } });
      stop();
    });

    it("cannot put away a line that asks for something", () => {
      listed({ state: "closed", choosable: false });
      droppedStudio();
      const reach = reachOf(ON_STUDIO)!;
      expect(reach.closable).toBe(false);
      closeReach(reach);
      expect(reachOf(ON_STUDIO)).not.toBeNull();
      expect(reconnect.putAway).toEqual({});
    });
  });

  it("points at the settings where the relay is off or this app is signed out", async () => {
    const { actOnReach, REACH_ACTION } = await import("$lib/reconnect.svelte");
    listed({});
    relay.standing = { state: "off" };
    droppedStudio({ trying: true });
    const off = reachOf(ON_STUDIO)!;
    expect(off).toMatchObject({
      text: "Opening machines through your Chord account is off for now, so studio can't be reached. Its sessions keep running there.",
      action: "machines",
      status: null,
      resting: false,
    });
    expect(REACH_ACTION[off.action]).toBe("Settings");
    expect(offWord("reconnecting", ON_STUDIO)).toBe("Relay off");
    actOnReach(off);
    expect(settings).toMatchObject({ open: true, machines: true });

    relay.standing = { state: "signed_out" };
    const out = reachOf(ON_STUDIO)!;
    expect(out.action).toBe("account");
    actOnReach(out);
    expect(settings.chordAccount).toBe(true);
    expect(calls).toEqual([]);
  });

  it("is tried as any machine is while the relay lists it there", () => {
    listed({});
    droppedStudio();
    expect(reachOf(ON_STUDIO)).toBeNull();
    expect(offWord("reconnecting", ON_STUDIO)).toBe("Reconnecting");
    droppedStudio({ tries: 1, nextIn: 5_000 });
    expect(reachOf(ON_STUDIO)?.text).toBe("Can't reach studio. Its sessions keep running there.");
  });

  it("offers Connect once let go of, whatever the relay says", () => {
    listed({ state: "asleep", choosable: false });
    heardState({ host: STUDIO, state: "disconnected" });
    expect(reachOf(ON_STUDIO)?.action).toBe("connect");
    expect(offWord("disconnected", ON_STUDIO)).toBe("Disconnected");
  });
});

describe("a machine that is back", () => {
  it("carries on after a tail, reading nothing again", () => {
    sessions.all = [row("a")];
    handles.a = `${HOST}#int-1`;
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
    handles.a = `${HOST}#int-1`;
    handles.b = `${HOST}#int-2`;
    handles.c = `${HOST}#int-3`;
    handles.here = "int-9";
    dropped();
    heardState({
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: {
        integrated: [
          { id: `${HOST}#int-1`, sessionId: "s1" },
          { id: `${HOST}#int-2`, sessionId: "s2" },
        ],
        stopped: [],
      },
      ended: [],
    });
    expect(calls).toEqual([
      `read a ${HOST}#int-1 Read again from box`,
      `read b ${HOST}#int-2 -`,
      "ended c",
      `retake ${HOST}`,
    ]);
    expect(awayNote("c")).toBe("Ended while disconnected");
    expect(awayFoot("c", PROJECT)).toBe("Ended on box while Chord was away.");
    expect(awayNote("a")).toBeNull();
  });

  it("allows a new alert after a phone reply while away, even for the same words", () => {
    sessions.all = [row("a", { token: "one", needsUser: "East?", questionId: 7, questionTold: true, questionTurn: 2 })];
    handles.a = `${HOST}#int-1`;
    const reconnectWith = (id: number, line: string) => {
      dropped();
      heardState({
        host: HOST, state: "connected", resumed: false, ended: [],
        questions: { one: { id, line } },
        sessions: { integrated: [], stopped: [] },
      });
    };
    reconnectWith(7, "West?");
    expect(sessions.all[0]).toMatchObject({ questionTold: true, questionTurn: 2 });
    reconnectWith(8, "West?");
    expect(sessions.all[0].questionTold).toBe(false);
    expect(sessions.all[0].questionTurn).toBeDefined();
    expect(sessions.all[0].questionTurn).not.toBe(2);
    sessions.all[0].questionTold = true;
    reconnectWith(9, "North?");
    expect(sessions.all[0]).toMatchObject({ needsUser: "North?", questionTold: false });
  });

  it("takes the host's questions after a replay gap, including an answer while away", () => {
    sessions.all = [row("a", { token: "one", needsUser: "East?" }), row("b", { token: "two" })];
    handles.a = `${HOST}#int-1`;
    handles.b = `${HOST}#int-2`;
    dropped();
    heardState({
      host: HOST, state: "connected", resumed: false, ended: [],
      questions: { two: { id: 8, line: "West?" } },
      sessions: { integrated: [], stopped: [] },
    });
    expect(sessions.all.map(s => s.needsUser)).toEqual([undefined, "West?"]);
  });

  it("keeps a requested stop distinct from an exit even after a replay gap", () => {
    sessions.all = [row("a"), row("b")];
    handles.a = `${HOST}#int-1`;
    handles.b = `${HOST}#int-2`;
    dropped();
    heardState({
      host: HOST, state: "connected", resumed: false, ended: [],
      sessions: { integrated: [], stopped: [], requestedStops: [handles.a] },
    });
    expect(calls).toContain("stopped a");
    expect(calls).toContain("ended b");
  });

  it("says a session the idle limit stopped was stopped, and for how long it waited", () => {
    sessions.all = [row("a")];
    handles.a = `${HOST}#int-1`;
    dropped();
    heardState({
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: { integrated: [], stopped: [{ id: `${HOST}#int-1`, kind: "integrated", limit: 43_200 }] },
      ended: [],
    });
    expect(awayNote("a")).toBe("Stopped after 12 h idle");
    expect(awayFoot("a", PROJECT)).toBe("Stopped on box after 12 h with no window open.");
  });

  it("hears of an idle stop on the tail too", () => {
    sessions.all = [row("t", { kind: "terminal", ptyId: `${HOST}#pty-4` })];
    heardIdleStopped({ id: `${HOST}#pty-4`, kind: "pty", limit: 600 });
    expect(awayNote("t")).toBe("Stopped after 10 min idle");
  });

  it("ends the terminals that are gone, saying where they went", () => {
    sessions.all = [row("t", { kind: "terminal", ptyId: `${HOST}#pty-4` })];
    dropped();
    heardState({ host: HOST, state: "connected", resumed: true, ended: [`${HOST}#pty-4`] });
    expect(sessions.all[0].status).toBe("crashed");
    expect(awayNote("t")).toBe("Ended while disconnected");
  });

  it("marks a terminal whose earlier output the machine no longer keeps", () => {
    heardTruncated(`${HOST}#pty-2`);
    expect(truncatedFor(`${HOST}#pty-2`)).toBe(true);
    expect(truncatedFor(`${HOST}#pty-3`)).toBe(false);
    keptRead(`${HOST}#pty-2`);
    expect(truncatedFor(`${HOST}#pty-2`)).toBe(false);
  });

  it("says nothing of a terminal that fell behind its own output while connected", () => {
    const id = `${HOST}#pty-5`;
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
});

describe("stopping a machine's sessions", () => {
  beforeEach(() => {
    checked.mockReset().mockResolvedValueOnce(preview).mockResolvedValue(null);
  });

  it("asks about agents and terminals there even with nothing open here", async () => {
    await askStopSessions(HOST);
    expect(calls).toEqual([]);
    expect(checked).toHaveBeenCalledExactlyOnceWith(HOST, null);
    expect(stopQuestion(reconnect.stopping!).title).toBe("Stop 2 agents and 1 terminal on box?");
    await stopSessions(false);
    expect(checked).toHaveBeenCalledTimes(1);
    expect(calls).toEqual([]);
  });

  it("counts beyond this project and asks again when the host reports another start", async () => {
    sessions.all = [row("a")];
    expect(stopLine(HOST)).toContain("every project");
    const more = { ...preview, terminals: ["pty-2", "pty-3"] };
    checked.mockResolvedValueOnce(more);
    await askStopSessions(HOST);
    expect(stopQuestion(reconnect.stopping!).fact).toContain("across every project");
    await stopSessions(true);
    expect(checked).toHaveBeenLastCalledWith(HOST, preview);
    expect(stopQuestion(reconnect.stopping!).title).toBe("Stop 2 agents and 2 terminals on box?");
    await stopSessions(true);
    expect(checked).toHaveBeenLastCalledWith(HOST, more);
    expect(reconnect.stopping).toBeNull();
    expect(calls).toEqual([]);
  });

  it("never sends a stop when the machine reports zero", async () => {
    checked.mockReset().mockResolvedValue({ ...preview, integrated: [], agents: [], terminals: [] });
    await askStopSessions(HOST);
    expect(stopQuestion(reconnect.stopping!).dismissOnly).toBe(true);
    await stopSessions(true);
    expect(calls).toEqual([]);
    expect(checked).toHaveBeenCalledTimes(1);
  });

  it("never falls back to stopping everything after a counted confirmation fails", async () => {
    checked.mockRejectedValueOnce(new Error("connection lost"));
    await askStopSessions(HOST);
    await stopSessions(true);
    expect(stopQuestion(reconnect.stopping!).dismissOnly).toBe(true);
    expect(calls).toEqual([]);
  });

  it("asks without a count before using an older host's stop", async () => {
    sessions.all = [row("a")];
    checked.mockReset().mockRejectedValue(new Error("unknown method"));
    await askStopSessions(HOST);
    expect(stopQuestion(reconnect.stopping!).title).toBe("Stop all agents and terminals on box?");
    await stopSessions(false);
    expect(calls).toEqual([]);
    await askStopSessions(HOST);
    await stopSessions(true);
    expect(calls).toEqual([`stop ${HOST}`]);
  });
});

/** What a hello to box heard. */
function heard(extra: Partial<RemoteDaemon> = {}) {
  heardDaemon({
    host: HOST,
    version: "0.9.3",
    waiting: null,
    installed: null,
    refused: null,
    running: null,
    at: now,
    ...extra,
  });
}

function projects() {
  workspace.open = [
    { path: PROJECT, name: "api" },
    { path: `${HOST}/home/ada/web`, name: "web" },
  ] as (typeof workspace.open)[number][];
}

describe("restarting a machine for an update", () => {
  it("counts what stops and where, and what comes back", () => {
    projects();
    heard({ waiting: "0.9.4" });
    sessions.all = [
      row("a", { working: true }),
      row("b", { needs: "permission" }),
      row("c", { project: `${HOST}/home/ada/web` }),
    ];
    const shell = create({ project: PROJECT, session: null });
    started(shell.key, `${HOST}#pty-1`);
    expect(whatRuns(HOST)).toBe("3 sessions and 1 shell in api and web");
    expect(restartQuestion(HOST)).toEqual({
      title: "Restart Chord on box for the update?",
      fact: "This stops 3 sessions and 1 shell there, in api and web. 1 is working and 1 is waiting on you; a running turn stops, and goes on once Chord is back.",
      after: "The sessions come back on 0.9.4 with their conversations and what they ask of you. The shells close.",
    });
  });

  it("asks first, and restarts only on yes", async () => {
    heard({ waiting: "0.9.4" });
    sessions.all = [row("a")];
    askRestart(HOST);
    expect(machines.asking).toBe(HOST);
    await answerRestart(false);
    expect(calls).toEqual([]);
    expect(offFor(PROJECT)).toBeNull();
    askRestart(HOST);
    await answerRestart(true);
    expect(calls).toEqual([`restart ${HOST}`]);
    expect(machines.asking).toBeNull();
  });

  it("says Restarting from the moment it is asked until the machine is back", async () => {
    heard({ waiting: "0.9.4" });
    sessions.all = [row("a")];
    askRestart(HOST);
    await answerRestart(true);
    expect(offFor(PROJECT)).toBe("reconnecting");
    expect(offWord("reconnecting", PROJECT)).toBe("Restarting");
    expect(offTurns("reconnecting", PROJECT)).toBe(true);
    expect(composerOff(PROJECT)).toBe("Restarting Chord on box. You can write once it is back.");
    expect(terminalOff(`${HOST}#pty-3`)).toBe("Restarting Chord on box. This shell closes.");
    dropped({ reason: "restarting" });
    expect(reachOf(PROJECT)).toBeNull();
    expect(offWord("reconnecting", PROJECT)).toBe("Restarting");
  });

  it("takes each conversation up again once back, with a line, and says what stopped for it", async () => {
    heard({ waiting: "0.9.4" });
    sessions.all = [
      row("a", { working: true }),
      row("b"),
      row("done", { status: "exited" }),
      row("t", { kind: "terminal", ptyId: `${HOST}#pty-4` }),
    ];
    handles.a = `${HOST}#int-1`;
    handles.b = `${HOST}#int-2`;
    const shell = create({ project: PROJECT, session: null });
    started(shell.key, `${HOST}#pty-5`);
    askRestart(HOST);
    await answerRestart(true);
    dropped({ reason: "restarting" });
    heard({ version: "0.9.4", restarted: true });
    heardState({
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: { integrated: [], stopped: [] },
      ended: [`${HOST}#pty-4`, `${HOST}#pty-5`],
    });
    const line = "Stopped for the update · restarted on box with Chord 0.9.4";
    expect(calls).toEqual([
      `restart ${HOST}`,
      "ended a",
      `line a ${line}`,
      "resume a",
      "go on a",
      "ended b",
      `line b ${line}`,
      "resume b",
      `retake ${HOST}`,
    ]);
    expect(offFor(PROJECT)).toBeNull();
    expect(updateNote("a")).toBe("Stopped for the update");
    expect(updateNote("b")).toBeNull();
    expect(awayNote("t")).toBe("Stopped for the update");
    expect(shellClosedNote(shell.key, PROJECT)).toBe("Closed for the update on box.");
  });

  /** Back after a restart on 0.9.4, nothing running there. */
  function backOn(version: string, restarted: boolean, gone: string[] = []) {
    heard({ version, restarted });
    heardState({ host: HOST, state: "connected", resumed: false, sessions: { integrated: [], stopped: [] }, ended: gone });
  }

  it("has each turn the restart cut go on, in a terminal too, and not one that waited on the user", async () => {
    heard({ waiting: "0.9.4" });
    sessions.all = [
      row("a", { working: true }),
      row("asks", { working: true, needs: "permission" }),
      row("t", { kind: "terminal", ptyId: `${HOST}#pty-4`, working: true }),
      row("idle", { kind: "terminal", ptyId: `${HOST}#pty-5` }),
    ];
    handles.a = `${HOST}#int-1`;
    handles.asks = `${HOST}#int-2`;
    askRestart(HOST);
    await answerRestart(true);
    backOn("0.9.4", true, [`${HOST}#pty-4`, `${HOST}#pty-5`]);
    expect(calls.filter((call) => call.startsWith("go on"))).toEqual(["go on in terminal t", "go on a"]);
    expect(updateNote("a")).toBe("Stopped for the update");
    going.a({ on: true });
    going.t({ on: true });
    expect(updateNote("a")).toBe("Went on after the update");
    expect(awayNote("a")).toBeNull();
    expect(updateNote("t")).toBe("Went on after the update");
    expect(updateNote("asks")).toBe("Stopped for the update");
  });

  it("says why a turn did not go on, in its row and its thread", async () => {
    heard({ waiting: "0.9.4" });
    sessions.all = [row("a", { working: true })];
    handles.a = `${HOST}#int-1`;
    askRestart(HOST);
    await answerRestart(true);
    backOn("0.9.4", true);
    going.a({ on: false, why: "The agent is not signed in." });
    expect(updateNote("a")).toBe("Stopped for the update. The agent is not signed in.");
    expect(calls.at(-1)).toBe("line a The turn did not go on by itself. The agent is not signed in.");
  });

  it("leaves a turn that ended before the machine went away", async () => {
    heard({ waiting: "0.9.4" });
    sessions.all = [row("a", { working: true })];
    handles.a = `${HOST}#int-1`;
    askRestart(HOST);
    await answerRestart(true);
    Object.assign(sessions.all[0], { working: false, turnEnd: "done" });
    backOn("0.9.4", true);
    expect(calls).toContain("resume a");
    expect(calls).not.toContain("go on a");
  });

  it("takes a machine that updated itself from Settings as restarted once it is back on that build", () => {
    heard({ version: "0.9.3" });
    sessions.all = [row("a", { working: true })];
    handles.a = `${HOST}#int-1`;
    updatingThere(HOST)("0.9.4");
    dropped();
    backOn("0.9.4", false);
    expect(calls).toContain("go on a");
    expect(machines.restarting[HOST]).toBeUndefined();
  });

  it("takes nothing as restarted where it is back on the build it had", () => {
    heard({ version: "0.9.3" });
    sessions.all = [row("a", { working: true })];
    handles.a = `${HOST}#int-1`;
    updatingThere(HOST)("0.9.4");
    dropped();
    backOn("0.9.3", false);
    expect(calls).not.toContain("go on a");
  });

  it("takes up the rows kept while the machine refused this app, too, once a restart brings it back", async () => {
    heard({ version: "0.8.2", waiting: "0.9.4", refused: "daemon", running: { integrated: 2, ptys: 0 } });
    sessions.all = [row("a"), row("b")];
    keptHandles.a = `${HOST}#int-1`;
    keptHandles.b = `${HOST}#int-2`;
    dropped({ tries: 1, trying: false, nextIn: 20_000 });
    askRestart(HOST);
    await answerRestart(true);
    heard({ version: "0.9.4", restarted: true });
    heardState({
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: { integrated: [], stopped: [] },
      ended: [],
    });
    const line = "Stopped for the update · restarted on box with Chord 0.9.4";
    expect(calls).toEqual([
      `restart ${HOST}`,
      "unkept a",
      `line a ${line}`,
      "resume a",
      "unkept b",
      `line b ${line}`,
      "resume b",
      `retake ${HOST}`,
    ]);
  });

  it("leaves a kept row the new daemon still runs to be taken up as kept", async () => {
    heard({ version: "0.8.2", waiting: "0.9.4", refused: "daemon" });
    sessions.all = [row("a")];
    keptHandles.a = `${HOST}#int-1`;
    dropped({ tries: 1, trying: false, nextIn: 20_000 });
    askRestart(HOST);
    await answerRestart(true);
    heard({ version: "0.9.4", restarted: true });
    heardState({
      host: HOST,
      state: "connected",
      resumed: false,
      sessions: { integrated: [{ id: `${HOST}#int-1`, sessionId: "s-1" }], stopped: [] },
      ended: [],
    } as Parameters<typeof heardState>[0]);
    expect(calls).toEqual([`restart ${HOST}`, `retake ${HOST}`]);
  });

  it("ends the restart when the machine is let go of", async () => {
    heard({ waiting: "0.9.4" });
    sessions.all = [row("a")];
    askRestart(HOST);
    await answerRestart(true);
    expect(machines.restarting[HOST]).toBeDefined();
    heardState({ host: HOST, state: "disconnected" });
    expect(machines.restarting[HOST]).toBeUndefined();
    expect(offWord("disconnected", PROJECT)).not.toBe("Restarting");
  });

  it("ends the restart when the opening that asked for it is still refused, and not on an earlier try's", async () => {
    heard({ version: "0.8.2", waiting: "0.9.4", refused: "daemon" });
    sessions.all = [row("a")];
    dropped({ tries: 1, trying: false, nextIn: 20_000 });
    askRestart(HOST);
    await answerRestart(true);
    heard({ version: "0.8.2", waiting: "0.9.4", refused: "daemon", restarted: false });
    expect(machines.restarting[HOST]).toBeDefined();
    heard({ version: "0.8.2", waiting: null, refused: "daemon", restarted: true });
    expect(machines.restarting[HOST]).toBeUndefined();
  });

  it("ends the restart when the app refuses it", async () => {
    heard({ waiting: "0.9.4" });
    sessions.all = [row("a")];
    there.restartFails = true;
    askRestart(HOST);
    await answerRestart(true);
    expect(machines.restarting[HOST]).toBeUndefined();
    expect(offFor(PROJECT)).toBeNull();
  });

  it("stops saying Restarting once the core stops asking for it, and still takes up after an opening that restarted", async () => {
    vi.useFakeTimers();
    try {
      heard({ waiting: "0.9.4" });
      sessions.all = [row("a")];
      askRestart(HOST);
      await answerRestart(true);
      handles.a = `${HOST}#int-1`;
      vi.advanceTimersByTime(RESTART_HOLD - 1);
      expect(offWord("reconnecting", PROJECT)).toBe("Restarting");
      vi.advanceTimersByTime(1);
      expect(offWord("reconnecting", PROJECT)).not.toBe("Restarting");
      // An opening that read the ask just in time restarts the daemon.
      heard({ version: "0.9.4", restarted: true });
      heardState({ host: HOST, state: "connected", resumed: false, sessions: { integrated: [], stopped: [] }, ended: [] });
      expect(calls).toContain(`line a Stopped for the update · restarted on box with Chord 0.9.4`);
      expect(calls).toContain("resume a");
    } finally {
      vi.useRealTimers();
    }
  });

  it("takes nothing up as restarted after an opening that did not restart, as a try under way when it was asked", async () => {
    heard({ waiting: "0.9.4" });
    sessions.all = [row("a")];
    handles.a = `${HOST}#int-1`;
    askRestart(HOST);
    await answerRestart(true);
    dropped({ reason: "restarting" });
    expect(offWord("reconnecting", PROJECT)).toBe("Restarting");
    heard({ version: "0.9.3", waiting: "0.9.4", restarted: false });
    heardState({ host: HOST, state: "connected", resumed: false, sessions: { integrated: [], stopped: [] }, ended: [] });
    expect(calls.some((call) => call.startsWith("line "))).toBe(false);
    expect(calls).not.toContain("resume a");
    expect(updateNote("a")).toBeNull();
    expect(awayNote("a")).toBe("Ended while disconnected");
    expect(machines.restarting[HOST]).toBeUndefined();
  });

  it("says a restart once: a later reconnect is not taken for one", async () => {
    heard({ waiting: "0.9.4" });
    sessions.all = [row("a")];
    handles.a = `${HOST}#int-1`;
    askRestart(HOST);
    await answerRestart(true);
    heard({ version: "0.9.4", restarted: true });
    heardState({ host: HOST, state: "connected", resumed: false, sessions: { integrated: [], stopped: [] }, ended: [] });
    calls.length = 0;
    handles.a = `${HOST}#int-2`;
    dropped();
    heardState({ host: HOST, state: "connected", resumed: false, sessions: { integrated: [], stopped: [] }, ended: [] });
    expect(calls).not.toContain("resume a");
  });

  it("counts what the machine runs that this window does not show", async () => {
    projects();
    heard({ waiting: "0.9.4", running: { integrated: 1, ptys: 0 } });
    sessions.all = [row("a")];
    there.running = [{}, {}, {}];
    askRestart(HOST);
    expect(restartQuestion(HOST).fact).toBe("This stops 1 session there, in api.");
    await vi.waitFor(() => expect(machines.askedThere).toBe(3));
    expect(restartQuestion(HOST).fact).toBe("This stops 1 session there, in api, and 2 more this window does not show.");
  });

  it("says what runs there where this window shows nothing of it", async () => {
    heard({ waiting: "0.9.4", running: { integrated: 0, ptys: 0 } });
    there.running = [{}, {}];
    askRestart(HOST);
    await vi.waitFor(() => expect(machines.askedThere).toBe(2));
    expect(restartQuestion(HOST).fact).toBe(
      "This stops 2 sessions and terminals there that this window does not show.",
    );
  });

  it("goes back to the usual words for a machine that drops without a restart", () => {
    sessions.all = [row("a")];
    handles.a = `${HOST}#int-1`;
    dropped();
    heardState({ host: HOST, state: "connected", resumed: false, sessions: { integrated: [], stopped: [] }, ended: [] });
    expect(awayNote("a")).toBe("Ended while disconnected");
    expect(calls).not.toContain("resume a");
  });
});

describe("a machine this app cannot use", () => {
  it("says it needs a restart where a newer build waits there, not turning, with nothing under its projects", () => {
    heard({ version: "0.8.2", waiting: "0.9.4", refused: "daemon", running: { integrated: 3, ptys: 3 } });
    dropped({ tries: 1, trying: false, nextIn: 20_000 });
    expect(offWord("reconnecting", PROJECT)).toBe("Needs a restart");
    expect(offTurns("reconnecting", PROJECT)).toBe(false);
    expect(reachOf(PROJECT)).toBeNull();
    expect(blockedFoot(PROJECT)).toEqual({
      host: HOST,
      text: "Chord on box is too old for this app.",
      more: "This session keeps running there. Restart Chord on box to use it here.",
      action: "restart",
    });
    expect(terminalOff(`${HOST}#pty-3`)).toBe("Chord on box is too old for this app. Typing is off.");
    expect(whatRuns(HOST)).toBe("3 sessions and 3 terminals");
  });

  it("says it needs an update where nothing newer is there", () => {
    heard({ version: "0.8.2", refused: "daemon" });
    dropped({ tries: 1, trying: false });
    expect(offWord("reconnecting", PROJECT)).toBe("Needs an update");
    expect(blockedFoot(PROJECT)).toMatchObject({
      more: "This session keeps running there. Update Chord on box to use it here.",
      action: "show",
    });
  });

  it("says this app needs updating for a machine newer than it", () => {
    heard({ version: "1.0.0", refused: "app" });
    dropped({ tries: 1, trying: false });
    expect(offWord("reconnecting", PROJECT)).toBe("Needs this app updated");
    expect(blockedFoot(PROJECT)).toEqual({
      host: HOST,
      text: "box runs a newer Chord than this app.",
      more: "This session keeps running there. Update Chord here to use it.",
      action: null,
    });
    expect(terminalOff(`${HOST}#pty-3`)).toBe("box runs a newer Chord than this app. Typing is off.");
  });

  it("is not blocked once it took a hello again", () => {
    heard({ version: "0.8.2", refused: "daemon" });
    dropped({ tries: 1, trying: false });
    heard({ version: "0.9.4" });
    heardState({ host: HOST, state: "connected", resumed: true, ended: [] });
    expect(blockedFoot(PROJECT)).toBeNull();
    expect(offFor(PROJECT)).toBeNull();
  });
});

describe("an idle machine", () => {
  it("is idle only while connected and running nothing for this window", () => {
    expect(idleOn(HOST)).toBe(true);
    sessions.all = [row("a")];
    expect(idleOn(HOST)).toBe(false);
    sessions.all = [];
    dropped();
    expect(idleOn(HOST)).toBe(false);
  });
});
