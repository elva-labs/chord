/**
 * Where each machine's connection stands, and what the window does as it
 * moves.
 *
 * The sessions on another machine run there, kept by its daemon, whether
 * or not this window is connected. A connection that goes away is tried
 * again by the app; while it is, the machine's rows, conversations,
 * terminals and changes are drawn dimmed and take no input, and after the
 * first failed try a quiet line under each of its projects says why. When
 * it is back the daemon sends what was missed, and the window carries on;
 * where it cannot, each session on screen is read again, and those that
 * ended meanwhile say so. A machine let go of stays dimmed, with Connect.
 */

import { core, type IdleStopped, type RemoteState } from "$lib/core";
import {
  activeSession,
  ended as sessionEnded,
  retakeTerminals,
  sessions,
  waitingTerminalHosts,
} from "$lib/sessions.svelte";
import { ended as shellEnded, reconnectingShellHosts, retakeShells, terminals } from "$lib/terminals.svelte";
import {
  endedAway,
  handleOf,
  keptConversationHosts,
  readAgain,
  retakeConversations,
} from "$lib/integrated.svelte";
import { refresh as refreshFiles } from "$lib/files.svelte";
import { refreshProject, workspace } from "$lib/workspace.svelte";
import { sessionStoreDisconnected } from "$lib/sessionStore";
import { hostOf } from "$lib/remote.svelte";

/** A machine whose connection is not up. One that is up has none. */
export type Standing =
  | {
      state: "reconnecting";
      /** The sessions there go on without the connection. */
      kept: boolean;
      /** The tries that failed so far. */
      tries: number;
      /** A try is under way. */
      trying: boolean;
      /** When the next try is, in the window's clock, or null. */
      nextAt: number | null;
      /** This machine is on no network. */
      offline: boolean;
    }
  | { state: "disconnected" };

/** Why a session's row ended while its machine was away from the window. */
export type Away = { why: "away" } | { why: "idle"; limit: number };

export const reconnect = $state({
  /** By `user@host`. */
  hosts: {} as Record<string, Standing>,
  /** The time the countdowns read, moved each second while one runs. */
  now: Date.now(),
  /** Rows that ended while their machine was away, by row key. */
  away: {} as Record<string, Away>,
  /** Terminals whose earlier output the machine no longer keeps, by pty
      id. */
  truncated: {} as Record<string, true>,
  /** The host whose sessions the user asked to stop, while the question
      is up. */
  stopping: null as string | null,
});

let clock: () => number = Date.now;
let ticker: ReturnType<typeof setInterval> | null = null;

/** The machine's name as the window shows it: the host without the user. */
export function machineName(host: string): string {
  return host.slice(host.indexOf("@") + 1);
}

/** How the connection of the machine a path is on stands; null for a path
    here or a machine that is connected. */
export function standingOf(path: string | null | undefined): Standing | null {
  if (path === null || path === undefined) return null;
  const host = hostOf(path) ?? ptyHost(path);
  return host === null ? null : (reconnect.hosts[host] ?? null);
}

/** The host of a remote pty id, `ssh://user@host#pty-N`. */
function ptyHost(id: string): string | null {
  if (!id.startsWith("ssh://")) return null;
  const hash = id.indexOf("#");
  return hash === -1 ? null : id.slice("ssh://".length, hash);
}

/** Whether what lives at a path or a pty id is out of reach for now. */
export function offFor(path: string | null | undefined): "reconnecting" | "disconnected" | null {
  return standingOf(path)?.state ?? null;
}

/** The word beside a session's title, and the second line of its row, for
    a session out of reach. */
export function offWord(off: "reconnecting" | "disconnected"): string {
  return off === "reconnecting" ? "Reconnecting" : "Disconnected";
}

/** What the composer says in place of its prompt while it is off. */
export function composerOff(path: string): string | null {
  const off = offFor(path);
  const host = hostOf(path);
  if (off === null || host === null) return null;
  const name = machineName(host);
  return off === "reconnecting"
    ? `Reconnecting to ${name}. You can write once it is back.`
    : `Disconnected from ${name}. Connect to write here.`;
}

/** What a terminal of a machine out of reach says along its foot. */
export function terminalOff(ptyId: string | null): string | null {
  if (ptyId === null) return null;
  const host = ptyHost(ptyId);
  const off = offFor(ptyId);
  if (off === null || host === null) return null;
  const name = machineName(host);
  return off === "reconnecting"
    ? `Reconnecting to ${name}. Typing is off until it is back.`
    : `Disconnected from ${name}. Typing is off.`;
}

/** The quiet line under a project of a machine out of reach, or null
    while there is nothing to say: a first try after a drop runs at once
    and says nothing. */
export interface Reach {
  host: string;
  text: string;
  /** Under the text: when the next try is, or that one is running. */
  status: string | null;
  /** The status turns, as a try runs. */
  turning: boolean;
  action: "try" | "connect";
  /** The action rests while a try runs. */
  resting: boolean;
}

export function reachOf(path: string): Reach | null {
  const host = hostOf(path);
  if (host === null) return null;
  const standing = reconnect.hosts[host];
  if (standing === undefined) return null;
  const name = machineName(host);
  if (standing.state === "disconnected")
    return {
      host,
      text: `Disconnected from ${name}. Its sessions keep running there.`,
      status: null,
      turning: false,
      action: "connect",
      resting: false,
    };
  if (standing.tries === 0) return null;
  const text = standing.offline
    ? "No network. Trying again when it is back."
    : standing.kept
      ? `Can't reach ${name}. Its sessions keep running there.`
      : `Can't reach ${name}.`;
  let status: string | null = null;
  if (standing.trying) status = "Trying now";
  else if (standing.nextAt !== null) {
    const seconds = Math.max(1, Math.ceil((standing.nextAt - reconnect.now) / 1000));
    status = `Next try in ${seconds} s`;
  }
  return { host, text, status, turning: standing.trying, action: "try", resting: standing.trying };
}

/** The row's note while its machine is away, or for a row that ended
    while it was. */
export function awayNote(key: string): string | null {
  const away = reconnect.away[key];
  if (away === undefined) return null;
  return away.why === "away" ? "Ended while disconnected" : `Stopped after ${hours(away.limit)} idle`;
}

/** What an ended conversation's foot says, for one that ended while its
    machine was away from the window. */
export function awayFoot(key: string, path: string): string | null {
  const away = reconnect.away[key];
  const host = hostOf(path);
  if (away === undefined || host === null) return null;
  const name = machineName(host);
  return away.why === "away"
    ? `Ended on ${name} while Chord was away.`
    : `Stopped on ${name} after ${hours(away.limit)} with no window open.`;
}

/** An idle limit in seconds, the way people say it. */
function hours(seconds: number): string {
  if (seconds >= 3600 && seconds % 3600 === 0) return `${seconds / 3600} h`;
  if (seconds >= 60 && seconds % 60 === 0) return `${seconds / 60} min`;
  return `${seconds} s`;
}

/** Whether a terminal's earlier output is gone from its machine. */
export function truncatedFor(ptyId: string | null): boolean {
  return ptyId !== null && reconnect.truncated[ptyId] === true;
}

/** The line atop a terminal whose earlier output its machine no longer
    keeps, or null. */
export function keptLine(ptyId: string | null): string | null {
  if (!truncatedFor(ptyId)) return null;
  const host = ptyHost(ptyId as string);
  return host === null ? null : `Earlier output is no longer kept on ${machineName(host)}`;
}

/** Tries a machine again now: one being tried, or one let go of. */
export async function tryNow(host: string) {
  await core().remoteRetry(host);
}

/** Lets go of a machine, its sessions left running there. */
export async function disconnect(host: string) {
  await core().remoteDisconnect(host);
}

/** What stopping a machine's sessions would end there. */
export function onHost(host: string) {
  const mine = (path: string) => hostOf(path) === host;
  const live = sessions.all.filter(
    (session) => mine(session.project) && (session.status === "running" || session.status === "starting"),
  );
  const shells = terminals.all.filter((shell) => mine(shell.project) && shell.ptyId !== null);
  return {
    sessions: live.length,
    working: live.filter((session) => session.working && session.needs === null).length,
    waiting: live.filter((session) => session.needs !== null).length,
    shells: shells.length,
  };
}

/** Asks first, where anything runs there; ends them where nothing does. */
export function askStopSessions(host: string) {
  const counts = onHost(host);
  if (counts.sessions === 0 && counts.shells === 0) {
    void core().remoteStopSessions(host);
    return;
  }
  reconnect.stopping = host;
}

/** The question was answered. */
export async function stopSessions(stop: boolean) {
  const host = reconnect.stopping;
  reconnect.stopping = null;
  if (stop && host !== null) await core().remoteStopSessions(host);
}

/** A count and its noun. */
function counted(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** The menu item's line under Stop sessions. */
export function stopLine(host: string): string {
  const counts = onHost(host);
  const parts = [
    counts.sessions > 0 ? counted(counts.sessions, "session", "sessions") : null,
    counts.shells > 0 ? counted(counts.shells, "shell", "shells") : null,
  ].filter((part) => part !== null);
  return parts.length === 0
    ? "Nothing runs there now."
    : `End its ${parts.join(" and ")} there.`;
}

/** The stop question's title and fact. */
export function stopQuestion(host: string): { title: string; fact: string } {
  const counts = onHost(host);
  const name = machineName(host);
  const what =
    counts.sessions > 0
      ? counted(counts.sessions, "session", "sessions")
      : counted(counts.shells, "shell", "shells");
  const doing = [
    counts.working > 0 ? `${counts.working} ${counts.working === 1 ? "is" : "are"} working` : null,
    counts.waiting > 0 ? `${counts.waiting} ${counts.waiting === 1 ? "is" : "are"} waiting on you` : null,
  ].filter((part) => part !== null);
  const facts: string[] = [];
  if (doing.length > 0) facts.push(`${doing.join(" and ")}.`);
  if (counts.sessions > 0 && counts.shells > 0)
    facts.push(`${counted(counts.shells, "shell closes", "shells close")} with them.`);
  if (counts.sessions > 0) facts.push("Their conversations stay here to resume.");
  return { title: `Stop ${what} on ${name}?`, fact: facts.join(" ") };
}

/** Takes in where a machine's connection stands. */
export function heardState(news: RemoteState) {
  const host = news.host;
  if (news.state === "reconnecting") {
    const was = reconnect.hosts[host];
    if (was === undefined) sessionStoreDisconnected(host);
    reconnect.hosts[host] = {
      state: "reconnecting",
      kept: news.kept,
      tries: news.tries,
      trying: news.trying,
      nextAt: news.nextIn === null ? null : clock() + news.nextIn,
      offline: news.offline,
    };
    tick();
    return;
  }
  if (news.state === "disconnected") {
    if (reconnect.hosts[host] === undefined) sessionStoreDisconnected(host);
    reconnect.hosts[host] = { state: "disconnected" };
    tick();
    return;
  }
  delete reconnect.hosts[host];
  tick();
  back(news);
}

/** A machine is back. Its terminals that are gone end, and where the
    daemon could not send what was missed, each conversation is read again
    or ends. What has no events to replay is read again either way. */
function back(news: Extract<RemoteState, { state: "connected" }>) {
  const host = news.host;
  const on = (path: string) => hostOf(path) === host;
  for (const id of news.ended) {
    const row = sessions.all.find((session) => session.ptyId === id);
    if (row !== undefined) reconnect.away[row.key] = { why: "away" };
    if (!sessionEnded({ id, code: null, clean: false })) shellEnded({ id, code: null, clean: false });
  }
  if (!news.resumed) {
    const running = new Map((news.sessions?.integrated ?? []).map((entry) => [entry.id, entry]));
    const stopped = new Map((news.sessions?.stopped ?? []).map((entry) => [entry.id, entry]));
    const shown = activeSession()?.key ?? null;
    for (const session of sessions.all) {
      if (session.kind !== "integrated" || !on(session.project)) continue;
      const handle = handleOf(session.key);
      if (handle === null) continue;
      if (running.has(handle)) {
        void readAgain(session.key, handle, session.key === shown ? `Read again from ${machineName(host)}` : null);
        continue;
      }
      const idle = stopped.get(handle);
      reconnect.away[session.key] = idle === undefined ? { why: "away" } : { why: "idle", limit: idle.limit };
      endedAway(session.key);
    }
  }
  retake(host);
  for (const project of workspace.open) if (on(project.path)) void refreshProject(project.path);
  if (workspace.active !== null && on(workspace.active)) void refreshFiles();
}

/** Takes up what was kept on a machine and could not be shown while it
    was out of reach: its conversations, its agent terminals and its
    shells. */
function retake(host: string) {
  retakeConversations(host);
  retakeTerminals(host);
  retakeShells(host);
}

/** How often what waits on a machine the app holds no connection to is
    tried again: one that could not be reached as the app started is not
    tried by the app itself, so nothing else says it is back. */
export const RETAKE_EVERY = 30_000;

/** Tries again what waits on each machine the app is not already trying. */
function retakeWaiting() {
  const hosts = new Set([...keptConversationHosts(), ...waitingTerminalHosts(), ...reconnectingShellHosts()]);
  for (const host of hosts) if (reconnect.hosts[host] === undefined) retake(host);
}

/** A session or a terminal was stopped for being idle while nobody was
    attached, as the tail told it. */
export function heardIdleStopped(stopped: IdleStopped) {
  if (stopped.kind === "pty") {
    const row = sessions.all.find((session) => session.ptyId === stopped.id);
    if (row !== undefined) reconnect.away[row.key] = { why: "idle", limit: stopped.limit };
    return;
  }
  const row = sessions.all.find((session) => handleOf(session.key) === stopped.id);
  if (row !== undefined) reconnect.away[row.key] = { why: "idle", limit: stopped.limit };
}

/** A terminal's bytes jumped past what it had. That is said where it
    caught up after its machine was away, or as it is shown again after the
    app or the window started; a terminal that fell behind a flood of its
    own output while connected says nothing. */
export function heardTruncated(id: string) {
  const shown =
    sessions.all.some((session) => session.ptyId === id) || terminals.all.some((shell) => shell.ptyId === id);
  if (shown && offFor(id) === null) return;
  reconnect.truncated[id] = true;
}

/** The user typed into the terminal: the line about its earlier output has
    been read. */
export function keptRead(id: string) {
  if (reconnect.truncated[id] === true) delete reconnect.truncated[id];
}

/** The countdowns move each second while one runs. */
function tick() {
  reconnect.now = clock();
  const counting = Object.values(reconnect.hosts).some(
    (standing) => standing.state === "reconnecting" && standing.nextAt !== null,
  );
  if (counting && ticker === null) ticker = setInterval(() => (reconnect.now = clock()), 1000);
  if (!counting && ticker !== null) {
    clearInterval(ticker);
    ticker = null;
  }
}

/** Listens for as long as the window is open. */
export async function followReconnect(): Promise<() => void> {
  // What is heard before the app says where each machine stands is newer
  // than what it says, so it is held, and taken in after.
  let early: RemoteState[] | null = [];
  const offs = await Promise.all([
    core().onRemoteState((news) => (early === null ? heardState(news) : early.push(news))),
    core().onIdleStopped(heardIdleStopped),
    core().onPtyTruncated(heardTruncated),
  ]);
  // A window that starts while a machine is away hears where it stands
  // from the app, not only from what moves from here on.
  const standing = await core()
    .remoteStates()
    .catch(() => []);
  for (const news of standing) heardState(news);
  const held = early;
  early = null;
  for (const news of held) heardState(news);
  const retaking = setInterval(retakeWaiting, RETAKE_EVERY);
  return () => {
    for (const off of offs) off();
    clearInterval(retaking);
    if (ticker !== null) clearInterval(ticker);
    ticker = null;
  };
}

/** Test seam. */
export function resetReconnect(now: () => number = Date.now) {
  clock = now;
  if (ticker !== null) clearInterval(ticker);
  ticker = null;
  reconnect.hosts = {};
  reconnect.away = {};
  reconnect.truncated = {};
  reconnect.stopping = null;
  reconnect.now = now();
}
