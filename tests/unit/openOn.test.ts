import { answerThere, questions, type Published } from "$lib/desktopQuestions.svelte";
import { asksFor, cancelled } from "$lib/secrets.svelte";
import { dockedFor } from "$lib/docked.svelte";
import { flash, resetFlash } from "$lib/flash.svelte";
import { fakeIntegrated } from "../fakeIntegrated";
import { withLoginCore } from "../fakeLogins";
import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ElsewhereSession, IntegratedEventBody, RelayMachine, RelayStanding, SessionHereRow } from "$lib/core";

const STUDIO = "chord://m-studio";
const THERE = `${STUDIO}/Users/sam/chord`;

import { adopt } from "$lib/clients.svelte";
import { stopStarted } from "$lib/conductor.svelte";
import { followReadMarks, observeHeld, refreshQuestions } from "$lib/sessionsHeld.svelte";
import type { SessionsHeldChanges } from "$lib/core";

let listingChanged: (change: import("$lib/core").MachineChanges) => void;
let heldChanged: (changes: SessionsHeldChanges) => void;
let heardRead: (event: { token: string; turn?: number | null; host?: string }) => void;

const fake = {
  answer: vi.fn(async (..._args: unknown[]) => {}),
  calls: [] as string[],
  agent: fakeIntegrated(),
  refuse: null as string | null,
  openGate: null as Promise<void> | null,
  rows: [] as SessionHereRow[],
  snapshotGate: null as Promise<void> | null,
  resumeError: null as string | null,
};

vi.mock("$lib/core", async (actual) => ({
  ...(await actual<typeof import("$lib/core")>()),
  core: () => withLoginCore({
    machineLists: async () => ({seq: 1, known:true, machines:[{...machine(),projects:[],rows:[held()]}]}),
    onMachineListsChanged: async (listener: typeof listingChanged) => { listingChanged = listener; return () => {}; },
    relayOpen: async (device: string) => {
      fake.calls.push(`open ${device}`);
      if (fake.openGate !== null) await fake.openGate;
      if (fake.refuse !== null) throw new Error(fake.refuse);
      return { host: STUDIO, version: "1.0.0" };
    },
    relayMachines: async () => ({ relay: { state: "connected" }, machines: [machine()] }),
    setWindowTitle: async () => {},
    onSessionsHeldRead: async (listener: typeof heardRead) => {
      heardRead = listener;
      return () => {};
    },
    onSessionsHeldUnread: async () => () => {},
    onSessionsHeld: async (listener: typeof heldChanged) => {
      heldChanged = listener;
      return () => {};
    },
    onRemoteState: async () => () => {},
    sessionsHeld: async (host: string) => {
      fake.calls.push(`held ${host}`);
      return { rows: fake.rows };
    },
    sessionsHeldResume: async (project: string, token: string) => {
      fake.calls.push(`resume ${project} ${token}`);
      if (fake.resumeError) throw new Error(fake.resumeError);
      return fake.agent.start({ project, agent: "claude-code", token, session: "conv-relay" }, STUDIO);
    },
    ptyReattach: async (id: string) => { fake.calls.push("attached " + id); return null; },
    resize: async () => {},
    integratedAnswer: fake.answer,
    integratedStop: async (id: string) => fake.agent.stop(id),
    runEnd: async () => { fake.calls.push("end run"); },
    integratedSnapshot: async (id: string) => {
      fake.calls.push(`snapshot ${id}`);
      if (fake.snapshotGate) await fake.snapshotGate;
      return fake.agent.snapshot(id);
    },
    integratedHistory: async (options: Parameters<typeof fake.agent.history>[0]) => fake.agent.history(options),
    projectInfo: async (path: string) => ({ path, name: path.split("/").pop(), repository: path, isGit: true }),
  }),
}));

vi.mock("$lib/sessionStore", async (actual) => ({
  ...(await actual<typeof import("$lib/sessionStore")>()),
  ensureSessionStore: async () => {},
}));

import { conversationOf, handleOf, heard, linkFor, reattach, resetIntegrated, retakeConversations } from "$lib/integrated.svelte";
import { recoverySnapshot } from "$lib/reopen.svelte";
import { chordAccount } from "$lib/chordAccount.svelte";
import { closeElsewhere, elsewhere, host, showElsewhere } from "$lib/elsewhere.svelte";
import { continuing } from "$lib/continuing.svelte";
import { actionFor, machineAway, OPEN_WAIT, openingFailed, openingSaid, openOn, openOnMachine, resetOpenOn } from "$lib/openOn.svelte";
import { openOnFor, openOnOf } from "$lib/openable";
import { machineView } from "$lib/machineView.svelte";
import { relay, resetRelay } from "$lib/relay.svelte";
import { close, closeHere, closeProject, launch, takingUpPty, reopened, reset as resetSessions, sessions } from "$lib/sessions.svelte";
import { reset as resetWorkflows } from "$lib/workflows.svelte";
import { openProject, reset as resetWorkspace, workspace } from "$lib/workspace.svelte";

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

function held(over: Partial<SessionHereRow> = {}): SessionHereRow {
  return {
    token: "t-relay", project: THERE, title: "Relay frame queue limits", harness: "claude-code",
    conversation: "conv-relay", harnessAccount: null, started: NOW, lastTurn: NOW,
    running: false, cwd: null, starter: null, run: null, model: null, mode: null, unread: false,
    terminal: false, waits: null, effort: null, profile: null, readsOnly: false, ...over,
  };
}

function running() {
  const agent = fake.agent.start({ project: THERE, agent: "claude-code", token: "t-relay", session: "conv-relay" }, STUDIO);
  fake.rows = [held({ token: "another" }), held({ run: agent.id })];
  return agent.id;
}

beforeEach(() => {
  fake.calls.length = 0;
  fake.agent = fakeIntegrated();
  fake.rows = [held()];
  fake.refuse = null;
  fake.openGate = null;
  fake.snapshotGate = null;
  fake.resumeError = null;
  continuing.moves = {};
  resetWorkflows();
  resetIntegrated();
  resetOpenOn();
  resetRelay();
  resetSessions();
  resetWorkspace();
  closeElsewhere();
});

describe("opening a session on its machine", () => {
  it("offers Open on a machine that lets others open it and is online", () => {
    expect(openOnFor(one(), CONNECTED, [machine()], NOW)).toEqual({ kind: "open", name: "Studio", device: "d-studio" });
  });

  it("says so, and how to change it, for a machine closed to others", () => {
    expect(openOnFor(one(), CONNECTED, [machine({ state: "closed", choosable: false })], NOW)).toEqual({
      kind: "closed",
      name: "Studio",
      line: "Studio is not open to your other machines.",
      tip: "To open it from here, turn it on there: Settings › Your machines › Use this machine from my others.",
    });
  });

  it("starts a sentence with The other for a machine named as this one", () => {
    const here = chordAccount.overview.machineName;
    chordAccount.overview.machineName = "Studio";
    try {
      expect(openOnFor(one(), CONNECTED, [machine({ state: "closed", choosable: false })], NOW)).toMatchObject({
        name: "the other Studio",
        line: expect.stringMatching(/^The other Studio is not open to your other machines\./),
      });
    } finally {
      chordAccount.overview.machineName = here;
    }
  });

  it("says why for an asleep or offline machine, saying when it was last seen", () => {
    const at = (state: RelayMachine["state"]) => openOnFor(one(), CONNECTED, [machine({ state, choosable: false })], NOW);
    const seen = new Date(SEEN * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    expect(at("asleep")).toEqual({
      kind: "off",
      word: "Asleep",
      name: "Studio",
      line: "Studio is asleep.",
      tip: `Last seen ${seen}`,
    });
    expect(at("offline")).toEqual({
      kind: "off",
      word: "Offline",
      name: "Studio",
      line: "Studio is offline.",
      tip: `Last seen ${seen}`,
    });
  });

  it("says why where either side needs an update or the relay is off", () => {
    expect(openOnFor(one(), CONNECTED, [machine({ state: "update", choosable: false })], NOW)?.kind).toBe("off");
    expect(openOnFor(one(), CONNECTED, [machine({ state: "app_update", choosable: false })], NOW)?.kind).toBe("off");
    expect(openOnFor(one(), { state: "off" }, [], NOW)).toMatchObject({ kind: "off", line: expect.stringContaining("cannot be opened from here for now") });
    expect(openOnFor(one(), { state: "upgrade" }, [], NOW)).toMatchObject({ kind: "off", line: expect.stringContaining("Update Chord on this machine") });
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
    expect(actionFor(one())).toBe("still");
    relay.machines = [machine()];
    expect(actionFor(one())).toBe("open");
    expect(actionFor(one({ machineId: "absent" }))).toBe("still");
  });

  it("keeps a session on its way here with its line even when the machine is online", () => {
    continuing.moves["t-relay"] = { phase: "moving", count: null, total: null, cancelling: false, late: false };
    expect(actionFor(one())).toBe("still");
    delete continuing.moves["t-relay"];
  });

  it("leaves a later selection in front when the snapshot arrives", async () => {
    const run = running();
    let release!: () => void;
    fake.snapshotGate = new Promise((resolve) => { release = resolve; });
    workspace.active = "/local";
    const opening = openOnMachine(one());
    await vi.waitFor(() => expect(fake.calls).toContain(`snapshot ${run}`));
    expect(workspace.active).toBe("/local");
    sessions.active = "other";
    release();
    expect(await opening).toBeNull();
    expect(sessions.active).toBe("other");
    expect(elsewhere.open).toBeNull();
  });

  it("keeps the original pick through discovery and ignores repeated presses", async () => {
    showElsewhere("t-relay");
    const pick = elsewhere.at;
    const opening = openOnMachine(one());
    showElsewhere("t-relay");
    expect(elsewhere.at).toBe(pick);
    expect(elsewhere.at?.mode).toBe("opening");
    closeElsewhere();
    expect(await opening).toBeNull();
    expect(fake.calls).toEqual(["open d-studio"]);
  });

  it("does not put a failure over a later pick of the same session", async () => {
    fake.refuse = "disconnected";
    const opening = openOnMachine(one());
    showElsewhere("t-relay", "still");
    expect(await opening).toBeNull();
    expect(elsewhere.at?.mode).toBe("still");
    expect(openOn.failed["t-relay"]).toBeUndefined();
  });

  it("says nothing of an opening its machine went away from, however it ended", async () => {
    for (const away of [{ standing: { state: "connecting" } as RelayStanding, machines: [machine()] },
      { standing: CONNECTED, machines: [machine({ state: "asleep", choosable: false })] }])
      for (const timedOut of [false, true]) {
        let release!: () => void;
        fake.openGate = new Promise((resolve) => { release = resolve; });
        fake.refuse = "disconnected";
        const opening = openOnMachine(one());
        Object.assign(relay, away);
        flushSync();
        Object.assign(relay, { standing: CONNECTED, machines: [machine()] });
        flushSync();
        if (timedOut) openingFailed("t-relay", "Opening the session timed out.");
        release();
        expect(await opening).toBeNull();
        expect(openOn.failed["t-relay"]).toBeUndefined();
        expect(elsewhere.at?.mode).toBe("still");
        // The next one had its machine there throughout, so it is not asked again.
        fake.openGate = null;
        expect(await openOnMachine(one())).toBeNull();
        expect(openOn.failed["t-relay"]).toBe("Couldn't open Studio: disconnected.");
      }
  });

  describe("whose machine goes away again and again", () => {
    const WHY = "Couldn't open Studio: disconnected.";
    const lost = () => openOn.lost["t-relay"];
    const looking = () => { relay.standing = { state: "connecting" }; };
    const there = () => { relay.standing = CONNECTED; };
    /** An opening that fails before the relay is seen to have dropped. */
    async function drop() {
      there();
      await openOnMachine(one());
      expect(openOn.failed["t-relay"]).toBe(WHY);
      looking();
      machineAway("t-relay");
      expect(openOn.failed["t-relay"]).toBeUndefined();
    }
    beforeEach(() => {
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
      fake.refuse = "disconnected";
    });
    afterEach(() => {
      resetOpenOn();
      vi.useRealTimers();
    });

    it("waits longer before each try, a minute at most, and says why meanwhile", async () => {
      await drop();
      expect(lost()).toMatchObject({ why: WHY, waits: false });
      for (const wait of [2, 4, 8, 16, 32, 60, 60]) {
        await drop();
        expect(lost().waits).toBe(true);
        there();
        expect(openingSaid(one())).toBe(WHY);
        vi.advanceTimersByTime(wait * 1000 - 1);
        expect(lost().waits).toBe(true);
        vi.advanceTimersByTime(1);
        expect(lost().waits).toBe(false);
        expect(openingSaid(one())).toBeNull();
      }
    });

    it("releases a missing move only when its destination lists the session", async () => {
      const { arrivalListed } = await import("$lib/openOn.svelte");
      const { machineLists } = await import("$lib/machineLists.svelte");
      const stopList = (await import("$lib/machineLists.svelte")).followMachineLists();
      chordAccount.overview.movedAway = [{ token: "t-relay", machineId: "d-studio", machine: "Studio", at: NOW, stage: "done", kept: null }];
      fake.rows = [];
      fake.refuse = null;
      try {
        for (let i = 0; i < 6; i++) await openOnMachine(one());
        expect(openingSaid(one())).toContain("past sessions");
        expect(arrivalListed(one())).toBe(false);
        expect(machineLists.machines[0].rows).toHaveLength(1);
        listingChanged({seq:2, known:true, machines:[], removed:[]});
        expect(arrivalListed(one())).toBe(false);
        listingChanged({seq:3, known:true, machines:[{...machine(), projects:[], rows:[held()], gone:[]} as never], removed:[]});
        expect(arrivalListed(one())).toBe(true);
      } finally {
        stopList();
        chordAccount.overview.movedAway = [];
      }
    });

    it("backs off a moved session after resets, also across a reconnect", async () => {
      fake.refuse = "connection reset";
      chordAccount.overview.movedAway = [
        { token: "t-relay", machineId: "d-studio", machine: "Studio", at: NOW, stage: "done", kept: null },
      ];
      try {
        await openOnMachine(one());
        expect(lost().waits).toBe(false);
        await openOnMachine(one());
        expect(lost().waits).toBe(true);
        looking();
        machineAway("t-relay");
        there();
        // A connection that keeps dropping must not open over and over.
        expect(lost().waits).toBe(true);
        vi.advanceTimersByTime(2000);
        expect(lost().waits).toBe(false);
        fake.refuse = "no such method";
        await openOnMachine(one());
        expect(lost()).toBeUndefined();
        expect(openingSaid(one())).toContain("needs Chord updated");
      } finally {
        chordAccount.overview.movedAway = [];
      }
    });

    it("counts the time its machine was away as waited", async () => {
      await drop();
      there();
      await openOnMachine(one());
      vi.advanceTimersByTime(2000);
      looking();
      machineAway("t-relay");
      expect(lost().waits).toBe(false);
    });

    it("says what failed once the machine was looked for a while", async () => {
      await drop();
      vi.advanceTimersByTime(OPEN_WAIT - 1);
      expect(openingSaid(one())).toBeNull();
      vi.advanceTimersByTime(1);
      expect(openingSaid(one())).toBe(WHY);
      // A machine known to be away has its own line.
      Object.assign(relay, { standing: CONNECTED, machines: [machine({ state: "asleep", choosable: false })] });
      expect(openingSaid(one())).toBeNull();
    });

    it("says at once that looking for the machine timed out, and goes on by itself", () => {
      looking();
      showElsewhere("t-relay");
      openingFailed("t-relay", "Opening the session timed out.", true);
      machineAway("t-relay");
      expect(openingSaid(one())).toBe("Opening the session timed out.");
      expect(openOn.failed["t-relay"]).toBeUndefined();
      expect(lost().waits).toBe(false);
    });

    it("starts over when picked by hand, opened, or left alone a while", async () => {
      await drop();
      await drop();
      expect(lost().waits).toBe(true);
      showElsewhere("t-relay");
      await drop();
      expect(lost().waits).toBe(false);
      await drop();
      expect(lost().waits).toBe(true);
      vi.advanceTimersByTime(5 * 60_000);
      await drop();
      expect(lost().waits).toBe(false);
      fake.refuse = null;
      running();
      there();
      expect(await openOnMachine(one())).not.toBeNull();
      expect(lost()).toBeUndefined();
      fake.refuse = "disconnected";
      showElsewhere("t-relay", "still");
      await drop();
      expect(lost().waits).toBe(false);
    });
  });


  describe("opening from a watched row", () => {
    async function watching(over: Partial<SessionHereRow>, body: () => Promise<void>) {
      const { followMachineLists, machineLists } = await import("$lib/machineLists.svelte");
      const stop = followMachineLists();
      try {
        await vi.waitFor(() => expect(machineLists.ready).toBe(true));
        listingChanged({ seq: 2, known: true, removed: [], machines: [{ ...machine(), state: "online", projects: [],
          rows: [held({ project: "/Users/sam/chord", ...over })] }] });
        await body();
      } finally { stop(); }
    }
    it("shows a secret ask and a settings question pending before the pick", async () => {
      const run = running();
      const pending = question("settings");
      const prompt = { id: "s1", name: "KEY", why: "deploy" };
      fake.rows = [held({ run, secretAsks: [prompt], desktopQuestions: [pending] })];
      try {
        await watching({ run: run.split("#")[1] }, async () => {
          const row = (await openOnMachine(one()))!;
          await vi.waitFor(() => expect(questions(row)).toEqual([pending]));
          expect(asksFor(row.token)).toHaveLength(1);
        });
      } finally {
        cancelled(prompt.id);
      }
    });

    it("restores a cancelled pick’s draft when the project adopts its run", async () => {
      const { adopt, resetClients } = await import("$lib/clients.svelte");
      const run = running();
      let release!: () => void;
      fake.openGate = new Promise(r => { release = r; });
      await watching({ run: run.split("#")[1] }, async () => {
        const first = openOnMachine(one());
        openOn.composer!.messages.push("Do not lose me");
        closeElsewhere();
        release();
        await first;
        await openProject(THERE, "background");
        resetClients(null, true);
        const how = adopt({ id: run, kind: "integrated", sessionId: "conv-relay", startedBy: { client: "studio", label: "Studio" },
          about: { project: THERE, agent: "claude-code", token: "t-relay", kind: "integrated" } });
        expect(how).toBe("adopted");
        await vi.waitFor(() => expect(sessions.all.some(s => s.token === "t-relay" && handleOf(s.key) === run)).toBe(true));
        const row = sessions.all.find(s => s.token === "t-relay")!;
        const { openingDrafts } = await import("$lib/openOn.svelte");
        expect(openingDrafts()).toEqual([]);
        expect(linkFor(row.key).draft).toBe("Do not lose me");
      });
    });

    for (const pending of [true, false]) {
      const when = pending ? "during history loading" : "after history loading";

      function holdHistory() {
        let release!: () => void;
        const wait = new Promise<void>(resolve => { release = resolve; });
        fake.agent.history = async () => {
          if (pending) await wait;
          return { items: [{ at: 1, event: {
            type: "message", message: "m0", text: "Old", images: [], state: "taken", error: null,
          } }], cut: false };
        };
        return release;
      }

      for (const type of ["questionAsked", "permissionAsked"] as const) {
        it(`delivers ${type} and preceding events immediately ${when}`, async () => {
          const { questionsAMessageAnswers } = await import("$lib/integrated.svelte");
          const run = running();
          const release = holdHistory();
          await watching({ run: run.split("#")[1] }, async () => {
            const row = (await openOnMachine(one()))!;
            const link = linkFor(row.key);
            const thread = link.conversation;
            if (!pending) await vi.waitFor(() => expect(thread.earlier).toBe("read"));
            heard({ id: run, type: "turnStarted", messages: [] });
            heard({ id: run, type: "text", block: "b", text: "Before", parent: null, done: false });
            const request = { id: run, request: "q1", parent: null, call: null };
            if (type === "questionAsked") heard({ ...request, type, questions: [{
              question: "Drop the table?", header: "Drop", options: [], multiple: false, other: true, secret: false,
            }] });
            else heard({ ...request, type, tool: "server", page: "https://example.org", input: {}, truncated: false,
              path: null, description: null, readsOnly: false, choices: [] });
            expect(questionsAMessageAnswers(link)).toEqual(["q1"]);
            const text = () => thread.entries.flatMap(e => e.kind === "agent" ? e.parts : []).filter(p => p.kind === "text");
            expect(text()).toMatchObject([{ text: "Before" }]);
            release();
            await vi.waitFor(() => expect(thread.earlier).toBe("read"));
            expect(text()).toMatchObject([{ text: "Before" }]);
            expect(questionsAMessageAnswers(link)).toEqual(["q1"]);
          });
        });
      }

      if (pending) {
        const prompts: IntegratedEventBody[] = [
          { type: "error", kind: "notLoggedIn", message: "Sign in first" },
          { type: "mcpSignIn", server: "tools", state: "needed" },
          { type: "state", state: "asking" },
          { type: "turnEnded", outcome: "done", error: null, usage: null, durationMs: null, totalCostUsd: null,
            needsUser: { id: 1, line: "Continue?" } },
          { type: "permissionAsked", request: "nested", parent: "unread", call: "tool", tool: "Bash",
            input: {}, truncated: false, path: null, description: null, readsOnly: false, choices: [] },
        ];
        for (const prompt of prompts) {
          it(`releases buffered output when ${prompt.type} needs attention`, async () => {
            const run = running();
            const release = holdHistory();
            await watching({ run: run.split("#")[1] }, async () => {
              const row = (await openOnMachine(one()))!;
              const thread = conversationOf(row.key);
              const text = () => thread.entries.flatMap(e => e.kind === "agent" ? e.parts : []).filter(p => p.kind === "text");
              heard({ id: run, type: "turnStarted", messages: [] });
              heard({ id: run, type: "text", block: "b", text: "Before", parent: null, done: false });
              expect(text()).toEqual([]);
              heard({ id: run, ...prompt });
              expect(text()).toMatchObject([{ text: "Before" }]);
              if (prompt.type === "permissionAsked") expect(thread.open).toMatchObject([{ request: "nested" }]);
              release();
              await vi.waitFor(() => expect(thread.earlier).toBe("read"));
              expect(text()).toMatchObject([{ text: "Before" }]);
            });
          });
        }
      }

      it(`keeps a precautionary read-only start separate from the picked agent ${when}`, async () => {
        const run = running();
        const release = holdHistory();
        const snapshot = fake.agent.snapshot.bind(fake.agent);
        const ready = snapshot(run).ready!;
        fake.agent.snapshot = id => {
          const s = snapshot(id);
          return { ...s, ready: null, precaution: true, settings: { ...s.settings, readsOnly: true } };
        };
        await watching({ run: run.split("#")[1] }, async () => {
          const row = (await openOnMachine(one()))!;
          const { pickAgent, agentOfRow } = await import("$lib/sessionAgents.svelte");
          const thread = conversationOf(row.key);
          if (!pending) await vi.waitFor(() => expect(thread.earlier).toBe("read"));
          pickAgent(row.key, row.id, { key: "x", title: "X", readsOnly: false, text: "t" });
          heard({ id: run, ...ready });
          heard({ id: run, type: "readsOnly", on: true });
          expect(thread.readsOnly).toBe(true);
          release();
          await vi.waitFor(() => expect(thread.earlier).toBe("read"));
          expect(thread.precaution).toBe(true);
          expect(agentOfRow(row.key, row.id)?.readsOnly).toBe(false);
        });
      });
    }

    async function restoredRow() {
      await openProject(THERE, "background");
      return reopened(THERE, "conv-relay", "claude-code", null, null, null, "integrated", null, true, "t-relay");
    }

    function expectRecorded(run: string, following: boolean) {
      const [saved] = JSON.parse(recoverySnapshot()).open;
      expect(saved.handle).toBe(run);
      expect(saved.following ?? false).toBe(following);
    }

    for (const following of [false, true]) {
      it.each(["list", "retry"])(
        `keeps ownership when the %s takes up a restored run first (following ${following})`,
        async first => {
          const stop = await followReadMarks();
          try {
            const run = running();
            const row = await restoredRow();
            row.following = following;
            vi.spyOn(fake.agent, "snapshot").mockImplementationOnce(() => { throw new Error("disconnected"); });
            expect(await reattach(row.key, run)).toBe("failed");
            expectRecorded(run, following);
            if (first === "retry") retakeConversations(STUDIO);
            heldChanged({ host: STUDIO, rows: [held({ run })], gone: [] });
            await vi.waitFor(() => expect(handleOf(row.key)).toBe(run));
            expect(row.following).toBe(following);
            expectRecorded(run, following);
          } finally { stop(); }
        },
      );
    }

    it("records the replacement as followed when the machine goes away before its snapshot", async () => {
      const row = await restoredRow();
      const run = running();
      vi.spyOn(fake.agent, "snapshot").mockImplementation(() => { throw new Error("disconnected"); });
      expect(await reattach(row.key, run)).toBe("failed");
      expectRecorded(run, false);
      const next = running();
      expect(await reattach(row.key, next, true, { following: true })).toBe("failed");
      expectRecorded(next, true);
    });

    it.each([false, true])("recognizes only our own run after closing here and restarting (replacement %s)", async replacement => {
      const run = running();
      const row = await restoredRow();
      expect(await reattach(row.key, run)).toBe("up");
      closeHere(row.key);
      resetIntegrated();
      const next = replacement ? running() : run;
      if (replacement) expect(next).not.toBe(run);
      await openOnMachine(one());
      const picked = sessions.all.find(s => s.token === "t-relay")!;
      expect(handleOf(picked.key)).toBe(next);
      expect(picked.following).toBe(replacement);
      expectRecorded(next, replacement);
    });

    it("keeps words written before another session was picked", async () => {
      const run = running();
      let release!: () => void;
      fake.snapshotGate = new Promise(r => { release = r; });
      await watching({ run: run.split("#")[1] }, async () => {
        const first = openOnMachine(one());
        await vi.waitFor(() => expect(fake.calls).toContain(`snapshot ${run}`));
        openOn.composer!.messages.push("Do not lose me");
        closeElsewhere();
        fake.refuse = "gone";
        const second = openOnMachine(one({ token: "other" }));
        release();
        await Promise.all([first, second]);
        const row = sessions.all.find(s => s.token === "t-relay");
        expect(row && handleOf(row.key)).toBe(run);
        expect(linkFor(row!.key).draft).toBe("Do not lose me");
      });
    });

    it("returns words to the attached row when the host withdraws it during opening", async () => {
      const stop = await followReadMarks();
      const run = running();
      let release!: () => void;
      fake.snapshotGate = new Promise(resolve => { release = resolve; });
      try {
        await watching({ run: run.split("#")[1] }, async () => {
          const opening = openOnMachine(one());
          await vi.waitFor(() => expect(fake.calls).toContain(`snapshot ${run}`));
          openOn.composer!.messages.push("First");
          openOn.composer!.draft = "Next";
          heldChanged({ host: STUDIO, rows: [], gone: ["t-relay"] });
          release();
          expect(await opening).toBeNull();
          expect(openOn.failed["t-relay"]).toContain("changed while opening");
          expect(linkFor(sessions.all[0].key)).toMatchObject({ draft: "First\n\nNext", opening: null });
        });
      } finally {
        release();
        stop();
      }
    });

    it.each(["before", "after"])("joins a tool and its child once when history arrives %s the deadline", async when => {
      const run = running();
      fake.agent.startTurn(run);
      let give!: () => void;
      fake.agent.history = () => new Promise(resolve => {
        give = () => resolve({ items: [
          { at: 1, event: { type: "turnStarted", messages: [] } },
          { at: 2, event: { type: "toolStarted", call: "c1", parent: null, name: "Task", kind: "agent" } },
        ], cut: false });
      });
      await watching({ run: run.split("#")[1] }, async () => {
        vi.useFakeTimers();
        try {
          const row = (await openOnMachine(one()))!;
          const thread = conversationOf(row.key);
          await vi.advanceTimersByTimeAsync(0);
          heard({ id: run, type: "text", parent: "c1", block: "child", text: "Nested", done: true });
          heard({ id: run, type: "toolFinished", call: "c1", parent: null, error: false, output: "ok", truncated: false, changes: [] });
          heard({ id: run, type: "text", parent: null, block: "main", text: "Main", done: false });
          const parts = () => thread.entries.flatMap(e => e.kind === "agent" ? e.parts : []);
          expect(parts()).toHaveLength(0);
          if (when === "after") {
            await vi.advanceTimersByTimeAsync(5000);
            expect(parts()).toMatchObject([{ text: "Main" }]);
          }
          give();
          await vi.advanceTimersByTimeAsync(5000);
          expect(thread.earlier).toBe("read");
          expect(parts()).toMatchObject([
            { kind: "tool", done: true, result: "ok", parts: [{ text: "Nested" }] },
            { text: "Main" },
          ]);
        } finally {
          vi.useRealTimers();
        }
      });
    });

    it("opens when the watched run just ended", async () => {
      await watching({ run: "i-gone" }, async () => {
        fake.rows = [held()];
        const row = await openOnMachine(one());
        expect(openOn.failed["t-relay"]).toBeUndefined();
        expect(row).not.toBeNull();
        expect(fake.calls.filter(call => call === `held ${STUDIO}`)).toHaveLength(1);
        expect(fake.calls.filter(call => call.startsWith("resume "))).toHaveLength(1);
      });
    });
    it("a window reload keeps waiting messages as it keeps a draft", async () => {
      const { recoverySnapshot } = await import("$lib/reopen.svelte");
      const run = running();
      const row = (await openOnMachine(one()))!;
      linkFor(row.key).draft = "typed";
      expect(recoverySnapshot()).toContain("typed");
      linkFor(row.key).opening = { handle: run, messages: ["queued words"], busy: false };
      expect(JSON.parse(recoverySnapshot()).drafts).toMatchObject([
        ["t-relay", { draft: "queued words\n\ntyped" }],
      ]);
    });

    it("recovers both abandoned and current openings as drafts only", async () => {
      const { recoverySnapshot } = await import("$lib/reopen.svelte");
      const { recoverOpeningDrafts } = await import("$lib/openOn.svelte");
      await watching({}, async () => {
        fake.refuse = "gone";
        const refused = openOnMachine(one());
        openOn.composer!.messages.push("Abandoned");
        await refused;
        openOn.composer = { device: "another", token: "other", messages: ["Waiting"], draft: "Typed" };
        const saved = JSON.parse(recoverySnapshot());
        expect(saved.opening.map(([, text]: string[]) => text)).toEqual(["Abandoned", "Waiting\n\nTyped"]);
        resetOpenOn();
        recoverOpeningDrafts(saved.opening);
        fake.refuse = null;
        const row = (await openOnMachine(one()))!;
        expect(linkFor(row.key)).toMatchObject({ draft: "Abandoned", opening: null });
      });
    });
  });

  it("uses the watched run and keeps the project out of the way until its snapshot", async () => {
    const { followMachineLists, machineLists } = await import("$lib/machineLists.svelte");
    const stop = followMachineLists();
    const run = running();
    let release!: () => void;
    fake.snapshotGate = new Promise(resolve => { release = resolve; });
    try {
      await vi.waitFor(() => expect(machineLists.ready).toBe(true));
      listingChanged({
        seq: 2, known: true, removed: [],
        machines: [{ ...machine(), state: "online", projects: [], rows: [
          held({ run: run.split("#")[1], project: "/Users/sam/chord", cwd: "/Users/sam/chord/sub" }),
        ] }],
      });
      const opening = openOnMachine(one());
      await vi.waitFor(() => expect(fake.calls).toContain(`snapshot ${run}`));
      expect(workspace.open).toHaveLength(0);
      expect(fake.calls).toEqual(["open d-studio", `snapshot ${run}`]);
      release();
      const row = await opening;
      expect(row?.startIn).toBe(THERE + "/sub");
      expect(workspace.active).toBe(THERE);
    } finally {
      release();
      stop();
    }
  });

  it.each(["idle", "running"] as const)("follows the host window's %s run by token without starting again", async (turn) => {
    const run = running();
    if (turn === "running") fake.agent.startTurn(run);
    const row = await openOnMachine(one({ turn }));
    expect(fake.calls).toEqual(["open d-studio", `held ${STUDIO}`, `snapshot ${run}`]);
    expect(row).toMatchObject({ token: "t-relay", id: "conv-relay", kind: "integrated", status: "running" });
    expect(handleOf(row!.key)).toBe(run);
    expect(sessions.active).toBe(row!.key);
    expect(elsewhere.at).toBeNull();
    expect(workspace.active).toBe(THERE);
  });

  it.each(["row", "project"])("stops a local session resumed by another device on %s close", async (what) => {
    const project = "/here";
    await openProject(project);
    const row = reopened(project, "conv-relay", "claude-code", null, null, null, "integrated", null, true, "t-relay");
    const { id } = fake.agent.start({ project, agent: row.agent, token: row.token, session: row.id! });
    expect(adopt({
      id, kind: "integrated", sessionId: row.id, startedBy: { client: "phone", label: "Phone" },
      about: { project, token: row.token, kind: "integrated", agent: row.agent },
    })).toBe("adopted");
    await vi.waitFor(() => expect(handleOf(row.key)).toBe(id));
    if (what === "row") close(row.key);
    else closeProject(project);
    expect(fake.agent.calls).toContainEqual({ method: "stop", id });
    await vi.waitFor(() => expect(fake.calls).toContain("end run"));
  });

  it("the agent's stop ends even a followed remote session", async () => {
    const id = running();
    const row = (await openOnMachine(one()))!;
    await stopStarted(row.key);
    expect(fake.agent.calls).toContainEqual({ method: "stop", id });
  });

  it("a failed held restart leaves this window in charge of the original run", async () => {
    const stop = await followReadMarks();
    const row = (await openOnMachine(one()))!;
    const id = handleOf(row.key);
    const other = `${STUDIO}#int-99`;
    heldChanged({ host: STUDIO, rows: [held({ run: other })], gone: [] });
    await vi.waitFor(() => expect(handleOf(row.key)).toBe(id));
    expect(fake.calls).toContain(`snapshot ${other}`);
    close(row.key);
    expect(fake.agent.calls).toContainEqual({ method: "stop", id });
    stop();
  });

  it("closing the project detaches from a turn started on the host", async () => {
    const run = running();
    fake.agent.startTurn(run);
    await openOnMachine(one());
    closeProject(THERE);
    await Promise.resolve();
    expect(fake.agent.calls.filter(c => c.method === "stop")).toEqual([]);
    expect(fake.calls).not.toContain("end run");
    expect(fake.agent.snapshot(run).turn).toBe(true);
  });

  it("shares the attachment already underway for the same project and run", async () => {
    const run = running();
    const row = reopened(THERE, "conv-relay", "claude-code", null, null, null, "integrated", null, true, "t-relay");
    let release!: () => void;
    fake.snapshotGate = new Promise((resolve) => { release = resolve; });
    const first = reattach(row.key, run);
    const again = reattach(row.key, run);
    release();
    expect(await Promise.all([first, again])).toEqual(["up", "up"]);
    expect((await openOnMachine(one()))?.key).toBe(row.key);
    expect(fake.calls.filter(call => call.startsWith("snapshot"))).toEqual([`snapshot ${run}`]);
    expect(sessions.all).toHaveLength(1);
  });

  it("asks the host to resume by token only for a held conversation without a run", async () => {
    const row = await openOnMachine(one());
    expect(fake.calls).toEqual(["open d-studio", `held ${STUDIO}`, `resume ${THERE} t-relay`, `snapshot ${STUDIO}#int-1`]);
    expect(handleOf(row!.key)).toBe(`${STUDIO}#int-1`);
    expect(sessions.active).toBe(row!.key);
  });

  it("reads the live thread again when the row here saw an earlier run end", async () => {
    const first = running();
    const row = (await openOnMachine(one()))!;
    const stop = fake.agent.subscribe(heard);
    fake.agent.end(first, true);
    stop();
    await vi.waitFor(() => expect(conversationOf(row.key).ended).not.toBeNull());
    const next = running();
    fake.agent.startTurn(next);
    expect((await openOnMachine(one()))?.key).toBe(row.key);
    expect(handleOf(row.key)).toBe(next);
    expect(conversationOf(row.key).ended).toBeNull();
    expect(sessions.all).toHaveLength(1);
  });

  it("follows a host window restart announced only through held sessions", async () => {
    const stop = await followReadMarks();
    const first = running();
    const row = (await openOnMachine(one()))!;
    const off = fake.agent.subscribe(heard);
    fake.agent.end(first, true);
    const next = running();
    heldChanged({ host: STUDIO, rows: [held({ run: next })], gone: [] });
    await vi.waitFor(() => expect(handleOf(row.key)).toBe(next));
    expect(row.status).toBe("running");
    off();
    stop();
  });

  it("moves an existing row to its new conversation after /clear", async () => {
    const before = reopened(THERE, "before-clear", "claude-code", null, null, null, "integrated", null, true, "t-relay");
    before.status = "exited";
    const run = running();
    const row = await openOnMachine(one());
    expect(row?.key).toBe(before.key);
    expect(row?.id).toBe("conv-relay");
    expect(handleOf(before.key)).toBe(run);
    expect(sessions.all).toHaveLength(1);
  });

  describe("with a row opened by hand before the session's own", () => {
    const two = () => {
      const row = (id: string, byHand: boolean) => {
        const made = reopened(THERE, id, "claude-code", null, null, null, "integrated", null, true, "t-relay");
        made.status = "exited";
        made.detached = byHand;
        return made;
      };
      return { hand: row("conv-hand", true), own: row("conv-own", false) };
    };

    it("opens the session's own row, brought on to the conversation it has", async () => {
      const { hand, own } = two();
      const run = running();
      expect((await openOnMachine(one()))?.key).toBe(own.key);
      expect(handleOf(own.key)).toBe(run);
      expect(own.id).toBe("conv-relay");
      expect(hand).toMatchObject({ id: "conv-hand", status: "exited" });
      expect(sessions.all).toHaveLength(2);
    });

    it("has the row a run was started from follow it, and leaves the other", async () => {
      const stop = await followReadMarks();
      const { hand, own } = two();
      const run = running();
      heldChanged({ host: STUDIO, rows: [held({ run, briefingFrom: "conv-hand", detached: true })], gone: [] });
      await vi.waitFor(() => expect(handleOf(hand.key)).toBe(run));
      expect(hand.id).toBe("conv-relay");
      expect(own).toMatchObject({ id: "conv-own", status: "exited" });
      stop();
    });

    it("has the session's own row follow a run that went on from it", async () => {
      const stop = await followReadMarks();
      const { hand, own } = two();
      const run = running();
      heldChanged({ host: STUDIO, rows: [held({ run, briefingFrom: "conv-own" })], gone: [] });
      await vi.waitFor(() => expect(handleOf(own.key)).toBe(run));
      expect(hand).toMatchObject({ id: "conv-hand", status: "exited" });
      stop();
    });

    it("marks read the session's own where only its token is said", async () => {
      const stop = await followReadMarks();
      const { hand, own } = two();
      hand.unread = own.unread = true;
      heardRead({ token: "t-relay", host: STUDIO });
      expect([hand.unread, own.unread]).toEqual([true, false]);
      stop();
    });
  });

  it.each(["dormant", "exited", "failed"] as const)("takes up a held terminal on its %s row by project and token", async (status) => {
    const run = STUDIO + "#pty-8";
    const row = reopened(THERE, "conv-relay", "claude-code", null, null, null, "terminal", null, true, "t-relay");
    row.status = status;
    fake.rows = [held({ terminal: true, run })];
    const opening = openOnMachine(one());
    await vi.waitFor(() => expect(sessions.all.some(s => takingUpPty(s.key) === run)).toBe(true));
    const pending = sessions.all.find(s => takingUpPty(s.key) === run)!;
    await launch(pending.key, 80, 24, () => {});
    expect((await opening)?.key).toBe(row.key);
    expect(sessions.all).toHaveLength(1);
    expect(row.ptyId).toBe(run);
  });

  it("never resumes a stopped terminal as an integrated conversation", async () => {
    fake.rows = [held({ terminal: true })];
    expect(await openOnMachine(one())).toBeNull();
    expect(openOn.failed["t-relay"]).toContain("terminal session");
    expect(fake.calls).toEqual(["open d-studio", `held ${STUDIO}`]);
    expect(elsewhere.at?.mode).toBe("still");
  });

  it("waits for the host's start to appear and follows it without resuming twice", async () => {
    const stop = await followReadMarks();
    fake.resumeError = "the session t-relay runs already";
    const opening = openOnMachine(one());
    await vi.waitFor(() => expect(fake.calls).toContain(`resume ${THERE} t-relay`));
    expect(elsewhere.at?.mode).toBe("opening");
    const run = running();
    heldChanged({ host: STUDIO, rows: fake.rows, gone: [] });
    const row = await opening;
    expect(handleOf(row!.key)).toBe(run);
    expect(row?.following).toBe(true);
    expect(fake.calls.filter(c => c.startsWith("resume"))).toHaveLength(1);
    stop();
  });

  it("leaves a refused resume on the card without starting a second run", async () => {
    fake.resumeError = "account unavailable";
    expect(await openOnMachine(one())).toBeNull();
    expect(openOn.failed["t-relay"]).toContain("account unavailable");
    expect(elsewhere.at?.mode).toBe("still");
    expect(sessions.all).toEqual([]);
  });

  const question = (kind: Published["kind"]): Published => ({
    call: "call", session: "t-relay", request: "conduct-1", mark: "unique", kind,
    title: "Claude wants to start a session", caller: "Claude", fact: "In /project.", prompt: "Check changes",
    project: "/project", from: "/project", account: null, harness: null, line: "", worktree: false,
    choices: [{ choice: "allow", label: "Allow once", remembers: null, message: false }],
  });

  it.each(["start", "round", "gate", "trust", "settings"] as const)("binds the remote %s card to one showing", async kind => {
    fake.answer.mockClear();
    const run = running();
    const q = question(kind);
    fake.rows[1].conduct = [q];
    const stop = await followReadMarks();
    const row = (await openOnMachine(one()))!;
    expect(questions(row)).toEqual([q]);
    if (kind !== "settings") expect(dockedFor(row.key)).toMatchObject([{ kind: "conduct", id: q.mark }]);
    await answerThere(row, q, "deny");
    expect(fake.answer).not.toHaveBeenCalled();
    resetFlash();
    await answerThere(row, q, "allow");
    expect(fake.answer).toHaveBeenCalledWith(run, q.request, "allow", undefined, q.mark);
    heldChanged({ host: STUDIO, rows: [held({ run, conduct: [{ ...q, mark: "new" }] })], gone: [] });
    await answerThere(row, q, "allow");
    expect(fake.answer).toHaveBeenCalledTimes(1);
    expect(flash.text).toContain("already");
    expect(questions(row)[0].mark).toBe("new");
    heldChanged({ host: STUDIO, rows: [held({ run })], gone: [] });
    expect(questions(row)).toEqual([]);
    resetFlash();
    stop();
  });

  it("restores only a remote secret prompt and removes it when answered elsewhere", async () => {
    const run = running();
    const prompt = { id: "request-only", name: "ACCESS_KEY", why: "Read a report" };
    fake.rows[1].secretAsks = [prompt];
    const stop = await followReadMarks();
    try {
      const row = (await openOnMachine(one()))!;
      expect(asksFor(row.token).map(ask => ask.request)).toEqual([{ ...prompt, session: row.token, cwd: THERE }]);
      expect(dockedFor(row.key)).toMatchObject([{ kind: "secret" }]);
      heldChanged({ host: STUDIO, rows: [held({ run })], gone: [] });
      expect(asksFor(row.token)).toEqual([]);
    } finally {
      cancelled(prompt.id);
      stop();
    }
  });

  it("uses a withdrawal during project opening instead of the earlier snapshot", async () => {
    const stop = await followReadMarks();
    const watch = observeHeld(STUDIO, "t-relay");
    heldChanged({ host: STUDIO, rows: [], gone: ["t-relay"] });
    expect(watch.read(held())).toBeNull();
    watch.stop();
    stop();
  });

  it("waits for the trust card and clears it on a fresh empty snapshot", async () => {
    const stop = await followReadMarks();
    fake.rows = [held({ needsTrust: true, startError: "Trust required" })];
    const row = (await openOnMachine(one()))!;
    expect(row.status).toBe("failed");
    expect(fake.calls.some(call => call.startsWith("resume"))).toBe(false);
    const q = question("folder");
    q.card = { folder: (await import("$lib/trust")).trustPlace("/folder") };
    heldChanged({ host: STUDIO, rows: [{ ...fake.rows[0], desktopQuestions: [q] }], gone: [] });
    expect(questions(row)).toEqual([q]);
    fake.rows = [];
    refreshQuestions(row);
    await vi.waitFor(() => expect(sessions.all).not.toContain(row));
    stop();
  });

  it("opens a folder gate without resuming until the host takes the answer", async () => {
    fake.answer.mockClear();
    const q = question("folder");
    q.card = { folder: (await import("$lib/trust")).trustPlace("/folder") };
    fake.rows = [held({ needsTrust: true, startError: "Not trusted", desktopQuestions: [q] })];
    const row = (await openOnMachine(one()))!;
    expect(row.status).toBe("failed");
    expect(fake.calls.some(call => call.startsWith("resume"))).toBe(false);
    await answerThere(row, q, "allow");
    expect(fake.answer).toHaveBeenCalledWith(STUDIO + "#folder-" + q.request, q.request, "allow", undefined, q.mark);
  });

  it("retries a failed conversation on its own machine", async () => {
    fake.rows[0].startError = "Agent missing";
    expect(await openOnMachine(one())).not.toBeNull();
    expect(fake.calls).toContain(`resume ${THERE} t-relay`);
  });

  it("reports the host start failure without a conversation", async () => {
    fake.rows[0].conversation = null;
    fake.rows[0].startError = "Agent missing";
    expect(await openOnMachine(one())).toBeNull();
    expect(openOn.failed["t-relay"]).toContain("Agent missing");
    expect(fake.calls.some(call => call.startsWith("resume"))).toBe(false);
  });

  it("never resumes an unlisted session from history", async () => {
    fake.rows = [];
    expect(await openOnMachine(one())).toBeNull();
    expect(openOn.failed["t-relay"]).toContain("no longer lists");
    expect(fake.calls).toEqual(["open d-studio", `held ${STUDIO}`]);
  });

  it("rejects a snapshot from another conversation and leaves no row to wake", async () => {
    running();
    fake.rows[1].conversation = "old";
    expect(await openOnMachine(one())).toBeNull();
    expect(elsewhere.at?.mode).toBe("still");
    expect(sessions.all).toEqual([]);
  });

  it("says why when the machine cannot be opened, and opens nothing", async () => {
    fake.refuse = "Studio stopped answering";
    expect(await openOnMachine(one())).toBeNull();
    expect(openOn.failed["t-relay"]).toBe("Couldn't open Studio: Studio stopped answering.");
    expect(workspace.open).toEqual([]);
  });

  it("opens nothing for a machine it cannot open now", async () => {
    relay.machines = [machine({ state: "asleep", choosable: false })];
    expect(await openOnMachine(one())).toBeNull();
    expect(fake.calls).toEqual([]);
  });
});

it("shows the moved run until its machine lists it, only while it belongs there", async () => {
  relay.standing = CONNECTED;
  const run = running();
  relay.machines = [machine()];
  const move = { token: "t-relay", machineId: "d-studio", machine: "Studio", at: NOW, stage: "done" as const, kept: null };
  chordAccount.overview.movedAway = [move];
  try {
    expect(await openOnMachine(one())).not.toBeNull();
    expect(machineView.machines[0]?.rows).toMatchObject([{ token: move.token, run }]);
    chordAccount.overview.movedAway = [{ ...move, machineId: "third" }];
    expect(machineView.machines).toEqual([]);
  } finally {
    chordAccount.overview.movedAway = [];
  }
});
