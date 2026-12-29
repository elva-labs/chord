/**
 * The Chord each machine runs, as the window hears it on every opening of
 * a machine's connection, and what the window says of it.
 *
 * A newer build put on a machine waits there while the daemon at the
 * older one runs sessions; the two still speak, so the window only says it
 * once, in a toast, and in Settings. A daemon too old for this app, or one
 * newer than it, refuses the hello: its sessions keep running there, but
 * this window cannot use them until one side is updated. Each toast shows
 * once per app start for a machine and comes back only when what it says
 * changes. The version each machine was last seen with is kept across app
 * starts, for Settings, and so is which of the account's machines are
 * desktops, which update themselves as apps.
 */

import { windowStorage } from "$lib/windowStorage";
import { core, type RemoteDaemon } from "$lib/core";
import { relay } from "$lib/relay.svelte";
import { CHORD } from "$lib/remotePath";

/** Where a machine's Chord stands against this app. */
export type MachineState =
  /** A newer build waits there while the daemon runs sessions. */
  | "waiting"
  /** The daemon is too old for this app, and a newer build waits there:
      a restart starts it. */
  | "restart"
  /** The daemon is too old for this app, and nothing newer is there. */
  | "update"
  /** The daemon is newer than this app. */
  | "newer"
  | "current";

/** What a machine was last seen with. */
export interface Seen {
  version: string;
  at: number;
}

/** A machine the window asked to restart, until it is back or let go of. */
export interface Restarting {
  /** The build it comes back on. */
  to: string;
  /** What stops there, as the window counted it. */
  sessions: number;
  shells: number;
  /** The conversations whose turn was running or waiting on the user. */
  busy: string[];
  /** The sessions whose running turn goes on by itself once it is back. */
  goes: string[];
  /** The machine was asked to update itself, so being back on that build
      is its restart. */
  updated?: boolean;
  /** Which ask this is, so a later one is not ended by an earlier's
      timer. */
  asked: number;
  /** The restart is no longer waited for: the rows stop saying
      Restarting, while what it would stop is kept for an opening that
      restarted it still. */
  overdue?: boolean;
}

const SEEN_KEY = "chord.machines.seen";
const DESKTOPS_KEY = "chord.machines.desktops";

export const machines = $state({
  /** What the latest opening of each machine heard this run, by host. */
  heard: {} as Record<string, RemoteDaemon>,
  /** This app's own version, once read. */
  app: null as string | null,
  /** What each machine was last seen with, across app starts, by host. */
  seen: {} as Record<string, Seen>,
  /** The account's machines known to be desktops, across app starts, by
      device id. */
  desktops: {} as Record<string, true>,
  /** The machines the window asked to restart, by host. */
  restarting: {} as Record<string, Restarting>,
  /** The toasts put away, by host: what each said as it was. */
  putAway: {} as Record<string, string>,
  /** The machine whose restart is asked about, while the question is up. */
  asking: null as string | null,
  /** How many sessions and terminals that machine runs, as it said while
      the question is up, or null until it says. */
  askedThere: null as number | null,
  /** The newer build each machine was asked to step aside for since this
      window last counted something running there, by host. */
  retired: {} as Record<string, string>,
});

/** Where a machine's Chord stands, or null for one not heard this run. */
export function stateOf(host: string): MachineState | null {
  const heard = machines.heard[host];
  if (heard === undefined) return null;
  if (heard.refused === "app") return "newer";
  if (heard.refused === "daemon") return heard.waiting === null ? "update" : "restart";
  return heard.waiting === null ? "current" : "waiting";
}

/** Whether the window asked the machine to restart, it is not back, and
    the restart is still waited for. */
export function restartingOn(host: string | null): boolean {
  if (host === null) return false;
  const restarting = machines.restarting[host];
  return restarting !== undefined && restarting.overdue !== true;
}

/** What a toast for the machine says, as a key: the state and the
    versions, so it comes back only when one of them changes. */
export function toastKey(host: string): string | null {
  const heard = machines.heard[host];
  const state = stateOf(host);
  if (heard === undefined || state === null || state === "current") return null;
  return `${state}:${heard.version}:${heard.waiting ?? ""}`;
}

/** Whether the machine's toast was put away as it is now. */
export function putAway(host: string): boolean {
  const key = toastKey(host);
  return key !== null && machines.putAway[host] === key;
}

/** Later: the toast goes until what it says changes or the app starts
    again. */
export function putToastAway(host: string) {
  const key = toastKey(host);
  if (key !== null) machines.putAway[host] = key;
}

/** A command that updates Chord on a machine, run there, and when it is
    the one to run where there is more than one. */
export interface UpdateLine {
  label: string | null;
  command: string;
}

const BREW_UPGRADE = "brew upgrade chord-remote";
const SCRIPT = "curl -fsSL https://raw.githubusercontent.com/elva-labs/chord/main/scripts/install-remote.sh";

/** Runs the install script. By itself it takes the latest stable release,
    so an app that is a pre-release names its own. */
function installScript(): string {
  const version = machines.app;
  return version?.includes("-") ? `${SCRIPT} | CHORD_VERSION=v${version} sh` : `${SCRIPT} | sh`;
}

/** Signs a server in to the account. The install script puts the program
    here and leaves the PATH as it is. */
export const SIGN_IN = "~/.chord/bin/chord-remote sign-in";

/** Puts Chord on a server and signs it in, in one line to run there. */
export function addServer(): UpdateLine[] {
  return [{ label: null, command: `${installScript()} && ${SIGN_IN}` }];
}

/** The commands that update Chord on a machine: the one its daemon said
    it was put there with, or both, each labelled, where it did not say,
    as a daemon too old to say it does not. */
export function updateCommands(host: string): UpdateLine[] {
  const installed = machines.heard[host]?.installed ?? null;
  if (installed === "brew") return [{ label: null, command: BREW_UPGRADE }];
  if (installed === "script") return [{ label: null, command: installScript() }];
  return [
    { label: "With Homebrew", command: BREW_UPGRADE },
    { label: "Otherwise", command: installScript() },
  ];
}

/** What an opening of a machine heard of its daemon. */
export function heardDaemon(seen: RemoteDaemon) {
  machines.heard[seen.host] = seen;
  // The opening that asked for the restart still found a daemon that
  // refuses this app: no build there takes it.
  if (seen.restarted === true && seen.refused !== null) delete machines.restarting[seen.host];
  machines.seen[seen.host] = { version: seen.version, at: seen.at };
  try {
    windowStorage.setItem(SEEN_KEY, JSON.stringify(machines.seen));
  } catch {
    // Settings then say what this run heard, and nothing of the last.
  }
}

function readSeen(): Record<string, Seen> {
  try {
    const kept = JSON.parse(windowStorage.getItem(SEEN_KEY) ?? "{}") as unknown;
    if (kept === null || typeof kept !== "object" || Array.isArray(kept)) return {};
    const out: Record<string, Seen> = {};
    for (const [host, one] of Object.entries(kept as Record<string, Partial<Seen>>))
      if (typeof one?.version === "string" && typeof one.at === "number") out[host] = { version: one.version, at: one.at };
    return out;
  } catch {
    return {};
  }
}

/** Whether the machine `host` was heard this run to be a desktop, or a
    daemon, by its answer to the hello: a daemon's says how it was
    installed. Null where none was heard, or one that refused this app,
    which may be too old to say. */
function heardDesktop(host: string | null): boolean | null {
  const heard = host === null ? undefined : machines.heard[host];
  return heard === undefined || heard.refused !== null ? null : heard.installed === null;
}

/** Whether one of the account's machines is a desktop, as it said this run
    or an earlier one. One that never said is taken for a daemon. */
export function isDesktop(device: string, host: string | null): boolean {
  return heardDesktop(host) ?? machines.desktops[device] === true;
}

/** Keeps whether one of the account's machines is a desktop, as its answer
    to a hello or to Update there said. */
export function learnDesktop(device: string, desktop: boolean) {
  if ((machines.desktops[device] === true) === desktop) return;
  if (desktop) machines.desktops[device] = true;
  else delete machines.desktops[device];
  try {
    windowStorage.setItem(DESKTOPS_KEY, JSON.stringify(machines.desktops));
  } catch {
    // It is then known for this run only.
  }
}

function readDesktops(): Record<string, true> {
  try {
    const kept = JSON.parse(windowStorage.getItem(DESKTOPS_KEY) ?? "{}") as unknown;
    if (kept === null || typeof kept !== "object" || Array.isArray(kept)) return {};
    return Object.fromEntries(Object.entries(kept).flatMap(([device, is]) => (is === true ? [[device, true as const]] : [])));
  } catch {
    return {};
  }
}

/** Keeps what the account's machines heard this run said of being
    desktops, by the device each is listed as. */
function learnDesktops() {
  for (const { device, machine } of relay.machines) {
    const desktop = machine === null ? null : heardDesktop(`${CHORD}${machine}`);
    if (desktop !== null) learnDesktop(device, desktop);
  }
}

/** Asks a machine with a newer build waiting to step aside for it, where
    `idle` says nothing runs there for this window: once each time it goes
    from something running to nothing, and once for each build. The daemon
    steps aside only where it runs nothing itself, so one that says no, as
    while the window's rows are still being read or another computer's
    sessions run there, is asked again after the next thing there ends. */
export function retireIdle(idle: (host: string) => boolean) {
  for (const [host, heard] of Object.entries(machines.heard)) {
    if (stateOf(host) !== "waiting" || heard.waiting === null || restartingOn(host)) continue;
    if (!idle(host)) {
      if (machines.retired[host] !== undefined) delete machines.retired[host];
      continue;
    }
    if (machines.retired[host] === heard.waiting) continue;
    machines.retired[host] = heard.waiting;
    void core()
      .remoteRetire(host)
      .catch(() => false);
  }
}

/** Listens for as long as the window is open: what each opening hears,
    what was heard before the window started, and this app's version.
    `idle` says whether this window counts nothing running on a connected
    machine, where a waiting build goes in by itself. */
export async function followMachines(idle: (host: string) => boolean): Promise<() => void> {
  machines.seen = { ...readSeen(), ...machines.seen };
  machines.desktops = { ...readDesktops(), ...machines.desktops };
  // What is heard before the app says what it heard is newer, so it is
  // taken in after.
  let early: RemoteDaemon[] | null = [];
  const off = await core().onRemoteDaemon((seen) => (early === null ? heardDaemon(seen) : early.push(seen)));
  const before = await core()
    .remoteDaemons()
    .catch(() => []);
  for (const seen of before) heardDaemon(seen);
  const held = early;
  early = null;
  for (const seen of held) heardDaemon(seen);
  void core()
    .aboutInfo()
    .then((info) => (machines.app = info.version))
    .catch(() => {});
  const stop = $effect.root(() => {
    $effect(() => retireIdle(idle));
    $effect(learnDesktops);
  });
  return () => {
    off();
    stop();
  };
}

/** Test seam. */
export function resetMachines() {
  machines.heard = {};
  machines.app = null;
  machines.seen = {};
  machines.desktops = {};
  machines.restarting = {};
  machines.putAway = {};
  machines.asking = null;
  machines.askedThere = null;
  machines.retired = {};
}
