import { openingDrafts, recoverOpeningDrafts } from "$lib/openOn.svelte";
import { windowStorage } from "$lib/windowStorage";
import { tick } from "svelte";
import { files, showMedia } from "$lib/files.svelte";
import { viewerSettled } from "$lib/viewers.svelte";
import { desktopWriter, installedWindow, type Snapshot } from "$lib/desktopSnapshot";
import { limitRecords, limitsGoOn } from "$lib/sessionLimits";
import { modelRecords, recordedHarness, restoreModels } from "$lib/sessionModels";
import { broughtForward, currentOf, hiddenConversations, wentOnFromConversation } from "$lib/goingOn.svelte";
import { untrack } from "svelte";
import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { rowsRecorded, recordedArrivals, restoreArrivals } from "$lib/continuing.svelte";
import { core, type HarnessId, type SessionFork } from "$lib/core";
import { keepFork, startedForks, storedForks } from "$lib/forkStore.svelte";
import type { SessionKind } from "$lib/sessionKind.svelte";
import { isProfileName } from "$lib/codexProfiles.svelte";
import { firstRole, restoreFirstRole } from "$lib/sessionAgents.svelte";
import { readsOnlyByHand, turnedByHand } from "$lib/readsOnly.svelte";
import { harnessAt, isStoredHarness } from "$lib/harness.svelte";
import { pendingMove, recordMove } from "$lib/sessionMoves.svelte";
import { heldHere, movedAwayOf } from "$lib/movedAway.svelte";
import { conductor, cameBackOver, carryOver, desktopLinks, desktopStarters, startedFor, workOver } from "$lib/conductor.svelte";
import { linkFor, linkOf, handleOf, keptHandle, reattach, type Link } from "$lib/integrated.svelte";
import { earlierIdChanged } from "$lib/earlier.svelte";
import { turnGoesOn } from "$lib/cutTurn.svelte";
import { goOnAfterUpdate, stoppedForRestart } from "$lib/reconnect.svelte";
import { holdWaiting, waitingFor } from "$lib/terminalWork.svelte";
import { pluginStarted, pluginStartOf, type PluginStart } from "$lib/pluginStarts.svelte";
import {
  firstStartProblem,
  storedWorkflow,
  loadWaiting,
  waitingRecord,
  checkWaitingStore,
  activeSession,
  byKey,
  decidedSince,
  forProject,
  isDetached,
  keptGoesOn,
  knownActive,
  midTurn,
  movedForward,
  reopened,
  restoredOnScreen,
  sessions,
  startAfter,
  takeUpTerminal,
  takingUpPty,
  unprompted,
  wake,
  type HistoryEntry,
  type Session,
} from "$lib/sessions.svelte";
import { takeUp as takeUpShell, takingUpShell, terminals } from "$lib/terminals.svelte";
import { besideProject, hostOf, isFromSsh, isRemote, pathOn } from "$lib/remote.svelte";
import { startup } from "$lib/startup.svelte";
import { compareVersions } from "$lib/version";
import {
  isOpen,
  restoredInFront,
  remembersFront,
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
 * A session here that ran when the app quit or stopped unexpectedly is
 * taken up again by itself when the app starts, as Resume would, where a
 * row left at rest waits to be selected: the one on screen first, then the
 * rest a few at a time. Its thread says it stopped for the restart, or for
 * the update where the app came back on a newer version, and a row whose
 * turn the quit cut short says so until it is opened. Where Chord ended for
 * an update and came back on the newer version, a turn the agent was at
 * work on goes on by itself; one cut by a crash, or by a quit with no
 * update waiting, waits for the user. Its shells are not
 * started again. A window reloaded while the app runs takes up what the
 * core still runs instead, and starts nothing.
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
  first?: ReturnType<typeof firstStart>;
  startError?: string;
  trustPlace?: import("$lib/trust").TrustPlace;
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
  switchFromNotes?: boolean;
  /** Notes were switched off before the first start after arrival. */
  arrivedWhole?: boolean;
  /** The Codex profile it ran under, by name. None for no profile. */
  profile?: string;
  /** Its start named its account, so another machine without the
      account's folder refuses it. A record from before says nothing,
      which reads as not. */
  named?: boolean;
  /** How it ran. A record from before there were integrated sessions has
      none, which reads as a terminal. */
  kind?: "terminal" | "integrated";
  /** The core's id for an integrated session while it ran, which a window
      reloaded while the core still runs it takes it up by. */
  handle?: string | null;
  /** A run started elsewhere stays there when the row closes. */
  following?: boolean;
  /** The token that run was started with, which its tools name it by
      until it stops. A record from before has none: that run's token is
      the one kept for the session, or for a session from before there
      were tokens its id. */
  token?: string;
  removedHere?: number;
  detached?: boolean;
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
  /** Where a fork nothing was said in yet was forked from, which its next
      start forks again. A fork the session store holds has none. One that
      cannot be read is left out, and the row comes back without it. */
  fork?: unknown;
  /** The words that wait to be typed into its terminal, oldest first. Ones
      that cannot be read are left out, and the row comes back without
      them. */
  waiting?: unknown;
  /** A session here ran: the next start of the app takes it up again by
      itself. A record from before says nothing, which reads as not. */
  ran?: boolean;
  /** Its turn was under way, which the app's end cuts short. */
  cut?: boolean;
  /** That turn goes on by itself where an update cut it: the agent was at
      work on it, and neither asked the user nor was being stopped. A record
      from before says nothing, which reads as not. */
  goes?: boolean;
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
function keptShells(local = false): KeptShell[] {
  return terminals.all.flatMap((shell) => {
    if (!local && hostOf(shell.project) === null) return [];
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
    !isFromSsh(project) &&
    (owner === null || typeof owner === "string") &&
    typeof ptyId === "string" &&
    isRemote(ptyId)
  );
}

function readShells(): KeptShell[] {
  try {
    const stored: unknown = JSON.parse(windowStorage.getItem(SHELLS_KEY) ?? "[]");
    return Array.isArray(stored) ? stored.filter(isKeptShell) : [];
  } catch {
    return [];
  }
}

function writeShells(shells: KeptShell[]) {
  try {
    windowStorage.setItem(SHELLS_KEY, JSON.stringify(shells));
  } catch {
    // Non-fatal: the shells on other machines are not shown again.
  }
}

/** Where a row was forked from, where it is a fork nothing was said in
    yet, which the session store does not hold until something is. */
function forkOf(session: Session): { fork?: SessionFork } {
  if (session.kind !== "integrated" || session.id === null) return {};
  const host = hostOf(session.project);
  if (storedForks(host)?.has(session.id) === true) return {};
  const fork = startedForks(host)?.get(session.id);
  return fork === undefined ? {} : { fork: { ...fork } };
}

const isFork = (fork: unknown): fork is SessionFork => {
  if (typeof fork !== "object" || fork === null) return false;
  const { from, at, message, entry } = fork as Record<string, unknown>;
  return (
    typeof from === "string" &&
    from !== "" &&
    typeof at === "number" &&
    (message === undefined || typeof message === "string") &&
    (entry === undefined || typeof entry === "string")
  );
};

/** The words that wait to be typed into a row's terminal. */
function waitingOf(session: Session): { waiting?: string[] } {
  const words = waitingFor(session.key);
  return words.length === 0 ? {} : { waiting: [...words] };
}

const isWords = (words: unknown): words is string[] =>
  Array.isArray(words) && words.length > 0 && words.every((one) => typeof one === "string");

/** When a row was last active, as the record keeps it, when that is
    known. */
function activeOf(session: Session): { active?: number } {
  const at = knownActive(session);
  return at === null ? {} : { active: at };
}

function firstStart(row: Session) {
  const link = row.kind === "integrated" ? linkOf(row.key) : null;
  return {
    prompt: row.prompt, workflow: row.workflow, team: row.team,
    modeGiven: (link?.modeChosen ? link.conversation.settings.mode : null) ?? row.modeGiven,
    policy: link?.conversation.settings.policy ?? null,
    starter: startedFor(row.key), pluginPrompt: row.pluginPrompt ?? null, login: row.login ?? null,
    role: firstRole(row.key), readsOnly: readsOnlyByHand(row.key, null),
  };
}

/** A missing field cannot be treated as permission to use the harness defaults. */
function restoreFirstStart(row: Session, first: Open["first"]): boolean {
  if (!first) return false;
  const { prompt, modeGiven, policy, team, starter, pluginPrompt, login, role, readsOnly } = first;
  if (policy !== null) {
    const choices = harnessAt(row.project, row.agent)?.conversationPolicies;
    if (!policy || row.kind !== "integrated" || !choices?.some(choice => choice.id === policy.selected) ||
        !choices.some(choice => choice.id === policy.effective) || typeof policy.readsOnly !== "boolean" ||
        (policy.parentStanding !== null && (!Number.isInteger(policy.parentStanding) ||
          policy.parentStanding < 0 || policy.parentStanding > 5))) return false;
  }
  const workflow = storedWorkflow(first.workflow);
  if ([prompt, modeGiven, team, starter, pluginPrompt].some(value => value !== null && typeof value !== "string") ||
      (readsOnly !== null && typeof readsOnly !== "boolean") ||
      (first.workflow !== null && !workflow) ||
      (login !== null && (!login || login.harness !== row.agent || typeof login.folder !== "string" ||
        typeof login.defaultFolder !== "string" || (login.directory !== null && typeof login.directory !== "string") ||
        (login.account !== null && typeof login.account !== "string"))) ||
      !restoreFirstRole(row.key, row.agent, role)) return false;
  Object.assign(row, { prompt, modeGiven, team, workflow });
  if (policy) linkFor(row.key).conversation.settings.policy = policy;
  if (starter !== null) conductor.startedBy[row.key] = starter;
  if (pluginPrompt !== null) row.pluginPrompt = pluginPrompt;
  if (login) row.login = login;
  if (readsOnly !== null) turnedByHand(row.key, null, readsOnly, role.note !== null);
  return true;
}

function record(session: Session): Open {
  // A failed attach can leave a different run waiting behind the row.
  // Save ownership for the handle that will actually be retried.
  const waiting = session.kind === "integrated" && handleOf(session.key) === null ? keptHandle(session.key) : null;
  const following = waiting === null ? session.following : linkOf(session.key)?.startedHere !== waiting;
  const moved = heldHere(session) || (session.removedHere !== undefined && session.status === "dormant");
  return {
    project: session.project,
    id: session.id,
    ...(session.id === null && session.status === "failed" && session.firstRestored !== false ? { first: firstStart(session) } : {}),
    agent: session.agent,
    startIn: session.startIn,
    model: session.model,
    ...(session.runsOn !== null ? { runsOn: session.runsOn } : {}),
    account: session.account,
    ...(session.arrivedWhole ? { arrivedWhole: true } : {}),
    ...(session.switchFromNotes === undefined ? {} : { switchFromNotes: session.switchFromNotes }),
    ...(session.profile !== null ? { profile: session.profile } : {}),
    ...(session.accountNamed ? { named: true } : {}),
    kind: session.kind,
    ...(session.status === "failed" ? {
      token: session.token,
      startError: session.error || "The session could not start.",
      trustPlace: session.kind === "integrated" && linkFor(session.key).untrusted ? linkFor(session.key).trustPlace : undefined,
    } : {}),
    ...(moved ? { token: session.token, removedHere: session.removedHere } : {}),
    ...(session.detached === undefined ? {} : { detached: session.detached, token: session.token }),
    ...(following ? { following: true, token: session.token } : {}),
    ...(session.ownWay ? { own: true } : {}),
    ...(session.madeTree ? { made: true } : {}),
    ...(workOver(session) ? { over: true } : {}),
    ...activeOf(session),
    ...movesOf(session),
    ...pluginOf(session),
    ...ptyOf(session),
    ...forkOf(session),
    ...waitingOf(session),
    ...ranHere(session),
    ...(session.kind === "integrated"
      ? { handle: handleOf(session.key) ?? waiting, spoken: session.engaged, token: session.token }
      : {}),
  };
}

type EndedRow = Pick<Session, "status" | "exitCode" | "error">;

let connecting: (() => { rows: Open[]; shells: KeptShell[]; active: string | null }) | undefined;

interface Recovery {
  opening?: [string, string][];
  waitingFor: string | null;
  ended: [string, EndedRow][];
  open: Open[];
  front: string | null;
  drafts: [string, Pick<Link, "draft" | "images" | "mentions" | "files">][];
  terminals: [string, string][];
  shells: KeptShell[];
  media: typeof files.media;
}

/** Only the process running this window holds these values. In particular
    local pty ids and unsent words never enter the restart record. */
export function recoveryImages(): string {
  const images: [string, Link["images"]][] = [];
  for (const session of sessions.all) {
    if (session.kind !== "integrated") continue;
    const link = linkFor(session.key);
    if (link.images.length) images.push([session.token, link.images]);
  }
  return JSON.stringify(images);
}

export function recoverySnapshot(): string {
  const pending = connecting?.();
  const saved: Recovery = {
    waitingFor: pending?.active ?? null,
    ended: [],
    open: [],
    front: activeSession()?.token ?? null,
    drafts: [],
    opening: openingDrafts(),
    terminals: [],
    shells: [...keptShells(true), ...(pending?.shells ?? [])],
    media: files.media,
  };
  for (const session of sessions.all) {
    const { status, exitCode, error } = session;
    if (status === "exited" || status === "crashed" || status === "failed")
      saved.ended.push([session.token, { status, exitCode, error }]);
    if (session.kind === "integrated") {
      const { draft: typed, opening, images, mentions, files } = linkFor(session.key);
      const draft = [...(opening?.messages ?? []), typed].filter(Boolean).join("\n\n");
      if (draft || images.length || files.length || mentions.length)
        saved.drafts.push([session.token, { draft, images: [], mentions, files }]);
    } else {
      const pty = session.ptyId ?? takingUpPty(session.key);
      if (pty !== null) saved.terminals.push([session.token, pty]);
    }
    saved.open.push({ ...record(session), token: session.token });
  }
  if (pending) saved.open.push(...pending.rows);
  return JSON.stringify(saved);
}

function onRecord(session: Session): boolean {
  if (session.status === "failed") return !session.questionRow?.needsTrust;
  if (heldHere(session) && (session.id !== null || session.kind === "terminal")) return true;
  // What waits to be said outlives the run it waited for.
  if (waitingFor(session.key).length > 0 && (session.id !== null || session.kind === "terminal")) return true;
  return (
    (session.id !== null || unprompted(session)) &&
    (session.unread || session.status === "dormant" ||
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
    named,
    kind,
    handle,
    following,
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
    goes,
  } = entry as Record<string, unknown>;
  return (
    typeof project === "string" &&
    (typeof id === "string" || (id === null && (kind !== "integrated" || typeof (entry as Open).startError === "string"))) &&
    isStoredHarness(agent) &&
    (startIn === null || typeof startIn === "string") &&
    (model === null || typeof model === "string") &&
    (runsOn === undefined || typeof runsOn === "string") &&
    (account === undefined || account === null || typeof account === "string") &&
    (profile === undefined || (typeof profile === "string" && isProfileName(profile))) &&
    (named === undefined || typeof named === "boolean") &&
    (kind === undefined || kind === "terminal" || kind === "integrated") &&
    (handle === undefined || handle === null || typeof handle === "string") &&
    (following === undefined || typeof following === "boolean") &&
    (spoken === undefined || typeof spoken === "boolean") &&
    (token === undefined || (typeof token === "string" && token !== "")) &&
    (own === undefined || typeof own === "boolean") &&
    (moves === undefined || moves === "terminal" || moves === "integrated") &&
    (made === undefined || typeof made === "boolean") &&
    (over === undefined || typeof over === "boolean") &&
    (active === undefined || typeof active === "number") &&
    (pty === undefined || (typeof pty === "string" && isRemote(pty))) &&
    (ran === undefined || typeof ran === "boolean") &&
    (cut === undefined || typeof cut === "boolean") &&
    (goes === undefined || typeof goes === "boolean") &&
    (plugin === undefined || (isPluginStart(plugin) && plugin.project === project))
  );
}

/** The app as it wrote the record: its version and its run, where the
    record says them. */
interface Writer {
  version: string | null;
  run: string | null;
}

let restoredDesktop: Snapshot | undefined;
let saveDesktop: ((snapshot: Snapshot) => void) | undefined;

function validDesktop(value: unknown): value is Snapshot {
  const snapshot = value as Snapshot | undefined;
  return Array.isArray(snapshot?.rows?.open) && snapshot.rows.open.every(isOpenEntry) &&
    typeof snapshot.waiting === "object" && snapshot.waiting !== null && !Array.isArray(snapshot.waiting) &&
    (snapshot.rows.savedAt === undefined || Number.isFinite(snapshot.rows.savedAt));
}

/** Whether the window's own copy holds the record as it was last written. */
let mirrored = false;

function mirror(snapshot: Snapshot) {
  mirrored = false;
  try {
    const rows = snapshot.rows;
    windowStorage.setItem(KEY, JSON.stringify({ ...rows, marks: snapshot.waiting, models: snapshot.models }));
    if (rows.run) windowStorage.setItem("chord.desktopRun", rows.run);
    mirrored = true;
  } catch {
    // The local core still has the complete copy.
  }
}

/** Development windows have their own origin and use only its storage. */
export async function restoreDesktop() {
  restoredDesktop = undefined;
  saveDesktop = undefined;
  if (!installedWindow(import.meta.env.DEV, !!window.__CHORD_CORE__)) return;
  let held: Snapshot | undefined;
  let run: string | null = null;
  try {
    const rows = JSON.parse(windowStorage.getItem(KEY) ?? "null");
    const value = { rows, waiting: rows?.marks ?? JSON.parse(windowStorage.getItem("chord.waiting") ?? "{}"),
      models: rows?.models };
    if (validDesktop(value)) held = value;
    run = windowStorage.getItem("chord.desktopRun");
  } catch {
    // A missing window mirror leaves the core copy.
  }
  const local = core();
  const writer = await desktopWriter({
    valid: validDesktop,
    mirror,
    async read() {
      const stored = await local.sessionStoreGet("");
      if (!stored.stored || stored.unreadable) throw new Error("Session store unavailable");
      return stored.data;
    },
    async write(snapshot) {
      await local.sessionStoreUpdate("", { op: "desktop", snapshot });
    },
  }, held, run);
  saveDesktop = writer.save;
  restoredDesktop = writer.initial;
  if (writer.preferWindow) restoreModels(writer.data?.desktop?.models, true);
  if (restoredDesktop) {
    restoreModels(restoredDesktop.models);
    loadWaiting(restoredDesktop);
    if (writer.data) checkWaitingStore(writer.data);
  }
}

function read(): { open: Open[]; active: string | null } & Writer {
  const none = { open: [], active: null, version: null, run: null };
  try {
    const raw = restoredDesktop ? JSON.stringify(restoredDesktop.rows) : windowStorage.getItem(KEY);
    if (raw === null) return none;
    const stored: unknown = JSON.parse(raw);
    if (typeof stored !== "object" || stored === null) return none;
    restoreArrivals((stored as Record<string, unknown>).arrivals);
    const { open, unstarted, active, version, run } = stored as Record<string, unknown>;
    return {
      open: Array.isArray(open)
        ? open.concat(Array.isArray(unstarted) ? unstarted : []).filter(isOpenEntry).map((entry) => ({
            ...entry,
            startIn: entry.startIn === null ? null : besideProject(entry.project, entry.startIn),
          }))
        : [],
      active: typeof active === "string" ? active : null,
      version: typeof version === "string" ? version : null,
      run: typeof run === "string" ? run : null,
    };
  } catch {
    return none;
  }
}

/** Writes the record. Its flag says this version also keeps, under a key
    of its own, what waits on the user in each row: a version before writes
    the record without it, which tells the next start that what is kept of
    the rows' waiting is older than the rows. Where each row runs is
    written as its project's machine names it, which every version reads.
    Answers whether the window has it stored, which the next start reads. */
function write(open: Open[], active: string | null, { version, run }: Writer, arrivals: Record<string, string> = {}): boolean {
  // An older window rejects an entire snapshot with an integrated row
  // without a conversation. Keep these starts beside its list.
  const entries = open.map(entry => ({ ...entry, startIn: entry.startIn === null ? null : pathOn(entry.startIn) }));
  const unstarted = entries.filter(entry => entry.kind === "integrated" && entry.id === null);
  const rows = {
    open: entries.filter(entry => entry.kind !== "integrated" || entry.id !== null),
    ...(unstarted.length ? { unstarted } : {}),
    ...(Object.keys(arrivals).length ? { arrivals } : {}),
    active,
    waiting: true,
    ...(version === null ? {} : { version }),
    ...(run === null ? {} : { run }),
  };
  if (saveDesktop) {
    // A record that did not change is not written again.
    const starters = desktopStarters();
    saveDesktop({ rows, waiting: waitingRecord(), models: modelRecords(), limits: limitRecords(), starters, links: desktopLinks(starters) });
    return mirrored;
  }
  try {
    windowStorage.setItem(KEY, JSON.stringify(rows));
    return true;
  } catch {
    // Older versions only have the window copy.
    return false;
  }
}

/** The first version that says on the record which rows were opened by hand
    as sessions of their own. */
const SAYS_DETACHED = "1.0.0-beta.36";

/** The app is ending: the sessions it stops end with it, and the record
    keeps them as they were. */
let ending = false;

export function appEnding() {
  ending = true;
}

/** The app's version and run, once the core says them. */
const app = $state<{ version: string | null; run: string | null }>({ version: null, run: null });

/** What the record says of a row that ran. */
interface Ran {
  ran?: true;
  cut?: true;
  goes?: true;
}

/** What the record said ran of the rows this start takes up and has not
    yet: they stay on record as running until each is started or let be,
    so an app that ends again meanwhile takes them up on its next start. */
const owed = new SvelteMap<string, Ran>();

export function dueToResume(key: string): boolean {
  return owed.has(key);
}

/** Whether a row on record ran here, so the next start takes it up. One
    with no id has nothing to resume. */
function ranHere(session: Session): Ran {
  if (hostOf(session.project) !== null || session.id === null) return {};
  if (session.status === "dormant") return owed.get(session.key) ?? {};
  if (session.status !== "starting" && session.status !== "running") return {};
  if (turnGoesOn(session)) return { ran: true, cut: true, goes: true };
  return midTurn(session) ? { ran: true, cut: true } : { ran: true };
}

/** The version the app came back on where it is newer than `was`, or null
    for the same version or an older one, as a release taking over from a
    pre-release of the next. */
export function newerVersion(was: string | null, now: string | null): string | null {
  if (was === null || now === null) return null;
  return compareVersions(now, was) > 0 ? now : null;
}

/** Each row the start may take up, settled once it is known whether it
    is taken up. */
let deciding: Promise<void>[] = [];

/** Settles once the start has decided, for each row on record that ran,
    whether it is taken up. */
export function decided(): Promise<void> {
  return Promise.all(deciding).then(() => {});
}

/** How many sessions the start takes up at once, after the one on screen:
    the next starts as one of them is up. */
const AT_ONCE = 3;

/** How long a session taken up holds its place before the next starts
    anyway, where it is slow to come up. */
const HOLD_MS = 10_000;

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
  recovered: string | null = null,
): () => void {
  const { open: saved, active: last, version: was, run: wrote } = read();
  const recovery: Recovery | null = recovered === null ? null : JSON.parse(recovered);
  const frontRow = recovery?.open.find(row => row.token === recovery.front);
  if (recovery?.opening) recoverOpeningDrafts(recovery.opening);
  const unsent = new Map(recovery?.drafts);
  const ptys = new Map(recovery?.terminals);
  const ended = new Map(recovery?.ended);
  if (recovery) recovery.drafts = [];
  let active = recovery ? frontRow?.id ?? recovery.waitingFor : last;
  let open = recovery?.open ?? saved;
  ending = false;
  owed.clear();
  deciding = [];
  // A message of the user's from here on comes before a turn going on.
  const since = Date.now();
  // The app started since the record was written where the core's run is
  // another; a reload of the window finds its own. Where the core does not
  // say, nothing is started.
  const about = Promise.resolve()
    .then(() => core().aboutInfo())
    .then(
      ({ version, run, updateRun }) => {
        app.version = version;
        app.run = run === "" ? null : run;
        const to = newerVersion(was, version);
        // The run says as it ends whether it ends for an update.
        const forUpdate = to !== null && wrote !== null && updateRun === wrote;
        return { to, forUpdate, starting: !recovery && app.run !== null && app.run !== wrote };
      },
      () => ({ to: null, forUpdate: false, starting: false }),
    );
  // Taken up a few at a time, the next as one is up. The one on screen
  // does not wait its turn.
  type Owed = { key: string; to: string | null; cut: boolean; goes: boolean };
  const queue: Owed[] = [];
  // The rows in the queue, for hearing that one is woken before its turn.
  const queued = new SvelteSet<string>();
  const up = new SvelteSet<string>();
  // What lets a terminal start that waits for what it goes on with.
  const holds = new Map<string, () => void>();
  const letStart = (key: string) => {
    holds.get(key)?.();
    holds.delete(key);
  };
  const begin = (one: Owed) => {
    takeUpRow(one);
    letStart(one.key);
  };
  const takeUpRow = (one: Owed) => {
    owed.delete(one.key);
    const row = byKey(one.key);
    // The row on screen may have started meanwhile, as it would have
    // anyway; one closed or ended meanwhile is left as it is.
    if (row === null || (row.status !== "dormant" && row.status !== "starting" && row.status !== "running")) return;
    stoppedForRestart(row.key, one.to, one.cut, row.kind === "integrated");
    wake(row.key);
    if (one.goes) goOnAfterUpdate(row.key, since);
    if (byKey(one.key)?.status !== "starting") return;
    up.add(one.key);
    timers.push(setTimeout(() => done(one.key), HOLD_MS));
  };
  const next = () => {
    while (!stopped && up.size < AT_ONCE && queue.length > 0) {
      const one = queue.shift()!;
      queued.delete(one.key);
      begin(one);
    }
  };
  // One woken before its turn does not wait for it.
  const beginNow = (key: string) => {
    const at = queue.findIndex((one) => one.key === key);
    if (stopped || at < 0) return;
    const [one] = queue.splice(at, 1);
    queued.delete(key);
    begin(one);
  };
  const done = (key: string) => {
    if (up.delete(key)) next();
  };
  const timers: ReturnType<typeof setTimeout>[] = [];
  // A session here that ran as the app quit is taken up again as Resume
  // would, once nothing runs of it any more: after a reload what the core
  // still runs is taken up instead, and nothing is started.
  const takeUp = (row: Session, entry: Open, attached: Promise<unknown> | null) => {
    if (entry.ran !== true || entry.id === null || hostOf(entry.project) !== null) return;
    owed.set(row.key, {
      ran: true,
      ...(entry.cut === true ? { cut: true } : {}),
      ...(entry.goes === true ? { goes: true } : {}),
    });
    const decision = Promise.all([attached, about]).then(([how, { to, forUpdate, starting }]) => {
      if (stopped) return;
      // The core could not say: the row stays owed, for the next start.
      if (how === "failed") return;
      if (!starting || (how !== null && how !== "gone")) {
        owed.delete(row.key);
        return;
      }
      const one = { key: row.key, to, cut: entry.cut === true, goes: forUpdate && entry.goes === true };
      if (activeSession()?.key === row.key) begin(one);
      else {
        queue.push(one);
        queued.add(one.key);
        next();
      }
    });
    deciding.push(decision);
    // A terminal is started with what it goes on with, so one that starts
    // by itself, or is woken, waits until it is taken up or let be.
    if (entry.goes !== true) return;
    startAfter(row.key, new Promise<void>((resolve) => holds.set(row.key, resolve)));
    const settled = () => {
      if (!queued.has(row.key)) letStart(row.key);
    };
    void decision.then(settled, settled);
  };
  // A record written before the app ended without warning can name the
  // conversation a session has since gone on from. Its row comes back on
  // the one the session has now, so the session has one row.
  const saysDetached = recovery !== null || (was !== null && compareVersions(was, SAYS_DETACHED) >= 0);
  const aheadOf = (project: string, id: string, at: number | null, byHand: boolean, waiting: readonly Open[]): string | null => {
    const to = currentOf(project, id, at, byHand);
    return to === null || waiting.some((entry) => entry.id === to) || sessions.all.some((row) => row.id === to) ? null : to;
  };
  // The conversation each was saved on, by the one it comes back on.
  const cameFrom = new Map<string, string>();
  const forward = (entry: Open): Open => {
    if (recovery || !saysDetached || entry.id === null || entry.removedHere !== undefined || isFork(entry.fork)) return entry;
    if (entry.token && hostOf(entry.project) === null && movedAwayOf(entry.token)) return entry;
    const to = aheadOf(entry.project, entry.id, entry.active ?? null, entry.detached === true, open);
    if (to === null) return entry;
    const known = sessions.history[entry.project]?.find((row) => row.id === to);
    if (active === entry.id) active = to;
    cameFrom.set(to, cameFrom.get(entry.id) ?? entry.id);
    keptGoesOn(entry.id, to);
    const agent = known?.agent ?? recordedHarness(to, entry.project) ?? entry.agent;
    limitsGoOn({ key: null, project: entry.project, from: { id: entry.id, agent: entry.agent }, to: { id: to, agent } });
    return {
      ...entry,
      id: to,
      agent,
      account: known === undefined ? entry.account : known.account,
    };
  };
  open = open.map(forward);
  // What an earlier version kept of an open session's starts under the
  // folder it called from is that session's from here.
  carryOver(open.filter((entry): entry is Open & { id: string } => entry.id !== null));
  const folders = [conductor, chatsFolder].filter((folder) => folder !== null);
  const known = new Set<string>();
  const here = (project: string) => isOpen(project) || known.has(project);
  const hiddenByProject = new Map<string, Set<string>>();
  const stored = (key: string): Record<string, unknown> => { try { const value:unknown = JSON.parse(windowStorage.getItem(key) ?? "{}"); return value !== null && typeof value === "object" && !Array.isArray(value) ? value as Record<string,unknown> : {}; } catch { return {}; } };
  const marks = waitingRecord(), drafts = stored("chord.askDrafts");
  for (const project of new Set(open.map((row) => row.project))) {
    const saved = open.filter(row => row.project === project && row.id !== null);
    const history = sessions.history[project] ?? [];
    const visible = new Set([...history.map(row => row.id), ...saved.map(row => row.id!)]);
    const protectedIds = new Set<string>();
    for (const entry of saved) {
      const extra = entry as Open & { unread?: boolean; draft?: unknown; question?: unknown };
      if (entry.startError || entry.detached === true || entry.ran || entry.cut || entry.handle || entry.pty || isWords(entry.waiting) || extra.unread || extra.draft || extra.question || marks[entry.id!] || Object.keys(drafts).some(key => key.startsWith(`${entry.id}\n`))) {
        protectedIds.add(entry.id!); continue;
      }
      if (entry.active !== undefined) {
        const newer = new Set([...history.filter(row => row.modified * 1000 >= entry.active!).map(row => row.id), ...saved.filter(row => row.active !== undefined && row.active >= entry.active!).map(row => row.id!)]);
        if (!hiddenConversations(project, visible, new Set(), newer).has(entry.id!)) protectedIds.add(entry.id!);
      }
    }
    hiddenByProject.set(project, hiddenConversations(project, visible, protectedIds));
  }
  // The rows brought back, which may still be on a conversation gone on from.
  const returned = new SvelteSet<string>();
  const bring = (saved: Open) => {
    if (!here(saved.project)) return;
    const entry = forward(saved);
    if (!recovery && entry.id !== null && hiddenByProject.get(entry.project)?.has(entry.id)) return;
    if (entry.id !== null && sessions.all.some((session) => session.id === entry.id)) return;
    // A run the core may still be running is taken up under the token it
    // was started with; anything else starts afresh, under a token the
    // row is given now.
    const held = entry.token && hostOf(entry.project) === null && movedAwayOf(entry.token);
    const removed = typeof entry.removedHere === "number" && hostOf(entry.project) === null;
    const running = recovery || typeof entry.startError === "string" || held || removed || (entry.following && entry.token)
      ? entry.token ?? null
      : entry.kind === "integrated" && entry.handle && entry.id !== null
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
    const from = entry.id === null ? undefined : cameFrom.get(entry.id);
    if (from !== undefined) {
      earlierIdChanged(row.key, from, entry.id);
      broughtForward(row.key, from, entry.id!);
    }
    if (saysDetached && !recovery) returned.add(row.key);
    if (removed) row.removedHere = entry.removedHere;
    if (entry.arrivedWhole === true) row.arrivedWhole = true;
    if (typeof entry.switchFromNotes === "boolean") row.switchFromNotes = entry.switchFromNotes;
    const compose = held || removed ? undefined : unsent.get(row.token);
    if (compose) {
      Object.assign(linkFor(row.key), compose);
      unsent.delete(row.token);
    }
    // An older window can leave an independently opened earlier
    // conversation on record without saying how it was opened.
    if (typeof entry.detached === "boolean") {
      row.detached = entry.detached;
    } else if (
      !saysDetached &&
      entry.id !== null &&
      startedFor(row.key) === null &&
      wentOnFromConversation(entry.project, entry.id)
    ) {
      row.detached = true;
    }
    row.following = entry.following === true && hostOf(row.project) !== null;
    row.madeTree = entry.made === true;
    row.runsOn = entry.runsOn ?? null;
    row.activeAt = entry.active ?? null;
    if (entry.cut) row.turnEnd = "cut";
    row.profile = entry.profile ?? null;
    row.accountNamed = entry.named === true;
    if (entry.over === true) cameBackOver(row.key);
    if (entry.moves !== undefined) recordMove(row.key, entry.moves);
    if (entry.plugin !== undefined) pluginStarted(row.key, entry.plugin);
    // A fork nothing was said in comes back as the fork it was.
    if (isFork(entry.fork) && entry.kind === "integrated" && entry.id !== null)
      keepFork(hostOf(entry.project), entry.id, entry.fork);
    if (removed || (held && held.stage !== "turn")) return;
    if (isWords(entry.waiting)) holdWaiting(row.key, entry.waiting);
    // A window reloaded while the core still runs the session takes it up
    // where it is; after a restart there is nothing to take up, and the
    // row waits to be resumed like any other.
    if (typeof entry.startError === "string") {
      row.status = "failed";
      if (row.id === null) {
        row.firstRestored = restoreFirstStart(row, entry.first);
        if (!row.firstRestored) {
          row.error = firstStartProblem(row);
          return;
        }
      }
      row.error = entry.startError;
      if (row.kind === "integrated" && typeof entry.trustPlace?.folder === "string") {
        const link = linkFor(row.key);
        link.trustPlace = entry.trustPlace;
        link.untrusted = true;
      }
      return;
    }
    const end = ended.get(row.token);
    if (end) {
      Object.assign(row, end);
      return;
    }
    const attached =
      row.kind === "integrated" && entry.handle ? reattach(row.key, entry.handle, entry.spoken ?? true) : null;
    const pty = ptys.get(row.token) ?? entry.pty;
    if (row.kind === "terminal" && pty !== undefined) takeUpTerminal(row.key, pty);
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
    if (project === null || workspace.away.includes(project) ||
        activeSession() !== null) return;
    const wanted = frontRow ? forProject(project).find(session => session.token === frontRow.token)
      : active === null ? undefined : forProject(project).find((session) => session.id === active);
    if (wanted !== undefined) {
      sessions.active = wanted.key;
      restoredOnScreen(wanted.key);
      restoredInFront();
    }
    const item = recovery?.media;
    if (item?.project === project && (wanted || recovery?.front === null)) {
      void tick().then(viewerSettled).then(() => {
        if (workspace.active === project && activeSession()?.key === wanted?.key && !files.media)
          showMedia(item);
      });
    }
  };

  // A session in a folder that is not open may be in the orchestrator or
  // chats folder, each known only once the core says where it is: it stays
  // on record until then.
  const waiting = open.filter(
    (entry) => !isOpen(entry.project) && (arriving.has(entry.project) || folders.length > 0),
  );
  let held = $state(waiting);
  for (const entry of open) bring(entry);
  const shells = recovery?.shells ?? readShells();
  let heldShells = $state(shells.filter((shell) => !here(shell.project)));
  const pending = () => ({
    rows: held,
    shells: heldShells,
    active: held.some(row => row.id === active) && untouched() ? active : null,
  });
  connecting = pending;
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

  const moveOn = ({ key, from, entry }: { key: string; from: string; entry: HistoryEntry }) => {
    const row = byKey(key);
    if (stopped || row === null || row.id !== from || row.status !== "dormant" || sessions.all.some((one) => one.id === entry.id)) return;
    movedForward(row, entry);
    if (active === from) active = entry.id;
    broughtForward(key, from, entry.id);
  };

  const stop = $effect.root(() => {
    // A session taken up is up once it no longer starts, and the next
    // starts in its place.
    $effect(() => {
      const settled = [...up].filter((key) => byKey(key)?.status !== "starting");
      if (settled.length > 0) queueMicrotask(() => settled.forEach(done));
    });
    // Which conversation a session has now can take its project's history,
    // or another machine's session store, to tell. A row at rest moves to it.
    $effect(() => {
      const stale = [...returned].flatMap((key) => {
        const row = byKey(key);
        if (row === null || row.id === null || row.status !== "dormant" || row.removedHere !== undefined || heldHere(row) !== null) return [];
        const known = sessions.history[row.project];
        const to = known === undefined ? null : aheadOf(row.project, row.id, knownActive(row), isDetached(row), held);
        const entry = known?.find((one) => one.id === to);
        return entry === undefined ? [] : [{ key, from: row.id, entry }];
      });
      if (stale.length > 0) queueMicrotask(() => stale.forEach(moveOn));
    });
    // One left at rest as nothing said which conversation its session has
    // now starts once that is known.
    $effect(() => {
      const decided = decidedSince();
      if (decided.length > 0) queueMicrotask(() => { if (!stopped) decided.forEach(wake); });
    });
    $effect(() => {
      const woken = [...queued].filter((key) => byKey(key)?.status !== "dormant");
      if (woken.length > 0) queueMicrotask(() => woken.forEach(beginNow));
    });
    $effect(() => {
      // Until the core says its run, the record keeps the run it was
      // written under, so a reload meanwhile is not taken for a start.
      const writer = { version: app.version, run: app.run ?? wrote };
      if (ending) return;
      const shown = activeSession()?.id ?? null;
      // An away machine's saved front stays on record until a choice,
      // including after its rows return without coming onto the screen.
      const saved = [...held, ...open].find((entry) => entry.id === active);
      const kept = (held.some((entry) => entry.id === active) && untouched()) ||
        (saved !== undefined && workspace.away.includes(saved.project) &&
          remembersFront(saved.project));
      const recorded = sessions.all.filter(onRecord);
      const stored = write(
        [
          ...recorded.map(record),
          ...held,
        ],
        kept ? active : shown,
        writer,
        untrack(() => recordedArrivals(new Set(recorded.map(row => row.key)))),
      );
      if (stored) untrack(() => rowsRecorded(new Set(recorded.map((session) => session.key))));
      writeShells([...keptShells(), ...heldShells.filter(shell => isRemote(shell.ptyId))]);
    });
  });
  return () => {
    stopped = true;
    if (connecting === pending) connecting = undefined;
    for (const timer of timers) clearTimeout(timer);
    for (const key of [...holds.keys()]) letStart(key);
    stop();
  };
}
