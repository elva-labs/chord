import { loginLabel, folderForAccount, resolveChoices } from "$lib/logins.svelte";
import { tick } from "svelte";
import { asksThere } from "$lib/accountThere";
import { ACTIONS, chordFor, describe, inMode, type ActionKey } from "$lib/keys.svelte";
import { keepInEarlier } from "$lib/earlier.svelte";
import { asWindowRow, destinationsOf, drawnUnder, listedInEarlier, standsInEarlier } from "$lib/putAway.svelte";
import { seenAt } from "$lib/seen.svelte";
import { elsewhere } from "$lib/elsewhere.svelte";
import { actionFor, type Action } from "$lib/keymap";
import {
  canPreview,
  collapseAll,
  effectiveView,
  files,
  matches,
  selectedEntry,
  setView,
} from "$lib/files.svelte";
import { ALL, activeAt, hostFor, machineGroups, needs, rowId } from "$lib/machineGroups";
import { movedAwayOf, movedHost } from "$lib/movedAway.svelte";
import { machineLabel, machineView, openListed, revealMachine } from "$lib/machineView.svelte";
import { hostOf, openNewProject } from "$lib/remote.svelte";
import {
  focusPane,
  layout,
  peekSessions,
  returnFocus,
  sessionsShown,
} from "$lib/layout.svelte";
import {
  accountLabel,
  accountToStart,
  hasAccounts,
  names,
  lastPicked,
  pickAccount,
} from "$lib/accounts.svelte";
import { installedAt, refreshHarnesses, HARNESSES, capsOf, harnessLabel, installed, isReady, profileBase, profileFile, profileNoun } from "$lib/harness.svelte";
import {
  pickedBefore,
  pickProfile,
  profilesKnown,
  profilesOf,
  profileToStart,
  profileToStartHeard,
  readProfiles,
} from "$lib/codexProfiles.svelte";
import { catalogName } from "$lib/modelCatalog.svelte";
import { chosenFor, defaultModelOf, modelToStart } from "$lib/lastChosen.svelte";
import { newQuickChat } from "$lib/quickChats.svelte";
import { core, type HarnessId } from "$lib/core";
import { openSettingsAt, openSetup } from "$lib/settings.svelte";
import { findSettings, type SettingEntry } from "$lib/settingsList.svelte";
import { wrapApplies } from "$lib/editor.svelte";
import { toggleWrap, wrap } from "$lib/wrap.svelte";
import {
  overrideOf,
  workflowGist,
  workflowNamed,
  workflowOf,
  workflows,
} from "$lib/workflows.svelte";
import {
  defaultAgent,
  hasName,
  historyLabel,
  lastActive,
  lastChanged,
  activeShown,
  byKey,
  turnAt,
  otherWay,
  openPast,
  everyPast,
  pastStarter,
  childSearchText,
  rowStarter,
  starterName,
  mainOrActive,
  removedHere,
  pickedForStart,
  loadMissingHistories,
  rowName,
  sessions,
  waitingOnYou,
  type HistoryEntry,
  type Session,
} from "$lib/sessions.svelte";
import { forgetSecret, heldBy } from "$lib/secrets.svelte";
import {
  bringForward,
  goTo,
  onScreen,
  pick,
  projectLabel,
  putInFront,
  resumeChat,
  revealPickedSession,
  startSession,
  watchRoot,
  workspace,
} from "$lib/workspace.svelte";
import { liveUnder } from "$lib/projects.svelte";
import { treeMadeFor } from "$lib/conductor.svelte";
import { startsIn } from "$lib/orchestratorFolder.svelte";
import { unfoldSessions } from "$lib/viewers.svelte";
import { reduced } from "$lib/motion";
import { chatRows, chats, isChat, isChatsFolder, pastChats } from "$lib/chats.svelte";
import { canGoBack, openBack } from "$lib/rewind.svelte";
import { moveHere } from "$lib/continuing.svelte";
import { moveCommand } from "$lib/moveCommands";
import { askTargets, moveTo, targetsFor, type Target } from "$lib/sending.svelte";
import { canFork, fork } from "$lib/forks.svelte";
import { compact } from "$lib/compact.svelte";
import { browser } from "$lib/browser.svelte";
import { paletteCommands, pickPluginCommand, type PluginCommand } from "$lib/pluginPalette.svelte";
import { agentByKey, allAgents, loadInstalled, agents } from "$lib/agents.svelte";
import { loadProjectTeams, teamMatches, teams, teamsFor, teamSummary } from "$lib/teams.svelte";
import { agentPickedIn, pickAgentIn, projectsPickedIn } from "$lib/sessionAgents.svelte";
import { canIntegrate, kindFor, onKindSwitched, type SessionKind } from "$lib/sessionKind.svelte";
import { pickWay, wayPickedIn, wayToStart } from "$lib/pickedWays.svelte";
import { switches } from "$lib/switches.svelte";
import { lead, workAs } from "$lib/integrated.svelte";

/**
 * The palette: one field over the workbench in two lists. Go to narrows the
 * sessions and the projects by what is typed, and commands narrows every
 * action the keys can do and the few that have no chord. A `>` typed first
 * in go to switches to commands.
 *
 * With nothing typed, go to lists the sessions in the order they were last
 * on screen, without the one that is, so the first is the one before it.
 * The ones not opened yet follow, one that asks first, and with them one put
 * away that is active again. One put away or closed is otherwise found by
 * typing alone, until it is opened again. A session is
 * listed with its state, its project and the time. A project is listed with how many sessions are live in it,
 * or when it was last used. An action is listed with its chord. Going to
 * the next session that needs you leads the commands, since it is what the
 * palette is opened for most.
 *
 * The plugins' commands for the project on screen follow the app's, each
 * with its plugin's name beside it and matched by that name too. A plugin
 * cannot take a label the app's commands use: a command that would read as
 * one of the app's is left out.
 *
 * The settings a query finds follow the commands under a heading of their
 * own, or come first where the query is in a setting's name and in no
 * command's. Picking one opens the settings at its row.
 *
 * A new session asks for the project when it is not known, then offers
 * one line: the session it would start, on the agent it used last, the way
 * it runs, in Chord or in a terminal, and the account the project runs
 * under, which Enter starts. Change, under it, asks the rest in steps in the
 * same field: the account when accounts are named, then how it runs: under
 * one of the workflows, the project's own first, or as one agent with no
 * workflow, in either of the two ways it can run. The way the line names is
 * where the cursor starts, and its row says why it is the one in use. A way
 * picked there is the project's from then on. The workflows are offered where
 * the project follows one, by its own choice or by the default for new
 * sessions, and only while agents and teams are off; while they are on, a
 * project that follows a workflow starts under it from the line of
 * defaults, and Change offers the agents to run alone. Codex alone then
 * asks which of the account's Codex profiles it runs under, where the
 * account has any. Each answer becomes a chip, and a step with nothing to
 * choose is not asked. The session starts on the last answer.
 *
 * As, under the defaults' line, asks which agent the session works as, or
 * which team it leads, while agents are switched on, and Enter on one of its
 * answers starts the session on the rest of the defaults. A session in Chord
 * starts as the agent last picked in the project, which the line names.
 * Agents and teams do not run in a terminal, so one picked where the line
 * starts a terminal starts in Chord that once, and nothing of it is kept.
 *
 * A new chat is a new session in the chats folder: the defaults' line
 * reads as the chat it starts, with no project to ask or show, and Change
 * asks the same questions after it.
 */

export type Mode = "move" | "goto" | "commands" | "new";

export type CommandId =
  | "new"
  | "newChat"
  | "newHere"
  | "newOther"
  | "open"
  | "newProject"
  | "goBack"
  | "moveTo"
  | "moveHere"
  | "fork"
  | "preview"
  | "source"
  | "wrap"
  | "collapseFolders"
  | "setup"
  | "welcome"
  | "forgetSecret";

/** An answer to one of the questions a new session asks. */
export type Step =
  | { kind: "project"; path: string }
  | { kind: "account"; account: string | null }
  /** The harness, and the way it runs. */
  | { kind: "agent"; agent: HarnessId; way: SessionKind }
  | { kind: "workflow"; workflow: string }
  | { kind: "profile"; profile: string | null }
  /** The agent the session works as, or the team it leads, or neither. */
  | { kind: "as"; agent: string | null; team: string | null };

export type StepKind = Step["kind"];

/** What is asked a step at a time. Who a session works as is asked by As
    alone. */
type AskedKind = Exclude<StepKind, "as">;

export type PaletteItem =
  | { kind: "target"; id: string; label: string; group: null; target: Target; token: string }
  | {
      kind: "attention";
      id: "attention";
      label: string;
      detail: string;
      waiting: number;
      chord: string;
      group: null;
    }
  | {
      kind: "listed";
      id: string;
      label: string;
      group: string;
      machine: string;
      project: string;
      when: string;
      waiting: boolean;
    }
  | {
      kind: "session";
      machine?: string;
      id: string;
      label: string;
      /** Nothing names it yet, so its label is "New session". */
      unnamed: boolean;
      group: string;
      session: Session;
      project: string;
      when: string;
    }
  | {
      /** A past chat, which picking resumes. */
      kind: "past";
      id: string;
      label: string;
      unnamed: boolean;
      group: string;
      transcript: HistoryEntry;
      /** The folder it ran in, and what to call it: "chat" for a chat. */
      path: string;
      project: string;
      when: string;
    }
  | {
      kind: "project";
      id: string;
      label: string;
      group: string;
      path: string;
      end: string;
    }
  | {
      kind: "command";
      id: string;
      label: string;
      group: null;
      command: CommandId;
      chord: string;
      /** The secret Forget forgets, by its name. */
      secret?: string;
      /** A line beside the label, such as the harness a session's command
          acts through. */
      detail?: string;
    }
  | {
      kind: "choice";
      id: string;
      label: string;
      group: string;
      step: Step;
      /** A line beside the label: what a workflow does. */
      detail: string;
      end: string;
      /** What is drawn before the label: an agent or a team. */
      icon?: "agent" | "team";
      /** The agent reads only. */
      lock?: boolean;
      /** It starts in Chord where the project's sessions start in a
          terminal, and only this one does. */
      once?: boolean;
    }
  | {
      kind: "action";
      id: string;
      label: string;
      group: null;
      action: ActionKey;
      chord: string;
    }
  | {
      /** A command a plugin put in the palette. */
      kind: "plugin";
      id: string;
      label: string;
      group: null;
      /** The plugin's name, drawn beside the label. */
      detail: string;
      command: PluginCommand;
    }
  | {
      /** A setting, which picking opens and never changes. */
      kind: "setting";
      id: string;
      label: string;
      group: string;
      /** The tab it is on. */
      detail: string;
      /** What it is set to. */
      end: string;
      setting: SettingEntry;
    }
  | {
      /** The session the defaults start, which Enter takes. */
      kind: "ready";
      id: "ready";
      label: string;
      group: null;
      /** The answers it starts on. */
      steps: Step[];
      /** What it runs on, as one line. */
      detail: string;
    }
  | {
      /** The way to the questions the defaults answered. */
      kind: "change";
      id: "change";
      label: string;
      group: null;
    }
  | {
      /** The way to the agent the defaults start as, which it names. */
      kind: "as";
      id: "as";
      label: string;
      group: null;
      detail: string;
      end: string;
      /** The session the defaults start asks no agent. */
      off: boolean;
    };

/** What picking an item leads to. The palette stays up on a step; it goes
    away before a command or a session is reached, so where the keyboard
    ends up is where it stays; and an action is the page's to perform. */
export type Outcome =
  | { type: "stay" }
  | { type: "close"; then: () => void }
  | { type: "perform"; action: Action };

const JUMP = ACTIONS.find(({ key }) => key === "session.attention")!;

export const ATTENTION_LABEL = JUMP.label;

export const SESSIONS = "Sessions";
export const LAST_SEEN = "Last seen";
export const NOT_OPENED = "Not opened yet";
export const CHATS = "Chats";
export const PROJECTS = "Projects";
export const SETTINGS = "Settings";
export const COMMANDS = "Commands";

interface ProjectScope {
  paths: string[];
  prepare: (path: string) => Promise<boolean>;
}

export const palette = $state({
  scope: null as ProjectScope | null,
  open: false,
  mode: "goto" as Mode,
  destination: null as { token: string; order: string[] } | null,
  query: "",
  /** The answers given so far to a new session's questions. */
  steps: [] as Step[],
  /** A new session in a known project offers its defaults as one line,
      until Change or typing asks the questions instead. */
  ready: false,
  /** On the defaults' line, As asks which agent alone. */
  as: false,
  /** The list a new session was asked for from, go to or the commands,
      and what was typed in it, which stepping back out of the new session
      opens again with the same text. */
  from: "commands" as "commands" | "goto",
  came: "",
  /** Counts every time a list is opened, so a palette still fading out from
      the last close takes the keyboard again. */
  opened: 0,
  /** The palette is closed and fading out, which it stays drawn for. */
  leaving: false,
});

/** How long the palette takes to fade out, in milliseconds. */
export const FADE = 110;

let leaveTimer: ReturnType<typeof setTimeout> | null = null;

function stopLeaving() {
  if (leaveTimer !== null) clearTimeout(leaveTimer);
  leaveTimer = null;
  palette.leaving = false;
}

export function openGoTo() {
  readPastForGoTo();
  palette.destination = null;
  palette.mode = "goto";
  palette.query = "";
  palette.steps = [];
  palette.ready = false;
  palette.as = false;
  palette.from = "commands";
  palette.came = "";
  palette.opened += 1;
  stopLeaving();
  palette.open = true;
}

export function openCommands() {
  palette.destination = null;
  palette.mode = "commands";
  palette.query = "";
  palette.steps = [];
  palette.ready = false;
  palette.as = false;
  palette.from = "commands";
  palette.came = "";
  palette.opened += 1;
  stopLeaving();
  palette.open = true;
}

/** The commands palette, for callers that only know there is one. */
export const openPalette = openCommands;

/** Puts the palette away and hands the keyboard back to the pane that had
    it. The palette stays drawn for the length of its fade, so the keyboard
    is not left to its removal. */
export function closePalette() {
  if (!palette.open) return;
  palette.scope = null;
  palette.open = false;
  returnFocus();
  if (reduced()) return;
  palette.leaving = true;
  leaveTimer = setTimeout(stopLeaving, FADE);
}

/** Test seam. */
export function resetPalette() {
  stopLeaving();
  palette.scope = null;
  palette.open = false;
  palette.destination = null;
  palette.mode = "goto";
  palette.query = "";
  palette.steps = [];
  palette.ready = false;
  palette.as = false;
  palette.from = "commands";
  palette.came = "";
}

/** The field changed. A `>` first in go to leaves it for commands, with
    the rest of what was typed. A new session's defaults with nothing to
    choose take no text. */
export function setQuery(text: string) {
  if (palette.mode === "goto" && text.startsWith(">")) {
    palette.mode = "commands";
    palette.query = text.slice(1);
    return;
  }
  if (palette.mode === "new" && palette.ready && stepsLeft(palette.steps).length === 0) return;
  palette.query = text;
}

/** When a project was last used: the latest of its sessions' changes and
    its past sessions, in milliseconds, or null when it has had none. */
export function lastUsed(path: string): number | null {
  const times = [
    ...sessions.all
      .filter((session) => session.project === path)
      .map((session) => lastActive(session)),
    ...(sessions.history[path] ?? []).map(
      (transcript) => turnAt(transcript),
    ),
  ];
  return times.length === 0 ? null : Math.max(...times);
}

/** A time as a row's end spells it: "now", or a count of minutes, hours,
    days, weeks or months since. */
export function since(time: number, now = Date.now()): string {
  const seconds = Math.max(0, Math.floor((now - time) / 1000));
  if (seconds < 60) return "now";
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
  if (seconds < 86_400) return `${Math.floor(seconds / 3600)}h`;
  if (seconds < 604_800) return `${Math.floor(seconds / 86_400)}d`;
  if (seconds < 2_592_000) return `${Math.floor(seconds / 604_800)}w`;
  return `${Math.floor(seconds / 2_592_000)}mo`;
}

/** The open projects, the latest used first and the rest in the order they
    were opened. */
export function projectsByUse(): string[] {
  return workspace.open
    .map((project, order) => ({
      path: project.path,
      order,
      used: lastUsed(project.path) ?? 0,
    }))
    .sort((a, b) => b.used - a.used || a.order - b.order)
    .map((project) => project.path);
}

/** How a project stands at a row's end: the live sessions drawn under it
    in the sessions pane, else how long since it was last used. */
function standing(path: string): string {
  const live = liveUnder(path);
  if (live > 0) return `${live} live`;
  const used = lastUsed(path);
  return used === null ? "" : since(used);
}

/** What the app's own commands are called, whether the palette lists
    them now or only at times. No plugin's command takes one of these, nor
    an action's label. Those that start a session in a project are these
    words of New session followed by the project. */
const COMMAND_LABELS = {
  new: "New session",
  goBack: "Go back to an earlier message",
  fork: "Fork this conversation",
  moveTo: "Move this session to…",
  moveHere: "Move here",
  preview: "Preview file",
  source: "Show source",
  wrapOn: "Turn word wrap on",
  wrapOff: "Turn word wrap off",
  collapseFolders: "Collapse all folders",
  open: "Open project",
  newProject: "New project",
  setup: "Check setup",
  welcome: "Show welcome",
};

/** Forget, for each secret the session on screen holds. */
function forgetCommands(): PaletteItem[] {
  const session = sessions.active === null ? null : byKey(sessions.active);
  if (session === null) return [];
  return heldBy(session.token).map((name) => ({
    kind: "command",
    id: `command:forgetSecret:${name}`,
    label: `Forget ${name}`,
    group: null,
    command: "forgetSecret",
    chord: "",
    secret: name,
  }));
}

/** The product of the harness a row runs, which the palette names beside
    forking it. */
function forkHarness(key: string): string | undefined {
  const session = byKey(key);
  return session === null ? undefined : harnessLabel(session.agent);
}

/** The command that shows the file open in the viewer the other way, when
    it is one the app renders: Preview file while its source is shown, Show
    source while its rendering is. Offered with the viewer holding a file,
    outside editor mode, which has its own views. */
function viewCommand(): PaletteItem | null {
  if (layout.mode !== "reviewing" || files.media !== null || files.picture !== null || files.pluginView !== null)
    return null;
  if (browser.showing) return null;
  const entry = selectedEntry();
  if (entry === null || !canPreview(entry)) return null;
  const rendered = effectiveView() === "rendered";
  return {
    kind: "command",
    id: rendered ? "command:source" : "command:preview",
    label: rendered ? COMMAND_LABELS.source : COMMAND_LABELS.preview,
    group: null,
    command: rendered ? "source" : "preview",
    chord: "",
  };
}

/** The command that turns wrapping of long lines in the editor on or off,
    named for what it does. Offered with a text file in the editor's front. */
function wrapCommand(): PaletteItem | null {
  if (!wrapApplies()) return null;
  return {
    kind: "command",
    id: "command:wrap",
    label: wrap.on ? COMMAND_LABELS.wrapOff : COMMAND_LABELS.wrapOn,
    group: null,
    command: "wrap",
    chord: describe(chordFor("editor.wrap")),
  };
}

/** The chats a query leaves, open and past, the latest changed first. With
    nothing typed, those last on screen are among the sessions instead. A
    chat matches on its name and on the word chat, which lists them all. */
function chatItems(query: string, now: number): PaletteItem[] {
  const rows = chatRows().filter((session) => query.trim() !== "" || seenAt(session.token) === null).map((session) => ({
    at: lastActive(session),
    item: {
      kind: "session",
      id: `session:${session.key}`,
      label: rowName(session) ?? "New chat",
      unnamed: rowName(session) === null,
      group: CHATS,
      session,
      project: "chat",
      when: since(activeShown(session, now), now),
    } satisfies PaletteItem,
  }));
  const past = pastChats().map((transcript) => ({
    at: turnAt(transcript),
    item: {
      kind: "past",
      id: `past:${transcript.id}`,
      label: historyLabel(transcript),
      unnamed: !hasName(transcript),
      group: CHATS,
      transcript,
      path: chats.dir ?? "",
      project: "chat",
      when: since(turnAt(transcript), now),
    } satisfies PaletteItem,
  }));
  return [...rows, ...past]
    .sort((a, b) => b.at - a.at)
    .map(({ item }): PaletteItem => item)
    .filter((item) => matches(`${item.label} chat`, query));
}

/** The most past sessions of projects go to lists for one query. */
const PAST_LISTED = 50;

/** Main sessions match on name or project. Finished children require
    their name or id, just as in the dialog over past sessions. */
function pastItems(query: string, now: number): PaletteItem[] {
  if (query.trim() === "") return [];
  return workspace.open
    .filter(({ path }) => !isChatsFolder(path))
    .flatMap(({ path }) => {
      const project = projectLabel(path);
      return everyPast(path).flatMap(transcript => {
        const owner = pastStarter(path, transcript.id);
        const label = historyLabel(transcript);
        const text = owner === null ? label + " " + project : childSearchText(transcript);
        return matches(text, query)
          ? [{ at: turnAt(transcript), path, project, label, owner, transcript }]
          : [];
      });
    })
    .sort((a, b) => b.at - a.at)
    .slice(0, PAST_LISTED)
    .map(({ at, path, project, label, owner, transcript }) => ({
      kind: "past",
      id: `past:${transcript.id}`,
      label,
      unnamed: !hasName(transcript),
      group: SESSIONS,
      transcript,
      path,
      project: owner === null ? project : project + " · Started by " + starterName(owner),
      when: since(at, now),
    }));
}

/** Resumes a past session where it ran: in its worktree when it had one,
    and under the account it ran under. A worktree the app made for it is
    still its own. Its row stays in Earlier until something is said in it.
    A past chat resumes in the chats folder. */
export function resumePast(path: string, transcript: HistoryEntry): Session | null {
  if (isChatsFolder(path)) return resumeChat(transcript);
  putInFront(path);
  const session = openPast(path, transcript);
  keepInEarlier(session);
  revealPickedSession(session);
  session.madeTree = treeMadeFor(transcript.id, transcript.cwd ?? null);
  return session;
}

/** Reads the past sessions of the open projects not read yet, so go to can
    list them. Projects already read cost nothing. */
export function readPastForGoTo() {
  void loadMissingHistories(workspace.open.map((project) => project.path));
}

const watched = $derived(machineGroups(ALL, machineView.machines, [], new Set(), () => null));
const destinations = $derived(destinationsOf(watched.listed.values()));

/** Whether the sessions list has this session in Earlier by hand. */
const standsAway = (session: Session) =>
  standsInEarlier(session, drawnUnder(session, machineView.pick === ALL, destinations));

/** Whether a project has rows in the sessions list. */
const drawn = (path: string) => watched.byPath.has(path) || workspace.open.some((project) => project.path === path);

function watchedItems(query: string, now: number): Standing[] {
  const found: Standing[] = [];
  for (const listed of watched.listed.values()) {
    const { id, row, path, machine } = listed;
    const move = movedAwayOf(row.token);
    if (move && movedHost(move) !== hostFor(machine)) continue;
    const label = row.title || "New session";
    const tag = machineLabel(machine);
    const project = watched.byPath.get(path)!.project.name;
    if (!matches([label, tag, project].join(" "), query)) continue;
    const held = sessions.all.find((session) => session.project === path && session.token === row.token);
    found.push({
      token: row.token,
      changed: activeAt(row),
      asks: row.waits != null,
      away: asWindowRow(held, drawn) ? standsAway(held) : listedInEarlier(listed, held),
      item: { kind: "listed", id, label, machine: tag, group: SESSIONS, project,
        waiting: needs(row), when: row.running ? "now" : since(activeAt(row), now) },
    });
  }
  return found;
}

/** The token of the session on screen, another machine's shown in its
    place included. */
export function tokenOnScreen(): string | null {
  if (elsewhere.open !== null) return elsewhere.open;
  return sessions.active === null ? null : (byKey(sessions.active)?.token ?? null);
}

/** What orders a session's row in go to. */
interface Standing {
  item: PaletteItem;
  token: string;
  /** When it last changed. */
  changed: number;
  asks: boolean;
  /** It stands in Earlier because the user put it there. */
  away: boolean;
}

/** The sessions a query leaves. With nothing typed, those that were on
    screen, the latest first, and then those not opened yet, one that asks
    before the rest and the latest changed first. The one on screen is not
    among them, nor one put away. A query finds them all, in the same order,
    with the one on screen last. */
function sessionRows(found: Standing[], query: string): PaletteItem[] {
  const current = tokenOnScreen();
  const typed = query.trim() !== "";
  const place = ({ token }: Standing) => (token === current ? Infinity : (seenAt(token) ?? Number.MAX_SAFE_INTEGER));
  const order = (a: Standing, b: Standing) => {
    const [first, second] = [place(a), place(b)];
    if (first !== second) return first < second ? -1 : 1;
    return Number(b.asks) - Number(a.asks) || b.changed - a.changed;
  };
  return found
    .filter((row) => typed || (row.token !== current && (seenAt(row.token) !== null || !row.away)))
    .sort(order)
    .map(({ item, token }) => (typed ? item : ({ ...item, group: seenAt(token) === null ? NOT_OPENED : LAST_SEEN } as PaletteItem)));
}

/** The sessions, the chats and the projects a query leaves, in that order,
    then the command for the file in the viewer when something is typed
    that it matches, first when the text is the start of its name: go to
    lists no commands otherwise. */
export function goToItems(query: string): PaletteItem[] {
  const now = Date.now();
  const typed = query.trim() !== "";
  const found = sessions.all
    .flatMap((session): Standing[] => {
      const wasSeen = seenAt(session.token) !== null;
      const chat = isChat(session);
      if (removedHere(session)) return [];
      // A chat not seen in the main window has its own heading.
      if (chat && (typed || !wasSeen)) return [];
      const source = machineView.machines.find(m => hostFor(m) === hostOf(session.project));
      if (source && watched.listed.has(rowId(source, session))) return [];
      const owner = mainOrActive(session) ? null : rowStarter(session);
      const project = chat ? "chat" : projectLabel(session.project);
      const name = rowName(session);
      const label = name ?? (chat ? "New chat" : "New session");
      // A finished session another started is found by its own name or id,
      // or by having been on screen.
      if (owner === null ? !matches(label + " " + project, query)
        : typed ? !matches([name, session.id].join(" "), query) : !wasSeen) return [];
      return [{
        token: session.token,
        changed: lastChanged(session),
        asks: session.needs !== null || !!session.needsUser,
        away: standsAway(session),
        item: {
          kind: "session",
          id: `session:${session.key}`,
          ...(source ? { machine: machineLabel(source) } : {}),
          label,
          unnamed: name === null,
          group: SESSIONS,
          session,
          project: owner === null ? project : project + " · Started by " + starterName(owner),
          when: since(activeShown(session, now), now),
        },
      }];
    });
  const rows = sessionRows([...found, ...watchedItems(query, now)], query);
  const earlier = pastItems(query, now);
  const talks = chatItems(query, now);
  const projects = projectsByUse()
    .map((path): PaletteItem => ({
      kind: "project",
      id: `project:${path}`,
      label: projectLabel(path),
      group: PROJECTS,
      path,
      end: standing(path),
    }))
    .filter((item) => matches(item.label, query));
  const view = viewCommand();
  const shown =
    view !== null && query.trim() !== "" && matches(view.label, query) ? [view] : [];
  // Typing the start of the command's name puts it first, so Enter runs it.
  const first =
    view !== null &&
    shown.length > 0 &&
    view.label.toLowerCase().startsWith(query.trim().toLowerCase());
  if (!rows.length && sessions.all.length === 0 && workspace.open.length === 0 && pastChats().length === 0) {
    const open: PaletteItem = {
      kind: "command",
      id: "command:open",
      label: COMMAND_LABELS.open,
      group: null,
      command: "open",
      chord: "",
    };
    return [...(matches(open.label, query) ? [open] : []), ...shown];
  }
  return first ? [...shown, ...rows, ...earlier, ...talks, ...projects] : [...rows, ...earlier, ...talks, ...projects, ...shown];
}

/** An action's chord as the window's mode has it: none for the one of a new
    session and a new untitled file that the chord they share is not now. */
function chordNow(action: ActionKey): string {
  return inMode(action, layout.mode === "editing") === action ? describe(chordFor(action)) : "";
}

/** The commands a query leaves: the jump to who needs you, then the ones
    with no chord, then every action the keys can do. */
export function commandItems(query: string): PaletteItem[] {
  const attention: PaletteItem = {
    kind: "attention",
    id: "attention",
    label: ATTENTION_LABEL,
    detail: JUMP.group,
    group: null,
    // The jump goes to sessions other than the one on screen, so those are
    // what it counts.
    waiting: waitingOnYou().filter((session) => session.key !== sessions.active)
      .length,
    chord: describe(chordFor("session.attention")),
  };
  const command = (id: CommandId, label: string, chord = "", detail?: string): PaletteItem => ({
    kind: "command",
    id: `command:${id}`,
    label,
    group: null,
    command: id,
    chord,
    ...(detail === undefined ? {} : { detail }),
  });
  // Nothing new starts in the orchestrator folder, so with it on screen
  // only New session is offered, which asks for the project.
  const here = startsIn(onScreen()) ? onScreen() : null;
  // The chord that starts a session is on the command that does the same.
  const start = chordNow("session.new");
  const known = projectForNew() !== null;
  const other = here === null ? null : otherWay(here);
  const view = viewCommand();
  const wrapping = wrapCommand();
  const move = moveCommand();
  const commands: PaletteItem[] = [
    ...(workspace.open.length === 0 ? [] : [command("new", COMMAND_LABELS.new, known ? "" : start)]),
    ...(chats.dir === null ? [] : [command("newChat", "New chat")]),
    ...(here === null
      ? []
      : [command("newHere", `${COMMAND_LABELS.new} in ${projectLabel(here)}`, known ? start : "")]),
    // The other way from New session's, for one session in the project on
    // screen, alone.
    ...(other === null
      ? []
      : [
          command(
            "newOther",
            other === "integrated"
              ? `${COMMAND_LABELS.new} in Chord in ${projectLabel(here!)}`
              : `${COMMAND_LABELS.new} in a terminal in ${projectLabel(here!)}`,
          ),
        ]),
    // Going back is the session on screen's, while it is at rest.
    ...(sessions.active !== null && canGoBack(sessions.active)
      ? [command("goBack", COMMAND_LABELS.goBack)]
      : []),
    // So is forking it, from its end.
    ...(sessions.active !== null && canFork(sessions.active)
      ? [command("fork", COMMAND_LABELS.fork, "", forkHarness(sessions.active))]
      : []),
    ...(view === null ? [] : [view]),
    ...(wrapping === null ? [] : [wrapping]),
    ...(move ? [command(move.command, COMMAND_LABELS[move.command])] : []),
    // The file tree's, while a project's files are listed.
    ...(watchRoot() === null ? [] : [command("collapseFolders", COMMAND_LABELS.collapseFolders)]),
    // Each secret the session on screen holds, forgotten on its own.
    ...forgetCommands(),
    command("open", COMMAND_LABELS.open),
    command("newProject", COMMAND_LABELS.newProject),
    command("setup", COMMAND_LABELS.setup),
    command("welcome", COMMAND_LABELS.welcome),
  ];
  const actions = ACTIONS.filter(
    ({ key }) =>
      key !== "palette" && key !== "session.attention" && key !== "session.new" && key !== "editor.wrap" &&
      (key !== "chat.new" || chats.dir !== null),
  ).map(({ key, label }): PaletteItem => ({
    kind: "action",
    id: `action:${key}`,
    label,
    group: null,
    action: key,
    chord: chordNow(key),
  }));
  const app = [attention, ...commands, ...actions];
  const taken = new Set(app.map((item) => normal(item.label)));
  const plugins = paletteCommands()
    .filter((command) => !shadows(command.label, taken))
    .map((command): PaletteItem => ({
      kind: "plugin",
      id: `plugin:${JSON.stringify([command.source, command.plugin, command.command])}`,
      label: command.label,
      group: null,
      detail: command.plugin,
      command,
    }));
  return [...app, ...plugins].filter((item) =>
    matches(
      `${item.label} ${item.kind === "attention" || item.kind === "plugin" ? item.detail : ""}`,
      query,
    ),
  );
}

/** The settings a query finds. */
function settingItems(query: string): PaletteItem[] {
  return findSettings(query).map((setting) => ({
    kind: "setting",
    id: `setting:${setting.row ?? `tab:${setting.tab}`}`,
    label: setting.label,
    group: SETTINGS,
    detail: setting.where,
    end: setting.value,
    setting,
  }));
}

/** The commands, then the settings. A setting whose name holds the words
    typed as they stand comes before commands that only have each of them
    somewhere, so Enter opens what was named. The commands then follow under
    a heading, apart from the settings. */
function commandsAndSettings(query: string): PaletteItem[] {
  const commands = commandItems(query);
  const settings = settingItems(query);
  const named = ({ label }: PaletteItem) => normal(label).includes(normal(query));
  const first = settings.filter(named);
  if (first.length === 0 || commands.length === 0 || commands.some(named)) return [...commands, ...settings];
  return [
    ...first,
    ...settings.filter((item) => !named(item)),
    ...commands.map((item) => ({ ...item, group: COMMANDS }) as PaletteItem),
  ];
}

/** A label as two labels that read the same share it: lowercase, with any
    run of whitespace one space. */
function normal(label: string): string {
  return label.toLowerCase().split(/\s+/).filter(Boolean).join(" ");
}

/** Every label the app's commands and actions can wear, as `normal` gives
    it. */
const APP_LABELS = new Set(
  [...Object.values(COMMAND_LABELS), ...ACTIONS.map(({ label }) => label)].map(normal),
);

/** Whether a plugin's label reads as one of the app's commands: one listed
    now, one offered at other times, or one that starts a session. */
function shadows(label: string, taken: Set<string>): boolean {
  const seen = normal(label);
  return taken.has(seen) || APP_LABELS.has(seen) || seen.startsWith(normal(COMMAND_LABELS.new));
}

/** The question a new session asks next given the answers so far, or null
    when it has all it needs. How it runs is asked as "agent", and answered
    by an agent with the way it runs, or a workflow; it is asked when there is
    more than one agent, an agent that runs both ways, or a workflow the
    project follows, to pick between. The profile is asked of Codex alone,
    where the account has profiles. */
export function nextStep(steps: Step[]): AskedKind | null {
  const has = (kind: StepKind) => steps.some((step) => step.kind === kind);
  if (!has("project")) return "project";
  if (hasAccounts() && !has("account")) return "account";
  const project = projectOfSteps(steps);
  const how =
    installedAt(project).length > 1 ||
    installedAt(project).some(canIntegrate) ||
    (project !== null && workflowOf(project) !== null);
  if (how && !has("agent") && !has("workflow")) return "agent";
  if (
    project !== null &&
    !has("profile") &&
    !has("workflow") &&
    capsOf(harnessOfSteps(steps, project)).hasProfiles &&
    profilesOf(project, accountOfSteps(steps, project), harnessOfSteps(steps, project)).length > 0
  )
    return "profile";
  return null;
}

/** Whether a new session on the answers so far can work as an agent or lead
    a team: agents are switched on, it follows no workflow, and its harness
    can run in Chord. */
function canBeAs(steps: Step[], project: string): boolean {
  return (
    switches.agents &&
    !steps.some((step) => step.kind === "workflow") &&
    canIntegrate(harnessOfSteps(steps, project))
  );
}

/** Whether it runs in Chord besides, so it has an agent or none. */
function hasAs(steps: Step[], project: string): boolean {
  return canBeAs(steps, project) && wayOfSteps(steps, project) === "integrated";
}

/** The way a session on the answers so far runs: the one picked with its
    harness, the setting of the orchestrator's under a workflow, else the
    one its harness starts in there. */
function wayOfSteps(steps: Step[], project: string): SessionKind {
  const workflow = steps.find((step) => step.kind === "workflow");
  if (workflow !== undefined) {
    const named = workflowNamed(workflow.workflow);
    return named === null || named === undefined ? "terminal" : kindFor(named.orchestrator.agent);
  }
  const step = steps.find((candidate) => candidate.kind === "agent");
  return step?.way ?? wayToStart(project, harnessOfSteps(steps, project));
}

/** How the app says each way. */
const WAY: Record<SessionKind, string> = { integrated: "in Chord", terminal: "in a terminal" };

// A project whose sessions a switched setting puts in a terminal has no
// agent on its line, so none is kept for it.
onKindSwitched((id, kind) => {
  if (kind !== "terminal") return;
  for (const project of projectsPickedIn()) if (defaultAgent(project) === id) pickAgentIn(project, null);
});

/** The agent a new session in a project starts as: the one last picked
    there, while it is still one of the project's, else none. */
function rememberedAgent(project: string): string | null {
  const key = agentPickedIn(project);
  return key !== null && agentByKey(key, project) !== undefined ? key : null;
}

/** The harness the answers so far run alone: the one picked, else the one
    the project used last. */
function harnessOfSteps(steps: Step[], project: string): HarnessId {
  const step = steps.find((candidate) => candidate.kind === "agent");
  return step === undefined ? defaultAgent(project) : step.agent;
}

/** The account the answers so far run under: the one picked, else the
    one a new session in the project starts under. */
function accountOfSteps(steps: Step[], project: string): string | null {
  const step = steps.find((candidate) => candidate.kind === "account");
  return step === undefined ? accountToStart(project) : step.account;
}

/** The questions still to ask, the next first. */
export function stepsLeft(steps: Step[]): AskedKind[] {
  const left: AskedKind[] = [];
  const taken = [...steps];
  for (let kind = nextStep(taken); kind !== null; kind = nextStep(taken)) {
    left.push(kind);
    taken.push(
      kind === "project"
        ? { kind, path: "" }
        : kind === "account"
          ? { kind, account: null }
          : kind === "profile"
            ? { kind, profile: null }
            : { kind: "agent", agent: HARNESSES[0] ?? "", way: "terminal" },
    );
  }
  return left;
}

/** The project the answers so far name. */
export function projectOfSteps(steps: Step[]): string | null {
  const step = steps.find((candidate) => candidate.kind === "project");
  return step === undefined ? null : step.path;
}

/** An answer as its chip spells it: a harness with the way it runs, and an
    agent by its title in the project. */
export function chipOf(step: Step, project: string | null = projectOfSteps(palette.steps)): string {
  switch (step.kind) {
    case "project":
      return projectLabel(step.path);
    case "account":
      return accountLabel(step.account);
    case "agent":
      return `${harnessLabel(step.agent)} · ${WAY[step.way]}`;
    case "workflow":
      return step.workflow;
    case "profile":
      return step.profile ?? NO_PROFILE;
    case "as":
      if (step.team !== null) return step.team;
      if (step.agent === null) return NO_AGENT;
      return agentByKey(step.agent, project)?.title ?? step.agent;
  }
}

/** The heading of the profiles of a harness, in the list and above the
    field while the palette asks for one. */
export function profilesHeading(agent: HarnessId): string {
  return `With which ${profileNoun(agent)}`;
}

/** The heading of the profiles of the harness the palette's answers so far
    start, while it asks for one. */
export function askedProfilesHeading(): string {
  const project = projectOfSteps(palette.steps);
  return profilesHeading(harnessOfSteps(palette.steps, project ?? ""));
}
const NO_PROFILE = "No profile";

export const WORKFLOWS = "Workflows";
export const ALONE = "No workflow";

export const AS_WHICH = "As which agent";
/** What the panel says of an agent or a team that a project whose sessions
    start in a terminal is offered. */
export const ONCE = "Starts in Chord, this time only. Agents and teams do not run in a terminal.";
export const AGENTS = "Agents";
export const TEAMS = "Teams";
export const LEADING = "Leading which team";
const NO_AGENT = "No agent";

/** The workflows a new session in a project is offered: none unless the
    project follows one, by its own choice or by the default, and none
    while agents and teams are on (`workflowOf` is then none). */
function offered(project: string) {
  return workflowOf(project) === null ? [] : workflows.list;
}

/** What running a harness each way gives, beside its name. In Chord that is
    what the harness and the settings let a session have. */
function gives(id: HarnessId, way: SessionKind): string {
  if (way === "terminal") return `${WAY.terminal}, its own interface`;
  const has = [
    ...(switches.agents ? ["agents", "teams"] : []),
    ...(capsOf(id).goals !== null ? ["goals"] : []),
  ];
  if (has.length === 0) return WAY.integrated;
  return `${WAY.integrated}, with ${has.length === 1 ? has[0] : `${has.slice(0, -1).join(", ")} and ${has.at(-1)}`}`;
}

/** Why the way a harness runs in a project is the one in use there: it was
    picked, or it is the setting's. */
function whyInUse(project: string, id: HarnessId): string {
  if (wayPickedIn(project, id) !== null) return "last picked";
  if (installedAt(project).length > 1 && sessions.preferred[project] === id) return "last picked";
  return canIntegrate(id) ? "your setting" : "default";
}

/** The rows of the harnesses to run alone: for each the ways it can run,
    next to each other, a terminal first, so none changes place with use. The
    one in use says why it is. */
function wayChoices(project: string, group: string): PaletteItem[] {
  const own = workflowOf(project) === null;
  const used = defaultAgent(project);
  return installedAt(project).flatMap((agent) =>
    (canIntegrate(agent) ? (["terminal", "integrated"] as const) : (["terminal"] as const)).map(
      (way): PaletteItem => ({
        kind: "choice",
        id: wayId(agent, way),
        label: harnessLabel(agent),
        group,
        step: { kind: "agent", agent, way },
        detail: gives(agent, way),
        end:
          agent !== used || way !== wayToStart(project, agent)
            ? ""
            : own
              ? whyInUse(project, agent)
              : sessions.preferred[project] === agent
                ? "last picked"
                : "",
      }),
    ),
  );
}

const wayId = (agent: HarnessId, way: SessionKind) => `agent:${agent}:${way}`;

/** What is asked of how a session runs, as titled lists drawn in order: the
    workflows, the project's own first, then the agents to run alone. The
    project's own says whether the project chose it or follows the default
    for new sessions. */
function runSections(
  project: string,
): { title: string; items: PaletteItem[] }[] {
  const own = workflowOf(project);
  const ownEnd = overrideOf(project) === undefined ? "default" : "project's workflow";
  const list = offered(project);
  const ordered =
    own === null || list.length === 0
      ? list
      : [own, ...list.filter((workflow) => workflow.name !== own.name)];
  const sections = [
    {
      title: WORKFLOWS,
      items: ordered.map((workflow): PaletteItem => ({
        kind: "choice",
        id: `workflow:${workflow.name}`,
        label: workflow.name,
        group: WORKFLOWS,
        step: { kind: "workflow", workflow: workflow.name },
        detail: workflowGist(workflow),
        end: workflow.name === own?.name ? ownEnd : "",
      })),
    },
    {
      title: ALONE,
      items: wayChoices(project, ALONE),
    },
  ];
  return sections.filter((section) => section.items.length > 0);
}

/** The projects a new session can go in: the one on screen first, then
    by when they were last used. */
function projectChoices(): PaletteItem[] {
  const group = "In which project";
  const order = palette.scope?.paths ?? projectsByUse();
  const here = onScreen();
  const paths =
    here !== null && order.includes(here)
      ? [here, ...order.filter((path) => path !== here)]
      : order;
  return paths.map((path): PaletteItem => ({
    kind: "choice",
    id: `project:${path}`,
    label: projectLabel(path),
    group,
    step: { kind: "project", path },
    detail: "",
    end: standing(path),
  }));
}

/** The accounts a new session can run under, the agents' own first. The
    one it starts under unless another is picked says why: it is the
    project's, or the one picked there last. */
function accountChoices(project: string): PaletteItem[] {
  if (!startable(project)) return [];
  const group = "Under which account";
  const own = accountToStart(project);
  const why = lastPicked(project) !== undefined ? "last picked" : isChatsFolder(project) ? "default" : "this project's";
  const folderOf = (account: string | null) => folderForAccount(hostOf(project), defaultAgent(project), account);
  return [null, ...names()].map((account): PaletteItem => ({
    kind: "choice",
    id: `account:${account ?? ""}`,
    label: accountLabel(account),
    group,
    step: { kind: "account", account },
    detail: account !== own && folderOf(account) === folderOf(own) ? "same login" : "",
    end: account === own ? why : "",
  }));
}

/** How many of a profile's settings a session is not given, said on its
    line. Null for none. */
function leftOutCount(count: number): string | null {
  if (count === 0) return null;
  return count === 1 ? "1 setting left out" : `${count} settings left out`;
}

/** The Codex profiles a new session can run under: no profile first, then
    the account's, each with the model and effort its file sets, the
    provider where it names one, and how many of its settings are left out.
    No profile says what the session starts on without one, as far as that
    is known. The one it starts under unless another is picked says so
    where it was picked before. */
function profileChoices(project: string, agent: HarnessId, account: string | null): PaletteItem[] {
  const host = hostOf(project);
  const named = (model: string | null) =>
    model === null ? null : (catalogName(agent, model, account, host) ?? model);
  const start = profileToStart(project, account, agent);
  const last = (name: string | null) => (pickedBefore(project, agent) && name === start ? "last used here" : null);
  const end = (parts: (string | null)[]) => parts.filter((part) => part !== null && part !== "").join(" · ");
  const none = modelToStart(agent, account) ?? defaultModelOf(agent, account);
  const group = profilesHeading(agent);
  return [
    {
      kind: "choice",
      id: "profile:",
      label: NO_PROFILE,
      group,
      step: { kind: "profile", profile: null },
      detail: profileBase(agent),
      end: end([named(none), chosenFor(agent).effort ?? null, last(null)]),
    },
    ...profilesOf(project, account, agent).map(
      (profile): PaletteItem => ({
        kind: "choice",
        id: `profile:${profile.name}`,
        label: profile.name,
        group,
        step: { kind: "profile", profile: profile.name },
        detail: [profileFile(agent, profile.name), leftOutCount(profile.leftOut.length)].filter((part) => part !== null).join(" · "),
        end: end([named(profile.model), profile.effort, profile.provider, last(profile.name)]),
      }),
    ),
  ];
}

/** The agents a new session in a project can work as, none first, then
    the teams it can lead, each under its heading. The agent it starts as
    unless another is picked says so. */
function asChoices(project: string, agentsGroup: string, teamsGroup: string): PaletteItem[] {
  const remembered = startsAs(project);
  const once = !startsInChord(project);
  return [
    {
      kind: "choice",
      id: "as:",
      label: NO_AGENT,
      group: agentsGroup,
      step: { kind: "as", agent: null, team: null },
      detail: "",
      end: "",
    },
    ...allAgents(project).map(
      (agent): PaletteItem => ({
        kind: "choice",
        id: `as:agent:${agent.key}`,
        label: agent.title,
        group: agentsGroup,
        step: { kind: "as", agent: agent.key, team: null },
        detail: agent.firstLine,
        end: agent.key === remembered ? "last picked" : "",
        icon: "agent",
        lock: agent.readsOnly,
        once,
      }),
    ),
    ...teamsFor(project).map(
      (team): PaletteItem => ({
        kind: "choice",
        id: `as:team:${team.name}`,
        label: team.name,
        group: teamsGroup,
        step: { kind: "as", agent: null, team: team.name },
        detail: teamSummary(team),
        end: "",
        icon: "team",
        once,
      }),
    ),
  ];
}

/** Whether the line of a project starts a session that runs in Chord. */
function startsInChord(project: string): boolean {
  return wayOfSteps(defaultsFor(project), project) === "integrated";
}

/** The agent the line of a project starts a session as, which it names: a
    session in a terminal has none. */
function startsAs(project: string): string | null {
  return startsInChord(project) ? rememberedAgent(project) : null;
}

/** The entry the agent question starts on: the agent the line names, else
    none. */
function asStart(project: string): string {
  const remembered = startsAs(project);
  return remembered === null ? "as:" : `as:agent:${remembered}`;
}

/** The answers a new session in a project starts on when none is changed:
    the project, then for each question it would ask, the account a new
    session there starts under, the workflow it follows, else the harness it
    used last with the way it runs there, for Codex the profile it starts
    under, and for a session in Chord the agent last picked there. */
export function defaultsFor(path: string): Step[] {
  const steps: Step[] = [{ kind: "project", path }];
  for (let kind = nextStep(steps); kind !== null && kind !== "project"; kind = nextStep(steps)) {
    if (kind === "account") steps.push({ kind, account: accountToStart(path) });
    else if (kind === "profile") steps.push({ kind, profile: profileToStart(path, accountOfSteps(steps, path), harnessOfSteps(steps, path)) });
    else {
      const own = workflowOf(path);
      const agent = defaultAgent(path);
      steps.push(own === null ? { kind: "agent", agent, way: wayToStart(path, agent) } : { kind: "workflow", workflow: own.name });
    }
  }
  if (hasAs(steps, path)) steps.push({ kind: "as", agent: rememberedAgent(path), team: null });
  return steps;
}

/** The line a new session's defaults read as: the account where accounts
    are named, the harness or the workflow, whether it runs in Chord or in a
    terminal, the profile where it runs under one, the agent it works as where
    it has one, then the login. */
function readyLine(path: string, steps: Step[]): string {
  const workflow = steps.find((step) => step.kind === "workflow");
  const account = steps.find((step) => step.kind === "account");
  const profile = steps.find((step) => step.kind === "profile" && step.profile !== null);
  const as = steps.find((step) => step.kind === "as" && (step.agent !== null || step.team !== null));
  const agent = harnessOfSteps(steps, path);
  const chosen = accountOfSteps(steps, path);
  return [
    ...(hasAccounts() ? [`${chosen ?? "Default"} account`] : []),
    workflow === undefined ? harnessLabel(agent) : chipOf(workflow),
    WAY[wayOfSteps(steps, path)],
    ...(profile === undefined ? [] : [chipOf(profile)]),
    ...(as === undefined ? [] : [chipOf(as, path)]),
    ...(hasAccounts() ? [`${loginLabel({ project: path, agent, account: chosen })} login`] : account === undefined ? [] : [chipOf(account)]),
  ].join(" · ");
}

/** What a new chat starts on, beside its line: the model and that it is
    in no project. */
function chatDetail(path: string, steps: Step[]): string {
  const agent = harnessOfSteps(steps, path);
  const account = accountOfSteps(steps, path);
  const model = modelToStart(agent, account) ?? defaultModelOf(agent, account);
  const named = model === null ? null : (catalogName(agent, model, account, hostOf(path)) ?? model);
  return named === null ? "no project" : `${named}, no project`;
}

/** The defaults' line, Change under it where there is a choice besides
    the agent, and As, which names the agent, while agents are switched on.
    As is off for a session that can have none: one under a workflow, or on a
    harness that runs only in a terminal. A chat's line is what it runs on, with the model
    beside it. */
function readyItems(path: string): PaletteItem[] {
  const steps = defaultsFor(path);
  const chat = isChatsFolder(path);
  const ready: PaletteItem = {
    kind: "ready",
    id: "ready",
    label: chat ? readyLine(path, steps) : "New session",
    group: null,
    steps,
    detail: chat ? chatDetail(path, steps) : readyLine(path, steps),
  };
  const change: PaletteItem = { kind: "change", id: "change", label: "Change", group: null };
  const items = steps.filter((step) => step.kind !== "as").length > 1 ? [ready, change] : [ready];
  if (!switches.agents) return items;
  const as = steps.find((step) => step.kind === "as");
  const remembered = as !== undefined && as.agent !== null;
  const off = !canBeAs(steps, path);
  const why = steps.some((step) => step.kind === "workflow")
    ? "under a workflow"
    : `${harnessLabel(harnessOfSteps(steps, path))} runs only in a terminal`;
  return [
    ...items,
    {
      kind: "as",
      id: "as",
      label: "As",
      group: null,
      detail: as === undefined ? NO_AGENT : chipOf(as, path),
      end: off ? why : remembered ? "last picked" : "",
      off,
    },
  ];
}

export const HOW = "How it runs";

/** The words an entry is found by: a harness by the way it runs as well. */
function wordsOf(item: PaletteItem): string {
  return item.kind === "choice" && item.step.kind === "agent" ? `${item.label} ${WAY[item.step.way]}` : item.label;
}

/** Whether what is typed finds an entry, a team also by the word "team". */
function found(item: PaletteItem, query: string): boolean {
  if (item.kind === "choice" && item.step.kind === "as" && item.step.team !== null) return teamMatches(item.label, query);
  return matches(wordsOf(item), query);
}

/** Everything Change and As would ask about a project's new session,
    narrowed by what is typed: how it runs, then the account, then the Codex
    profile, then the agent it works as and the team it leads, each under its
    heading, and in each the names the text begins first. */
function readySearch(project: string, query: string): PaletteItem[] {
  const left = stepsLeft([{ kind: "project", path: project }]);
  const defaults = defaultsFor(project);
  const how = left.includes("agent") ? runSections(project) : [];
  const alone = how.length === 1 && how[0].title === ALONE;
  const groups = [
    ...how.map((section) =>
      section.items.map((item): PaletteItem => (alone && item.kind === "choice" ? { ...item, group: HOW } : item)),
    ),
    left.includes("account") ? accountChoices(project) : [],
    defaults.some((step) => step.kind === "profile")
      ? profileChoices(project, harnessOfSteps(defaults, project), accountOfSteps(defaults, project))
      : [],
    ...(canBeAs(defaults, project)
      ? (() => {
          const as = asChoices(project, AS_WHICH, LEADING);
          return [as.filter((item) => item.group === AS_WHICH), as.filter((item) => item.group === LEADING)];
        })()
      : []),
  ];
  return groups.flatMap((items) => {
    const hits = items.filter((item) => found(item, query));
    return [...hits.filter((item) => begins(item, query)), ...hits.filter((item) => !begins(item, query))];
  });
}

/** Whether what is typed is the start of an entry's name. */
function begins(item: PaletteItem, query: string): boolean {
  return item.label.toLowerCase().startsWith(query.trim().toLowerCase());
}

/** What the question being asked offers, narrowed by what is typed. On a
    new session's defaults, what is typed narrows everything they stand for. */
export function stepItems(
  query: string,
  steps: Step[] = palette.steps,
): PaletteItem[] {
  const asking = nextStep(steps);
  const project = projectOfSteps(steps);
  if (asking !== "project" && (project === null || !startable(project)))
    return [];
  if (palette.ready && project !== null && palette.as)
    return asChoices(project, AGENTS, TEAMS).filter((item) => found(item, query));
  if (palette.ready && project !== null)
    return query.trim() === "" ? readyItems(project) : readySearch(project, query);
  const all =
    asking === "project"
      ? projectChoices()
      : asking === "account" && project !== null
        ? accountChoices(project)
        : asking === "agent" && project !== null
          ? runSections(project).flatMap((section) => section.items)
          : asking === "profile" && project !== null
            ? profileChoices(project, harnessOfSteps(steps, project), accountOfSteps(steps, project))
            : [];
  return all.filter((item) => matches(wordsOf(item), query));
}

/** What the palette lists now, in the order it draws them. */
export function paletteItems(): PaletteItem[] {
  if (palette.mode === "move") {
    const dest = palette.destination;
    if (!dest) return [];
    return targetsFor(dest.token, dest.order)
      .filter(target => matches(target.name, palette.query))
      .map(target => ({ kind: "target", token: dest.token, id: target.device, label: target.name, group: null, target }));
  }
  if (palette.mode === "new") return stepItems(palette.query);
  return palette.mode === "goto"
    ? goToItems(palette.query)
    : [...commandsAndSettings(palette.query), ...(palette.query.trim() && machineView.machines.length ? goToItems(palette.query).filter(item => item.kind === "listed" || item.kind === "session") : [])];
}

/** Whether picking an item does anything: the jump with nothing waiting
    does not, nor a new session while no agent is ready, nor As where the
    session asks no agent. */
export function pickable(item: PaletteItem): boolean {
  if (item.kind === "target") return item.target.why === null;
  if (item.kind === "attention") return item.waiting > 0;
  if (item.kind === "past") return isReady();
  if (item.kind === "as") return !item.off;
  if (item.kind === "command")
    return (
      isReady() ||
      (item.command !== "new" && item.command !== "newChat" && item.command !== "newHere" && item.command !== "newOther")
    );
  return true;
}

/** Where the cursor starts among the harnesses typing leaves, where those
    lead the list: the harness in use there while any row of it is left,
    unless what is typed begins another's name and not its own, else the one
    whose name it begins, else the first. Of that harness, the way it runs in
    the project where that is left, else its other way. So typing a way
    keeps the harness, and typing a harness's name keeps the way. */
function typedWayId(project: string, items: PaletteItem[]): string | null {
  const agentOf = (item: PaletteItem | undefined) =>
    item?.kind === "choice" && item.step.kind === "agent" ? item.step.agent : null;
  if (agentOf(items[0]) === null) return null;
  const rows = items.filter((item) => agentOf(item) !== null);
  const used = rows.filter((item) => agentOf(item) === defaultAgent(project));
  const named = rows.find((item) => begins(item, palette.query));
  const from = used.length > 0 && (named === undefined || begins(used[0], palette.query)) ? used[0] : (named ?? rows[0]);
  const agent = agentOf(from)!;
  return (rows.find((item) => item.id === wayId(agent, wayToStart(project, agent))) ?? from).id;
}

/** The entry the cursor starts on: in a new session, the account the
    project runs under, the harness and the way it starts there, or the agent
    last picked there. A list narrowed by typing starts on its first entry,
    or on the way in use where that leads it. Null leaves it to the first
    entry that does something. */
export function startingId(items: PaletteItem[] = paletteItems()): string | null {
  if (palette.mode !== "new") return null;
  const project = projectOfSteps(palette.steps);
  if (palette.query.trim() !== "") return project === null ? null : typedWayId(project, items);
  if (palette.ready) return palette.as && project !== null ? asStart(project) : null;
  if (project === null) return null;
  const asking = nextStep(palette.steps);
  if (asking === "account") return `account:${accountToStart(project) ?? ""}`;
  if (asking === "agent") {
    const own = workflowOf(project);
    const agent = defaultAgent(project);
    return own === null ? wayId(agent, wayToStart(project, agent)) : `workflow:${own.name}`;
  }
  if (asking === "profile")
    return `profile:${profileToStart(project, accountOfSteps(palette.steps, project), harnessOfSteps(palette.steps, project)) ?? ""}`;
  return null;
}

/** Whether Enter on an entry of a new session's list starts the session,
    rather than leading to a question. */
export function startsNow(item: PaletteItem): boolean {
  if (item.kind === "ready") return true;
  if (item.kind !== "choice") return false;
  if (palette.ready) return true;
  return item.step.kind !== "project" && nextStep([...palette.steps, item.step]) === null;
}

/** Whether a new session can still start in a folder: a project still
    open, or the chats folder. */
function startable(path: string): boolean {
  return isChatsFolder(path) || workspace.open.some((project) => project.path === path);
}

/** Starts a session on the answers given: under the workflow picked, or
    the agent picked alone. The project's default account stands in for a
    question that was not asked, and a session not asked how to run runs as
    a plain new one does. A Codex session not asked its profile runs under
    the one it would start under. It runs the way picked with its harness, in
    Chord where it works as an agent or leads a team, which it can while
    agents are switched on. An account, a way to run, a profile or an agent
    the user picked is the project's default from then on, the account where
    the project names none of its own; a team leaves the agent as it was. The
    agent goes when the user picks a way to run and the line before or the
    way picked is a terminal, since such a line names none. An agent picked
    from a terminal's line is kept for nothing but this session. A project
    that has closed meanwhile gets none. */
function startOn(steps: Step[], picked: (step: Step) => boolean) {
  const path = projectOfSteps(steps);
  if (path === null || !startable(path)) return;
  const account = steps.find((step) => step.kind === "account");
  const profile = steps.find((step) => step.kind === "profile");
  if (profile !== undefined && picked(profile)) pickProfile(path, profile.profile, harnessOfSteps(steps, path));
  const as = steps.find((step) => step.kind === "as");
  const agent = steps.find((step) => step.kind === "agent");
  const inChord = startsInChord(path);
  if (as !== undefined && as.team === null && picked(as) && inChord) pickAgentIn(path, as.agent);
  if (agent !== undefined && picked(agent)) {
    if (!inChord || agent.way === "terminal") pickAgentIn(path, null);
    pickWay(path, agent.agent, agent.way);
  }
  const workflow = steps.find((step) => step.kind === "workflow");
  const live = startSession(
    path,
    agent?.agent,
    account === undefined ? undefined : account.account,
    workflow === undefined ? undefined : (workflowNamed(workflow.workflow) ?? undefined),
    agent?.way,
    profile === undefined ? profileToStart(path, accountOfSteps(steps, path), harnessOfSteps(steps, path)) : profile.profile,
  );
  // An account picked for another machine is kept as the project's pick
  // once that machine has not refused the start.
  if (live !== null && account !== undefined && picked(account)) {
    if (asksThere(live.project, live.agent, account.account)) pickedForStart(live.key);
    else {
      live.accountNamed = true;
      pickAccount(path, account.account);
    }
  }
  if (live === null || as === undefined || live.kind !== "integrated" || !hasAs(steps, path)) return;
  if (as.team !== null) {
    lead(live.key, as.team);
    return;
  }
  const role = as.agent === null ? undefined : agentByKey(as.agent, path);
  if (role !== undefined) workAs(live.key, role, null);
}

/** Reads the agents and the teams a project's new session can be, the
    first time it is asked for there. */
function readAgents(project: string) {
  if (!switches.agents) return;
  if (agents.installed[project] === undefined) void loadInstalled(project);
  if (teams.byProject[project] === undefined) void loadProjectTeams(project);
}

/** The picks held until their account's Codex profiles are heard, by
    count, so a later pick lets an earlier one go. */
let holds = 0;

/** Holds a pick that would start a Codex session before its account's
    profiles are heard, and makes it again, by `again`, once they are, where
    the palette still stands as it did. Null where nothing waits: the
    session asks no profile, or its account's list is known. */
function onceProfilesHeard(steps: Step[], again: () => Outcome): Outcome | null {
  const project = projectOfSteps(steps);
  if (project === null || !startable(project) || !installed().some((id) => capsOf(id).hasProfiles)) return null;
  if (steps.some((step) => step.kind === "profile" || step.kind === "workflow")) return null;
  if (!capsOf(harnessOfSteps(steps, project)).hasProfiles) return null;
  const account = accountOfSteps(steps, project);
  if (profilesKnown(project, account, harnessOfSteps(steps, project))) return null;
  const hold = ++holds;
  const { opened, mode, steps: at, ready, query } = palette;
  const still = () =>
    hold === holds &&
    palette.open &&
    palette.opened === opened &&
    palette.mode === mode &&
    palette.steps === at &&
    palette.ready === ready &&
    palette.query === query;
  void readProfiles(project, account, harnessOfSteps(steps, project)).then(() => {
    if (!still()) return;
    const outcome = again();
    if (outcome.type !== "close") return;
    closePalette();
    void tick().then(outcome.then);
  });
  return { type: "stay" };
}

/** Takes an answer, and starts the session when it was the last one asked,
    once a Codex session's profiles are heard. The project's answer leads
    to the defaults' line instead. */
function answer(steps: Step[]): Outcome {
  const project = projectOfSteps(steps);
  if (project !== null && startable(project)) {
    if (hasAccounts()) {
      const choices = steps.length === 1 ? defaultsFor(project) : steps;
      void resolveChoices(project, harnessOfSteps(choices, project));
    }
    const account = accountOfSteps(steps, project);
    for (const id of installed().filter((id) => capsOf(id).hasProfiles)) void readProfiles(project, account, id);
  }
  if (project !== null && startable(project)) readAgents(project);
  return goOn(steps);
}

/** The answers with the agent the project's line names, where the session
    they start runs in Chord. */
function withLinesAgent(steps: Step[]): Step[] {
  const path = projectOfSteps(steps);
  const others = steps.filter((step) => step.kind !== "as");
  return path !== null && hasAs(others, path) ? [...others, { kind: "as", agent: startsAs(path), team: null }] : others;
}

/** Moves on from an answer: to the next question, or to the session. */
function goOn(steps: Step[]): Outcome {
  const ready = steps.length === 1 && steps[0].kind === "project";
  if (!ready && nextStep(steps) === null)
    return (
      onceProfilesHeard(steps, () => goOn(steps)) ?? {
        type: "close",
        then: () => startOn(withLinesAgent(steps), (step) => step.kind !== "as"),
      }
    );
  palette.mode = "new";
  palette.steps = steps;
  palette.ready = ready;
  palette.as = false;
  palette.query = "";
  return { type: "stay" };
}

/** Starts asking for a new session, in a project when it is known. With
    one project open the project is known, and is not asked. The
    orchestrator folder is never the project, so a new session from one of
    its rows asks which. The palette opens on the step where it is shut. */
export function beginNew(path: string | null, scope: ProjectScope | null = null): Outcome {
  palette.scope = scope;
  if (!isReady()) return { type: "stay" };
  const only = !scope && workspace.open.length === 1 ? workspace.open[0].path : null;
  const project = (startsIn(path) ? path : null) ?? only;
  if (!palette.open) {
    palette.opened += 1;
    stopLeaving();
    palette.from = "commands";
    palette.came = "";
  } else if (palette.mode === "commands" || palette.mode === "goto") {
    palette.from = palette.mode;
    palette.came = palette.query;
  }
  const outcome = answer(project === null ? [] : [{ kind: "project", path: project }]);
  palette.open = true;
  return outcome;
}

/** The palette on a new session's step, from a button or a key outside it:
    the project's defaults when it is known, else which project. */
export function openNew(path: string | null, scope: ProjectScope | null = null) {
  void refreshHarnesses(path ?? undefined);
  beginNew(path, scope);
}

/** The project a new session is for unless another is picked: the one on
    screen, and none while that is the orchestrator folder or a chat. */
export function projectForNew(): string | null {
  const here = onScreen();
  return startsIn(here) && !isChatsFolder(here) ? here : null;
}

/** Starts asking for a new chat: its defaults' line, which one Enter
    starts. Nothing while the chats folder is not known. */
export function beginChat(): Outcome {
  if (chats.dir === null) return { type: "stay" };
  return beginNew(chats.dir);
}

/** A new chat in the quick chats window, from a button outside it. */
export function openChat() {
  newQuickChat();
}

/** Whether the palette is asking for a new chat. */
export function askingChat(): boolean {
  return palette.mode === "new" && isChatsFolder(projectOfSteps(palette.steps));
}

/** Goes back a step: from the question As asked, to the defaults' line;
    from the questions Change asked, the last answer is taken back, and
    with none given the defaults' line is offered again.
    From that line, go to is where the question came from when it was asked
    there, a project already picked in it; else the project is taken back
    where it was asked, and otherwise the commands list is where the
    question came from. */
export function stepBack() {
  if (palette.mode === "move") {
    palette.mode = "commands";
    palette.destination = null;
    palette.query = palette.came;
    return;
  }
  palette.query = "";
  if (palette.mode === "new" && palette.ready && palette.as) {
    palette.as = false;
    return;
  }
  if (palette.mode === "new" && !palette.ready && palette.steps.length > 1) {
    palette.steps = palette.steps.slice(0, -1);
    return;
  }
  if (palette.mode === "new" && !palette.ready && palette.steps.length === 1) {
    palette.ready = true;
    return;
  }
  if (palette.from === "goto") {
    palette.steps = [];
    palette.ready = false;
    palette.mode = "goto";
    palette.query = palette.came;
    return;
  }
  // A chat's folder is never asked for, so there is no question to go
  // back to.
  const only = (palette.scope?.paths.length ?? workspace.open.length) === 1 || isChatsFolder(projectOfSteps(palette.steps));
  if (palette.steps.length > 0 && !only) {
    palette.steps = [];
    palette.ready = false;
    return;
  }
  palette.steps = [];
  palette.ready = false;
  palette.mode = "commands";
  palette.query = palette.came;
}

/** Gives the keyboard to the sessions pane, which a project with no session
    has instead of a terminal. Called once the page has reacted to the
    project coming forward, so the layout read here is that project's. A folded pane is
    opened first, or peeked over the panes beside it in compact mode and
    while reviewing, so the viewer stays. A window too narrow for the pane
    leaves it folded, as the user set it, and the keyboard goes to the agent
    pane, which has no session to give it to and takes it itself. */
function keyboardToSessions() {
  if (!sessionsShown()) {
    if (compact.on || layout.mode === "reviewing") peekSessions(true);
    else if (!layout.sessionsForced) unfoldSessions();
  }
  focusPane(sessionsShown() ? "sessions" : "agent");
}

/** Picks an item. With `alone` held, a session or project starts a new
    session in its project instead of going to it. */
export function pickItem(item: PaletteItem, alone = false): Outcome {
  if (!pickable(item)) return { type: "stay" };
  switch (item.kind) {
    case "target":
      return { type: "close", then: () => void moveTo(item.token, item.target.device) };
    case "listed":
      return { type: "close", then: () => {
        const listed = watched.listed.get(item.id);
        if (!listed) return;
        revealMachine(listed.path);
        openListed(listed);
      } };
    case "session":
      if (alone) return beginNew(item.session.project);
      return {
        type: "close",
        then: () => {
          revealMachine(item.session.project);
          if (goTo(item.session.key)) focusPane("agent");
        },
      };
    case "past":
      if (alone) return beginChat();
      return {
        type: "close",
        then: () => void (resumePast(item.path, item.transcript) !== null && focusPane("agent")),
      };
    case "project":
      if (alone) return beginNew(item.path);
      return {
        type: "close",
        then: () => {
          revealMachine(item.path);
          bringForward(item.path);
          if (sessions.active !== null) focusPane("agent");
          else void tick().then(keyboardToSessions);
        },
      };
    case "choice": {
      if (!palette.ready && item.step.kind === "project" && palette.scope) {
        const scope = palette.scope;
        const step = item.step;
        void scope.prepare(step.path).then(ok => {
          if (ok && palette.scope === scope && !palette.steps.length) {
            void refreshHarnesses(step.path);
            answer([step]);
          }
        });
        return { type: "stay" };
      }
      if (!palette.ready) return answer([...palette.steps, item.step]);
      // Found from the defaults' line: the defaults with this one answer
      // changed.
      const path = projectOfSteps(palette.steps);
      if (path === null) return { type: "stay" };
      // Another account drops the default account's profile, so the
      // session starts under the profile it would under that account.
      const kin = (step: Step) =>
        item.step.kind === "account" || item.step.kind === "profile" || item.step.kind === "as"
          ? step.kind === item.step.kind
          : step.kind === "agent" || step.kind === "workflow";
      let steps = defaultsFor(path)
        .filter((step) => !(item.step.kind === "account" && step.kind === "profile"))
        .map((step) => (kin(step) ? item.step : step));
      if (item.step.kind === "agent" || item.step.kind === "workflow") steps = withLinesAgent(steps);
      // Agents and teams run in Chord alone, whatever way the line starts.
      if (item.once)
        steps = [
          ...steps.map((step) => (step.kind === "agent" ? { ...step, way: "integrated" as const } : step)),
          item.step,
        ];
      return (
        onceProfilesHeard(steps, () => pickItem(item, alone)) ?? {
          type: "close",
          then: () => startOn(steps, (step) => step === item.step),
        }
      );
    }
    case "ready": {
      const steps = item.steps;
      const path = projectOfSteps(steps);
      const again = (): Outcome =>
        path === null ? { type: "stay" } : { type: "close", then: () => startOn(defaultsFor(path), () => false) };
      return onceProfilesHeard(steps, again) ?? { type: "close", then: () => startOn(steps, () => false) };
    }
    case "change":
      palette.ready = false;
      palette.query = "";
      return { type: "stay" };
    case "as":
      palette.as = true;
      palette.query = "";
      return { type: "stay" };
    case "setting":
      return { type: "close", then: () => openSettingsAt(item.setting.tab, item.setting.row) };
    case "attention":
      return { type: "perform", action: { type: "attention" } };
    case "command":
      switch (item.command) {
        case "new":
          return beginNew(null);
        case "newChat":
          return { type: "close", then: newQuickChat };
        case "newHere":
          return beginNew(onScreen());
        case "newOther": {
          const here = onScreen();
          if (here === null || !startsIn(here)) return { type: "stay" };
          const agent = defaultAgent(here);
          const kind = otherWay(here);
          if (kind === null) return { type: "stay" };
          const account = accountToStart(here);
          return {
            type: "close",
            then: async () => {
              const profile = capsOf(agent).hasProfiles ? await profileToStartHeard(here, account, agent) : null;
              startSession(here, agent, account, null, kind, profile);
            },
          };
        }
        case "open":
          return { type: "close", then: () => void pick() };
        case "newProject":
          return { type: "close", then: openNewProject };
        case "preview":
          return { type: "close", then: () => setView("rendered") };
        case "source":
          return { type: "close", then: () => setView("content") };
        case "wrap":
          return wrapApplies() ? { type: "close", then: toggleWrap } : { type: "stay" };
        case "collapseFolders":
          return { type: "close", then: collapseAll };
        case "setup":
          return { type: "close", then: openSetup };
        case "welcome":
          return { type: "close", then: () => void core().welcomeShow() };
        case "forgetSecret": {
          const session = sessions.active === null ? null : byKey(sessions.active);
          const name = item.secret;
          if (session === null || name === undefined) return { type: "stay" };
          return { type: "close", then: () => void forgetSecret(session, name) };
        }
        case "moveHere":
        case "moveTo": {
          const move = moveCommand();
          if (!move || move.command !== item.command) return { type: "stay" };
          if (move.command === "moveHere") return { type: "close", then: () => void moveHere(move.token) };
          askTargets(move.row);
          const token = move.row.token;
          palette.destination = { token, order: targetsFor(token).map(target => target.device) };
          palette.came = palette.query;
          palette.query = "";
          palette.mode = "move";
          return { type: "stay" };
        }
        case "fork": {
          const key = sessions.active;
          if (key === null || !canFork(key)) return { type: "stay" };
          return {
            type: "close",
            then: () => {
              if (fork(key) !== null) focusPane("agent");
            },
          };
        }
        case "goBack": {
          const key = sessions.active;
          if (key === null) return { type: "stay" };
          return {
            type: "close",
            then: () => {
              focusPane("agent");
              void openBack(key);
            },
          };
        }
      }
    case "action":
      return { type: "perform", action: actionFor(item.action) };
    case "plugin": {
      const command = item.command;
      return { type: "close", then: () => void pickPluginCommand(command) };
    }
  }
}
