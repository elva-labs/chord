import { core, type HarnessId } from "$lib/core";
import type { SessionKind } from "$lib/sessionKind.svelte";
import { isProfileName } from "$lib/codexProfiles.svelte";
import { isStoredHarness } from "$lib/harness.svelte";
import { pendingMove, recordMove } from "$lib/sessionMoves.svelte";
import { cameBackOver, carryOver, workOver } from "$lib/conductor.svelte";
import { handleOf, keptHandle, reattach } from "$lib/integrated.svelte";
import { stoppedForRestart } from "$lib/reconnect.svelte";
import { pluginStarted, pluginStartOf, type PluginStart } from "$lib/pluginStarts.svelte";
import {
  activeSession,
  byKey,
  forProject,
  knownActive,
  midTurn,
  reopened,
  restoredOnScreen,
  sessions,
  takeUpTerminal,
  takingUpPty,
  unprompted,
  wake,
  type Session,
} from "$lib/sessions.svelte";
import { takeUp as takeUpShell, takingUpShell, terminals } from "$lib/terminals.svelte";
import { hostOf } from "$lib/remote.svelte";
import {
  isOpen,
  restoredInFront,
  untouched,
  workspace,
} from "$lib/workspace.svelte";

/**
 * The sessions that were open when the app quit.
 *
 * Every live row is on record, with the one on screen, and the record is
 * kept current as rows come and go. A row closed by hand leaves it; a quit
 * leaves it as it was. On the next start each comes back as a dormant row
 * in its project, and only the one on screen starts: the rest start when
 * they are selected. A session another session started is on record as
 * any other is, and comes back under the session that started it, which
 * the caller's own record still says, where it stood among the others: a
 * line from the user or from its starter starts it in its row. The record
 * says whether its work was over at the quit, so one that was only resting
 * toward being put away goes on resting toward it, and one the quit cut
 * off at work stays until it is woken, closed or stopped. A row a plugin
 * started is on record with that start, so its next run tells the core
 * again whose it is.
 *
 * A row comes back unread if it was unread at the quit, with the line under
 * its name, as the sessions keep it by id; the one the restore puts on
 * screen is not read by being put there.
 *
 * A session here that ran as Chord quit, or as it closed without quitting,
 * is taken up again by itself when the app starts, as Resume would, where
 * a row left at rest waits to be selected. Its thread says it stopped for
 * the restart, or for the update where the app came back on another
 * version, and a row whose turn the quit cut short says so until it is
 * opened. Its shells are not started again. A window reloaded while the
 * app runs takes up what the core still runs instead, and starts nothing.
 * While the app ends, the record stays as it was when the end began, as
 * the sessions it stops end.
 */

const KEY = "chord.open";

/** Where the shells on other machines are on record. */
const SHELLS_KEY = "chord.remoteShells";

/** A shell on another machine as it is remembered: its pty runs on there
    after the app ends, and is shown again when the app opens. */
interface KeptShell {
  project: string;
  /** The id of the session it was opened beside, or null for the
      project's own. */
  owner: string | null;
  ptyId: string;
}

/** A row as it is remembered: enough to resume it where it ran. */
interface Open {
  project: string;
  /** None for a session never prompted, whose harness gives it an id only
      with its first prompt: it comes back to start a new conversation. */
  id: string | null;
  agent: HarnessId;
  startIn: string | null;
  model: string | null;
  /** The model the agent said it ran on, for naming the row until it runs
      again; never what it is started on. A record from before, or of an
      agent that does not say, has none. */
  runsOn?: string;
  /** The account it ran under, by name; null for the agents' own. A record
      from before there were accounts has none, which reads as null. */
  account?: string | null;
  /** The Codex profile it ran under, by name. None for no profile. */
  profile?: string;
  /** How it ran. A record from before there were integrated sessions has
      none, which reads as a terminal. */
  kind?: "terminal" | "integrated";
  /** The core's id for an integrated session while it ran, which a window
      reloaded while the core still runs it takes it up by. */
  handle?: string | null;
  /** The token that run was started with, which its tools name it by
      until it stops. A record from before has none: that run's token is
      the one kept for the session, or for a session from before there
      were tokens its id. */
  token?: string;
  /** Whether the session had been spoken to, so a session taken up again
      says it has earlier messages only when it has. A record from before
      says nothing, which reads as spoken to. */
  spoken?: boolean;
  /** It ran its own way, whatever its agent's setting says. A record from
      before says nothing, which reads as following the setting. */
  own?: boolean;
  /** The way its agent's setting had it due to move to and it had not yet,
      which it starts as once it is woken. */
  moves?: SessionKind;
  /** It runs in a worktree the app made for it. A record from before says
      nothing, which reads as not. */
  made?: boolean;
  /** Another session started it and its work was over: it was resting
      toward being put away. A record from before says nothing, which reads
      as not, so the row stays until it is woken, closed or stopped. */
  over?: boolean;
  /** The plugin's start the user said yes to, when a plugin started it,
      which every run of the row tells the core again. */
  plugin?: PluginStart;
  /** When the session was last active, in milliseconds. A record from
      before says nothing, which reads the time from the conversation's
      stored record. */
  active?: number;
  /** The pty of a terminal session on another machine, which runs on
      there after the app ends and is shown again when it opens. */
  pty?: string;
  /** A session here ran: the next start of the app takes it up again by
      itself. A record from before says nothing, which reads as not. */
  ran?: boolean;
  /** Its turn was under way, which the app's end cuts short. */
  cut?: boolean;
}

const isPluginStart = (start: unknown): start is PluginStart => {
  if (typeof start !== "object" || start === null) return false;
  const { source, plugin, project, request } = start as Record<string, unknown>;
  return (
    typeof source === "string" &&
    typeof plugin === "string" &&
    typeof project === "string" &&
    typeof request === "string"
  );
};

/** The way a row is due to move to and has not yet, as the record keeps
    it. */
function movesOf(session: Session): { moves?: SessionKind } {
  const to = pendingMove(session);
  return to === null ? {} : { moves: to };
}

/** The plugin's start a row is on record with, when a plugin started it. */
function pluginOf(session: Session): { plugin?: PluginStart } {
  const start = pluginStartOf(session.key);
  return start === null ? {} : { plugin: { ...start } };
}

/** The pty of a terminal session on another machine, which runs on there
    when the app ends: a running one's, or one brought back and not yet
    shown again. */
function ptyOf(session: Session): { pty?: string } {
  if (session.kind !== "terminal" || hostOf(session.project) === null) return {};
  const pty = session.status === "running" ? session.ptyId : takingUpPty(session.key);
  return pty === null ? {} : { pty };
}

/** The shells on other machines whose pty runs there, as the record keeps
    them. */
function keptShells(): KeptShell[] {
  return terminals.all.flatMap((shell) => {
    if (hostOf(shell.project) === null) return [];
    const ptyId = shell.status === "running" ? shell.ptyId : takingUpShell(shell.key);
    if (ptyId === null) return [];
    const owner = shell.session === null ? null : (sessions.all.find((session) => session.key === shell.session)?.id ?? null);
    return [{ project: shell.project, owner, ptyId }];
  });
}

function isKeptShell(entry: unknown): entry is KeptShell {
  if (typeof entry !== "object" || entry === null) return false;
  const { project, owner, ptyId } = entry as Record<string, unknown>;
  return (
    typeof project === "string" &&
    hostOf(project) !== null &&
    (owner === null || typeof owner === "string") &&
    typeof ptyId === "string" &&
    ptyId.startsWith("ssh://")
  );
}

function readShells(): KeptShell[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(SHELLS_KEY) ?? "[]");
    return Array.isArray(stored) ? stored.filter(isKeptShell) : [];
  } catch {
    return [];
  }
}

function writeShells(shells: KeptShell[]) {
  try {
    localStorage.setItem(SHELLS_KEY, JSON.stringify(shells));
  } catch {
    // Non-fatal: the shells on other machines are not shown again.
  }
}

/** When a row was last active, as the record keeps it, when that is
    known. */
function activeOf(session: Session): { active?: number } {
  const at = knownActive(session);
  return at === null ? {} : { active: at };
}

function onRecord(session: Session): boolean {
  return (
    (session.id !== null || unprompted(session)) &&
    (session.status === "dormant" ||
      session.status === "starting" ||
      session.status === "running")
  );
}

function isOpenEntry(entry: unknown): entry is Open {
  if (typeof entry !== "object" || entry === null) return false;
  const {
    project,
    id,
    agent,
    startIn,
    model,
    runsOn,
    account,
    profile,
    kind,
    handle,
    spoken,
    token,
    own,
    moves,
    made,
    over,
    plugin,
    active,
    pty,
    ran,
    cut,
  } = entry as Record<string, unknown>;
  return (
    typeof project === "string" &&
    (typeof id === "string" || (id === null && kind !== "integrated")) &&
    isStoredHarness(agent) &&
    (startIn === null || typeof startIn === "string") &&
    (model === null || typeof model === "string") &&
    (runsOn === undefined || typeof runsOn === "string") &&
    (account === undefined || account === null || typeof account === "string") &&
    (profile === undefined || (typeof profile === "string" && isProfileName(profile))) &&
    (kind === undefined || kind === "terminal" || kind === "integrated") &&
    (handle === undefined || handle === null || typeof handle === "string") &&
    (spoken === undefined || typeof spoken === "boolean") &&
    (token === undefined || (typeof token === "string" && token !== "")) &&
    (own === undefined || typeof own === "boolean") &&
    (moves === undefined || moves === "terminal" || moves === "integrated") &&
    (made === undefined || typeof made === "boolean") &&
    (over === undefined || typeof over === "boolean") &&
    (active === undefined || typeof active === "number") &&
    (pty === undefined || (typeof pty === "string" && pty.startsWith(`ssh://`))) &&
    (ran === undefined || typeof ran === "boolean") &&
    (cut === undefined || typeof cut === "boolean") &&
    (plugin === undefined || (isPluginStart(plugin) && plugin.project === project))
  );
}

/** What was on record at the last quit, with the version of the app
    that wrote it where it said. A corrupt record is nothing open. */
function read(): { open: Open[]; active: string | null; version: string | null } {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw === null) return { open: [], active: null, version: null };
    const stored: unknown = JSON.parse(raw);
    if (typeof stored !== "object" || stored === null)
      return { open: [], active: null, version: null };
    const { open, active, version } = stored as Record<string, unknown>;
    return {
      open: Array.isArray(open) ? open.filter(isOpenEntry) : [],
      active: typeof active === "string" ? active : null,
      version: typeof version === "string" ? version : null,
    };
  } catch {
    return { open: [], active: null, version: null };
  }
}

/** Writes the record. Its flag says this version also keeps, under a key
    of its own, what waits on the user in each row: a version before writes
    the record without it, which tells the next start that what is kept of
    the rows' waiting is older than the rows. */
function write(open: Open[], active: string | null, version: string | null) {
  try {
    localStorage.setItem(KEY, JSON.stringify({ open, active, waiting: true, ...(version === null ? {} : { version }) }));
  } catch {
    // Non-fatal: the sessions do not come back after a restart.
  }
}

/** Where this window keeps that the app has started it before, which a
    reload of the window keeps and a start of the app does not. */
const STARTED_KEY = "chord.started";

/** Whether this is the app's start rather than a reload of its window,
    which the next call no longer is. */
function appStarting(): boolean {
  try {
    const first = sessionStorage.getItem(STARTED_KEY) === null;
    sessionStorage.setItem(STARTED_KEY, "1");
    return first;
  } catch {
    return false;
  }
}

/** The app is ending: the sessions it stops end with it, and the record
    keeps them as they were. */
let ending = false;

export function appEnding() {
  ending = true;
}

/** The app's version, once the core says it. */
const app = $state<{ version: string | null }>({ version: null });

/** Whether a row on record ran here, so the next start takes it up. */
function ranHere(session: Session): { ran?: true; cut?: true } {
  if (hostOf(session.project) !== null) return {};
  if (session.status !== "starting" && session.status !== "running") return {};
  return midTurn(session) ? { ran: true, cut: true } : { ran: true };
}

/** Whether the window has settled on what is on screen as it starts: the
    projects on this machine are back, with the sessions that were open in
    them, and the one on screen is chosen. */
export const startup = $state({ settled: false });

/** Settles the start once the restore does, whether it brought everything
    back or failed on the way: what waits on the start must not wait for
    the life of the window. */
export function settleWhen(restored: Promise<unknown>): Promise<void> {
  const settle = () => {
    startup.settled = true;
  };
  return restored.then(settle, settle);
}

/**
 * Brings back the sessions that were open, in the projects that are, and
 * from then on keeps the record current. Call once the projects on this
 * machine are back. `arriving` names the projects on other machines still
 * on their way, each with a promise that settles once it is open or has
 * been given up: their sessions stay on record meanwhile, come back when
 * the project does, and leave the record when it does not. Returns a stop
 * function.
 */
export function reopen(
  arriving: ReadonlyMap<string, Promise<void>> = new Map(),
  /** The orchestrator folder once it is known: its sessions are on record
      like any project's, though it is never an open project. */
  conductor: Promise<string | null> | null = null,
  /** The chats folder once it is known, which is the same. */
  chatsFolder: Promise<string | null> | null = null,
): () => void {
  const { open, active, version: was } = read();
  ending = false;
  const starting = appStarting();
  const version = Promise.resolve()
    .then(() => core().aboutInfo())
    .then(
      (about) => {
        app.version = about.version;
        return about.version;
      },
      () => null,
    );
  // The version it came back on, where it changed since the quit.
  const to = version.then((now) => (was !== null && now !== null && now !== was ? now : null));
  // A session here that ran as the app quit is taken up again as Resume
  // would, once nothing runs of it any more: after a reload what the core
  // still runs is taken up instead, and nothing is started.
  const takeUp = (row: Session, entry: Open, attached: Promise<unknown> | null) => {
    if (!starting || entry.ran !== true || hostOf(entry.project) !== null) return;
    void Promise.all([attached, to]).then(([how, version]) => {
      if (how !== null && how !== "gone") return;
      // The row on screen may have started meanwhile, as it would have
      // anyway; one closed or ended meanwhile is left as it is.
      const now = byKey(row.key);
      if (now === null || (now.status !== "dormant" && now.status !== "starting" && now.status !== "running")) return;
      stoppedForRestart(row.key, version, entry.cut === true, row.kind === "integrated");
      wake(row.key);
    });
  };
  // What an earlier version kept of an open session's starts under the
  // folder it called from is that session's from here.
  carryOver(open.filter((entry): entry is Open & { id: string } => entry.id !== null));
  const folders = [conductor, chatsFolder].filter((folder) => folder !== null);
  const known = new Set<string>();
  const here = (project: string) => isOpen(project) || known.has(project);
  const bring = (entry: Open) => {
    if (!here(entry.project)) return;
    if (entry.id !== null && sessions.all.some((session) => session.id === entry.id)) return;
    // A run the core may still be running is taken up under the token it
    // was started with; anything else starts afresh, under a token the
    // row is given now.
    const running =
      entry.kind === "integrated" && entry.handle && entry.id !== null
        ? (entry.token ?? sessions.tokens[entry.id]?.token ?? entry.id)
        : null;
    const row = reopened(
      entry.project,
      entry.id,
      entry.agent,
      entry.startIn,
      entry.model,
      entry.account ?? null,
      entry.kind ?? "terminal",
      null,
      true,
      running,
      entry.own === true,
    );
    row.madeTree = entry.made === true;
    row.runsOn = entry.runsOn ?? null;
    row.activeAt = entry.active ?? null;
    row.profile = entry.profile ?? null;
    if (entry.over === true) cameBackOver(row.key);
    if (entry.moves !== undefined) recordMove(row.key, entry.moves);
    if (entry.plugin !== undefined) pluginStarted(row.key, entry.plugin);
    // A window reloaded while the core still runs the session takes it up
    // where it is; after a restart there is nothing to take up, and the
    // row waits to be resumed like any other.
    const attached =
      row.kind === "integrated" && entry.handle ? reattach(row.key, entry.handle, entry.spoken ?? true) : null;
    // A terminal on another machine ran on there: it is shown again.
    if (row.kind === "terminal" && entry.pty !== undefined) takeUpTerminal(row.key, entry.pty);
    takeUp(row, entry, attached);
  };
  // A shell on another machine ran on there too, beside the session it was
  // opened by where that came back, else as its project's own.
  const bringShell = (shell: KeptShell) => {
    const owner = shell.owner === null ? null : (sessions.all.find((session) => session.id === shell.owner) ?? null);
    takeUpShell({ project: shell.project, session: owner?.key ?? null }, shell.ptyId);
  };
  // The session on screen at the quit comes back once its project is in
  // front, while nothing else is on screen. No other session is opened in
  // its place.
  const front = (project: string | null) => {
    if (project === null || activeSession() !== null) return;
    const wanted = active === null ? undefined : forProject(project).find((session) => session.id === active);
    if (wanted === undefined) return;
    sessions.active = wanted.key;
    restoredOnScreen(wanted.key);
    restoredInFront();
  };

  // A session in a folder that is not open may be in the orchestrator or
  // chats folder, each known only once the core says where it is: it stays
  // on record until then.
  const waiting = open.filter(
    (entry) => !isOpen(entry.project) && (arriving.has(entry.project) || folders.length > 0),
  );
  let held = $state(waiting);
  for (const entry of open) bring(entry);
  const shells = readShells();
  let heldShells = $state(shells.filter((shell) => !here(shell.project)));
  for (const shell of shells) if (here(shell.project)) bringShell(shell);
  front(workspace.active);
  startup.settled = true;

  let stopped = false;
  let unsettled = folders.length;
  for (const folder of folders)
    void folder.then((dir) => {
      if (stopped) return;
      unsettled -= 1;
      if (dir !== null) known.add(dir);
      const theirs = held.filter((entry) => entry.project === dir);
      held = held.filter(
        (entry) => entry.project !== dir && (arriving.has(entry.project) || unsettled > 0),
      );
      for (const entry of theirs) bring(entry);
      if (dir !== null && workspace.active === dir) front(dir);
    });
  for (const [project, arrived] of arriving) {
    const settle = () => {
      if (stopped) return;
      const theirs = held.filter((entry) => entry.project === project);
      held = held.filter((entry) => entry.project !== project);
      for (const entry of theirs) bring(entry);
      const shellsThere = heldShells.filter((shell) => shell.project === project);
      heldShells = heldShells.filter((shell) => shell.project !== project);
      for (const shell of shellsThere) if (here(shell.project)) bringShell(shell);
      if (workspace.active === project) front(project);
    };
    void arrived.then(settle, settle);
  }

  const stop = $effect.root(() => {
    $effect(() => {
      const version = app.version;
      if (ending) return;
      const shown = activeSession()?.id ?? null;
      // While the session on screen at the quit waits for its machine and
      // nothing has been chosen since, it stays the one on record.
      const kept = held.some((entry) => entry.id === active) && untouched();
      write(
        [
          ...sessions.all.filter(onRecord).map((session) => ({
            project: session.project,
            id: session.id,
            agent: session.agent,
            startIn: session.startIn,
            model: session.model,
            ...(session.runsOn !== null ? { runsOn: session.runsOn } : {}),
            account: session.account,
            ...(session.profile !== null ? { profile: session.profile } : {}),
            kind: session.kind,
            ...(session.ownWay ? { own: true } : {}),
            ...(session.madeTree ? { made: true } : {}),
            ...(workOver(session) ? { over: true } : {}),
            ...activeOf(session),
            ...movesOf(session),
            ...pluginOf(session),
            ...ptyOf(session),
            ...ranHere(session),
            ...(session.kind === "integrated"
              ? { handle: handleOf(session.key) ?? keptHandle(session.key), spoken: session.engaged, token: session.token }
              : {}),
          })),
          ...held,
        ],
        kept ? active : shown,
        version,
      );
      writeShells([...keptShells(), ...heldShells]);
    });
  });
  return () => {
    stopped = true;
    stop();
  };
}
