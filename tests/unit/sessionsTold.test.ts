import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { flushSync } from "svelte";
import type { SessionNews } from "$lib/core";
import { conductor, resetConductor } from "$lib/conductor.svelte";
import { askWhole, going, replacedBy, resetGoingOn, takesOverFrom } from "$lib/goingOn.svelte";
import { handleOf, launch, listenIntegrated, reattach, resetIntegrated, resumeWhole } from "$lib/integrated.svelte";
import { reset as resetWorkflows } from "$lib/workflows.svelte";
import { reconnect } from "$lib/reconnect.svelte";
import { tellPluginsOfSessions } from "$lib/sessionsTold.svelte";
import {
  agentNamed,
  close,
  create,
  ended,
  identified,
  launch as launchTerminal,
  renamed,
  reopened,
  reset as resetSessions,
  resumeWholeTerminal,
  sessions,
  started,
  titled,
  wake,
  type Session,
} from "$lib/sessions.svelte";
import { fakeIntegrated, type FakeIntegrated } from "../fakeIntegrated";

// What plugins are told of a session once it runs: the name its row reads
// as and the id its starter goes by, each said when it changes.

const A = "/home/ada/dev/one";
const B = "/home/ada/dev/two";
const HOST = "chord://box";

let fake: FakeIntegrated;
let stop = () => {};
let stopListening = () => {};
const told: { project: string; sessions: SessionNews[] }[] = [];
const spawned: { name?: string; starter?: string; continues?: string }[] = [];
let fails = false;
/** The ids the core does not know. */
const unknown = new Set<string>();

/** Lets what changed be said, and hands back what was, emptied. */
async function said() {
  flushSync();
  for (let turns = 0; turns < 5; turns += 1) await new Promise((resolve) => setTimeout(resolve, 0));
  return told.splice(0);
}

function live(project: string, ptyId: string, id: string): Session {
  const session = create(project, null, "claude-code", null, null, null, null, null, "terminal");
  started(session.key, ptyId, id);
  return session;
}

/** A session `starter` started, running. */
function kid(starter: Session, ptyId: string, id: string, project = A): Session {
  const session = live(project, ptyId, id);
  conductor.startedBy[session.key] = starter.token;
  conductor.started[starter.token] = [
    ...(conductor.started[starter.token] ?? []),
    { id, project, worktree: null, agent: "claude-code", name: null },
  ];
  return session;
}

/** The session goes on from its notes as the fresh conversation `to`. */
function goesOnAs(session: Session, to: string) {
  going.runs[session.key] = { from: session.id!, context: 400_000, briefing: null, spoken: false };
  identified(session.ptyId!, to, null);
}

beforeEach(async () => {
  localStorage.clear();
  fake = fakeIntegrated();
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
    integratedStart: async (options: Parameters<FakeIntegrated["start"]>[0]) => fake.start(options),
    integratedHistory: async (options: Parameters<FakeIntegrated["history"]>[0]) => fake.history(options),
    integratedSnapshot: async (id: string) => fake.snapshot(id),
    integratedStop: async (id: string) => fake.stop(id),
    onIntegratedEvent: async (handler: Parameters<FakeIntegrated["subscribe"]>[0]) => fake.subscribe(handler),
    kill: async () => {},
    goingOn: async () => ({ context: 400_000, idle: 9_000_000, goesOn: true, briefing: "The notes.", missing: false }),
    projectInfo: async (path: string) => ({ path, name: "one", repository: path, isGit: true }),
    spawn: async (options: { name?: string; starter?: string }) => {
      spawned.push(options);
      return { ptyId: `pty-spawned-${spawned.length}`, sessionId: `spawned-${spawned.length}` };
    },
    pluginSessionsTold: async (project: string, news: SessionNews[]) => {
      told.push({ project, sessions: news });
      if (fails) throw new Error("not connected");
      return news.map(({ id }) => id).filter((id) => !unknown.has(id));
    },
  };
  resetWorkflows();
  resetSessions();
  resetConductor();
  resetGoingOn();
  resetIntegrated();
  told.length = 0;
  spawned.length = 0;
  fails = false;
  unknown.clear();
  for (const host of Object.keys(reconnect.hosts)) delete reconnect.hosts[host];
  stopListening = await listenIntegrated();
  stop = tellPluginsOfSessions();
});

afterEach(() => {
  stop();
  stopListening();
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
});

describe("what plugins are told of a running session", () => {
  it("is its name once it has one, and again each time it is renamed", async () => {
    const row = live(A, "pty-1", "sid-1");
    expect(await said()).toEqual([{ project: A, sessions: [{ id: "sid-1", name: null }] }]);
    renamed(row.key, "Fix the cache");
    expect(await said()).toEqual([{ project: A, sessions: [{ id: "sid-1", name: "Fix the cache" }] }]);
    // A change that leaves the name as it is says nothing.
    row.working = true;
    row.unread = true;
    expect(await said()).toEqual([]);
    renamed(row.key, "Fix the stale cache");
    expect(await said()).toEqual([{ project: A, sessions: [{ id: "sid-1", name: "Fix the stale cache" }] }]);
  });

  it("is the name its agent gives it", async () => {
    const row = live(A, "pty-1", "sid-1");
    row.kind = "integrated";
    agentNamed(row.key, "Cache work");
    expect(await said()).toEqual([{ project: A, sessions: [{ id: "sid-1", name: "Cache work" }] }]);
  });

  it("is that nothing names it, once its name is gone", async () => {
    const row = live(A, "pty-1", "sid-1");
    titled(row.key, "Cache work");
    expect((await said())[0].sessions).toEqual([{ id: "sid-1", name: "Cache work" }]);
    titled(row.key, "Claude Code");
    expect(await said()).toEqual([{ project: A, sessions: [{ id: "sid-1", name: null }] }]);
  });

  it("is said again after a machine was away, though nothing changed since", async () => {
    const there = `${HOST}/srv/one`;
    const row = live(there, `${HOST}#pty-1`, "sid-1");
    const here = live(A, "pty-2", "sid-2");
    await said();
    // The call is lost as the connection goes, before the window hears so.
    fails = true;
    renamed(row.key, "One");
    expect(await said()).toHaveLength(1);
    fails = false;
    reconnect.hosts[HOST] = { state: "disconnected" };
    expect(await said()).toEqual([]);
    // Nothing is asked of it meanwhile, and the rest is said as ever.
    renamed(row.key, "Two");
    renamed(here.key, "Here");
    expect(await said()).toEqual([{ project: A, sessions: [{ id: "sid-2", name: "Here" }] }]);
    delete reconnect.hosts[HOST];
    expect(await said()).toEqual([{ project: there, sessions: [{ id: "sid-1", name: "Two" }] }]);
    row.working = true;
    expect(await said()).toEqual([]);
  });

  it("is said again once the core knows the session", async () => {
    const row = live(A, "pty-1", "sid-1");
    await said();
    // The run is being replaced, and the core knows no session by the id.
    unknown.add("sid-1");
    renamed(row.key, "One");
    expect(await said()).toHaveLength(1);
    unknown.clear();
    row.ptyId = "pty-2";
    expect(await said()).toEqual([{ project: A, sessions: [{ id: "sid-1", name: "One" }] }]);
    renamed(row.key, "One");
    expect(await said()).toEqual([]);
  });

  it("is what it went back to, where a name in between was lost", async () => {
    const row = live(A, "pty-1", "sid-1");
    renamed(row.key, "One");
    await said();
    fails = true;
    renamed(row.key, "Two");
    await said();
    fails = false;
    renamed(row.key, "One");
    expect(await said()).toEqual([{ project: A, sessions: [{ id: "sid-1", name: "One" }] }]);
  });

  it("is said with the start, in a terminal and as a conversation", async () => {
    const starter = live(A, "pty-1", "lead-1");
    const terminal = create(A, null, "claude-code", null, null, null, null, null, "terminal");
    conductor.startedBy[terminal.key] = starter.token;
    terminal.title = "Author: jitter";
    await launchTerminal(terminal.key, 80, 24, () => {});
    expect(spawned).toEqual([expect.objectContaining({ name: "Author: jitter", starter: "lead-1" })]);
    const chat = create(A, null, "claude-code", null, null, null, null, null, "integrated");
    chat.title = "Author: docs";
    await launch(chat.key);
    const start = fake.calls.find((call) => call.method === "start");
    expect(start).toMatchObject({ options: { name: "Author: docs" } });
  });
});

describe("a starter that goes on from its notes under a new id", () => {
  it("has the sessions it started told again under the new id, and keeps them", async () => {
    const lead = live(A, "pty-lead", "lead-1");
    const one = kid(lead, "pty-1", "kid-1");
    const two = kid(lead, "pty-2", "kid-2", B);
    renamed(one.key, "Jitter");
    await said();
    goesOnAs(lead, "lead-2");
    expect(await said()).toEqual([
      {
        project: A,
        sessions: [
          { id: "lead-2", name: null, continues: "lead-1" },
          { id: "kid-1", name: "Jitter", starter: "lead-2" },
        ],
      },
      { project: B, sessions: [{ id: "kid-2", name: null, starter: "lead-2" }] },
    ]);
    expect(conductor.startedBy[one.key]).toBe(lead.token);
    expect(conductor.startedBy[two.key]).toBe(lead.token);
    expect(sessions.tokens["lead-2"].token).toBe(lead.token);
  });

  it("has those that ended told again as ended, where each ran, and no other's", async () => {
    const lead = live(A, "pty-lead", "lead-1");
    const other = live(A, "pty-other", "other-1");
    const over = kid(lead, "pty-1", "kid-1");
    kid(other, "pty-2", "kid-2");
    renamed(over.key, "Jitter");
    ended({ id: "pty-1", code: 0, clean: true } as never);
    // One from before the app last started, with no row.
    conductor.started[lead.token].push({
      id: "kid-0",
      project: A,
      worktree: `${A}/.claude/worktrees/docs`,
      agent: "claude-code",
      name: "Docs",
    });
    await said();
    goesOnAs(lead, "lead-2");
    expect(await said()).toEqual([
      {
        project: A,
        sessions: [
          { id: "lead-2", name: null, continues: "lead-1" },
          { id: "kid-1", name: "Jitter", starter: "lead-2", ended: { cwd: A } },
          {
            id: "kid-0",
            name: "Docs",
            starter: "lead-2",
            ended: { cwd: `${A}/.claude/worktrees/docs`, madeWorktree: true },
          },
        ],
      },
    ]);
  });

  it("has those that ended on a machine that was away told once it is back", async () => {
    const there = `${HOST}/srv/one`;
    const lead = live(A, "pty-lead", "lead-1");
    const over = kid(lead, `${HOST}#pty-1`, "kid-1", there);
    ended({ id: `${HOST}#pty-1`, code: 0, clean: true } as never);
    expect(over.status).toBe("exited");
    await said();
    fails = true;
    goesOnAs(lead, "lead-2");
    expect((await said()).map(({ project }) => project).sort()).toEqual([A, there].sort());
    fails = false;
    reconnect.hosts[HOST] = { state: "disconnected" };
    await said();
    delete reconnect.hosts[HOST];
    const again = [{ project: there, sessions: [{ id: "kid-1", name: null, starter: "lead-2", ended: { cwd: there } }] }];
    expect(await said()).toEqual(again);
    lead.working = true;
    renamed(lead.key, "Lead");
    expect((await said()).map(({ project }) => project)).toEqual([A]);
  });

  it("keeps them when it was put away and is resumed under a new id", async () => {
    const lead = live(A, "pty-lead", "lead-1");
    const { token } = lead;
    const running = kid(lead, "pty-1", "kid-1");
    kid(lead, "pty-2", "kid-2");
    ended({ id: "pty-2", code: 0, clean: true } as never);
    close(lead.key);
    await said();
    expect(sessions.all.some((row) => row.key === lead.key)).toBe(false);
    // Opened again, its conversation is cold and large: it goes on fresh
    // from its notes, as the launch does it.
    const back = create(A, "lead-1", "claude-code", null, null, null, null, null, "terminal");
    expect(back.key).not.toBe(lead.key);
    expect(back.token).toBe(token);
    await launchTerminal(back.key, 80, 24, () => {});
    expect(spawned.at(-1)).not.toHaveProperty("session", "lead-1");
    expect(back.id).toBe("spawned-1");
    expect(spawned.at(-1)).toHaveProperty("continues", "lead-1");
    const news = (await said()).flatMap(({ sessions }) => sessions);
    expect(news).toContainEqual(expect.objectContaining({ id: "spawned-1", continues: "lead-1" }));
    expect(news).toContainEqual({ id: "kid-1", name: null, starter: "spawned-1" });
    expect(news).toContainEqual({ id: "kid-2", name: null, starter: "spawned-1", ended: { cwd: A } });
    expect(conductor.startedBy[running.key]).toBe(back.token);
    expect(conductor.started[back.token].map(({ id }) => id)).toEqual(["kid-1", "kid-2"]);
  });

  it("names the conversation it goes on from at the start of a conversation, and once it is resumed", async () => {
    const chat = create(A, "lead-1", "claude-code", null, null, null, null, null, "integrated");
    await launch(chat.key);
    const start = fake.calls.find((call) => call.method === "start");
    expect(start).toMatchObject({ options: { continues: "lead-1" } });
    expect((start as { options: { session?: string } }).options.session).toBeUndefined();
    // After a restart only the lineage tells, and a resume names it still.
    going.runs = {};
    going.lineage["lead-2"] = "lead-1";
    const back = live(A, "pty-2", "lead-2");
    expect((await said()).flatMap(({ sessions }) => sessions)).toContainEqual({
      id: "lead-2",
      name: null,
      continues: "lead-1",
    });
    // Its run is about to be replaced at its figure: until the fresh one is
    // up, the row goes on from what it did before.
    going.runs[back.key] = { from: "lead-2", context: 1, briefing: null, spoken: false };
    expect(await said()).toEqual([]);
  });
});

describe("a session that moves back to an id it had", () => {
  /** What was said of `id`, emptied. */
  async function saidOf(id: string) {
    return (await said()).flatMap(({ sessions }) => sessions).filter((news) => news.id === id);
  }

  it("names the fresh conversation it leaves to be resumed whole, and its sessions follow", async () => {
    const lead = live(A, "pty-lead", "lead-1");
    kid(lead, "pty-1", "kid-1");
    kid(lead, "pty-2", "kid-2");
    ended({ id: "pty-2", code: 0, clean: true } as never);
    goesOnAs(lead, "lead-2");
    await said();
    askWhole(lead.key);
    expect(takesOverFrom(lead.key, "lead-1")).toBe("lead-2");
    started(lead.key, "pty-lead-again", "lead-1");
    const news = (await said()).flatMap(({ sessions }) => sessions);
    expect(news).toContainEqual({ id: "lead-1", name: null, continues: "lead-2" });
    expect(news).toContainEqual({ id: "kid-1", name: null, starter: "lead-1" });
    expect(news).toContainEqual({ id: "kid-2", name: null, starter: "lead-1", ended: { cwd: A } });
    // A window that starts again still names it.
    stop();
    stop = tellPluginsOfSessions();
    expect(await saidOf("lead-1")).toEqual([{ id: "lead-1", name: null, continues: "lead-2" }]);
  });

  it("names the fresh conversation it went back from before its first message, and that one names it when undone", async () => {
    const lead = live(A, "pty-lead", "lead-1");
    goesOnAs(lead, "lead-2");
    expect(await saidOf("lead-2")).toEqual([{ id: "lead-2", name: null, continues: "lead-1" }]);
    replacedBy(lead.key, "lead-2", "lead-3");
    started(lead.key, "pty-back", "lead-3");
    expect(await saidOf("lead-3")).toEqual([{ id: "lead-3", name: null, continues: "lead-2" }]);
    replacedBy(lead.key, "lead-3", "lead-2");
    started(lead.key, "pty-undone", "lead-2");
    expect(await saidOf("lead-2")).toEqual([{ id: "lead-2", name: null, continues: "lead-3" }]);
    // A window that starts again still names it.
    stop();
    stop = tellPluginsOfSessions();
    expect(await saidOf("lead-2")).toEqual([{ id: "lead-2", name: null, continues: "lead-3" }]);
    going.runs = {};
    expect(takesOverFrom(null, "lead-2")).toBe("lead-3");
  });

  it("names the fresh conversation it leaves on the start of a terminal resumed whole", async () => {
    const lead = live(A, "pty-lead", "lead-1");
    goesOnAs(lead, "lead-2");
    ended({ id: "pty-lead", code: 0, clean: true } as never);
    expect(await resumeWholeTerminal(lead.key, "lead-1")).toBe(true);
    wake(lead.key);
    await launchTerminal(lead.key, 80, 24, () => {});
    expect(spawned.at(-1)).toMatchObject({ session: "lead-1", continues: "lead-2" });
  });

  it.each(["terminal", "integrated"] as const)("clears a manual detachment when the %s child resumes whole", async kind => {
    const { heldRowOf } = await import("$lib/sessionsHeld.svelte");
    const { openPast } = await import("$lib/sessions.svelte");
    sessions.tokens.first = { project: A, token: "kid" };
    sessions.tokens.fresh = { project: A, token: "kid" };
    going.lineage.fresh = "first";
    conductor.started.lead = [{ id: "fresh", project: A, worktree: null, agent: "claude-code", name: null }];
    const manual = openPast(A, { id: "first", title: null, agent: "claude-code", account: null, modified: 1, size: 1 });
    expect(heldRowOf(manual)).toMatchObject({ token: "kid", detached: true });
    close(manual.key);
    const child = reopened(A, "fresh", "claude-code", null, null, null, kind);
    going.runs[child.key] = { from: "first", context: 400_000, briefing: null, spoken: false, id: "fresh" };
    expect(await (kind === "terminal" ? resumeWholeTerminal(child.key, "first") : resumeWhole(child.key))).toBe(true);
    expect(heldRowOf(child)).toMatchObject({ token: "kid", conversation: "first", starter: "lead", detached: false });
  });

  it("keeps a reloaded integrated child attached while resuming its whole conversation", async () => {
    const { heldRowOf } = await import("$lib/sessionsHeld.svelte");
    const before = create(A, "first", "claude-code", null, null, null, null, null, "integrated");
    await launch(before.key);
    const handle = handleOf(before.key)!;
    const fresh = before.id!;
    expect(fresh).not.toBe("first");
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    conductor.started.lead = [{ id: fresh, project: A, worktree: null, agent: "claude-code", name: null }];
    const chat = reopened(A, fresh, "claude-code", null, null, null, "integrated");
    expect(await reattach(chat.key, handle, false)).toBe("up");
    going.runs[chat.key] = { from: "first", context: 400_000, briefing: null, spoken: false, id: fresh };
    going.lineage[fresh] = "first";
    expect(heldRowOf(chat).starter).toBe("lead");
    const resuming = resumeWhole(chat.key);
    expect(conductor.started.lead[0].id).toBe("first");
    expect(chat.id).toBe(fresh);
    expect(heldRowOf(chat).starter).toBeNull();
    expect(heldRowOf(chat).detached).not.toBe(true);
    expect(await resuming).toBe(true);
  });

  it("names the fresh conversation it leaves on the start of a conversation resumed whole", async () => {
    const chat = create(A, "lead-2", "claude-code", null, null, null, null, null, "integrated");
    going.runs[chat.key] = { from: "lead-1", context: 400_000, briefing: null, spoken: false, id: "lead-2" };
    chat.status = "dormant";
    expect(await resumeWhole(chat.key)).toBe(true);
    wake(chat.key);
    await launch(chat.key);
    const start = fake.calls.filter((call) => call.method === "start").at(-1);
    expect(start).toMatchObject({ options: { session: "lead-1", continues: "lead-2" } });
  });

  it("names the conversation it took the place of when it starts again", () => {
    const lead = live(A, "pty-lead", "lead-1");
    replacedBy(lead.key, "lead-1", "lead-2");
    going.runs = {};
    expect(takesOverFrom(lead.key, "lead-2")).toBe("lead-1");
    expect(takesOverFrom(null, "lead-2")).toBe("lead-1");
  });
});
