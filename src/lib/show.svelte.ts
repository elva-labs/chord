/**
 * A place in a file, shown in the viewer: what the agent asked for through
 * its show tool, or a reference in its output the user clicked.
 *
 * The request names the file absolutely and where the agent runs. The
 * project is the open one under which either lies, brought forward if it
 * is not the one on screen; the file is then opened relative to what the
 * changes pane watches for it, the project or the worktree a session moved
 * into.
 *
 * In editor mode the place opens in the editor instead: the file as a tab at
 * its line, a diff as that tab's Diff view.
 *
 * What an agent asks to open is for its own session's viewer. While the
 * user is looking at another session, the call is held on the agent's
 * session rather than opened over what the user is reading, and opens
 * when they switch to it. One viewer holds one thing, so only the latest
 * call is kept. A call from the session on screen, or from no session the
 * window knows, opens at once.
 */

import type {
  DiffRequest,
  NameRequest,
  NotifyRequest,
  ShowRequest,
  TerminalRequest,
} from "$lib/core";
import { openFile } from "$lib/editor.svelte";
import type { NamedFile } from "$lib/fileLinks";
import {
  cannotShow,
  comeBackTo,
  files,
  isChanged,
  settled,
  showDiff,
  showNamed,
  showRange,
  type WayBack,
} from "$lib/files.svelte";
import { core } from "$lib/core";
import { changesVisible, enterReview, focusPane, layout, terminalVisible, togglePane, toggleTerminal } from "$lib/layout.svelte";
import { lastSegment } from "$lib/paths";
import type { TurnChange } from "$lib/turnChange";
import {
  agentNamed,
  byKey,
  noted,
  runningByToken,
  sessions,
  shownName,
  type Session,
} from "$lib/sessions.svelte";
import { create as createShell, ownerOnScreen as shellOwner } from "$lib/terminals.svelte";
import {
  activate,
  follow,
  ownRoot,
  unfollow,
  watchRoot,
  workspace,
} from "$lib/workspace.svelte";
import { chats, isChatsFolder } from "$lib/chats.svelte";

/** Whether `path` is `root` or under it. A path with a `.` or `..` folder
    in it is under nothing: what it names is not what its text starts with. */
export function within(path: string, root: string): boolean {
  if (dotted(path)) return false;
  if (path === root) return true;
  const base = root.replace(/[\\/]+$/, "");
  return path.startsWith(`${base}/`) || path.startsWith(`${base}\\`);
}

function dotted(path: string): boolean {
  return path.split(/[\\/]/).some((part) => part === "." || part === "..");
}

/** `path` relative to `root`, or null when it is not under it. */
export function relativeTo(path: string, root: string): string | null {
  if (!within(path, root)) return null;
  const base = root.replace(/[\\/]+$/, "");
  return path.slice(base.length + 1).replace(/\\/g, "/");
}

/** The open project a request is for: the deepest one either the agent's
    directory or the file is under. A file in the chats folder is the
    chats', and so is one a chat asks for that is under no open project.
    Null when it is for neither. */
export function projectFor(request: ShowRequest): string | null {
  const dir = chats.dir;
  if (dir !== null && within(request.path, dir)) return dir;
  const candidates = workspace.open
    .map((project) => project.path)
    .filter((path) => within(request.cwd, path) || within(request.path, path))
    .sort((a, b) => b.length - a.length);
  if (candidates[0] !== undefined) return candidates[0];
  return dir !== null && within(request.cwd, dir) ? dir : null;
}

/** Shows the place now, or does nothing for a file outside every open
    project: for a place the user asked for by clicking. */
export async function showPlace(request: ShowRequest) {
  const project = projectFor(request);
  if (project === null) return;
  await openPlace(request, project);
}

/** The agent asked to show the place: now when its session is on screen,
    else when the user switches to it. */
export async function showRequested(request: ShowRequest) {
  const project = projectFor(request);
  if (project === null) return;
  if (held(request, () => openPlace(request, project))) return;
  await openPlace(request, project);
}

async function openPlace(request: ShowRequest, project: string) {
  const relative = await placed(request, project);
  if (relative === null) return;
  if (layout.mode === "editing") {
    await openFile(relative, { line: request.from, to: request.to, note: request.note });
    return;
  }
  await showRange(relative, request.from, request.to, request.note);
}

/** The agent asked to open the file's diff, against the last commit or in
    the commit or range it named: the same way, or not at all for a file
    outside every open project. */
export async function diffRequested(request: DiffRequest) {
  const project = projectFor({ ...request, from: 1, to: 1 });
  if (project === null) return;
  const open = async () => {
    const relative = await placed(request, project);
    if (relative === null) return;
    if (layout.mode === "editing") {
      await openFile(relative, {
        view: "diff",
        note: request.note,
        change: { rev: request.commit ?? null },
      });
      return;
    }
    await showDiff(relative, request.note, request.commit ?? null);
  };
  if (held(request, open)) return;
  await open();
}

/** Brings the request's project forward, and the checkout the file is in
    when the request names one other than the pane's own: the project's
    main checkout or a worktree of it is read from there, in agent mode.
    Waits for the tree of that root to be read, then gives the file
    relative to it, or null when the viewer cannot show it, which the
    viewer then says. */
async function placed(
  request: { path: string; root?: string | null },
  project: string,
): Promise<string | null> {
  if (workspace.active !== project) activate(project);
  const wanted = request.root ?? null;
  if (wanted !== null && wanted === ownRoot()) unfollow();
  else if (wanted !== null) {
    if (!(await checkoutOf(project, wanted))) {
      cannotShow(
        request.path,
        `${lastSegment(wanted)} is not a worktree of ${lastSegment(project)}, so this file can't be shown here.`,
      );
      return null;
    }
    // The editor edits the session's own checkout: another session's
    // worktree is not opened under it.
    if (layout.mode === "editing") {
      cannotShow(
        request.path,
        `This file is in ${ownerOf(project, wanted)}, and the editor works in this session's checkout. Leave editor mode to see it there.`,
      );
      return null;
    }
    // The checkout is held only while the viewer is open in agent mode.
    enterReview();
    follow(wanted);
  }
  await settled();
  const root = watchRoot() ?? project;
  const relative = relativeTo(request.path, root) ?? relativeTo(request.path, project);
  if (relative === null) {
    cannotShow(
      request.path,
      `This file is outside ${lastSegment(project)}, so it can't be shown here.`,
    );
  }
  return relative;
}

/** Whether `root` is one of the project's checkouts: its repository, the
    worktree a session of it runs in, or a worktree the workbench made for
    it, as git lists them. */
async function checkoutOf(project: string, root: string): Promise<boolean> {
  const info = workspace.open.find((open) => open.path === project);
  if (info === undefined) return false;
  if (root === (info.repository ?? info.path)) return true;
  if (sessions.all.some((session) => session.project === project && session.worktree === root))
    return true;
  try {
    const trees = await core().worktrees(info.repository ?? project, [lastSegment(root)]);
    return trees.some((tree) => tree.path === root);
  } catch {
    return false;
  }
}

/** Whose checkout `root` is, as the viewer says it: a session's worktree
    by the session's name, else the worktree by its folder's. */
function ownerOf(project: string, root: string): string {
  const owner = sessions.all.find(
    (session) => session.project === project && session.worktree === root,
  );
  return owner === undefined
    ? `the worktree ${lastSegment(root)}`
    : `${shownName(owner)}'s worktree`;
}

/** The open project a request with only a directory is for. */
export function projectOf(cwd: string): string | null {
  return projectFor({
    path: cwd,
    from: 1,
    to: 1,
    note: null,
    cwd,
    session: null,
  });
}

/** Opens a terminal in the project with the command typed at the prompt,
    from the directory the agent runs in when that is not the project. The
    shell belongs to the calling session; a call from no session the window
    knows opens it beside what is on screen, as one opened by hand. */
export function terminalRequested(request: TerminalRequest) {
  const project = projectOf(request.cwd);
  // A chat has no project terminal.
  if (project === null || isChatsFolder(project)) return;
  const open = () => {
    if (workspace.active !== project) activate(project);
    const inside = relativeTo(request.cwd, project);
    const command =
      inside === null || inside === ""
        ? request.command
        : `cd '${inside.replace(/'/g, "'\\''")}' && ${request.command}`;
    const caller = sessionFor(request);
    const owner = caller === null ? shellOwner() : { project, session: caller.key };
    if (owner === null) return;
    createShell(owner, command);
    if (!terminalVisible()) toggleTerminal();
    else focusPane("terminal");
  };
  if (held(request, open)) return;
  open();
}

/** The session a request is from: the running row whose token it names, in
    whichever project. A plugin names a session by the agent's id, which
    the core turns into the token before the request gets here. A request
    that names no session, or one no running row answers to, is from none
    of the workbench's: each session it starts names itself in every call,
    so an agent started outside it in the project's directory, with the
    same tools, is not one of its rows, nor is a call naming a token the
    window never gave out, one left over from a session that has stopped,
    or an agent's id, which the tools answer with and the sessions pane
    shows. */
export function sessionFor(request: { session: string | null }): Session | null {
  return runningByToken(request.session);
}

/** What each session's agent asked to open while the user was looking at
    another session, by session key: the latest call, to open on switching. */
const heldOpens = new Map<string, () => void | Promise<void>>();

/** The request's session when it is one the window knows and the user is
    looking at another: what it asks to open waits. Null when the request is
    from the session on screen, or from no session the window knows. */
export function elsewhere(request: { session: string | null }) {
  const session = sessionFor(request);
  if (session === null || session.key === sessions.active) return null;
  return session;
}

/** Holds `open` on the request's session when that session is not the one
    on screen, to run when the user switches to it, and says so. False when
    the request is from the session on screen, or from no session the window
    knows: the caller opens it now. */
export function held(
  request: { session: string | null },
  open: () => void | Promise<void>,
): boolean {
  const session = elsewhere(request);
  if (session === null) return false;
  heldOpens.set(session.key, open);
  return true;
}

/** The user switched to a session: what its agent asked to open while
    they were elsewhere opens now. Resolves once it is open. */
export async function switched(key: string): Promise<void> {
  for (const stale of heldOpens.keys()) {
    if (byKey(stale) === null) heldOpens.delete(stale);
  }
  const open = heldOpens.get(key);
  if (open === undefined) return;
  heldOpens.delete(key);
  await open();
}

/** Forgets what was held, for tests. */
export function resetHeld() {
  heldOpens.clear();
}

/** Leaves the agent's line on its session's row. */
export function notified(request: NotifyRequest) {
  const project = projectOf(request.cwd);
  if (project === null) return;
  const session = sessionFor(request);
  if (session === null) return;
  noted(session.key, request.text);
}

/** Names the agent's row with the name it gave its conversation, where
    the row takes one. */
export function nameRequested(request: NameRequest) {
  if (projectOf(request.cwd) === null) return;
  const session = sessionFor(request);
  if (session === null) return;
  agentNamed(session.key, request.name);
}

/** A path as the agent reads it, taken against where it runs. */
function taken(path: string, base: string): string {
  return /^(?:[A-Za-z]:[\\/]|[\\/]|chord:\/\/)/.test(path)
    ? path
    : path.startsWith("~/")
      ? path
      : `${base.replace(/[\\/]+$/, "")}/${path.replace(/^\.\//, "")}`;
}

/** A path with its `.` and `..` parts walked, so what it names is what
    is checked, its parts joined by the separator it starts with. */
function resolved(path: string): string {
  const head = /^(?:chord:\/\/[^/]*|[A-Za-z]:)?/.exec(path)?.[0] ?? "";
  const kept: string[] = [];
  for (const part of path.slice(head.length).split(/[\\/]/)) {
    if (part === "..") kept.pop();
    else if (part !== "." && part !== "") kept.push(part);
  }
  const sep = /[\\/]/.exec(path.slice(head.length))?.[0] ?? "/";
  return `${head}${sep}${kept.join(sep)}`;
}

/** What opens a file a session's message mentions, by the path its agent
    was told: the file's changes in the viewer when it has some, the file
    as it is when not. Null for a folder, or a file outside the session's
    project and worktree, which the viewer does not show. */
export function mentionOpener(key: string, path: string): (() => void) | null {
  const session = byKey(key);
  if (session === null || path.endsWith("/")) return null;
  const base = session.cwd ?? session.startIn ?? session.project;
  const absolute = resolved(taken(path, base));
  const homes = [session.worktree, session.project].filter((home) => home !== null);
  if (!homes.some((home) => within(absolute, home))) return null;
  return () => void diffRequested({ path: absolute, note: null, cwd: base, session: session.token });
}

/** Opens a file an answer of the session on screen names, by its path in
    the folder the session works in: in the viewer, in the view the user has
    on, or in editor mode as a tab, on its diff when it has changed. The
    keyboard goes to the viewer's pane, where Escape closes it and `back`
    leads the keyboard to the name again; in editor mode it stays on the
    name. The name is held once, before anything moves it. Does nothing once
    the user has gone to another session. */
export async function openNamed(
  key: string,
  file: NamedFile,
  turn: () => Promise<TurnChange | null>,
  back: WayBack,
) {
  const wanted = () => sessions.active === key;
  if (layout.mode !== "editing") back.hold();
  unfollow();
  await settled();
  if (!wanted()) return;
  if (layout.mode === "editing") {
    const diff = isChanged(file.path);
    await openFile(file.path, { view: diff ? "diff" : "edit", line: file.lines?.from, to: file.lines?.to });
    if (diff && file.lines !== null && files.selected === file.path)
      files.target = { path: file.path, line: file.lines.from, to: file.lines.to };
    return;
  }
  // A pane that is not drawn comes out first: it reads its folder as it
  // comes, and holds nothing before that.
  if (!changesVisible()) {
    if (!layout.changesChosen) togglePane("changes");
    enterReview();
    await settled();
  }
  if (!(await showNamed(file.path, { lines: file.lines, turn, wanted }))) return;
  comeBackTo(back);
  focusPane("changes");
}

/** A reference in a session's output was clicked: a path the agent wrote,
    taken against where the agent runs. */
export function referenced(key: string, path: string, line: number) {
  const session = byKey(key);
  if (session === null) return;
  const base = session.cwd ?? session.startIn ?? session.project;
  const absolute = taken(path, base);
  void showPlace({
    path: absolute,
    from: line,
    to: line,
    note: null,
    cwd: base,
    session: session.token,
  });
}
