import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { flushSync } from "svelte";
import { handleOf, launch, listenIntegrated, resetIntegrated } from "$lib/integrated.svelte";
import { byKey, create, reset as resetSessions, started, type Session } from "$lib/sessions.svelte";
import { applyDetect, resetHarnesses } from "$lib/harness.svelte";
import { reset as resetWorkspace, workspace } from "$lib/workspace.svelte";
import { followReadMarks, heldRowOf } from "$lib/sessionsHeld.svelte";
import { fakeIntegrated, type FakeIntegrated } from "../fakeIntegrated";

const A = "/home/ada/dev/one";

let fake: FakeIntegrated;
let stop = () => {};
let readMark: (event: { token: string }) => void = () => {};

async function integrated(): Promise<Session> {
  const row = create(A, null, "claude-code", null, null, null, null, undefined, "integrated");
  await launch(row.key);
  return byKey(row.key)!;
}

function terminal(): Session {
  const row = create(A, null, "claude-code", null, null, null, null, undefined, "terminal");
  started(row.key, "pty-7", "id-7");
  return byKey(row.key)!;
}

beforeEach(async () => {
  resetSessions();
  resetIntegrated();
  resetWorkspace();
  resetHarnesses();
  localStorage.clear();
  applyDetect(
    { id: "claude-code", path: "/usr/local/bin/claude", caps: { resumable: true, titles: true, acp: false, integrated: true }, fromLoginShell: true },
    true,
  );
  workspace.open.push({ path: A, name: "one", repository: A, isGit: true });
  fake = fakeIntegrated();
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
    integratedStart: async (options: Parameters<FakeIntegrated["start"]>[0]) => fake.start(options),
    integratedStop: async (id: string) => fake.stop(id),
    onIntegratedEvent: async (handler: Parameters<FakeIntegrated["subscribe"]>[0]) => fake.subscribe(handler),
    onSessionsHeldRead: async (handler: typeof readMark) => {
      readMark = handler;
      return () => {};
    },
    projectInfo: async (path: string) => ({ path, name: "one", repository: path, isGit: true }),
    transcriptsMany: async (projects: string[]) => projects.map(() => []),
    kill: async () => {},
    setWindowTitle: async () => {},
  };
  stop = await listenIntegrated();
});

afterEach(() => {
  stop();
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
});

describe("what the window tells its core of a session it holds", () => {
  it("names an integrated session's run and says a question over a permission request", async () => {
    const session = await integrated();
    const handle = handleOf(session.key)!;
    expect(heldRowOf(session)).toMatchObject({ run: handle, terminal: false, waits: null, unread: false });

    fake.startTurn(handle);
    fake.emit(handle, {
      type: "permissionAsked",
      request: "p-1",
      call: null,
      parent: null,
      tool: "Bash",
      input: { command: "ls" },
      truncated: false,
      description: null,
      path: null,
      readsOnly: false,
      choices: [{ choice: "allow", remembers: null, message: false }],
    });
    flushSync();
    expect(heldRowOf(session).waits).toBe("permission");
    fake.emit(handle, {
      type: "questionAsked",
      request: "q-1",
      call: null,
      parent: null,
      questions: [{ header: null, question: "Go on?", options: [], multiple: false, secret: false, other: true, optional: false }],
    });
    flushSync();
    expect(heldRowOf(session).waits).toBe("question");
  });

  it("names a terminal's pty and what its hooks say it is blocked on", () => {
    const session = terminal();
    expect(heldRowOf(session)).toMatchObject({ run: "pty-7", terminal: true, waits: null, mode: null });
    session.needs = "permission";
    session.unread = true;
    expect(heldRowOf(session)).toMatchObject({ waits: "permission", unread: true });
  });

  it("marks read a session another device read, and only that one", async () => {
    const read = terminal();
    const other = create(A, null, "claude-code", null, null, null, null, undefined, "terminal");
    read.unread = true;
    byKey(other.key)!.unread = true;
    const stopReads = await followReadMarks();
    readMark({ token: read.token });
    expect(byKey(read.key)!.unread).toBe(false);
    expect(byKey(other.key)!.unread).toBe(true);
    stopReads();
  });
});
