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
 * The line of a machine the relay says is asleep or offline can be put
 * away, and stays away, across app starts too, until the machine is seen
 * online again.
 *
 * A machine whose Chord this app cannot speak to stays dimmed too, saying
 * which side needs updating, with no line under its projects. A machine the
 * user asked to restart for an update says Restarting while it is away,
 * and once it is back each conversation that ran there is taken up again
 * on the new build, and what ended says it stopped for the update. So does
 * one updated from Settings. The conversations here that ran as Chord quit
 * say the same of the restart once they are taken up again. A session
 * whose turn the update cut goes on with it by itself, and its row says
 * so, or why it could not.
 */

import { windowStorage } from "$lib/windowStorage";
import { untrack } from "svelte";
import { core, type IdleStopped, type RemoteState, type StopPreview } from "$lib/core";
import { activeSession, byKey, ended as sessionEnded, retakeTerminals, sessions, type Session } from "$lib/sessions.svelte";
import { ended as shellEnded, retakeShells, terminals } from "$lib/terminals.svelte";
import {
  dropKept,
  endedAway,
  handleOf,
  keptHandle,
  lineUnderEarlier,
  readAgain,
  resume,
  retakeConversations,
  updateLine,
} from "$lib/integrated.svelte";
import { refresh as refreshFiles } from "$lib/files.svelte";
import { refreshClones } from "$lib/cloneJobs.svelte";
import { projectLabel, refreshProject, retryProjects, workspace } from "$lib/workspace.svelte";
import { reviewerDisconnected, reviewerReconnected } from "$lib/reviewers.svelte";
import { sessionStoreDisconnected } from "$lib/sessionStore";
import { CHORD, hostOf, machineName } from "$lib/remote.svelte";
import { atStart, lastSeenLine, relay, relayMachine } from "$lib/relay.svelte";
import { openChordAccount, openRemoteMachines } from "$lib/settings.svelte";
import { machineBack } from "$lib/secrets.svelte";
import { goOnInTerminal, goOnWithTurn, turnDone, turnGoesOn, type Going } from "$lib/cutTurn.svelte";
import { adoptFrom } from "$lib/clients.svelte";
import { othersNamed, othersOn } from "$lib/computers.svelte";
import { learnDesktop, machines, restartingOn, stateOf, type MachineState, type Restarting } from "$lib/machines.svelte";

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

/** Why a session's row ended while its machine was away from the window,
    or, for `restart`, why a row here stopped as Chord restarted. `going`:
    how the turn an update cut went on by itself, once that is known. */
export type Away =
  | { why: "away" }
  | { why: "idle"; limit: number }
  | { why: "update"; going?: Going }
  | { why: "restart" };

export const reconnect = $state({
  /** By host, `chord://<machine id>`. */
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
  stopping: null as { host: string; preview: StopPreview | null; changed?: boolean; failed?: boolean } | null,
  /** Shells that closed as their machine restarted for an update, by
      shell key. */
  closed: {} as Record<string, true>,
  /** The asleep and offline cards put away, by host: when the relay last
      saw the machine as the card was closed, which names the spell away
      it was closed for. Kept across app starts. */
  putAway: {} as Record<string, number>,
});

/** Where the cards put away are kept. A version before this one does not
    read it. */
const PUT_AWAY_KEY = "chord.machines.awayCardsClosed";

let clock: () => number = Date.now;
let ticker: ReturnType<typeof setInterval> | null = null;

export { machineName };

/** How the connection of the machine a path is on stands; null for a path
    here or a machine that is connected. */
export function standingOf(path: string | null | undefined): Standing | null {
  if (path === null || path === undefined) return null;
  const host = hostOf(path) ?? ptyHost(path);
  return host === null ? null : (reconnect.hosts[host] ?? null);
}

/** The host of a remote pty id, `chord://<machine>#pty-N`. */
function ptyHost(id: string): string | null {
  return id.includes("#") ? hostOf(id) : null;
}

/** The host of a path or a pty id, or null for one here. */
function hostAt(path: string | null | undefined): string | null {
  if (path === null || path === undefined) return null;
  return hostOf(path) ?? ptyHost(path);
}

/** Whether what lives at a path or a pty id is out of reach for now. A
    machine the window asked to restart is, from the moment it asked. */
export function offFor(path: string | null | undefined): "reconnecting" | "disconnected" | null {
  const off = standingOf(path)?.state ?? null;
  if (off === null && restartingOn(hostAt(path))) return "reconnecting";
  return off;
}

/** Why a machine that is away cannot be used from this app, where its
    hello was refused: which side needs updating. Null for any other. */
export function blockedOn(host: string | null): Exclude<MachineState, "waiting" | "current"> | null {
  if (host === null || restartingOn(host) || relayWhy(host) !== null) return null;
  if (reconnect.hosts[host]?.state !== "reconnecting") return null;
  const state = stateOf(host);
  return state === "restart" || state === "update" || state === "newer" ? state : null;
}

/** Why one of the account's machines, being tried again, is out of reach,
    where the relay says: it said it went to sleep, it is not connected to
    the relay, it does not let itself be opened, or the relay is not on for
    this app. Null for any other machine, and for one the relay lists as
    there, which is tried as any other is. */
export type RelayWhy =
  | { why: "asleep" | "offline"; since: number }
  | { why: "closed" }
  | { why: "relay"; standing: "signed_out" | "off" | "blocked" | "upgrade" };

export function relayWhy(host: string | null): RelayWhy | null {
  if (host === null || restartingOn(host)) return null;
  if (reconnect.hosts[host]?.state !== "reconnecting") return null;
  const standing = relay.standing.state;
  if (standing === "signed_out" || standing === "off" || standing === "blocked" || standing === "upgrade")
    return { why: "relay", standing };
  const machine = relayMachine(host.slice(CHORD.length));
  if (machine === null) return null;
  if (machine.state === "asleep" || machine.state === "offline") return { why: machine.state, since: machine.lastSeen };
  return machine.state === "closed" ? { why: "closed" } : null;
}

/** The word a row of a machine out of reach for a reason of the relay's
    says. */
const RELAY_WORD = { asleep: "Asleep", offline: "Offline", closed: "Not open", relay: "Relay off" } as const;

/** What a blocked machine's rows say. */
const BLOCKED_WORD = {
  restart: "Needs a restart",
  update: "Needs an update",
  newer: "Needs this app updated",
} as const;

/** The word beside a session's title, and the second line of its row, for
    a session out of reach: Restarting for a machine the user asked to
    restart, and what is needed for one this app cannot use. */
export function offWord(off: "reconnecting" | "disconnected", path?: string | null): string {
  const host = hostAt(path);
  if (off === "reconnecting" && restartingOn(host)) return "Restarting";
  const why = relayWhy(host);
  if (why !== null) return RELAY_WORD[why.why];
  const blocked = blockedOn(host);
  if (blocked !== null) return BLOCKED_WORD[blocked];
  return off === "reconnecting" ? "Reconnecting" : "Disconnected";
}

/** Whether the word turns: while the app tries the machine again, not
    while it waits on an update or on what the relay says is wrong. */
export function offTurns(off: "reconnecting" | "disconnected" | null, path?: string | null): boolean {
  const host = hostAt(path);
  return off === "reconnecting" && blockedOn(host) === null && relayWhy(host) === null;
}

/** What the composer says in place of its prompt while it is off. */
export function composerOff(path: string): string | null {
  const off = offFor(path);
  const host = hostOf(path);
  if (off === null || host === null) return null;
  const name = machineName(host);
  if (off === "reconnecting" && restartingOn(host)) return `Restarting Chord on ${name}. You can write once it is back.`;
  const why = relayWhy(host);
  if (why !== null) return relayComposer(why, name);
  const blocked = blockedOn(host);
  if (blocked !== null) return blockedFoot(path)?.text ?? null;
  return off === "reconnecting"
    ? `Reconnecting to ${name}. You can write once it is back.`
    : `Disconnected from ${name}. Connect to write here.`;
}

/** What an opened session on a machine this app cannot use says in place
    of its composer: why, what keeps running, and the one thing to do. */
export interface BlockedFoot {
  host: string;
  text: string;
  more: string;
  action: "restart" | "show" | null;
}

export function blockedFoot(path: string): BlockedFoot | null {
  const host = hostOf(path);
  const blocked = blockedOn(host);
  if (host === null || blocked === null) return null;
  const name = machineName(host);
  if (blocked === "newer")
    return {
      host,
      text: `${atStart(name)} runs a newer Chord than this app.`,
      more: "This session keeps running there. Update Chord here to use it.",
      action: null,
    };
  return {
    host,
    text: `Chord on ${name} is too old for this app.`,
    more: `This session keeps running there. ${blocked === "restart" ? "Restart" : "Update"} Chord on ${name} to use it here.`,
    action: blocked === "restart" ? "restart" : "show",
  };
}

/** What a terminal of a machine out of reach says along its foot. */
export function terminalOff(ptyId: string | null): string | null {
  if (ptyId === null) return null;
  const host = ptyHost(ptyId);
  const off = offFor(ptyId);
  if (off === null || host === null) return null;
  const name = machineName(host);
  if (off === "reconnecting" && restartingOn(host)) return `Restarting Chord on ${name}. This shell closes.`;
  const why = relayWhy(host);
  if (why !== null) return relayTerminal(why, name);
  const blocked = blockedOn(host);
  if (blocked === "newer") return `${atStart(name)} runs a newer Chord than this app. Typing is off.`;
  if (blocked !== null) return `Chord on ${name} is too old for this app. Typing is off.`;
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
  /** Try now, Connect, or the settings tab that says more. */
  action: "try" | "connect" | "account" | "machines";
  /** The action rests while a try runs. */
  resting: boolean;
  /** The card can be put away: it says only that the machine is asleep or
      offline, which stays so until it is back. */
  closable: boolean;
}

export function cloneConnection(path: string): string | null {
  if (!offFor(path)) return null;
  const reach = reachOf(path);
  if (!reach) return "Reconnecting to the machine running this clone.";
  return reach.text.replace("Its sessions keep running there.", "The clone keeps running there.")
    .replace("Its sessions wait there and come back when it wakes.", "The clone waits until it wakes.");
}

export function reachOf(path: string): Reach | null {
  const host = hostOf(path);
  if (host === null) return null;
  const standing = reconnect.hosts[host];
  if (standing === undefined || restartingOn(host) || blockedOn(host) !== null) return null;
  const name = machineName(host);
  const why = relayWhy(host);
  if (why !== null && standing.state === "reconnecting") {
    if ((why.why === "asleep" || why.why === "offline") && reconnect.putAway[host] === why.since) return null;
    return relayReach(host, why, name, standing.trying);
  }
  if (standing.state === "disconnected")
    return {
      host,
      text: `Disconnected from ${name}. Its sessions keep running there.`,
      status: null,
      turning: false,
      action: "connect",
      resting: false,
      closable: false,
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
  return { host, text, status, turning: standing.trying, action: "try", resting: standing.trying, closable: false };
}

/** What a reach line's button says. */
export const REACH_ACTION = { try: "Try now", connect: "Connect", account: "Settings", machines: "Settings" } as const;

/** Presses a reach line's button: tries the machine again, or opens the
    settings tab that says what to do. Nothing while a try runs. */
export function actOnReach(reach: Reach) {
  if (reach.resting) return;
  if (reach.action === "account") openChordAccount();
  else if (reach.action === "machines") openRemoteMachines();
  else void tryNow(reach.host);
}

/** Puts away the asleep or offline card of a reach line's machine: it
    stays away until the machine is seen online again, and a later spell
    away shows it anew. The machine's rows and its chip stay as they are. */
export function closeReach(reach: Reach) {
  if (!reach.closable) return;
  const why = relayWhy(reach.host);
  if (why === null || (why.why !== "asleep" && why.why !== "offline")) return;
  reconnect.putAway[reach.host] = why.since;
  keepPutAway(reach.host);
}

/** Forgets the cards put away of the machines the relay lists as there:
    seen online, a machine's card shows again the next time it is away. */
export function forgetSeenOnline() {
  for (const host of Object.keys(reconnect.putAway)) {
    const machine = relayMachine(host.slice(CHORD.length));
    if (machine === null || machine.state === "asleep" || machine.state === "offline") continue;
    delete reconnect.putAway[host];
    keepPutAway(host);
  }
}

/** The cards put away as the last run left them. An entry of a shape this
    version does not know is passed over. */
function readPutAway(): Record<string, number> {
  const out: Record<string, number> = {};
  for (const [host, since] of Object.entries(storedPutAway())) if (typeof since === "number") out[host] = since;
  return out;
}

function storedPutAway(): Record<string, unknown> {
  try {
    const kept = JSON.parse(windowStorage.getItem(PUT_AWAY_KEY) ?? "{}") as unknown;
    return kept !== null && typeof kept === "object" && !Array.isArray(kept) ? (kept as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}

/** Writes one machine's entry, leaving the others as they are kept, those
    of a shape this version does not know among them. */
function keepPutAway(host: string) {
  const kept = storedPutAway();
  const since = reconnect.putAway[host];
  if (since === undefined) delete kept[host];
  else kept[host] = since;
  try {
    windowStorage.setItem(PUT_AWAY_KEY, JSON.stringify(kept));
  } catch {
    // The card then stays away for this run only.
  }
}

/** What the composer of a machine out of reach for a reason of the
    relay's says. */
function relayComposer(why: RelayWhy, name: string): string {
  if (why.why === "asleep") return `${atStart(name)} is asleep. You can write once it wakes.`;
  if (why.why === "offline") return `${atStart(name)} is offline. You can write once it is back.`;
  if (why.why === "closed") return `${atStart(name)} doesn't let other machines open it. You can write once it does.`;
  return "Opening machines through your Chord account is off here. You can write once it is on.";
}

/** What a terminal of such a machine says along its foot. */
function relayTerminal(why: RelayWhy, name: string): string {
  if (why.why === "asleep") return `${atStart(name)} is asleep. Typing is off until it wakes.`;
  if (why.why === "offline") return `${atStart(name)} is offline. Typing is off until it is back.`;
  if (why.why === "closed") return `${atStart(name)} doesn't let other machines open it. Typing is off.`;
  return "Opening machines through your Chord account is off here. Typing is off.";
}

/** The line under a project of such a machine: what is wrong, what to do,
    and when it was last seen where that says anything. A try under way
    shows in place of when. */
function relayReach(host: string, why: RelayWhy, name: string, trying: boolean): Reach {
  const reach = (text: string, status: string | null, action: Reach["action"] = "try"): Reach => {
    const turning = trying && action === "try";
    const closable = why.why === "asleep" || why.why === "offline";
    return { host, text, status: turning ? "Trying now" : status, turning, action, resting: turning, closable };
  };
  switch (why.why) {
    case "asleep":
      return reach(
        `${atStart(name)} is asleep. Its sessions wait there and come back when it wakes.`,
        lastSeenLine(why.since, reconnect.now),
      );
    case "offline":
      return reach(
        `${atStart(name)} is offline. Once it is on and Chord runs there, its sessions come back here.`,
        lastSeenLine(why.since, reconnect.now),
      );
    case "closed":
      return reach(
        `${atStart(name)} doesn't let other machines open it. To open it from here, turn it on there: Settings › Your machines › Use this machine from my others.`,
        null,
      );
  }
  if (why.standing === "signed_out")
    return reach(
      `This app is signed out of your Chord account, which ${name} is opened through. Sign in to reach it.`,
      null,
      "account",
    );
  if (why.standing === "upgrade")
    return reach(`This Chord is too old to open machines through your account. Update it to reach ${name}.`, null, "machines");
  return reach(
    `Opening machines through your Chord account is off for now, so ${name} can't be reached. Its sessions keep running there.`,
    null,
    "machines",
  );
}

/** The row's note while its machine is away, or for a row that ended
    while it was. */
export function awayNote(key: string): string | null {
  const away = reconnect.away[key];
  if (away === undefined) return null;
  if (away.why === "update") return away.going?.on === true ? null : stoppedForUpdate(away.going);
  if (away.why === "restart") return "Stopped for the restart";
  return away.why === "away" ? "Ended while disconnected" : `Stopped after ${hours(away.limit)} idle`;
}

/** What the row of a turn an update cut says while it has not gone on,
    with why it could not where that is known. */
function stoppedForUpdate(going: Going | undefined): string {
  return going === undefined || going.on ? "Stopped for the update" : `Stopped for the update. ${going.why}`;
}

/** What an ended conversation's foot says, for one that ended while its
    machine was away from the window. */
export function awayFoot(key: string, path: string): string | null {
  const away = reconnect.away[key];
  const host = hostOf(path);
  if (away === undefined || host === null || away.why === "restart") return null;
  const name = machineName(host);
  if (away.why === "update") return away.going?.on === true ? null : `Stopped on ${name} for the update.`;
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

/** What this window has open on the machine. */
export function onHost(host: string) {
  const mine = (path: string) => hostOf(path) === host;
  const live = sessions.all.filter(
    (session) => mine(session.project) && (session.status === "running" || session.status === "starting"),
  );
  const shells = terminals.all.filter((shell) => mine(shell.project) && shell.ptyId !== null);
  return {
    sessions: live.length,
    working: live.filter((session) => session.working && session.needs === null).length,
    waiting: live.filter((session) => session.needs !== null || session.needsUser).length,
    shells: shells.length,
  };
}

let stopRequest = 0;

/** Only the host knows what other projects and computers have started. */
export async function askStopSessions(host: string) {
  const request = ++stopRequest;
  const preview = await core().remoteStopChecked(host, null).catch(() => null);
  if (request === stopRequest) reconnect.stopping = { host, preview };
}

function empty(preview: StopPreview | null) {
  return preview !== null && !preview.integrated.length && !preview.agents.length && !preview.terminals.length;
}

export async function stopSessions(stop: boolean) {
  const question = reconnect.stopping;
  reconnect.stopping = null;
  const request = ++stopRequest;
  if (!stop || question === null || empty(question.preview)) return;
  const { host, preview } = question;
  if (question.failed) return;
  try {
    if (preview === null) return await core().remoteStopSessions(host);
    const updated = await core().remoteStopChecked(host, preview);
    if (updated !== null && request === stopRequest)
      reconnect.stopping = { host, preview: updated, changed: true };
  } catch {
    // A counted confirmation never authorizes an unchecked retry.
    if (request === stopRequest) reconnect.stopping = { host, preview, failed: true };
  }
}

/** A count and its noun. */
function counted(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** "api", "api and web", "api, web and site". */
function listed(names: string[]): string {
  if (names.length <= 1) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** What runs on a machine and in which of its projects, as a sentence
    says them: "4 sessions and 2 shells", "api and web". Null where this
    window counts nothing and the machine said nothing either; a machine
    this app cannot use counts what its daemon said it runs. */
export function runningOn(host: string): { what: string; where: string | null } | null {
  const counts = onHost(host);
  const parts = [
    counts.sessions > 0 ? counted(counts.sessions, "session", "sessions") : null,
    counts.shells > 0 ? counted(counts.shells, "shell", "shells") : null,
  ].filter((part) => part !== null);
  if (parts.length === 0) {
    const running = machines.heard[host]?.running ?? null;
    if (running === null) return null;
    const told = [
      running.integrated > 0 ? counted(running.integrated, "session", "sessions") : null,
      running.ptys > 0 ? counted(running.ptys, "terminal", "terminals") : null,
    ].filter((part) => part !== null);
    return told.length === 0 ? null : { what: told.join(" and "), where: null };
  }
  const mine = (path: string) => hostOf(path) === host;
  const paths = new Set([
    ...sessions.all
      .filter((session) => mine(session.project) && (session.status === "running" || session.status === "starting"))
      .map((session) => session.project),
    ...terminals.all.filter((shell) => mine(shell.project) && shell.ptyId !== null).map((shell) => shell.project),
  ]);
  const ordered = [
    ...workspace.open.map((project) => project.path).filter((path) => paths.has(path)),
    ...[...paths].filter((path) => !workspace.open.some((project) => project.path === path)),
  ];
  const where = listed(ordered.map(projectLabel));
  return { what: parts.join(" and "), where: where === "" ? null : where };
}

/** What runs on a machine in one phrase: "4 sessions and 2 shells in api
    and web", or null. */
export function whatRuns(host: string): string | null {
  const runs = runningOn(host);
  if (runs === null) return null;
  return runs.where === null ? runs.what : `${runs.what} in ${runs.where}`;
}

/** Whether a machine is connected and this window counts nothing running
    there, where a waiting build goes in by itself. A row starting counts;
    a start not yet shown as a row, or a shell whose terminal has not
    started, does not. The daemon steps aside only where it runs nothing,
    so such a start fails at worst on the connection closing under it. */
export function idleOn(host: string): boolean {
  if (reconnect.hosts[host] !== undefined) return false;
  const counts = onHost(host);
  return counts.sessions === 0 && counts.shells === 0;
}

/** Asks first whether to restart a machine's Chord on the newer build.
    The machine is asked what it runs, so the question counts what other
    computers started there too; until it answers, what its hello said
    stands in. */
export function askRestart(host: string) {
  machines.asking = host;
  const running = machines.heard[host]?.running ?? null;
  machines.askedThere = running === null ? null : running.integrated + running.ptys;
  if (reconnect.hosts[host] !== undefined) return;
  void core()
    .remoteRunning(host)
    .then((entries) => {
      if (machines.asking === host) machines.askedThere = entries.length;
    })
    .catch(() => {});
}

/** The restart question's title, what stops, and what comes back. */
export function restartQuestion(host: string): { title: string; fact: string; after: string } {
  const name = machineName(host);
  const to = machines.heard[host]?.waiting ?? null;
  const counts = onHost(host);
  const runs = runningOn(host);
  // What the machine runs that this window does not show: another
  // computer's sessions in projects not open here.
  const shown = counts.sessions + counts.shells;
  const more = shown > 0 && machines.askedThere !== null ? machines.askedThere - shown : 0;
  const unseen = shown === 0 && runs === null ? (machines.askedThere ?? 0) : 0;
  const facts: string[] = [
    runs === null
      ? unseen > 0
        ? `This stops ${counted(unseen, "session or terminal", "sessions and terminals")} there that this window does not show.`
        : "Nothing runs there now."
      : `This stops ${runs.what} there${runs.where === null ? "" : `, in ${runs.where}`}${more > 0 ? `, and ${more} more this window does not show` : ""}.`,
  ];
  const doing = [
    counts.working > 0 ? `${counts.working} ${counts.working === 1 ? "is" : "are"} working` : null,
    counts.waiting > 0 ? `${counts.waiting} ${counts.waiting === 1 ? "is" : "are"} waiting on you` : null,
  ].filter((part) => part !== null);
  if (doing.length > 0) facts.push(`${doing.join(" and ")}; a running turn stops, and goes on once Chord is back.`);
  const others = othersOn(host);
  if (others.length > 0 && runs !== null)
    facts.push(`${othersNamed(host)} ${others.length === 1 ? "is" : "are"} following them too.`);
  const after = [
    counts.sessions > 0
      ? `The sessions come back${to === null ? "" : ` on ${to}`} with their conversations${counts.waiting > 0 ? " and what they ask of you" : ""}.`
      : null,
    counts.shells > 0 ? "The shells close." : null,
  ].filter((part) => part !== null);
  return {
    title: `Restart Chord on ${name} for the update?`,
    fact: facts.join(" "),
    after: after.join(" "),
  };
}

/** What a restart of a machine would stop, as the window counts it now. */
function stoppingOn(host: string): Pick<Restarting, "sessions" | "shells" | "busy" | "goes"> {
  const { sessions: live, shells } = onHost(host);
  const there = sessions.all.filter(
    (session) => hostOf(session.project) === host && (session.status === "running" || session.status === "starting"),
  );
  return {
    sessions: live,
    shells,
    busy: there.filter((session) => session.kind === "integrated" && (session.working || session.needs !== null)).map((session) => session.key),
    goes: there.filter(turnGoesOn).map((session) => session.key),
  };
}

/** A machine restarts on the build `to`. The core asks for the restart only
    from openings that start within RESTART_HOLD; past it the rows say what
    they would without it. Whether the machine was restarted is said by the
    opening that connects. */
function restartsFor(host: string, to: string, stopping: ReturnType<typeof stoppingOn>, updated = false) {
  const asked = (restartAsks += 1);
  machines.restarting[host] = { to, ...stopping, asked, ...(updated ? { updated } : {}) };
  setTimeout(() => {
    const restarting = machines.restarting[host];
    if (restarting?.asked === asked) restarting.overdue = true;
  }, RESTART_HOLD);
}

export async function updateMachine(device: string, host: string | null) {
  const updated = host === null ? null : updatingThere(host);
  const said = await core().relayUpdate(device);
  if (said.desktop) learnDesktop(device, true);
  if (said.updated !== undefined) updated?.(said.updated);
  return said;
}

/** A machine is asked to update itself, which restarts it on
    the build it puts in place: what that stops is counted now, and what is
    answered is called with that build once the machine says it. */
export function updatingThere(host: string): (to: string) => void {
  const stopping = stoppingOn(host);
  return (to) => restartsFor(host, to, stopping, true);
}

/** The restart question was answered. Yes stops everything on the
    machine and starts the newer build there. */
export async function answerRestart(yes: boolean) {
  const host = machines.asking;
  machines.asking = null;
  machines.askedThere = null;
  if (!yes || host === null) return;
  const heard = machines.heard[host];
  restartsFor(host, heard?.waiting ?? heard?.version ?? "", stoppingOn(host));
  try {
    await core().remoteRestart(host);
  } catch {
    delete machines.restarting[host];
  }
}

/** How long a restart the user confirmed is waited for, as the core asks
    for it. */
export const RESTART_HOLD = 120_000;

let restartAsks = 0;

/** The menu item's line under Stop sessions. */
export function stopLine(host: string): string {
  const others = othersNamed(host);
  return others === null ? "End all sessions in every project." : `End all sessions in every project, for ${others} too.`;
}

export function stopQuestion({ host, preview, changed, failed }: NonNullable<typeof reconnect.stopping>) {
  const name = machineName(host);
  if (failed) return { title: `${name} did not confirm the stop.`, fact: "", dismissOnly: true };
  if (empty(preview)) return { title: `Nothing is running on ${name}.`, fact: "", dismissOnly: true };
  const agents = preview === null ? 0 : preview.integrated.length + preview.agents.length;
  const terminals = preview?.terminals.length ?? 0;
  const what = [
    agents ? counted(agents, "agent", "agents") : null,
    terminals ? counted(terminals, "terminal", "terminals") : null,
  ].filter(Boolean).join(" and ");
  const facts = [];
  if (changed) facts.push("More sessions started. Nothing was stopped.");
  facts.push(`This stops all sessions on ${name} across every project, including those started on ${name} itself.`);
  const others = othersOn(host);
  if (others.length > 0)
    facts.push(`${othersNamed(host)} ${others.length === 1 ? "is" : "are"} following ${agents + terminals === 1 ? "it" : "them"} too.`);
  return { title: `Stop ${what || "all agents and terminals"} on ${name}?`, fact: facts.join(" "), dismissOnly: false };
}

/** Takes in where a machine's connection stands. */
export function heardState(news: RemoteState) {
  const host = news.host;
  if (news.state !== "connected") reviewerDisconnected(host);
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
    // Letting go of a machine ends a restart asked of it.
    delete machines.restarting[host];
    if (reconnect.hosts[host] === undefined) sessionStoreDisconnected(host);
    reconnect.hosts[host] = { state: "disconnected" };
    tick();
    return;
  }
  delete reconnect.hosts[host];
  tick();
  back(news);
  if (news.resumed) reviewerReconnected(host);
  // What another computer started there while this window was away.
  void adoptFrom(host);
}

/** A machine is back. Its terminals that are gone end, and where the
    daemon could not send what was missed, each conversation is read again
    or ends. What has no events to replay is read again either way. */
function back(news: Extract<RemoteState, { state: "connected" }>) {
  const host = news.host;
  machineBack(host);
  const on = (path: string) => hostOf(path) === host;
  const restarted = restartedBy(host);
  const why: Away = restarted === undefined ? { why: "away" } : { why: "update" };
  const requested = new Set(news.sessions?.requestedStops);
  for (const id of news.ended) {
    const row = sessions.all.find((session) => session.ptyId === id);
    if (row !== undefined) reconnect.away[row.key] = { ...why };
    const goes = row !== undefined && restarted !== undefined && cutThere(row, restarted.goes);
    const shell = terminals.all.find((one) => one.ptyId === id);
    if (shell !== undefined && restarted !== undefined) reconnect.closed[shell.key] = true;
    if (!sessionEnded({ id, code: null, clean: false, stopped: requested.has(id) })) shellEnded({ id, code: null, clean: false });
    if (goes) void goOnInTerminal(row.key, (going) => wentAfterUpdate(row.key, going));
  }
  if (news.questions !== undefined) {
    for (const session of sessions.all) {
      if (session.kind !== "integrated" || !on(session.project)) continue;
      const line = news.questions[session.token];
      if (!session.needsUser || !line) session.questionTurn = undefined;
      session.needsUser = line;
    }
  }
  if (restarted !== undefined) takeUpAfterRestart(host, restarted, news);
  else if (!news.resumed) {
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
      endedAway(session.key, requested.has(handle));
    }
  }
  retryProjects(host);
  void refreshClones(host);
  retake(host);
  for (const project of workspace.open) if (on(project.path)) void refreshProject(project.path);
  if (workspace.active !== null && on(workspace.active)) void refreshFiles();
}

/** Whether the opening that brought a machine back restarted its daemon,
    as its daemon event said just before, and what that stopped as the
    window counted it when it asked. A restart that did not happen, as on
    a try already under way when the user asked, is no restart here. A
    machine asked to update itself restarted where it is back on the build
    it said. */
function restartedBy(host: string): RestartedThere | undefined {
  const asked = machines.restarting[host];
  delete machines.restarting[host];
  const heard = machines.heard[host];
  const updated = asked?.updated === true && heard?.version === asked.to;
  if (heard === undefined || (heard.restarted !== true && !updated)) return undefined;
  // Said once, for this opening.
  heard.restarted = false;
  return { to: heard.version, busy: asked?.busy ?? [], goes: asked?.goes ?? [] };
}

/** What a restart of a machine left: the build it is back on, the
    conversations whose turn was under way or waited on the user, and the
    sessions whose turn goes on by itself, as counted when it was asked. */
interface RestartedThere {
  to: string;
  busy: string[];
  goes: string[];
}

/** Whether a machine's restart cut a turn of the row's that goes on by
    itself: one under way when the window last heard from there. */
function cutThere(session: Session, goes: string[]): boolean {
  return turnGoesOn(session) || (goes.includes(session.key) && !turnDone(session));
}

/** After a restart the window asked for: each conversation that ran on
    the machine is taken up again on the new build as Resume would, with a
    line in its thread, those kept while the machine refused this app
    among them, and goes on with a turn the restart cut. One that runs
    there still is read again, or taken up as a kept one is. */
function takeUpAfterRestart(host: string, restarted: RestartedThere, news: Extract<RemoteState, { state: "connected" }>) {
  const running = new Set((news.sessions?.integrated ?? []).map((entry) => entry.id));
  const line = `Stopped for the update · restarted on ${machineName(host)} with Chord ${restarted.to}`;
  for (const session of sessions.all) {
    if (session.kind !== "integrated" || hostOf(session.project) !== host) continue;
    const handle = handleOf(session.key);
    const keptAs = handle === null ? keptHandle(session.key) : null;
    // A turn's run may be heard to end before its machine goes away.
    const heardEnd = handle === null && keptAs === null;
    if (heardEnd && !(restarted.goes.includes(session.key) && sessionOver(session))) continue;
    const goes = cutThere(session, restarted.goes);
    if (handle !== null && running.has(handle)) {
      void readAgain(session.key, handle, null);
      continue;
    }
    if (keptAs !== null && running.has(keptAs)) continue;
    if (handle !== null) endedAway(session.key);
    else dropKept(session.key);
    updateLine(session.key, line);
    if (goes || restarted.busy.includes(session.key)) reconnect.away[session.key] = { why: "update" };
    void resume(session.key);
    if (goes) goOnAfterUpdate(session.key);
  }
}

function sessionOver(session: Session): boolean {
  return session.status === "exited" || session.status === "crashed";
}

/** A row that stopped for an update, or for a restart of Chord here, says
    so until it is opened. One that went on after the update says that
    instead, until it has something of its own to say: it asks, or left a
    line nobody has read. */
export function updateNote(key: string): string | null {
  const away = reconnect.away[key];
  if (away?.why === "restart") return "Stopped for the restart";
  if (away?.why !== "update") return null;
  if (away.going?.on !== true) return stoppedForUpdate(away.going);
  const row = byKey(key);
  if (row !== null && (row.needsUser || row.needs !== null || (row.unread && row.note !== null))) return null;
  return "Went on after the update";
}

/** Has a row that starts again after an update go on with the turn the
    update cut. `since`: from when a message of the user's comes first. */
export function goOnAfterUpdate(key: string, since?: number) {
  goOnWithTurn(key, (going) => wentAfterUpdate(key, going), since);
}

/** How a turn an update cut went on: its row says so, and where it did not,
    its thread too. */
function wentAfterUpdate(key: string, going: Going) {
  const away = reconnect.away[key];
  if (away?.why === "update") away.going = going;
  if (!going.on) updateLine(key, `The turn did not go on by itself. ${going.why}`);
}

/** A conversation here that ran as Chord quit, taken up again as it
    starts: the line in its thread says why it stopped, and a row whose
    turn was cut short says so until it is opened. `to` is the version
    Chord came back on when it changed. */
export function stoppedForRestart(key: string, to: string | null, cut: boolean, conversation: boolean) {
  if (conversation) lineUnderEarlier(key, to === null ? "Stopped for the restart" : `Stopped for the update · restarted with Chord ${to}`);
  if (cut) reconnect.away[key] = to === null ? { why: "restart" } : { why: "update" };
}

/** A shell that closed for an update says so where it was. */
export function shellClosedNote(key: string, path: string): string | null {
  const host = hostOf(path);
  if (host === null || reconnect.closed[key] !== true) return null;
  return `Closed for the update on ${machineName(host)}.`;
}

/** Takes up what was kept on a machine and could not be shown while it
    was out of reach: its conversations, its agent terminals and its
    shells. */
function retake(host: string) {
  retakeConversations(host);
  retakeTerminals(host);
  retakeShells(host);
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
  reconnect.putAway = { ...readPutAway(), ...reconnect.putAway };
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
  // A row that stopped for an update has said so once it is opened: the
  // one on screen as it stopped says so until another is opened first.
  let shownBefore: string | null = sessions.active;
  const stopSeen = $effect.root(() => {
    // Seen online, a machine's card put away shows again when it is next
    // away.
    $effect(() => {
      void relay.machines;
      untrack(forgetSeenOnline);
    });
    $effect(() => {
      const shown = activeSession();
      const key = shown?.key ?? null;
      if (key === shownBefore) return;
      shownBefore = key;
      const why = shown === null ? undefined : reconnect.away[shown.key]?.why;
      if (shown === null || (why !== "update" && why !== "restart")) return;
      if (shown.status === "running" || shown.status === "starting") delete reconnect.away[shown.key];
    });
  });
  return () => {
    stopSeen();
    for (const off of offs) off();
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
  ++stopRequest;
  reconnect.stopping = null;
  reconnect.closed = {};
  reconnect.putAway = {};
  reconnect.now = now();
}
