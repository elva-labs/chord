import { withLoginCore } from "../fakeLogins";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ElsewhereSession, RelayMachine, RelayStanding } from "$lib/core";

const STUDIO = "chord://m-studio";
const THERE = `${STUDIO}/Users/sam/chord`;

const fake = {
  calls: [] as string[],
  /** What the machine's session store holds, by conversation id. */
  store: {} as Record<string, { token: string; project: string }>,
  /** The tokens of the sessions another computer runs there, taken up
      as rows once the window asks. */
  running: [] as string[],
  /** The tokens of rows of that machine's sessions whose run has stopped. */
  stopped: [] as string[],
  refuse: null as string | null,
  /** The conversations the machine's history lists, by id with when each
      was last written. */
  history: {} as Record<string, number>,
  historyGate: null as Promise<void> | null,
  /** What the machine's core lists as running, as its `running` says. */
  hostRuns: [] as unknown[],
};

vi.mock("$lib/core", async (actual) => ({
  ...(await actual<typeof import("$lib/core")>()),
  core: () => withLoginCore({
    relayOpen: async (device: string) => {
      fake.calls.push(`open ${device}`);
      if (fake.refuse !== null) throw new Error(fake.refuse);
      return { host: STUDIO, version: "1.0.0" };
    },
    relayMachines: async () => ({ relay: { state: "connected" }, machines: [machine()] }),
    setWindowTitle: async () => {},
    remoteRunning: async () => fake.hostRuns,
    projectInfo: async (path: string) => ({ path, name: path.split("/").pop(), repository: path, isGit: true }),
  }),
}));

vi.mock("$lib/sessionStore", async (actual) => ({
  ...(await actual<typeof import("$lib/sessionStore")>()),
  ensureSessionStore: async (project: string) => {
    fake.calls.push(`store ${project}`);
    const { sessions } = await import("$lib/sessions.svelte");
    Object.assign(sessions.tokens, fake.store);
  },
}));

vi.mock("$lib/sessions.svelte", async (actual) => {
  const real = await actual<typeof import("$lib/sessions.svelte")>();
  return {
    ...real,
    loadHistory: async (project: string) => {
      fake.calls.push(`history ${project}`);
      if (fake.historyGate) await fake.historyGate;
      real.sessions.history[project] = Object.entries(fake.history).map(
        ([id, modified]) => ({ id, modified, agent: "claude-code", account: null }) as never,
      );
    },
  };
});

vi.mock("$lib/palette.svelte", async () => {
  const { create } = await import("$lib/sessions.svelte");
  return {
    resumePast: (path: string, entry: { id: string }) => {
      fake.calls.push(`resume ${entry.id}`);
      return create(path, entry.id, "claude-code", null, null, null, null);
    },
  };
});

vi.mock("$lib/clients.svelte", () => ({
  adoptFrom: async (host: string) => {
    fake.calls.push(`adopt ${host}`);
    const { reopened } = await import("$lib/sessions.svelte");
    // A run another computer started there is live in its row; a row
    // whose run has stopped stays, stopped.
    for (const token of [...fake.running, ...fake.stopped]) {
      const row = reopened(THERE, `conv-${token}`, "claude-code", null, null, null, "integrated", null, true, token);
      if (fake.running.includes(token)) row.status = "running";
    }
  },
}));

import { chordAccount } from "$lib/chordAccount.svelte";
import { closeElsewhere, elsewhere, elsewhereFor, showElsewhere } from "$lib/elsewhere.svelte";
import { continuing } from "$lib/continuing.svelte";
import { actionFor, folderOn, openOn, openOnFor, openOnMachine, openOnOf, resetOpenOn } from "$lib/openOn.svelte";
import { relay, resetRelay } from "$lib/relay.svelte";
import { closeProject, reset as resetSessions, sessions } from "$lib/sessions.svelte";
import { reset as resetWorkspace, workspace } from "$lib/workspace.svelte";

const NOW = new Date(2026, 11, 15, 15, 0, 0).getTime();
const SEEN = Math.floor(new Date(2026, 11, 15, 14, 2, 0).getTime() / 1000);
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

beforeEach(() => {
  fake.calls.length = 0;
  fake.store = {};
  fake.running = [];
  fake.stopped = [];
  fake.refuse = null;
  fake.history = {};
  fake.historyGate = null;
  continuing.runs = {};
  fake.hostRuns = [];
  resetOpenOn();
  resetRelay();
  resetSessions();
  resetWorkspace();
  closeElsewhere();
});

describe("what the card offers of opening a session on its machine", () => {
  it("offers Open on a machine that lets others open it and is online", () => {
    expect(openOnFor(one(), CONNECTED, [machine()], NOW)).toEqual({ kind: "open", name: "Studio", device: "d-studio" });
  });

  it("offers no button, only the quiet line, for a machine closed to others", () => {
    expect(openOnFor(one(), CONNECTED, [machine({ state: "closed", choosable: false })], NOW)).toEqual({
      kind: "closed",
      name: "Studio",
      line: "Studio doesn't let other machines open it. To open it from here, turn it on there: Settings › Remote machines › Let your other machines open this one.",
    });
  });

  it("starts a sentence with The other for a machine named as this one", () => {
    const here = chordAccount.overview.machineName;
    chordAccount.overview.machineName = "Studio";
    try {
      expect(openOnFor(one(), CONNECTED, [machine({ state: "closed", choosable: false })], NOW)).toMatchObject({
        name: "the other Studio",
        line: expect.stringMatching(/^The other Studio doesn't let other machines open it\./),
      });
    } finally {
      chordAccount.overview.machineName = here;
    }
  });

  it("keeps Open on off for an asleep or offline machine, saying when it was last seen", () => {
    const at = (state: RelayMachine["state"]) => openOnFor(one(), CONNECTED, [machine({ state, choosable: false })], NOW);
    const seen = new Date(SEEN * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    expect(at("asleep")).toEqual({
      kind: "off",
      name: "Studio",
      line: `Studio is asleep, last seen ${seen}. Open on Studio comes back when it wakes.`,
    });
    expect(at("offline")).toEqual({
      kind: "off",
      name: "Studio",
      line: `Studio is offline, last seen ${seen}. Once it is on and Chord runs there, Open on Studio comes back.`,
    });
  });

  it("keeps Open on off with the relay's words where either side needs an update or the relay is off", () => {
    expect(openOnFor(one(), CONNECTED, [machine({ state: "update", choosable: false })], NOW)?.kind).toBe("off");
    expect(openOnFor(one(), CONNECTED, [machine({ state: "app_update", choosable: false })], NOW)?.kind).toBe("off");
    expect(openOnFor(one(), { state: "off" }, [], NOW)).toMatchObject({ kind: "off", line: expect.stringContaining("is off for now") });
    expect(openOnFor(one(), { state: "upgrade" }, [], NOW)).toMatchObject({ kind: "off", line: expect.stringContaining("too old") });
  });

  it("distinguishes discovery from a machine missing from the list", () => {
    expect(openOnFor(one(), { state: "starting" }, [], NOW)?.kind).toBe("looking");
    expect(openOnFor(one(), CONNECTED, [machine({ machine: null, state: "looking" })], NOW)?.kind).toBe("looking");
    expect(openOnFor(one(), CONNECTED, [], NOW)).toBeNull();
    expect(openOnFor(one(), CONNECTED, [machine({ machine: "m-other" })], NOW)).toBeNull();
    expect(openOnFor(one({ machineId: "" }), CONNECTED, [machine()], NOW)).toBeNull();
  });
});

describe("opening a session on its machine", () => {
  beforeEach(() => {
    relay.standing = CONNECTED;
    relay.machines = [machine()];
  });

  it("waits for discovery, then uses the answer for the picked machine", () => {
    relay.standing = { state: "connecting" };
    expect(actionFor(one())).toBe("wait");
    relay.standing = CONNECTED;
    relay.machines = [machine({ state: "offline", looking: true, choosable: false })];
    expect(actionFor(one())).toBe("wait");
    expect(openOnOf(one())?.kind).toBe("looking");
    relay.machines = [machine({ state: "offline", choosable: false })];
    expect(actionFor(one())).toBe("card");
    relay.machines = [machine()];
    expect(actionFor(one())).toBe("open");
    expect(actionFor(one({ machineId: "absent" }))).toBe("card");
  });

  it("keeps a run waiting for an answer on its card even when the machine is online", () => {
    continuing.runs["t-relay"] = {
      phase: "unsure", acting: null, left: null, reason: "offline", checkout: "/here",
      kept: null, whole: true, onlyForget: false, worktree: false, backOn: null,
    };
    expect(actionFor(one())).toBe("card");
  });

  it("leaves a later selection in front when history arrives", async () => {
    fake.store = { "conv-t-relay": { token: "t-relay", project: THERE } };
    fake.history = { "conv-t-relay": 100 };
    let release!: () => void;
    fake.historyGate = new Promise((resolve) => { release = resolve; });
    workspace.active = "/local";
    const opening = openOnMachine(one());
    await vi.waitFor(() => expect(fake.calls).toContain(`history ${THERE}`));
    expect(workspace.active).toBe("/local");
    sessions.active = "other";
    release();
    expect(await opening).toBeNull();
    expect(sessions.active).toBe("other");
    expect(fake.calls).not.toContain("resume conv-t-relay");
    expect(elsewhere.open).toBeNull();
  });

  it("does not put a failure over a later pick of the same session", async () => {
    fake.refuse = "disconnected";
    const opening = openOnMachine(one());
    showElsewhere("t-relay", "card");
    expect(await opening).toBeNull();
    expect(elsewhere.at?.mode).toBe("card");
    expect(openOn.failed["t-relay"]).toBeUndefined();
  });

  it("finds the session's folder in the machine's session store by its token", () => {
    sessions.tokens = { c1: { token: "t-relay", project: THERE }, c2: { token: "t-other", project: `${STUDIO}/elsewhere` } };
    expect(folderOn(STUDIO, "t-relay")).toEqual({ project: THERE, conversations: ["c1"] });
    expect(folderOn("chord://m-other", "t-relay")).toBeNull();
    expect(folderOn(STUDIO, "t-none")).toBeNull();
  });

  it("opens the machine, its project and selects the session's live row", async () => {
    fake.store = { "conv-t-relay": { token: "t-relay", project: THERE } };
    fake.running = ["t-relay"];
    showElsewhere("t-relay");
    const row = await openOnMachine(one());
    expect(fake.calls).toEqual(["open d-studio", `store ${STUDIO}/`, `store ${THERE}`, `adopt ${STUDIO}`]);
    expect(workspace.open.map((project) => project.path)).toEqual([THERE]);
    expect(row?.token).toBe("t-relay");
    expect(sessions.active).toBe(row?.key);
    expect(elsewhere.open).toBeNull();
    expect(elsewhere.at).toBeNull();
    expect(workspace.active).toBe(THERE);
  });

  it("takes up a session no other machine runs there from that machine's history", async () => {
    fake.store = { "conv-t-relay": { token: "t-relay", project: THERE } };
    fake.history = { "conv-t-relay": 100 };
    const row = await openOnMachine(one());
    expect(fake.calls.slice(-2)).toEqual([`history ${THERE}`, "resume conv-t-relay"]);
    expect(row?.token).toBe("t-relay");
    expect(sessions.active).toBe(row?.key);
  });

  it("takes up the newest of the conversations its token holds, after a /clear or a resume", async () => {
    // The ids sort the older one first.
    fake.store = {
      "a-before-clear": { token: "t-relay", project: THERE },
      "b-after-clear": { token: "t-relay", project: THERE },
    };
    fake.history = { "a-before-clear": 100, "b-after-clear": 200 };
    await openOnMachine(one());
    expect(fake.calls).toContain("resume b-after-clear");
    expect(fake.calls).not.toContain("resume a-before-clear");
  });

  it("keeps the card and says so when the machine lists the session but draws no row of it", async () => {
    fake.store = { "conv-t-relay": { token: "t-relay", project: THERE } };
    expect(await openOnMachine(one())).toBeNull();
    expect(workspace.open.map((project) => project.path)).toEqual([THERE]);
    expect(elsewhere.open).toBe("t-relay");
    expect(openOn.failed["t-relay"]).toBe("Studio's project is open here, but this session is not among its sessions.");
  });

  it("does not take up a session that machine's own window holds open, idle or running", async () => {
    fake.store = {
      "a-before-clear": { token: "t-relay", project: THERE },
      "b-after-clear": { token: "t-relay", project: THERE },
    };
    fake.history = { "a-before-clear": 100, "b-after-clear": 200 };
    // The machine's own window started it, so its start said nothing of it.
    fake.hostRuns = [{ id: "int-7", kind: "integrated", about: null, sessionId: "b-after-clear" }];
    for (const turn of ["idle", "running"] as const) {
      expect(await openOnMachine(one({ turn }))).toBeNull();
      expect(fake.calls.some((call) => call.startsWith("resume"))).toBe(false);
      expect(openOn.failed["t-relay"]).toContain("open in Studio's own window");
      expect(elsewhere.open).toBe("t-relay");
    }
  });

  it("takes up a session whose conversation that machine runs for no one", async () => {
    fake.store = { "conv-t-relay": { token: "t-relay", project: THERE } };
    fake.history = { "conv-t-relay": 100 };
    fake.hostRuns = [{ id: "int-8", kind: "integrated", about: null, sessionId: "conv-other" }];
    expect((await openOnMachine(one()))?.token).toBe("t-relay");
  });

  it("says why when the machine cannot be opened, and opens nothing", async () => {
    fake.refuse = "Studio stopped answering";
    expect(await openOnMachine(one())).toBeNull();
    expect(openOn.failed["t-relay"]).toBe("Couldn't open Studio: Studio stopped answering. Try again, or continue here.");
    expect(workspace.open).toEqual([]);
  });

  it("opens nothing for a machine it cannot open now", async () => {
    relay.machines = [machine({ state: "asleep", choosable: false })];
    expect(await openOnMachine(one())).toBeNull();
    expect(fake.calls).toEqual([]);
  });
});

describe("the fold once the machine's project is open", () => {
  const CHORD = "/u/sam/chord";
  const IDENTITY = { remote: "github.com/elva-labs/chord" };

  afterEach(() => {
    chordAccount.overview = { ...chordAccount.overview, signedIn: false, projects: [], elsewhere: [] };
  });

  function synced() {
    workspace.open = [{ path: CHORD, name: "chord", repository: CHORD, isGit: true, identity: IDENTITY }];
    chordAccount.overview = {
      ...chordAccount.overview,
      signedIn: true,
      keys: "held",
      switches: { look: true, agentsAndPreferences: true, sessions: true },
      projects: [{ id: "p-chord", identity: IDENTITY, name: "chord", sync: true, never: [] }],
      elsewhere: [one(), one({ token: "t-hosting", title: "Hosting switch copy" }), one({ token: "t-think", machineId: "m-think", machine: "ThinkPad" })],
    } as typeof chordAccount.overview;
  }
  const listed = () => elsewhereFor(CHORD).map((session) => session.token);

  it("drops the sessions shown as live rows of the opened project, and lists them again once it closes", async () => {
    synced();
    expect(listed()).toEqual(["t-relay", "t-hosting", "t-think"]);
    fake.running = ["t-relay", "t-hosting"];
    const { adoptFrom } = await import("$lib/clients.svelte");
    await adoptFrom(STUDIO);
    expect(listed()).toEqual(["t-think"]);
    closeProject(THERE);
    expect(listed()).toEqual(["t-relay", "t-hosting", "t-think"]);
  });

  it("keeps a session whose row of the opened project has stopped", async () => {
    synced();
    fake.running = ["t-relay"];
    fake.stopped = ["t-hosting"];
    const { adoptFrom } = await import("$lib/clients.svelte");
    await adoptFrom(STUDIO);
    expect(sessions.all.map((session) => session.token).sort()).toEqual(["t-hosting", "t-relay"]);
    expect(listed()).toEqual(["t-hosting", "t-think"]);
  });
});
