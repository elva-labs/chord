import { windowStorage } from "$lib/windowStorage";
import { closeElsewhere, isHosted, projectShowing, unhost } from "$lib/elsewhere.svelte";
import { quickChats } from "$lib/quickChats.svelte";
import type { SessionKind } from "$lib/sessionKind.svelte";
import { untrack } from "svelte";
import { core, type HarnessId, type ProjectInfo, type Workflow } from "$lib/core";
import { closeOwner } from "$lib/browser.svelte";
import { lastSegment } from "$lib/paths";
import { hostOf, isFromSsh, isRemote } from "$lib/remotePath";
import { capsOf, harnessLoad } from "$lib/harness.svelte";
import { accountToStart } from "$lib/accounts.svelte";
import { focusPane, layout } from "$lib/layout.svelte";
import {
  userStarted,
  activeSession,
  byKey,
  closeProject,
  ensureSessionStore,
  forgetLeftover,
  ownerGone,
  create,
  openPast,
  select,
  sessions,
  shownName,
  type HistoryEntry,
  type Session,
} from "$lib/sessions.svelte";
import { closeProject as closeShells } from "$lib/terminals.svelte";
import { drawnIn, file, foldProjects, forgetProject, isActive, sortProjects, touch } from "$lib/projects.svelte";
import {
  closeFolder,
  folderShown,
  isOrchestratorFolder,
  reopenFolder,
  startsIn,
} from "$lib/orchestratorFolder.svelte";
import { chats, isChatsFolder, load as loadChats } from "$lib/chats.svelte";

/**
 * The projects this window has open.
 *
 * More than one can be open at a time, each with its own sessions, and all of
 * them stay alive. Switching project is a change of view, not a teardown:
 * nothing is killed and nothing needs confirming. The layout shows one
 * project's work at a time, and the left pane is where the others live.
 */

const KEY = "chord.workspace";

export const workspace = $state({
  open: [] as ProjectInfo[],
  /** What was picked, for the sessions pane to scroll to. The same session
      may be picked twice. The machine picked in the pane follows, but for a
      project brought forward or a session started. */
  reveal: null as { path: string; keepsMachine?: true } | null,
  offline: [] as string[],
  /** Projects whose machine was found away during this start. */
  away: [] as string[],
  /** Projects kept from when Chord reached machines over ssh, by path.
      Nothing reaches them: they are listed for the user to see and remove,
      and the core is never asked about them. */
  leftover: [] as string[],
  /** Path of the project whose sessions the panes are showing. */
  active: null as string | null,
  error: null as string | null,
  opening: false,
  /** A checkout the changes pane reads in place of its own, for a file an
      agent asked to open from another session's worktree: held for the
      project and the session on screen when it was asked, while the viewer
      is open in agent mode, and let go once any of that changes. */
  viewing: null as { project: string; session: string | null; root: string } | null,
});

export function activeProject(): ProjectInfo | null {
  return (
    workspace.open.find((project) => project.path === workspace.active) ?? null
  );
}

export function projectName(): string {
  return activeProject()?.name ?? "No project";
}

/** The directory the changes pane watches: the whole repository, not the
    subdirectory you happened to open. Null for a folder git knows nothing
    about, which has no changes to show. A session that has moved into a
    worktree is followed there: its changes are the ones to review. So is
    a checkout an agent asked to open a file from, while it is held. */
export function watchRoot(): string | null {
  return viewed() ?? ownRoot();
}

/** The checkout held in place of the pane's own, while it holds: for the
    project and session on screen, with the viewer open in agent mode. */
function viewed(): string | null {
  const project = activeProject();
  const viewing = workspace.viewing;
  if (
    project === null ||
    viewing === null ||
    layout.mode !== "reviewing" ||
    viewing.project !== project.path ||
    viewing.session !== sessions.active
  )
    return null;
  return viewing.root;
}

/** What the pane says while it reads another session's worktree for a
    file an agent asked to open: whose worktree it is. Null while it reads
    its own. */
export function viewingLabel(): string | null {
  const root = viewed();
  if (root === null || root === ownRoot()) return null;
  const owner = sessions.all.find(
    (session) => session.project === workspace.active && session.worktree === root,
  );
  return owner === undefined ? `Showing worktree ${lastSegment(root)}` : `Showing ${shownName(owner)}'s worktree`;
}

/** The directory the changes pane watches for the project and session on
    screen, with no checkout held in its place. */
export function ownRoot(): string | null {
  const project = activeProject();
  if (project === null) return null;
  const worktree = activeSession()?.worktree ?? null;
  if (worktree !== null) return worktree;
  if (!project.isGit) return null;
  return project.repository ?? project.path;
}

/** The changes pane reads `root` in place of its own, for the project and
    session on screen, until either changes or `unfollow` lets it go. */
export function follow(root: string) {
  const project = workspace.active;
  if (project === null) return;
  workspace.viewing = { project, session: sessions.active, root };
}

/** The changes pane reads its own checkout again. */
export function unfollow() {
  workspace.viewing = null;
}

/** The folder a session's files are listed from, the way the changes pane
    lists them for it: the worktree it is in, else its project's
    repository. Null for a folder git knows nothing about. */
export function sessionRoot(session: Session): string | null {
  if (session.worktree !== null) return session.worktree;
  const project = workspace.open.find((candidate) => candidate.path === session.project);
  if (project === undefined || !project.isGit) return null;
  return project.repository ?? project.path;
}

/** The worktree the session on screen moved into, which the changes pane
    follows instead of the project's own, as a name to show, or null while
    it is the project's own. A checkout held for a file an agent asked to
    open is named by `viewingLabel`. */
export function followedWorktree(): string | null {
  const project = activeProject();
  const root = ownRoot();
  if (project === null || root === null) return null;
  const own = project.repository ?? project.path;
  if (root === own) return null;
  return lastSegment(root);
}

/**
 * What a project is called in the pane: its folder's name, and as much of
 * the path above it as it takes to tell it from another open project with
 * the same name, so two `main-truck` checkouts read `work/main-truck` and
 * `spike/main-truck`.
 */
export function projectLabel(path: string): string {
  return projectLabelIn(path, workspace.open);
}

export function projectLabelIn(path: string, scope: ProjectInfo[]): string {
  if (isChatsFolder(path)) return "Chats";
  const project = scope.find((candidate) => candidate.path === path);
  if (project === undefined) return lastSegment(path);
  const others = scope.filter(
    (candidate) => candidate.path !== path && candidate.name === project.name && !isHosted(candidate.path),
  );
  if (others.length === 0) return project.name;
  const segments = (of: string) =>
    of
      .replace(/^chord:\/\/[^/]+/, "")
      .split(/[\\/]+/)
      .filter((segment) => segment !== "");
  const own = segments(path);
  // One at the same path on another machine has no part of the path to be
  // told apart by: the machine's name beside it does that.
  const rest = others.map((other) => segments(other.path)).filter((other) => other.join("/") !== own.join("/"));
  if (rest.length === 0) return project.name;
  for (let depth = 2; depth <= own.length; depth += 1) {
    const tail = own.slice(-depth).join("/");
    if (rest.every((other) => other.slice(-depth).join("/") !== tail))
      return tail;
  }
  return own.join("/");
}

export function isOpen(path: string): boolean {
  return !workspace.offline.includes(path) &&
    workspace.open.some((project) => project.path === path);
}

function sameIdentity(
  a: ProjectInfo["identity"],
  b: ProjectInfo["identity"],
): boolean {
  if (a == null && b == null) return true;
  if (a == null || b == null) return false;
  return a.remote === b.remote && (a.subpath ?? null) === (b.subpath ?? null);
}

/** Re-reads a project's metadata (including its git remote identity) from the
    core and updates it in place when it is open and anything changed. */
export async function refreshProject(path: string): Promise<void> {
  if (!isOpen(path)) return;
  try {
    const info = await core().projectInfo(path);
    const at = workspace.open.findIndex((project) => project.path === path);
    if (at < 0) return;
    const prev = workspace.open[at];
    if (
      prev.name === info.name &&
      prev.repository === info.repository &&
      prev.isGit === info.isGit &&
      prev.branch === info.branch &&
      sameIdentity(prev.identity, info.identity) &&
      prev.identityWhy === info.identityWhy
    ) {
      return;
    }
    workspace.open[at] = info;
  } catch {
    // Non-fatal: keep the last known info.
  }
}

/** A watched project already has a name and a path. Once its session
    is attached, fill in the repository details and store independently. */
export function showHeldProject(path: string, name: string) {
  if (workspace.open.some(project => project.path === path)) return;
  workspace.open.push({ path, name, repository: null, isGit: false });
  save();
  void refreshProject(path);
  void ensureSessionStore(path);
}

/**
 * Opens a folder, or brings it forward if it is already open.
 *
 * Reopening is deliberately not a reload: the sessions already running in that
 * project are the reason to go back to it.
 */
export async function openPath(path: string): Promise<boolean> {
  return (await openProject(path)) !== null;
}

/** Opens a folder as `openPath` does, and answers the path it is open
    under, which the core may have written otherwise, or null when it
    could not be opened, with why in `workspace.error`. A project opened in
    the background leaves the session in front until its user picks one. */
export async function openProject(path: string, where: "front" | "background" = "front", checked?: ProjectInfo): Promise<string | null> {
  workspace.error = null;
  if (isOrchestratorFolder(path)) return showFolder(path) ? path : null;
  if (isChatsFolder(path)) return showChats(path) ? path : null;

  const already = workspace.open.find((project) => project.path === path);
  if (already !== undefined && !workspace.offline.includes(path)) {
    if (where === "front") {
      unhost(already.path);
      bringForward(already.path);
    }
    return already.path;
  }

  try {
    const info = checked ?? await core().projectInfo(path);
    if (isOrchestratorFolder(info.path)) return showFolder(info.path) ? info.path : null;
    if (isChatsFolder(info.path)) return showChats(info.path) ? info.path : null;
    if (isRemote(info.path)) await ensureSessionStore(info.path);
    const accept = openedProjects.get(path);
    if (accept !== undefined) await accept(info);
    else if (!isOpen(info.path)) workspace.open.push(info);
    if (where === "front") bringForward(info.path);
    else save();
    return info.path;
  } catch (error) {
    workspace.error = String(error);
    return null;
  }
}

/** The orchestrator folder is never one of the open projects, where an
    agent could start sessions in it: opening it lists it again in the
    pane, in front, closed or not. */
function showFolder(path: string): boolean {
  reopenFolder();
  bringForward(path);
  return true;
}

/** The chats folder is never one of the open projects. Opened by its
    path it is in front with no chat on screen, where the empty chat state
    offers New chat: a chat comes on screen only when the user picks it,
    from its row, the bubble, go to or New chat. Already in front, it keeps
    what it shows. */
function showChats(path: string): boolean {
  if (workspace.active !== path) activate(path);
  return true;
}

/** Takes the orchestrator folder out of the open projects once the core
    has said where it is, should a version that let it be opened as a
    project have left it on record among them. It is listed as the folder
    from then on, in front if it was. */
export function settleFolder() {
  if (!workspace.open.some((project) => isOrchestratorFolder(project.path))) return;
  workspace.open = workspace.open.filter((project) => !isOrchestratorFolder(project.path));
  save();
}

/** Puts a project in front with no session on screen: only the user's
    pick of a session opens one, so nothing is read on their behalf. */
export function activate(path: string) {
  workspace.active = path;
  sessions.active = null;

  save();
  const project = workspace.open.find((candidate) => candidate.path === path);
  if (project !== undefined || isChatsFolder(path)) {
    core()
      .setWindowTitle(`${projectLabel(path)} — Chord`)
      .catch(() => {});
  }
}

/** Whether a chat is in front: the chats folder is the project on
    screen, which it never is as an open project. */
export function chatInFront(): boolean {
  return isChatsFolder(workspace.active);
}

/** The session that was on screen is gone with none in its place: when it
    was a chat, the chats folder leaves the front for the active project the
    user last used, with no session on screen, or for none when no project
    is active. */
export function chatClosed(was: string | null) {
  if (was === null || sessions.active !== null || byKey(was) !== null || !chatInFront()) return;
  leaveFront(chats.dir);
}

/** Takes a path out of the front: of the other open projects that are
    active, the one the user last used is in front, with no session on
    screen, or none when no other is active. */
function leaveFront(leaving: string | null) {
  const others = workspace.open
    .map((project) => project.path)
    .filter((path) => path !== leaving && isActive(path, null));
  const next = sortProjects(others, "used")[0];
  if (next !== undefined) {
    activate(next);
    return;
  }
  workspace.active = null;
  sessions.active = null;
  save();
}

/** The user brought a project forward, from the sessions pane, go to or
    by opening it: it counts as used. The session on screen stays when it is
    drawn under this project, and the project in front stays the one that
    session runs in. Otherwise the project is in front with no session. A
    session that hangs under its starter in another project is drawn there,
    so bringing the project it runs in forward takes it off the screen. */
export function bringForward(path: string) {
  const current = sessions.active === null ? null : byKey(sessions.active);
  if (current === null || drawnIn(current) !== path) activate(path);
  touch(path);
  workspace.reveal = { path, keepsMachine: true };
}

/** The project on screen, as the sessions pane and the palette both mean
    it: the one in front, except while the session on screen hangs under
    its starter in another project, when it is the starter's. The one in
    front stays the project the session runs in, which is the repository
    the changes pane, the terminal and the window's title follow. */
export function onScreen(): string | null {
  const current = workspace.active;
  const session = sessions.active === null ? null : byKey(sessions.active);
  if (session === null || session.project !== current) return current;
  return drawnIn(session);
}

/** The projects the hooks answer covers: the open ones, the
    orchestrator folder while the sessions pane lists it, and the chats
    folder, each of which takes the same answer and may have a word of its
    own like any project. */
export function hookedProjects(): string[] {
  const paths = workspace.open.map((project) => project.path);
  const folder = folderShown(onScreen());
  if (folder !== null && !paths.includes(folder)) paths.push(folder);
  if (chats.dir !== null && !paths.includes(chats.dir)) paths.push(chats.dir);
  return paths;
}

/** The user picked a session: it comes forward, and its project with it
    when that is another. The project it is drawn under counts as used,
    which for a session hanging under its starter is the starter's. False
    for a key no row has. */
export function goTo(key: string): boolean {
  const session = byKey(key);
  if (session === null) return false;
  closeElsewhere();
  if (isChatsFolder(session.project) && !isChatsFolder(workspace.active)) {
    quickChats.returnTo = sessions.active;
    quickChats.returnProject = workspace.active;
  }
  if (session.project !== workspace.active) activate(session.project);
  select(key);
  if (isChatsFolder(session.project)) quickChats.key = key;
  revealPickedSession(session);
  return true;
}

/** What notes how a row stands before its session is opened, given by
    the module that knows, which stands above this one. */
let opening: (session: Session) => void = () => {};

export function openedWith(note: typeof opening) {
  opening = note;
}

/** Puts a project in front before a past session of it is resumed there. */
export function putInFront(path: string) {
  closeElsewhere();
  if (workspace.active !== path) activate(path);
}

/** A hosted session keeps its card under the project showing it. Cycling
    shows the same row as a direct pick without counting as use. Nothing in
    the sessions pane moves or unfolds for it. */
export function revealPickedSession(session: Session, markUsed = true) {
  opening(session);
  workspace.reveal = { path: drawnIn(session) };
  const host = isHosted(session.project) ? projectShowing(session.token) : null;
  if (markUsed) touch(host ?? drawnIn(session));
}

/** Restores what was behind a chat before it opened in the middle. */
export function restoreChatBehind(key: string) {
  if (sessions.active !== key) return;
  const previous = quickChats.returnTo === null ? null : byKey(quickChats.returnTo);
  if (previous !== null && !isChatsFolder(previous.project)) goTo(previous.key);
  else if (quickChats.returnProject !== null && !isChatsFolder(quickChats.returnProject)) activate(quickChats.returnProject);
  else leaveFront(chats.dir);
}

/** A past chat resumes in front, under the account it ran under. Null
    while the chats folder is unknown. */
export function resumeChat(transcript: HistoryEntry): Session | null {
  const dir = chats.dir;
  if (dir === null) return null;
  if (!isChatsFolder(workspace.active)) { quickChats.returnTo = sessions.active; quickChats.returnProject = workspace.active; }
  if (workspace.active !== dir) activate(dir);
  const session = openPast(dir, transcript, null);
  quickChats.key = session.key;
  return session;
}

/** Starts a session in a project, brought forward, and gives it the
    keyboard. A workflow named starts under it; an agent named, with no
    workflow, starts alone; with neither, the session runs the way a plain
    new session does. The account is the one a new session in the project
    starts under unless named. It runs the way the agent's setting says, unless started the other
    way. A Codex session alone runs under the Codex profile named, on the
    model its file sets. Starting one is the user using the project, so it
    counts as used. Nothing new starts in the orchestrator folder. The row
    started is returned, or null where none is. */
export function startSession(
  path: string,
  agent?: HarnessId,
  account: string | null = accountToStart(path),
  workflow?: Workflow | null,
  kind?: SessionKind,
  profile: string | null = null,
): Session | null {
  if (!startsIn(path)) return null;
  if (workspace.active !== path) activate(path);
  touch(path);
  foldProjects([path], false);
  const live = create(
    path,
    null,
    agent,
    null,
    null,
    null,
    account,
    workflow !== undefined ? workflow : agent === undefined ? undefined : null,
    kind,
  );
  if (profile !== null && capsOf(live.agent).hasProfiles && live.workflow === null) {
    live.profile = profile;
    live.model = null;
  }
  userStarted(live);
  workspace.reveal = { path, keepsMachine: true };
  focusPane("agent");
  return live;
}

/** Opens the native picker. Returns false when the user cancels. */
export async function pick(): Promise<boolean> {
  workspace.opening = true;
  try {
    const path = await core().pickProject();
    if (path === null) return false;
    return await openPath(path);
  } finally {
    workspace.opening = false;
  }
}

/**
 * Opens the folders the app is asked to open from outside the window: named
 * when it started, or later from a terminal or a second launch. None opens
 * before the stored projects on this machine are back, so the one asked for
 * is left in front; a project on another machine arriving later does not
 * take its place.
 */
export function followOpenRequests(restored: Promise<void>): () => void {
  let off: (() => void) | null = null;
  let stopped = false;
  const follow = async () => {
    const unlisten = await core().onOpenRequested(() => void openRequested());
    if (stopped) {
      unlisten();
      return;
    }
    off = unlisten;
    await openRequested();
  };
  void restored.then(follow, follow);
  return () => {
    stopped = true;
    off?.();
  };
}

async function openRequested() {
  for (const path of await core().takeOpened()) await openPath(path);
}

/** Removes a project from the window, detaching from runs started elsewhere. */
export function close(path: string) {
  // The orchestrator folder is closed for good: it leaves the pane.
  if (isOrchestratorFolder(path)) closeFolder();
  // The sessions go first, then every shell of the project at once: a
  // session's busy shells are stopped here before the read its closing
  // starts can hand them on to the project.
  waitingProjects.delete(path);
  openedProjects.delete(path);
  cancelledProjects.get(path)?.();
  cancelledProjects.delete(path);
  workspace.offline = workspace.offline.filter((kept) => kept !== path);
  restoring?.pending.delete(path);
  if (choice?.wanted === path) {
    choice = null;
    unwatch();
  }
  finishRestore();
  closeProject(path);
  ownerGone(`project:${path}`);
  closeShells(path);
  void closeOwner({ kind: "project", path });
  workspace.open = workspace.open.filter((project) => project.path !== path);
  forgetProject(path);

  if (workspace.active !== path) {
    save();
    return;
  }
  const next = workspace.open[0]?.path ?? null;
  workspace.active = next;
  if (next !== null) activate(next);
  else save();
}

/** Takes a project kept from ssh off the list for good. */
export function removeLeftover(path: string) {
  workspace.leftover = workspace.leftover.filter((kept) => kept !== path);
  forgetProject(path);
  forgetLeftover(path);
  save();
}

/** Files a project under Inactive. The project on screen is active by rule,
    so one on screen leaves the front. */
export function makeInactive(path: string) {
  const shown = onScreen() === path;
  file(path);
  if (shown) leaveFront(path);
}

function refusedProject(error: unknown): boolean {
  return typeof error === "object" && error !== null &&
    "kind" in error && error.kind === "projectInfo";
}

const openedProjects = new Map<string, (info: ProjectInfo) => Promise<void>>();
let finishRestore = () => {};
const waitingProjects = new Map<string, () => void>();
const cancelledProjects = new Map<string, () => void>();

/** Retries stored projects when the existing machine signals say it is back. */
export function retryProjects(host: string) {
  for (const [path, retry] of waitingProjects) if (hostOf(path) === host) retry();
}

function save() {
  const open = workspace.open.map((project) => project.path);
  let active = workspace.active;
  // A project still being described keeps its stored place, and stays the
  // one in front while nothing else has been chosen, so a quit before its
  // machine answers loses neither.
  if (restoring !== null) {
    for (const path of restoring.paths) {
      if (restoring.pending.has(path) && !open.includes(path))
        open.splice(placeAmong(open, path, restoring.paths), 0, path);
    }
  }
  const wanted = choice?.wanted ?? null;
  if (wanted !== null && remembersFront(wanted) &&
      (restoring?.pending.has(wanted) || workspace.away.includes(wanted)))
    active = wanted;
  try {
    windowStorage.setItem(KEY, JSON.stringify({ open: [...open, ...workspace.leftover], active }));
  } catch {
    // Non-fatal: the workspace simply does not survive a restart.
  }
}

/**
 * A restore under way: the stored order, the stored projects not yet
 * described, the one stored in front, and what the window last put in front
 * by itself.
 */
type Restore = {
  paths: string[];
  pending: Set<string>;
  wanted: string | null;
  placed: { project: string | null; session: string | null };
};
let restoring: Restore | null = null;
let choice: Restore | null = null;

/** Counts restores, so the answers of one that was reset are ignored. */
let restores = 0;

/** Whether a project or session has been chosen during the restore under
    way, which then leaves what is in front alone from then on. */
let chosen = $state(false);

/** Stops watching for a choice during the restore under way. */
let unwatch: () => void = () => {};

/** Watches what is in front while a restore waits, and takes the first time
    it differs from what the restore put there as chosen, stored at once. */
function watchChoice() {
  unwatch();
  chosen = false;
  unwatch = $effect.root(() => {
    $effect(() => {
      const project = workspace.active;
      const session = sessions.active;
      if (choice === null || untrack(() => chosen)) return;
      if (
        choice.placed.project !== project ||
        choice.placed.session !== session
      ) {
        chosen = true;
        save();
      }
    });
  });
}

/** Where a stored project goes among the open ones: before the first that
    was stored after it or was not stored at all, else at the end. */
function placeAmong(open: string[], path: string, paths: string[]): number {
  const at = paths.indexOf(path);
  const index = open.findIndex((other) => {
    const its = paths.indexOf(other);
    return its === -1 || its > at;
  });
  return index === -1 ? open.length : index;
}

/** Whether the project and session in front are still the ones a restore
    put there, with nothing chosen since. False once no restore is waiting. */
export function untouched(): boolean {
  return restoring !== null && remembersFront(restoring.wanted);
}

/** Whether the saved front still belongs to the restore, even when away. */
export function remembersFront(path: string | null): boolean {
  return choice !== null && choice.wanted === path && !chosen &&
    choice.placed.project === workspace.active &&
    choice.placed.session === sessions.active;
}

/** Takes what is in front now as put there by the restore, not chosen. */
export function restoredInFront() {
  if (choice === null) return;
  choice.placed = { project: workspace.active, session: sessions.active };
}

/**
 * Reopens what the window had last time.
 *
 * Paths are re-described rather than restored from storage: a directory may
 * have been moved, or may have become a repository since, so the core is asked
 * afresh. Every project is asked for at once. Those on this machine are put in
 * the list together, in the order they were stored, and the returned promise
 * settles then. One on another machine is put in when it answers, at its
 * stored place among those open, so a host that is slow or gone holds nothing
 * else up; the map returned names each such project with a promise that
 * settles once it is described or confirmed gone. An unreachable machine
 * keeps its projects listed offline and on record, and existing machine
 * return signals ask for them again. A directory that is
 * gone is dropped quietly rather than opening on an error. A project kept
 * from ssh is listed apart, as `workspace.leftover`.
 *
 * The project stored in front is put in front. While it is on a machine that
 * has not answered, the first project open is put in front instead, and the
 * stored one replaces it on arrival unless a project or session has been
 * chosen since. Once its machine is found away, a late return only fills
 * the list. The stored front stays for the next start until a choice is made.
 */
export async function restore(): Promise<Map<string, Promise<void>>> {
  const arriving = new Map<string, Promise<void>>();
  if (harnessLoad.error !== null) workspace.error = harnessLoad.error;
  let raw: string | null = null;
  try {
    raw = windowStorage.getItem(KEY);
  } catch {
    return arriving;
  }
  if (raw === null) return arriving;

  let stored: { open?: unknown; active?: unknown };
  try {
    stored = JSON.parse(raw);
  } catch {
    return arriving;
  }

  const kept = Array.isArray(stored.open)
    ? stored.open.filter((path): path is string => typeof path === "string")
    : [];
  workspace.leftover = [...new Set(kept.filter(isFromSsh))];
  const paths = kept.filter((path) => !isFromSsh(path));
  const wanted = typeof stored.active === "string" && !isFromSsh(stored.active) ? stored.active : null;
  const remote = (path: string) => isRemote(path);

  const state = {
    paths,
    pending: new Set(paths),
    wanted,
    placed: { project: workspace.active, session: sessions.active },
  };
  restoring = state;
  choice = state;
  watchChoice();
  const mine = (restores += 1);
  let localIn = false;
  const finish = finishRestore = () => {
    if (localIn && state.pending.size === 0 && restoring === state) {
      restoring = null;
    }
  };

  const asked = paths.map((path) => ({
    path,
    info: core()
      .projectInfo(path)
      .catch((error: unknown) => {
        if (remote(path) && !refusedProject(error)) return undefined;
        return null;
      }),
  }));

  const insert = (info: ProjectInfo) => {
    if (isOpen(info.path) || isOrchestratorFolder(info.path) || isChatsFolder(info.path)) return;
    const open = workspace.open.map((project) => project.path);
    workspace.open.splice(placeAmong(open, info.path, paths), 0, info);
  };
  const front = () => {
    if (!untouched()) return;
    let target: string | null = null;
    if (wanted !== null && !workspace.away.includes(wanted) &&
        (isOpen(wanted) || isChatsFolder(wanted))) {
      if (workspace.active !== wanted) target = wanted;
    } else if (localIn && workspace.active === null) {
      target = workspace.open.find(
        (project) => !workspace.offline.includes(project.path),
      )?.path ?? null;
    }
    if (target === null) return;
    activate(target);
    restoredInFront();
    save();
  };

  for (const entry of asked.filter((entry) => remote(entry.path))) {
    let resolve!: () => void;
    const arrived = new Promise<void>((done) => (resolve = done));
    cancelledProjects.set(entry.path, resolve);
    let busy = false;
    const accept = async (info: ProjectInfo | null | undefined) => {
      if (restores !== mine || !state.pending.has(entry.path)) return;
      if (info === undefined) {
        if (!workspace.away.includes(entry.path)) workspace.away.push(entry.path);
        if (!workspace.open.some((project) => project.path === entry.path)) {
          workspace.offline.push(entry.path);
          const open = workspace.open.map((project) => project.path);
          workspace.open.splice(placeAmong(open, entry.path, paths), 0, {
            path: entry.path,
            name: lastSegment(entry.path),
            repository: null,
            isGit: false,
          });
        }
        save();
        return;
      }
      if (info !== null) {
        await ensureSessionStore(info.path);
        if (restores !== mine || !state.pending.has(entry.path)) return;
      }
      workspace.open = workspace.open.filter((project) => project.path !== entry.path);
      workspace.offline = workspace.offline.filter((path) => path !== entry.path);
      if (info !== null) insert(info);
      else {
        workspace.away = workspace.away.filter((path) => path !== entry.path);
        if (choice?.wanted === entry.path) choice.wanted = null;
      }
      waitingProjects.delete(entry.path);
      cancelledProjects.delete(entry.path);
      openedProjects.delete(entry.path);
      state.pending.delete(entry.path);
      front();
      save();
      finish();
      resolve();
    };
    waitingProjects.set(entry.path, () => {
      if (busy) return;
      busy = true;
      void core().projectInfo(entry.path)
        .then(accept, (error: unknown) =>
          accept(refusedProject(error) ? null : undefined))
        .finally(() => (busy = false));
    });
    openedProjects.set(entry.path, accept);
    void entry.info.then(accept);
    arriving.set(entry.path, arrived);
  }

  const here = asked.filter((entry) => !remote(entry.path));
  // The chats folder is known before the local projects go in, so it is
  // never opened among them and a chat in front at the quit is in front again.
  const chatsAsked = loadChats();
  const local = await Promise.all(here.map((entry) => entry.info));
  await chatsAsked;
  if (restores !== mine) return arriving;
  for (const info of local) if (info != null) insert(info);
  for (const entry of here) state.pending.delete(entry.path);
  localIn = true;
  front();
  finish();
  return arriving;
}

/** Test seam. */
export function reset() {
  restoring = null;
  choice = null;
  finishRestore = () => {};
  openedProjects.clear();
  workspace.away = [];
  waitingProjects.clear();
  cancelledProjects.clear();
  workspace.offline = [];
  unwatch();
  chosen = false;
  restores += 1;
  workspace.open = [];
  workspace.leftover = [];
  workspace.active = null;
  workspace.error = null;
  workspace.opening = false;
  workspace.viewing = null;
}
