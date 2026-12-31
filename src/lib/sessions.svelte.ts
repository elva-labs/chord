import { windowStorage } from "$lib/windowStorage";
import { elsewhere } from "$lib/computers.svelte";
import { YELLOW_FOR } from "$lib/sessionFold";
export { earlierLabel, YELLOW_FOR } from "$lib/sessionFold";
import { readSessionValue, writeSessionValue, sameValue, mergeTokenDomains } from "$lib/sessionStorage";
import { captureLogin, sessionDir, readLoginStore, retainedLoginSources, resolveChoices, loginForChoice, resolveDirectory, loginForDirectory, resetLogins } from "$lib/logins.svelte";
import { SvelteMap } from "svelte/reactivity";
import { accountThere, asksThere } from "$lib/accountThere";
import { heldHere } from "$lib/movedAway.svelte";
import {
  core,
  isHeld,
  type About,
  type HarnessId,
  type SessionHereRow,
  type PtyEnd,
  type SessionEnded,
  type SessionEvent,
  type SessionStoreChange,
  type SessionStoreData,
  type PastSessions,
  type Settings,
  type Transcript,
  type TurnQuestion,
  type Workflow,
} from "$lib/core";
import {
  configureSessionStore,
  ensureSessionStore,
  ensureSessionStoreIfNeeded,
  flushSessionStore,
  followSessionStore,
  lastSessionStoreError,
  resetSessionStore,
  seedFallback,
  sendSessionStoreChange,
  sessionStoreDisconnected,
} from "$lib/sessionStore";
import { SvelteSet } from "svelte/reactivity";
import { accountToStart, dirFor, loadPicked, missingHarness, names, pickAccount } from "$lib/accounts.svelte";
import { loadPickedProfiles, profileOf, profileToStartHeard, profilesKnown, readProfiles } from "$lib/codexProfiles.svelte";
import { agentOfRow, agentStartsAt, loadPickedAgents, ownStartsAt, runsAsOn } from "$lib/sessionAgents.svelte";
import { HARNESS_DEFAULT, commandModel } from "$lib/models";
import { catalogName, resolvedModel } from "$lib/modelCatalog.svelte";
import { orchestratorPrompt } from "$lib/workflowInstructions";
import {
  readWorkflow,
  startsOnly,
  workflowNamed,
  workflowOf,
  workflowsKnown,
} from "$lib/workflows.svelte";
import { sayError } from "$lib/flash.svelte";
import { persist } from "$lib/persist";
import { backstopFor, backstopsOn, compactFigure } from "$lib/compactAt.svelte";
import { switches } from "$lib/switches.svelte";
import { identifiedZoom } from "$lib/zoom.svelte";
import { earlierIdChanged, earlierRowGone } from "$lib/earlier.svelte";
import { cameBack, forgetSeen, usedOnScreen } from "$lib/seen.svelte";
import {
  HARNESSES,
  capsOf,
  harnessAt,
  harnessDescriptor,
  harnessLabel,
  harnessProfile,
  idComesWithPrompt,
  installed,
  installedAt,
  isStoredHarness,
  profileNoun,
} from "$lib/harness.svelte";
import { attention } from "$lib/attention.svelte";
import { isChat } from "$lib/chats.svelte";
import { hostOf, machineName } from "$lib/remote.svelte";
import { closeOwner } from "$lib/browser.svelte";
import { handOver, sessionClosed as closeShells } from "$lib/terminals.svelte";
import { isReady } from "$lib/harness.svelte";
import { claim, resetExits } from "$lib/exits";
import { canIntegrate, kindFor, type SessionKind } from "$lib/sessionKind.svelte";
import { loadPickedWays, wayToStart } from "$lib/pickedWays.svelte";
import { hearsTurns } from "$lib/hook.svelte";
import { keepRun, ranOn, pruneModels, recordedHarness, choseDefault } from "$lib/sessionModels";
import { holdMode, modeOf, mostOf, terminalEnded } from "$lib/sessionModes";
import { chosenFor, modelOffered, modelToStart, narrowTo } from "$lib/lastChosen.svelte";
import { carriedOver, nativeMode, policyKept } from "$lib/modeFit";
import { limitsGoOn } from "$lib/sessionLimits";
import { delegated, launchWithTrust, LiveRun, stoppedTerminal, stoppingTerminal } from "$lib/delegatedStart";
import { starterOf } from "$lib/senders.svelte";
import { forgetPluginStart, pluginStarted, pluginStartOf } from "$lib/pluginStarts.svelte";
import { logUsage } from "$lib/usageLog";
import { bareName, mixesScripts, readsAsWorkbench, reservedName, shown } from "$lib/unseen";
import { failureOf, interruptedOnScreen, type Failure } from "$lib/turnFailure";
import { screen } from "$lib/screens";
import {
  askWhole as wholeNext,
  briefingBack,
  briefingFor,
  takesOverFrom,
  identified as wentOnAs,
  lineage,
  lineageOf,
  wentOnFromConversation,
  spoke,
  broughtForward,
  hiddenConversations,
  asksWhole,
  resumeInPlace,
  conversationsOf,
  wholeLineageOf,
  orderOf,
  settleOrder,
  standingApart,
  unsettled,
  type Marks,
  leftBy,
  takeUp as takeUpAgain,
  takeListedTranscripts,
  wentOn,
} from "$lib/goingOn.svelte";
import { GOING_ON_WAIT, spoken } from "$lib/instructions";

/**
 * Every session this window has, live or finished.
 *
 * A project can hold several, and switching between them kills nothing: each
 * keeps its own PTY, its own terminal and its own scrollback, and the ones you
 * are not looking at are hidden rather than unmounted. Hiding costs nothing,
 * so a background session never gets resized and never reflows.
 *
 * The Rust side needed no change for this. `Sessions` there has always been a
 * map with a reader and a waiter thread each; it was the frontend that assumed
 * there could only ever be one.
 */

/** `dormant` is a session that was open when the app last quit, back as a
    row with nothing running behind it until it is woken. */
export type SessionStatus =
  "dormant" | "starting" | "running" | "exited" | "crashed" | "failed";

export interface Session {
  /** Stable for the lifetime of the row, unlike the pty id which only exists
      once the process is actually up. */
  key: string;
  /** What the session's tools name it by: chosen by the window, given to
      the agent's environment when it starts, and the same for a session
      resumed. Every call its tools make carries it, so the window knows
      which session called. Not a secret: an identifier. Never the agent's
      id, but for a run from before there were tokens that the window took
      up after a reload, until it stops. */
  token: string;
  /** The project this session belongs to, as an absolute path. */
  project: string;
  /** Which harness runs it. */
  agent: HarnessId;
  /** How it runs: the agent's own interface in a pty, or integrated, the
      conversation drawn by the window. */
  kind: SessionKind;
  /** It runs its own way, whatever its agent's setting says: the user
      started it the other way, or reopened it the other way from its menu.
      Otherwise it follows the setting, and moves when that is switched. */
  ownWay: boolean;
  /** Another window or device started this run on a remote machine. Closing
      this row leaves it running there. */
  following?: boolean;
  /** Opened from a host list. A resumed conversation may start a fresh
      run here while its list row remains on the host. */
  fromMachineList?: SessionHereRow;
  /** Questions from the host, including for runs this window started. */
  questionRow?: SessionHereRow;
  /** The move whose shortcut is hidden here. Undo still needs the source. */
  removedHere?: number;
  ptyId: string | null;
  status: SessionStatus;
  /** The Claude Code session id. Known from the start when resuming, and from
      the moment the process is up otherwise: the workbench hands the agent
      the id rather than discovering it afterwards. */
  id: string | null;
  /** A Claude Code session id, when this one was resumed from a transcript. */
  resumedFrom: string | null;
  /** How to take up a placed conversation on its first start under another login. */
  switchFromNotes?: boolean;
  /** Notes were switched off before the first start after arrival. */
  arrivedWhole?: boolean;
  /** True for an independent earlier row, false when the child resumes it whole. */
  detached?: boolean;
  /** Position among the project's sessions at creation. Stable, unlike the
      index in a list that closing another row would renumber. */
  ordinal: number;
  /** What the agent calls the session, from the terminal title it sets.
      Null until it says, and when what it says is just its own name. */
  title: string | null;
  /** The title is a name the user gave the session through its agent's
      rename command, which a title the agent chooses later does not
      replace. */
  ownTitle: boolean;
  /** The title is only a line of the first message the user sent a
      conversation, which stands until the agent names the conversation:
      the one name of the agent's own the row takes. Kept by the session's
      id, so a restart or a resume before the agent names it still takes
      the agent's name. */
  placeholder: boolean;
  /** The directory the process was last seen working in. */
  cwd: string | null;
  /** Where the agent was started when that is not the project: the
      worktree a resumed session belongs to. */
  startIn: string | null;
  /** `startIn` is a worktree the app made for this very session, which a
      later session started in the same folder is not. */
  madeTree: boolean;
  /** The first prompt, when the session was started with one: another
      session's, given to the agent on its command line. */
  prompt: string | null;
  /** The core's one-use message id for a plugin prompt or wake. */
  pluginPrompt?: string;
  /** The model the session was started on, when one was chosen for it:
      given to the agent on its command line, so it holds from the first
      turn. Null for the agent's own default. */
  model: string | null;
  /** The model the agent says the session runs on, for an agent whose
      profile names that one: the model chosen as the agent took it, or
      the one the agent's configuration names where none was chosen.
      Null until the run has said, and for any other agent. */
  runsOn: string | null;
  /** The account the session runs under, by name: the project's unless
      one was chosen for the session, or the session that started it
      handed its own on. Null for the agents' own directories. */
  account: string | null;
  /** The start named the account, so a machine whose folder for it is
      not there refuses the start rather than running it under another. */
  accountNamed: boolean;
  login?: import("$lib/core").SessionLogin;
  /** The Codex profile the session runs under, by a name listed for its
      account, whose settings lie over the account's own. Null for none,
      and for any other harness. */
  profile: string | null;
  /** The workflow the session follows, as it was when this run of it
      started: it directs the others by it. Null for none. A change to the
      settings does not reach a session while it runs; a resumed one takes
      the workflow's version of the day. */
  workflow: Workflow | null;
  /** The team a new conversation leads, by name: its run begins before
      the first turn, and the session is told the team in place of other
      instructions. Null for none. */
  team: string | null;
  /** Whether the workflow it follows was deleted since, so it follows the
      copy it kept. */
  workflowGone: boolean;
  /** The name of a workflow a resumed session followed that is gone, and
      whose kept copy no longer reads: the user says whether it goes on
      without one. Null otherwise. */
  workflowLost: string | null;
  /** What the user is told of a session resumed under other instructions
      than it began with, where its harness keeps what a session began
      with, so the instructions are not what the workflow says now. Said
      over the session until put away. Null otherwise. */
  keptFromStart: string | null;
  /** The repository root of `cwd`: the worktree the session is in, which
      is the project's own unless the agent has moved. */
  worktree: string | null;
  /** Whether the agent is doing something right now, read off the pty:
      output is flowing while it works, and the screen is still when it
      waits. */
  working: boolean;
  /** Whether output can mean work yet: the agent has been sent a line, on
      its command line or typed, or it has been up long enough to have
      finished starting. Until then what it draws is its own start-up,
      spinners included. */
  engaged: boolean;
  /** When the process came up, for the start-up allowance. */
  startedAt: number | null;
  /** The agent stopped, or asked for attention, while nobody was looking.
      Cleared by looking. */
  unread: boolean;
  seenTurn?: number;
  /** A line the agent left for the row, through its notify tool. Cleared
      by looking. */
  note: string | null;
  /** The line the row last showed under its name when it went unread,
      kept after looking clears it, so a session the user marks unread
      shows it again. Cleared with the line when a new turn begins. */
  notice: string | null;
  /** The agent's own hooks are reporting this session, so its transitions
      are exact and the pty heuristic stands down. */
  exact: boolean;
  /** What the agent is blocked on, when its hooks say so. */
  needs: "permission" | null;
  /** A question at rest, settled by writing, with no request to answer. */
  needsUser?: string;
  /** A new notice key for each ask until a notification goes out. */
  questionTurn?: number;
  questionId?: number;
  questionTold?: boolean;
  /** A child addresses its question to its starter, even when the row is read. */
  asksStarter?: string;
  /** The agent ended its turn with subagents of its own still running,
      whose report starts its next one: working, with a still screen. */
  delegated: boolean;
  /** How the agent's last turn ended, where its hooks or its events say:
      done, as the agent itself ended it, cut short by the user, or failed
      on an error, a usage limit among them. Null while a turn runs, before
      the first, and where nothing says, as for a terminal session without
      hooks. */
  turnEnd: "done" | "cut" | "failed" | null;
  /** What ended the last turn when it failed. Null otherwise. */
  failure: Failure | null;
  /** The tasks the agent left running in the background when it ended
      its last turn, by its own description of each: when one finishes,
      the agent takes it up in a turn of its own. */
  background: string[];
  /** The permission mode the workbench started this run in, by the agent's
      name for it: one kept for the conversation it resumes, or the one its
      starter gave it. Null where it named none and the agent chose one
      from its own settings. */
  modeNamed: string | null;
  /** For a session another started, the permission mode its starter gave
      it, which a new run of it starts in: its starter's own as far as its
      agent has it, never a wider one. Null where the starter's mode is not
      known, and for a session the user started. */
  modeGiven: string | null;
  /** Whether a failed first start came back with its instructions and limits intact. */
  firstRestored?: boolean;
  /** For a terminal run, the permission mode its hooks last said it runs
      in. Null until they say, and for an agent whose hooks do not, as
      Codex's do not. */
  modeSeen: string | null;
  /** What this run was started on from the choices the user last made
      for its agent, each null where it named none of them. Null for a run
      that took none: one resumed, or one another session started. */
  carried: Carried | null;
  /** How many turns the agent has begun in this run, as its hooks or its
      events say, or, without them, as its output does. */
  turns: number;
  /** When the row last changed what it says: started working, went quiet,
      asked, was looked at, ended, came up or went down. The chord to the
      next session that needs you orders by it. */
  changedAt: number;
  /** When the session was last active: the user sent it a message or its
      agent worked a turn. Null while that is read from the conversation's
      stored record, for a row brought back that has not been active since.
      Bringing a session back, a run coming up or going down, and a setting
      moving the row leave it as it was. */
  activeAt: number | null;
  exitCode: number | null;
  stoppedFrom?: string | null;
  error: string | null;
  /** Set once the terminal has been created, so it is only built once. */
  mounted: boolean;
}

/** What a run takes from the choices the user last made for its agent. */
export interface Carried {
  model: string | null;
  effort: string | null;
  mode: string | null;
}

/**
 * What a new session the user started takes from the choices kept for its
 * agent: the mode and the effort, and the model where the row was made on
 * the kept one. One under a Codex profile takes the mode alone, as its
 * profile's file says the model and the effort. A resumed session goes on
 * as its conversation did, and a session another started begins as its
 * starter says; neither takes any.
 */
export function carriedFor(session: Session): Carried | null {
  if (session.resumedFrom !== null || session.prompt !== null || session.modeGiven !== null) return null;
  if (starterOf(session.key) !== null) return null;
  const kept = chosenFor(session.agent);
  const own = session.profile === null;
  return {
    model:
      own && session.workflow === null && session.model !== null && session.model === kept.model
        ? session.model
        : null,
    effort: own ? (kept.effort ?? null) : null,
    // Checked again here: a mode a new session is not begun in starts
    // nothing, wherever it came from.
    mode: kept.mode !== undefined && carriedOver(session.agent, kept.mode) ? kept.mode : null,
  };
}

const MINE_KEY = "chord.mine";
const NAMES_KEY = "chord.names";
const OWN_NAMES_KEY = "chord.ownNames";
const PLACEHOLDERS_KEY = "chord.placeholderNames";
const TOKENS_KEY = "chord.tokens";
/** Ids held in quarantine, kept beside the tokens so a resume made before
    the core's store is read still takes none of their tokens. The core's
    store replaces it once read. */
const QUARANTINED_KEY = "chord.quarantined";
const PREFERRED_KEY = "chord.harnesses";
/** Where the version before keeps the same. It is read when the new key
    is missing and written beside it, so that version still finds it. */
const PREFERRED_KEY_BEFORE = "chord.agents";
const WORKFLOWS_KEY = "chord.workflows";
const WAITING_KEY = "chord.waiting";
/** The record of the rows open at the last quit, whose flag says the
    version that last wrote it kept what waits on the user too. */
const OPEN_KEY = "chord.open";

/** What an unread row is brought back with after a restart or a reload,
    by its session's id: that it waits on the user, the line under its
    name, the line it last showed, when it last changed, a mark the user
    made on it, and when the record last saw the row. A question at rest
    stays after the row is read. */
export interface KeptWaiting {
  questionId?: number;
  questionTold?: boolean;
  needsUser?: string;
  project?: string;
  unread: boolean;
  note: string | null;
  notice: string | null;
  at: number;
  mark?: { restored: string | null; heard: boolean };
  /** When a run last had the row. A record from before there was one
      reads as seen now. */
  seen?: number;
  /** Last activity represented by this mark, in milliseconds. */
  turn?: number;
  /** Core row version represented by this mark, where known. */
  version?: number;
}

/** What is kept of the workflow a session follows: the workflow as its
    last run started on it, as it was written, since it may no longer read,
    or null for none by the user's word, given when the one it followed was
    lost;
    the instructions its conversation was first given, which an agent that
    records them keeps until told otherwise; and the project, so what is
    kept goes once the session is gone from it. */
export interface KeptWorkflow {
  workflow: unknown;
  told: string | null;
  project: string | null;
}

/** A session's token as it is kept, and its project, so it goes once the
    session is gone from the project's history, with the team its run leads
    when it leads one: the core holds a run by its lead's token, so the team
    goes with the token. */
export interface KeptToken {
  token: string;
  project: string;
  team?: string;
}

/** A past session, whose it is, and the account it ran under: the name
    of the account whose directory holds it, or null for the agents' own.
    It resumes under that account. */
export type HistoryEntry = Transcript & {
  agent: HarnessId;
  account: string | null;
  login?: import("$lib/core").SessionLogin;
};

export const sessions = $state({
  all: [] as Session[],
  active: null as string | null,
  /**
   * Sessions already on disk, by project path, from every agent's own index
   * of them: history rather than anything the window owns.
   */
  history: {} as Record<string, HistoryEntry[]>,
  /** The agent last started in each project: what the choice for a new
      session offers first. */
  preferred: {} as Record<string, HarnessId>,
  /**
   * Session ids this app has run, by project path. Claude Code keeps every
   * transcript for a directory in one place, whichever terminal it came from;
   * these are the ones that are ours to list first.
   */
  mine: {} as Record<string, string[]>,
  /**
   * What the agent called each session, by session id, kept so a past
   * session is listed under the name you knew it by rather than by a title
   * read out of the transcript, or by when it last moved.
   */
  names: {} as Record<string, string>,
  /** The session ids whose name the user gave, kept between runs, so an
      automatic title never replaces it after a resume or a restart. */
  own: {} as Record<string, true>,
  /** The session ids whose kept name is only a line of the first message,
      kept between runs, so the agent's name still replaces it after a
      resume or a restart. */
  placeholders: {} as Record<string, true>,
  /** The token each session's tools name it by, with the project it runs
      in, by the agent's id for the session, kept between runs, so a session
      resumed is named as it was and still owns what was kept under its
      token. Never the id itself. */
  tokens: {} as Record<string, KeptToken>,
  /** Ids the core holds in quarantine, found for two sessions at once: no
      token kept for one is taken up by a resume of it. */
  quarantined: [] as string[],
  /** What is kept of the workflow each session follows, by session id. A
      session that follows none is not here. */
  workflows: {} as Record<string, KeptWorkflow>,
  /** How long a past session stays listed under its project. Older than
      that, it goes behind the fold with the rest of the history, where it
      is still there to resume and to search. */
  pastSessions: "forever" as PastSessions,
});

export {
  ensureSessionStore,
  flushSessionStore,
  followSessionStore,
  lastSessionStoreError,
  sessionStoreDisconnected,
};

function snapshotSessionStore(): SessionStoreData {
  return {
    version: 1,
    quarantined: [...sessions.quarantined],
    mine: Object.fromEntries(
      Object.entries(sessions.mine).map(([project, ids]) => [project, [...ids]]),
    ),
    names: { ...sessions.names },
    ownNames: Object.keys(sessions.own),
    placeholderNames: Object.keys(sessions.placeholders),
    tokens: Object.fromEntries(
      Object.entries(sessions.tokens).map(([id, kept]) => [
        id,
        kept.team === undefined
          ? { token: kept.token, project: kept.project }
          : { token: kept.token, project: kept.project, team: kept.team },
      ]),
    ),
  };
}

type MirrorKey = "mine" | "names" | "own" | "placeholders" | "tokens" | "quarantined";
const dirtyMirror = new Set<MirrorKey>();
let mirrorFlushScheduled = false;

function flushSessionStoreMirror() {
  mirrorFlushScheduled = false;
  if (dirtyMirror.size === 0) return true;
  let stored = true;
  const values = { mine: () => sessions.mine, names: () => sessions.names,
    own: () => Object.keys(sessions.own), placeholders: () => Object.keys(sessions.placeholders),
    tokens: () => sessions.tokens, quarantined: () => sessions.quarantined };
  const storageKeys = { mine: MINE_KEY, names: NAMES_KEY, own: OWN_NAMES_KEY,
    placeholders: PLACEHOLDERS_KEY, tokens: TOKENS_KEY, quarantined: QUARANTINED_KEY };
  for (const key of [...dirtyMirror]) {
    try {
      writeSessionValue(storageKeys[key], values[key](), key === "tokens" ? mergeTokenDomains : undefined);
      dirtyMirror.delete(key);
    } catch {
      stored = false;
    }
  }
  return stored;
}

function scheduleSessionStoreMirror(keys: MirrorKey[]) {
  for (const key of keys) dirtyMirror.add(key);
  if (mirrorFlushScheduled) return;
  mirrorFlushScheduled = true;
  queueMicrotask(flushSessionStoreMirror);
}

if (typeof window !== "undefined") {
  window.addEventListener("pagehide", flushSessionStoreMirror);
  window.addEventListener("beforeunload", flushSessionStoreMirror);
}

function persistSessionStoreChange(project: string, change: SessionStoreChange) {
  void sendSessionStoreChange(project, change);
}

configureSessionStore({
  current: snapshotSessionStore,
  starts: takeRemoteStarts,
  hostLookup() {
    const projectOf = projectLookup();
    return (id) => {
      const project = projectOf(id);
      return project === null ? null : hostOf(project);
    };
  },
  ownerLookup() {
    const projectOf = projectLookup();
    return (id) => {
      const project = projectOf(id);
      return project === null ? undefined : hostOf(project);
    };
  },
  projectOfId: projectOfConversation,
  flushMirror: flushSessionStoreMirror,
  onError(message, host) {
    const where =
      host === null ? "Could not save sessions" : `Could not save sessions on ${machineName(host)}`;
    sayError(`${where}: ${message}`);
  },
  apply(next, before) {
    checkWaitingStore(next);
    if (before !== undefined) {
      const changed: MirrorKey[] = [];
      function patch<T>(
        key: MirrorKey,
        target: Record<string, T>,
        previous: Record<string, T>,
        incoming: Record<string, T>,
      ) {
        let dirty = false;
        for (const id of new Set([...Object.keys(previous), ...Object.keys(incoming)])) {
          if (sameValue(previous[id], incoming[id])) continue;
          if (incoming[id] === undefined) delete target[id];
          else target[id] = incoming[id];
          dirty = true;
        }
        if (dirty) changed.push(key);
      }
      const flags = (ids: string[]) => Object.fromEntries(ids.map(id => [id, true as const]));
      patch("mine", sessions.mine, before.mine, next.mine);
      patch("names", sessions.names, before.names, next.names);
      patch("tokens", sessions.tokens, before.tokens, next.tokens);
      patch("own", sessions.own, flags(before.ownNames), flags(next.ownNames));
      patch("placeholders", sessions.placeholders, flags(before.placeholderNames), flags(next.placeholderNames));
      if (!sameValue(before.quarantined ?? [], next.quarantined ?? [])) {
        sessions.quarantined = [...(next.quarantined ?? [])];
        changed.push("quarantined");
      }
      for (const key of changed) dirtyMirror.add(key);
      inheritNames(true);
      return;
    }
    const changed: MirrorKey[] = [];
    const nextQuarantined = [...(next.quarantined ?? [])];
    if (!sameValue(sessions.quarantined, nextQuarantined)) {
      sessions.quarantined = nextQuarantined;
      changed.push("quarantined");
    }
    const nextMine = Object.fromEntries(
      Object.entries(next.mine).map(([project, ids]) => [project, [...ids]]),
    );
    if (!sameValue(sessions.mine, nextMine)) {
      sessions.mine = nextMine;
      changed.push("mine");
    }
    const nextNames = { ...next.names };
    if (!sameValue(sessions.names, nextNames)) {
      sessions.names = nextNames;
      changed.push("names");
    }
    const own: Record<string, true> = {};
    for (const id of next.ownNames) own[id] = true;
    if (!sameValue(Object.keys(sessions.own), Object.keys(own))) {
      sessions.own = own;
      changed.push("own");
    }
    const placeholders: Record<string, true> = {};
    for (const id of next.placeholderNames) placeholders[id] = true;
    if (
      !sameValue(Object.keys(sessions.placeholders), Object.keys(placeholders))
    ) {
      sessions.placeholders = placeholders;
      changed.push("placeholders");
    }
    const nextTokens = Object.fromEntries(
      Object.entries(next.tokens).map(([id, kept]) => [
        id,
        kept.team === undefined
          ? { token: kept.token, project: kept.project }
          : { token: kept.token, project: kept.project, team: kept.team },
      ]),
    );
    if (!sameValue(sessions.tokens, nextTokens)) {
      sessions.tokens = nextTokens;
      changed.push("tokens");
    }
    for (const key of changed) dirtyMirror.add(key);
    inheritNames(true);
  },
});

const PAST_SESSIONS: PastSessions[] = ["forever", "month", "week", "day"];

/** The span the version before keeps past sessions listed for. Nothing here
    goes by it; it is handed back as it was read. */
export function pastSessionsSettings(): Pick<Settings, "pastSessions"> {
  return { pastSessions: sessions.pastSessions };
}

export function adoptPastSessions(value: unknown) {
  sessions.pastSessions = PAST_SESSIONS.find((span) => span === value) ?? "forever";
}

/** The directories a project's history is read from: every account's,
    for each agent, the agents' own included. An account that leaves an
    agent on its own directory is that directory, read once as the agents'
    own. */
function historySources(): {
  agent: HarnessId;
  account: string | null;
  dir?: string;
}[] {
  const sources: { agent: HarnessId; account: string | null; dir?: string }[] =
    [];
  for (const agent of HARNESSES) {
    sources.push({ agent, account: null });
    for (const account of names()) {
      const dir = dirFor(account, agent);
      if (dir !== undefined) sources.push({ agent, account, dir });
    }
  }
  return sources;
}

/** The projects split by the machine they are on, in the order given: null
    for this one, the host for the rest. */
export function groupByHost(projects: string[]): Map<string | null, string[]> {
  const groups = new Map<string | null, string[]>();
  for (const project of projects) {
    const host = hostOf(project);
    const group = groups.get(host);
    if (group === undefined) groups.set(host, [project]);
    else group.push(project);
  }
  return groups;
}

/** The latest reading started for each project. An answer is put in only
    while no later reading of that project has started. */
const readings = new Map<string, number>();
let readingCount = 0;

/** Which history source an entry came from. */
const sourceOf = (entry: { agent: string; account: string | null }) =>
  `${entry.agent}\u0000${entry.account ?? ""}`;

/** Reads the past sessions of the projects from every account's directory,
    so a session run under any account is listed under its project. Each
    directory is asked for once per machine, for all the projects on it, and
    each answer is put in as it arrives, so a machine or a source that is
    slow holds back only its own sessions. Until a source answers, what the
    last reading had from it stays listed. */
export async function loadHistories(projects: string[]) {
  if (projects.length === 0) return;
  const initialSources = historySources();
  const signature = JSON.stringify(initialSources);
  const ticket = ++readingCount;
  for (const project of projects) readings.set(project, ticket);
  await Promise.all(
    [...groupByHost(projects).values()].map(async (group) => {
      const owner = await readLoginStore(group[0]);
      const unresolved = new Set<HarnessId>();
      await Promise.all(HARNESSES.map(async agent => {
        try {
          await resolveChoices(group[0], agent, true);
        } catch {
          unresolved.add(agent);
        }
      }));
      // Each batch belongs to one host. Account aliases on that host
      // share a source only when they resolve to the same folder.
      const sourceKey = (agent: string, folder: string) => JSON.stringify([agent, folder]);
      const distinct = new Map<string, typeof initialSources[number]>();
      for (const source of initialSources) {
        if (unresolved.has(source.agent)) continue;
        const folder = loginForChoice(group[0], source.agent, source.account)?.folder ?? source.dir ?? "";
        const key = sourceKey(source.agent, folder);
        if (!distinct.has(key)) distinct.set(key, source);
      }
      const sources: (typeof initialSources[number] & { login?: import("$lib/core").SessionLogin })[] = [...distinct.values()];
      for (const login of retainedLoginSources(group[0])) {
        if (unresolved.has(login.harness)) continue;
        if (hostOf(group[0]) === null && !HARNESSES.includes(login.harness)) continue;
        if (!distinct.has(sourceKey(login.harness, login.folder)))
          sources.push({ agent: login.harness, account: login.account !== null && names().includes(login.account) ? login.account : null, dir: login.directory ?? undefined, login });
      }
      const before = group.map((project) => sessions.history[project] ?? []);
      const lists: (HistoryEntry[][] | undefined)[] = sources.map(() => undefined);
      const readingsBySource = group.map(() => new Map<string, "plain" | "complete" | "unread">());
      let storeAsked = false;
      const putIn = (all: boolean) => {
        const awaited = new Set(
          sources.filter((_, at) => lists[at] === undefined).map(sourceOf),
        );
        group.forEach((project, at) => {
          if (readings.get(project) !== ticket) return;
          // Listed once per id, as the newest: a session resumed from
          // another directory can be reported from more than one place.
          const newest = new Map<string, HistoryEntry>();
          const entries = [
            ...lists.flatMap((source) => source?.[at] ?? []),
            ...before[at].filter((entry) => awaited.has(sourceOf(entry))),
          ];
          for (const entry of entries.sort((a, b) => b.modified - a.modified)) {
            if (!newest.has(entry.id)) newest.set(entry.id, entry);
          }
          const next = [...newest.values()];
          takeListedTranscripts(project, next.map((entry) => entry.id), Object.fromEntries(next.map((entry) => [entry.id, turnAt(entry) / 1000])),
            Object.fromEntries(next.flatMap((entry) => (entry.began == null ? [] : [[entry.id, entry.began]]))));
          // A reading that found nothing new leaves the list as it is, so
          // nothing that shows it is drawn again.
          if (!sameHistory(sessions.history[project], next))
            sessions.history[project] = next;
          if (!all) return;
          readFrom.set(project, signature);
          const statuses = readingsBySource[at];
          const unread = unresolved.size > 0 || [...statuses.values()].includes("unread");
          pruneKept(project, (id) => {
            const login = owner(id, sessions.tokens[id]?.token, recordedHarness(id, project));
            if (login === null) return "keep";
            if (!login) return unread ? "keep" : "plain";
            const status = statuses.get(sourceKey(login.harness, login.folder));
            if (status === "complete") return "complete";
            const harness = harnessDescriptor(login.harness);
            return status === "plain" && harness && !harness.requiresCompleteHistory ? "plain" : "keep";
          });
        });
      };
      await Promise.all(
        sources.map(async ({ agent, account, dir }, index) => {
          const retained = sources[index].login;
          const login = retained ?? loginForChoice(group[0], agent, account);
          const key = login ? sourceKey(agent, login.folder) : `unresolved:${index}`;
          try {
            // A retained directory may now point at another login.
            if (retained) await resolveDirectory(group[0], agent, dir ?? "", true);
            const resolved = !retained || loginForDirectory(group[0], agent, dir ?? "")?.folder === retained.folder;
            const answer = await core().transcriptsMany(group, agent, dir);
            lists[index] = group.map((_, at) => {
              const listing = answer[at] ?? { unread: [] };
              let rows;
              let status: "plain" | "complete" | "unread";
              if (Array.isArray(listing)) {
                status = "plain";
                rows = listing;
              } else if ("complete" in listing) {
                status = "complete";
                rows = listing.complete;
              } else {
                status = "unread";
                rows = listing.unread;
              }
              readingsBySource[at].set(key, resolved ? status : "unread");
              return rows.map((transcript) => ({
                ...transcript,
                agent,
                account,
                login,
              }));
            });
            if (!storeAsked && group.length > 0 && hostOf(group[0]) !== null) {
              storeAsked = true;
              void ensureSessionStoreIfNeeded(group[0]);
            }
          } catch {
            lists[index] = group.map((_, at) => {
              readingsBySource[at].set(key, "unread");
              return [];
            });
          }
          putIn(false);
        }),
      );
      putIn(true);
    }),
  );
}

/** The directories each project's history was last read from, and is being
    read from now. */
const readFrom = new Map<string, string>();
const loading = new Map<string, string>();

/** Reads the past sessions of the projects whose history has not been read
    from the directories there are now, leaving out those being read from
    them. An account that arrives after a project was read reads it again. */
export function loadMissingHistories(projects: string[]) {
  const sources = JSON.stringify(historySources());
  const wanted = projects.filter(
    (project) =>
      (sessions.history[project] === undefined ||
        readFrom.get(project) !== sources) &&
      loading.get(project) !== sources,
  );
  wanted.forEach((project) => loading.set(project, sources));
  return loadHistories(wanted).finally(() =>
    wanted.forEach((project) => {
      if (loading.get(project) === sources) loading.delete(project);
    }),
  );
}

/** Reads one project's past sessions. */
export function loadHistory(project: string) {
  return loadHistories([project]);
}

function sameHistory(a: HistoryEntry[] | undefined, b: HistoryEntry[]) {
  if (a === undefined || a.length !== b.length) return false;
  return a.every((entry, at) => {
    const other = b[at];
    return (
      entry.id === other.id &&
      entry.agent === other.agent &&
      entry.account === other.account &&
      entry.modified === other.modified &&
      entry.size === other.size &&
      entry.title === other.title &&
      entry.cwd === other.cwd
    );
  });
}

/** How often a project's history is read again while the window is
    looked at. A session run in a terminal outside the app, or one that
    ended there, shows up on the next reading. */
export const HISTORY_EVERY = 60_000;

/** The projects whose history is kept fresh, set by `followHistory`. */
let watched: () => string[] = () => [];

/** The clock that reads the watched histories again, while one runs. */
let historyClock: ReturnType<typeof setInterval> | null = null;

/** The readings under way by machine. */
const refreshing = new Map<string | null, Promise<void>>();

/** Reads the history of the watched projects again, one reading per machine.
    A reading still under way for a machine is the one that serves its
    projects, so a window that gains and loses focus quickly does not queue
    them up, and a machine that does not answer never holds up the others. */
export function refreshHistory() {
  const started: Promise<void>[] = [];
  for (const [host, group] of groupByHost(watched())) {
    let reading = refreshing.get(host);
    if (reading === undefined) {
      reading = loadHistories(group).finally(() => {
        refreshing.delete(host);
      });
      refreshing.set(host, reading);
    }
    started.push(reading);
  }
  return Promise.all(started).then(() => {});
}

/** Keeps the histories of the projects `projects` names fresh: read again
    on a clock while the window is looked at, and each time it comes back
    into view. Returns a stop function. */
export function followHistory(projects: () => string[]): () => void {
  stopHistoryClock();
  watched = projects;
  const timer = setInterval(() => {
    if (attention.focused) void refreshHistory();
  }, HISTORY_EVERY);
  historyClock = timer;
  return () => {
    if (historyClock !== timer) return;
    stopHistoryClock();
    watched = () => [];
  };
}

function stopHistoryClock() {
  if (historyClock !== null) clearInterval(historyClock);
  historyClock = null;
}

/** The agent a new session in the project starts with: the one last started
    there, else the first one installed, else the first described. */
export function defaultAgent(project: string): HarnessId {
  const preferred = sessions.preferred[project];
  if (preferred !== undefined && installedAt(project).includes(preferred))
    return preferred;
  return installedAt(project)[0] ?? HARNESSES[0] ?? "";
}

/** How New session in the project runs: the way last picked there for the
    agent it starts, else as its setting says, and as the setting of the
    workflow's orchestrator says under the project's workflow. */
export function newSessionKind(project: string): SessionKind {
  const workflow = workflowOf(project);
  return workflow !== null ? kindFor(workflow.orchestrator.agent) : wayToStart(project, defaultAgent(project));
}

/** The other way to start one session in the project, for the agent New
    session starts with: integrated where New session runs in a terminal,
    a terminal where it runs integrated. Null for an agent that runs only
    one way. Started this way it runs alone, whatever the project follows. */
export function otherWay(project: string): SessionKind | null {
  if (!canIntegrate(defaultAgent(project))) return null;
  return newSessionKind(project) === "integrated" ? "terminal" : "integrated";
}

function prefer(project: string, agent: HarnessId) {
  if (sessions.preferred[project] === agent) return;
  sessions.preferred[project] = agent;
  try {
    const kept = JSON.stringify(sessions.preferred);
    windowStorage.setItem(PREFERRED_KEY, kept);
    windowStorage.setItem(PREFERRED_KEY_BEFORE, kept);
  } catch {
    // Non-fatal: the choice does not survive a restart.
  }
}

// Both the history lists and store reconciliation look up a whole
// project's conversations at a time. An id can belong to several projects.
const ownership = $derived.by(() => {
  const byProject = new Map<string, Set<string>>();
  const firstProject = new Map<string, string>();
  for (const [project, ids] of Object.entries(sessions.mine)) {
    const mine = new Set(ids);
    byProject.set(project, mine);
    for (const id of mine) {
      if (!firstProject.has(id)) firstProject.set(id, project);
    }
  }
  return { byProject, firstProject };
});

export function isMine(project: string, id: string): boolean {
  return ownership.byProject.get(project)?.has(id) ?? false;
}

/** Records a session as ours. Resuming one from outside counts: from then on
    it is a session of this workbench. */
export function adopt(project: string, id: string) {
  if (isMine(project, id)) return;
  sessions.mine[project] = [...(sessions.mine[project] ?? []), id];
  scheduleSessionStoreMirror(["mine"]);
  persistSessionStoreChange(project, { op: "adopt", project, id });
}

/** What is remembered between runs: which sessions are ours, and what they
    were called. A corrupt entry is not worth a broken pane: it reads as
    nothing remembered. */
export function loadRemembered() {
  loadPicked();
  loadPickedProfiles();
  loadPickedAgents();
  loadPickedWays();
  const presence = { any: false, mine: false, names: false, tokens: false };
  try {
    const raw = readSessionValue(MINE_KEY);
    if (raw !== null) {
      presence.any = true;
      presence.mine = true;
      const stored: unknown = JSON.parse(raw);
      if (typeof stored === "object" && stored !== null) {
        const mine: Record<string, string[]> = {};
        for (const [project, ids] of Object.entries(stored)) {
          if (Array.isArray(ids)) {
            mine[project] = ids.filter(
              (id): id is string => typeof id === "string",
            );
          }
        }
        sessions.mine = mine;
      }
    }
  } catch {
    // Nothing is ours, then.
  }
  try {
    const raw = readSessionValue(NAMES_KEY);
    if (raw !== null) {
      presence.any = true;
      presence.names = true;
      const stored: unknown = JSON.parse(raw);
      if (typeof stored === "object" && stored !== null) {
        const names: Record<string, string> = {};
        for (const [id, name] of Object.entries(stored)) {
          if (typeof name === "string") names[id] = name;
        }
        sessions.names = names;
      }
    }
  } catch {
    // Nothing is named, then.
  }
  try {
    const raw = readSessionValue(OWN_NAMES_KEY);
    if (raw !== null) presence.any = true;
    const stored: unknown = raw === null ? null : JSON.parse(raw);
    if (Array.isArray(stored)) {
      const own: Record<string, true> = {};
      for (const id of stored) if (typeof id === "string") own[id] = true;
      sessions.own = own;
    }
  } catch {
    // No name is the user's own, then.
  }
  try {
    const raw = readSessionValue(PLACEHOLDERS_KEY);
    if (raw !== null) presence.any = true;
    const stored: unknown = raw === null ? null : JSON.parse(raw);
    if (Array.isArray(stored)) {
      const placeholders: Record<string, true> = {};
      for (const id of stored) if (typeof id === "string") placeholders[id] = true;
      sessions.placeholders = placeholders;
    }
  } catch {
    // Every kept name is a name, then.
  }
  try {
    const raw = readSessionValue(TOKENS_KEY);
    if (raw !== null) {
      presence.any = true;
      presence.tokens = true;
      const stored: unknown = JSON.parse(raw);
      if (typeof stored === "object" && stored !== null) {
        const tokens: Record<string, KeptToken> = {};
        for (const [id, kept] of Object.entries(stored)) {
          if (typeof kept !== "object" || kept === null) continue;
          const { token, project, team } = kept as Record<string, unknown>;
          if (typeof token === "string" && token !== "" && typeof project === "string")
            tokens[id] = typeof team === "string" ? { token, project, team } : { token, project };
        }
        sessions.tokens = tokens;
      }
    }
  } catch {
    // No token is kept, then: a session resumed is given a new one.
  }
  try {
    const stored: unknown = JSON.parse(readSessionValue(QUARANTINED_KEY) ?? "[]");
    if (Array.isArray(stored)) {
      sessions.quarantined = stored.filter((id): id is string => typeof id === "string");
    }
  } catch {
    // None is held, then, until the core's store is read.
  }
  seedFallback(snapshotSessionStore(), presence);
  inheritNames(false, false);
  loadWaiting();
  try {
    const raw = windowStorage.getItem(WORKFLOWS_KEY);
    if (raw !== null) {
      const stored: unknown = JSON.parse(raw);
      if (typeof stored === "object" && stored !== null) {
        const kept: Record<string, KeptWorkflow> = {};
        for (const [id, entry] of Object.entries(stored)) {
          if (typeof entry !== "object" || entry === null) continue;
          const { workflow, told, project } = entry as Record<string, unknown>;
          // A record of the workflow alone is the workflow, first told as
          // it reads.
          kept[id] =
            "workflow" in entry
              ? {
                  workflow,
                  told: typeof told === "string" ? told : null,
                  project: typeof project === "string" ? project : null,
                }
              : { workflow: entry, told: null, project: null };
        }
        sessions.workflows = kept;
      }
    }
  } catch {
    // No session follows a workflow, then.
  }
  try {
    const before = windowStorage.getItem(PREFERRED_KEY_BEFORE);
    if (before !== null && windowStorage.getItem(PREFERRED_KEY) === null) windowStorage.setItem(PREFERRED_KEY, before);
    const raw = windowStorage.getItem(PREFERRED_KEY);
    if (raw !== null) {
      const stored: unknown = JSON.parse(raw);
      if (typeof stored === "object" && stored !== null) {
        const preferred: Record<string, HarnessId> = {};
        for (const [project, harness] of Object.entries(stored)) {
          if (isStoredHarness(harness)) preferred[project] = harness;
        }
        sessions.preferred = preferred;
      }
    }
  } catch {
    // No preference, then.
  }
}

/** A workflow as it was kept, or null when it no longer reads. */
export function storedWorkflow(value: unknown): Workflow | null {
  if (value === null || value === undefined) return null;
  try {
    return readWorkflow(value);
  } catch {
    return null;
  }
}

/** Keeps the workflow a session follows by its id, now that it has one:
    the version this run started on, and the instructions the conversation
    was first given, which stay those of its first run. */
export function rememberWorkflow(session: Session) {
  if (session.id === null || session.workflow === null) return;
  const before = sessions.workflows[session.id];
  const workflow = $state.snapshot(session.workflow) as Workflow;
  sessions.workflows[session.id] = {
    workflow,
    told: before === undefined ? orchestratorPrompt(workflow) : firstTold(before),
    project: session.project,
  };
  saveKept();
}

function saveKept() {
  try {
    windowStorage.setItem(WORKFLOWS_KEY, JSON.stringify(sessions.workflows));
  } catch {
    // Non-fatal: a resumed session follows no workflow.
  }
}

/** The instructions a session's conversation was first given. A record
    that does not say is taken to be its kept workflow's. */
function firstTold(kept: KeptWorkflow): string | null {
  if (kept.told !== null) return kept.told;
  const read = storedWorkflow(kept.workflow);
  return read === null ? null : orchestratorPrompt(read);
}

/** The workflow a session with this id followed, as it was kept, when it
    still reads. */
export function workflowFor(id: string): Workflow | null {
  const kept = sessions.workflows[id];
  return kept === undefined ? null : storedWorkflow(kept.workflow);
}

/** What a session resumed by its id follows. */
export type Resumed =
  /** A workflow, or none. `gone` when it is the copy the session kept of
      a workflow deleted since. */
  | { workflow: Workflow | null; gone: boolean }
  /** The workflow it followed is gone and its kept copy no longer reads:
      the user is asked. */
  | { lost: string };

/**
 * What a resumed session follows: the workflow it followed, as the settings
 * have it now, by name; the copy it kept, when that workflow was deleted;
 * and when the copy no longer reads either, a question for the user rather
 * than no workflow.
 */
export function resumedWorkflow(id: string): Resumed {
  const kept = sessions.workflows[id];
  if (kept === undefined || kept.workflow === null) return { workflow: null, gone: false };
  const raw = kept.workflow;
  const name =
    typeof raw === "object" && raw !== null && typeof (raw as { name?: unknown }).name === "string"
      ? (raw as { name: string }).name
      : null;
  const current = name === null ? undefined : workflowNamed(name);
  if (current !== undefined) return { workflow: current, gone: false };
  const copy = storedWorkflow(raw);
  if (copy !== null) return { workflow: copy, gone: true };
  return { lost: name ?? "it followed" };
}

/** Whether a resumed session is told afresh: what it is told now, a
    workflow's instructions or none, differs from what its conversation was
    first given, which an agent that records it would otherwise keep. A
    session with nothing kept was given no workflow. */
function toldAfresh(id: string, workflow: Workflow | null): boolean {
  const kept = sessions.workflows[id];
  if (kept === undefined) return false;
  const now = workflow === null ? null : orchestratorPrompt(workflow);
  const told = firstTold(kept);
  // A kept record that no longer says what it was told was told a
  // workflow's instructions all the same.
  return told === null ? true : told !== now;
}

/** Lets go of what is kept for the sessions of a project that are gone
    from its history, their workflows and their tokens: no row has them,
    and the agent lists them no more. Plain listings retain the legacy
    nonempty-history guard. Only the owning login can expire a log. */
function pruneKept(project: string, reading: (id: string) => "keep" | "plain" | "complete") {
  const listed = new Set((sessions.history[project] ?? []).map((entry) => entry.id));
  const rows = new Set(sessions.all.map((session) => session.id));
  const gone = (id: string, of: string | null) => {
    if (of !== project || listed.has(id) || rows.has(id)) return false;
    const status = reading(id);
    return status === "complete" || (status === "plain" && listed.size > 0);
  };
  const protectedIds = new Set([
    ...Object.values(sessions.history).flatMap(history => history.map(entry => entry.id)),
    ...sessions.all.map(row => row.resumedFrom),
    ...restoringRows,
  ]);
  const expired = (id: string, owner?: string) =>
    !protectedIds.has(id) && gone(id, owner ?? sessions.tokens[id]?.project ?? sessions.workflows[id]?.project ?? null);
  for (const [id, mark] of waitingBack) {
    if (expired(id, mark.project)) {
      waitingBack.delete(id);
      marksChanged();
    }
  }
  const workflows = Object.entries(sessions.workflows)
    .filter(([id, kept]) => gone(id, kept.project))
    .map(([id]) => id);
  const tokens = Object.entries(sessions.tokens)
    .filter(([id, kept]) => gone(id, kept.project))
    .map(([id]) => id);
  // Check ownership before pruning the run that identifies a bare token.
  const confirmed = new Set(tokens.filter(id => !protectedIds.has(id) && reading(id) === "complete"));
  pruneModels(expired);
  if (workflows.length === 0 && tokens.length === 0) return;
  // What else is kept for them is kept under their tokens, and for a
  // session from before there were tokens under its id as well. A token a
  // row or another kept id still holds is a live session's: one that went
  // on from its notes keeps its token under the fresh conversation's id,
  // and its old conversation's going is not its own.
  const ids = [...new Set([...workflows, ...tokens])];
  const going = new Set(tokens);
  const held = new Set([
    ...sessions.all.flatMap((session) => [session.token, ...(session.id === null ? [] : [session.id])]),
    ...Object.entries(sessions.tokens)
      .filter(([id]) => !going.has(id))
      .flatMap(([id, kept]) => [kept.token, id]),
  ]);
  const callers = [
    ...new Set(ids.flatMap((id) => [sessions.tokens[id]?.token ?? id, id])),
  ].filter((caller) => !held.has(caller));
  const leaving = [
    ...new Set(tokens.map((id) => sessions.tokens[id]?.token).filter((token) => token !== undefined)),
  ].filter((token) => !held.has(token));
  if (leaving.length > 0) sessionsGone(leaving);
  for (const id of workflows) delete sessions.workflows[id];
  for (const id of tokens) {
    delete sessions.tokens[id];
    lift(id);
  }
  if (workflows.length > 0) saveKept();
  if (tokens.length > 0) {
    saveTokens();
    for (const id of tokens) {
      persistSessionStoreChange(project, { op: "removeTokens", ids: [id], expired: confirmed.has(id) });
    }
  }
  if (callers.length > 0) forgotten(callers, project);
}

let forgotten: (tokens: string[], project: string) => void = () => {};

/** Hears the tokens of sessions gone from their project's history, whose
    kept workflow or token went with them, and their ids, under which a
    session from before there were tokens kept what it ran, with the
    project they ran in. */
export function onForgotten(handler: ((tokens: string[], project: string) => void) | null) {
  forgotten = handler ?? (() => {});
}

let moving: (id: string, token: string) => void = () => {};

/** Hears a session given its token, to move what is kept under its id
    there. */
export function onMoved(handler: ((id: string, token: string) => void) | null) {
  moving = handler ?? (() => {});
}

/** The model a workflow's orchestrator runs on, as the agent's command
    line takes it: none for a harness's own default. */
function orchestratorModel(workflow: Workflow): string | null {
  const { agent, model } = workflow.orchestrator;
  return capsOf(agent).defaultModelOnly && model === HARNESS_DEFAULT ? null : model;
}

/**
 * The token a new row's tools name it by. A session resumed has the one it
 * had, kept by its id, so it is the same session to everything kept under
 * that token. One with none kept, as a session from before there were
 * tokens has, is given a new one, kept by its id at once. Either way what
 * an earlier version kept under the id moves to the token, joined to what
 * is there so that a move made again adds nothing. A fresh session has a
 * new one, and so does a session whose token a live row holds already:
 * two rows never answer to one token at once.
 *
 * An agent's id is never a token: the tools answer with ids and the
 * sessions pane shows them, so a session named by its id could be called
 * as by any agent that learned it.
 */
function tokenFor(resumedFrom: string | null, project: string): string {
  if (resumedFrom === null) return crypto.randomUUID();
  // A run named by the id still runs: what is kept under the id is that
  // run's until it stops, and moves at its own next start.
  if (heldLive(resumedFrom)) return crypto.randomUUID();
  // An id found for two sessions at once takes neither one's token: the
  // resume is given a new one, which replaces what is kept and ends the
  // quarantine once the core sees it still at the version observed here.
  if (sessions.quarantined.includes(resumedFrom)) {
    const token = crypto.randomUUID();
    sessions.tokens[resumedFrom] = { token, project };
    lift(resumedFrom);
    saveTokens();
    persistSessionStoreChange(project, { op: "rebind", id: resumedFrom, token, project });
    moving(resumedFrom, token);
    return token;
  }
  const kept = keptToken(resumedFrom);
  if (kept !== null) {
    if (heldLive(kept) || quarantined(resumedFrom, kept)) return crypto.randomUUID();
    moving(resumedFrom, kept);
    return kept;
  }
  // Kept before anything moves to it, so a move cut short is made again
  // at the next start, to the same token.
  const token = crypto.randomUUID();
  sessions.tokens[resumedFrom] = { token, project };
  saveTokens();
  persistSessionStoreChange(project, {
    op: "setToken",
    id: resumedFrom,
    token,
    project,
  });
  moving(resumedFrom, token);
  return token;
}

/** Keeps `token` for the conversation `id`, so that a resume of it runs
    under that token: a session continued here from another machine stays
    the same session to the account. */
export function keepTokenFor(id: string, token: string, project: string) {
  sessions.tokens[id] = { token, project };
  saveTokens();
  persistSessionStoreChange(project, { op: "setToken", id, token, project });
}

/** The token kept for a session's id, when one is: never the id. */
function keptToken(id: string): string | null {
  const kept = sessions.tokens[id]?.token;
  return kept === undefined || kept === id ? null : kept;
}

/** Ids found for two live rows at once, each with the tokens of the rows it
    was found for. None of those tokens is kept for the id or taken up by a
    resume of it while the window lasts, since the id may be either row's. */
const ambiguous = new Map<string, Set<string>>();

function quarantined(id: string, token: string): boolean {
  return ambiguous.get(id)?.has(token) ?? false;
}

/** Quarantines an ambiguous id in the core, which applies it whatever has
    become of the binding kept for it meanwhile. */
function quarantineToken(id: string, project: string) {
  if (sessions.quarantined.includes(id)) return;
  sessions.quarantined = [...sessions.quarantined, id];
  scheduleSessionStoreMirror(["quarantined"]);
  persistSessionStoreChange(project, { op: "quarantine", id });
}

/** Lifts the quarantine on `id` here, as the change sent for it does in the core. */
function lift(id: string) {
  if (!sessions.quarantined.includes(id)) return;
  sessions.quarantined = sessions.quarantined.filter((held) => held !== id);
  scheduleSessionStoreMirror(["quarantined"]);
}

/** Whether a live row other than this one answers to this token. */
function heldLive(token: string, except: string | null = null): boolean {
  return sessions.all.some((row) => row.key !== except && row.token === token && isLive(row));
}

/**
 * Gives a row that is about to start a process of its own a token no
 * running process holds. A row taken up after the window was reloaded has
 * the token of the run it took up, which for a session from before there
 * were tokens is its id: that run keeps it, since its environment holds
 * it, and the next start is given a token of its own, with what was kept
 * under the id moved to it.
 */
export function renewToken(session: Session) {
  if (session.id !== null && session.token === session.id)
    session.token = tokenFor(session.id, session.project);
  if (heldLive(session.token, session.key)) session.token = crypto.randomUUID();
}

/**
 * Keeps a row's token by the agent's id for it, once that is known, for the
 * session resumed later to be named the same.
 *
 * An id that a live row has already is found for two sessions at once, as
 * two Codex sessions started in one folder close together can be, whose id
 * the window finds by folder and time. The core quarantines the id so no
 * resume reuses its kept token. A fresh resume resolves it through a guarded
 * rebind. The two ambiguous rows keep private tokens for their lifetimes.
 */
export function keepToken(session: Session) {
  const id = session.id;
  if (id === null) return;
  const twins = sessions.all.filter(
    (row) => row.key !== session.key && row.id === id && isLive(row),
  );
  if (twins.length > 0) {
    const tokens = ambiguous.get(id) ?? new Set<string>();
    for (const row of [session, ...twins]) tokens.add(row.token);
    ambiguous.set(id, tokens);
    quarantineToken(id, session.project);
    return;
  }
  if (quarantined(id, session.token) || sessions.quarantined.includes(id)) return;
  const before = sessions.tokens[id];
  if (before?.token === session.token) {
    if ((before.team ?? null) === session.team) return;
    const kept = tokenKept(session);
    sessions.tokens[id] = kept;
    saveTokens();
    persistSessionStoreChange(session.project, {
      op: "setToken",
      id,
      token: kept.token,
      project: kept.project,
      ...(kept.team === undefined ? {} : { team: kept.team }),
    });
    return;
  }
  // A run taken up after a reload that was named by its id goes on so
  // until it stops; an id is never kept as a token, nor the one the row
  // was resumed from.
  if (session.token === id || session.token === session.resumedFrom) return;
  // Nor is another row's while a run named by the id still has its row:
  // what is kept under the id is that run's, and goes to the token its
  // next start gives it.
  if (sessions.all.some((row) => row.key !== session.key && row.token === id)) return;
  const kept = tokenKept(session);
  sessions.tokens[id] = kept;
  saveTokens();
  persistSessionStoreChange(session.project, {
    op: "setToken",
    id,
    token: kept.token,
    project: kept.project,
    ...(kept.team === undefined ? {} : { team: kept.team }),
  });
}

/** A row's token as it is kept, with the team its run leads. */
function tokenKept(session: Session): KeptToken {
  const { token, project, team } = session;
  return team === null ? { token, project } : { token, project, team };
}

/** The team the run named by a token leads, as kept for the session
    resumed by this id: none when the token is not the one kept for it. */
function keptTeam(resumedFrom: string | null, token: string): string | null {
  if (resumedFrom === null) return null;
  const kept = sessions.tokens[resumedFrom];
  return kept?.token === token ? (kept.team ?? null) : null;
}

/** Drops what this machine keeps of the sessions of a project on a path
    kept from ssh: the project's sessions, their tokens, workflows and
    names. Their records were on that machine, which nothing reaches. */
export function forgetLeftover(project: string) {
  const ids = new Set([
    ...(sessions.mine[project] ?? []),
    ...Object.entries(sessions.tokens)
      .filter(([, kept]) => kept.project === project)
      .map(([id]) => id),
    ...Object.entries(sessions.workflows)
      .filter(([, kept]) => kept.project === project)
      .map(([id]) => id),
  ]);
  delete sessions.mine[project];
  for (const id of ids) {
    delete sessions.tokens[id];
    delete sessions.workflows[id];
    delete sessions.names[id];
    delete sessions.own[id];
    delete sessions.placeholders[id];
  }
  saveKept();
  scheduleSessionStoreMirror(["mine", "names", "own", "placeholders", "tokens"]);
}

function saveTokens() {
  dirtyMirror.add("tokens");
  flushSessionStoreMirror();
}

/** Chooses a single conversation id among all kept entries sharing `token`,
    preferring the most recent conversation in its lineage and breaking ties
    deterministically independent of object insertion order. */
export function conversationOfToken(token: string): string | null {
  const candidates: string[] = [];
  for (const [id, kept] of Object.entries(sessions.tokens)) {
    if (kept.token === token) candidates.push(id);
  }
  if (candidates.length === 0) return null;
  if (candidates.length === 1) return candidates[0];

  const lineages = new Map<string, string[]>();
  const ancestors = new Set<string>();
  for (const id of candidates) {
    const chain = lineageOf(id);
    lineages.set(id, chain);
    for (let i = 0; i < chain.length - 1; i += 1) ancestors.add(chain[i]);
  }
  const leaves = candidates.filter((id) => !ancestors.has(id));
  const pool = leaves.length > 0 ? leaves : candidates;

  const modifiedOf = (id: string): number => {
    const project = sessions.tokens[id]?.project;
    if (project !== undefined) {
      const entry = sessions.history[project]?.find((item) => item.id === id);
      if (entry !== undefined) return entry.modified;
    }
    return -1;
  };
  const mineOrderOf = (id: string): number => {
    const project = sessions.tokens[id]?.project;
    if (project === undefined) return -1;
    return (sessions.mine[project] ?? []).indexOf(id);
  };

  pool.sort((a, b) => {
    const depthDiff = (lineages.get(b)?.length ?? 0) - (lineages.get(a)?.length ?? 0);
    if (depthDiff !== 0) return depthDiff;
    const modDiff = modifiedOf(b) - modifiedOf(a);
    if (modDiff !== 0) return modDiff;
    const mineDiff = mineOrderOf(b) - mineOrderOf(a);
    if (mineDiff !== 0) return mineDiff;
    return a < b ? -1 : a > b ? 1 : 0;
  });
  return pool[0];
}

/** The row whose tools name it by this token: the live one, where a row
    that has stopped holds it as well, else the session's own before one
    opened by hand. Null for a token no row has. */
export function byToken(token: string | null): Session | null {
  if (token === null) return null;
  let found: Session | null = null;
  for (const session of sessions.all) {
    if (session.token !== token) continue;
    if (isLive(session)) return session;
    if (found === null || (isDetached(found) && !isDetached(session))) found = session;
  }
  return found;
}

/** The row word of a session is for where only its token is said. Other
    devices are told one row of each session, and this is the same one: the
    one that runs, else the session's own, else the latest. */
export function rowOfToken(token: string, fits: (row: Session) => boolean): Session | undefined {
  const rows = sessions.all.filter((row) => row.token === token && fits(row));
  if (rows.length < 2) return rows[0];
  const rank = (row: Session) => (isLive(row) ? 2 : 0) + (isDetached(row) ? 0 : 1);
  return rows.reduce((best, row) =>
    rank(row) - rank(best) > 0 || (rank(row) === rank(best) && (lastActive(row) ?? 0) > (lastActive(best) ?? 0)) ? row : best);
}

/** The running row whose tools name it by this token. Null for a token no
    running row has: a stopped session is not calling, so what a process
    left over from it asks for is done for none of the rows. */
export function runningByToken(token: string | null): Session | null {
  const row = byToken(token);
  return row !== null && isLive(row) ? row : null;
}

function directProjectOf(id: string): string | null {
  const row = sessions.all.find((session) => session.id === id);
  if (row !== undefined) return row.project;
  const kept = sessions.tokens[id];
  if (kept !== undefined) return kept.project;
  const owner = ownership.firstProject.get(id);
  if (owner !== undefined) return owner;
  for (const [project, entries] of Object.entries(sessions.history)) {
    if (entries.some((entry) => entry.id === id)) return project;
  }
  return null;
}

function projectOfConversation(id: string): string | null {
  return projectThrough(id, directProjectOf);
}

function projectThrough(id: string, direct: (id: string) => string | null): string | null {
  for (const at of lineageOf(id).reverse()) {
    const project = direct(at);
    if (project !== null) return project;
  }
  return null;
}

/** Answers `projectOfConversation` for as many ids as are asked for, from
    the rows, tokens and history read once: a store of thousands of
    conversations is asked about each of them. It holds what was known as
    it was made, so it is made anew for each pass. */
function projectLookup(): (id: string) => string | null {
  const known = new Map<string, string>();
  const add = (id: string | null, project: string) => {
    if (id !== null && !known.has(id)) known.set(id, project);
  };
  // In the order `directProjectOf` looks.
  for (const session of sessions.all) add(session.id, session.project);
  for (const [id, kept] of Object.entries(sessions.tokens)) add(id, kept.project);
  for (const [id, project] of ownership.firstProject) add(id, project);
  for (const [project, entries] of Object.entries(sessions.history))
    for (const entry of entries) add(entry.id, project);
  return (id) => projectThrough(id, (at) => known.get(at) ?? null);
}

function saveNameState(
  id: string,
  name: string,
  own: boolean | undefined,
  placeholder: boolean | undefined,
  project: string | null,
  persistToCore = true,
  writeMirror = true,
) {
  const changedKeys: MirrorKey[] = [];
  if (sessions.names[id] !== name) {
    sessions.names[id] = name;
    changedKeys.push("names");
  }
  if (own !== undefined && (sessions.own[id] === true) !== own) {
    if (own) sessions.own[id] = true;
    else delete sessions.own[id];
    changedKeys.push("own");
  }
  if (placeholder !== undefined && (sessions.placeholders[id] === true) !== placeholder) {
    if (placeholder) sessions.placeholders[id] = true;
    else delete sessions.placeholders[id];
    changedKeys.push("placeholders");
  }
  if (changedKeys.length === 0) return;
  if (writeMirror) scheduleSessionStoreMirror(changedKeys);
  if (persistToCore && project !== null) {
    persistSessionStoreChange(project, {
      op: "setName",
      id,
      name,
      ...(own === undefined ? {} : { own }),
      ...(placeholder === undefined ? {} : { placeholder }),
    });
  }
}

/** The name kept for a conversation, or else for the nearest one it went
    on from, whether it is the user's own, and whether it is only a line
    of the first message. Null where none in the line has one. */
function keptName(id: string): { name: string; own: boolean; placeholder: boolean } | null {
  for (const at of lineageOf(id).reverse()) {
    const name = sessions.names[at];
    if (name !== undefined && name.trim() !== "" && !reservedName(name))
      return { name, own: sessions.own[at] === true, placeholder: sessions.placeholders[at] === true };
  }
  return null;
}

/** A conversation that went on from another goes by the name the one
    before it had, where none of its own is kept. */
function inheritNames(persistToCore = true, writeMirror = persistToCore) {
  for (const id of Object.keys(lineage())) {
    if (sessions.names[id] !== undefined) continue;
    const kept = keptName(id);
    if (kept === null) continue;
    const project = projectOfConversation(id);
    saveNameState(
      id,
      kept.name,
      kept.own ? true : undefined,
      kept.placeholder ? true : undefined,
      project,
      persistToCore && project !== null,
      writeMirror,
    );
  }
}

/** Transcripts not already open as a row: the one a row was resumed from, or
    the one it has been writing since it started, is that row. */
function closed(project: string): HistoryEntry[] {
  const known = sessions.history[project] ?? [];
  const open = new Set(
    forProject(project)
      .map((session) => session.id)
      .filter((id): id is string => id !== null),
  );
  // A conversation another went on from is that one's, which lists it,
  // from the moment its row decides to go on.
  const leaving = leftBy(forProject(project).map(row => row.key));
  const visible = new Set([...known.map(entry => entry.id), ...open]);
  const marks = marksIn(project);
  const hidden = hiddenConversations(project, visible, open, visible, marks);
  // A row opened by hand stands apart from what its conversation went on
  // to, but its own fresh runs still take the place of the earlier ones.
  const marked = new Set([...standingApart(project, marks)].filter(id => visible.has(id)));
  if (marked.size > 0) {
    const replaced = marked.size > 1 ? hiddenConversations(project, visible, open, marked, marks) : null;
    for (const id of marked) if (!replaced?.has(id)) hidden.delete(id);
  }
  const writing = unnamedRows(project);
  return known.filter(
    (transcript) =>
      !open.has(transcript.id) &&
      !hidden.has(transcript.id) &&
      !leaving.has(transcript.id) &&
      !writing.some((session) => mayBeWriting(session, project, transcript)),
  );
}

/** Which conversations of a project were opened by hand as sessions of
    their own, open as such a row or closed. */
function marksIn(project: string): Marks {
  const marks = new Map<string, "open" | "closed" | null>();
  for (const id of detachedIn(project) ?? []) marks.set(id, "closed");
  for (const row of forProject(project)) if (row.id !== null && (row.detached !== undefined || marks.has(row.id))) marks.set(row.id, isDetached(row) ? "open" : null);
  return marks;
}

/** The running rows of a project whose agent makes its own id and has not
    told it yet. */
function unnamedRows(project: string): Session[] {
  return forProject(project).filter(
    (session) =>
      session.id === null &&
      session.status === "running" &&
      session.startedAt !== null &&
      capsOf(session.agent).mintsOwnId,
  );
}

/** Whether a transcript may be the one an unnamed row of the project is
    writing though the row has no id yet: the row's agent mints its own and
    has not told it, and the transcript is that agent's, in the row's
    folder, and written to since the row's process came up. Such a row
    holds its id from its first prompt on, but the agent's records can list
    the conversation a moment before the id reaches the row, and a row
    whose agent's hooks are not installed never learns it. */
function mayBeWriting(session: Session, project: string, transcript: HistoryEntry): boolean {
  return (
    session.startedAt !== null &&
    session.agent === transcript.agent &&
    (session.startIn ?? project) === (transcript.cwd ?? project) &&
    transcript.modified * 1000 >= session.startedAt
  );
}

/** Every past session of a project not open as a row, however old and
    whoever ran it. */
export function everyPast(project: string): HistoryEntry[] {
  return closed(project);
}

/** A host's starter list only classifies history. It gives the viewing
    window no control over the sessions on that list. */
const savedStarts = new SvelteMap<string | null, Map<string, string>>();

/** The starts this machine's desktop recorded from its callers' own lists.
    `savedStarts` also has what the core reads from its log and follows to
    later conversations, which may be the user's by then: those only sort
    the history, and are never written back as recorded. */
let recordedStarts = $state.raw<ReadonlyMap<string, string>>(new Map());
let startsRead = $state(false);
/** Which of those the desktop recorded as still their starters', by a mark
    kept beside them. A start with none was recorded before there were any. */
let recordedLinks: ReadonlyMap<string, boolean> = new Map();

const desktopDetachments = new SvelteMap<string | null, Set<string>>();

// A window can open a remote conversation independently without changing
// what its host remembers. A different token ends that decision.
const remoteDetached = new SvelteMap<string, Record<string, string>>();

const remoteMarks = $derived.by(() => {
  const valid = new Map<string, Set<string>>();
  for (const [project, marks] of remoteDetached) {
    const ids = new Set(desktopDetachments.get(hostOf(project)));
    for (const [id, token] of Object.entries(marks)) {
      const binding = sessions.tokens[id];
      if (binding?.project === project && binding.token === token) ids.add(id);
    }
    valid.set(project, ids);
  }
  return valid;
});

function detachedIn(project: string): Set<string> | undefined {
  return remoteMarks.get(project) ?? desktopDetachments.get(hostOf(project));
}

function sameIds(previous: Set<string> | undefined, next: Set<string>): boolean {
  return previous?.size === next.size && [...next].every(id => previous.has(id));
}

function sameStarts(a: ReadonlyMap<string, string>, b: ReadonlyMap<string, string>): boolean {
  return a.size === b.size && [...b].every(([id, owner]) => a.get(id) === owner);
}

export function takeRemoteStarts(host: string | null, data: SessionStoreData) {
  if (host === null) {
    for (const [project, marks] of Object.entries(data.desktop?.remoteDetached ?? {}))
      if (hostOf(project) !== null) remoteDetached.set(project, marks);
  }
  const detached = new Set<string>();
  for (const [id, token] of Object.entries(data.desktop?.detached ?? {}))
    if (data.tokens[id]?.token === token) {
      const project = data.tokens[id].project;
      if (host === null && hostOf(project) !== null)
        remoteDetached.set(project, { ...remoteDetached.get(project), [id]: token });
      else detached.add(id);
    }
  if (!sameIds(desktopDetachments.get(host), detached))
    desktopDetachments.set(host, detached);
  const starts = new Map<string, string>();
  for (const id of data.usageStarters ?? []) {
    const owner = data.usageOwners?.[id];
    starts.set(id, typeof owner === "string" ? owner : "");
  }
  for (const [id, starter] of Object.entries(data.desktop?.starters ?? {}))
    if (typeof starter === "string") starts.set(id, starter);
  for (const id of data.quarantined ?? []) starts.delete(id);
  if (host === null) {
    const recorded = new Map([...starts].filter(([id]) => typeof data.desktop?.starters?.[id] === "string"));
    if (!sameStarts(recordedStarts, recorded)) recordedStarts = recorded;
    recordedLinks = new Map(Object.entries(data.desktop?.links ?? {}).filter(([, linked]) => typeof linked === "boolean"));
    startsRead = true;
  }
  const previous = savedStarts.get(host);
  if (previous === undefined || !sameStarts(previous, starts))
    savedStarts.set(host, starts);
}

/** Removing a child from its caller's tools leaves its history classified. */
export function rememberStart(project: string, id: string, owner: string) {
  const host = hostOf(project);
  savedStarts.set(host, new Map(savedStarts.get(host)).set(id, owner));
  if (host === null) recordedStarts = new Map(recordedStarts).set(id, owner);
}

/** Whether this machine's session store has been read. */
export function sessionStoreRead(): boolean {
  return startsRead;
}

/** Who started each conversation of this machine, from the desktop's own
    record alone. */
export function localStarts(): ReadonlyMap<string, string> {
  return recordedStarts;
}

export function localLinks(): ReadonlyMap<string, boolean> {
  return recordedLinks;
}

/** What names a session of this window's own projects: its token, or its
    id from before there were tokens. */
const namedHere = $derived.by(() => {
  const names = new Set<string>();
  for (const [id, { token, project }] of Object.entries(sessions.tokens))
    if (hostOf(project) === null) names.add(id).add(token);
  for (const row of sessions.all) if (hostOf(row.project) === null) names.add(row.token);
  return names;
});

/** Whether the user opened the session as one of their own. */
export function isDetached(session: Session): boolean {
  return session.detached ?? (session.id !== null && isDetachedIn(session.project, session.id));
}

export function isDetachedIn(project: string, id: string): boolean {
  return detachedIn(project)?.has(id) === true;
}

/** Makes a local row the user's own, also once it has closed. */
export function standAlone(session: Session) {
  session.detached = true;
  if (session.id === null || isDetachedIn(session.project, session.id)) return;
  desktopDetachments.set(null, new Set(desktopDetachments.get(null)).add(session.id));
}

const savedHistory = $derived.by(() => {
  const history = new Map<string | null, Map<string, string>>();
  for (const [host, starts] of savedStarts) {
    const ids = new Map(starts);
    for (const [child, owner] of starts)
      for (const id of wholeLineageOf(child, (host ?? "") + "/"))
        if (!ids.has(id)) ids.set(id, owner);
    history.set(host, ids);
  }
  return history;
});

let startedHistory = (_project: string, _id: string): string | null => null;

export function onStartedHistory(check: typeof startedHistory) {
  startedHistory = check;
}

/** An empty owner marks a known start whose caller cannot be named. */
export function pastStarter(project: string, id: string): string | null {
  const host = hostOf(project);
  if (detachedIn(project)?.has(id)) return null;
  return startedHistory(project, id) ?? savedHistory.get(host)?.get(id) ?? null;
}

/** The words that can reveal a finished child in a search. */
export function childSearchText(entry: HistoryEntry): string {
  return [hasName(entry) ? historyLabel(entry) : "", entry.title ?? "", entry.id].join(" ");
}

export function starterName(owner: string): string {
  const row = byToken(owner);
  if (row) return shownName(row);
  const id = Object.keys(sessions.tokens).find(id => sessions.tokens[id].token === owner);
  return id ? sessions.names[id] ?? id : "another session";
}

/** Whose a row is drawn and counted as. A starter in this window goes by
    its link alone, as its tools do, whichever machine the row is on, so a
    row they treat as the user's stands by itself. A starter on another
    computer has its own list there, and the record of who started the
    session says so here: that is display alone and gives nothing control.
    An outside caller has no name in that record. On this machine a row with
    no link to one is the user's; on another it may be another computer's,
    so it is still told as started, under no row. */
export function rowStarter(session: Session): string | null {
  const host = hostOf(session.project);
  const linked = starterOf(session.key);
  if (linked !== null) return linked;
  if (session.id === null || isDetached(session)) return null;
  // An open row needs a direct link. A successor alone cannot identify
  // a manually opened earlier conversation as its child.
  const owner = savedStarts.get(host)?.get(session.id) ?? null;
  return owner !== null && (owner === "" ? host === null : namedHere.has(owner)) ? null : owner;
}

export function removedHere(session: Session): boolean {
  return session.removedHere !== undefined && heldHere(session)?.at === session.removedHere;
}

export function mainOrActive(session: Session): boolean {
  if (removedHere(session)) return false;
  return session.key === sessions.active || session.status === "failed" || session.status === "crashed" ||
    isLive(session) || session.unread || session.needs !== null || rowStarter(session) === null;
}

/** Past main sessions this app ran, ready to resume. */
export function historyFor(project: string): HistoryEntry[] {
  return pastIn(project).own;
}

/** A project's past main sessions, those this app ran apart from the rest. */
export function pastIn(project: string): { own: HistoryEntry[]; outside: HistoryEntry[] } {
  const own: HistoryEntry[] = [], outside: HistoryEntry[] = [];
  for (const row of closed(project))
    if (pastStarter(project, row.id) === null) (isMine(project, row.id) ? own : outside).push(row);
  return { own, outside };
}

/** The resume dialog includes finished children only during a search. */
export function outsideFor(
  project: string,
  agent: HarnessId | null = null,
  searching = false,
): HistoryEntry[] {
  const rows = closed(project);
  if (searching) {
    // A finished child can still have a dormant row after a restart.
    const held = new Set(forProject(project).filter(row => !mainOrActive(row)).map(row => row.id));
    if (held.size) {
      for (const row of sessions.history[project] ?? []) if (held.has(row.id)) rows.push(row);
      rows.sort((a, b) => b.modified - a.modified);
    }
  }
  return rows.filter(row =>
    (agent === null || row.agent === agent) &&
    (pastStarter(project, row.id) === null ? !isMine(project, row.id) : searching),
  );
}

/**
 * What a past session is called. The title comes from a format documented as
 * internal and version-unstable, so a missing one reads "New session" rather
 * than an error.
 */
export function historyLabel(transcript: Transcript): string {
  const known = sessions.names[transcript.id];
  if (known !== undefined && !reservedName(known)) return shown(known);
  if (transcript.title !== null && transcript.title !== "" && !reservedName(transcript.title))
    return shown(transcript.title);
  return "New session";
}

/** Whether a past session has a name of its own to be listed by. */
export function hasName(transcript: Transcript): boolean {
  const known = sessions.names[transcript.id];
  if (known !== undefined && !reservedName(known)) return true;
  return transcript.title !== null && transcript.title !== "" && !reservedName(transcript.title);
}

const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/** When something happened, as short as a row's end can say it: now, 4m,
    1h, then the weekday within the week, then 3w, 2mo and 1y. */
export function since(ms: number, now = Date.now()): string {
  const seconds = Math.max(0, Math.floor((now - ms) / 1000));
  if (seconds < 60) return "now";
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
  if (seconds < 86_400) return `${Math.floor(seconds / 3600)}h`;
  const days = Math.floor(seconds / 86_400);
  if (days < 7) return WEEKDAYS[new Date(ms).getDay()];
  if (days < 30) return `${Math.floor(days / 7)}w`;
  if (days < 365) return `${Math.floor(days / 30)}mo`;
  return `${Math.floor(days / 365)}y`;
}

/** What a session's model is called on its row and tooltip, the row of
    a session another started, the status bar and the start tool's reply:
    the model the session runs on where the agent has said it, else the
    one chosen for it, by the name the agent's own list gives it for the
    session's account on its project's machine where the agent's models go
    by those names, else as `modelLabel` reads it. Null for a session that
    names no model. */
export function sessionModelName(session: {
  agent: HarnessId;
  model: string | null;
  runsOn?: string | null;
  account: string | null;
  project: string;
}): string | null {
  const model = session.runsOn ?? session.model;
  return model === null ? null : fullModelName(session.agent, model, session.account, session.project);
}

/** A model's full display name: the agent's own name for it where its
    models go by them, else, for an alias the agent said what it stands for,
    that model as `modelLabel` reads it (`fable` as Fable 5.2), else the
    alias as `modelLabel` reads it (Fable). */
export function fullModelName(agent: HarnessId, model: string, account: string | null, project: string): string {
  const host = hostOf(project);
  const resolved = resolvedModel(agent, model, account, host);
  return catalogName(agent, model, account, host) ?? modelLabel(resolved ?? model);
}

/** What a session's row says of its model: the model's name, then the
    Codex profile it runs under where it runs under one. Null where it
    names neither. */
export function rowModelLine(session: Session): string | null {
  const parts = [sessionModelName(session), session.profile].filter((part) => part !== null);
  return parts.length === 0 ? null : parts.join(" · ");
}

/** What a model is called on a row. Claude's own names read as they are
    said, `opus-4-1` as Opus 4.1 and `sonnet` as Sonnet; any other model
    is named as it was given. */
export function modelLabel(model: string): string {
  const bare = model.replace(/^claude-/, "").replace(/-\d{8}$/, "");
  const [family, ...version] = bare.split("-");
  if (!/^(opus|sonnet|haiku|fable)$/i.test(family)) return model;
  const name = family[0].toUpperCase() + family.slice(1).toLowerCase();
  return version.length === 0 ? name : `${name} ${version.join(".")}`;
}

let counter = 0;
/** Next ordinal per project. Never reused, so labels never shift. */
let ordinals: Record<string, number> = {};

export function forProject(project: string): Session[] {
  return sessions.all.filter((session) => session.project === project);
}

/** When a listed transcript's session was last used, in milliseconds: the
    time of its last user or assistant entry where the core says, else when
    the file was last written. */
export function turnAt(transcript: { modified: number; active?: number | null }): number {
  return (transcript.active ?? transcript.modified) * 1000;
}

/** When each project's sessions were last used, in milliseconds, by
    session id: the newest where one is listed twice. */
const written = $derived.by(() => {
  const index = new Map<string, Map<string, number>>();
  for (const [project, entries] of Object.entries(sessions.history)) {
    const byId = new Map<string, number>();
    for (const entry of entries)
      if (!byId.has(entry.id)) byId.set(entry.id, turnAt(entry));
    index.set(project, byId);
  }
  return index;
});

/** The same by the core's time of the last turn alone, for the sessions it
    reports one for. */
const turns = $derived.by(() => {
  const index = new Map<string, Map<string, number>>();
  for (const [project, entries] of Object.entries(sessions.history)) {
    const byId = new Map<string, number>();
    for (const entry of entries)
      if (!byId.has(entry.id) && entry.active != null) byId.set(entry.id, entry.active * 1000);
    index.set(project, byId);
  }
  return index;
});

/** When a session's conversation in a project was last used, in
    milliseconds, or null when the project's history does not list it. */
export function transcriptAt(project: string, id: string): number | null {
  return written.get(project)?.get(id) ?? null;
}

/** How long after its last activity a session's dot is green. */
export const GREEN_FOR = 4 * 86_400_000;
/** When a session was last active, in milliseconds: the user's last message
    or the agent's last turn. A row that has not been active since it was
    brought back reads it from its conversation's stored record, and from
    when it was made while that is not known. */
export function lastActive(session: Session): number {
  return knownActive(session) ?? session.changedAt;
}

/** When a session was last active as far as the window knows, or null when
    nothing says: the later of the stored time and the last turn its
    transcript holds, which is how work done while the window was away or cut
    off counts. Without a stored time, when the transcript was last used. */
export function knownActive(session: Session): number | null {
  if (session.activeAt !== null) {
    const turn = session.id === null ? undefined : turns.get(session.project)?.get(session.id);
    return turn === undefined ? session.activeAt : Math.max(session.activeAt, turn);
  }
  return session.id === null ? null : transcriptAt(session.project, session.id);
}

/** Whether a row left from the last quit has no time to be placed by yet:
    its record kept none, and its project's history, which holds the
    conversation's time and title, has not been read. Until then its time
    would be when the row was made, which says nothing of the session. */
export function awaitingTime(session: Session): boolean {
  return (
    session.status === "dormant" &&
    session.id !== null &&
    sessions.history[session.project] === undefined &&
    knownActive(session) === null
  );
}

/** When a row last changed what it says, in milliseconds, which orders the
    sessions a chord goes to: a session that rang rises. A row left from the
    last quit changed when it was last active. */
export function lastChanged(session: Session): number {
  if (session.status === "dormant") return knownActive(session) ?? session.changedAt;
  return session.changedAt;
}

/** The time a row shows: now while its agent works a turn, else when it was
    last active. */
export function activeShown(session: Session, now: number): number {
  return session.working ? now : lastActive(session);
}

/** The session was active now. */
export function touched(session: Session) {
  session.activeAt = Date.now();
}

/** How recently a session was last active, for what its dot and its place
    in a project's rows say: green within `GREEN_FOR`, yellow within
    `YELLOW_FOR`, and old after that. */
export function recency(at: number, now = Date.now()): "recent" | "stale" | "old" {
  const age = now - at;
  if (age <= GREEN_FOR) return "recent";
  return age <= YELLOW_FOR ? "stale" : "old";
}

/** What a row's dot is coloured by its activity: null for a row whose run
    ended, crashed or failed, which has the quiet grey. */
export function dotAge(session: Session, now = Date.now()): "recent" | "stale" | null {
  if (session.status !== "dormant" && !isLive(session)) return null;
  const age = recency(activeShown(session, now), now);
  return age === "recent" ? "recent" : "stale";
}

/** Rows in the order they were last active, the latest first. Rows that
    were active in the same moment keep the order they were made in. */
export function byActivity(rows: Session[]): Session[] {
  return [...rows].sort((a, b) => lastActive(b) - lastActive(a));
}

export function activeSession(): Session | null {
  return (
    sessions.all.find((session) => session.key === sessions.active) ?? null
  );
}

/** The rows by key, the first row with a key where two share one. */
const keyed = $derived.by(() => {
  const index = new Map<string, Session>();
  for (const session of sessions.all)
    if (!index.has(session.key)) index.set(session.key, session);
  return index;
});

export function byKey(key: string): Session | null {
  return keyed.get(key) ?? null;
}

/** Whether the app knows when the session is at rest: an integrated
    session's events say so, and so do the hooks of a terminal session they
    report the turns of. Where activity is guessed from the screen, a
    still one may be an agent thinking. */
export function restIsTold(session: Session): boolean {
  return session.kind === "integrated" || (session.exact && capsOf(session.agent).turnSource === "hooks");
}

export function isLive(session: Session): boolean {
  return session.status === "starting" || session.status === "running";
}

export function liveCount(project: string): number {
  return forProject(project).filter(isLive).length;
}

/** A session as an agent addresses it: its name, or its number in the
    project. A name is the agent's or a caller's text, so what it holds
    that cannot be seen is written out. Never shown to the user, who reads
    shownName. */
export function label(session: Session): string {
  const name = knownName(session);
  return name === null ? `session ${session.ordinal}` : shown(name);
}

/** A session as the user reads it, in a row, a tooltip, a notice or a
    dialog: what its row reads as, else "New chat" for a chat and "New
    session" for any other. */
export function shownName(session: Session): string {
  return rowName(session) ?? (isChat(session) ? "New chat" : "New session");
}

/** A session as the user reads it where the text alone says who: an ask,
    a notification, the question about closing it. Where another live
    session in its project reads the same, the age its row shows follows,
    "New session, 3m", so the words point at one row on screen. */
export function toldName(session: Session, now = Date.now()): string {
  const name = shownName(session);
  return readsLikeAnother(session) ? `${name}, ${since(activeShown(session, now), now)}` : name;
}

/** Whether another live session in the same project reads as this one. */
export function readsLikeAnother(session: Session): boolean {
  const name = shownName(session);
  return sessions.all.some(
    (other) =>
      other.key !== session.key && other.project === session.project && isLive(other) && shownName(other) === name,
  );
}

/** What a row reads as: its name, else the first words of the prompt it
    started with, unless they read as the user, the workbench, an agent or
    another live session's name. Null where nothing says anything, for a
    row that reads "New session"; a row never reads as its number. */
export function rowName(session: Session): string | null {
  const name = knownName(session);
  if (name !== null) return shown(name);
  const words = promptWords(session);
  return words === null || reservedName(words) || promptTaken(words, session.key) ? null : words;
}

/** Whether a prompt's first words read as the workbench, as an agent, or
    as the title or given name of another live session than `except`. A
    prompt is plain text, so its scripts are its own, and two sessions
    started from one prompt both read its words. */
function promptTaken(words: string, except: string): boolean {
  if (readsAsWorkbench(words) || readsAsAgent(words)) return true;
  const bare = bareName(words);
  return sessions.all.some((session) => {
    if (session.key === except || !isLive(session)) return false;
    const name = knownName(session);
    return name !== null && bareName(name) === bare;
  });
}

/** The first words of the prompt a session started with, without the
    workbench's sentence after them. Null for nothing. */
function promptWords(session: Session): string | null {
  return session.prompt === null ? null : firstWords(spoken(session.prompt).text);
}

/** The most characters a name taken from a message keeps. A row and the
    agent pane's header each cut a name to the room they have; this bounds
    what is stored. */
export const NAME_LENGTH = 200;

/** The line of a message that names its session until something better
    does, cut to the length a name keeps: the first line with words,
    passing over lines that are only an address or a path, or the first
    line where every line is one. An emoji at the cut is kept whole or left
    out. Null for nothing. */
export function firstWords(text: string | null): string | null {
  const line = nameLine(text ?? "");
  if (line === null) return null;
  return shown(line.length > NAME_LENGTH ? `${line.slice(0, NAME_LENGTH - 1).replace(/[\uD800-\uDBFF]$/, "")}…` : line);
}

/** The first line of a message with words, passing over lines that are
    only an address or a path, or the first line where every line is one.
    Null for a message with no line. */
export function nameLine(text: string): string | null {
  const lines = text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "");
  return lines.find((line) => !onlyAPlace(line)) ?? lines[0] ?? null;
}

/** A web address, with its scheme or starting at www. */
const ADDRESS = /^(?:[a-z][a-z0-9+.-]*:\/\/|www\.)\S+$/i;
/** A path from the root, home or here, on any system, with its spaces
    escaped as a shell pastes them. */
const PATH = /^(?:(?:~|\.{1,2})?[\\/]|[a-z]:[\\/])(?:\\ |\S)*$/i;
/** A Markdown link or image, whatever its text. */
const LINK = /^!?\[[^\]]*\]\([^)\s]+\)$/;

/** Whether a line is only web addresses, paths or links, which say where
    something is and not what a session is about: one or several, bare or
    in quotes or angle brackets, and a path whose spaces are kept, where
    every word after the first goes on with a slash. */
export function onlyAPlace(line: string): boolean {
  const text = unwrapped(line.trim());
  if (text === "") return false;
  if (LINK.test(text)) return true;
  const [first, ...rest] = text.split(/\s+/);
  if (PATH.test(first) && rest.every((word) => /[\\/]/.test(word))) return true;
  return text.split(/(?<!\\)\s+/).every((part) => {
    const word = unwrapped(part);
    return ADDRESS.test(word) || PATH.test(word) || LINK.test(word);
  });
}

/** Text without the quotes or angle brackets around it whole. */
function unwrapped(text: string): string {
  const pair = /^(["'<])(.*)(["'>])$/.exec(text);
  if (pair === null) return text;
  return pair[3] === (pair[1] === "<" ? ">" : pair[1]) ? pair[2].trim() : text;
}

/** What a row is known by: its title, the name it was given, or for a
    resumed row the name kept for its conversation or the one it went on
    from, else the title the first conversation in that line is listed
    under. Null where nothing names it. A name that reads as "You" or
    "Workbench", which are the user's and the workbench's alone, is not
    taken. */
export function knownName(session: Session): string | null {
  if (session.title !== null && !reservedName(session.title)) return session.title;
  const given = givenBy(session);
  if (given !== null && !reservedName(given)) return given;
  const from = session.resumedFrom;
  if (from === null) return null;
  const kept = keptName(from);
  if (kept !== null) return kept.name;
  // A conversation that went on from another began with its briefing, so
  // only the first one's listed title is a name.
  const first = lineageOf(from)[0];
  const listed = (sessions.history[session.project] ?? []).find((entry) => entry.id === first);
  const title = listed?.title?.trim() ?? "";
  return title === "" || reservedName(title) ? null : title;
}

let givenBy: (session: Session) => string | null = () => null;

/** Who knows the name a session was given rather than one its agent
    chose: the conductor, by the name a start gave the session it started.
    It is the row's name whenever the agent's own title names nothing, as
    when a session resumed in a terminal has not titled itself yet, so it
    stays with the session across a close, a resume, a change of how it
    runs and a restart, until the agent names it. */
export function onGiven(handler: ((session: Session) => string | null) | null) {
  givenBy = handler ?? (() => null);
}

/** The name a session was given rather than one its agent chose. Null for
    none. */
export function givenName(session: Session): string | null {
  return givenBy(session);
}

/** Whether a name reads as an agent's own, as the window names an agent
    that speaks or asks: an agent's short name or its product. A session never
    takes one, so no request of a session another started can read as the
    request of the agent on screen. */
export function readsAsAgent(name: string): boolean {
  // Its letters and digits alone, so no mark between the words gets past.
  const letters = (text: string) => bareName(text).replace(/[^\p{L}\p{N}]/gu, "");
  const bare = letters(name);
  return HARNESSES.some((id) => letters(harnessProfile(id).name) === bare || letters(harnessLabel(id)) === bare);
}

/** Whether a name reads as the name of another live session, `except`
    aside, as the workbench's own or an agent's, or mixes scripts, as a
    name made to pass for another's often does: a session never takes one,
    so no message, row or request can pass for another session's, the
    workbench's or an agent's. */
export function nameTaken(name: string, except: string | null = null): boolean {
  if (mixesScripts(name) || readsAsWorkbench(name) || readsAsAgent(name)) return true;
  const bare = bareName(name);
  return sessions.all.some(
    (session) =>
      session.key !== except &&
      isLive(session) &&
      [label(session), knownName(session) === null ? promptWords(session) : null].some(
        (taken) => taken !== null && bareName(taken) === bare,
      ),
  );
}

/**
 * What a terminal title from the agent means as a session name.
 *
 * Claude Code writes its own name and a status glyph around the session's
 * name, and both change with versions. The glyph is stripped, the name is
 * dropped, and a title that was only ever the agent's name is no title.
 */
export function sessionTitle(raw: string): string | null {
  let title = raw.trim();
  // Leading status marks: anything before the first letter or digit.
  title = title.replace(/^[^\p{L}\p{N}]+/u, "");
  title = title.replace(/\s*[-\u2013\u2014·|:]\s*claude(\s+code)?\s*$/iu, "");
  title = title.replace(/^claude(\s+code)?\s*[-\u2013\u2014·|:]\s*/iu, "");
  title = title.trim();
  if (title === "" || /^claude(\s+code)?$/iu.test(title)) return null;
  return title;
}

/**
 * An agent that mints its own ids has written one down. The row is found
 * by its pty, since that is all the two sides share until now. The id makes
 * the session ours, and the name that came with it names the row, unless
 * the run went on from notes: its first message was the briefing, and the
 * row goes by the name it showed.
 */
export function identified(
  ptyId: string,
  sessionId: string,
  title: string | null,
) {
  const session = sessions.all.find((candidate) => candidate.ptyId === ptyId);
  if (session === undefined) return;
  earlierIdChanged(session.key, session.id, sessionId);
  session.id = sessionId;
  keepRanOn(session, sessionId, ranOn(sessionId, session.agent)?.effort ?? null);
  keepToken(session);
  identifiedZoom(session.key, sessionId);
  adopt(session.project, sessionId);
  wentOnAs(session.key, sessionId);
  rememberWorkflow(session);
  replayActivity(sessionId);
  if (wentOn(session.key) !== null) keepName(session);
  else if (title !== null) named(session.key, title);
}

/** Keeps the name a session's row goes by under its id, for when the row
    has gone and for a restart: the title it has, or the name its caller
    gave it, as the user's own where the title is, and never its number,
    nor a name the user's or the workbench's own would read as. */
export function keepName(session: Session) {
  if (session.id === null) return;
  const name = session.title ?? givenName(session);
  if (name === null || name.trim() === "" || reservedName(name)) return;
  saveNameState(
    session.id,
    name,
    session.ownTitle && session.title === name ? true : undefined,
    session.placeholder && session.title === name,
    session.project,
  );
}

/** The agent's index calls the session this. Taken as it is, unlike a
    terminal title, which carries the agent's own name around it. */
export function named(key: string, title: string) {
  const session = byKey(key);
  if (session === null || title === "") return;
  session.title = title;
  session.placeholder = false;
  if (session.id === null) return;
  saveNameState(session.id, title, undefined, false, session.project);
}

/** Names a conversation after a line of the first message the user sent
    it, until its agent names it. */
export function namedForNow(key: string, title: string) {
  const session = byKey(key);
  if (session === null || title === "") return;
  session.title = title;
  session.placeholder = true;
  if (session.id !== null) saveNameState(session.id, title, undefined, true, session.project);
}

/** The agent named its conversation. The row takes the name once, in
    place of a line of the first message, and only where nothing else
    names it: not where the user named it, nor where the session that
    started it gave it a name, nor where it already has a name of its own.
    A name that reads as another live session's, the user's, the
    workbench's or an agent's is not taken. */
export function agentNamed(key: string, name: string) {
  const session = byKey(key);
  const given = name.trim();
  if (session === null || session.kind !== "integrated" || given === "") return;
  if (session.ownTitle || givenName(session) !== null) return;
  if (session.title === null ? knownName(session) !== null : !session.placeholder) return;
  if (reservedName(given) || nameTaken(given, key)) return;
  named(key, given);
}

/** The user named the session through its agent, by the agent's rename
    command. That is what the row is called from now on, whatever title
    the agent sets later, unless it reads as another live session's name
    or as the user's or the workbench's own. */
export function renamed(key: string, title: string) {
  const session = byKey(key);
  const name = title.trim();
  if (session === null || name === "" || reservedName(name) || nameTaken(name, key)) return;
  session.ownTitle = true;
  session.placeholder = false;
  session.title = name;
  if (session.id !== null) saveNameState(session.id, name, true, false, session.project);
}

/** The agent set the terminal title: that is what the session is called,
    now and when it is listed as a past session later, unless the user
    has named it. */
export function titled(key: string, raw: string) {
  const session = byKey(key);
  if (session === null || session.ownTitle) return;
  session.title = sessionTitle(raw);
  if (session.title !== null && session.id !== null)
    saveNameState(session.id, session.title, undefined, undefined, session.project);
}

/**
 * The OS says where the process is working. A new directory is resolved to
 * its repository, so the changes pane can follow the agent into a worktree.
 */
export async function located(key: string, cwd: string | null) {
  const session = byKey(key);
  if (session === null || cwd === null || session.cwd === cwd) return;
  session.cwd = cwd;
  try {
    const info = await core().projectInfo(cwd);
    // Only the latest answer counts: the agent may have moved again.
    if (session.cwd === cwd) session.worktree = info.repository;
  } catch {
    if (session.cwd === cwd) session.worktree = null;
  }
}

/**
 * The repository a session was started in, on the row from the start.
 *
 * A session started in a worktree, or resumed into the one it ran in, belongs
 * to that worktree before its process has said anything, and a session whose
 * process has ended never says anything again. Without this the changes pane
 * would show the project's own tree, where a worktree's files are a directory
 * git does not look inside.
 */
export async function startedIn(key: string, dir: string) {
  try {
    const info = await core().projectInfo(dir);
    const session = byKey(key);
    // Only while nothing better is known: the running session's own cwd is
    // the more current answer, and it may have arrived first.
    if (session !== null && session.worktree === null)
      session.worktree = info.repository;
  } catch {
    // A directory the core cannot describe is no worktree, which is what the
    // row already says.
  }
}

const CWD_POLL = 2000;

/**
 * Asks, every couple of seconds, where the active session is working, what
 * an agent that names sessions in its own index calls it now, and what the
 * user named a Claude Code session through its rename command. Cheap: one
 * syscall, and one small query or a look at the end of the transcript on
 * the core's side. Returns a stop function.
 */
export function followCwd(): () => void {
  const timer = setInterval(() => {
    const session = activeSession();
    if (
      session === null ||
      session.ptyId === null ||
      session.status !== "running"
    )
      return;
    const { key, ptyId, agent, id, account } = session;
    core()
      .ptyCwd(ptyId)
      .then((cwd) => located(key, cwd))
      .catch(() => {});
    // A harness that names a session in its terminal's title keeps in its
    // records the name the user gave it; any other keeps its own name.
    if (id !== null) {
      core()
        .sessionTitle(agent, id, sessionDir(session))
        .then((title) => {
          if (title === null) return;
          if (capsOf(agent).titleFromTerminal) renamed(key, title);
          else named(key, title);
        })
        .catch(() => {});
    }
  }, CWD_POLL);
  return () => clearInterval(timer);
}

export function select(key: string) {
  if (byKey(key) !== null) sessions.active = key;
}

/** Steps to the next or previous session of the project, wrapping around.
    False when there is nothing to step to. */
export function cycle(project: string, direction: 1 | -1): boolean {
  const own = forProject(project).filter(mainOrActive);
  if (own.length < 2) return false;
  const at = own.findIndex((session) => session.key === sessions.active);
  const next = at === -1 ? 0 : (at + direction + own.length) % own.length;
  sessions.active = own[next].key;
  return true;
}

/**
 * Adds a session row and starts it. The row exists before the process does so
 * the pane has something to render while it comes up, and so a failure to
 * start has somewhere to be reported.
 *
 * A session runs one of two ways: under a workflow, on the workflow's
 * orchestrator, or as one agent with no workflow. What was picked is what
 * starts. A workflow given starts under it; null starts the agent alone.
 * Left out, a resumed session follows the workflow it followed before, and a
 * new one follows its project's workflow when nothing was picked: the agent
 * left out, or nothing there to pick between, one agent installed and no
 * accounts. An agent picked from several starts alone, and so does one
 * started the other way by name. A workflow whose orchestrator runs on an
 * agent that is not installed is refused on the row.
 *
 * It runs the way the agent's setting says, unless started the other way,
 * under a workflow as under none: either way of running tells the
 * orchestrator its workflow as it starts. Started the other way, it runs its
 * own way from then on, and a switch of the setting leaves it as it is.
 */
export function create(
  project: string,
  resumedFrom: string | null = null,
  agent?: HarnessId,
  startIn: string | null = null,
  prompt: string | null = null,
  model: string | null = null,
  account: string | null = accountToStart(project),
  workflow?: Workflow | null,
  kind?: SessionKind,
): Session {
  // Started the other way by name is a pick, as an agent picked is: it runs
  // alone, whatever the project follows.
  const following =
    workflow !== undefined
      ? workflow
      : resumedFrom !== null || kind !== undefined
        ? null
        : agent === undefined || nothingToPick()
          ? workflowOf(project)
          : null;
  let runs: HarnessId = agent ?? defaultAgent(project);
  // A conversation taken up again runs on the model it last ran on, unless
  // what takes it up names another.
  if (model === null && resumedFrom !== null) model = ranOn(resumedFrom, runs)?.model ?? null;
  if (following !== null) {
    if (resumedFrom === null) runs = following.orchestrator.agent;
    if (model === null && runs === following.orchestrator.agent)
      model = orchestratorModel(following);
  } else if (model === null && resumedFrom === null && prompt === null) {
    // A new session the user starts alone begins on the model last chosen
    // for its agent.
    model = modelToStart(runs, account);
  }
  const runsAs: SessionKind = kind ?? kindFor(runs);
  // A resumed session left to follow what it followed before finds out what
  // that is when it starts, once the window has the workflows.
  const resolving = workflow === undefined && resumedFrom !== null;
  const missing =
    following !== null && resumedFrom === null && !installedAt(project).includes(runs)
      ? `The workflow "${following.name}" runs its orchestrator on ${harnessLabel(runs)}, which is not installed here. Pick a harness to start one alone, or choose another workflow for this project in the settings.`
      : null;
  if (missing === null) prefer(project, runs);
  const live = added(
    row(
      project,
      resumedFrom,
      runs,
      startIn,
      prompt,
      model,
      account,
      missing === null ? "starting" : "failed",
      following,
      runsAs,
    ),
  );
  if (resumedFrom !== null) live.login = sessions.history[project]?.find(entry => entry.id === resumedFrom && entry.agent === runs)?.login;
  if (missing !== null) live.error = missing;
  live.ownWay = runsAs !== kindFor(runs);
  if (resolving) pending.add(live.key);
  if (resumedFrom !== null) resumed(live, resumedFrom);
  sessions.active = live.key;
  return live;
}

/** Whether anything was said in a row's conversation, so there is one to
    resume. */
export function resumable(session: Session): boolean {
  return session.id !== null && (session.kind === "integrated" ? saidIn(session) : saidInTerminal(session));
}

/** Puts a session started in the place of one that was stopped where that
    one's row stood. What is on screen stays, unless `front` says it was the
    one there. */
function inPlaceOf(make: () => Session, at: number, front: boolean): Session {
  const active = sessions.active;
  const session = make();
  placeAt(session.key, at);
  if (!front) sessions.active = active;
  return session;
}

/** Starts a session like one that was stopped before anything was said to
    it, which left no conversation to resume. */
export function startLike(stopped: Session, at: number, front: boolean): Session {
  const { project, agent, startIn, model, account, workflow, kind } = stopped;
  return inPlaceOf(() => create(project, null, agent, startIn, null, model, account, workflow, kind), at, front);
}

/** Goes on with a session that was stopped, run the way it ran, in the
    place its row had among the rows. What is on screen stays, unless
    `front` says it was the one there. */
export function resumeStopped(stopped: Session, at: number, front: boolean): Session | null {
  const { id } = stopped;
  if (id === null) return null;
  const project = stopped.project;
  const entry = sessions.history[project]?.find((one) => one.id === id && one.agent === stopped.agent);
  const session = inPlaceOf(() => openPast(
    project,
    entry ?? { id, title: null, modified: Math.floor(lastActive(stopped) / 1000), size: 0, agent: stopped.agent, account: stopped.account },
    stopped.startIn,
    stopped.kind,
  ), at, front);
  session.madeTree = stopped.madeTree;
  // It hangs under its starter again if it did.
  session.detached = stopped.detached;
  return session;
}

/** A user opening an earlier transcript creates an independent row.
    Resuming a whole conversation in its existing row keeps its starter. */
export function openPast(project: string, entry: HistoryEntry, startIn = entry.cwd ?? null, kind?: SessionKind): Session {
  const session = create(project, entry.id, entry.agent, startIn, null, null, entry.account, undefined, kind);
  if (wentOnFromConversation(project, entry.id)) session.detached = true;
  return session;
}

/** The rows of resumed sessions that find out what they follow when they
    start. */
const pending = new Set<string>();

/** Gives a resumed row the workflow it follows from here, and the
    orchestrator's model where it runs on the orchestrator's agent and
    names none. A workflow lost to the user's question fails the row with
    it. */
function takeUp(session: Session, id: string) {
  const resumed = resumedWorkflow(id);
  if ("lost" in resumed) {
    session.workflowLost = resumed.lost;
    session.status = "failed";
    session.error = `This session followed the workflow "${resumed.lost}", which is gone, and the copy it kept no longer reads. Resume it without a workflow, or start a new session.`;
    changed(session);
    return;
  }
  const { workflow, gone } = resumed;
  session.workflow = workflow === null ? null : (structuredClone($state.snapshot(workflow)) as Workflow);
  session.workflowGone = gone;
  if (workflow === null) return;
  if (session.model === null && session.agent === workflow.orchestrator.agent)
    session.model = orchestratorModel(workflow);
}

/** Keeps what the row's conversation `id` runs on, for it taken up again.
    One that follows a workflow keeps no model: its workflow names it again
    when it is taken up. */
export function keepRanOn(session: Session, id: string, effort: string | null, chosen = false) {
  const explicit = session.workflow === null && (chosen || session.resumedFrom === null ||
    choseDefault(session.resumedFrom, session.agent) || choseDefault(id, session.agent));
  keepRun(id, session.agent, session.workflow === null ? session.model : null, effort, session.project, explicit);
}

/** What a start tells the agent of the workflow its session follows. */
export interface Told {
  /** The workflow's instructions, for a session that follows one. */
  instructions?: string;
  /** Whether the agent's own subagent tools are taken away. */
  startOnly?: boolean;
  /** Whether a resumed session lets go of what its conversation was
      first told. */
  afresh?: boolean;
  /** The context at which the agent compacts on its own. */
  compactAt?: number;
  /** The context at which an integrated Claude Code conversation is
      told, once while a turn runs on past it, to bring its notes up to
      date and end the turn, so it goes on from them at rest. */
  wrapUpAt?: number;
  /** How long the agent keeps its prompt cache. */
  cacheTtl?: "5m" | "1h";
}

/** How long a session another session started keeps its prompt cache, on
    an agent that takes one: its turns follow one another while it works
    and it seldom waits long on anyone, so the cheaper five-minute cache
    write is the one that pays. The user's own sessions keep the agent's
    default. */
export const STARTED_CACHE = "5m";

/** Settings and the host's available modes can change while a retry waits. */
export function firstStartProblem(row: Session): string | null {
  if (row.id !== null || row.firstRestored === undefined) return null;
  if (!row.firstRestored) return "Chord could not restore the original instructions and permissions. Start a new session.";
  if (!switches.agents && (agentOfRow(row.key, null) || row.team))
    return "Turn on agents and teams to start this session with its original role.";
  const harness = harnessAt(row.project, row.agent);
  if (row.modeGiven !== null && (!row.modeGiven || (harness && (harness.conversationPolicies ||
      !harness.modes.some(mode => mode.id === row.modeGiven && mode.startable)))))
    return "Chord could not restore the original permission mode. Start a new session.";
  return null;
}

/**
 * What the agent behind a starting row is told of its workflow, the same
 * for a terminal and an integrated start: a resumed row left to follow what
 * it followed before finds out what that is first, once the window has the
 * workflows. Null when the row is gone or no longer starting, as when the
 * workflow it followed is lost and the user is asked.
 */
export async function toldAtStart(key: string): Promise<Told | null> {
  let session = byKey(key);
  if (session === null || session.status !== "starting") return null;
  const problem = firstStartProblem(session);
  if (problem) {
    failed(key, problem);
    return null;
  }
  const resumed = session.resumedFrom;
  if (pending.delete(key) && resumed !== null) {
    await workflowsKnown();
    session = byKey(key);
    if (session === null || session.status !== "starting") return null;
    takeUp(session, resumed);
    if (session.status !== "starting") return null;
  }
  // A new session whose start named an account that cannot offer the
  // harness is refused.
  const missing = session.accountNamed && session.resumedFrom === null && session.id === null
    ? missingHarness(session.account, session.agent) : null;
  if (missing !== null) {
    failed(key, missing);
    return null;
  }
  // One on another machine starts under an account that machine has, or is
  // refused where its start named one the machine lacks.
  const check = onStart.get(key);
  onStart.delete(key);
  if (
    check !== "settled" &&
    session.resumedFrom === null &&
    session.id === null &&
    asksThere(session.project, session.agent, session.account)
  ) {
    const there = await accountThere(session.project, session.agent, session.account, session.accountNamed);
    session = byKey(key);
    if (session === null || session.status !== "starting") return null;
    if ("refusal" in there) {
      failed(key, there.refusal);
      return null;
    }
    if (there.instead !== undefined) {
      session = await gaveWay(session, there.account, there.instead);
      if (session === null) return null;
    }
  }
  try { await captureLogin(session, session.resumedFrom !== null); }
  catch (error) { failed(key, String(error)); return null; }
  if (check === "pick") pickAccount(session.project, session.account);
  return toldFor(session);
}

/** A new row starts under another account than it was given: it runs on
    a model and a profile that account has, and its row says which account
    it runs under. Null when the row is gone or no longer starting. */
async function gaveWay(session: Session, account: string | null, line: string): Promise<Session | null> {
  const { key, project, agent, profile, model } = session;
  session.account = account;
  if (model !== null && !modelOffered(agent, account, model)) session.model = modelToStart(agent, account);
  if (profile !== null) {
    if (!profilesKnown(project, account, agent)) await readProfiles(project, account, agent);
    const now = byKey(key);
    if (now === null || now.status !== "starting") return null;
    session = now;
    if (profileOf(project, account, profile, agent) === null) session.profile = await profileToStartHeard(project, account, agent);
    const after = byKey(key);
    if (after === null || after.status !== "starting") return null;
    session = after;
  }
  leaveLine(session, line);
  changed(session);
  return session;
}

/** What a new row's start does about its account on another machine, by
    key, until it starts: one whose account was settled before the row was
    made is not asked about again, and one whose account the user picked
    keeps it as the project's last pick once the start is not refused. */
const onStart = new Map<string, "settled" | "pick">();

/** The new row's account on another machine was settled as it was made. */
export function accountSettled(key: string) {
  onStart.set(key, "settled");
}

/** The user picked the new row's account: the start named it, and it is
    the project's last pick once the start is not refused. */
export function pickedForStart(key: string) {
  const session = byKey(key);
  if (session === null) return;
  session.accountNamed = true;
  onStart.set(key, "pick");
}

/** What the agent behind a row is told of the workflow the row follows
    now, as it starts. */
export function toldFor(session: Session): Told {
  // Resumed with other instructions than its conversation was first given,
  // or with none where it was given some, the agent lets go of the ones it
  // recorded. A harness that cannot keeps them, and the user is told.
  const afresh =
    session.resumedFrom !== null && toldAfresh(session.resumedFrom, session.workflow);
  session.keptFromStart = afresh && !capsOf(session.agent).forgetsInstructions ? keptBy(session.agent, session.workflow) : null;
  return {
    ...(session.workflow === null
      ? {}
      : {
          instructions: orchestratorPrompt(session.workflow),
          startOnly: startsOnly(session.workflow),
        }),
    ...(afresh ? { afresh: true } : {}),
    ...(capsOf(session.agent).compactsAtFigure ? spending(session) : {}),
  };
}

/** Where an agent is told to compact a session by the settings now: the
    figure for started sessions where another session started it, else the
    one for the user's own, or null for the agent's own limit. A
    conversation that goes on from its notes at its figure is told one
    above it, so the agent compacts only a turn that runs on past it,
    where the machine's core can tell the window what the run was told. */
export function compactsAt(session: Session): number | null {
  const figure = goesOnAt(session);
  if (figure !== null) return backstopsOn(hostOf(session.project)) ? backstopFor(figure) : figure;
  return compactFigure(starterOf(session.key) !== null ? "started" : "own");
}

/** The context at which a session's conversation goes on from its notes
    rather than compacting: the started sessions' figure, for a conversation
    in Chord of a harness that compacts at a figure and goes on from its
    notes, started by another session, while notes are on. Null for every
    other session, which compacts where `compactsAt` says. */
export function goesOnAt(session: Session): number | null {
  const caps = capsOf(session.agent);
  if (!caps.compactsAtFigure || !caps.goesOnFromNotes || session.kind !== "integrated" || !switches.notes) return null;
  if (starterOf(session.key) === null) return null;
  return compactFigure("started");
}

/** Where a session compacts and how long it keeps its cache: where the
    settings say, and the short cache for a started one. */
function spending(session: Session): Told {
  const started = starterOf(session.key) !== null;
  const tokens = compactsAt(session);
  const figure = goesOnAt(session);
  return {
    ...(tokens === null ? {} : { compactAt: tokens }),
    ...(figure !== null && tokens !== figure ? { wrapUpAt: figure } : {}),
    ...(started ? { cacheTtl: STARTED_CACHE } : {}),
  };
}

/** The token of the session that started this one, which a team's run
    knows its sessions by. A starter is kept by its token, or by its agent
    id until the token is known, which its row then gives. */
export function starterTokenOf(session: Session): string | null {
  const starter = starterOf(session.key);
  if (starter === null) return null;
  return sessions.all.find((row) => row.id === starter)?.token ?? starter;
}

/** What a start tells the core of where a session comes from, which the
    plugins are told in turn: the agent id of the session that started it,
    whether it runs in a worktree made for it, and the request of the
    plugin's start it is, when a plugin started it. */
export function originOf(session: Session): { starter?: string; madeWorktree?: boolean; pluginStart?: string } {
  const starter = starterOf(session.key);
  const plugin = pluginStartOf(session.key);
  // A starter is kept by its agent id until its token is known.
  const id =
    starter === null
      ? null
      : (byToken(starter)?.id ?? sessions.all.find((row) => row.id === starter)?.id ?? null);
  return {
    ...(id === null ? {} : { starter: id }),
    ...(session.madeTree && session.startIn !== null ? { madeWorktree: true } : {}),
    ...(plugin === null ? {} : { pluginStart: plugin.request }),
  };
}

/** Why a session running as a conversation cannot be made the
    orchestrator of a workflow, or null when it can: its orchestrator's
    agent is not installed here, or runs only in a terminal. */
export function cannotDirect(workflow: Workflow): string | null {
  const runs = workflow.orchestrator.agent;
  if (!installed().includes(runs)) return `Directed by ${harnessLabel(runs)}, which is not installed here`;
  if (!canIntegrate(runs)) return `Directed by ${harnessLabel(runs)}, which runs only in a terminal`;
  return null;
}

/**
 * Puts a row under a workflow, or under none, the way a new row is put
 * under one: on the orchestrator's agent and model and told the workflow
 * as it starts, or alone on the agent given and the model last chosen for
 * it, else its own default. It changes what the row says it is; the run behind it is the
 * caller's to start again. False when the workflow cannot direct a
 * conversation here.
 */
export function putUnder(key: string, workflow: Workflow | null, alone: HarnessId): boolean {
  const session = byKey(key);
  if (session === null) return false;
  if (workflow !== null && cannotDirect(workflow) !== null) return false;
  if (workflow === null) {
    session.workflow = null;
    session.agent = alone;
    session.model = modelToStart(alone, session.account);
  } else {
    session.workflow = structuredClone($state.snapshot(workflow)) as Workflow;
    session.agent = workflow.orchestrator.agent;
    session.model = orchestratorModel(workflow);
  }
  session.workflowGone = false;
  // A conversation stays one on an agent whose setting is a terminal: it
  // runs its own way from here.
  if (session.kind !== kindFor(session.agent)) session.ownWay = true;
  return true;
}

/** A row starts again before it was spoken to, under another workflow:
    nothing is kept from here under the id of the run it leaves, so its
    token and the workflow it follows are kept under the id of the run
    that takes over alone. */
export function leaveRun(session: Session) {
  const id = session.id;
  session.id = null;
  earlierIdChanged(session.key, id, null);
  if (id === null) return;
  if (sessions.tokens[id] !== undefined) {
    delete sessions.tokens[id];
    lift(id);
    saveTokens();
    persistSessionStoreChange(session.project, { op: "removeTokens", ids: [id] });
  }
  if (sessions.workflows[id] !== undefined) {
    delete sessions.workflows[id];
    saveKept();
  }
}

/** What a session of a harness that keeps its instructions does, resumed
    under other instructions than it began with: it goes on with those it
    began with, and with its own subagent tools as they were then where its
    harness keeps those too. */
function keptBy(agent: HarnessId, workflow: Workflow | null): string {
  const kept = `${harnessLabel(agent)} goes on with the instructions${capsOf(agent).keepsSubagentTools ? " and the subagent tools" : ""}`;
  return workflow === null
    ? `${kept} this session began with under its workflow. Start a new session to work without one.`
    : `${kept} this session began with, not those of "${workflow.name}" as it is now. Start a new session for those.`;
}

/** Puts away what is said over a session of what its harness kept. */
export function dismissKept(key: string) {
  const session = byKey(key);
  if (session !== null) session.keptFromStart = null;
}

/** A row started again in place, resuming its conversation, finds out what
    it follows as a row resumed from the past sessions does: by the name
    of the workflow it followed, as the settings have it now. */
export function followsAgain(key: string) {
  const session = byKey(key);
  if (session !== null && session.resumedFrom !== null) pending.add(key);
}

/**
 * A row taken up again while its agent still runs, after the window was
 * reloaded: it follows what its run was started on, the copy of the
 * workflow kept for it then, so the calls it makes are held to the
 * workflow it was told. A row that followed none follows none.
 */
export async function rejoined(key: string) {
  if (!pending.delete(key)) return;
  const session = byKey(key);
  if (session === null || session.id === null) return;
  const kept = sessions.workflows[session.id];
  if (kept === undefined || kept.workflow === null) return;
  const copy = storedWorkflow(kept.workflow);
  if (copy === null) return;
  // Held to it at once, so no call it makes meanwhile goes unheld; whether
  // the settings still have it waits for the settings.
  session.workflow = copy;
  await workflowsKnown();
  const now = byKey(key);
  if (now !== null) now.workflowGone = workflowNamed(copy.name) === undefined;
}

/** Resumes a session whose workflow was lost, with no workflow, in place
    of the row that asked. The user's word is kept, so the session is not
    asked about again, along with what its conversation was first told, so
    it goes on being told afresh. */
export function resumeWithout(key: string): Session | null {
  const session = byKey(key);
  if (session === null || session.workflowLost === null || session.id === null) return null;
  const { project, id, agent, startIn, model, account, kind, profile } = session;
  const before = sessions.workflows[id];
  sessions.workflows[id] = {
    workflow: null,
    told: before === undefined ? null : firstTold(before),
    project,
  };
  saveKept();
  // The row resumed in its place runs the way this one did, its own way
  // only where this one ran so, and keeps the shells opened beside it.
  const ownWay = session.ownWay;
  const plugin = pluginStartOf(key);
  close(key, true);
  const next = create(project, id, agent, startIn, null, model, account, null, kind);
  next.ownWay = ownWay;
  next.detached = session.detached;
  next.activeAt = knownActive(session);
  if (plugin !== null) pluginStarted(next.key, plugin);
  next.madeTree = session.madeTree;
  next.profile = profile;
  handOver(key, { project, session: next.key });
  return next;
}

/** Whether a row failed to start because the profile it runs under is no
    longer among its account's files, which the core refuses the start
    with in words that name the harness's profile, and its conversation is
    one it can go on with. */
export function profileGone(session: Session): boolean {
  return (
    session.status === "failed" &&
    session.profile !== null &&
    session.id !== null &&
    (session.error ?? "").includes(`there is no ${profileNoun(session.agent)}`)
  );
}

/** The words the core refuses a start with when the agent's program is not
    on the login shell's PATH. */
const AGENT_MISSING = "was not found on your PATH";

/** Whether a row failed to start for want of its agent, which the Setup tab
    can help with. */
export function agentMissing(session: Session): boolean {
  return session.status === "failed" && (session.error ?? "").includes(AGENT_MISSING);
}

/** Resumes a session whose Codex profile is gone, under its account's own
    configuration, in place of the row that asked. */
export function resumeWithoutProfile(key: string): Session | null {
  const session = byKey(key);
  if (session === null || !profileGone(session) || session.id === null) return null;
  const { project, id, agent, startIn, model, account, kind, ownWay, madeTree } = session;
  close(key, true);
  const next = create(project, id, agent, startIn, null, model, account, null, kind);
  next.ownWay = ownWay;
  next.detached = session.detached;
  next.madeTree = madeTree;
  next.activeAt = knownActive(session);
  handOver(key, { project, session: next.key });
  return next;
}

/** Whether a new session has nothing to pick between: one agent to run
    and no accounts to run it under. */
function nothingToPick(): boolean {
  return installed().length <= 1 && names().length === 0;
}

/**
 * Adds a row for a session that was open when the app last quit. It is
 * listed where it was, under the name it had, and nothing runs behind it
 * until `wake` is called for it. Neither the active session nor the agent
 * the project last started changes.
 */
export function reopened(
  project: string,
  /** None for a session never prompted, whose harness has given it no id:
      the row starts a new conversation. */
  id: string | null,
  agent: HarnessId,
  startIn: string | null,
  model: string | null,
  account: string | null,
  kind: SessionKind = "terminal",
  workflow: Workflow | null = null,
  resolve = true,
  /** The token of a run the core may still be running from before the
      window was reloaded, which the row takes up with it. */
  running: string | null = null,
  /** It ran its own way, whatever its agent's setting says. */
  ownWay = false,
): Session {
  if (model === null && id !== null) model = ranOn(id, agent)?.model ?? null;
  const live = added(
    row(project, id, agent, startIn, null, model, account, "dormant", workflow, kind, running),
  );
  live.ownWay = ownWay;
  if (resolve && id !== null) pending.add(live.key);
  if (id !== null) resumed(live, id);
  cameBack(live.token);
  return live;
}

/** What a window on another computer needs to show a row whose run starts
    on another machine, as the run's start tells that machine; nothing for
    a run here. */
export function aboutOf(
  session: Session,
  kind: "integrated" | "terminal",
  conversation: string | null = session.id,
): { about?: About } {
  if (hostOf(session.project) === null) return {};
  return {
    about: {
      kind,
      agent: session.agent,
      id: conversation ?? session.id,
      token: session.token,
      startIn: session.startIn,
      model: session.model,
      account: session.account,
    },
  };
}

/** Who hears that a row left from the last quit is about to start, while
    it can still be turned the way it is to run. */
let waking: (session: Session) => void = () => {};

export function onWake(handler: (session: Session) => void) {
  waking = handler;
}

/** Rows brought back whose agent's terminal runs on on another machine,
    by row key: that terminal is shown again rather than a run started.
    `woken`: the user asked for the row to start, so a terminal the machine
    no longer runs gives way to a run as any start does. */
const takingUp = new SvelteMap<string, { ptyId: string; woken: boolean }>();

/** A row brought back whose agent's terminal still runs on another
    machine: it shows that terminal again rather than starting a run. */
export function takeUpTerminal(key: string, ptyId: string) {
  const session = byKey(key);
  if (session?.status !== "dormant") return;
  takingUp.set(key, { ptyId, woken: false });
  session.error = null;
  session.exitCode = null;
  session.status = "starting";
}

/** Earlier can pick a conversation whose live run is a terminal even
    when the local harness defaults to the conversation view. */
export function followTerminal(row: Session, ptyId: string) {
  row.status = "dormant";
  if (row.kind !== "terminal") swap(row, "terminal", false);
  row.following = hostOf(row.project) !== null;
  takeUpTerminal(row.key, ptyId);
}

let terminalRun: (key: string, words: string[]) => void = () => {};

/** Who takes what a row had to say to its run, where that run turns out
    to be a terminal that already runs. */
export function onTerminalRun(how: (key: string, words: string[]) => void) {
  terminalRun = how;
}

/** Hands on what a row had to say to a terminal it did not start. */
export function unsentTo(key: string, words: string[]) {
  terminalRun(key, words);
}

/** Shows again each terminal row on `host` that waited for it to be
    reached. */
export function retakeTerminals(host: string) {
  for (const [key, { ptyId }] of [...takingUp]) {
    const session = byKey(key);
    if (session?.status === "dormant" && hostOf(session.project) === host) takeUpTerminal(key, ptyId);
  }
}

/** Whether a row's terminal waits for its machine to be reached: it is
    shown again once the machine is back, not when it is on screen. */
export function waitingForMachine(key: string): boolean {
  return byKey(key)?.status === "dormant" && takingUp.has(key);
}

/** The pty a row brought back takes up, while it has not yet. */
export function takingUpPty(key: string): string | null {
  return takingUp.get(key)?.ptyId ?? null;
}

/** Shows again the terminal a row brought back still runs on its machine.
    True when it is shown; false when the row is to wait; null when the
    machine no longer runs it and the row starts a run instead. */
async function tookUp(
  key: string,
  ptyId: string,
  woken: boolean,
  cols: number,
  rows: number,
  onOutput: (bytes: Uint8Array) => void,
): Promise<boolean | null> {
  const following = byKey(key)?.following;
  let end: PtyEnd | null;
  try {
    end = await core().ptyReattach(ptyId, (bytes) => {
      output(key, bytes.length, Date.now(), false);
      onOutput(bytes);
    });
  } catch (error) {
    const session = byKey(key);
    if (session === null) return false;
    const gone = String(error).includes("no such session");
    if (gone && following) {
      session.status = "exited";
      return false;
    }
    if (gone && woken) return null;
    // A machine that could not be asked is asked again at the next start.
    if (!gone) takingUp.set(key, { ptyId, woken: false });
    session.status = "dormant";
    return false;
  }
  if (end !== null) {
    // It ended while nothing here heard it: it ends now, as it would have.
    if (started(key, ptyId, null)) ended({ id: ptyId, ...end });
    return false;
  }
  core()
    .resize(ptyId, cols, rows)
    .catch(() => {});
  if (started(key, ptyId, null)) {
    const row = byKey(key);
    if (row && following) keepToken(row);
    return true;
  }
  if (following) {
    await core().ptyDetach(ptyId).catch(() => {});
    return false;
  }
  core()
    .kill(ptyId)
    .catch(() => {});
  return false;
}

/** Starts the process behind a row that was open when the app last quit:
    from here it is a resumed session like any other. */
export function wake(key: string) {
  const session = byKey(key);
  if (session?.status !== "dormant") return;
  undecided.delete(key);
  const kept = takingUp.get(key);
  if (kept !== undefined) {
    kept.woken = true;
    session.error = null;
    session.exitCode = null;
    session.status = "starting";
    return;
  }
  // It went on on another machine: it starts there, not here.
  if (heldHere(session) !== null) return;
  session.error = null;
  session.exitCode = null;
  waking(session);
  session.activeAt = knownActive(session);
  renewToken(session);
  session.status = "starting";
  changed(session);
}

/** Why each row is left at rest until it is woken again: nothing said which
    conversation its session has now, or another row has that one. */
const undecided = new SvelteMap<string, "unknown" | "another row">();

const UNDECIDED = {
  unknown: "Chord could not tell which conversation this session was last in, so it was not started.",
  "another row": "This session went on in another row, so this one was not started.",
};

/** Whether a row stays at rest until the user starts it. */
export function restsUndecided(key: string): boolean {
  return undecided.has(key) && byKey(key)?.status === "dormant";
}

/** Only the user can choose the row's conversation while the latest is unknown. */
export function canStartHere(row: Session): boolean {
  return row.status === "dormant" && row.id !== null && row.id === row.resumedFrom &&
    undecided.get(row.key) === "unknown" && !heldLive(row.token, row.key) && heldHere(row) === null;
}

export function startHere(key: string) {
  const row = byKey(key);
  if (row === null || row.id === null || !canStartHere(row)) return;
  // Any of the session's other conversations may be the later one, so what
  // limits those limits this start.
  const { id, project, agent } = row;
  const behind = new Set(wholeLineageOf(id, project));
  // A run kept in the pane must take the same limits as a reopened one.
  leavesRun(row, agent);
  for (const other of conversationsOf(project, id)) {
    if (behind.has(other)) continue;
    const from = { id: other, agent: recordedHarness(other, project) ?? agent };
    limitsGoOn({ key, project, from, to: { id, agent }, comparing: true });
  }
  resumeInPlace(key);
  wake(key);
}

/** The rows left at rest as nothing said which conversation their session
    has now, where that is known by now: they are to start. */
export function decidedSince(): string[] {
  return [...undecided].flatMap(([key, why]) => {
    const row = byKey(key);
    if (why !== "unknown" || row?.status !== "dormant" || row.id === null) return [];
    return orderOf(row.project, row.id, isDetached(row)) === null ? [] : [key];
  });
}

/** Whether a start has to wait for `onCurrent`. One the user asked to resume
    whole starts on the conversation they named. */
export function startUnsettled(session: Session): boolean {
  return session.resumedFrom !== null && session.resumedFrom === session.id && !asksWhole(session.key) &&
    unsettled(session.project, session.id, isDetached(session));
}

/** Puts a row about to start on the conversation its session has now, so
    none is started on an earlier one while the session has gone on. True
    once it is there. Where nothing says which that is, or another row has
    it, the row goes back to rest. */
export async function onCurrent(key: string): Promise<boolean> {
  const session = byKey(key);
  if (session === null) return false;
  const { id, project, status } = session;
  if (id === null) return true;
  const settled = await settleOrder(session.agent, project, id, isDetached(session));
  if (byKey(key) !== session || session.status !== status || session.id !== id) return false;
  if (settled?.current === id) return true;
  const to = settled?.current ?? null;
  if (to === null || sessions.all.some((row) => row.id === to)) {
    undecided.set(key, to === null ? "unknown" : "another row");
    // It was given a token of its own for the start where a live row has
    // the session's.
    if (!sessions.quarantined.includes(id)) session.token = keptToken(id) ?? session.token;
    session.status = "dormant";
    changed(session);
    return false;
  }
  const known = settled!.conversations[to] ?? sessions.history[project]?.find((entry) => entry.id === to);
  movedForward(session, { id: to, agent: known?.agent ?? recordedHarness(to, project) ?? session.agent, account: known === undefined ? session.account : known.account });
  broughtForward(key, id, to);
  return true;
}

function row(
  project: string,
  resumedFrom: string | null,
  agent: HarnessId,
  startIn: string | null,
  prompt: string | null,
  model: string | null,
  account: string | null,
  status: SessionStatus,
  workflow: Workflow | null = null,
  kind: SessionKind = "terminal",
  running: string | null = null,
): Session {
  ordinals[project] = (ordinals[project] ?? 0) + 1;
  const kept = resumedFrom === null ? null : keptName(resumedFrom);
  const token = running ?? tokenFor(resumedFrom, project);
  return {
    key: `s${++counter}`,
    token,
    project,
    agent,
    kind,
    ownWay: false,
    ptyId: null,
    status,
    id: resumedFrom,
    resumedFrom,
    ordinal: ordinals[project],
    // A resumed session keeps the name it had until the agent says otherwise.
    title: kept?.name ?? null,
    ownTitle: kept?.own === true || (resumedFrom !== null && sessions.own[resumedFrom] === true),
    // A line of the first message stays a placeholder until the agent's
    // name arrives, across a resume too.
    placeholder: kept?.placeholder === true && kept.own !== true,
    cwd: null,
    startIn,
    madeTree: false,
    prompt,
    model,
    runsOn: null,
    account,
    accountNamed: false,
    profile: null,
    workflow:
      workflow === null ? null : (structuredClone($state.snapshot(workflow)) as Workflow),
    workflowGone: false,
    workflowLost: null,
    // A run goes on leading the team it began with, which the core holds
    // by its token.
    team: keptTeam(resumedFrom, token),
    keptFromStart: null,
    worktree: null,
    working: false,
    engaged: prompt !== null,
    startedAt: null,
    unread: false,
    note: null,
    notice: null,
    exact: false,
    needs: null,
    delegated: false,
    turnEnd: null,
    failure: null,
    background: [],
    modeNamed: null,
    modeGiven: null,
    modeSeen: null,
    carried: null,
    turns: 0,
    changedAt: Date.now(),
    // A session resumed was active when its conversation last was.
    activeAt:
      resumedFrom === null ? Date.now() : (transcriptAt(project, resumedFrom) ?? null),
    exitCode: null,
    error: null,
    mounted: false,
  };
}

/** The row changed what it says, now. */
function changed(session: Session) {
  session.changedAt = Date.now();
}

function added(session: Session): Session {
  sessions.all.push(session);
  // Return what the array holds, not what was handed to it: $state proxies the
  // object on the way in, and the original would be a stale copy whose
  // mutations nothing sees.
  const live = sessions.all[sessions.all.length - 1];
  if (live.startIn !== null) void startedIn(live.key, live.startIn);
  backAsItWas(live);
  return live;
}

/** What waited on the user in rows of the last run that have not come back
    yet, by the session's id: a project still on its way, or one that did
    not open again and whose session may still be resumed by hand. */
const waitingBack = new Map<string, KeptWaiting>();
// History can finish before the project has brought its saved rows back.
const restoringRows = new Set<string>();

/** Bumped when a mark changes, which the record follows. */
const markEpoch = $state({ n: 0 });

function marksChanged() {
  markEpoch.n += 1;
}

function isKeptWaiting(value: unknown): value is KeptWaiting {
  if (typeof value !== "object" || value === null) return false;
  const { unread, note, notice, at, mark, seen, turn, version, needsUser, questionId } = value as Record<string, unknown>;
  const line = (text: unknown) => text === null || typeof text === "string";
  return (
    typeof unread === "boolean" &&
    (questionId === undefined || typeof questionId === "number") &&
    (needsUser === undefined || typeof needsUser === "string") &&
    (seen === undefined || typeof seen === "number") &&
    (turn === undefined || (typeof turn === "number" && Number.isFinite(turn))) &&
    (version === undefined || (typeof version === "number" && Number.isFinite(version))) &&
    line(note) &&
    line(notice) &&
    typeof at === "number" &&
    (mark === undefined ||
      (typeof mark === "object" &&
        mark !== null &&
        line((mark as Record<string, unknown>).restored) &&
        typeof (mark as Record<string, unknown>).heard === "boolean"))
  );
}

/** Reads what waited on the user at the last quit. The record of open
    rows says whether the version that last wrote it kept this too: one
    from a version before keeps only the rows, so what is here is older
    than what that version did and is not taken. */
export function loadWaiting(snapshot?: SessionStoreData["desktop"]) {
  waitingBack.clear();
  restoringRows.clear();
  restoredWaiting.clear();
  try {
    const open: unknown = snapshot?.rows ?? JSON.parse(windowStorage.getItem(OPEN_KEY) ?? "null");
    if (typeof open !== "object" || open === null || (open as Record<string, unknown>).waiting !== true) return;
    const rows = (open as Record<string, unknown>).open;
    if (Array.isArray(rows)) for (const row of rows)
      if (typeof row?.id === "string") restoringRows.add(row.id);
    const stored: unknown = snapshot?.waiting ?? JSON.parse(windowStorage.getItem(WAITING_KEY) ?? "null");
    if (typeof stored !== "object" || stored === null) return;
    const now = Date.now();
    for (const [id, kept] of Object.entries(stored)) {
      if (!isKeptWaiting(kept) || (!kept.unread && !kept.needsUser)) continue;
      const seen = kept.seen ?? now;
      waitingBack.set(id, { ...kept, seen });
    }
    if (waitingBack.size > 1) console.info("Restored waiting marks", { source: WAITING_KEY, rows: OPEN_KEY, count: waitingBack.size });
  } catch {
    // Nothing waits, then: the rows come back read.
  }
}

/** A row of the last run comes back as it was: unread with the line under
    its name, and a mark the user made with its rule. Nothing is said of
    it: it is not news. */
function backAsItWas(session: Session) {
  if (session.id === null) return;
  restoringRows.delete(session.id);
  const kept = waitingBack.get(session.id);
  if (kept === undefined) return;
  waitingBack.delete(session.id);
  restoredWaiting.set(session.key, { turn: kept.turn ?? kept.at, at: kept.at, version: kept.version ?? 0, manual: kept.mark !== undefined });
  if (session.kind === "integrated") {
    session.needsUser = kept.needsUser;
    session.questionTold = kept.questionTold === true;
    session.questionId = kept.questionId;
  }
  session.unread = kept.unread;
  session.note = kept.note;
  session.notice = kept.notice;
  session.changedAt = kept.at;
  if (kept.mark !== undefined) {
    marks.set(session.key, { ...kept.mark });
    marksChanged();
  }
}

/** What the window keeps of a session by its conversation's id goes with a
    row that comes back on `to`, which the session went on to from `from`. */
export function keptGoesOn(from: string, to: string) {
  if (restoringRows.delete(from)) restoringRows.add(to);
  const waiting = waitingBack.get(from);
  if (waiting !== undefined && !waitingBack.has(to)) {
    waitingBack.delete(from);
    waitingBack.set(to, waiting);
  }
  if (sessions.workflows[from] !== undefined && sessions.workflows[to] === undefined) {
    sessions.workflows[to] = sessions.workflows[from];
    saveKept();
  }
}

let leavesRun: (session: Session, agent: HarnessId) => string | null = () => null;

/** Hears a row at rest leave its last run for a conversation of `agent`, and
    answers the mode that run was in, which no longer goes for the row. */
export function onMovedForward(handler: typeof leavesRun) {
  leavesRun = handler;
}

/** Moves a row at rest to the conversation its session went on to. What
    limited it goes on limiting it. */
export function movedForward(session: Session, to: Pick<HistoryEntry, "id" | "agent" | "account">) {
  if (session.id !== null) {
    const { key, project, agent, id } = session;
    keptGoesOn(id, to.id);
    const mode = leavesRun(session, to.agent) ?? session.modeSeen;
    limitsGoOn({ key, project, from: { id, agent, mode }, to });
  }
  earlierIdChanged(session.key, session.id, to.id);
  session.id = session.resumedFrom = to.id;
  session.agent = to.agent;
  session.account = to.account;
  session.team ??= keptTeam(to.id, session.token);
  const kept = keptName(to.id);
  if (kept === null) return;
  session.title = kept.name;
  session.ownTitle = kept.own;
  session.placeholder = kept.placeholder && !kept.own;
}

/** Marks restored from storage, until current core evidence settles them. */
const restoredWaiting = new Map<string, { turn: number; at: number; version: number; manual: boolean }>();
const waitingVersions = new Map<string, number>();
let waitingOn: (session: Session) => string | null = (session) => session.needs;

/** Supplies the questions and permissions held by an integrated run. */
export function onWaitingCheck(check: typeof waitingOn) { waitingOn = check; }

/** A core tombstone newer than the mark's row version proves that row
    was archived or put away later. Membership again supersedes it. */
export function checkWaitingStore(data: SessionStoreData) {
  for (const [id, version] of Object.entries(data.versions ?? {})) waitingVersions.set(id, version);
  for (const [project, gone] of Object.entries(data.tombstones ?? {})) {
    for (const [id, version] of Object.entries(gone)) {
      if (data.mine[project]?.includes(id)) continue;
      const kept = waitingBack.get(id);
      if (kept && version > (kept.version ?? 0)) waitingBack.delete(id);
      for (const session of sessions.all) {
        const restored = restoredWaiting.get(session.key);
        if (session.id !== id || !restored || version <= restored.version || waitingOn(session) !== null) continue;
        if (session.changedAt === restored.at) markRead(session.key);
        restoredWaiting.delete(session.key);
      }
    }
  }
}

/** Compare the activity covered by a saved mark with the core's last turn.
    A read covering that turn supersedes the mark. An older read cannot
    clear a later unseen turn, and an unanswered question always waits. */
export function checkRestoredWaiting(
  session: Session,
  turn: number | null,
  unread: boolean,
  asking: boolean,
  onRead: (row: Session) => void = (row) => markRead(row.key),
) {
  const saved = restoredWaiting.get(session.key);
  if (unread || asking || waitingOn(session) !== null) return;
  if (saved === undefined) {
    if (turn !== null && (turn < lastActive(session) || (marks.has(session.key) && turn === lastActive(session)))) return;
    return onRead(session);
  }
  // Waking or renaming a row changes its display time without a new turn.
  if (turn === null || turn < Math.max(saved.turn, knownActive(session) ?? 0)) return;
  // A manual mark was made after reading this turn. A read of the same
  // turn predates that choice; a later turn's read supersedes it.
  if (saved.manual && turn === saved.turn) return;
  onRead(session);
  session.seenTurn = turn;
}

/** Whether a row is one that comes back after a restart: one whose
    process runs, or one left from the last quit. */
function comesBack(session: Session): boolean {
  return session.id !== null && (session.unread || !!session.needsUser || session.status === "dormant" || session.status === "starting" || session.status === "running");
}

/** What is kept now: each row that comes back and waits on the user, and
    what is still waiting to come back. */
export function waitingRecord(): Record<string, KeptWaiting> {
  void markEpoch.n;
  const record = new Map(waitingBack);
  for (const session of sessions.all) {
    if (!comesBack(session)) continue;
    const id = session.id!;
    record.delete(id);
    if (!session.unread && !session.needsUser) continue;
    const mark = marks.get(session.key);
    record.set(id, {
      project: session.project,
      unread: session.unread,
      ...(session.needsUser ? { needsUser: session.needsUser, questionTold: session.questionTold, questionId: session.questionId } : {}),
      note: session.note,
      notice: session.notice,
      at: session.changedAt,
      ...(mark === undefined ? {} : { mark: { restored: mark.restored, heard: mark.heard } }),
      seen: session.changedAt,
      turn: lastActive(session),
      version: waitingVersions.get(id),
    });
  }
  return Object.fromEntries(record);
}

/** Keeps the record of what waits on the user current as rows change, so
    it holds after a quit and after a crash alike. Returns a stop
    function. */
export function followWaiting(): () => void {
  return $effect.root(() => {
    $effect(() => {
      const record = waitingRecord();
      try {
        windowStorage.setItem(WAITING_KEY, JSON.stringify(record));
      } catch {
        // Non-fatal: the rows come back read after a restart.
      }
    });
  });
}

/** The restore put this row on screen. Unread, it is not read by being
    restored there: it waits as a mark made on screen does, until another
    session is put on screen and it comes back, the user writes to it, or
    marks it read. */
export function restoredOnScreen(key: string) {
  if (byKey(key)?.unread === true) markedOnScreen = key;
}

/**
 * The effort a terminal start names, for an agent whose terminal takes one: the
 * one the row's starter named, else its agent's, else the effort its
 * conversation last ran at, else the one last chosen for a new session.
 * Null where none is named, and the terminal runs at its settings'.
 */
function terminalEffort(session: Session, carried: Carried | null): string | null {
  return (
    ownStartsAt(session.key) ??
    (switches.agents ? agentStartsAt(session.key) : null) ??
    (session.resumedFrom === null ? null : ranOn(session.resumedFrom, session.agent)?.effort) ??
    carried?.effort ??
    null
  );
}

/** What the start of a terminal row waits for, by its key. */
const heldStarts = new Map<string, Promise<unknown>>();

/** Has a terminal row brought back start only once `decided` settles: what
    it starts with is not known before. */
export function startAfter(key: string, decided: Promise<unknown>) {
  const done = () => {
    if (heldStarts.get(key) === held) heldStarts.delete(key);
  };
  const held = decided.then(done, done);
  heldStarts.set(key, held);
}

/** What each terminal row's last process was started with to say. */
const startPrompts = new Map<string, string | null>();
/** What the terminal row's last process was started with to say, or null
    for nothing. */
export function startedWith(key: string): string | null {
  return startPrompts.get(key) ?? null;
}

/**
 * Starts the process behind a row. The terminal supplies its grid and takes
 * the bytes; everything about what the process is lives here.
 */
export async function launch(
  key: string,
  cols: number,
  rows: number,
  onOutput: (bytes: Uint8Array) => void,
): Promise<boolean> {
  const starting = byKey(key);
  if (starting?.status === "starting") {
    starting.error = null;
    starting.exitCode = null;
  }
  const kept = takingUp.get(key);
  if (kept !== undefined) {
    takingUp.delete(key);
    const shown = await tookUp(key, kept.ptyId, kept.woken, cols, rows, onOutput);
    if (shown !== null) return shown;
  }
  await heldStarts.get(key);
  if (starting !== null && startUnsettled(starting) && !(await onCurrent(key))) return false;
  const told = await toldAtStart(key);
  const session = byKey(key);
  // A row refused before it started has no process to start.
  if (told === null || session === null) return false;
  const bullets = capsOf(session.agent).drawsTurnBullets ? bulletWatch() : null;
  // A conversation goes on in the mode the window keeps for it: the one its
  // last integrated run ran in, which its agent's terminal has no record
  // of, or the one a terminal run was killed in before it could write its
  // own down. A new one another session started begins in the mode its
  // starter gave it, and one reopened before anything was said in it, in
  // the mode kept for the conversation it leaves.
  // A new one the user started begins in the mode last chosen for its
  // agent.
  const carried = carriedFor(session);
  const mode =
    session.resumedFrom !== null
      ? nativeMode(session.agent, modeOf(session.resumedFrom))
      : (session.modeGiven ?? (session.id === null ? null : nativeMode(session.agent, modeOf(session.id))) ?? carried?.mode ?? null);
  // Where the mode of the conversation is not known, the core holds the start
  // to the mode it goes no further than.
  const most = mode !== null || session.resumedFrom === null ? null : mostOf(session.resumedFrom);
  session.carried = carried === null ? null : { ...carried, effort: null, mode: mode === carried.mode ? mode : null };
  session.modeNamed = mode;
  session.modeSeen = null;
  const back = bringingBack.delete(key);
  const effort = capsOf(session.agent).terminalEffort ? terminalEffort(session, carried) : null;
  // A new session the user started takes the agent's own settings last
  // chosen for it, but for one under a profile, whose file says its own.
  const agentSettings = carried !== null && session.profile === null ? chosenFor(session.agent).agentSettings : undefined;
  // A briefing taken for a start that fails goes back for the next one.
  let briefing: string | null = null;
  try {
    // A cold and large conversation goes on fresh from its notes, briefed
    // in its first prompt, which says to wait for the user when there is
    // nothing else to go on with. A conversation held at a point it went
    // back to is resumed as it is.
    const resume = session.resumedFrom === null || back ? session.resumedFrom : await takeUpAgain(session);
    // The row follows the conversation it goes on with or from, and a row
    // with nothing to go on from follows none.
    if (!back && session.resumedFrom !== null) session.resumedFrom = resume ?? wentOn(key)?.from ?? null;
    // A fresh run taken up again before its briefing went is briefed now.
    const held = resume !== null && wentOn(key)?.id === resume;
    briefing =
      (resume === null || held) && session.resumedFrom !== null ? briefingFor(key, session.prompt !== null) : null;
    // The row keeps the name it showed, which its old conversation gave.
    if (briefing !== null && !held) session.title ??= knownName(session);
    const prompt =
      briefing === null
        ? (session.prompt ?? undefined)
        : `${briefing}\n\n${session.prompt ?? GOING_ON_WAIT}`;
    // A session that works as an installed agent that runs as itself on its
    // harness is started as it.
    const runsAs = switches.agents ? runsAsOn(key, session.id, session.agent) : null;
    startPrompts.set(key, prompt ?? null);
    const { ptyId, sessionId, mostMode } = await launchWithTrust(key,
      {
        ...(delegated.has(key) ? { delegated: true } : {}),
        ...(back ? { bringBack: true } : {}),
        ...(runsAs === null ? {} : { harnessAgent: runsAs }),
        agent: session.agent,
        project: session.project,
        cwd: session.startIn ?? undefined,
        session: resume ?? undefined,
        token: session.token,
        prompt,
        model: commandModel(session.agent, session.model) ?? undefined,
        mode: mode ?? undefined,
        ...(most === null ? {} : { mostMode: most }),
        ...(effort === null ? {} : { effort }),
        ...(agentSettings === undefined ? {} : { agentSettings }),
        configDir: sessionDir(session),
        profile: session.profile ?? undefined,
        ...told,
        ...originOf(session),
        continues: takesOverFrom(key, resume) ?? undefined,
        name: rowName(session) ?? undefined,
        ...aboutOf(session, "terminal", resume),
        cols,
        rows,
      },
      (options) => core().spawn(options, (bytes) => {
        output(key, bytes.length, Date.now(), bullets?.(bytes) ?? false);
        onOutput(bytes);
      }),
    );
    session.following = false;
    if (started(key, ptyId, sessionId, effort, mostMode)) return true;
    // The row was closed while the process was coming up. Nothing owns it
    // now, so it must not be left running.
    core()
      .kill(ptyId)
      .catch(() => {});
    return false;
  } catch (error) {
    if (briefing !== null) briefingBack(key, briefing);
    if (error instanceof LiveRun) {
      if (!error.terminal) {
        failed(key, error.message);
        return false;
      }
      if (byKey(key) !== session) return false;
      session.following = hostOf(session.project) !== null;
      const shown = await tookUp(key, error.handle, false, cols, rows, onOutput);
      // The live terminal was not started with the prompt. A row left to
      // start a run of its own gives it to that run.
      const startsOwn = session.status === "dormant" && !takingUp.has(key);
      if (byKey(key) === session && session.prompt !== null && !startsOwn) {
        const unsent = session.prompt;
        session.prompt = null;
        if (unsent.trim() !== "") unsentTo(key, [unsent]);
      }
      return shown === true;
    }
    // A conversation held where it went back is not resumed in a terminal
    // without the user's say: the row says so, and offers to open it as a
    // conversation, which goes on from that point.
    if (isHeld(error)) {
      heldAtStart.add(key);
      failed(key, String(error instanceof Error ? error.message : error).replace(/^held:\s*/, ""));
    } else failed(key, error instanceof Error ? error.message : String(error));
    return false;
  }
}

/**
 * The process is up. False when the row is already gone, which is the caller's
 * cue that nothing owns the pty it was just handed.
 */
export function started(
  key: string,
  ptyId: string,
  sessionId: string | null,
  effort: string | null = null,
  under: string | null = null,
): boolean {
  const session = byKey(key);
  if (session === null) return false;
  session.ptyId = ptyId;
  session.stoppedFrom = null;
  session.startedAt = Date.now();
  session.status = "running";
  const quiet = quietly.has(key);
  runUp(key);
  if (!quiet) changed(session);
  if (sessionId !== null) {
    earlierIdChanged(key, session.id, sessionId);
    session.id = sessionId;
    // A run in the mode kept for the conversation, or held to it, holds that
    // record until it ends.
    if (policyKept(session.agent, modeOf(sessionId)) === null) holdMode(sessionId, under);
    // A terminal that was given no effort runs at its settings'.
    keepRanOn(session, sessionId, effort);
    keepToken(session);
    identifiedZoom(key, sessionId);
    adopt(session.project, sessionId);
    wentOnAs(key, sessionId);
    // A conversation that went on from another goes by the row's name.
    keepName(session);
    rememberWorkflow(session);
    replayActivity(sessionId);
  }

  const early = claim(ptyId);
  if (early !== undefined) ended(early);
  return true;
}

export function failed(key: string, error: string) {
  const session = byKey(key);
  if (session === null) return;
  runUp(key);
  session.ptyId = null;
  session.status = "failed";
  session.error = String(error);
  changed(session);
}

/** The rows whose terminal start the core refused, their conversation
    being held at the point it went back to. */
const heldAtStart = new SvelteSet<string>();

/** Whether a row's terminal start was refused for its conversation being
    held at the point it went back to. */
export function refusedAsHeld(key: string): boolean {
  return heldAtStart.has(key);
}

/** The rows whose next terminal start brings back what their conversation
    went back on, the user having agreed: a core that holds a conversation
    at the point it went back to refuses that start otherwise. */
const bringingBack = new Set<string>();

/** The user agreed that the row's next start in a terminal brings back what
    its conversation went back on. */
export function bringBack(key: string) {
  bringingBack.add(key);
}

/** The conversation each closed row's run had, by its pty, until that run
    is heard to end. */
const closedRuns = new Map<string, string>();
/** The ptys of rows that close once their stop is answered. */
const stoppingRows = new Set<string>();

/** The exit of an agent that shut down on a hang-up, as Claude Code does:
    128 and the signal's number. */
const HUNG_UP = 129;

/** Whether a terminal run ended by a shutdown of its own, on a quit or a
    hang-up, rather than killed: only then has its agent written down the
    mode it ran in. */
function shutDown(event: SessionEnded): boolean {
  return event.clean || event.code === HUNG_UP;
}

/**
 * A session ended on its own. Anything but a clean zero reads as a crash, and
 * nothing restarts by itself: a broken install would otherwise become a loop
 * that burns CPU and hides the actual error.
 *
 * False when no row here has or had that pty: the exit is someone else's,
 * or the spawn result has not landed yet.
 */
export function ended(event: SessionEnded): boolean {
  stoppedTerminal(event.id);
  const session = sessions.all.find(
    (candidate) => candidate.ptyId === event.id,
  );
  if (session !== undefined && stoppingRows.has(event.id)) {
    // Its row closes as soon as the stop is answered.
    closedRuns.delete(event.id);
    session.ptyId = null;
    if (session.id !== null) terminalEnded(session.id, shutDown(event));
    return true;
  }
  if (session === undefined) {
    // The run of a row closed while it went on.
    const id = closedRuns.get(event.id);
    if (id === undefined) return false;
    closedRuns.delete(event.id);
    terminalEnded(id, shutDown(event));
    return true;
  }
  session.ptyId = null;
  if (session.id !== null) terminalEnded(session.id, shutDown(event));
  // A run a reopen stopped goes on the other way, and its row never ends.
  if (runEnded(session.key)) return true;
  session.exitCode = event.code;
  session.stoppedFrom = elsewhere(event.by);
  session.status = event.clean ? "exited" : "crashed";
  // Only an exit the user did not request is news.
  session.working = false;
  changed(session);
  if (!event.stopped) unseen(session);
  // The transcript is complete now, so the history it belongs in has moved.
  loadHistory(session.project);
  return true;
}

/** Closes a row for good, stopping it first if it is still going. */
/** Takes a session out of ours: from then on it is listed with the ones
    from outside, behind the fold, still there to resume. Archived, it
    leaves the account; with `archived` false, as for a session the
    workbench put away, it stays there. */
export function disown(project: string, id: string, archived = true) {
  if (!isMine(project, id)) return;
  sessions.mine[project] = (sessions.mine[project] ?? []).filter(
    (mine) => mine !== id,
  );
  scheduleSessionStoreMirror(["mine"]);
  if (sessions.tokens[id] === undefined) lift(id);
  persistSessionStoreChange(project, { op: "disown", project, id });
  const token = sessions.tokens[id]?.token;
  if (archived && token !== undefined && !sessions.all.some((row) => row.token === token)) sessionsGone([token]);
}

/** Releases the homes of sessions archived or pruned on this machine. */
function sessionsGone(tokens: string[]) {
  core()
    .accountSessionsGone(tokens)
    .catch(() => {});
}

/** Who hears that a session, or a project with `project:` before its
    path, has gone: the editor, which lets its tabs go. */
let goneHandler: ((owner: string) => void) | null = null;

export function onOwnerGone(handler: ((owner: string) => void) | null) {
  goneHandler = handler;
}

/** A session or a project's own place has gone. */
export function ownerGone(owner: string) {
  goneHandler?.(owner);
}

/** What stops an integrated session's agent, which has no pty to kill. */
let stopIntegrated: (session: Session) => Promise<void> | void = () => {};

export function onIntegratedClose(handler: (session: Session) => Promise<void> | void) {
  stopIntegrated = handler;
}

let closing: (session: Session) => void = () => {};

/** Who hears that a row is about to close, while it still says how it
    stood: the conductor, which remembers why a session it started is no
    longer open. */
export function onClosed(handler: ((session: Session) => void) | null) {
  closing = handler ?? (() => {});
}

/** Whether an integrated row's run is being started again: such a row is
    not reopened the other way until its next run is up. */
let startingAgain: (key: string) => boolean = () => false;

export function onStartingAgain(handler: (key: string) => boolean) {
  startingAgain = handler;
}

/** What has the core stop an integrated session's run before its row
    closes, and answers whether it did. */
let stopIntegratedFirst: (session: Session) => Promise<boolean> = async () => true;

export function onIntegratedStopFirst(handler: (session: Session) => Promise<boolean>) {
  stopIntegratedFirst = handler;
}

/** Hears of each row that resumes a past conversation. */
let resumed: (session: Session, id: string) => void = () => {};

export function onResumed(handler: (session: Session, id: string) => void) {
  resumed = handler;
}

/** Hears of each new session the user starts in a project. */
let startedNew: (session: Session) => void = () => {};

export function onStartedNew(handler: (session: Session) => void) {
  startedNew = handler;
}

export function userStarted(session: Session) {
  startedNew(session);
}

/** The rows whose stop the core has been asked for and has not answered.
    Nothing is sent to one, since its run would not take it. */
const stopsAsked = new SvelteSet<string>();

export function isStopping(key: string): boolean {
  return stopsAsked.has(key);
}

/** What stops an integrated session's agent and keeps its row, whose run
    then ends as any run does. */
let haltIntegrated: (session: Session) => void = () => {};

export function onIntegratedHalt(handler: (session: Session) => void) {
  haltIntegrated = handler;
}

/** The rows being reopened the other way, from the stop of their run until
    the next run is up. Such a row is live throughout: the end of the run
    that was stopped never shows on it, and what watches how a session is,
    such as the wait of the session that started it, passes it over until
    the next run is up. */
const reopening = new SvelteSet<string>();

/** Whether the row is being reopened the other way. */
export function reopeningRow(key: string): boolean {
  return reopening.has(key);
}

/** The rows being moved the other way because their agent's setting was
    switched, until the next run is up. Nothing the row says has changed,
    so such a move keeps its place in the list and its time. */
const quietly = new SvelteSet<string>();

/** Whether the row is being moved by its agent's setting rather than by
    the user's hand. */
export function movingBySetting(key: string): boolean {
  return quietly.has(key);
}

/** The next run of a row is up, or did not start: a reopen of it is over. */
export function runUp(key: string) {
  reopening.delete(key);
  quietly.delete(key);
}

/** What a reopen does once the run it stopped has ended, by the row's key. */
const endings = new Map<string, () => void>();

/** How long a reopen waits for the run it stopped to end. A run still
    there by then is left as it was, and the reopen given up. */
const REOPEN_WAIT = 20_000;

/** How far apart the presses of Ctrl+C that quit a terminal are: each comes
    before the one that asks again lapses. */
const QUIT_GAP = 300;

/** The run of a row has ended. True when a reopen stopped it, which then
    swaps the row over at once, inside the end, so nothing that watches the
    row sees it end. */
export function runEnded(key: string): boolean {
  const done = endings.get(key);
  endings.delete(key);
  done?.();
  return done !== undefined;
}

/**
 * The way a row can be reopened the other way: integrated for a terminal
 * session whose agent can run so, a terminal for an integrated one. Null
 * where it cannot be: its agent runs one way only, its conversation's id
 * is not known yet, a start, a reopen or a start again of it is on its
 * way, or it waits on the user's word about a workflow it lost.
 */
export function otherWayFor(session: Session): SessionKind | null {
  if (session.id === null || !canIntegrate(session.agent)) return null;
  if (session.status === "starting" || session.workflowLost !== null || reopening.has(session.key)) return null;
  if (startingAgain(session.key)) return null;
  return session.kind === "terminal" ? "integrated" : "terminal";
}

/** Whether the agent is at work in the session, or waits on the user in
    the middle of a turn: what reopening it would stop. */
export function midTurn(session: Session): boolean {
  return isLive(session) && (session.working || session.needs !== null);
}

/**
 * Reopens a session the other way: a terminal session as a conversation,
 * a conversation in a terminal. Its run is stopped, and once that has
 * ended the same conversation resumes the other way in the same row, with
 * its token, its name, its place, its shells and the sessions it started.
 * The row is live throughout, so neither the user nor a session that
 * started it hears of an end. A row left from the last quit only changes
 * the way it will start. False when the run did not stop in time: the row
 * is left as it was.
 *
 * Reopened by the user's hand, the row runs its own way from then on where
 * that is not its agent's setting, and follows the setting again where it
 * is. Moved `bySetting`, it goes on following the setting, and keeps its
 * time and its place in the list.
 */
export async function reopenOtherWay(key: string, bySetting = false): Promise<boolean> {
  const session = byKey(key);
  if (session === null) return false;
  const to = otherWayFor(session);
  if (to === null) return false;
  reopening.add(key);
  if (bySetting) quietly.add(key);
  if (session.status !== "running") {
    swap(session, to, bySetting);
    return true;
  }
  const stopped = await stopRun(session, () => {
    const row = byKey(key);
    if (row !== null) swap(row, to, bySetting);
  });
  if (!stopped) {
    runUp(key);
    // What the user agreed to was for this reopen.
    bringingBack.delete(key);
  }
  return stopped;
}

/** Capture the starter before the link moves to the earlier id. */
export function prepareWholeResume(session: Session, from: string) {
  if (starterOf(session.key) !== null) session.detached = false;
  wholeNext(session.key);
  session.resumedFrom = from;
}

/**
 * Starts a terminal row that went on from its notes on the whole of the
 * conversation it went on from, as the user asked from its menu. Its run
 * is quit as a reopen quits it, and the row waits as one left from the
 * last quit does, starting at once when it is on screen: it resumes that
 * conversation whole, read again in full. False when the run did not
 * stop in time.
 */
export async function resumeWholeTerminal(key: string, from: string): Promise<boolean> {
  const session = byKey(key);
  if (session === null || session.kind !== "terminal") return false;
  const restart = () => {
    const row = byKey(key);
    if (row === null) return;
    prepareWholeResume(row, from);
    earlierIdChanged(key, row.id, from);
    row.id = from;
    row.prompt = null;
    row.ptyId = null;
    row.working = false;
    row.needs = null;
    row.engaged = false;
    row.startedAt = null;
    row.error = null;
    row.exitCode = null;
    row.status = "dormant";
    runUp(key);
    changed(row);
  };
  if (session.status !== "running") {
    restart();
    return true;
  }
  reopening.add(key);
  const stopped = await stopRun(session, restart);
  if (!stopped) runUp(key);
  return stopped;
}

/** Makes a terminal row whose run has ended a row left to start, on the
    conversation it had, in its place and under its name. False for a row
    that has none, or whose run goes on. */
export function leftToStart(key: string): boolean {
  const row = byKey(key);
  if (row === null || row.kind !== "terminal" || row.id === null) return false;
  if (row.status !== "exited" && row.status !== "crashed") return false;
  row.title ??= knownName(row);
  row.resumedFrom = row.id;
  row.prompt = null;
  row.ptyId = null;
  row.working = false;
  row.needs = null;
  row.background = [];
  row.startedAt = null;
  row.error = null;
  row.exitCode = null;
  row.status = "dormant";
  return true;
}

/** Turns a row left from the last quit the way it is to start, as its
    agent's setting says: nothing runs behind it to stop. False for a row
    that is not left from the last quit, or already runs that way. */
export function turnDormant(key: string, to: SessionKind): boolean {
  const row = byKey(key);
  if (row === null || row.status !== "dormant" || row.kind === to || row.id === null) return false;
  swap(row, to, true);
  return true;
}

/** Turns a row whose run has ended, or that has none, the other way, to
    start again there on the same conversation. */
function swap(row: Session, to: SessionKind, bySetting: boolean) {
  heldAtStart.delete(row.key);
  if (!bySetting) row.ownWay = to !== kindFor(row.agent);
  // The conversation the stopped run had, which the other way lets go of:
  // the next run reads it back from the agent's own record.
  // A conversation nothing was said in has no record of its agent's to
  // resume from, and starts afresh the other way.
  const spoken = row.kind === "integrated" ? saidIn(row) : saidInTerminal(row);
  if (row.kind === "integrated") {
    stopIntegrated(row);
    hostQuestion(row, undefined);
    row.asksStarter = undefined;
  }
  // The row keeps the name it showed.
  if (spoken) row.title ??= knownName(row);
  row.kind = to;
  row.resumedFrom = spoken ? row.id : null;
  // The prompt a started session began with was given then, and is not
  // given again to the conversation that goes on.
  row.prompt = null;
  followsAgain(row.key);
  row.ptyId = null;
  row.working = false;
  row.needs = null;
  // What the stopped run left running in its background ended with it.
  row.background = [];
  row.engaged = false;
  row.startedAt = null;
  row.error = null;
  row.exitCode = null;
  row.exact = false;
  if (row.status === "dormant") runUp(row.key);
  else {
    renewToken(row);
    row.status = "starting";
  }
  if (!bySetting) changed(row);
}

/** Whether anything was said in an integrated row's conversation, as its
    conversation has it. */
let saidIn: (session: Session) => boolean = () => true;

export function onSaid(handler: (session: Session) => boolean) {
  saidIn = handler;
}

/** Whether anything was said in a terminal row's conversation: it was
    resumed, started with a prompt, or a turn of it was heard. Where no hook
    and no log of the agent's reports its turns, a line sent to it counts,
    since a short turn shows nothing in its output. */
export function saidInTerminal(row: Session): boolean {
  if (row.resumedFrom !== null || row.prompt !== null || row.turns > 0) return true;
  const reported = row.exact || hearsTurns(row.agent, row.project);
  return row.engaged && !reported;
}

/** Stops the row's run, and once it has ended, does `then` inside the end.
    False when it has not ended in time. */
function stopRun(session: Session, then: () => void): Promise<boolean> {
  const key = session.key;
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      endings.delete(key);
      resolve(false);
    }, REOPEN_WAIT);
    endings.set(key, () => {
      clearTimeout(timer);
      then();
      resolve(true);
    });
    if (session.kind === "integrated") haltIntegrated(session);
    else if (session.ptyId !== null) void quitTerminal(session, session.ptyId);
    else runEnded(key);
  });
}

/**
 * Ends a terminal session's process for a reopen. A harness that takes
 * presses to quit writes down state as it shuts down, as Claude Code does
 * the mode it runs in, which a resume reads back. It is quit as the user
 * would quit it, with Ctrl+C a press at a time, enough to stop a turn,
 * clear what is typed and quit, rather than killed: a kill on Windows
 * leaves it no time to. One still there after the presses is hung up on,
 * and any other is at once.
 */
async function quitTerminal(session: Session, pty: string) {
  const key = session.key;
  // This reopen's own wait, so a press never reaches another's run.
  const ours = endings.get(key);
  const waiting = () => ours !== undefined && endings.get(key) === ours;
  const presses = capsOf(session.agent).quitPresses;
  for (let press = 0; press < presses && waiting(); press++) {
    await core()
      .write(pty, "\x03")
      .catch(() => {});
    await new Promise((resolve) => setTimeout(resolve, QUIT_GAP));
  }
  if (!waiting()) return;
  core()
    .kill(pty)
    .catch(() => runEnded(key));
}

/** Tells the core a plugin's start is the plugin's no longer. */
async function letGoOf(project: string, request: string) {
  try {
    await core().pluginStartSettled(project, request, false);
  } catch {
    // A core that cannot be told keeps the start until its plugin goes.
  }
}

/** Whether the core refused a stop because the run has ended already. */
export function runGone(error: unknown): boolean {
  return /no such session/i.test(String(error));
}

/** Has the core stop a terminal row's agent. False when it goes on. */
async function stopTerminalFirst(session: Session): Promise<boolean> {
  const pty = session.ptyId;
  if (pty === null) return true;
  if (session.id !== null) closedRuns.set(pty, session.id);
  stoppingTerminal(pty, session.token);
  stoppingRows.add(pty);
  try {
    await core().kill(pty);
  } catch (error) {
    // Null once its end was heard.
    if (session.ptyId !== null && !runGone(error)) {
      stoppedTerminal(pty);
      closedRuns.delete(pty);
      return false;
    }
    stoppedTerminal(pty);
    closedRuns.delete(pty);
  } finally {
    stoppingRows.delete(pty);
  }
  session.ptyId = null;
  return true;
}

/** Stops a session, whichever window started its run, and closes its row
    once the core has the stop. False when the stop failed: the run goes on
    and its row stands as it was. `closed` runs as the row goes, before
    anything is drawn without it. A stop asked for while one is on its way
    shares its answer. */
export async function stopSession(key: string, closed?: () => void): Promise<boolean> {
  const session = byKey(key);
  if (session === null) return true;
  const asked = stopsGoing.get(key);
  if (asked !== undefined) {
    const stopped = await asked;
    if (stopped) closed?.();
    return stopped;
  }
  const going = stopAndClose(session, closed);
  stopsGoing.set(key, going);
  try {
    return await going;
  } finally {
    stopsGoing.delete(key);
  }
}

/** The stops on their way, by row. */
const stopsGoing = new Map<string, Promise<boolean>>();

async function stopAndClose(session: Session, closed?: () => void): Promise<boolean> {
  const { key } = session;
  stopsAsked.add(key);
  try {
    const stopped = session.kind === "integrated" ? await stopIntegratedFirst(session) : await stopTerminalFirst(session);
    if (!stopped) return false;
  } finally {
    stopsAsked.delete(key);
  }
  session.following = false;
  close(key);
  closed?.();
  return true;
}

/** Closes a row of a session on another machine, which runs on there. */
export function closeHere(key: string) {
  const session = byKey(key);
  if (session) session.following = true;
  close(key);
}

/** Closes a row. Its shells go with it, unless they are kept for the row
    that takes its place: see `handOver`. A row closed stays on the account
    as ended, since it can be resumed from Earlier; one `pruned` off the
    list leaves it. */
export function close(key: string, keepShells = false, pruned = false) {
  const session = byKey(key);
  if (session === null) return;
  runUp(key);
  endings.delete(key);
  bringingBack.delete(key);
  startPrompts.delete(key);
  onStart.delete(key);
  // A lead's run is ended only once the core has its stop, since the core
  // keeps the run of a lead it still runs.
  const stopping = Promise.resolve(session.kind === "integrated" ? stopIntegrated(session) : undefined);

  takingUp.delete(key);
  if (session.ptyId !== null && session.following) {
    void core().ptyDetach(session.ptyId).catch(() => {});
    session.ptyId = null;
  } else if (session.ptyId !== null) {
    const ptyId = session.ptyId;
    // Its end, heard once the row has gone, still says whether the agent
    // wrote down the mode it ran in.
    if (session.id !== null) closedRuns.set(ptyId, session.id);
    // A kill that fails is a process that is already gone.
    stoppingTerminal(ptyId, session.token);
    core()
      .kill(ptyId)
      .catch(() => {
        stoppedTerminal(ptyId);
        closedRuns.delete(ptyId);
      });
    // Cleared before the row goes, so the terminal's own teardown does not
    // kill the same pty a second time on its way out. That teardown still
    // matters for the case it is there for: the whole pane going away with
    // sessions still live.
    session.ptyId = null;
  }

  const pulse = pulses.get(key);
  if (pulse?.quiet) clearTimeout(pulse.quiet);
  pulses.delete(key);
  rested.delete(key);
  bulleted.delete(key);
  const still = stills.get(key);
  if (still !== undefined) clearTimeout(still);
  stills.delete(key);
  interrupts.delete(key);
  answered.delete(key);
  worded.delete(key);
  if (session.id && session.detached !== undefined && hostOf(session.project) !== null) {
    const marks = { ...remoteDetached.get(session.project) };
    if (session.detached) marks[session.id] = session.token;
    else if (marks[session.id] === session.token) delete marks[session.id];
    remoteDetached.set(session.project, marks);
  }
  closing(session);
  // A plugin's start goes with its row. Closed for good, the core lets go
  // of it as well, so the plugin can send its session nothing more; a row
  // closed for one that takes its place hands its start on.
  const plugin = forgetPluginStart(key);
  if (plugin !== null && !keepShells) void letGoOf(plugin.project, plugin.request);
  // A lead's row closed for good ends its team's run, so its holds lift;
  // a row closed for one that takes its place keeps it, and so does a
  // row whose token another row still answers to, as a row resumed from
  // history beside one that stopped does: that run goes on there. A
  // failure leaves the run as it was, for the user to end.
  const heldElsewhere = sessions.all.some((row) => row.key !== key && row.token === session.token);
  if (pruned && !heldElsewhere && session.token !== "") sessionsGone([session.token]);
  if (!session.following && !keepShells && !heldElsewhere && session.kind === "integrated" && session.token !== "")
    void stopping
      .then(() => core().runEnd(session.project, session.token))
      .catch(() => {});

  // The browser tabs opened for the session go with the row.
  void closeOwner({ kind: "session", key });
  earlierRowGone(key);
  // A row closed for one that takes its place hands its place in the order
  // on, by the token.
  if (!keepShells && !heldElsewhere) forgetSeen(session.token);

  const at = sessions.all.indexOf(session);
  sessions.all.splice(at, 1);
  // The row is gone, so its transcript is history again.
  if (session.id !== null) loadHistory(session.project);
  ownerGone(key);

  // Closing the session on screen selects none: the pane shows its empty
  // state. Putting another row on screen would wake it if it was left from
  // a quit, resuming a past session the user did not ask for. Closing any
  // other row leaves what is on screen as it is.
  if (sessions.active === key) sessions.active = null;
  // The shells opened beside the session go with the row.
  if (!keepShells) void closeShells(key);
}

/** Moves the row `key` to `at` among the rows, as a row that takes the
    place of a closed one stands where that one stood. */
export function placeAt(key: string, at: number) {
  const from = sessions.all.findIndex((session) => session.key === key);
  if (from < 0) return;
  const [row] = sessions.all.splice(from, 1);
  sessions.all.splice(Math.min(Math.max(at, 0), sessions.all.length), 0, row);
}

export function closeProject(project: string) {
  for (const session of forProject(project)) close(session.key);
}

/**
 * Whether opening this project should start a session without being asked.
 *
 * Only when it has none at all. A project you return to keeps the sessions it
 * had, and a session that stopped stays stopped until you say otherwise.
 */
export function statusMessage(session: Session): string {
  const waitingOn = session.status === "dormant" && takingUp.has(session.key) ? hostOf(session.project) : null;
  if (waitingOn !== null)
    return `Reconnecting to ${machineName(waitingOn)}. The session keeps running there.`;
  if ((session.status === "exited" || session.status === "crashed") && session.stoppedFrom)
    return `Stopped from ${session.stoppedFrom}.`;
  switch (session.status) {
    case "dormant":
      return undecided.has(session.key) ? UNDECIDED[undecided.get(session.key)!] : (unprompted(session)
        ? "It was never prompted, so it has no conversation to resume: a new one starts when selected."
        : "Starts when selected.");
    case "starting":
      return "Starting…";
    case "running":
      return "Running.";
    case "exited":
      return unprompted(session)
        ? "The session ended before its first prompt, so it has no conversation to resume."
        : "The session ended.";
    case "crashed":
      return session.exitCode === null
        ? "The session was stopped."
        : `The session exited with code ${session.exitCode}.`;
    case "failed":
      return session.error ?? "The session could not be started.";
  }
}

/** Whether a terminal row has no id because it was never prompted, as a
    harness whose id comes with the first prompt leaves it. */
export function unprompted(session: Session): boolean {
  return session.id === null && session.kind === "terminal" && idComesWithPrompt(session.agent);
}

/** The word shown in the pane header. */
export function statusLabel(session: Session | null): string {
  if (session === null) return "no session";
  if (isStopping(session.key)) return "stopping";
  // A session whose workflow is lost has not started: it waits on the
  // user to say how it goes on.
  if (session.workflowLost !== null) return "waiting for your choice";
  switch (session.status) {
    case "dormant":
      return undecided.has(session.key) ? "was open, not started" : "was open, starts when selected";
    case "starting":
      return "starting";
    case "running":
      if (session.needs === "permission") return "needs permission";
      if (session.needsUser) return "asks you";
      // At rest is idle where the app knows the turn ended: an integrated
      // session's events say so, and so do the hooks of a terminal session
      // they report the turns of. Where activity is guessed, it is running.
      return session.working
        ? "working"
        : session.unread
          ? "waiting for you"
          : restIsTold(session)
            ? "idle"
            : "running";
    case "exited":
      return "ended";
    default:
      return "stopped";
  }
}

/**
 * Claude Code activity, read off the pty. Codex uses rollout turn events.
 *
 * An agent at work streams: its spinner and its text keep bytes flowing for
 * seconds on end. An agent waiting shows a still screen, give or take a
 * redraw, and a redraw is one burst: a footer's clock ticking over, a
 * status line changing. So "working" is more than a redraw's worth of bytes
 * in each of three seconds running, and "waiting" is two seconds after the
 * last such second, a redraw or two in them notwithstanding. Nothing counts until the agent has been sent a line or a
 * minute has passed since it came up: an agent starting draws plenty, its
 * spinner while it connects most of all, and none of it is work. A session
 * that goes quiet while nobody is looking at it, or rings for attention,
 * is unread until someone does.
 *
 * An idle agent keeps house by itself: Claude Code writes a recap of the
 * conversation while the user is away and compacts a long one before its
 * cache expires, each under a spinner for seconds on end. What it draws for
 * a turn of its own, a reply or a call to a tool, comes after a bullet; a
 * recap and a compaction draw none of their own. So once the user has read
 * a session at rest, a spell of output nobody sent a line for is work only
 * when it draws a bullet. That holds only in a terminal whose turns have
 * been seen to draw one: anywhere else every such spell is work, so that a
 * Claude Code drawing some other glyph loses no turn. What output cannot
 * tell apart: a recap or compaction that moves the conversation on a full
 * screen draws the bullets already on it again, and is taken for work, and
 * a turn with less than three seconds of output is never seen. The hooks
 * report every turn, one the agent starts by itself included.
 */

/** The bullet Claude Code draws before what it says or does in a turn:
    one glyph on macOS and another elsewhere, in UTF-8. */
const BULLETS = [
  [0xe2, 0x8f, 0xba],
  [0xe2, 0x97, 0x8f],
];

/** Whether a chunk of a terminal's output draws a turn's bullet, as Claude
    Code draws it. */
export function drawsTurn(bytes: Uint8Array): boolean {
  for (let at = 0; at + 2 < bytes.length; at++) {
    if (bytes[at] !== 0xe2) continue;
    for (const [, second, third] of BULLETS)
      if (bytes[at + 1] === second && bytes[at + 2] === third) return true;
  }
  return false;
}

/** Watches one terminal's output for a turn's bullet. A read of the pty
    may cut the glyph in two, so each chunk is looked at together with the
    last two bytes of the one before it. */
export function bulletWatch(): (bytes: Uint8Array) => boolean {
  let tail = new Uint8Array(0);
  return (bytes) => {
    const seam = new Uint8Array(tail.length + Math.min(2, bytes.length));
    seam.set(tail);
    seam.set(bytes.subarray(0, 2), tail.length);
    tail = bytes.length >= 2 ? bytes.slice(-2) : seam.slice(-2);
    return drawsTurn(seam) || drawsTurn(bytes);
  };
}

/** Quiet this long after output is the agent waiting. */
export const QUIET_MS = 2000;
/** With the hooks saying, quiet this long after the user's Escape or
    Ctrl+C while they say working is the turn having ended without them:
    stopping a turn fires no hook. Without such a key a still screen ends
    nothing: an agent at work on a long command, or thinking, draws only
    its spinner's clock for minutes on end. */
export const QUIET_EXACT_MS = 5000;
/** Output within a second below this is a redraw, not work. */
export const WORK_BYTES = 256;
/** Seconds running with more than a redraw each before it is work. */
export const WORK_WINDOWS = 3;
/** How long after the process comes up its output is start-up, not work,
    unless the user has sent it a line. */
export const GRACE_MS = 60_000;
const WINDOW_MS = 1000;

interface Pulse {
  bytes: number;
  windowStart: number;
  /** Windows before this one that were busy, without a quiet one between. */
  run: number;
  quiet: ReturnType<typeof setTimeout> | null;
  /** Whether this spell of output has drawn a turn's bullet, counting the
      second just before it. */
  said: boolean;
  /** Whether this second has drawn one. */
  saidNow: boolean;
}

const pulses = new Map<string, Pulse>();

/** The sessions whose turns have been seen to draw a bullet, by the row's
    key: in these alone a spell of output without one is housekeeping. */
const bulleted = new Set<string>();

/** The sessions the user has read at rest, neither working nor asking,
    with nothing new from the agent since, by the row's key. A reminder of
    what was read, an idle notice or a bell after a stop, marks none of
    them. */
const rested = new Set<string>();

function atRest(session: Session): boolean {
  return !session.working && session.needs === null;
}

/** The agent, or someone speaking to it, has done something new: what the
    user read of it is no longer all there is. What the run a reopen stops
    does on its way out is not new. */
function stirred(session: Session) {
  if (reopening.has(session.key)) return;
  rested.delete(session.key);
}

/** Whether the session is the one on screen, in a window that is looked at. */
export function isViewed(session: Session): boolean {
  return attention.focused && sessions.active === session.key;
}

/** When the user last pressed a key in each session's terminal, by the
    row's key. */
const pressed = new Map<string, number>();
/** The last two characters of the user's keys in each session's terminal,
    by the row's key: whether the last was an Enter that sends the line. */
const lastKeys = new Map<string, string>();
/** The sessions whose terminal the user's keys may have left words in, by
    the row's key: typed into since the agent last took a line in, as its
    prompt hook says, or since Ctrl+C emptied the line. Enter is no sign the
    line went: Ctrl+J, a backslash before Enter and Alt+Enter each add a
    newline to the agent's input, Ctrl+U empties only the current line of
    several, and a command such as /config opens a panel the next keys
    would answer, with no prompt hook for any of them. */
const drafts = $state<Record<string, true>>({});
/** The sessions whose terminal line holds words the user typed, by the
    row's key: Ctrl+C there empties the line, and stops no turn. Narrower
    than a draft, which any key may leave: only printable keys count. */
const worded = new Set<string>();

/** What a terminal sends on its own, which is no key of the user's: focus
    going in or out, and the mouse. */
// eslint-disable-next-line no-control-regex
const REPORT = /^\x1b\[(?:I|O|M|<)/;
/** The terminal's replies to what the agent asks of it, each sent whole:
    its attributes (`ESC[?1;2c`), status (`ESC[0n`), cursor position
    (`ESC[1;1R`), window size (`ESC[8;24;80t`), keyboard flags
    (`ESC[?0u`), a mode (`ESC[?2004;1$y`), and a setting, its version or a
    colour (DCS and OSC). Claude Code asks for its attributes as it starts,
    and Codex for its cursor as it starts and on every resize. No key sends
    any of these but Ctrl+F3, in the shape of a cursor report, which is
    taken for one and so holds no wake. */
const REPLY =
  // eslint-disable-next-line no-control-regex
  /^(?:\x1b\[[?>=]?[\d;]*[cnRt]|\x1b\[\?[\d;]*u|\x1b\[\??[\d;]*\$y|\x1bP[^\x1b]*\x1b\\|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\))+$/;
/** Ctrl+C, which empties the agent's input or closes what it has open. */
const EMPTIES = "\x03";
/** The keys that stop the turn an agent in a terminal is taking, sent
    alone: Escape and Ctrl+C. */
const INTERRUPTS = new Set(["\x1b", "\x03"]);
/** What answers a prompt in a terminal: anything with an Enter, a key of
    its own such as the number of a choice, or Escape, its No. The arrows
    and Tab only move in it. */
// eslint-disable-next-line no-control-regex
const ANSWERS = /[\r\n]|^(?:\x1b|[^\x00-\x20\x7f])$/u;

/** The user typed into a pty. A line sent is the agent spoken to: from
    then on what it writes back can be work. A key while the agent asks
    for a permission answers that prompt, and leaves nothing on the line:
    the window hears no hook when the prompt closes, so the keys after it,
    once the agent is seen at work again, are the line's as ever. Escape, or
    Ctrl+C on an empty line, while the hooks say a turn runs may stop it,
    which no hook reports: from that key on, the screen going still ends
    the turn. Ctrl+C with words on the line only empties it. At Claude
    Code's permission prompt Escape is its No, which stops the turn the
    same way; a digit or Enter may be a yes or a no, and the screen says
    which once it is still. */
export function typed(ptyId: string, data: string) {
  const session = sessions.all.find((candidate) => candidate.ptyId === ptyId);
  if (session === undefined) return;
  if (REPORT.test(data) || REPLY.test(data)) return;
  if (data.includes("\r") || data.includes("\n")) {
    userWrote(session.key);
    session.engaged = true;
    spoke(session.key);
    stirred(session);
    // A line sent is the user's activity, which a slash command is too
    // though the agent fires no prompt hook for it.
    if (session.needs === null && (worded.has(session.key) || /\S/u.test(data))) {
      touched(session);
      usedOnScreen(session.token);
    }
  }
  if (session.needs !== null && ANSWERS.test(data)) usedOnScreen(session.token);
  pressed.set(session.key, Date.now());
  const hooked = session.exact && capsOf(session.agent).turnSource === "hooks";
  if (hooked && session.needs === "permission") {
    if (data === "\x1b") interrupts.add(session.key);
    else answered.add(session.key);
    stillLater(session);
  } else if (
    hooked &&
    INTERRUPTS.has(data) &&
    !(data === EMPTIES && worded.has(session.key)) &&
    session.working &&
    session.needs === null &&
    !session.delegated
  ) {
    interrupts.add(session.key);
    stillLater(session);
  }
  if (session.needs !== null) return;
  // Words typed are on the line until Ctrl+C empties it or an Enter that
  // sends takes it in; Escape, the arrows and a paste's brackets are none.
  const before = lastKeys.get(session.key) ?? "";
  if (data === EMPTIES || (data === "\r" && !before.endsWith("\\"))) worded.delete(session.key);
  // eslint-disable-next-line no-control-regex
  else if (/[^\x00-\x1f\x7f]/u.test(data.replace(/\x1b(?:\[[\d;?]*[~A-Za-z]|O.|.)?/g, "")))
    worded.add(session.key);
  lastKeys.set(session.key, ((lastKeys.get(session.key) ?? "") + data).slice(-2));
  if (data.endsWith(EMPTIES)) delete drafts[session.key];
  else drafts[session.key] = true;
}

/** The workbench typed a line into a pty and sent it, as `send` does: the
    agent has been spoken to, by no key of the user's, and how its last
    turn ended no longer says it is idle. A line that sets off no prompt
    hook, a command such as /config, leaves that unknown until a turn of
    the agent's ends. */
export function spokenTo(ptyId: string) {
  const session = sessions.all.find((candidate) => candidate.ptyId === ptyId);
  if (session === undefined) return;
  session.engaged = true;
  spoke(session.key);
  session.turnEnd = null;
  stirred(session);
}

/** The agent in a terminal took a line in, as its prompt hook says. The
    user's keys have left nothing on its line when the last of them was an
    Enter that sends, not one after a backslash or Escape, which adds a
    newline. */
function tookLine(key: string) {
  const last = lastKeys.get(key);
  // eslint-disable-next-line no-control-regex
  if (last === undefined || (last.endsWith("\r") && !/[\\\x1b]\r$/.test(last))) delete drafts[key];
  worded.delete(key);
}

/** Whether the user's keys may have left words on a session's terminal
    line that they have not sent. */
export function drafting(key: string): boolean {
  return drafts[key] === true;
}

/** Words the workbench typed into a session's terminal are on its line
    unsent: a draft, as the user's own words are, until the agent takes a
    line in or Ctrl+C empties it. */
export function leftOnLine(key: string) {
  drafts[key] = true;
}

/** How long until the user's keys in a session's terminal have been still
    for `quiet` milliseconds: nothing once they have. */
export function keysStillIn(key: string, quiet: number, now = Date.now()): number {
  const at = pressed.get(key);
  return at === undefined ? 0 : Math.max(0, at + quiet - now);
}

/** Bytes arrived for a session, and whether they draw a turn's bullet. */
export function output(key: string, bytes: number, now = Date.now(), said = false) {
  const session = byKey(key);
  if (session === null) return;
  // A harness whose turns are read from its own log reports their
  // boundaries there. Output is only needed to notice activity after a
  // permission request.
  if (capsOf(session.agent).turnSource === "log" && session.needs === null) return;
  if (!session.exact && !session.engaged) {
    if (session.startedAt === null || now - session.startedAt < GRACE_MS)
      return;
    session.engaged = true;
  }
  const pulse = counted(key, bytes, now);
  // This second holds more than a redraw. Only such a second says anything:
  // a footer ticking over or a cursor blinking under a still screen is a
  // few bytes now and then, and holds nothing back.
  const work = pulse.bytes >= WORK_BYTES;
  if (session.exact) {
    // The hooks say when it starts and stops. Output still says two things
    // they do not: a permission was granted and the agent went on, and,
    // after the user's Escape or Ctrl+C, a turn they cut short is over,
    // which is the screen going still while the hooks still say working.
    // Without that key a still screen is the agent at work on something
    // that draws nothing but its spinner's clock.
    if (session.needs !== null && work) {
      session.needs = null;
      session.working = true;
      stirred(session);
      changed(session);
      touched(session);
    }
    if ((interrupts.has(key) || answered.has(key)) && session.working && work) stillLater(session);
    return;
  }
  if (said) {
    pulse.said = true;
    pulse.saidNow = true;
  }
  // Read at rest, the agent at work unasked is a turn of its own only once
  // it draws a turn's bullet, where its turns are known to; until then it
  // is keeping house.
  const turn = pulse.said || !rested.has(key) || !bulleted.has(key);
  if (work && pulse.run >= WORK_WINDOWS - 1 && !session.working && turn) {
    session.working = true;
    session.turns += 1;
    // What an earlier turn left is no longer the session's latest line.
    session.notice = null;
    stirred(session);
    changed(session);
    touched(session);
  }
  if (session.working && pulse.said) bulleted.add(key);
  if (!work) return;
  if (pulse.quiet !== null) clearTimeout(pulse.quiet);
  pulse.quiet = setTimeout(() => settle(key), QUIET_MS);
}

/** The bytes added to the second they fall in, and the second before
    closed: a busy one followed directly by this one extends the run, and a
    whole second of quiet between them ends it. */
function counted(key: string, bytes: number, now: number): Pulse {
  let pulse = pulses.get(key);
  if (pulse === undefined) {
    pulse = { bytes: 0, windowStart: now, run: 0, quiet: null, said: false, saidNow: false };
    pulses.set(key, pulse);
  }
  if (now - pulse.windowStart > WINDOW_MS) {
    const followed = now - pulse.windowStart < 2 * WINDOW_MS;
    const goesOn = followed && pulse.bytes >= WORK_BYTES;
    pulse.run = goesOn ? pulse.run + 1 : 0;
    // A spell ends at a quiet second, and what it drew with it, but for a
    // bullet in that second when the next follows at once.
    if (!goesOn) pulse.said = followed && pulse.saidNow;
    pulse.saidNow = false;
    pulse.bytes = 0;
    pulse.windowStart = now;
  }
  pulse.bytes += bytes;
  return pulse;
}

/** Starts, or starts over, the clock that ends a hooked session's turn
    as cut short once its screen has gone still after the user's Escape or
    Ctrl+C. */
function stillLater(session: Session) {
  const held = stills.get(session.key);
  if (held !== undefined) clearTimeout(held);
  stills.set(
    session.key,
    setTimeout(() => {
      stills.delete(session.key);
      const now = byKey(session.key);
      if (now === null || !now.exact) return;
      const key = now.key;
      const drawn = answered.has(key) ? screen(key, SCREEN_TAIL) : null;
      const stopped =
        interrupts.has(key) || (drawn !== null && interruptedOnScreen(drawn.split("\n")));
      interrupts.delete(key);
      answered.delete(key);
      if (!stopped || (!now.working && now.needs === null)) return;
      now.working = false;
      now.needs = null;
      now.turnEnd = "cut";
      changed(now);
      touched(now);
      unseen(now);
    }, QUIET_EXACT_MS),
  );
}

const stills = new Map<string, ReturnType<typeof setTimeout>>();
/** The hooked sessions the user pressed Escape, or Ctrl+C on an empty
    line, in while their hooks said a turn ran or at its permission prompt,
    by the row's key, until the next hook says what happened or the screen
    going still says the turn was stopped. */
const interrupts = new Set<string>();
/** The hooked sessions whose permission prompt the user answered with a
    key that may be a yes or a no, by the row's key, until the next hook
    says what happened or the still screen shows the turn stopped or not. */
const answered = new Set<string>();
/** How many of the last lines on a session's screen are read for the line
    Claude Code draws under a turn the user stopped. */
const SCREEN_TAIL = 16;

/** The agent went quiet: it is waiting, and unread unless watched stop. */
function settle(key: string) {
  const session = byKey(key);
  const pulse = pulses.get(key);
  if (pulse !== undefined) {
    pulse.quiet = null;
    pulse.bytes = 0;
    pulse.run = 0;
    pulse.said = false;
    pulse.saidNow = false;
  }
  if (session === null || !session.working) return;
  session.working = false;
  changed(session);
  touched(session);
  unseen(session);
}

let waiting: ((session: Session) => void) | null = null;

/** Who is told when a session starts waiting for the user: it was read,
    and something nobody saw has made it unread. */
export function onWaiting(handler: ((session: Session) => void) | null) {
  waiting = handler;
}

let turning: (session: Session) => void = () => {};

/** Who is told when a session's agent begins a turn, as its hooks or its
    events say. */
export function onTurn(handler: ((session: Session) => void) | null) {
  turning = handler ?? (() => {});
}

/** A session's agent began a turn: what ended the last one is past. */
export function beganTurn(session: Session) {
  session.asksStarter = undefined;
  session.turns += 1;
  session.failure = null;
  session.background = [];
  turning(session);
}

let directed: (session: Session) => boolean = () => false;

/** Who says whether another session answers for a session: one an
    orchestrator started is that session's to hear, and waits on the user
    only for a permission, which no agent can grant for it. */
export function onDirected(handler: ((session: Session) => boolean) | null) {
  directed = handler ?? (() => false);
}

/** Something happened that nobody saw: the session is unread until it is
    looked at. One already unread is still waiting, and is not news unless
    what happened is: an ask for a permission is, whatever came before it.
    A session another session answers for is unread for a permission and
    nothing else: a stop, an ending, a bell or a line left are its
    director's to hear. A reminder, a sign that only says again that the
    agent waits, marks nothing the user has read at rest since. Seen at
    rest, the session is read so. A row being reopened the other way takes
    no mark, and keeps what was read of it. */
function unseen(session: Session, asking = false, reminder = false) {
  if (reopening.has(session.key)) return;
  if (isViewed(session)) {
    if (atRest(session)) rested.add(session.key);
    return;
  }
  if (reminder && rested.has(session.key)) return;
  rested.delete(session.key);
  if (!asking && (session.asksStarter || directed(session))) return;
  // A mark the user made is no news to the user, so the first thing that
  // happens over it is, and brings its own line rather than the mark's.
  const mark = marks.get(session.key);
  const news = asking || !session.unread || (mark !== undefined && !mark.heard);
  if (mark !== undefined) {
    newsOverMark(session);
    mark.heard = true;
    marksChanged();
  }
  session.unread = true;
  if (!news) return;
  changed(session);
  waiting?.(session);
}

/** The agent wants the user, whatever else is going on: an integrated
    session asks, comes to rest after a turn, or ends. Heard in a focused
    window on this session, it needs no mark. */
export function rang(key: string) {
  const session = byKey(key);
  if (session === null) return;
  unseen(session);
}

/** A terminal rang its bell, or was sent a notification. While the agent
    works or asks it is news. At rest it may only say again that the agent
    waits, as Claude Code's idle notice does when it is set to ring: where
    the hooks report the agent's turns, a session read at rest since takes
    no mark from it. Without them it is news, as it may be the only sign of
    a turn too short for its output to show. */
export function belled(key: string) {
  const session = byKey(key);
  if (session === null) return;
  unseen(session, false, session.exact && atRest(session));
}

/** The user looked: the session is on screen in a focused window. A
    session the user marked unread while it was on screen, or that the
    restore put on screen unread, stays so until another is put on screen
    and it comes back. */
export function viewed(key: string) {
  if (markedOnScreen === key) return;
  const session = byKey(key);
  if (session === null) return;
  read(session);
  if (atRest(session)) rested.add(key);
}

/** The session is read: by a look, by Mark as read, or by the user
    writing to it. A mark on it ends, and so does its hold. */
function read(session: Session) {
  const saved = restoredWaiting.get(session.key);
  restoredWaiting.delete(session.key);
  if (session.unread) {
    session.seenTurn = knownActive(session) ?? saved?.turn ?? session.changedAt;
    changed(session);
  }
  session.unread = false;
  session.note = null;
  if (marks.delete(session.key)) marksChanged();
  letGo(session.key);
}

/** A row held on screen is no longer: it was read, or the user moved on. */
function letGo(key: string) {
  if (markedOnScreen === key) markedOnScreen = null;
}

/** A mark the user made: the line it put back under the name, while that
    line is still shown, and whether anything new has been announced over
    it since. */
interface Mark {
  restored: string | null;
  heard: boolean;
}

/** The sessions the user marked unread, by the row's key. A mark lasts
    while the user stays in the session or goes to another, and through
    whatever the agent, or a session directing it, does meanwhile. It ends
    when the user comes back to the session, writes to it, or marks it
    read. */
const marks = new Map<string, Mark>();
/** The session held on screen unread: one the user marked unread while it
    was on screen, or one the restore put there unread. It is held while it
    stays unread and until another session, or none, is put on screen.
    Looking at it meanwhile reads nothing. */
let markedOnScreen: string | null = null;

/** Something new comes over a mark: the line the mark put back is the
    mark's, not the agent's, and makes way for whatever line comes now. */
function newsOverMark(session: Session) {
  const mark = marks.get(session.key);
  if (mark === undefined || mark.restored === null) return;
  if (session.note === mark.restored) session.note = null;
  mark.restored = null;
  marksChanged();
}

/** The agent is about to leave a line, or say it is done, over a mark:
    the line the mark put back gives way first. */
export function lineComing(key: string) {
  const session = byKey(key);
  if (session !== null) newsOverMark(session);
}

/** The user wrote to the session: it is read, and a mark on it ends. */
export function userWrote(key: string) {
  const session = byKey(key);
  if (session !== null) {
    if (session.needsUser) hostQuestion(session, undefined);
    read(session);
  }
}

/** The session on screen is now this one, or none: a mark held on
    another is let go, so coming back to it reads it. Called whatever the
    window's focus, since leaving the window is not leaving the session. */
export function onScreenNow(key: string | null) {
  if (markedOnScreen !== key) markedOnScreen = null;
}

/** The user marks a session unread: drawn as one that went unread by
    itself, with the line it last showed under its name, and counted
    wherever unread sessions are, until the user next opens it. The user
    did it, so nothing is said of it: no notification and no chime. */
export function markUnread(key: string) {
  const session = byKey(key);
  if (session === null || session.unread) return;
  session.unread = true;
  const restored = session.note === null ? session.notice : null;
  if (restored !== null) session.note = restored;
  marks.set(key, { restored, heard: false });
  marksChanged();
  if (sessions.active === key) markedOnScreen = key;
}

/** The user marks a session read, as if it had been looked at. */
export function markRead(key: string) {
  const session = byKey(key);
  if (session === null) return;
  read(session);
  if (atRest(session)) rested.add(key);
}

/** Marks a session read, and hands back what makes it wait for the user
    again just as it did. */
export function readForNow(key: string): () => void {
  const session = byKey(key);
  if (session === null) return () => {};
  const { unread, note, notice, seenTurn, changedAt } = session;
  const mark = marks.get(key);
  const restored = restoredWaiting.get(key);
  const held = markedOnScreen === key;
  const wasRested = rested.has(key);
  markRead(key);
  return () => {
    const row = byKey(key);
    if (row === null) return;
    Object.assign(row, { unread, note, notice, seenTurn, changedAt });
    if (restored !== undefined) restoredWaiting.set(key, restored);
    if (!wasRested) rested.delete(key);
    if (held) markedOnScreen = key;
    if (mark === undefined) return;
    marks.set(key, mark);
    marksChanged();
  };
}

/** The host can have taken a reply and received a new question while
    this window was away. Rewording an unanswered question keeps its id. */
export function hostQuestion(session: Session, question: TurnQuestion | null | undefined, asked = false) {
  if (!question) {
    session.needsUser = undefined;
    session.questionId = undefined;
    session.questionTurn = undefined;
    session.questionTold = undefined;
    return;
  }
  const fresh = !session.needsUser || session.questionId !== (question.id ?? undefined);
  if (fresh) session.questionTold = false;
  if (fresh || (asked && !session.questionTold)) session.questionTurn = (session.questionTurn ?? 0) + 1;
  session.questionId = question.id ?? undefined;
  session.needsUser = shown(question.line);
}

/** A child leaves the line for its starter's next report. */
export function turnQuestion(session: Session, question: TurnQuestion) {
  if (reopening.has(session.key)) return;
  if (directed(session) || rowStarter(session) !== null) {
    session.asksStarter = shown(question.line);
    return;
  }
  hostQuestion(session, question, true);
  leaveLine(session, shown(question.line));
}

/** The line the row shows under the name, kept as its notice too. */
function leaveLine(session: Session, line: string) {
  session.note = line;
  session.notice = line;
}

/** A new turn begins: the line the last one left, and its notice, are
    stale. */
export function newTurnLine(session: Session) {
  session.asksStarter = undefined;
  session.note = null;
  session.notice = null;
}

/** The agent left a line for the row: shown under the name, and the row
    wants attention, until someone looks. A line the run a reopen stops
    leaves on its way out is not left for the user. */
export function noted(key: string, text: string) {
  const session = byKey(key);
  if (session === null || reopening.has(key)) return;
  newsOverMark(session);
  leaveLine(session, shown(text));
  unseen(session);
}

// Only the latest transition matters when identification catches up. The
// bound also covers hooks from sessions outside this window, and so does
// the age: a row learns its id within seconds of its start, so a
// transition older than that is a session run elsewhere, which a resume of
// it here must not take for news.
const pendingActivity = new Map<
  string,
  {
    kind: SessionEvent["kind"];
    note: string | null;
    cut: boolean;
    more: TurnEnding;
    at: number;
  }
>();

/** What a hook says beside a turn's end: the kind of error a failed turn
    ended on, and the tasks a stop left running in the background. */
export interface TurnEnding {
  error?: string | null;
  background?: string[];
  /** The permission mode the hook says the agent runs in. */
  mode?: string | null;
  /** The model the agent's log says its latest turn runs on. */
  model?: string | null;
}

/** How long a transition waits for its row to learn the session's id. */
export const PENDING_FOR = 30_000;

function replayActivity(sessionId: string) {
  const pending = pendingActivity.get(sessionId);
  pendingActivity.delete(sessionId);
  if (pending !== undefined && Date.now() - pending.at < PENDING_FOR)
    exact(sessionId, pending.kind, pending.note, pending.cut, pending.more);
}

/** A hook or rollout reports a turn transition. With a stop comes the
    first line of what the agent said, which the row takes when the agent
    left no line of its own through its notify tool, whether the user cut
    the turn short, and the tasks it left running. With a failed turn
    come the error's kind and the line the agent showed for it. */
export function exact(
  sessionId: string,
  kind: SessionEvent["kind"],
  note: string | null = null,
  cut = false,
  more: TurnEnding = {},
) {
  // An integrated session's state comes from its own events, and the
  // hooks that fire for it are left alone.
  if (sessions.all.some((candidate) => candidate.id === sessionId && candidate.kind === "integrated"))
    return;
  const session = sessions.all.find(
    (candidate) =>
      candidate.id === sessionId &&
      (candidate.status === "running" || candidate.status === "starting"),
  );
  if (session === undefined) {
    if (sessions.all.some((candidate) => candidate.id === sessionId)) return;
    pendingActivity.delete(sessionId);
    pendingActivity.set(sessionId, { kind, note, cut, more, at: Date.now() });
    if (pendingActivity.size > 256)
      pendingActivity.delete(pendingActivity.keys().next().value!);
    return;
  }
  session.exact = true;
  const pulse = pulses.get(session.key);
  if (pulse?.quiet) clearTimeout(pulse.quiet);
  pulses.delete(session.key);
  const still = stills.get(session.key);
  if (still !== undefined) clearTimeout(still);
  stills.delete(session.key);
  // The hooks have spoken since the user's Escape or Ctrl+C: what it did
  // is theirs to say.
  interrupts.delete(session.key);
  if (typeof more.mode === "string" && more.mode !== "") {
    // A mode the terminal switched to once its run had said the one it
    // began in narrows what the agent's next sessions begin in, and never
    // widens it. The mode it began in, whether its settings', one it fell
    // back to or one its starter gave it, is no switch at all.
    if (session.modeSeen !== null && session.modeSeen !== more.mode) narrowTo(session.agent, more.mode);
    session.modeSeen = more.mode;
  }
  // The model a terminal session's own picker or configuration left it on,
  // which its row and pane name in place of the one it was started with.
  if (typeof more.model === "string" && more.model !== "" && capsOf(session.agent).defaultModelOnly)
    session.runsOn = more.model;
  answered.delete(session.key);
  // The line a run that a reopen stops leaves on its way out is not left
  // for the user.
  const line = reopening.has(session.key) ? null : note;
  switch (kind) {
    case "prompt":
      session.working = true;
      session.needs = null;
      session.delegated = false;
      session.turnEnd = null;
      stirred(session);
      // Hooks also report prompts sent by Chord and by directors.
      // Only the input that sent a user's line reads the row.
      if (marks.has(session.key)) newsOverMark(session);
      // A new turn: whatever line the last one left is stale.
      newTurnLine(session);
      tookLine(session.key);
      changed(session);
      touched(session);
      beganTurn(session);
      break;
    case "stop":
      session.working = false;
      session.needs = null;
      session.delegated = false;
      // A turn a harness's log said the user cut short stays so, though its
      // stop hook calls the end a stop as well. Where the turns are heard
      // from the hooks, a stop after the screen went still on an Escape is
      // the agent's own end of the turn.
      session.turnEnd =
        cut || (session.turnEnd === "cut" && capsOf(session.agent).turnSource === "log") ? "cut" : "done";
      session.failure = null;
      session.background = (more.background ?? []).map(shown);
      changed(session);
      touched(session);
      newsOverMark(session);
      if (session.note === null && line !== null) leaveLine(session, shown(line));
      unseen(session);
      logUsage(session, "turn");
      break;
    case "failed":
      // An error ended the turn, a usage limit among them, and the agent did
      // not: it is waiting, and how it stopped is said for what it is.
      session.working = false;
      session.needs = null;
      session.delegated = false;
      session.turnEnd = "failed";
      session.failure = failureOf(more.error ?? null, line === null ? null : shown(line));
      session.background = [];
      changed(session);
      touched(session);
      newsOverMark(session);
      if (session.note === null && line !== null) leaveLine(session, shown(line));
      unseen(session);
      logUsage(session, "turn", { outcome: "failed" });
      break;
    case "delegated": {
      // The turn ended, and the next starts when the subagents report:
      // the session is working throughout, and nothing is waiting for the
      // user. The line the agent left says what it is waiting on.
      const idle = !session.working;
      session.working = true;
      session.needs = null;
      session.delegated = true;
      stirred(session);
      if (idle) {
        changed(session);
        touched(session);
      }
      newsOverMark(session);
      if (session.note === null && line !== null) leaveLine(session, shown(line));
      break;
    }
    case "permission": {
      const asking = session.needs !== "permission";
      session.working = false;
      session.needs = "permission";
      session.delegated = false;
      stirred(session);
      if (asking) {
        changed(session);
        touched(session);
      }
      unseen(session, asking);
      break;
    }
    case "idle": {
      // An agent waiting long enough to say so is not working, whatever
      // was last heard: its subagents are gone, or it never had any. Then
      // the notice ends a turn. Otherwise it only says again what a stop
      // said: Claude Code sends it a minute after a turn ends, and again a
      // minute after each recap or compaction it does while idle.
      const ends = session.working;
      if (ends) {
        session.working = false;
        changed(session);
        touched(session);
      }
      session.delegated = false;
      unseen(session, false, !ends);
      break;
    }
  }
}

/** How many sessions are waiting for the user. */
export function unreadCount(): number {
  return sessions.all.filter((session) => session.unread || session.needsUser).length;
}

/**
 * What a session is doing, as a group, in the order the palette lists
 * them. A session needs you when it is asking, or stopped, ended or rang while nobody was
 * looking; it is working while its dot breathes, which for an orchestrator
 * may be a started session's work, so the caller says what at work is;
 * the rest are active, which is live and idle, or dormant.
 */
export type StatusGroup = "needs" | "working" | "active";

export const STATUS_GROUPS: { id: StatusGroup; title: string }[] = [
  { id: "needs", title: "Needs you" },
  { id: "working", title: "Working" },
  { id: "active", title: "Active" },
];

export function groupOf(
  session: Session,
  atWork: (session: Session) => boolean = (candidate) => candidate.working,
): StatusGroup {
  if (session.unread || session.needsUser || session.needs === "permission") return "needs";
  if (isLive(session) && atWork(session)) return "working";
  return "active";
}

/** Every row, grouped by status and sorted within each group by when the
    row was last active, the latest first. A group with nothing in it is left
    out. */
export function byStatus(
  atWork?: (session: Session) => boolean,
): { id: StatusGroup; title: string; sessions: Session[] }[] {
  return STATUS_GROUPS.map((group) => ({
    ...group,
    sessions: sessions.all
      .filter((session) => groupOf(session, atWork) === group.id)
      .sort((a, b) => lastActive(b) - lastActive(a)),
  })).filter((group) => group.sessions.length > 0);
}

/** The sessions that need the user: those asking for a permission, and
    those that stopped, ended or rang while nobody looked. Askers come
    first, then the longest unchanged. The one on screen is included while
    it still needs the user. */
export function waitingOnYou(): Session[] {
  return sessions.all
    .filter((session) => groupOf(session) === "needs")
    .sort((a, b) => {
      const asking = Number(!!b.needsUser || b.needs === "permission") - Number(!!a.needsUser || a.needs === "permission");
      return asking !== 0 ? asking : a.changedAt - b.changedAt;
    });
}

/** The session after the one on screen in the order of `waitingOnYou`,
    wrapping round to the first. With the one on screen not among them it is
    the first. Null when none is left to go to. */
export function nextNeedingYou(): Session | null {
  const waiting = waitingOnYou();
  const at = waiting.findIndex((session) => session.key === sessions.active);
  const next = at === -1 ? waiting[0] : waiting[(at + 1) % waiting.length];
  return next === undefined || next.key === sessions.active ? null : next;
}

/** Test seam: the counter is module state and rows outlive a component. */
export function reset() {
  resetLogins();
  undecided.clear();
  ambiguous.clear();
  takingUp.clear();
  pendingActivity.clear();
  reopening.clear();
  quietly.clear();
  bringingBack.clear();
  onStart.clear();
  endings.clear();
  closedRuns.clear();
  stoppingRows.clear();
  pressed.clear();
  lastKeys.clear();
  for (const key of Object.keys(drafts)) delete drafts[key];
  for (const still of stills.values()) clearTimeout(still);
  stills.clear();
  interrupts.clear();
  answered.clear();
  worded.clear();
  for (const pulse of pulses.values()) {
    if (pulse.quiet !== null) clearTimeout(pulse.quiet);
  }
  pulses.clear();
  rested.clear();
  marks.clear();
  waitingBack.clear();
  restoringRows.clear();
  restoredWaiting.clear();
  waitingVersions.clear();
  markedOnScreen = null;
  bulleted.clear();
  sessions.all = [];
  sessions.active = null;
  sessions.history = {};
  readFrom.clear();
  readings.clear();
  refreshing.clear();
  stopHistoryClock();
  watched = () => [];
  loading.clear();
  flushSessionStoreMirror();
  sessions.mine = {};
  sessions.names = {};
  sessions.own = {};
  sessions.placeholders = {};
  sessions.tokens = {};
  sessions.quarantined = [];
  sessions.workflows = {};
  pending.clear();
  sessions.preferred = {};
  sessions.pastSessions = "forever";
  counter = 0;
  ordinals = {};
  dirtyMirror.clear();
  mirrorFlushScheduled = false;
  savedStarts.clear();
  recordedStarts = new Map();
  recordedLinks = new Map();
  startsRead = false;
  desktopDetachments.clear();
  remoteDetached.clear();
  resetSessionStore();
  resetExits();
}
