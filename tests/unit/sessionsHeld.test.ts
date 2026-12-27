import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { startup } from "$lib/startup.svelte";
import { followSessionsHere } from "$lib/elsewhere.svelte";
import { flushSync } from "svelte";
import { linkFor, handleOf, launch, listenIntegrated, resetIntegrated } from "$lib/integrated.svelte";
import { reopened, rememberStart, leftOnLine, loadWaiting, byKey, create, lastActive, reset as resetSessions, sessions, started, type Session } from "$lib/sessions.svelte";
import { applyDetect, resetHarnesses } from "$lib/harness.svelte";
import { reset as resetWorkspace, workspace } from "$lib/workspace.svelte";
import { followReadMarks, heldRowOf, shareReadMarks } from "$lib/sessionsHeld.svelte";
import { moveToEarlier, resetEarlier, takeFromEarlier } from "$lib/earlier.svelte";
import { file, resetProjects } from "$lib/projects.svelte";
import { keepRun } from "$lib/sessionModels";
import type { RemoteState, SessionHereRow, SessionsHeldChanges } from "$lib/core";
import { fakeIntegrated, type FakeIntegrated } from "../fakeIntegrated";

const A = "/home/ada/dev/one";
const B = "chord://box/srv/api";

let putAway: (row: SessionHereRow & { host?: string; stop?: boolean }) => void;
let fake: FakeIntegrated;
let stop = () => {};
let unreadMark: (event: { token: string; host?: string }) => void = () => {};
let readMark: (event: { token: string; turn?: number | null; host?: string }) => void = () => {};
let remoteState: (news: RemoteState) => void = () => {};
let heldChanged: (event: SessionsHeldChanges) => void = () => {};
let sent: { project: string; token: string; turn: number | null }[] = [];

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
  resetEarlier();
  resetProjects();
  localStorage.clear();
  applyDetect(
    { id: "claude-code", path: "/usr/local/bin/claude", caps: { resumable: true, titles: true, acp: false, integrated: true }, fromLoginShell: true },
    true,
  );
  workspace.open.push({ path: A, name: "one", repository: A, isGit: true });
  workspace.open.push({ path: B, name: "api", repository: B, isGit: true });
  sent = [];
  fake = fakeIntegrated();
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
    integratedStart: async (options: Parameters<FakeIntegrated["start"]>[0]) => fake.start(options),
    integratedStop: async (id: string) => fake.stop(id),
    onIntegratedEvent: async (handler: Parameters<FakeIntegrated["subscribe"]>[0]) => fake.subscribe(handler),
    sessionsHeldPutAway: async () => false,
    onSessionsHeldPutAway: async (handler: typeof putAway) => { putAway = handler; return () => {}; },
    sessionsHeldRead: async (project: string, token: string, turn: number | null) => {
      sent.push({ project, token, turn });
    },
    onSessionsHeldUnread: async (handler: typeof unreadMark) => { unreadMark = handler; return () => {}; },
    onSessionsHeldRead: async (handler: typeof readMark) => {
      readMark = handler;
      return () => {};
    },
    onSessionsHeld: async (handler: typeof heldChanged) => {
      heldChanged = handler;
      return () => {};
    },
    onRemoteState: async (handler: typeof remoteState) => {
      remoteState = handler;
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

it("withholds the empty host list while local rows are restoring", () => {
  const reports: SessionHereRow[][] = [];
  window.__CHORD_CORE__!.accountSessionsHere = async rows => { reports.push(rows); };
  const was = startup.settled;
  startup.settled = false;
  const end = followSessionsHere(heldRowOf);
  try {
    flushSync();
    expect(reports).toEqual([]);
    terminal();
    startup.settled = true;
    flushSync();
    expect(reports[0]).toHaveLength(1);
  } finally {
    end();
    startup.settled = was;
  }
});

it("leaves the host row when a line wins the idle check under the core lock", async () => {
  const end = await followReadMarks();
  const row = await integrated();
  sessions.active = null;
  rememberStart(A, row.id!, "lead");
  const calls: unknown[][] = [];
  window.__CHORD_CORE__!.integratedStop = async (...args) => {
    calls.push(args);
    throw new Error("busy");
  };
  const request = heldRowOf(row);
  await putAway(request);
  expect(calls).toEqual([[request.run, row.id]]);
  expect(byKey(row.key)).toBe(row);
  end();
});

it("checks the host window again before stopping the matching child", async () => {
  const end = await followReadMarks();
  const row = await integrated();
  rememberStart(A, row.id!, "lead");
  const request = heldRowOf(row);
  expect(request.starter).toBe("lead");
  sessions.active = row.key;
  putAway(request);
  sessions.active = null;
  putAway({ ...request, host: "chord://lab" });
  putAway({ ...request, starter: "someone-else" });
  putAway({ ...request, run: "previous" });
  putAway({ ...request, lastTurn: 1 });
  row.unread = true;
  putAway(request);
  row.unread = false;
  row.working = true;
  putAway(request);
  row.working = false;
  row.needs = "permission";
  putAway(request);
  row.needs = null;
  expect(byKey(row.key)).toBe(row);
  await putAway(request);
  expect(byKey(row.key)).toBeNull();
  expect(fake.calls).toContainEqual({ method: "stop", id: request.run });
  end();
});

it("honors stop on a busy host row unless the user has since opened it", async () => {
  const end = await followReadMarks();
  const row = terminal();
  rememberStart(A, row.id!, "lead");
  sessions.active = row.key;
  row.working = row.unread = true;
  row.needs = "permission";
  const request = { ...heldRowOf(row), stop: true };
  row.openedAt = Date.now();
  await putAway(request);
  expect(byKey(row.key)).toBe(row);
  await putAway({ ...heldRowOf(row), stop: true });
  expect(byKey(row.key)).toBeNull();
  end();
});

it("keeps a host child until its composer is clear", async () => {
  const end = await followReadMarks();
  const row = await integrated();
  sessions.active = null;
  rememberStart(A, row.id!, "lead");
  const link = linkFor(row.key);
  link.draft = "unsent words";
  putAway(heldRowOf(row));
  expect(byKey(row.key)).toBe(row);
  link.draft = "";
  await putAway(heldRowOf(row));
  expect(byKey(row.key)).toBeNull();
  end();
});

it("files a dormant host row after restart without starting the session", async () => {
  const end = await followReadMarks();
  const row = reopened(A, "child", "claude-code", null, null, null, "integrated");
  rememberStart(A, "child", "lead");
  sessions.active = null;
  row.unread = true;
  putAway(heldRowOf(row));
  expect(byKey(row.key)).toBe(row);
  row.unread = false;
  putAway(heldRowOf(row));
  expect(byKey(row.key)).toBeNull();
  expect(fake.calls).toEqual([]);
  end();
});

it("leaves a host terminal with unsent words alone", async () => {
  const end = await followReadMarks();
  const row = terminal();
  sessions.active = null;
  rememberStart(A, row.id!, "lead");
  leftOnLine(row.key);
  putAway(heldRowOf(row));
  expect(byKey(row.key)).toBe(row);
  end();
});

describe("what the window tells its core of a session it holds", () => {
  it("names an integrated session's run and says a question over a permission request", async () => {
    const session = await integrated();
    const handle = handleOf(session.key)!;
    expect(heldRowOf(session)).toMatchObject({ run: handle, terminal: false, waits: null, waitsFor: null, unread: false });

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
    expect(heldRowOf(session)).toMatchObject({ waits: "permission", waitsFor: "Wants to use Bash to run ls" });
    fake.emit(handle, {
      type: "questionAsked",
      request: "q-1",
      call: null,
      parent: null,
      questions: [{ header: null, question: "Go on?", options: [], multiple: false, secret: false, other: true, optional: false }],
    });
    flushSync();
    expect(heldRowOf(session)).toMatchObject({ waits: "question", waitsFor: "Go on?" });
  });

  it("says that the user moved it into Earlier until it is active again or opened", () => {
    const session = terminal();
    expect(heldRowOf(session)).not.toHaveProperty("earlier");
    const at = lastActive(session) + 1000;
    moveToEarlier(session, at);
    expect(heldRowOf(session).earlier).toBe(true);
    session.activeAt = at + 1;
    expect(heldRowOf(session)).not.toHaveProperty("earlier");
    moveToEarlier(session, at + 2);
    expect(heldRowOf(session).earlier).toBe(true);
    takeFromEarlier(session);
    expect(heldRowOf(session)).not.toHaveProperty("earlier");
  });

  it("says whether its project stands under Inactive once the window knows", () => {
    const session = terminal();
    workspace.active = null;
    sessions.active = null;
    sessions.history[A] = [];
    expect(heldRowOf(session).inactive).toBe(false);
    file(A, Date.now() + 1000);
    expect(heldRowOf(session).inactive).toBe(true);
    delete sessions.history[A];
    expect(heldRowOf(session).inactive).toBeUndefined();
    sessions.history[A] = [];
    session.unread = true;
    expect(heldRowOf(session).inactive).toBe(false);
  });

  it("says the effort, profile and reading only another device starts it again on", () => {
    const session = terminal();
    expect(heldRowOf(session)).toMatchObject({ effort: null, profile: null, readsOnly: null });
    keepRun("id-7", "claude-code", null, "high");
    session.profile = "deep";
    expect(heldRowOf(session)).toMatchObject({ effort: "high", profile: "deep" });
  });

  it("names a terminal's pty and what its hooks say it is blocked on", () => {
    const session = terminal();
    expect(heldRowOf(session)).toMatchObject({ run: "pty-7", terminal: true, waits: null, mode: null });
    session.needs = "permission";
    session.unread = true;
    expect(heldRowOf(session)).toMatchObject({ waits: "permission", waitsFor: null, unread: true });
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

  it("keeps a new turn unread when a read without a turn arrives after the core resolves it", async () => {
    const session = terminal();
    const stopReads = await followReadMarks();
    const resolved = { token: session.token, turn: lastActive(session) };
    session.activeAt = resolved.turn + 1;
    session.unread = true;
    readMark(resolved);
    expect(byKey(session.key)!.unread).toBe(true);
    readMark({ token: session.token, turn: lastActive(session) });
    expect(byKey(session.key)!.unread).toBe(false);
    stopReads();
  });
});

describe("read marks sent to the machine a session runs on", () => {
  it("sends the mark when a session of another machine is read here, and not one it sent", async () => {
    const here = terminal();
    const there = byKey(create(B, null, "claude-code", null, null, null, null, undefined, "terminal").key)!;
    const stopShare = shareReadMarks();
    const stopReads = await followReadMarks();
    here.unread = true;
    there.unread = true;
    flushSync();
    here.unread = false;
    there.unread = false;
    flushSync();
    await Promise.resolve();
    expect(sent).toEqual([{ project: B, token: there.token, turn: null }]);

    there.unread = true;
    flushSync();
    readMark({ token: there.token, turn: null, host: "chord://box" });
    flushSync();
    expect(there.unread).toBe(false);
    expect(sent).toHaveLength(1);
    stopReads();
    stopShare();
  });

  it("names the last turn as the machine running the session told it, by its clock", async () => {
    const there = byKey(create(B, null, "claude-code", null, null, null, null, undefined, "terminal").key)!;
    const stopShare = shareReadMarks();
    const stopReads = await followReadMarks();
    heldChanged({ rows: [theirRow(there.token, { lastTurn: 1_234, unread: false })], gone: [], host: "chord://box" });
    there.unread = true;
    flushSync();
    there.unread = false;
    flushSync();
    await Promise.resolve();
    expect(there.hostTurn).toBe(1_234);
    expect(sent).toEqual([{ project: B, token: there.token, turn: 1_234 }]);
    stopReads();
    stopShare();
  });

  it("accepts an explicit remote read after a restart and a row refresh", async () => {
    loadWaiting({ rows: { waiting: true }, waiting: { old: { unread: true, at: 1, turn: 100, note: null, notice: null } } });
    const row = create(B, "old");
    row.activeAt = null;
    row.changedAt = 110;
    const stopReads = await followReadMarks();
    const report = (seenTurn: number) => heldChanged({ host: "chord://box", gone: [],
      rows: [theirRow(row.token, { lastTurn: 100, seenTurn, unread: false })] });
    report(99);
    expect(row.unread).toBe(true);
    report(100);
    expect(row.unread).toBe(false);
    expect(heldRowOf(row).seenTurn).toBe(100);
    stopReads();
  });

  it("hears the read of a finished child on its host after the starter has gone", async () => {
    const row = create(B, "child");
    row.status = "exited";
    row.unread = true;
    const stopReads = await followReadMarks();
    try {
      const child = theirRow(row.token, { starter: "absent", conversation: "child", lastTurn: 42 });
      const report = (one: SessionHereRow) => heldChanged({ host: "chord://box", rows: [one], gone: [] });
      report({ ...child, unread: true });
      expect(row.unread).toBe(true);
      report({ ...child, seenTurn: 42 });
      expect(row.unread).toBe(false);
    } finally { stopReads(); }
  });

  it("does not mistake the first stored snapshot for a read", async () => {
    loadWaiting({ rows: { waiting: true }, waiting: { old: { unread: true, at: 1, note: null, notice: null } } });
    const row = create(A, "old");
    const stopReads = await followReadMarks();
    heldChanged({ rows: [theirRow(row.token, { lastTurn: 10, unread: false })], gone: [] });
    expect(row.unread).toBe(true);
    stopReads();
  });

  it.each([null, 5])("uses the host clock for a read transition with seenTurn %s", async (seenTurn) => {
    const row = create(B, "old");
    row.changedAt = 110;
    row.unread = true;
    const stopReads = await followReadMarks();
    const report = (unread: boolean) => heldChanged({
      host: "chord://box",
      gone: [],
      rows: [theirRow(row.token, { lastTurn: 5, unread, ...(unread || seenTurn === null ? {} : { seenTurn }) })],
    });
    report(true);
    report(false);
    expect(row.unread).toBe(false);
    stopReads();
  });

  it("marks read here a session read on the machine it runs on, and not one that machine never held unread", async () => {
    const there = byKey(create(B, null, "claude-code", null, null, null, null, undefined, "terminal").key)!;
    const stopShare = shareReadMarks();
    const stopReads = await followReadMarks();
    there.unread = true;
    flushSync();
    heldChanged({ rows: [theirRow(there.token, { unread: false })], gone: [], host: "chord://box" });
    expect(there.unread).toBe(true);
    heldChanged({ rows: [theirRow(there.token, { unread: true })], gone: [], host: "chord://box" });
    heldChanged({ rows: [theirRow(there.token, { unread: false })], gone: [], host: "chord://other" });
    expect(there.unread).toBe(true);
    heldChanged({ rows: [theirRow(there.token, { unread: false })], gone: [], host: "chord://box" });
    expect(there.unread).toBe(false);
    flushSync();
    await Promise.resolve();
    expect(sent).toEqual([]);
    stopReads();
    stopShare();
  });

  it("weighs a mark from the machine a session runs on against that machine's last turn", async () => {
    const there = byKey(create(B, null, "claude-code", null, null, null, null, undefined, "terminal").key)!;
    const stopReads = await followReadMarks();
    heldChanged({ rows: [theirRow(there.token, { lastTurn: 5_000, unread: true })], gone: [], host: "chord://box" });
    there.unread = true;
    readMark({ token: there.token, turn: 4_000, host: "chord://box" });
    expect(there.unread).toBe(true);
    readMark({ token: there.token, turn: 5_000, host: "chord://other" });
    expect(there.unread, "another machine's session of that token").toBe(true);
    readMark({ token: there.token, turn: 5_000, host: "chord://box" });
    expect(there.unread).toBe(false);
    stopReads();
  });

  it("forgets the last turns a machine told once it is back with what it said away lost", async () => {
    const there = byKey(create(B, null, "claude-code", null, null, null, null, undefined, "terminal").key)!;
    const stopShare = shareReadMarks();
    const stopReads = await followReadMarks();
    heldChanged({ rows: [theirRow(there.token, { lastTurn: 1_234, unread: false })], gone: [], host: "chord://box" });
    remoteState({ host: "chord://box", state: "connected", resumed: true, ended: [] });
    there.unread = true;
    flushSync();
    there.unread = false;
    flushSync();
    await Promise.resolve();
    expect(sent).toEqual([{ project: B, token: there.token, turn: 1_234 }]);

    remoteState({ host: "chord://box", state: "connected", resumed: false, ended: [] });
    there.unread = true;
    flushSync();
    there.unread = false;
    flushSync();
    await Promise.resolve();
    expect(sent[1]).toEqual({ project: B, token: there.token, turn: null });
    stopReads();
    stopShare();
  });
});

/** A row another machine tells of a session it holds. */
function theirRow(token: string, said: Partial<SessionHereRow>): SessionHereRow {
  return {
    token,
    project: B,
    title: null,
    harness: "claude-code",
    conversation: null,
    harnessAccount: null,
    started: null,
    lastTurn: null,
    running: false,
    cwd: null,
    starter: null,
    run: null,
    model: null,
    mode: null,
    unread: false,
    terminal: true,
    waits: null,
    effort: null,
    profile: null,
    readsOnly: null,
    ...said,
  };
}

it("an unread mark applies only to the session on the named machine", async () => {
  const session = await integrated();
  const unfollow = await followReadMarks();
  try {
    unreadMark({ token: session.token!, host: "other" });
    expect(session.unread).toBe(false);
    unreadMark({ token: session.token! });
    expect(session.unread).toBe(true);
  } finally { unfollow(); }
});
