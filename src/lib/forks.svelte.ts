import { SvelteMap } from "svelte/reactivity";
import { forgetFork, keepFork, resetForkStore, startedForks, storedForks } from "$lib/forkStore.svelte";
import type { Conversation, Entry, Message } from "$lib/conversation.svelte";
import type { ForkFrom, SessionFork } from "$lib/core";
import { capsOf, harnessLabel } from "$lib/harness.svelte";
import { linkFor, linkOf, onForks, restore } from "$lib/integrated.svelte";
import { hostOf } from "$lib/remote.svelte";
import { unrested } from "$lib/rewind.svelte";
import { senderOf } from "$lib/senders.svelte";
import {
  byKey,
  close,
  create,
  everyPast,
  select,
  sessions,
  shownName,
  type HistoryEntry,
  type Session,
} from "$lib/sessions.svelte";
import { spoken } from "$lib/instructions";
import { clock } from "$lib/thread";

/**
 * Forking a conversation, as the window offers it.
 *
 * A session Chord runs, at rest, forks from the end of its conversation,
 * or for a harness that forks at a message from before a message of the
 * user's: a new session goes on from there and the original stays as it
 * was. The fork's row stands at the top of the project, selected and
 * open, under the original's name, with a fork glyph before it. Its
 * thread shows what it goes on from, as copied from the original's, and
 * a line where the fork begins; a fork from a message has that message
 * in its composer to edit, as going back leaves it. The original's
 * thread has a line where it was forked. A fork that fails leaves no row
 * and says why above the original's composer.
 *
 * The core forks, and keeps where each fork came from in the session
 * store of the machine it runs on once something is said in it; the
 * window takes that from each of the store's snapshots, so both lines
 * stand after a restart. Until then the fork's row keeps it, through a
 * restart too, and its start forks the original again from the same
 * point, so it comes back as the fork it was. A session in a
 * terminal does not fork from Chord: its menu names the command that
 * forks it in its terminal, where its harness has one.
 */

/** A fork the window started and the core has not answered yet: the row
    it forks from, the message it forks before or null for the end, and
    the name of the conversation forked. */
interface Forking {
  parent: string;
  message: string | null;
  name: string;
}

/** Why a fork failed, kept on the row it was asked from until dismissed,
    with what it was asked to fork before, to try again. */
export interface ForkFailure {
  why: string;
  message: string | null;
}

/** A line the thread draws where a fork begins or was made, after the
    entry `after`, or at the top where null. */
export interface ForkLine {
  id: string;
  after: string | null;
  text: string;
  /** The row the line goes to, with what it says. */
  go: { label: string; to: () => void } | null;
}

/** The forks on their way, by the fork's row. */
const forking = new SvelteMap<string, Forking>();
/** The failures said above each row's composer. */
const failures = new SvelteMap<string, ForkFailure>();
/** The key of the last entry each fork row took up from its original, as
    it forked in this window. */
const tookUpTo = new Map<string, string | null>();

/** The machine's forks a project's conversations are kept with: those its
    store holds, and those started here whose row is still open, which the
    store holds once something is said in them. */
function forksOn(project: string): ReadonlyMap<string, SessionFork> | null {
  const host = hostOf(project);
  const kept = storedForks(host);
  const here = [...(startedForks(host)?.entries() ?? [])].filter(
    ([conversation]) => kept?.has(conversation) !== true && sessions.all.some((session) => session.id === conversation),
  );
  if (here.length === 0) return kept;
  return new Map([...(kept?.entries() ?? []), ...here]);
}

/** Where a conversation was forked from, where it is a fork. */
export function forkedFrom(project: string, conversation: string | null): SessionFork | null {
  if (conversation === null) return null;
  return forksOn(project)?.get(conversation) ?? null;
}

/** The forks made of a conversation, oldest first, each with its own id. */
export function forksOf(project: string, conversation: string | null): (SessionFork & { id: string })[] {
  if (conversation === null) return [];
  const all = forksOn(project);
  if (all === null) return [];
  return [...all.entries()]
    .filter(([, fork]) => fork.from === conversation)
    .map(([id, fork]) => ({ ...fork, id }))
    .sort((a, b) => a.at - b.at);
}

/** Whether a row is a fork: on its way, or kept as one. */
export function isFork(session: Session): boolean {
  return forking.has(session.key) || forkedFrom(session.project, session.id) !== null;
}

/** Whether a row's fork is on its way. */
export function isForking(key: string): boolean {
  return forking.has(key);
}

/** Why the fork asked from a row failed, until dismissed. */
export function forkFailureOf(key: string): ForkFailure | null {
  return failures.get(key) ?? null;
}

/** The name of a conversation, by its row where one is open, else as kept
    for it. */
function nameOf(project: string, conversation: string): string {
  const row = sessions.all.find((session) => session.project === project && session.id === conversation);
  if (row !== undefined) return shownName(row);
  return sessions.names[conversation] ?? "the original";
}

/** What the row's glyph says of a fork, for its tooltip. */
export function forkGlyphTitle(session: Session): string {
  const on = forking.get(session.key);
  if (on !== undefined) return `Forking from ${on.name}`;
  const fork = forkedFrom(session.project, session.id);
  return fork === null ? "" : `Forked from ${nameOf(session.project, fork.from)}`;
}

/** What the session's menu offers for forking it: nothing for a harness
    that cannot fork, else whether it can now and, where not, why in a
    few words, with the longer reason for its tooltip. */
export function forkOffer(key: string): { can: boolean; why: string | null; title: string } | null {
  const session = byKey(key);
  if (session === null) return null;
  const caps = capsOf(session.agent);
  if (!caps.forks) return null;
  const product = harnessLabel(session.agent);
  if (session.kind !== "integrated") {
    const command = caps.forkCommand;
    return {
      can: false,
      why: command === null ? "Only as a conversation in Chord" : `Type ${command} in its terminal`,
      title:
        command === null
          ? `${product} in a terminal does not fork. Reopen it as a conversation to fork it.`
          : `${product} in a terminal forks only from inside: type ${command} there.`,
    };
  }
  const link = linkOf(key);
  if (session.status !== "running" || link === null || link.handle === null)
    return { can: false, why: "Once it runs", title: "Fork it once it runs." };
  const why = unrested(key);
  if (why === "a turn runs" || why === "it is at work") return { can: false, why: "Once the turn ends", title: "Fork once the turn ends." };
  if (why !== null) return { can: false, why: `Not while ${why}`, title: `Fork once ${why.replace(/^it /, "it no longer ")}.` };
  if (!saidIn(link.conversation))
    return { can: false, why: "Once something is said", title: "There is nothing to fork yet." };
  return {
    can: true,
    why: null,
    title: "Start a new session that goes on from the end of this conversation. This one stays as it is.",
  };
}

/** Whether the conversation the agent runs now holds a message of the
    user's: a fork's copied messages count once something is said in it. */
function saidIn(conversation: Conversation): boolean {
  return conversation.entries.some((entry) => {
    if (entry.kind !== "user") return false;
    const said = conversation.messages[entry.message];
    return said !== undefined && conversation.runsNow(said);
  });
}

/** Whether a row can be forked now, from its end. */
export function canFork(key: string): boolean {
  return forkOffer(key)?.can === true;
}

/** Whether "Fork from here" stands on a message: the row can be forked,
    its harness forks at a message, and the message is one of the user's
    own, in the conversation the agent runs now, after its first. */
export function canForkAt(key: string, said: Message): boolean {
  const session = byKey(key);
  if (session === null || !capsOf(session.agent).forksAtMessage || !canFork(key)) return false;
  const conversation = linkOf(key)?.conversation;
  if (conversation === undefined || !said.placed || senderOf(said) !== null || !conversation.runsNow(said)) return false;
  const first = conversation.entries.find((entry) => entry.kind === "user");
  return first !== undefined && first.kind === "user" && first.message !== said.id;
}

/**
 * Forks a row's conversation from its end, or from before `message`:
 * a new row at the top of the project, selected, under the original's
 * name, showing what it goes on from, which starts as the core forks.
 * Answers the fork's row, or null where the row cannot fork now.
 */
export function fork(key: string, message: string | null = null): Session | null {
  const parent = byKey(key);
  const link = linkOf(key);
  if (parent === null || link === null || link.handle === null || !canFork(key)) return null;
  if (message !== null && !capsOf(parent.agent).forksAtMessage) return null;
  failures.delete(key);
  const row = create(
    parent.project,
    null,
    parent.agent,
    parent.startIn,
    null,
    parent.model,
    parent.account,
    parent.workflow,
    "integrated",
  );
  row.profile = parent.profile;
  row.title = parent.title;
  row.ownTitle = parent.ownTitle;
  row.placeholder = parent.placeholder;
  const name = shownName(parent);
  forking.set(row.key, { parent: key, message, name });
  const fresh = linkFor(row.key);
  tookUpTo.set(row.key, fresh.conversation.inherit(link.conversation, message));
  select(row.key);
  return row;
}

/** What the start of a fork's row tells the core, while it forks. */
export function forkStart(key: string): ForkFrom | null {
  const on = forking.get(key);
  if (on === undefined) return null;
  const handle = linkOf(on.parent)?.handle ?? null;
  if (handle === null) return null;
  return on.message === null ? { run: handle } : { run: handle, message: on.message };
}

/** Where a row was forked from, where it is a fork nothing was said in
    yet: one started here, or brought back with its row after a restart,
    that the store does not hold. Its start forks that again. */
export function unsaidForkOf(key: string): SessionFork | null {
  const row = byKey(key);
  if (row === null || row.id === null || forking.has(key)) return null;
  const host = hostOf(row.project);
  if (storedForks(host)?.has(row.id) === true) return null;
  return startedForks(host)?.get(row.id) ?? null;
}

/** The fork's row started: it is kept as a fork of its original at once,
    ahead of the store's next snapshot, as the core says it is where it
    says, and a fork from a message has that message in its composer to
    edit. A fork started again is kept as the fork it was, under the
    conversation it is on now, which a harness that makes its own ids
    names anew. */
export function forkStarted(
  key: string,
  conversation: string | null,
  again: SessionFork | null = null,
  told: SessionFork | null = null,
) {
  if (again !== null) {
    const row = byKey(key);
    if (row === null || conversation === null) return;
    const host = hostOf(row.project);
    if (row.id !== null && row.id !== conversation) forgetFork(host, row.id);
    keepFork(host, conversation, told ?? again);
    return;
  }
  const on = forking.get(key);
  if (on === undefined) return;
  forking.delete(key);
  const row = byKey(key);
  const parent = byKey(on.parent);
  const from = parent?.id ?? linkOf(on.parent)?.conversation.sessionId ?? null;
  if (row !== null && conversation !== null && from !== null)
    keepFork(
      hostOf(row.project),
      conversation,
      told ?? { from, at: Date.now(), ...(on.message === null ? {} : { message: on.message }) },
    );
  const said = on.message === null ? undefined : linkOf(on.parent)?.conversation.messages[on.message];
  if (said !== undefined) restore(key, { ...said, placed: true }, "end");
}

/** The fork's row failed to start: it goes, the original comes back on
    screen, and the failure is said above its composer. True where the
    row was a fork. */
export function forkFailed(key: string, why: string): boolean {
  const on = forking.get(key);
  if (on === undefined) return false;
  forking.delete(key);
  tookUpTo.delete(key);
  close(key);
  if (byKey(on.parent) !== null) {
    failures.set(on.parent, { why, message: on.message });
    select(on.parent);
  }
  return true;
}

/** A fork nothing was said in, started again, could not be made again
    and goes on as a fresh conversation: its row is no longer a fork.
    Answers what its thread says of it. */
export function forkUnmade(key: string, why: string): string {
  const row = byKey(key);
  if (row !== null && row.id !== null) forgetFork(hostOf(row.project), row.id);
  const said = why.trim().replace(/[.\s]+$/, "");
  return `This fork could not be made again: ${said}. It goes on as a fresh conversation.`;
}

/** Forks again what failed to fork from a row. */
export function forkAgain(key: string): Session | null {
  const failure = failures.get(key);
  if (failure === undefined) return null;
  return fork(key, failure.message);
}

/** Lets the failure said above a row's composer go. */
export function dismissForkFailure(key: string) {
  failures.delete(key);
}

/** The words a failure says under "Could not fork.": why, as the core put
    it, which may hold the harness's own words but is never only them. */
export function forkFailureText(key: string): string {
  const failure = failures.get(key);
  if (failure === undefined || byKey(key) === null) return "";
  const why = failure.why.trim().replace(/[.\s]+$/, "");
  return `${why.charAt(0).toUpperCase()}${why.slice(1)}. This conversation is as it was.`;
}

/** A name or a message's first line, cut short to a few words. */
function shortened(text: string): string {
  const line = text.trim().split("\n")[0] ?? "";
  if (line.length <= 24) return line;
  const cut = line.slice(0, 24);
  const at = cut.lastIndexOf(" ");
  return `${(at > 12 ? cut.slice(0, at) : cut).replace(/[\s,.;:]+$/, "")}…`;
}

/** The first line of what a message said, as the user wrote it. */
function lineOf(said: Message | undefined): string | null {
  if (said === undefined) return null;
  return spoken(said.text, true).text.trim() || null;
}

/** When an entry was written, where it says. */
function writtenAt(conversation: Conversation, entry: Entry): number | null {
  if (entry.kind === "user") return conversation.messages[entry.message]?.at ?? null;
  if (entry.kind === "command") return conversation.commands[entry.command]?.at ?? null;
  if (entry.kind === "agent") return entry.at;
  return "at" in entry ? entry.at : null;
}

/** The key of the last entry written by `at`, or null where none was. */
function lastBy(conversation: Conversation, at: number): string | null {
  let last: string | null = null;
  for (const entry of conversation.entries) {
    const when = writtenAt(conversation, entry);
    if (when !== null && when > at) break;
    last = entry.key;
  }
  return last;
}

/** Goes to the row of a conversation, or opens it again from the
    project's past sessions where no row is open. */
function goToConversation(project: string, conversation: string, go: (key: string) => void) {
  const row = sessions.all.find((session) => session.project === project && session.id === conversation);
  if (row !== undefined) {
    go(row.key);
    return;
  }
  const past = pastOf(project, conversation);
  if (past === null) return;
  const opened = create(project, past.id, past.agent, past.cwd ?? null, null, null, past.account);
  go(opened.key);
}

/** A past session of the project, by its conversation. */
function pastOf(project: string, conversation: string): HistoryEntry | null {
  return everyPast(project).find((past) => past.id === conversation) ?? null;
}

/** Whether a conversation can be gone to: its row is open, or it is among
    the project's past sessions. */
function reachable(project: string, conversation: string): boolean {
  return (
    sessions.all.some((session) => session.project === project && session.id === conversation) ||
    pastOf(project, conversation) !== null
  );
}

/**
 * The fork lines a row's thread draws: in a fork, where it begins, with
 * a way to the original; in a conversation forked, where each fork was
 * made, with a way to the fork. A fork from a message is made before that
 * message where the thread holds it; any other where the thread stood at
 * the time.
 */
export function forkLinesOf(key: string, go: (key: string) => void): ForkLine[] {
  const session = byKey(key);
  const conversation = linkOf(key)?.conversation;
  if (session === null || conversation === undefined) return [];
  const lines: ForkLine[] = [];
  const on = forking.get(key);
  if (on !== undefined) {
    const parent = linkOf(on.parent)?.conversation;
    const line = on.message === null ? null : lineOf(parent?.messages[on.message]);
    lines.push({
      id: "forking",
      after: tookUpTo.get(key) ?? null,
      text:
        line === null
          ? `Forking from the end of “${shortened(on.name)}”`
          : `Forking from before “${shortened(line)}”`,
      go: null,
    });
    return lines;
  }
  const own = forkedFrom(session.project, session.id);
  if (own !== null) {
    const kept = tookUpTo.get(key);
    const said = own.message === undefined ? null : lineOf(originalMessage(session.project, own));
    lines.push({
      id: `from:${own.from}`,
      after: kept !== undefined ? kept : lastBy(conversation, own.at),
      text:
        said === null
          ? `Forked from “${shortened(nameOf(session.project, own.from))}”, ${clock(own.at)}.`
          : `Forked before “${shortened(said)}”, ${clock(own.at)}.`,
      go: reachable(session.project, own.from)
        ? { label: "Go to the original", to: () => goToConversation(session.project, own.from, go) }
        : null,
    });
  }
  for (const made of forksOf(session.project, session.id)) {
    const at =
      made.message === undefined
        ? -1
        : conversation.entries.findIndex((entry) => entry.kind === "user" && entry.message === made.message);
    lines.push({
      id: `here:${made.id}`,
      after: at < 0 ? lastBy(conversation, made.at) : at === 0 ? null : conversation.entries[at - 1].key,
      text: `Forked here, ${clock(made.at)}.`,
      go: reachable(session.project, made.id)
        ? { label: "Go to the fork", to: () => goToConversation(session.project, made.id, go) }
        : null,
    });
  }
  return lines;
}

/** The message a fork was made before, as its original's open row holds
    it. */
function originalMessage(project: string, fork: SessionFork): Message | undefined {
  if (fork.message === undefined) return undefined;
  const row = sessions.all.find((session) => session.project === project && session.id === fork.from);
  return row === undefined ? undefined : linkOf(row.key)?.conversation.messages[fork.message];
}

// The start of a fork's row forks, through these.
onForks({ start: forkStart, again: unsaidForkOf, started: forkStarted, unmade: forkUnmade, failed: forkFailed });

/** Test seam. */
export function resetForks() {
  resetForkStore();
  forking.clear();
  failures.clear();
  tookUpTo.clear();
}
