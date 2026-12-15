import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { flushSync } from "svelte";
import type { SessionNews } from "$lib/core";
import { conductor, resetConductor } from "$lib/conductor.svelte";
import { going, resetGoingOn } from "$lib/goingOn.svelte";
import { launch, listenIntegrated, resetIntegrated } from "$lib/integrated.svelte";
import { tellPluginsOfSessions } from "$lib/sessionsTold.svelte";
import {
  agentNamed,
  create,
  ended,
  identified,
  launch as launchTerminal,
  renamed,
  reset as resetSessions,
  sessions,
  started,
  type Session,
} from "$lib/sessions.svelte";
import { fakeIntegrated, type FakeIntegrated } from "../fakeIntegrated";

// What plugins are told of a session once it runs: the name its row reads
// as and the id its starter goes by, each said when it changes.

const A = "/home/ada/dev/one";
const B = "/home/ada/dev/two";

let fake: FakeIntegrated;
let stop = () => {};
let stopListening = () => {};
const told: { project: string; sessions: SessionNews[] }[] = [];
const spawned: { name?: string; starter?: string }[] = [];
let fails = false;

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
    integratedStop: async (id: string) => fake.stop(id),
    onIntegratedEvent: async (handler: Parameters<FakeIntegrated["subscribe"]>[0]) => fake.subscribe(handler),
    projectInfo: async (path: string) => ({ path, name: "one", repository: path, isGit: true }),
    spawn: async (options: { name?: string; starter?: string }) => {
      spawned.push(options);
      return { ptyId: `pty-spawned-${spawned.length}`, sessionId: `spawned-${spawned.length}` };
    },
    pluginSessionsTold: async (project: string, news: SessionNews[]) => {
      told.push({ project, sessions: news });
      if (fails) throw new Error("unknown method");
    },
  };
  resetSessions();
  resetConductor();
  resetGoingOn();
  resetIntegrated();
  told.length = 0;
  spawned.length = 0;
  fails = false;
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
    expect(await said()).toEqual([]);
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

  it("goes on after a machine that does not take it", async () => {
    const row = live(A, "pty-1", "sid-1");
    fails = true;
    renamed(row.key, "One");
    expect(await said()).toHaveLength(1);
    fails = false;
    renamed(row.key, "Two");
    expect((await said())[0].sessions[0].name).toBe("Two");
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
      { project: A, sessions: [{ id: "kid-1", name: "Jitter", starter: "lead-2" }] },
      { project: B, sessions: [{ id: "kid-2", starter: "lead-2" }] },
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
});
