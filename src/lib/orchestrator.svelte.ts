/**
 * The orchestrator, as the panes show it.
 *
 * A session that directs others is a session like any other: an agent in a
 * project, on the same keys and in the same panes. Any session may start
 * others, and one that follows a workflow is its orchestrator.
 *
 * The sessions a session starts hang under it in the pane, one line each
 * on a rail from its dot, wherever they run, and speak up only when one of
 * them needs a permission. The place to go is the session that started
 * them, not the session it started.
 *
 * A chat belongs to no project, so the sessions a chat starts are drawn in
 * their own projects as rows of their own, each tagged with the chat that
 * started it, and the chat's row says where they run.
 */

import { heldHere } from "$lib/movedAway.svelte";
import { dirsOf } from "$lib/accounts.svelte";
import { parentsFrom, resumesWords } from "$lib/autoResume.svelte";
import { core, type Worktree } from "$lib/core";
import {
  trustPending,
  oneLine,
  placeTextOf,
  startedFor,
  treeRemoved,
  treesMadeBy,
  typeLine,
} from "$lib/conductor.svelte";
import { linkFor, send as sendIntegrated, takesMessage } from "$lib/integrated.svelte";
import { lastSegment } from "$lib/paths";
import { isChatsFolder } from "$lib/chats.svelte";
import { inEarlier } from "$lib/earlier.svelte";
import {
  restIsTold,
  activeShown, everyPast, historyLabel, isLive, isStopping, knownActive, lastActive, mainOrActive, pastStarter,
  rowStarter, shownName, sessions, since, statusLabel, turnAt, type HistoryEntry, type Session,
} from "$lib/sessions.svelte";
import { shown } from "$lib/unseen";
import { projectLabel, workspace } from "$lib/workspace.svelte";
import { drawnWith } from "$lib/projects.svelte";
import { secretWaits } from "$lib/secrets.svelte";

/** A started session that is waiting on the user: it needs a permission, a
    secret or trust in its folder, which only the user can give. Everything
    else it waits on is its orchestrator's to hear, so its row speaks up for
    nothing else. Its dot has the ring by this wherever one is drawn, and it
    is what the counts call asking. */
export function isAsking(session: Session): boolean {
  return !!session.needsUser || trustPending(session.key) || isLive(session) && (session.needs === "permission" || secretWaits(session.token));
}

/** The rows by token, the live one taking a token a row that has
    stopped holds as well, else the first in the window's order. */
const named = $derived.by(() => {
  const index = new Map<string, Session>();
  for (const session of sessions.all) {
    const held = index.get(session.token);
    if (held === undefined || (!isLive(held) && isLive(session)))
      index.set(session.token, session);
  }
  return index;
});

/** Each session's starter row, the rows each starter has hanging under it
    and the rows each caller started, worked out once for all of them
    whenever a row comes, goes or is told who started it. */
const tree = $derived.by(() => {
  const parents = new Map<string, Session>();
  const children = new Map<string, Session[]>();
  const started = new Map<string, Session[]>();
  const own = new Map<string, Session[]>();
  const chats = new Map<string, Session>();
  for (const session of sessions.all) {
    const id = startedFor(session.key);
    if (id !== null) {
      const list = started.get(id);
      if (list === undefined) started.set(id, [session]);
      else list.push(session);
    }
    const owner = rowStarter(session);
    let parent = owner ? starterOf(session, owner) : null;
    if (parent !== null && isChatsFolder(parent.project) && !isChatsFolder(session.project)) {
      if (mainOrActive(session)) {
        chats.set(session.key, parent);
        parent = null;
      }
    }
    if (parent === null) {
      const list = own.get(session.project);
      if (list === undefined) own.set(session.project, [session]);
      else list.push(session);
      continue;
    }
    parents.set(session.key, parent);
    const list = children.get(parent.key);
    if (list === undefined) children.set(parent.key, [session]);
    else list.push(session);
  }
  return { parents, children, started, own, chats };
});

/** The row a starter's token names, other than the session's own. */
function starterOf(session: Session, token: string): Session | null {
  const found = named.get(token);
  if (found === undefined) return null;
  if (found !== session) return found;
  return (
    sessions.all.find((candidate) => candidate !== session && candidate.token === token) ?? null
  );
}

/** What one orchestrator has running, for the line under its name and its
    dot: how many are live, how many are waiting on you, and whether any is
    at work right now. */
export function summary(session: Session): {
  running: number;
  asking: number;
  working: boolean;
} {
  const started = tree.started.get(session.token) ?? [];
  return {
    running: started.filter(isLive).length,
    asking: started.filter(isAsking).length,
    working: started.some((child) => isLive(child) && child.working),
  };
}

/** Whether an orchestrator's dot should breathe: its own agent is at work,
    or one it started is. A child that is asking shows in the summary line
    and the fold's accent rather than here, so it does not stop the dot. The
    orchestrator's own call for attention does: its permission ring or its
    unread accent is the row's state, and a working child does not paint
    over it. */
export function conducting(session: Session): boolean {
  if (session.working) return true;
  if (session.unread || session.needsUser || session.needs === "permission") return false;
  return summary(session).working;
}

/** Whether a session has nothing more to do until it is told something: it
    is not running, or its last turn is over with nothing left in the
    background, no session of its own at work and no turn it goes on with
    by itself. One resumed that no turn has begun in since is at rest too.
    Where nothing says a turn ended, a running session is not done. Whether it is unread has no say in it. */
export function isDone(session: Session): boolean {
  if (isAsking(session)) return false;
  if (!isLive(session)) return true;
  const untouched =
    session.resumedFrom !== null && session.status === "running" && session.turns === 0 && session.prompt === null && restIsTold(session);
  return (
    (session.turnEnd !== null || untouched) &&
    session.background.length === 0 &&
    !session.working &&
    !summary(session).working &&
    resumesWords(session) === null
  );
}

/** How many of the sessions a session started run, ask and are done, each
    counted once. */
export function startedCounts(rows: Session[]): { running: number; asking: number; done: number } {
  const asking = rows.filter(isAsking).length;
  const done = rows.filter(isDone).length;
  return { running: rows.length - asking - done, asking, done };
}

/** What a session is doing, in the words every place that says it uses:
    the status bar, a row's words and its dot's hover, a started session's
    line. It decides as the dot does, so a session at rest while
    sessions it started work says how many of them do rather than idle. */
export function stateWord(session: Session | null): string {
  if (session !== null && session.status === "running" && session.workflowLost === null && !session.working && conducting(session)) {
    const count = startedRows(session).filter((child) => isLive(child) && child.working).length;
    return count === 1 ? "a session working" : `${count} sessions working`;
  }
  // At rest on a usage limit it goes on after by itself: when.
  if (session !== null && !session.working && session.needs === null) {
    const resumes = resumesWords(session);
    if (resumes !== null) return resumes;
  }
  return statusLabel(session);
}

/** What the status bar says the session on screen is doing: its state
    word, or for an integrated session waiting on the user before it can
    run, what it waits for, and while it asks, whether it asks a question
    or a permission. */
export function sessionState(session: Session | null): string {
  if (session !== null && session.kind === "integrated") {
    const link = linkFor(session.key);
    if (link.untrusted) return "asks to trust the folder";
    if (link.conversation.notLoggedIn) return "not signed in";
    if (session.status === "running" && session.needs === "permission")
      return link.conversation.open[0]?.asked.type === "questionAsked" ? "asks you" : "waits for permission";
  }
  return stateWord(session);
}

/** The line under an orchestrator's name: what it has out, and how much of
    it is waiting on you. */
export function summaryLine(session: Session): string | null {
  const { running, asking } = summary(session);
  if (running === 0) return null;
  return asking === 0
    ? `${running} running`
    : `${running} running, ${asking} asking`;
}

/** The row of the session that started this one, while the window has
    it. A session whose starter is gone has no parent here. */
export function parentOf(session: Session): Session | null {
  return tree.parents.get(session.key) ?? null;
}

/** The sessions that hang under a session's row, in the order they were
    started. */
export function childrenOf(session: Session): Session[] {
  return tree.children.get(session.key) ?? [];
}

/** The sessions drawn under a project's name: its own, and active children whose
    starter the window no longer has. A session started by one still here
    hangs under that one instead, whichever project it runs in. */
export function ownFor(project: string): Session[] {
  return (tree.own.get(project) ?? []).filter(row =>
    mainOrActive(row) || isAsking(row) || childrenOf(row).some(child => mainOrActive(child) || isAsking(child)),
  );
}

/** A child's name is read as it is drawn: a starter can have a thousand of
    them behind a fold that is closed. */
export type FinishedChild = { id: string; at: number; readonly label: string } &
  ({ session: Session } | { path: string; transcript: HistoryEntry });

/** A starter can have children in several projects and on several machines.
    Quick chats have no project rail, so their Done list includes dormant rows. */
const finished = $derived.by(() => {
  const groups = new Map<string, FinishedChild[]>();
  function add(owner: string, child: FinishedChild) {
    const rows = groups.get(owner) ?? [];
    rows.push(child);
    groups.set(owner, rows);
  }
  for (const row of sessions.all) {
    const away = isPutAway(row);
    if (!away && (mainOrActive(row) || isAsking(row))) continue;
    const parent = parentOf(row);
    if (!away && parent && !isChatsFolder(parent.project)) continue;
    const owner = rowStarter(row);
    if (owner) add(owner, {
      id: row.key, at: lastActive(row), get label() { return shownName(row); }, session: row,
    });
  }
  for (const path of Object.keys(sessions.history)) {
    for (const transcript of everyPast(path)) {
      const owner = pastStarter(path, transcript.id);
      if (owner) add(owner, {
        id: transcript.id, at: turnAt(transcript), get label() { return historyLabel(transcript); }, path, transcript,
      });
    }
  }
  for (const rows of groups.values()) rows.sort((a, b) => b.at - a.at);
  return groups;
});

export function finishedBy(starter: Session | HistoryEntry): FinishedChild[] {
  const token = "key" in starter ? starter.token : sessions.tokens[starter.id]?.token;
  return token ? finished.get(token) ?? [] : [];
}

/** Whether nothing was said or done in a session since it was resumed. */
const onlyResumed = (session: Session) =>
  session.resumedFrom !== null && session.turns === 0 && session.prompt === null && !session.working && !isAsking(session);

/** Whether a started session was put away under its starter's Done: it is
    moved away, has nothing to do or was only opened from there, and neither it nor a session it started
    asks or is unread. */
export function isPutAway(session: Session): boolean {
  const asks = (row: Session) => row.unread || row.needs !== null || isAsking(row);
  return (
    inEarlier(session, knownActive(session) ?? 0) &&
    parentOf(session) !== null &&
    (isDone(session) || onlyResumed(session)) &&
    !asks(session) &&
    !childrenOf(session).some(asks)
  );
}

/** The chat that started a session drawn in its own project, while the
    window has that chat. */
export function chatOf(session: Session): Session | null {
  return tree.chats.get(session.key) ?? null;
}

/** The line under a chat's name while sessions it started run: how many,
    and the one project they run in or how many projects. Null while none
    does. */
export function chatLine(chat: Session): string | null {
  const live = startedRows(chat).filter(isLive);
  if (live.length === 0) return null;
  const places = new Set(live.map((session) => session.project));
  if (places.size === 1) return `${live.length} in ${projectLabel(live[0].project)}`;
  return `${live.length} in ${places.size} projects`;
}

/** The live sessions a chat started, for the dots beside its line. */
export function chatStarted(chat: Session): Session[] {
  return startedRows(chat).filter(isLive);
}

/** What a live session is up to that its conversation or an ask says: a
    secret or a question open, or a turn, a compaction or a message waiting
    for one. A message that failed to send or was dropped is no work. A
    started session is a row of its own, held by its own state. */
function doing(session: Session): "working" | "asking" | null {
  if (secretWaits(session.token)) return "asking";
  if (session.kind !== "integrated") return null;
  const conversation = linkFor(session.key).conversation;
  if (conversation.open.length > 0) return "asking";
  const pending = conversation.waiting.some(
    (message) => message.state !== "failed" && message.state !== "dropped",
  );
  return conversation.working || pending ? "working" : null;
}

drawnWith({ ownFor, childrenOf, parentOf, doing });

/** A worktree found under a project, with the project it is under. */
export type LeftTree = Worktree & { project: string };

/**
 * The worktrees the sessions' starts made that nothing is running in, as
 * each session's were last read.
 *
 * A start that asked for a worktree leaves one behind when the session it
 * was made for ends, so the board says how many are there and offers to
 * take away the ones git will part with.
 */
export const leftBehind = $state<{ trees: LeftTree[]; loading: boolean }>({
  trees: [],
  loading: false,
});

/** The trees that can go: the branch holds nothing the project's own lacks,
    and there is no uncommitted work in the tree. */
export function removable(trees: LeftTree[]): LeftTree[] {
  return trees.filter((tree) => tree.merged && !tree.dirty);
}

/** The read of the worktrees left behind that is under way or was the last,
    and the session whose trees it is to go on with. */
const reads: { last: Promise<void>; next: Session | null } = {
  last: Promise.resolve(),
  next: null,
};

/** The trees the session's starts made in the open projects that no live
    session is running in, by project. */
function standingFor(session: Session): Map<string, string[]> {
  const standing = new Map<string, string[]>();
  for (const tree of treesMadeBy(session.token)) {
    if (inUse(tree.path) || !workspace.open.some((open) => open.path === tree.project)) continue;
    standing.set(tree.project, [...(standing.get(tree.project) ?? []), lastSegment(tree.path)]);
  }
  return standing;
}

/** Reads the worktrees the session's starts left behind, every time it is
    asked: a checkout's watcher hears nothing of the worktrees inside it.
    One read runs at a time: asked for meanwhile, it goes on once more when
    it is done, for the session asked for last. */
export function readWorktrees(session: Session): Promise<void> {
  reads.next = session;
  if (!leftBehind.loading) reads.last = readOn();
  return reads.last;
}

/** Reads until nothing more is asked for. With nothing to ask the core it
    ends before it returns, so it says itself that it is done. */
async function readOn(): Promise<void> {
  leftBehind.loading = true;
  try {
    while (reads.next !== null) {
      const session = reads.next;
      reads.next = null;
      const found: LeftTree[] = [];
      for (const [project, names] of standingFor(session)) {
        try {
          for (const tree of await core().worktrees(project, names))
            if (names.includes(tree.name) && !inUse(tree.path)) found.push({ ...tree, project });
        } catch {
          // A project that cannot say is passed over.
        }
      }
      const made = treesMadeBy(session.token).map((tree) => treeKey(tree.project, lastSegment(tree.path)));
      leftBehind.trees = [
        ...leftBehind.trees.filter((left) => !made.includes(treeKey(left.project, left.name))),
        ...found,
      ];
    }
  } finally {
    leftBehind.loading = false;
  }
}

const treeKey = (project: string, name: string) => `${project}\n${name}`;

/** Removes the trees that can go of those given, which the session's
    starts left behind, one at a time, and reads what is left. A tree the
    core will not part with stays, and says why on the next read. */
export async function cleanWorktrees(session: Session, trees: LeftTree[]): Promise<void> {
  for (const tree of removable(trees)) {
    try {
      await core().worktreeRemove(tree.project, tree.name, dirsOf());
      treeRemoved(tree.project, tree.path);
      leftBehind.trees = leftBehind.trees.filter((left) => left.project !== tree.project || left.name !== tree.name);
    } catch {
      // The tree grew work between the read and the removal. It stays.
    }
  }
  await readWorktrees(session);
}

/** Whether a live session is running in a directory. */
function inUse(path: string): boolean {
  return sessions.all.some(
    (session) =>
      isLive(session) &&
      (session.worktree === path || session.startIn === path),
  );
}

/**
 * The board, for any session that started others.
 *
 * The changes pane shows a session's started sessions in a section at its
 * foot, under the tree: each with its state, its step and round where it
 * runs for a workflow's step, and the controls to stop them, send them a
 * line, take back a project allowed and clean up worktrees left behind.
 */

/** The rows a session started, running or not, in the order they were
    started. */
export function startedRows(session: Session): Session[] {
  return tree.started.get(session.token) ?? [];
}

/** The session whose section stands at the changes pane's foot: the one
    on screen, while it has sessions it started that are not put away, or
    worktrees they left behind. */
export function boardOf(session: Session | null): Session | null {
  if (session === null) return null;
  return startedRows(session).some((row) => !isPutAway(row)) || treesFor(session).length > 0 ? session : null;
}

/** Whether the worktrees left behind are worth reading for a session: one
    of its starts made a worktree that may still be there. */
export function madeTrees(session: Session | null): boolean {
  return session !== null && treesMadeBy(session.token).length > 0;
}

/** What a started session is doing, in the words the counts use, so a row
    never says otherwise than the count it is in: running until it is done,
    then idle. */
export function startedState(session: Session): string {
  if (trustPending(session.key)) return "waiting for you to trust a folder";
  if (isAsking(session)) return "asking";
  const word = stateWord(session);
  if (word === "working" || word === "running" || word === "idle") return isDone(session) ? "idle" : "running";
  return word;
}

/** The line under a started session's name: its step and round where it
    runs for one, the project when it is not its starter's, the worktree
    when it runs in one, and what it is doing with how long since that
    last changed. */
export function startedDetail(starter: Session, session: Session, now = Date.now()): string {
  const parts: string[] = [];
  const at = placeTextOf(session.key);
  if (at !== null) parts.push(at.long);
  if (session.project !== starter.project) parts.push(projectLabel(session.project));
  const folder = session.worktree ?? session.startIn;
  if (folder !== null && folder !== session.project) parts.push(`worktree ${lastSegment(folder)}`);
  parts.push(isStopping(session.key) ? "Stopping" : `${startedState(session)}, ${since(activeShown(session, now), now)}`);
  return parts.join(" · ");
}

/** How many characters of a session's name a row holds, as the dock cuts
    a name an agent chose. The row cuts it shorter to its width. */
export const NAME_SHOWN = 160;

/** A started session's name as the board shows it: cut to what a row
    holds, marked where it was cut. */
export function startedName(session: Session): string {
  const chars = Array.from(shownName(session));
  return chars.length > NAME_SHOWN ? `${chars.slice(0, NAME_SHOWN).join("")}…` : chars.join("");
}

/** The name on one line for a tooltip, with every character that would
    change how it reads without being seen written out. */
export function shownStarted(session: Session): string {
  return shown(startedName(session).replace(/\s+/g, " "));
}

/** The name the same way, in quotes, for a button's label. */
export function quotedStarted(session: Session): string {
  return `“${shownStarted(session)}”`;
}

/** Whether a line can be sent from the board: the session runs, with a
    terminal to type into or a conversation that takes a message. */
export function canSend(session: Session): boolean {
  if (isStopping(session.key)) return false;
  if (heldHere(session) !== null) return false;
  if (session.kind === "integrated") return takesMessage(session.key);
  return session.status === "running" && session.ptyId !== null;
}

/** Sends the user's line to a started session: typed into its terminal as
    the send tool types one, a line and nothing that drives the terminal,
    or for an integrated session as the user's own message. */
export function sendLine(session: Session, text: string): void {
  const line = oneLine(text);
  if (line === "" || !canSend(session)) return;
  if (session.kind === "integrated") sendIntegrated(session.key, line, [], null, [], { words: text, board: true });
  else void typeLine(session.key, session.ptyId!, line, undefined, "user");
}

/** The worktrees left behind that the session's own starts made. A tree
    is known by its project and its name, the folder the core made it in,
    which the core's listing and the start's answer both give. */
export function treesFor(session: Session): LeftTree[] {
  const made = treesMadeBy(session.token);
  return leftBehind.trees.filter((left) =>
    made.some((tree) => tree.project === left.project && lastSegment(tree.path) === left.name),
  );
}

/** The line about worktrees left behind: how many, and once they have
    been cleaned up, why the rest are still there. */
export function worktreeLine(trees: LeftTree[], cleaned: boolean): string {
  if (!cleaned) return `${trees.length} worktree${trees.length === 1 ? "" : "s"} left behind`;
  const dirty = trees.filter((left) => left.dirty).length;
  const ahead = trees.filter((left) => !left.dirty && !left.merged).length;
  const why = [
    dirty === 0 ? null : { count: dirty, said: "uncommitted work" },
    ahead === 0 ? null : { count: ahead, said: "has commits the project does not" },
  ].filter((part) => part !== null);
  if (why.length === 0) return `${trees.length} kept`;
  const said = why.length === 1 ? why[0].said : why.map((part) => `${part.count} ${part.said}`).join(", ");
  return `${trees.length} kept: ${said}`;
}

/** A question put before something is taken away, as the app asks one. */
export interface Question {
  question: string;
  detail: string;
  action: string;
}

/** Words for a count of sessions, "1 of them is" or "2 of them are". */
const ofThem = (count: number, all: number) =>
  all === 1 ? "It is" : `${count} of them ${count === 1 ? "is" : "are"}`;

/** What it is doing, as the question to stop it says it. */
function doingWords(rows: Session[], live: number): string[] {
  const working = rows.filter((row) => isLive(row) && row.working && !isAsking(row)).length;
  const asking = rows.filter(isAsking).length;
  const sentences: string[] = [];
  if (asking > 0) sentences.push(`${ofThem(asking, live)} waiting on you.`);
  if (working > 0) sentences.push(`${ofThem(working, live)} at work.`);
  return sentences;
}

/** What is asked before every session a session started is stopped: the
    ones still running are counted, and the rows of those that have ended
    go with them. */
export function stopAllQuestion(rows: Session[]): Question {
  const live = rows.filter(isLive).length;
  const ended = rows.length - live;
  const sentences = doingWords(rows, live);
  sentences.push(
    live === 1
      ? "Stopping it takes its row away; what it changed stays."
      : "Stopping them takes their rows away; what they changed stays.",
  );
  if (ended > 0) sentences.push(ended === 1 ? "The one that has ended goes too." : `The ${ended} that have ended go too.`);
  return {
    question:
      live === 1
        ? ended === 0
          ? "Stop the session it started?"
          : "Stop the session that still runs?"
        : `Stop all ${live} sessions it started?`,
    detail: sentences.join(" "),
    action: "Stop all",
  };
}

/** What is asked before one session it started is stopped from the
    keyboard, where a key is easier to press by mistake than a ×. */
export function stopOneQuestion(session: Session): Question {
  const live = isLive(session);
  const sentences = live ? doingWords([session], 1) : [];
  sentences.push(
    live ? "Stopping it takes its row away; what it changed stays." : "It has ended; its row goes, and what it changed stays.",
  );
  return {
    question: `${live ? "Stop" : "Close"} ${quotedStarted(session)}?`,
    detail: sentences.join(" "),
    action: live ? "Stop" : "Close",
  };
}

/** What is asked before the worktrees that can go are taken away, named
    one by one, with their branches. */
export function cleanQuestion(trees: LeftTree[]): Question {
  const going = removable(trees);
  const names = going.map((left) => shown(left.name));
  const staying = trees.length - going.length;
  const list =
    names.length <= 1 ? (names[0] ?? "") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
  const one = going.length === 1;
  const detail = [
    `${list} ${one ? "goes, with its branch" : "go, with their branches"}: ${one ? "its" : "their"} work is merged and nothing in ${one ? "it" : "them"} is uncommitted.`,
    staying === 0 ? null : `${staying} ${staying === 1 ? "stays" : "stay"}, with work that is not merged or not committed.`,
  ];
  return {
    question: one ? "Clean up 1 worktree?" : `Clean up ${going.length} worktrees?`,
    detail: detail.filter((part) => part !== null).join(" "),
    action: "Clean up",
  };
}

// A session another started goes on after a usage limit as its starter's
// choice says.
// A session a chat started goes by the chat's choice, as one hanging
// under its starter does.
parentsFrom((session) => parentOf(session) ?? chatOf(session));
