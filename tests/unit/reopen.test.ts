import { chordAccount } from "$lib/chordAccount.svelte";
import { takeStoredContinuations, takeListedTranscripts } from "$lib/goingOn.svelte";
import { withLoginCore } from "../fakeLogins";
import { flushSync } from "svelte";
import type { HarnessId, SpawnOptions } from "$lib/core";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { conductor, PUT_AWAY_AFTER, resetConductor, startedFor, unheard, watchStops } from "$lib/conductor.svelte";
import { childrenOf } from "$lib/orchestrator.svelte";
import { pluginStarted, pluginStartOf, resetPluginStarts } from "$lib/pluginStarts.svelte";
import { keepFork, resetForkStore, startedForks, takeStoredForks } from "$lib/forkStore.svelte";
import { recoveryImages, recoverySnapshot, restoreDesktop, appEnding, decided, newerVersion, reopen, settleWhen } from "$lib/reopen.svelte";
import { startup } from "$lib/startup.svelte";
import { trustPlace } from "$lib/trust";
import { agentOfRow, resetSessionAgents, startAs, startAtOwnEffort } from "$lib/sessionAgents.svelte";
import { resume, trust, linkFor, conversationOf, resetIntegrated } from "$lib/integrated.svelte";
import { relay, resetRelay } from "$lib/relay.svelte";
import { GO_ON, resetCutTurns } from "$lib/cutTurn.svelte";
import { resetReconnect, updateNote } from "$lib/reconnect.svelte";
import {
  activeSession,
  byKey,
  close,
  create,
  ended,
  everyPast,
  exact,
  markUnread,
  rememberStart,
  forProject,
  identified,
  isLive,
  reset as resetSessions,
  select,
  sessions,
  sessionModelName,
  launch,
  loadRemembered,
  retakeTerminals,
  started,
  statusLabel,
  statusMessage,
  startHere,
  wake,
} from "$lib/sessions.svelte";
import {
  reset as resetWorkspace,
  restore,
  retryProjects,
  workspace,
} from "$lib/workspace.svelte";
import {
  create as createShell,
  launch as launchShell,
  reset as resetShells,
  retakeShells,
  started as shellStarted,
  statusMessage as shellStatusMessage,
  terminals,
} from "$lib/terminals.svelte";
import { adoptWorkflows, defaultWorkflow, reset as resetWorkflows } from "$lib/workflows.svelte";
import { resetSwitches, switches } from "$lib/switches.svelte";
import { dropWaiting, resetTerminalWork, waitingFor } from "$lib/terminalWork.svelte";

/** The answer a host gives for a project on it, held until released. */
const host = vi.hoisted(() => ({
  release: (_ok: boolean | null) => {},
}));

/** What the core answers when a row asks for the integrated session under
    its handle: by default it runs none, as after a restart. */
const snapshots = vi.hoisted(() => ({
  answer: (): Promise<never> => Promise.reject(new Error("no such session")),
}));

/** The version the core says the app is, its run, and the run that last
    ended for an update. */
const app = vi.hoisted(() => ({ version: "0.9.4", run: "run-1", updateRun: null as string | null }));

/** What the core answers when asked which conversation a session has now. */
const settling = vi.hoisted(() => ({
  asked: [] as { session: string; byHand: boolean }[],
  answer: (): Promise<unknown> => Promise.reject(new Error("no such method: settle_row")),
}));

const installed = vi.hoisted(() => ({ read: vi.fn(), write: vi.fn() }));
const spawned: SpawnOptions[] = [];
/** The ptys on other machines taken up again, and the ones a machine no
    longer runs. */
const takenUp = vi.hoisted(() => ({
  conflict: null as string | null,
  /** Whether the core is one that does not know of `mostMode`. */
  older: false,
  ids: [] as string[],
  killed: [] as string[],
  detached: [] as string[],
  written: [] as [string, string][],
  gone: new Set<string>(),
  away: new Set<string>(),
  ended: new Map<string, { code: number | null; clean: boolean }>(),
}));

const attempt = vi.hoisted(() => vi.fn(async (_options: unknown) => { throw new Error("Offline"); }));

vi.mock("$lib/core", async (actual) => ({
  ...(await actual<typeof import("$lib/core")>()),
  core: () => withLoginCore({
    closeIdleChild: async () => true,
    sessionStoreGet: installed.read,
    sessionStoreUpdate: installed.write,
    spawn: async (options: SpawnOptions) => {
      spawned.push(options);
      if (takenUp.conflict) throw new Error("session already running: " + takenUp.conflict);
      return {
        ptyId: `pty-${spawned.length + 10}`, sessionId: options.session ?? null,
        ...(takenUp.older || options.mostMode === undefined ? {} : { mostMode: options.mostMode }),
      };
    },
    write: async (id: string, text: string) => { takenUp.written.push([id, text]); },
    ptyDetach: async (id: string) => { takenUp.detached.push(id); },
    kill: async (id: string) => { takenUp.killed.push(id); },
    resize: async () => {},
    ptyReattach: async (id: string) => {
      if (takenUp.gone.has(id)) throw new Error("no such session");
      if (takenUp.away.has(id)) throw new Error("Reconnecting to lab.");
      takenUp.ids.push(id);
      return takenUp.ended.get(id) ?? null;
    },
    setWindowTitle: async () => {},
    settleRow: (_agent: string, _project: string, session: string, byHand: boolean) => {
      settling.asked.push({ session, byHand });
      return settling.answer();
    },
    integratedTrust: async () => {},
    integratedStart: attempt,
    integratedSnapshot: () => snapshots.answer(),
    projectInfo: async (path: string) => {
      if (path.startsWith("chord://")) {
        const ok = await new Promise<boolean | null>((resolve) => (host.release = resolve));
        if (ok === null) throw new Error("machine unreachable");
        if (!ok) throw { kind: "projectInfo", message: "folder gone" };
      }
      return { path, name: path, repository: path, isGit: true };
    },
    aboutInfo: async () => ({ version: app.version, os: "macOS", arch: "arm64", run: app.run, updateRun: app.updateRun }),
    transcripts: async () => [],
    transcriptsMany: async (projects: string[]) => projects.map(() => []),
  }),
}));

const A = "/home/ada/dev/one";
const B = "/home/ada/dev/two";
const KEY = "chord.open";

const repo = (path: string) => ({ path, name: path, repository: path, isGit: true });

let stop: () => void = () => {};

beforeEach(() => {
  snapshots.answer = () => Promise.reject(new Error("no such session"));
  // A session follows no workflow here unless a test gives it one.
  resetWorkflows();
  resetSessions();
  resetWorkspace();
  resetConductor();
  resetPluginStarts();
  resetForkStore();
  resetRelay();
  relay.names.lab = "lab";
  workspace.open.push(repo(A), repo(B));
  workspace.active = A;
});

afterEach(() => {
  takenUp.conflict = null;
  stop();
  resetSwitches();
  resetSessionAgents();
});

/** What is on record for the next start. */
function record(): { open: { project: string; id: string }[]; active: string | null } {
  return JSON.parse(localStorage.getItem(KEY) ?? "null");
}

/** A session that has come up with an id, as one does in practice. */
function live(project: string, id: string) {
  const session = create(project);
  started(session.key, `pty-${id}`, id);
  return session;
}

describe("settling the start", () => {
  it("settles once the restore does, and when it fails on the way as well", async () => {
    startup.settled = false;
    await settleWhen(Promise.resolve());
    expect(startup.settled).toBe(true);
    startup.settled = false;
    await settleWhen(Promise.reject(new Error("the restore threw")));
    expect(startup.settled).toBe(true);
  });

  it("a dev window beside the installed app uses only its own rows", async () => {
    localStorage.setItem(KEY, JSON.stringify({ open: [{ project: A, id: "dev", agent: "claude-code", startIn: null, model: null }] }));
    installed.read.mockResolvedValue({ stored: true, data: { desktop: {
      rows: { open: [{ project: A, id: "installed", agent: "claude-code", startIn: null, model: null, ran: true }] },
      waiting: {},
    } } });
    await restoreDesktop();
    stop = reopen();
    await decided();
    expect(forProject(A).map(row => row.id)).toEqual(["dev"]);
    expect(installed.read).not.toHaveBeenCalled();
    expect(installed.write).not.toHaveBeenCalled();
  });

  it("is settled by bringing the sessions back", () => {
    startup.settled = false;
    stop = reopen();
    expect(startup.settled).toBe(true);
  });
});

describe("keeping the record", () => {
  it("recovers a manual reopen only for a legacy earlier row without a starter", async () => {
    const { heldRowOf } = await import("$lib/sessionsHeld.svelte");
    const { emptySessionStore } = await import("$lib/sessionStore");
    const ids = ["manual", "explicit", "child"];
    takeStoredContinuations(null, {
      ...emptySessionStore(),
      continuations: Object.fromEntries(ids.map(id => [id + "-fresh", { from: id, back: null, took: id }])),
    });
    conductor.started.lead = [{ id: "child", project: A, worktree: null, agent: "claude-code", name: null }];
    localStorage.setItem(KEY, JSON.stringify({ open: [...ids, "main"].map(id => ({
      project: A, id, agent: "claude-code", startIn: null, model: null,
      ...(id === "explicit" ? { detached: false } : {}),
    })) }));
    stop = reopen();
    flushSync();
    takeStoredContinuations(null, emptySessionStore());
    const held = (id: string) => heldRowOf(forProject(A).find(row => row.id === id)!);
    expect(held("manual")).toMatchObject({ detached: true, starter: null });
    expect(held("child").starter).toBe("lead");
    expect(held("main").detached).not.toBe(true);
    expect(held("explicit").detached).not.toBe(true);
    expect(record().open).toContainEqual(expect.objectContaining({ id: "explicit", detached: false }));
    expect(record().open).toContainEqual(expect.objectContaining({ id: "manual", detached: true }));
  });

  it("keeps a detached earlier row across restarts even with its successor in history", async () => {
    const { heldRowOf } = await import("$lib/sessionsHeld.svelte");
    const { going } = await import("$lib/goingOn.svelte");
    going.lineage.fresh = "earlier";
    sessions.history[A] = [{ id: "fresh", agent: "claude-code", account: null, title: null, modified: 1, size: 1 }];
    localStorage.setItem(KEY, JSON.stringify({ open: [
      { project: A, id: "earlier", agent: "claude-code", startIn: null, model: null, detached: true },
    ] }));
    stop = reopen();
    flushSync();
    delete going.lineage.fresh;
    expect(record().open).toMatchObject([{ id: "earlier", token: forProject(A)[0].token, detached: true }]);
    expect(heldRowOf(forProject(A)[0]).detached).toBe(true);
  });

  it.each([true, false])("restores the original first turn and limits before retrying with trust=%s", async gate => {
    stop = reopen();
    const row = create(A, null, "claude-code", null, "Fix the login bug", null, null, null, "integrated");
    row.status = "failed";
    row.error = gate ? "The folder is not trusted yet." : "Offline";
    row.modeGiven = "plan";
    conductor.startedBy[row.key] = "lead";
    startAs(row.key, { key: "review", title: "Reviewer", readsOnly: true }, "medium");
    startAtOwnEffort(row.key, "high");
    if (gate) Object.assign(linkFor(row.key), { untrusted: true, trustPlace: trustPlace(A) });
    flushSync();
    stop();
    resetSessions();
    resetIntegrated();
    resetSessionAgents();
    resetConductor();
    stop = reopen();
    flushSync();
    const back = forProject(A)[0];
    expect(back).toMatchObject({ prompt: "Fix the login bug", modeGiven: "plan", status: "failed" });
    expect(agentOfRow(back.key, null)?.readsOnly).toBe(true);
    attempt.mockClear();
    switches.agents = false;
    await resume(back.key);
    expect(attempt).not.toHaveBeenCalled();
    switches.agents = true;
    if (gate) await trust(back.key);
    else await resume(back.key);
    expect(attempt).toHaveBeenCalledWith(expect.objectContaining({
      readsOnly: true, mode: "plan", effort: "high",
      joining: { by: "lead", agent: "Reviewer", brief: "Fix the login bug" },
    }));
  });

  it("keeps the workflow and team of separate failed first starts", () => {
    stop = reopen();
    const workflow = create(A, null, "claude-code", null, null, null, null, defaultWorkflow(), "integrated");
    const lead = create(B, null, "claude-code", null, null, null, null, null, "integrated");
    lead.team = "Review";
    workflow.status = lead.status = "failed";
    flushSync();
    stop();
    resetSessions();
    resetIntegrated();
    stop = reopen();
    flushSync();
    expect(forProject(A)[0].workflow).toEqual(defaultWorkflow());
    expect(forProject(B)[0].team).toBe("Review");
  });

  it("keeps a failed first start outside the list read by older versions", () => {
    const start = { project: A, id: null, token: "new", agent: "claude-code", kind: "integrated",
      startIn: null, model: null, startError: "Folder unavailable" };
    localStorage.setItem(KEY, JSON.stringify({ open: [], unstarted: [start] }));
    stop = reopen();
    flushSync();
    expect(forProject(A)[0]).toMatchObject({ status: "failed", token: "new" });
    expect(forProject(A)[0].error).toContain("could not restore");
    expect(record()).toMatchObject({ open: [], unstarted: [{ ...start, startError: expect.stringContaining("could not restore") }] });
  });

  it("keeps a failed arrival and its reason on both lists after restart", async () => {
    const { heldRowOf } = await import("$lib/sessionsHeld.svelte");
    localStorage.setItem(KEY, JSON.stringify({ open: [
      { project: A, id: "arrived", token: "claim-row", agent: "claude-code", kind: "integrated",
        startIn: null, model: null, startError: "Folder unavailable" },
    ] }));
    stop = reopen();
    flushSync();
    const row = forProject(A)[0];
    expect(row).toMatchObject({ status: "failed", token: "claim-row" });
    expect(heldRowOf(row)).toMatchObject({ startError: "Folder unavailable", waits: null, waitsFor: "Folder unavailable" });
    expect(record().open).toMatchObject([{ token: "claim-row", startError: "Folder unavailable" }]);
  });

  it("keeps an arrival decision until the first start", () => {
    localStorage.setItem(KEY, JSON.stringify({ open: [
      { project: A, id: "arrived", agent: "claude-code", startIn: null, model: null, switchFromNotes: true },
    ] }));
    stop = reopen();
    flushSync();
    expect(forProject(A)[0].switchFromNotes).toBe(true);
    expect(record().open).toMatchObject([{ switchFromNotes: true }]);
  });

  it("records the live sessions and the one on screen", () => {
    stop = reopen();
    live(A, "one");
    live(B, "two");
    flushSync();
    expect(record().open.map((entry) => entry.id)).toEqual(["one", "two"]);
    expect(record().active).toBe("two");
  });

  it.each([{}, { ran: true }, { cut: true }, { handle: "live", kind: "integrated", token: "token" }, { pty: "chord://lab/live-pty" }, { unread: true }, { draft: "unfinished" }, { question: { text: "Choose" } }, { active: 3000 }, { active: 500 }])("preserves saved rows even when a successor is listed: %j", (flags) => {
    localStorage.setItem(KEY, JSON.stringify({ open: [
      { project: A, id: "earlier", agent: "claude-code", startIn: null, model: null, ...flags },
      { project: A, id: "unrelated", agent: "claude-code", startIn: null, model: null },
    ], active: "earlier" }));
    takeStoredContinuations(null, { mine: { [A]: ["earlier", "unrelated"] }, names: {}, ownNames: [], placeholderNames: [], tokens: {},
      continuations: { later: { from: "earlier", back: null, took: "earlier" } } });
    sessions.history[A] = [{id:"later",modified:1,size:100,title:"Later",agent:"claude-code",account:null}];
    takeListedTranscripts(A, ["earlier", "later", "unrelated"]);
    stop = reopen();
    expect(forProject(A).map((row) => row.resumedFrom ?? row.id)).toEqual(Object.keys(flags).length && !("active" in flags && flags.active! < 1000) ? ["earlier", "unrelated"] : ["unrelated"]);
  });

  it("takes a session closed by hand off the record", () => {
    stop = reopen();
    const one = live(A, "one");
    live(A, "two");
    close(one.key);
    flushSync();
    expect(record().open.map((entry) => entry.id)).toEqual(["two"]);
  });

  it("keeps an unread row when its process ends", () => {
    stop = reopen();
    const row = live(A, "one");
    markUnread(row.key);
    ended({ id: "pty-one", code: 0, clean: true });
    flushSync();
    expect(record().open.map(entry => entry.id)).toEqual(["one"]);
  });

  it("keeps removal when the account arrives after the desktop", async () => {
    localStorage.setItem(KEY, JSON.stringify({ open: [
      { project: A, id: "one", agent: "claude-code", startIn: null, model: null, token: "away", removedHere: 7 },
    ] }));
    stop = reopen();
    await decided();
    expect(forProject(A)[0]).toMatchObject({ token: "away", removedHere: 7 });
    chordAccount.overview.movedAway = [{ token: "away", machineId: "m2", machine: "Juniper", stage: "done", at: 7, kept: null }];
    try {
      flushSync();
      expect(record().open).toMatchObject([{ token: "away", removedHere: 7 }]);
    } finally {
      chordAccount.overview.movedAway = [];
    }
  });

  it("keeps the source row and token after the process ends for a move", () => {
    stop = reopen();
    const row = live(A, "one");
    const { token } = row;
    chordAccount.overview.movedAway = [{ token, machineId: "m2", machine: "Juniper", stage: "done", at: 1, kept: null }];
    try {
      ended({ id: "pty-one", code: 0, clean: true });
      flushSync();
      expect(record().open).toMatchObject([{ id: "one", token }]);
      row.removedHere = 1;
      flushSync();
      expect(record().open).toMatchObject([{ id: "one", token, removedHere: 1 }]);
    } finally {
      chordAccount.overview.movedAway = [];
    }
  });

  it("takes a read session that ended off the record", () => {
    stop = reopen();
    live(A, "one");
    ended({ id: "pty-one", code: 0, clean: true });
    flushSync();
    expect(record().open).toEqual([]);
  });

  it("keeps a terminal session another session started, as any other", () => {
    stop = reopen();
    live(A, "caller");
    const child = live(B, "child");
    conductor.startedBy[child.key] = "caller";
    flushSync();
    expect(record().open.map((entry) => entry.id)).toEqual(["caller", "child"]);
  });

  it("keeps an integrated session another session started, which the core goes on running", () => {
    stop = reopen();
    live(A, "caller");
    const child = create(B, null, "claude-code", null, null, null, null, undefined, "integrated");
    started(child.key, "pty-child", "child");
    conductor.startedBy[child.key] = "caller";
    flushSync();
    expect(record().open.map((entry) => entry.id)).toEqual(["caller", "child"]);
  });

  it("keeps where a session was started and on which model", () => {
    stop = reopen();
    const session = create(A, "one", "claude-code", "/home/ada/dev/one/tree", null, "opus");
    started(session.key, "pty-1", "one");
    flushSync();
    expect(record().open[0]).toEqual({
      project: A,
      id: "one",
      agent: "claude-code",
      startIn: "/home/ada/dev/one/tree",
      model: "opus",
      account: null,
      kind: "terminal",
      ran: true,
    });
  });

  it("keeps that a session runs in a worktree made for it", () => {
    stop = reopen();
    const session = create(A, "one", "claude-code", "/home/ada/dev/one/tree");
    session.madeTree = true;
    started(session.key, "pty-1", "one");
    flushSync();
    expect((record().open[0] as { made?: boolean }).made).toBe(true);
  });

  it("keeps the plugin's start a session was made by", () => {
    stop = reopen();
    const session = create(A, null, "claude-code", null, "Fix issue 12");
    pluginStarted(session.key, { source: "local", plugin: "github", project: A, request: "req-1" });
    started(session.key, "pty-1", "one");
    flushSync();
    expect((record().open[0] as { plugin?: object }).plugin).toEqual({
      source: "local",
      plugin: "github",
      project: A,
      request: "req-1",
    });
  });

  it("keeps where a fork nothing was said in was forked from, until the store holds it", () => {
    stop = reopen();
    const fork = create(A, null, "claude-code", null, null, null, null, undefined, "integrated");
    started(fork.key, "pty-fork", "the-fork");
    keepFork(null, "the-fork", { from: "the-original", at: 5, message: "m-2" });
    flushSync();
    expect((record().open[0] as { fork?: object }).fork).toEqual({ from: "the-original", at: 5, message: "m-2" });
    // Once something is said in it the store holds it, and the row no
    // longer does.
    takeStoredForks(null, { "the-fork": { from: "the-original", at: 5, message: "m-2" } });
    flushSync();
    expect((record().open[0] as { fork?: object }).fork).toBeUndefined();
  });

  it("keeps the model a session said it ran on, beside the one chosen for it", () => {
    stop = reopen();
    const session = create(A, "one", "codex");
    session.runsOn = "gpt-5-codex";
    started(session.key, "pty-1", "one");
    flushSync();
    expect(record().open[0]).toMatchObject({ model: null, runsOn: "gpt-5-codex" });
  });

  it("keeps the Codex profile a session runs under, and says none for one under none", () => {
    stop = reopen();
    const under = create(A, "one", "codex");
    under.profile = "fast";
    started(under.key, "pty-1", "one");
    started(create(A, "two", "codex").key, "pty-2", "two");
    flushSync();
    expect(record().open[0]).toMatchObject({ profile: "fast" });
    expect(record().open[1]).not.toHaveProperty("profile");
  });

  it("keeps that a session's start named its account", () => {
    stop = reopen();
    const named = create(A, "one", "claude-code");
    named.accountNamed = true;
    started(named.key, "pty-1", "one");
    started(create(A, "two", "claude-code").key, "pty-2", "two");
    flushSync();
    expect(record().open[0]).toMatchObject({ named: true });
    expect(record().open[1]).not.toHaveProperty("named");
  });

  it("brings a session that follows a workflow back on that workflow after a quit", async () => {
    // Agents and teams are offered in place of workflows while they are on.
    switches.agents = false;
    adoptWorkflows({ list: [defaultWorkflow()], default: "Build and review", overrides: {} });
    stop = reopen();
    const session = create(A);
    started(session.key, "pty-1", "one");
    flushSync();
    expect(record().open[0]).toMatchObject({ id: "one", agent: "claude-code", model: "fable" });
    stop();

    // The app starts again with the workflow deleted meanwhile: the session
    // follows the copy it kept, and says it is one.
    resetSessions();
    loadRemembered();
    adoptWorkflows({ list: [], default: null, overrides: {} });
    stop = reopen();
    flushSync();
    const back = sessions.all.find((row) => row.id === "one")!;
    wake(back.key);
    await launch(back.key, 80, 24, () => {});
    expect(back.workflow).toEqual(defaultWorkflow());
    expect(back.workflowGone).toBe(true);
    expect(spawned.at(-1)).toMatchObject({ session: "one", model: "fable" });
  });

  it("brings it back on that workflow with agents and teams switched on meanwhile", async () => {
    switches.agents = false;
    adoptWorkflows({ list: [defaultWorkflow()], default: "Build and review", overrides: {} });
    stop = reopen();
    const session = create(A);
    started(session.key, "pty-1", "one");
    flushSync();
    stop();

    resetSessions();
    loadRemembered();
    switches.agents = true;
    adoptWorkflows({ list: [defaultWorkflow()], default: "Build and review", overrides: {} });
    stop = reopen();
    flushSync();
    const back = sessions.all.find((row) => row.id === "one")!;
    wake(back.key);
    await launch(back.key, 80, 24, () => {});
    expect(back.workflow).toEqual(defaultWorkflow());
    expect(back.workflowGone).toBe(false);
    expect(spawned.at(-1)).toMatchObject({ session: "one", model: "fable" });
    // A new session beside it starts alone.
    expect(create(A).workflow).toBeNull();
  });
});

describe("terminals on another machine", () => {
  const R = "chord://lab/srv/x";
  const PTY = "chord://lab#pty-7";

  beforeEach(() => {
    takenUp.ids.length = 0;
    takenUp.detached.length = 0;
    takenUp.written.length = 0;
    takenUp.gone.clear();
    takenUp.away.clear();
    takenUp.ended.clear();
    localStorage.removeItem("chord.remoteShells");
    workspace.open.push(repo(R));
  });

  it("waits for the stopped terminal to exit before resuming the same token", async () => {
    const row = create(R, "conv-7", "claude-code", null, null, null, null, undefined, "terminal");
    started(row.key, PTY, "conv-7");
    close(row.key);
    takenUp.conflict = "pty-7";
    const next = create(R, "conv-7", "claude-code", null, null, null, null, undefined, "terminal");
    expect(next.token).toBe(row.token);
    const resumed = launch(next.key, 80, 24, () => {});
    await vi.waitFor(() => expect(spawned.some(s => s.token === row.token)).toBe(true));
    takenUp.conflict = null;
    ended({ id: PTY, code: null, clean: false });
    expect(await resumed).toBe(true);
    expect(next.ptyId).not.toBe(PTY);
    expect(takenUp.ids).toEqual([]);
  });

  it("reports a terminal still stopping without attaching to it or showing its id", async () => {
    vi.useFakeTimers();
    try {
      const row = create(R, "conv-7", "claude-code", null, null, null, null, undefined, "terminal");
      started(row.key, PTY, "conv-7");
      close(row.key);
      takenUp.conflict = "pty-7";
      const next = create(R, "conv-7", "claude-code", null, null, null, null, undefined, "terminal");
      const resumed = launch(next.key, 80, 24, () => {});
      await vi.advanceTimersByTimeAsync(2000);
      expect(await resumed).toBe(false);
      expect(next.error).toBe("The terminal is still stopping. Try again in a moment.");
      expect(takenUp.ids).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("rejoins the named terminal on a resume from Earlier", async () => {
    takenUp.conflict = "pty-7";
    const row = create(R, "conv-7", "claude-code", null, null, null, null, undefined, "terminal");
    expect(await launch(row.key, 80, 24, () => {})).toBe(true);
    expect(row.ptyId).toBe(PTY);
    expect(row.following).toBe(true);
    close(row.key);
    expect(takenUp.detached).toContain(PTY);
  });

  describe("with a first prompt", () => {
    afterEach(resetTerminalWork);
    const asked = () => {
      takenUp.conflict = "pty-7";
      return create(R, "conv-7", "claude-code", null, "Count the files", null, null, undefined, "terminal");
    };

    it("holds the prompt for the live terminal it is shown instead of the one it was to start", async () => {
      const row = asked();
      expect(await launch(row.key, 80, 24, () => {})).toBe(true);
      expect(row.ptyId).toBe(PTY);
      expect(waitingFor(row.key)).toEqual(["Count the files"]);
      // Held once: a later start of the row does not give it again.
      expect(row.prompt).toBeNull();
    });

    it("holds it while the machine is out of reach, and not again once the terminal is shown", async () => {
      const row = asked();
      takenUp.away.add(PTY);
      expect(await launch(row.key, 80, 24, () => {})).toBe(false);
      expect(waitingFor(row.key)).toEqual(["Count the files"]);
      takenUp.away.clear();
      retakeTerminals("chord://lab");
      expect(await launch(row.key, 80, 24, () => {})).toBe(true);
      expect(waitingFor(row.key)).toEqual(["Count the files"]);
    });

    it("holds it where the terminal ended before it could be shown", async () => {
      const row = asked();
      takenUp.ended.set(PTY, { code: 0, clean: true });
      expect(await launch(row.key, 80, 24, () => {})).toBe(false);
      expect(row.status).toBe("exited");
      expect(waitingFor(row.key)).toEqual(["Count the files"]);
    });

    /** The window loads again on what is on record, with nothing in memory. */
    const reload = () => {
      flushSync();
      stop();
      resetTerminalWork();
      resetSessions();
      stop = reopen();
      return forProject(R)[0];
    };
    const kept = () => (JSON.parse(localStorage.getItem(KEY)!) as { open: { waiting?: unknown }[] }).open;

    it("keeps what waits over a reload of the window, and types it once a turn ends", async () => {
      stop = reopen();
      const row = asked();
      await launch(row.key, 80, 24, () => {});
      const back = reload();
      expect(waitingFor(back.key)).toEqual(["Count the files"]);
      expect(await launch(back.key, 80, 24, () => {})).toBe(true);
      expect(waitingFor(back.key)).toEqual(["Count the files"]);
      exact("conv-7", "stop");
      await vi.waitFor(() => expect(waitingFor(back.key)).toEqual([]));
      expect(takenUp.written.map(([id, text]) => [id, text])).toEqual([[PTY, "Count the files"], [PTY, "\r"]]);
      flushSync();
      expect(kept()[0]).not.toHaveProperty("waiting");
    });

    it("keeps what waits over a reload where its terminal has ended", async () => {
      stop = reopen();
      const row = asked();
      takenUp.ended.set(PTY, { code: 0, clean: true });
      await launch(row.key, 80, 24, () => {});
      expect(row.status).toBe("exited");
      expect(row.unread).toBe(false);
      expect(waitingFor(reload().key)).toEqual(["Count the files"]);
    });

    it("lets go of what waits on record when it is dropped, and when the row closes", async () => {
      stop = reopen();
      const row = asked();
      await launch(row.key, 80, 24, () => {});
      flushSync();
      expect(kept()[0].waiting).toEqual(["Count the files"]);
      dropWaiting(row.key);
      flushSync();
      expect(kept()[0]).not.toHaveProperty("waiting");
      const back = reload();
      expect(waitingFor(back.key)).toEqual([]);

      const other = create(R, "conv-8", "claude-code", null, "And the tests", null, null, undefined, "terminal");
      await launch(other.key, 80, 24, () => {});
      flushSync();
      expect(kept().map((entry) => entry.waiting)).toContainEqual(["And the tests"]);
      close(other.key);
      flushSync();
      expect(localStorage.getItem(KEY)).not.toContain("And the tests");
    });

    it.each([{ bad: "Count the files" }, { bad: ["Count the files", 7] }, { bad: null }])("brings the row back without words it cannot read: $bad", ({ bad }) => {
      localStorage.setItem(KEY, JSON.stringify({
        open: [{ project: R, id: "conv-7", agent: "claude-code", startIn: null, model: null, pty: PTY, waiting: bad }],
        active: null,
      }));
      stop = reopen();
      expect(forProject(R)).toHaveLength(1);
      expect(waitingFor(forProject(R)[0].key)).toEqual([]);
    });

    it("gives it to the run the row starts where a terminal here has gone", async () => {
      takenUp.conflict = "pty-7";
      takenUp.gone.add("pty-7");
      const row = create(A, "conv-7", "claude-code", null, "Count the files", null, null, undefined, "terminal");
      expect(await launch(row.key, 80, 24, () => {})).toBe(false);
      expect(row.status).toBe("dormant");
      expect(waitingFor(row.key)).toEqual([]);
      takenUp.conflict = null;
      wake(row.key);
      expect(await launch(row.key, 80, 24, () => {})).toBe(true);
      expect(spawned.at(-1)?.prompt).toBe("Count the files");
    });
  });

  it("keeps a run id out of a terminal error when the live run is integrated", async () => {
    takenUp.conflict = "int-7";
    const row = create(R, "conv-7", "claude-code", null, null, null, null, undefined, "terminal");
    expect(await launch(row.key, 80, 24, () => {})).toBe(false);
    expect(row.error).toContain("conversation");
    expect(row.error).not.toContain("int-7");
  });

  it("detaches a followed terminal on close even after the app restarts", async () => {
    takenUp.killed.length = 0;
    localStorage.setItem(KEY, JSON.stringify({
      open: [{ project: R, id: "conv-7", agent: "claude-code", startIn: null, model: null, pty: PTY, following: true, token: "t-7" }],
      active: null,
    }));
    stop = reopen();
    const [back] = forProject(R);
    expect(await launch(back.key, 80, 24, () => {})).toBe(true);
    flushSync();
    expect(JSON.parse(localStorage.getItem(KEY)!).open[0]).toMatchObject({ following: true, token: "t-7" });
    close(back.key);
    expect(takenUp.killed).toEqual([]);
    expect(takenUp.detached).toEqual([PTY]);
  });

  it("keeps the pty of a terminal session there on record, and shows it again rather than resuming", async () => {
    const session = create(R);
    started(session.key, PTY, "conv-7");
    stop = reopen();
    flushSync();
    expect(JSON.parse(localStorage.getItem(KEY)!).open[0].pty).toBe(PTY);
    stop();
    resetSessions();
    stop = reopen();
    const [back] = forProject(R);
    expect(back.status).toBe("starting");
    const runs = spawned.length;
    expect(await launch(back.key, 80, 24, () => {})).toBe(true);
    expect(takenUp.ids).toEqual([PTY]);
    expect(back.status).toBe("running");
    expect(back.ptyId).toBe(PTY);
    expect(spawned.length).toBe(runs);
  });

  it("brings a session back in its worktree there, on record as that machine names it", () => {
    const tree = "/srv/x/.claude/worktrees/fix";
    localStorage.setItem(
      KEY,
      JSON.stringify({ open: [{ project: R, id: "conv-7", agent: "claude-code", startIn: tree, model: null, pty: PTY }], active: null }),
    );
    stop = reopen();
    flushSync();
    expect(forProject(R)[0].startIn).toBe(`chord://lab${tree}`);
    expect(JSON.parse(localStorage.getItem(KEY)!).open[0].startIn).toBe(tree);
  });

  it("waits to be resumed when the machine runs it no longer, and then starts a run", async () => {
    localStorage.setItem(
      KEY,
      JSON.stringify({ open: [{ project: R, id: "conv-7", agent: "claude-code", startIn: null, model: null, pty: PTY }], active: null }),
    );
    takenUp.gone.add(PTY);
    stop = reopen();
    const [back] = forProject(R);
    expect(await launch(back.key, 80, 24, () => {})).toBe(false);
    expect(back.status).toBe("dormant");
    wake(back.key);
    expect(await launch(back.key, 80, 24, () => {})).toBe(true);
    expect(spawned.at(-1)?.session).toBe("conv-7");
  });

  it("waits for a machine out of reach, keeps the pty on record, and is shown again once the machine is back", async () => {
    localStorage.setItem(
      KEY,
      JSON.stringify({ open: [{ project: R, id: "conv-7", agent: "claude-code", startIn: null, model: null, pty: PTY }], active: null }),
    );
    takenUp.away.add(PTY);
    stop = reopen();
    const [back] = forProject(R);
    expect(await launch(back.key, 80, 24, () => {})).toBe(false);
    expect(back.status).toBe("dormant");
    flushSync();
    expect(JSON.parse(localStorage.getItem(KEY)!).open[0].pty).toBe(PTY);
    takenUp.away.clear();
    retakeTerminals("chord://lab");
    expect(back.status).toBe("starting");
    const runs = spawned.length;
    expect(await launch(back.key, 80, 24, () => {})).toBe(true);
    expect(back.ptyId).toBe(PTY);
    expect(spawned.length).toBe(runs);
  });

  it("ends where it ended while nothing here heard it", async () => {
    localStorage.setItem(
      KEY,
      JSON.stringify({ open: [{ project: R, id: "conv-7", agent: "claude-code", startIn: null, model: null, pty: PTY }], active: null }),
    );
    takenUp.ended.set(PTY, { code: 1, clean: false });
    stop = reopen();
    const [back] = forProject(R);
    expect(await launch(back.key, 80, 24, () => {})).toBe(false);
    expect(back.status).toBe("crashed");
    expect(back.exitCode).toBe(1);
  });
});

describe("shells on another machine", () => {
  const R = "chord://lab/srv/x";
  const PTY = "chord://lab#pty-9";

  beforeEach(() => {
    takenUp.ids.length = 0;
    takenUp.gone.clear();
    takenUp.away.clear();
    takenUp.ended.clear();
    localStorage.removeItem("chord.remoteShells");
    resetShells();
    workspace.open.push(repo(R));
  });

  it("are kept on record with their pty, beside their session, and shown again when the app opens", async () => {
    const session = create(R);
    started(session.key, "chord://lab#pty-8", "conv-8");
    const shell = createShell({ project: R, session: session.key });
    shellStarted(shell.key, PTY);
    createShell({ project: A, session: null });
    stop = reopen();
    flushSync();
    expect(JSON.parse(localStorage.getItem("chord.remoteShells")!)).toEqual([{ project: R, owner: "conv-8", ptyId: PTY }]);
    stop();
    resetSessions();
    resetShells();
    stop = reopen();
    const [back] = terminals.all;
    expect(back.project).toBe(R);
    expect(back.session).toBe(forProject(R)[0].key);
    expect(await launchShell(back.key, 80, 24, () => {})).toBe(true);
    expect(takenUp.ids).toContain(PTY);
    expect(back.ptyId).toBe(PTY);
  });

  it("go where the machine runs them no longer", async () => {
    localStorage.setItem("chord.remoteShells", JSON.stringify([{ project: R, owner: null, ptyId: PTY }]));
    takenUp.gone.add(PTY);
    stop = reopen();
    const [back] = terminals.all;
    expect(await launchShell(back.key, 80, 24, () => {})).toBe(false);
    expect(terminals.all).toEqual([]);
  });

  it("kept from ssh are neither taken up nor kept on record", async () => {
    const SSH = { project: "ssh://ada@lab/srv/x", owner: null, ptyId: "ssh://ada@lab#pty-3" };
    localStorage.setItem("chord.remoteShells", JSON.stringify([SSH, { project: R, owner: null, ptyId: PTY }]));
    takenUp.away.add(PTY);
    stop = reopen();
    expect(terminals.all.map((shell) => shell.project)).toEqual([R]);
    expect(await launchShell(terminals.all[0].key, 80, 24, () => {})).toBe(false);
    flushSync();
    expect(JSON.parse(localStorage.getItem("chord.remoteShells")!)).toEqual([{ project: R, owner: null, ptyId: PTY }]);
    expect(takenUp.ids).not.toContain(SSH.ptyId);
  });

  it("wait for a machine out of reach, kept on record, and are shown again once it is back", async () => {
    localStorage.setItem("chord.remoteShells", JSON.stringify([{ project: R, owner: null, ptyId: PTY }]));
    takenUp.away.add(PTY);
    stop = reopen();
    const [back] = terminals.all;
    expect(await launchShell(back.key, 80, 24, () => {})).toBe(false);
    expect(back.status).toBe("reconnecting");
    expect(shellStatusMessage(back)).toBe("Reconnecting to lab. The shell keeps running there.");
    flushSync();
    expect(JSON.parse(localStorage.getItem("chord.remoteShells")!)).toEqual([{ project: R, owner: null, ptyId: PTY }]);
    takenUp.away.clear();
    retakeShells("chord://lab");
    expect(back.status).toBe("starting");
    expect(back.round).toBe(1);
    expect(await launchShell(back.key, 80, 24, () => {})).toBe(true);
    expect(back.ptyId).toBe(PTY);
  });

  it("end where they ended while nothing here heard it", async () => {
    localStorage.setItem("chord.remoteShells", JSON.stringify([{ project: R, owner: null, ptyId: PTY }]));
    takenUp.ended.set(PTY, { code: 2, clean: false });
    stop = reopen();
    const [back] = terminals.all;
    expect(await launchShell(back.key, 80, 24, () => {})).toBe(false);
    expect(back.status).toBe("crashed");
    expect(back.exitCode).toBe(2);
  });
});

describe("coming back", () => {
  function onRecord(open: object[], active: string | null) {
    localStorage.setItem(KEY, JSON.stringify({ open, active }));
  }

  const entry = (project: string, id: string) => ({
    project,
    id,
    agent: "claude-code",
    startIn: null,
    model: null,
  });

  it("waits for resume decisions and keeps interrupted, queued and waiting rows", async () => {
    startup.settled = false;
    const unwatch = watchStops();
    try {
      const active = Date.now() - 13 * 3_600_000;
      const rows = ["a", "b", "c", "queued", "lead"].map(id => ({ ...entry(B, id), active, ran: true }));
      onRecord([entry(A, "front"), ...rows,
        { ...entry(B, "child"), active },
        { ...entry(B, "cut"), active, cut: true },
        { ...entry(B, "waiting"), active, waiting: ["send me"] },
        { ...entry(B, "done"), active },
      ], "front");
      for (const id of ["queued", "cut", "waiting", "done"]) rememberStart(B, id, "away");
      rememberStart(B, "child", "lead");
      stop = reopen();
      flushSync();
      await decided();
      await vi.waitFor(() => expect(forProject(B).some(row => row.id === "done")).toBe(false));
      expect(forProject(B).map(row => row.id)).toEqual(["a", "b", "c", "queued", "lead", "child", "cut", "waiting"]);
      expect(waitingFor(forProject(B).at(-1)!.key)).toEqual(["send me"]);
    } finally {
      unwatch();
    }
  });

  it("uses the saved activity of an old child on the first sweep after restart", async () => {
    startup.settled = false;
    const unwatch = watchStops();
    try {
      onRecord([entry(A, "front"), { ...entry(B, "old"), active: Date.now() - 12 * 3_600_000 }], "front");
      rememberStart(B, "old", "away");
      stop = reopen();
      expect(forProject(B)).toHaveLength(1);
      flushSync();
      await vi.waitFor(() => expect(forProject(B)).toHaveLength(0));
      expect(forProject(A)).toHaveLength(1);
    } finally {
      unwatch();
    }
  });

  it("brings each back as a row with nothing running behind it", () => {
    onRecord([entry(A, "one"), entry(A, "two"), entry(B, "three")], "one");
    stop = reopen();
    expect(forProject(A).map((session) => session.id)).toEqual(["one", "two"]);
    expect(forProject(B).map((session) => session.id)).toEqual(["three"]);
    for (const session of sessions.all) {
      expect(session.status).toBe("dormant");
      expect(session.resumedFrom).toBe(session.id);
      expect(isLive(session)).toBe(false);
    }
  });

  it("names a row by the model it said it ran on, and starts it again on the one chosen", async () => {
    onRecord([{ ...entry(A, "one"), agent: "codex", runsOn: "gpt-5-codex" }, { ...entry(A, "two"), agent: "codex" }], null);
    stop = reopen();
    const [said, silent] = forProject(A);
    expect(said.runsOn).toBe("gpt-5-codex");
    expect(sessionModelName(said)).toBe("gpt-5-codex");
    expect(silent.runsOn).toBeNull();
    wake(said.key);
    await launch(said.key, 80, 24, () => {});
    expect(spawned.at(-1)?.session).toBe("one");
    expect(spawned.at(-1)?.model).toBeUndefined();
  });

  it("brings back that a session's start named its account", () => {
    onRecord([{ ...entry(A, "one"), named: true }, entry(A, "two")], null);
    stop = reopen();
    expect(forProject(A).map((session) => session.accountNamed)).toEqual([true, false]);
  });

  it("starts a session again under the Codex profile it ran under, and drops an entry naming no profile's name", async () => {
    onRecord(
      [{ ...entry(A, "one"), agent: "codex", profile: "fast" }, { ...entry(A, "two"), agent: "codex", profile: "../fast" }],
      null,
    );
    stop = reopen();
    expect(forProject(A).map((session) => session.id)).toEqual(["one"]);
    const [under] = forProject(A);
    expect(under.profile).toBe("fast");
    wake(under.key);
    await launch(under.key, 80, 24, () => {});
    expect(spawned.at(-1)).toMatchObject({ session: "one", profile: "fast" });
  });

  it("brings back the plugin's start a session was made by, and its next run tells the core again", async () => {
    const plugin = { source: "local", plugin: "github", project: A, request: "req-1" };
    onRecord([{ ...entry(A, "one"), plugin }], null);
    stop = reopen();
    const [row] = forProject(A);
    expect(pluginStartOf(row.key)).toEqual(plugin);
    wake(row.key);
    await launch(row.key, 80, 24, () => {});
    expect(spawned.at(-1)).toMatchObject({ session: "one", pluginStart: "req-1" });
  });

  it("brings a fork nothing was said in back as the fork it was, and leaves out a fork it cannot read", () => {
    const fork = { from: "the-original", at: 5, message: "m-2" };
    onRecord(
      [
        { ...entry(A, "one"), kind: "integrated", fork },
        { ...entry(A, "two"), kind: "integrated", fork: { at: 5 } },
        { ...entry(A, "three"), fork },
      ],
      null,
    );
    stop = reopen();
    expect(forProject(A).map((session) => session.id)).toEqual(["one", "two", "three"]);
    expect(startedForks(null)?.get("one")).toEqual(fork);
    expect(startedForks(null)?.has("two")).toBe(false);
    expect(startedForks(null)?.has("three")).toBe(false);
  });

  it("drops an entry whose plugin's start names another project", () => {
    onRecord(
      [
        { ...entry(A, "one"), plugin: { source: "local", plugin: "github", project: B, request: "req-1" } },
        entry(A, "two"),
      ],
      null,
    );
    stop = reopen();
    expect(forProject(A).map((session) => session.id)).toEqual(["two"]);
  });

  it("brings back that a session runs in a worktree made for it, which a record from before does not say", () => {
    onRecord([{ ...entry(A, "one"), startIn: `${A}/tree`, made: true }, { ...entry(A, "two"), startIn: `${A}/tree` }], null);
    stop = reopen();
    expect(forProject(A).map((session) => session.madeTree)).toEqual([true, false]);
  });

  it("brings back each session another started under its starter, where it stood, and keeps it while the record does not say its work was over", async () => {
    const kid = { id: "kid", project: B, worktree: null, agent: "claude-code" as const, name: "Fix it" };
    conductor.started.lead = [kid, { ...kid, id: "chat" }, { ...kid, id: "taken" }];
    let asked = false;
    snapshots.answer = () => {
      asked = true;
      return Promise.reject(new Error("no such session"));
    };
    onRecord(
      [
        entry(A, "lead"),
        entry(B, "kid"),
        { ...entry(B, "chat"), kind: "integrated" },
        { ...entry(B, "taken"), kind: "integrated", handle: "h-taken" },
      ],
      "lead",
    );
    const unwatch = watchStops();
    try {
      stop = reopen();
      // A run the core no longer has leaves its row as any other.
      await vi.waitFor(() => expect(asked).toBe(true));
      await new Promise((resolve) => setTimeout(resolve, 0));
      flushSync();
      const [lead] = forProject(A);
      const kids = forProject(B);
      expect(kids.map((session) => session.id)).toEqual(["kid", "chat", "taken"]);
      expect(childrenOf(lead)).toEqual(kids);
      for (const session of kids) expect(session.status).toBe("dormant");
      vi.useFakeTimers();
      await vi.advanceTimersByTimeAsync(PUT_AWAY_AFTER * 2);
      expect(forProject(B)).toEqual(kids);
      for (const id of ["kid", "chat", "taken"]) expect(spawned.map((options) => options.session)).not.toContain(id);
      expect(conductor.started[lead.token].every((entry) => entry.left === undefined)).toBe(true);
    } finally {
      unwatch();
      vi.useRealTimers();
    }
  });

  it("puts away after the usual rest a session another started whose work was over at the quit, keeping it on its starter's list", async () => {
    const kid = { id: "kid", project: B, worktree: null, agent: "claude-code" as const, name: "Fix it" };
    conductor.started.lead = [kid, { ...kid, id: "busy" }];
    onRecord([entry(A, "lead"), { ...entry(B, "kid"), over: true }, entry(B, "busy")], "lead");
    const unwatch = watchStops();
    vi.useFakeTimers();
    try {
      stop = reopen();
      const [lead] = forProject(A);
      const [over, busy] = forProject(B);
      expect(childrenOf(lead)).toEqual([over, busy]);
      for (const row of [over, busy]) expect(row.status).toBe("dormant");
      // The record keeps which was over, for a restart before it goes.
      flushSync();
      expect(record().open.map((kept) => [kept.id, (kept as { over?: boolean }).over])).toEqual([
        ["lead", undefined],
        ["kid", true],
        ["busy", undefined],
      ]);
      await vi.advanceTimersByTimeAsync(PUT_AWAY_AFTER - 1000);
      expect(forProject(B)).toEqual([over, busy]);
      await vi.advanceTimersByTimeAsync(1000);
      expect(forProject(B)).toEqual([busy]);
      // Put away, it moves to the end of its starter's list, the latest gone.
      expect(conductor.started[lead.token].map((entry) => [entry.id, entry.left])).toEqual([
        ["busy", undefined],
        ["kid", "done"],
      ]);
      flushSync();
      expect(record().open.map((kept) => kept.id)).toEqual(["lead", "busy"]);
      expect(spawned.map((options) => options.session)).not.toContain("kid");
    } finally {
      unwatch();
      vi.useRealTimers();
    }
  });

  it("keeps a session whose work was over at the quit while it is unread or on screen, and puts it away the usual rest after", async () => {
    conductor.started.lead = [{ id: "kid", project: B, worktree: null, agent: "claude-code", name: "Fix it" }];
    localStorage.setItem(
      "chord.waiting",
      JSON.stringify({ kid: { unread: true, note: "Fixed it", notice: null, at: Date.now() } }),
    );
    localStorage.setItem(
      KEY,
      JSON.stringify({ open: [entry(A, "lead"), { ...entry(B, "kid"), over: true }], active: "lead", waiting: true }),
    );
    loadRemembered();
    const unwatch = watchStops();
    vi.useFakeTimers();
    try {
      stop = reopen();
      const [lead] = forProject(A);
      const [kid] = forProject(B);
      await vi.advanceTimersByTimeAsync(PUT_AWAY_AFTER * 2);
      expect(forProject(B)).toEqual([kid]);
      // Read, and on screen.
      select(kid.key);
      kid.unread = false;
      flushSync();
      await vi.advanceTimersByTimeAsync(PUT_AWAY_AFTER * 2);
      expect(forProject(B)).toEqual([kid]);
      select(lead.key);
      flushSync();
      await vi.advanceTimersByTimeAsync(PUT_AWAY_AFTER - 1000);
      expect(forProject(B)).toEqual([kid]);
      await vi.advanceTimersByTimeAsync(1000);
      expect(forProject(B)).toEqual([]);
    } finally {
      unwatch();
      vi.useRealTimers();
    }
  });

  it("goes on resting toward being put away when a session whose work was over at the quit only comes up, and not once it works", async () => {
    const kid = { id: "looked", project: B, worktree: null, agent: "claude-code" as const, name: "Fix it" };
    conductor.started.lead = [kid, { ...kid, id: "worked" }, { ...kid, id: "coming" }];
    onRecord(
      [
        entry(A, "lead"),
        { ...entry(B, "looked"), over: true },
        { ...entry(B, "worked"), over: true },
        { ...entry(B, "coming"), over: true },
      ],
      "lead",
    );
    const unwatch = watchStops();
    vi.useFakeTimers();
    try {
      stop = reopen();
      const [lead] = forProject(A);
      const [looked, worked, coming] = forProject(B);
      for (const row of [looked, worked]) {
        wake(row.key);
        started(row.key, `pty-${row.id}`, row.id);
      }
      worked.working = true;
      flushSync();
      worked.working = false;
      // Quit while it comes up, it is on record as at work.
      wake(coming.key);
      flushSync();
      expect(record().open.map((kept) => [kept.id, (kept as { over?: boolean }).over])).toEqual([
        ["lead", undefined],
        ["looked", true],
        ["worked", undefined],
        ["coming", undefined],
      ]);
      await vi.advanceTimersByTimeAsync(PUT_AWAY_AFTER);
      expect(forProject(B)).toEqual([worked, coming]);
      expect(conductor.started[lead.token].map((entry) => [entry.id, entry.left])).toEqual([
        ["worked", undefined],
        ["coming", undefined],
        ["looked", "done"],
      ]);
    } finally {
      unwatch();
      vi.useRealTimers();
    }
  });

  it("keeps the row of a session another started while the core could not say whether it still runs it", async () => {
    conductor.started.lead = [{ id: "kid", project: B, worktree: null, agent: "claude-code", name: "Fix it" }];
    let asked = false;
    snapshots.answer = () => {
      asked = true;
      return Promise.reject(new Error("the session's news did not go out in time"));
    };
    onRecord([entry(A, "lead"), { ...entry(B, "kid"), kind: "integrated", handle: "h-kid" }], "lead");
    stop = reopen();
    await vi.waitFor(() => expect(asked).toBe(true));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(forProject(B).map((session) => session.id)).toEqual(["kid"]);
    expect(forProject(B)[0].status).toBe("dormant");
  });

  it("brings back unread a session another started that was, which its starter hears nothing of until it runs", async () => {
    conductor.started.lead = [{ id: "kid", project: B, worktree: null, agent: "claude-code", name: "Fix it" }];
    localStorage.setItem(
      "chord.waiting",
      JSON.stringify({ kid: { unread: true, note: "Fixed it", notice: null, at: Date.now() } }),
    );
    localStorage.setItem(
      KEY,
      JSON.stringify({ open: [entry(A, "lead"), entry(B, "kid")], active: "lead", waiting: true }),
    );
    loadRemembered();
    const unwatch = watchStops();
    vi.useFakeTimers();
    try {
      stop = reopen();
      const [lead] = forProject(A);
      const [kid] = forProject(B);
      expect(kid.unread).toBe(true);
      expect(kid.note).toBe("Fixed it");
      // The starter runs again, and is at rest.
      wake(lead.key);
      started(lead.key, "pty-lead", "lead");
      flushSync();
      expect(childrenOf(lead)).toEqual([kid]);
      expect(unheard(lead)).toEqual([]);
      // Seen, it stays as any row from before the restart does.
      kid.unread = false;
      flushSync();
      await vi.advanceTimersByTimeAsync(PUT_AWAY_AFTER * 2);
      expect(forProject(B)).toEqual([kid]);
      expect(kid.status).toBe("dormant");
    } finally {
      unwatch();
      vi.useRealTimers();
    }
  });

  it("puts the one that was on screen back on screen", () => {
    onRecord([entry(A, "one"), entry(A, "two")], "one");
    stop = reopen();
    expect(activeSession()?.id).toBe("one");
  });

  it("opens no session when the one on screen was another project's", () => {
    onRecord([entry(A, "one"), entry(A, "two"), entry(B, "three")], "three");
    stop = reopen();
    expect(sessions.active).toBeNull();
  });

  it("opens no session when none was on screen", () => {
    onRecord([entry(A, "one"), entry(A, "two")], null);
    stop = reopen();
    expect(sessions.active).toBeNull();
    flushSync();
    expect(record().active).toBeNull();
  });

  it("brings back the name a session had", () => {
    sessions.names.one = "the refactor";
    onRecord([entry(A, "one")], null);
    stop = reopen();
    expect(forProject(A)[0].title).toBe("the refactor");
  });

  it("brings back the orchestrator folder's sessions once it is known, though it is not an open project", async () => {
    const ORCHESTRATOR = "/home/ada/.chord/orchestrator";
    onRecord([entry(ORCHESTRATOR, "conductor"), entry("/gone", "one"), entry(A, "two")], null);
    let know: (dir: string | null) => void = () => {};
    stop = reopen(new Map(), new Promise((resolve) => (know = resolve)));
    expect(sessions.all.map((session) => session.id)).toEqual(["two"]);
    // Kept on record while the folder is not known yet.
    flushSync();
    expect(record().open.map((kept) => kept.id).sort()).toEqual(["conductor", "one", "two"]);
    know(ORCHESTRATOR);
    await Promise.resolve();
    await Promise.resolve();
    expect(sessions.all.map((session) => session.id)).toEqual(["two", "conductor"]);
    flushSync();
    expect(record().open.map((kept) => kept.id).sort()).toEqual(["conductor", "two"]);
  });

  it("brings back chats once the chats folder is known, the chat on screen in front", async () => {
    const ORCHESTRATOR = "/home/ada/.chord/orchestrator";
    const CHATS = "/home/ada/.chord/chats";
    onRecord([entry(CHATS, "chat"), entry(ORCHESTRATOR, "conductor"), entry("/gone", "one"), entry(A, "two")], "chat");
    workspace.active = CHATS;
    let knowFolder: (dir: string | null) => void = () => {};
    let knowChats: (dir: string | null) => void = () => {};
    stop = reopen(
      new Map(),
      new Promise((resolve) => (knowFolder = resolve)),
      new Promise((resolve) => (knowChats = resolve)),
    );
    expect(sessions.all.map((session) => session.id)).toEqual(["two"]);
    knowFolder(ORCHESTRATOR);
    await Promise.resolve();
    await Promise.resolve();
    // A session in a folder not open stays on record while the chats
    // folder is not known yet: it may be a chat.
    flushSync();
    expect(record().open.map((kept) => kept.id).sort()).toEqual(["chat", "conductor", "one", "two"]);
    knowChats(CHATS);
    await Promise.resolve();
    await Promise.resolve();
    expect(sessions.all.map((session) => session.id)).toEqual(["two", "conductor", "chat"]);
    expect(activeSession()?.id).toBe("chat");
    flushSync();
    expect(record().open.map((kept) => kept.id).sort()).toEqual(["chat", "conductor", "two"]);
  });

  it("leaves out a session whose project is not open", () => {
    onRecord([entry("/gone", "one"), entry(A, "two")], null);
    stop = reopen();
    expect(sessions.all.map((session) => session.id)).toEqual(["two"]);
  });

  it("keeps a row that never started on the record", () => {
    onRecord([entry(A, "one"), entry(A, "two")], "two");
    stop = reopen();
    flushSync();
    expect(record().open.map((item) => item.id)).toEqual(["one", "two"]);
  });

  it("hands what an earlier version kept under a folder to the one Codex session that was open there", () => {
    conductor.started = {
      [A]: [{ id: "kid", project: B, worktree: null, agent: "codex", name: null }],
    };
    onRecord([{ ...entry(A, "codex-a"), agent: "codex" }, entry(A, "claude-a")], null);
    stop = reopen();
    const back = forProject(A).find((session) => session.id === "codex-a")!;
    // A session from before there were tokens comes back under a token of
    // its own, never its id, and what the folder held is its.
    expect(back.token).not.toBe("codex-a");
    expect(sessions.tokens["codex-a"]?.token).toBe(back.token);
    expect(conductor.started[back.token].map((known) => known.id)).toEqual(["kid"]);
    expect(startedFor(sessions.all.find((session) => session.id === "claude-a")!.key)).toBeNull();
    const other = forProject(A).find((session) => session.id === "claude-a")!;
    expect(conductor.started[other.token]).toBeUndefined();
  });

  it("reads a corrupt record as nothing open", () => {
    localStorage.setItem(KEY, "{not json");
    stop = reopen();
    expect(sessions.all).toEqual([]);
  });

  it("drops entries it cannot read and keeps the rest", () => {
    onRecord([{ project: A, id: 7 }, entry(A, "two")], null);
    stop = reopen();
    expect(sessions.all.map((session) => session.id)).toEqual(["two"]);
  });
});

describe("waking", () => {
  it("starts a dormant row as a resumed session", () => {
    localStorage.setItem(
      KEY,
      JSON.stringify({
        open: [{ project: A, id: "one", agent: "claude-code", startIn: null, model: null }],
        active: null,
      }),
    );
    stop = reopen();
    const session = forProject(A)[0];
    expect(statusLabel(session)).toBe("was open, starts when selected");
    wake(session.key);
    expect(session.status).toBe("starting");
    expect(session.resumedFrom).toBe("one");
  });

  it("leaves a row that is already going alone", () => {
    const session = live(A, "one");
    wake(session.key);
    expect(session.status).toBe("running");
  });
});

describe("a record from before the app ended without warning", () => {
  type Link = { from: string | null; back: string | null; took: string | null };
  const entry = (id: string, more: object = {}) => ({ project: A, id, agent: "claude-code", startIn: null, model: null, ...more });
  const onRecord = (open: object[], active: string | null, version: string | null = "1.0.0-beta.49") =>
    localStorage.setItem(KEY, JSON.stringify({ open, active, ...(version === null ? {} : { version }) }));
  /** What the core holds: every id under one token, taken up in order. */
  const store = async (ids: string[], links: Record<string, Link>, detached: Record<string, string> = {}) => {
    const { emptySessionStore } = await import("$lib/sessionStore");
    const data = {
      ...emptySessionStore(),
      mine: { [A]: ids },
      tokens: Object.fromEntries(ids.map((id) => [id, { token: "one", project: A }])),
      continuations: links,
      desktop: { rows: { open: [] }, waiting: {}, detached },
    };
    takeStoredContinuations(null, data);
    Object.assign(sessions.tokens, data.tokens);
    Object.assign(sessions.mine, data.mine);
  };
  const history = (times: Record<string, number>) => {
    sessions.history[A] = Object.entries(times).map(([id, modified]) => ({ id, agent: "claude-code" as const, account: null, title: null, modified, size: 1 }));
    takeListedTranscripts(A, Object.keys(times), times);
  };
  const after = (from: string): Link => ({ from, back: null, took: from });
  const ids = () => forProject(A).map((row) => row.id);

  beforeEach(async () => {
    const { resetGoingOn } = await import("$lib/goingOn.svelte");
    localStorage.clear();
    resetGoingOn();
  });

  it("brings a row back on the conversation its session went on to, on screen as it was", async () => {
    await store(["a", "b", "c"], { b: after("a"), c: after("b") });
    onRecord([entry("a", { active: 5000 }), entry("other")], "a");
    stop = reopen();
    flushSync();
    expect(ids()).toEqual(["c", "other"]);
    expect(activeSession()?.id).toBe("c");
    expect(forProject(A)[0].detached).toBeUndefined();
    history({ a: 5, b: 6, c: 7 });
    expect(everyPast(A)).toEqual([]);
  });

  describe("held by what limits either conversation", () => {
    const limits = () => Promise.all([import("$lib/readsOnly.svelte"), import("$lib/sessionModes"), import("$lib/integrated.svelte")]);
    beforeEach(async () => {
      const [{ resetReadsOnly }, { resetModes }] = await limits();
      resetReadsOnly();
      resetModes();
    });

    it.each([[true, false], [false, true]])("comes back reading only (first %s, then %s)", async (first, then) => {
      const [{ turnedByHand }, { keepMode, modeOf }, { readsOnlyNext }] = await limits();
      turnedByHand("gone-a", "a", first, false);
      turnedByHand("gone-b", "b", then, false);
      keepMode("a", first ? "plan" : "auto", true);
      keepMode("b", then ? "plan" : "auto", true);
      await store(["a", "b"], { b: after("a") });
      onRecord([entry("a", { active: 5000 })], "a");
      stop = reopen();
      expect(ids()).toEqual(["b"]);
      expect(readsOnlyNext(forProject(A)[0])).toBe(true);
      expect(modeOf("b")).toBe("plan");
    });

    it("moves on later reading only", async () => {
      const [{ turnedByHand }, , { readsOnlyNext }] = await limits();
      turnedByHand("gone-b", "b", true, false);
      await store(["a", "b"], {});
      onRecord([entry("a", { active: 5000 })], "a");
      stop = reopen();
      history({ a: 5, b: 6 });
      flushSync();
      await vi.waitFor(() => expect(ids()).toEqual(["b"]));
      expect(readsOnlyNext(forProject(A)[0])).toBe(true);
    });
  });

  it("takes up the current conversation of a session that ran", async () => {
    await store(["a", "b"], { b: after("a") });
    onRecord([entry("a", { ran: true })], null);
    stop = reopen();
    expect(ids()).toEqual(["b"]);
  });

  it("keeps what is still unread of the row", async () => {
    await store(["a", "b"], { b: after("a") });
    localStorage.setItem(KEY, JSON.stringify({ open: [entry("a")], active: null, waiting: true, version: "1.0.0-beta.49" }));
    localStorage.setItem("chord.waiting", JSON.stringify({ a: { unread: true, note: "Done", notice: null, at: 5000 } }));
    loadRemembered();
    stop = reopen();
    expect(forProject(A)[0]).toMatchObject({ id: "b", unread: true, note: "Done" });
  });

  it("waits for a turn since, where no link says what followed", async () => {
    await store(["a", "b"], {});
    onRecord([entry("a", { active: 5000 })], "a");
    stop = reopen();
    flushSync();
    expect(ids()).toEqual(["a"]);
    history({ a: 5, b: 6 });
    flushSync();
    await vi.waitFor(() => expect(ids()).toEqual(["b"]));
    expect(everyPast(A)).toEqual([]);
  });

  it("leaves a row whose own conversation had the last turn", async () => {
    await store(["a", "b"], {});
    onRecord([entry("b", { active: 9000 })], "b");
    stop = reopen();
    history({ a: 5, b: 9 });
    flushSync();
    await Promise.resolve();
    expect(ids()).toEqual(["b"]);
    expect(everyPast(A)).toEqual([]);
  });

  describe("as its row starts", () => {
    const stored = (last: number) => ({ agent: "claude-code", account: null, last, began: null });
    const wokenRow = () => {
      const row = forProject(A)[0];
      wake(row.key);
      return row;
    };
    const start = (key: string) => launch(key, 80, 24, () => {});

    beforeEach(() => {
      settling.asked.length = 0;
      spawned.length = 0;
      settling.answer = () => Promise.reject(new Error("no such method: settle_row"));
    });

    it("starts at once, with nothing asked, where the links are whole", async () => {
      await store(["a", "b"], { b: after("a") });
      onRecord([entry("b", { ran: true })], null);
      stop = reopen();
      expect(await start(wokenRow().key)).toBe(true);
      expect(settling.asked).toEqual([]);
      expect(spawned.map((one) => one.session)).toEqual(["b"]);
    });

    it("waits for the core to say which conversation it has, and starts that one", async () => {
      await store(["a", "b", "c"], { b: after("a"), c: after("a") });
      onRecord([entry("b", { ran: true })], null);
      let say = (_answer: unknown) => {};
      settling.answer = () => new Promise((resolve) => (say = resolve));
      stop = reopen();
      const row = wokenRow();
      const starting = start(row.key);
      await vi.waitFor(() => expect(settling.asked).toEqual([{ session: "b", byHand: false }]));
      expect(spawned).toEqual([]);
      expect(row.status).toBe("starting");
      say({ current: "c", conversations: { a: stored(1), b: stored(2), c: stored(3) } });
      expect(await starting).toBe(true);
      expect(spawned.map((one) => one.session)).toEqual(["c"]);
      expect(row.id).toBe("c");
    });

    it("starts the one the core says in the narrower mode of the two", async () => {
      const { keepMode, resetModes } = await import("$lib/sessionModes");
      resetModes();
      keepMode("b", "plan", true);
      keepMode("c", "acceptEdits", true);
      await store(["a", "b", "c"], { b: after("a"), c: after("a") });
      onRecord([entry("b", { ran: true })], null);
      settling.answer = async () => ({ current: "c", conversations: { a: stored(1), b: stored(2), c: stored(3) } });
      stop = reopen();
      expect(await start(wokenRow().key)).toBe(true);
      expect(spawned).toMatchObject([{ session: "c", mode: "plan" }]);
    });

    it.each([
      ["shut down by itself", false, { clean: true, code: 0 }, null],
      ["hung up on", false, { clean: false, code: 129 }, null],
      ["killed", false, { clean: false, code: 137 }, "acceptEdits"],
      ["shut down by itself, on an older core", true, { clean: true, code: 0 }, "acceptEdits"],
    ])("holds a terminal it moved to the mode it ran in, then goes by how it ended: %s", async (_how, older, end, left) => {
      const { keepMode, modeOf, mostOf, resetModes } = await import("$lib/sessionModes");
      resetModes();
      onTestFinished(() => { takenUp.older = false; resetModes(); });
      takenUp.older = older;
      keepMode("b", "acceptEdits", true);
      await store(["a", "b", "c"], { b: after("a"), c: after("a") });
      onRecord([entry("b", { ran: true })], null);
      settling.answer = async () => ({ current: "c", conversations: { a: stored(1), b: stored(2), c: stored(3) } });
      stop = reopen();
      const row = wokenRow();
      expect(await start(row.key)).toBe(true);
      expect(spawned).toMatchObject([{ session: "c", mostMode: "acceptEdits" }]);
      expect(spawned[0].mode).toBeUndefined();
      expect([modeOf("c"), mostOf("c")]).toEqual([null, "acceptEdits"]);
      expect(ended({ id: row.ptyId!, stopped: false, ...end })).toBe(true);
      expect([modeOf("c"), mostOf("c")]).toEqual([null, left]);
    });

    it("stays at rest, and starts nothing, where the core does not answer in time or cannot say", async () => {
      vi.useFakeTimers();
      try {
        await store(["a", "b"], {});
        onRecord([entry("a", { ran: true })], null);
        settling.answer = () => new Promise(() => {});
        stop = reopen();
        const row = wokenRow();
        const starting = start(row.key);
        await vi.advanceTimersByTimeAsync(5_000);
        expect(await starting).toBe(false);
        expect(row).toMatchObject({ status: "dormant", id: "a" });
        expect(statusMessage(row)).toContain("could not tell which conversation");
        settling.answer = () => Promise.reject(new Error("the conversation b could not be read"));
        const again = start(wokenRow().key);
        await vi.advanceTimersByTimeAsync(5_000);
        expect(await again).toBe(false);
        expect(row.status).toBe("dormant");
        expect(spawned).toEqual([]);
        settling.answer = async () => ({ current: "a", conversations: { a: stored(2), b: stored(1) } });
        expect(await start(wokenRow().key)).toBe(true);
        expect(spawned.map((one) => one.session)).toEqual(["a"]);
      } finally {
        vi.useRealTimers();
      }
    });

    it("starts on the row only when asked after the latest conversation could not be read", async () => {
      vi.useFakeTimers();
      try {
        await store(["a", "b"], {});
        onRecord([entry("a", { ran: true })], null);
        stop = reopen();
        const row = wokenRow();
        const starting = start(row.key);
        await vi.advanceTimersByTimeAsync(5_000);
        expect(await starting).toBe(false);
        startHere(row.key);
        const chosen = start(row.key);
        await vi.advanceTimersByTimeAsync(5_000);
        expect(await chosen).toBe(true);
        expect(settling.asked).toHaveLength(1);
        expect(spawned.map(one => one.session)).toEqual(["a"]);
        expect(ids()).toEqual(["a"]);
      } finally {
        vi.useRealTimers();
      }
    });

    it.each(["mode", "reads"])("keeps the limit of another possible latest conversation on explicit resume (%s)", async (how) => {
      vi.useFakeTimers();
      const { keepMode, resetModes } = await import("$lib/sessionModes");
      const { turnedByHand, readsOnlyByHand, resetReadsOnly } = await import("$lib/readsOnly.svelte");
      try {
        keepMode("a", "bypassPermissions", true);
        if (how === "mode") keepMode("b", "plan", true);
        else turnedByHand("other", "b", true, false);
        await store(["a", "b"], {});
        onRecord([entry("a", { ran: true })], null);
        stop = reopen();
        const row = wokenRow();
        const starting = start(row.key);
        await vi.advanceTimersByTimeAsync(5_000);
        expect(await starting).toBe(false);
        startHere(row.key);
        const chosen = start(row.key);
        await vi.advanceTimersByTimeAsync(5_000);
        expect(await chosen).toBe(true);
        if (how === "mode") expect(spawned).toMatchObject([{ session: "a", mode: "plan" }]);
        else expect(readsOnlyByHand(row.key, "a")).toBe(true);
      } finally {
        resetModes();
        resetReadsOnly();
        vi.useRealTimers();
      }
    });

    it("starts by itself once the history says which conversation it has", async () => {
      vi.useFakeTimers();
      try {
        await store(["a", "b"], {});
        onRecord([entry("a", { ran: true, active: 5000 })], null);
        stop = reopen();
        const row = wokenRow();
        const starting = start(row.key);
        await vi.advanceTimersByTimeAsync(5_000);
        expect(await starting).toBe(false);
        expect(statusMessage(row)).toContain("could not tell which conversation");
        history({ a: 5, b: 6 });
        flushSync();
        await vi.advanceTimersByTimeAsync(0);
        expect(row.status).toBe("starting");
        expect(statusMessage(row)).not.toContain("could not tell");
        expect(await start(row.key)).toBe(true);
        expect(spawned.map((one) => one.session)).toEqual(["b"]);
      } finally {
        vi.useRealTimers();
      }
    });

    it("waits for the history where the core refuses the question at once", async () => {
      await store(["a", "b"], {});
      onRecord([entry("a", { ran: true, active: 5000 })], null);
      stop = reopen();
      const row = wokenRow();
      const starting = start(row.key);
      await vi.waitFor(() => expect(settling.asked).toHaveLength(1));
      await new Promise((resolve) => setImmediate(resolve));
      expect(row.status).toBe("starting");
      history({ a: 5, b: 6 });
      flushSync();
      expect(await starting).toBe(true);
      expect(spawned.map((one) => one.session)).toEqual(["b"]);
    });

    it("starts the later one the history lists where the core did not read it", async () => {
      await store(["a", "b"], {});
      onRecord([entry("a", { ran: true })], null);
      settling.answer = async () => {
        history({ a: 1, b: 2 });
        return { current: "a", conversations: { a: stored(1) } };
      };
      stop = reopen();
      expect(await start(wokenRow().key)).toBe(true);
      expect(spawned.map((one) => one.session)).toEqual(["b"]);
    });

    it("starts at once where the later conversation was archived", async () => {
      await store(["a", "b"], {});
      sessions.mine[A] = ["a"];
      takeStoredContinuations(null, {
        ...(await import("$lib/sessionStore")).emptySessionStore(),
        mine: { [A]: ["a"] },
        tokens: { a: { token: "one", project: A }, b: { token: "one", project: A } },
        continuations: {},
      });
      onRecord([entry("a", { ran: true })], null);
      stop = reopen();
      expect(await start(wokenRow().key)).toBe(true);
      expect(settling.asked).toEqual([]);
      expect(spawned.map((one) => one.session)).toEqual(["a"]);
    });

    it("starts one of two rows whose links are whole, and leaves the other its token", async () => {
      await store(["a", "b"], { b: after("a") });
      onRecord([entry("a", { ran: true }), entry("b", { ran: true })], null);
      settling.answer = async () => ({ current: "b", conversations: { a: stored(1), b: stored(2) } });
      stop = reopen();
      const [older, newer] = forProject(A);
      expect([older.id, newer.id]).toEqual(["a", "b"]);
      wake(newer.key);
      expect(await start(newer.key)).toBe(true);
      wake(older.key);
      expect(await start(older.key)).toBe(false);
      expect(spawned.map((one) => one.session)).toEqual(["b"]);
      expect(statusMessage(older)).toContain("went on in another row");
      expect(older.token).toBe("one");
      flushSync();
      await Promise.resolve();
      expect(older.status).toBe("dormant");
    });

    it("stays at rest where another row has the conversation the session is on", async () => {
      await store(["a", "b"], {});
      onRecord([entry("a", { ran: true }), entry("b", { ran: true })], null);
      settling.answer = async () => ({ current: "b", conversations: { a: stored(1), b: stored(2) } });
      stop = reopen();
      const row = wokenRow();
      expect(row.id).toBe("a");
      expect(await start(row.key)).toBe(false);
      expect(statusMessage(row)).toContain("went on in another row");
      expect(spawned).toEqual([]);
    });
  });

  it("brings a row opened by hand back on the conversation it went on to itself", async () => {
    await store(["a", "b", "c"], { b: after("a"), c: after("a") }, { a: "one", c: "one" });
    onRecord([entry("a", { detached: true, active: 5000 })], "a");
    stop = reopen();
    history({ a: 5, b: 6, c: 7 });
    flushSync();
    await vi.waitFor(() => expect(ids()).toEqual(["c"]));
    expect(everyPast(A).map((one) => one.id)).toEqual(["b"]);
  });

  it("leaves a row the user opened by hand where it is", async () => {
    await store(["a", "b"], { b: after("a") }, { a: "one" });
    onRecord([entry("a", { detached: true })], "a");
    stop = reopen();
    history({ a: 5, b: 6 });
    flushSync();
    await Promise.resolve();
    expect(ids()).toEqual(["a"]);
    expect(everyPast(A).map((one) => one.id)).toEqual(["b"]);
  });

  it("leaves a row gone back to a whole conversation on that one", async () => {
    await store(["a", "b"], { b: { from: null, back: null, took: "a" }, a: { from: null, back: "b", took: "b" } });
    onRecord([entry("a", { active: 5000 })], "a");
    stop = reopen();
    history({ a: 5, b: 6 });
    flushSync();
    await Promise.resolve();
    expect(ids()).toEqual(["a"]);
    expect(everyPast(A)).toEqual([]);
  });

  it("makes no second row where the current conversation is on record too", async () => {
    await store(["a", "b"], { b: after("a") });
    onRecord([entry("a"), entry("b")], "b");
    stop = reopen();
    expect(ids()).toEqual(["b"]);
  });
});

describe("a project on another machine", () => {
  const R = "chord://lab/srv/x";
  const entry = (project: string, id: string) => ({
    project,
    id,
    agent: "claude-code",
    startIn: null,
    model: null,
  });

  /** Restores a workspace of A and R with R in front, and its sessions. */
  async function restoring(active: string, front: string) {
    resetWorkspace();
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({ open: [A, R], active: front }),
    );
    localStorage.setItem(
      KEY,
      JSON.stringify({ open: [entry(A, "here"), entry(R, "there")], active }),
    );
    const arriving = await restore();
    stop = reopen(arriving);
    flushSync();
    return () => Promise.all(arriving.values());
  }

  it("does not hold up the sessions here, and keeps its own on record", async () => {
    const arrived = await restoring("here", A);
    expect(sessions.all.map((session) => session.id)).toEqual(["here"]);
    expect(activeSession()?.id).toBe("here");
    expect(record().open.map((item) => item.id)).toEqual(["here", "there"]);
    host.release(true);
    await arrived();
    flushSync();
    expect(forProject(R).map((session) => session.id)).toEqual(["there"]);
    expect(record().open.map((item) => item.id)).toEqual(["here", "there"]);
    expect(activeSession()?.id).toBe("here");
  });

  it("puts the session that was on screen back when its project arrives", async () => {
    const arrived = await restoring("there", R);
    // The project here is in front meanwhile; the one on screen stays on
    // record as the one to come back to.
    expect(workspace.active).toBe(A);
    expect(record().active).toBe("there");
    host.release(true);
    await arrived();
    flushSync();
    expect(workspace.active).toBe(R);
    expect(activeSession()?.id).toBe("there");
    expect(record().active).toBe("there");
  });

  it("starts nothing in the project in front while the one on screen waits", async () => {
    const arrived = await restoring("there", R);
    expect(workspace.active).toBe(A);
    expect(sessions.active).toBeNull();
    expect(forProject(A).map((session) => session.status)).toEqual(["dormant"]);
    host.release(true);
    await arrived();
    flushSync();
    expect(activeSession()?.id).toBe("there");
    expect(forProject(A).map((session) => session.status)).toEqual(["dormant"]);
  });

  it("keeps the session while its machine is away and restores it on return", async () => {
    const arrived = await restoring("there", R);
    host.release(null);
    await vi.waitFor(() => expect(workspace.offline).toEqual([R]));
    flushSync();
    expect(record().open.map((item) => item.id)).toContain("there");
    retryProjects("chord://lab");
    host.release(true);
    await arrived();
    flushSync();
    expect(workspace.active).toBe(A);
    expect(activeSession()).toBeNull();
    expect(record().active).toBe("there");
  });

  it("opens no session when the one on screen cannot come back", async () => {
    const arrived = await restoring("there", R);
    host.release(false);
    await arrived();
    flushSync();
    expect(workspace.active).toBe(A);
    expect(sessions.active).toBeNull();
  });

  it("opens no session when none was on screen and its project is on another machine", async () => {
    resetWorkspace();
    localStorage.setItem(
      "chord.workspace",
      JSON.stringify({ open: [A, R], active: R }),
    );
    localStorage.setItem(
      KEY,
      JSON.stringify({ open: [entry(A, "here")], active: null }),
    );
    const arriving = await restore();
    stop = reopen(arriving);
    flushSync();
    expect(workspace.active).toBe(A);
    expect(sessions.active).toBeNull();
    host.release(false);
    await Promise.all(arriving.values());
    flushSync();
    expect(workspace.active).toBe(A);
    expect(sessions.active).toBeNull();
  });

  it("keeps a session picked while it waited across a quit", async () => {
    await restoring("there", R);
    select(forProject(A)[0].key);
    flushSync();
    expect(record().active).toBe("here");
    // Quit before the host answers, and start again.
    stop();
    resetSessions();
    resetWorkspace();
    const arriving = await restore();
    stop = reopen(arriving);
    flushSync();
    expect(workspace.active).toBe(A);
    expect(activeSession()?.id).toBe("here");
    host.release(true);
    await Promise.all(arriving.values());
    flushSync();
    expect(workspace.active).toBe(A);
    expect(activeSession()?.id).toBe("here");
  });

  it("takes its sessions off the record when it cannot be described", async () => {
    const arrived = await restoring("here", A);
    host.release(false);
    await arrived();
    flushSync();
    expect(sessions.all.map((session) => session.id)).toEqual(["here"]);
    expect(record().open.map((item) => item.id)).toEqual(["here"]);
  });
});

describe("an Antigravity CLI session, which has an id only once prompted", () => {
  const AGY = "antigravity" as HarnessId;

  it("starts with no id, takes the one its hooks find, and is kept with it", async () => {
    stop = reopen();
    const row = create(A, null, AGY);
    started(row.key, "pty-agy", null);
    flushSync();
    // Never prompted, it is on record to come back as a new conversation.
    expect(record().open).toEqual([expect.objectContaining({ id: null, agent: AGY })]);
    expect(statusMessage(row)).toBe("Running.");
    identified("pty-agy", "c-1", null);
    flushSync();
    expect(record().open).toEqual([expect.objectContaining({ id: "c-1", agent: AGY })]);
    ended({ id: "pty-agy", code: 0, clean: true });
    expect(statusMessage(byKey(row.key)!)).toBe("The session ended.");
  });

  it("says plainly that one ended before its first prompt has nothing to resume", () => {
    const row = create(A, null, AGY);
    started(row.key, "pty-agy", null);
    ended({ id: "pty-agy", code: 0, clean: true });
    expect(statusMessage(byKey(row.key)!)).toBe(
      "The session ended before its first prompt, so it has no conversation to resume.",
    );
  });

  it("comes back after a restart resuming its conversation, or starting a new one where it had none", async () => {
    localStorage.setItem(
      KEY,
      JSON.stringify({
        open: [
          { project: A, id: "c-1", agent: AGY, startIn: null, model: null },
          { project: A, id: null, agent: AGY, startIn: null, model: null },
        ],
        active: null,
      }),
    );
    stop = reopen();
    const [kept, fresh] = forProject(A);
    expect(kept.id).toBe("c-1");
    expect(statusMessage(kept)).toBe("Starts when selected.");
    expect(fresh.id).toBeNull();
    expect(fresh.status).toBe("dormant");
    expect(statusMessage(fresh)).toBe(
      "It was never prompted, so it has no conversation to resume: a new one starts when selected.",
    );
    spawned.length = 0;
    wake(kept.key);
    await launch(kept.key, 80, 24, () => {});
    wake(fresh.key);
    await launch(fresh.key, 80, 24, () => {});
    expect(spawned.map((options) => [options.agent, options.session])).toEqual([
      [AGY, "c-1"],
      [AGY, undefined],
    ]);
  });

  it("leaves a Codex session not yet identified off the record, as before", () => {
    stop = reopen();
    const row = create(A, null, "codex");
    started(row.key, "pty-codex", null);
    flushSync();
    expect(record().open).toEqual([]);
  });
});

describe("after the app restarts", () => {
  const entry = (project: string, id: string, more: object = {}) => ({
    project,
    id,
    agent: "claude-code",
    startIn: null,
    model: null,
    ...more,
  });

  /** The record as the app left it, under a run of the app before this
      one unless it says. */
  function onRecord(open: object[], active: string | null, version = "0.9.4", run = "run-before") {
    localStorage.setItem(KEY, JSON.stringify({ open, active, version, run }));
  }

  /** The thread's quiet lines, in order. */
  const lines = (key: string) =>
    conversationOf(key).entries.flatMap((one) => (one.kind === "reread" ? [one.text] : []));

  /** What the record says ran, by id. */
  const ranOnRecord = () =>
    Object.fromEntries(
      (record().open as unknown as { id: string; ran?: boolean; cut?: boolean }[]).map((one) => [
        one.id,
        [one.ran, one.cut],
      ]),
    );

  beforeEach(() => {
    resetIntegrated();
    resetCutTurns();
    resetReconnect();
    app.version = "0.9.4";
    app.run = "run-now";
    app.updateRun = "run-before";
  });

  it("records which turns go on by themselves after an update: one at work, not one that asks", () => {
    stop = reopen();
    live(A, "idle");
    live(A, "busy").working = true;
    const asking = live(B, "asking");
    asking.working = true;
    asking.needs = "permission";
    flushSync();
    const goes = (record().open as unknown as { id: string; goes?: boolean }[]).map((one) => [one.id, one.goes]);
    expect(Object.fromEntries(goes)).toEqual({ idle: undefined, busy: true, asking: undefined });
  });

  /** Starts the terminal of a row on record whose turn was at work, and
      gives what it was started with to say. */
  async function promptAfter(more: object = { ran: true, cut: true, goes: true }) {
    onRecord([entry(A, "busy", more)], "busy");
    stop = reopen();
    const [busy] = forProject(A);
    const before = spawned.length;
    await decided();
    await launch(busy.key, 80, 24, () => {});
    expect(spawned).toHaveLength(before + 1);
    return { key: busy.key, prompt: spawned[before].prompt ?? null };
  }

  it("keeps an unread row through an update that resumes its turn", async () => {
    app.version = "0.9.5";
    onRecord([entry(A, "busy", { ran: true, cut: true, goes: true })], "busy");
    localStorage.setItem(KEY, JSON.stringify({ ...record(), waiting: true }));
    localStorage.setItem("chord.waiting", JSON.stringify({ busy: { unread: true, at: 1, note: null, notice: null } }));
    loadRemembered();
    stop = reopen();
    await decided();
    const [busy] = forProject(A);
    expect(busy.status).toBe("starting");
    await launch(busy.key, 80, 24, () => {});
    expect(spawned.at(-1)?.prompt).toContain(GO_ON);
    exact("busy", "prompt");
    expect(busy.unread).toBe(true);
  });

  it("has a turn an update cut go on by itself, and the row says so", async () => {
    app.version = "0.9.5";
    const { key, prompt } = await promptAfter();
    expect(prompt).toContain(GO_ON);
    byKey(key)!.working = true;
    flushSync();
    expect(updateNote(key)).toBe("Went on after the update");
  });

  it("holds the terminal on screen until it is known what it goes on with", async () => {
    app.version = "0.9.5";
    onRecord([entry(A, "busy", { ran: true, cut: true, goes: true })], "busy");
    stop = reopen();
    const [busy] = forProject(A);
    wake(busy.key);
    const before = spawned.length;
    await launch(busy.key, 80, 24, () => {});
    expect(spawned).toHaveLength(before + 1);
    expect(spawned[before].prompt).toContain(GO_ON);
  });

  it("has a terminal woken before its turn in the queue go on too, at once", async () => {
    app.version = "0.9.5";
    const goes = { ran: true, cut: true, goes: true };
    onRecord(["one", "two", "three", "four", "five"].map((id) => entry(A, id, goes)), null);
    stop = reopen();
    const rows = forProject(A);
    await decided();
    // The first ones are on their way up, and the rest wait their turn.
    expect(rows.map((row) => row.status)).toEqual(["starting", "starting", "starting", "dormant", "dormant"]);
    wake(rows[3].key);
    const before = spawned.length;
    await launch(rows[3].key, 80, 24, () => {});
    expect(spawned).toHaveLength(before + 1);
    expect(spawned[before].prompt).toContain(GO_ON);
    rows[3].working = true;
    flushSync();
    expect(updateNote(rows[3].key)).toBe("Went on after the update");
    expect(rows[4].status).toBe("dormant");
  });

  it("lets a terminal that waits for its turn start where the window stops bringing rows back", async () => {
    app.version = "0.9.5";
    const goes = { ran: true, cut: true, goes: true };
    onRecord(["one", "two", "three", "four"].map((id) => entry(A, id, goes)), null);
    stop = reopen();
    const last = forProject(A)[3];
    await decided();
    stop();
    wake(last.key);
    await launch(last.key, 80, 24, () => {});
    expect(last.status).toBe("running");
  });

  it("sends nothing after an end that was no update's, or for a turn that does not go on", async () => {
    // The same version again.
    expect((await promptAfter()).prompt).toBeNull();
    stop();
    resetSessions();
    // A crash, or a plain quit, with the newer version installed later.
    app.version = "0.9.5";
    for (const run of ["run-earlier", null]) {
      app.updateRun = run;
      const waits = await promptAfter();
      expect(waits.prompt).toBeNull();
      expect(updateNote(waits.key)).toBe("Stopped for the update");
      stop();
      resetSessions();
    }
    // A turn that waited on the user.
    app.updateRun = "run-before";
    expect((await promptAfter({ ran: true, cut: true })).prompt).toBeNull();
  });

  it("records which sessions here ran and which were on a turn, and not those at rest or on another machine", () => {
    stop = reopen();
    live(A, "idle");
    const busy = live(A, "busy");
    busy.working = true;
    const waiting = live(B, "waiting");
    waiting.needs = "permission";
    const there = create("chord://box/home/ada/api", "far");
    started(there.key, "chord://box#pty-1", "far");
    flushSync();
    const by = ranOnRecord();
    expect(by.idle).toEqual([true, undefined]);
    expect(by.busy).toEqual([true, true]);
    expect(by.waiting).toEqual([true, true]);
    expect(by.far).toEqual([undefined, undefined]);
  });

  it("records a session ended before the quit as not running", () => {
    stop = reopen();
    live(A, "done");
    flushSync();
    expect(ranOnRecord().done).toEqual([true, undefined]);
    ended({ id: "pty-done", code: 0, clean: true });
    flushSync();
    expect(ranOnRecord().done?.[0]).toBeUndefined();
  });

  it("records a running session with no id yet as having nothing to take up", () => {
    stop = reopen();
    const fresh = create(A, null, "antigravity" as HarnessId);
    started(fresh.key, "pty-agy", null);
    flushSync();
    expect(record().open).toEqual([expect.objectContaining({ id: null })]);
    expect((record().open as unknown as { ran?: boolean }[]).map((one) => one.ran)).toEqual([undefined]);
  });

  it("writes the core's run on the record once it is known", async () => {
    stop = reopen();
    live(A, "one");
    await vi.waitFor(() => expect((record() as unknown as { run?: string }).run).toBe("run-now"));
  });

  it("keeps the record as it was once the app ends, while the sessions it stops end", () => {
    stop = reopen();
    live(A, "one");
    flushSync();
    appEnding();
    ended({ id: "pty-one", code: 0, clean: true });
    flushSync();
    expect(record().open.map((one) => one.id)).toEqual(["one"]);
  });

  it("starts each session here that ran, and leaves the ones at rest to be selected", async () => {
    onRecord([entry(A, "ran", { ran: true }), entry(A, "rest"), entry(B, "cut", { ran: true, cut: true })], null);
    stop = reopen();
    const [ran, rest] = forProject(A);
    const [cut] = forProject(B);
    await decided();
    expect(ran.status).toBe("starting");
    expect(cut.status).toBe("starting");
    expect(rest.status).toBe("dormant");
    expect(updateNote(cut.key)).toBe("Stopped for the restart");
    expect(updateNote(ran.key)).toBeNull();
  });

  it("starts the one on screen first, then the rest a few at a time as each comes up", async () => {
    const ids = ["a", "b", "c", "d", "e"];
    onRecord(
      ids.map((id) => entry(A, id, { ran: true })),
      "e",
    );
    stop = reopen();
    const rows = forProject(A);
    const shown = rows.find((row) => row.id === "e")!;
    expect(activeSession()?.key).toBe(shown.key);
    await decided();
    const starting = () => rows.filter((row) => row.status === "starting").map((row) => row.id);
    // The one on screen does not wait its turn behind the rest.
    expect(starting()).toEqual(["a", "b", "c", "e"]);
    rows[0].status = "running";
    flushSync();
    await vi.waitFor(() => expect(starting()).toEqual(["b", "c", "e"]));
    shown.status = "running";
    flushSync();
    await vi.waitFor(() => expect(starting()).toEqual(["b", "c", "d"]));
  });

  it("goes on to the next where one is slow to come up", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      onRecord(
        ["a", "b", "c", "d"].map((id) => entry(A, id, { ran: true })),
        null,
      );
      stop = reopen();
      const rows = forProject(A);
      await decided();
      expect(rows[3].status).toBe("dormant");
      vi.advanceTimersByTime(10_000);
      expect(rows[3].status).toBe("starting");
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps on record what ran until it is taken up, so another end before then loses nothing", async () => {
    snapshots.answer = () => Promise.reject(new Error("Reconnecting to the core."));
    onRecord([entry(A, "talk", { kind: "integrated", handle: "h-talk", ran: true, cut: true })], null);
    stop = reopen();
    const [talk] = forProject(A);
    await decided();
    flushSync();
    expect(talk.status).toBe("dormant");
    expect(ranOnRecord().talk).toEqual([true, true]);
  });

  it("takes a conversation up again with a line in its thread, once the core says it runs it no longer", async () => {
    onRecord([entry(A, "talk", { kind: "integrated", handle: "h-talk", ran: true, cut: true })], null);
    stop = reopen();
    const [talk] = forProject(A);
    await decided();
    expect(talk.status).toBe("starting");
    expect(lines(talk.key)).toEqual(["Stopped for the restart"]);
    expect(updateNote(talk.key)).toBe("Stopped for the restart");
  });

  it("says the update where the app came back on a newer version", async () => {
    app.version = "0.9.5";
    onRecord([entry(A, "talk", { kind: "integrated", handle: "h-talk", ran: true, cut: true })], null);
    stop = reopen();
    const [talk] = forProject(A);
    await decided();
    expect(lines(talk.key)).toEqual(["Stopped for the update · restarted with Chord 0.9.5"]);
    expect(updateNote(talk.key)).toBe("Stopped for the update");
    flushSync();
    expect((JSON.parse(localStorage.getItem(KEY)!) as { version: string }).version).toBe("0.9.5");
  });

  it("says the restart where the app came back on an older version", async () => {
    app.version = "1.0.0";
    onRecord([entry(A, "talk", { kind: "integrated", handle: "h-talk", ran: true })], null, "1.0.1-beta.2");
    stop = reopen();
    const [talk] = forProject(A);
    await decided();
    expect(lines(talk.key)).toEqual(["Stopped for the restart"]);
  });

  it("tells a newer version from an older one, a release after its pre-releases", () => {
    expect(newerVersion("0.9.4", "0.9.5")).toBe("0.9.5");
    expect(newerVersion("0.9.10", "0.9.9")).toBeNull();
    expect(newerVersion("1.0.0-beta.4", "1.0.0")).toBe("1.0.0");
    expect(newerVersion("1.0.0", "1.0.0-beta.4")).toBeNull();
    expect(newerVersion("1.0.0-beta.4", "1.0.0-beta.10")).toBe("1.0.0-beta.10");
    expect(newerVersion("0.9.4", "0.9.4")).toBeNull();
    expect(newerVersion(null, "0.9.4")).toBeNull();
  });

  it("starts nothing when only the window was reloaded, and no longer keeps the claim", async () => {
    onRecord([entry(A, "ran", { ran: true })], null, "0.9.4", "run-now");
    stop = reopen();
    const [ran] = forProject(A);
    await decided();
    flushSync();
    expect(ran.status).toBe("dormant");
    expect(ranOnRecord().ran).toEqual([undefined, undefined]);
  });

  it("starts nothing where the core does not say its run", async () => {
    app.run = "";
    onRecord([entry(A, "ran", { ran: true })], null);
    stop = reopen();
    const [ran] = forProject(A);
    await decided();
    expect(ran.status).toBe("dormant");
  });

  it("does not start a row that had nothing to resume", async () => {
    onRecord([entry(A, null as unknown as string, { ran: true })], null);
    stop = reopen();
    const [fresh] = forProject(A);
    await decided();
    expect(fresh.status).toBe("dormant");
  });

  it("leaves a session on another machine to its daemon", async () => {
    onRecord([entry("chord://box/home/ada/api", "far", { ran: true })], null);
    workspace.open.push(repo("chord://box/home/ada/api"));
    stop = reopen();
    const [far] = forProject("chord://box/home/ada/api");
    await decided();
    expect(far.status).toBe("dormant");
  });
});

it("recovers the selected session, unsent words and local terminals without starting a process", async () => {
  resetShells();
  takenUp.ids.length = 0;
  const terminal = live(A, "local");
  const shell = createShell({ project: A, session: terminal.key });
  shellStarted(shell.key, "shell-id");
  const chat = create(A, "chat", "codex", null, null, null, null, null, "integrated");
  const link = linkFor(chat.key);
  link.draft = "unfinished words";
  link.opening = { handle: "starting", messages: ["one", "two"], busy: false };
  link.mentions = ["one.txt"];
  select(chat.key);
  const snapshot = recoverySnapshot();
  resetSessions();
  resetIntegrated();
  resetShells();
  const runs = spawned.length;
  stop = reopen(new Map(), null, null, snapshot);
  flushSync();
  expect(activeSession()?.id).toBe("chat");
  expect(linkFor(activeSession()!.key)).toMatchObject({ draft: "one\n\ntwo\n\nunfinished words", mentions: ["one.txt"], opening: null });
  expect(localStorage.getItem(KEY)).not.toContain("unfinished words");
  const back = forProject(A).find(row => row.id === "local")!;
  expect(await launch(back.key, 80, 24, () => {})).toBe(true);
  expect(terminals.all[0].session).toBe(back.key);
  expect(await launchShell(terminals.all[0].key, 80, 24, () => {})).toBe(true);
  expect(takenUp.ids).toEqual(["pty-local", "shell-id"]);
  expect(spawned.length).toBe(runs);
  resetShells();
});

it("keeps an ended terminal in front without making it eligible for automatic wake", () => {
  const row = live(A, "done");
  select(row.key);
  ended({ id: "pty-done", code: 0, clean: true });
  row.unread = false;
  const snapshot = recoverySnapshot();
  resetSessions();
  stop = reopen(new Map(), null, null, snapshot);
  expect(activeSession()).toMatchObject({ id: "done", status: "exited", exitCode: 0 });
});

it("retains rows and shells while a remote project is still connecting", () => {
  const project = "chord://lab/srv/x";
  const row = { project, id: "conv-7", agent: "claude-code", startIn: null, model: null, pty: "chord://lab#pty-7" };
  const shell = { project, owner: null, ptyId: "chord://lab#pty-9" };
  localStorage.setItem(KEY, JSON.stringify({ open: [row], active: null }));
  localStorage.setItem("chord.remoteShells", JSON.stringify([shell]));
  const arrivals = new Map([[project, new Promise<void>(() => {})]]);
  stop = reopen(arrivals);
  live(A, "local");
  flushSync();
  const snapshot = recoverySnapshot();
  stop();
  resetSessions();
  resetShells();
  stop = reopen(arrivals, null, null, snapshot);
  flushSync();
  expect(record().open).toContainEqual(row);
  expect(JSON.parse(localStorage.getItem("chord.remoteShells")!)).toEqual([shell]);
});

it("keeps image bytes out of the snapshot sent on every keystroke", () => {
  const chat = create(A, "images", "codex", null, null, null, null, null, "integrated");
  const link = linkFor(chat.key);
  link.images = [{ mediaType: "image/png", data: "attached-image-bytes" }];
  for (const draft of ["a", "ab"]) {
    link.draft = draft;
    expect(recoverySnapshot()).not.toContain("attached-image-bytes");
  }
  expect(JSON.parse(recoveryImages())).toContainEqual([chat.token, link.images]);
});
