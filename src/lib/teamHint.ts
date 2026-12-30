/**
 * The moment for the hint about a team's review: a turn ended well having
 * changed several files, and what is not committed is exactly this
 * conversation's own work, which nobody reviewed. Whatever cannot be told
 * for certain means no hint.
 */

import type { Conversation, Entry, Part, ToolCall } from "$lib/conversation.svelte";
import type { ChangedFile, Team } from "$lib/core";

/** How many files the turn changes at least. */
export const FILES_FOR_REVIEW = 5;
export const REVIEW_TEAM = "Solo with a review";

type Read = Pick<Conversation, "entries" | "turns" | "messages" | "tasks" | "earlier">;

function callsIn(parts: Part[]): ToolCall[] {
  return parts.flatMap((part) => (part.kind === "tool" ? [part, ...callsIn(part.parts)] : []));
}

const callsOf = (entries: Entry[], turn?: number): ToolCall[] =>
  entries.flatMap((entry) => (entry.kind === "agent" && (turn === undefined || entry.turn === turn) ? callsIn(entry.parts) : []));

/** The files calls changed, as git names them from `folder`. */
function changedIn(calls: ToolCall[], folder: string): Set<string> {
  const root = `${folder.replaceAll("\\", "/").replace(/\/+$/, "")}/`;
  const paths = calls
    .filter((call) => call.done && !call.error)
    .flatMap((call) => call.changes.flatMap((change) => (change.to === null ? [change.path] : [change.path, change.to])));
  return new Set(
    paths.map((path) => {
      const plain = path.replaceAll("\\", "/");
      return (plain.startsWith(root) ? plain.slice(root.length) : plain).replace(/^\.\//, "");
    }),
  );
}

const REVIEW = /review/i;

/** Whether anything in the conversation looks like a review. */
function reviewSeen(read: Read): boolean {
  if (read.entries.some((entry) => entry.kind === "review")) return true;
  if (Object.values(read.turns).some((turn) => turn.review !== null)) return true;
  if (Object.values(read.messages).some((message) => REVIEW.test(message.text))) return true;
  if (read.tasks.some((task) => [task.description, task.prompt, task.role, task.nickname].some((said) => REVIEW.test(said ?? "")))) return true;
  return callsOf(read.entries).some((call) => {
    if (REVIEW.test(call.name)) return true;
    // A file's own name or words say nothing of a review.
    if (call.tool === "read" || call.tool === "search" || call.tool === "edit") return false;
    return REVIEW.test(call.inputText) || REVIEW.test(JSON.stringify(call.input) ?? "");
  });
}

/** Whether an answer ends by asking: a question in its last paragraph, or
    in the one before a list it ends with. */
export function endsAsking(text: string): boolean {
  const paragraphs = text.trim().split(/\n\s*\n/);
  let last = paragraphs.pop() ?? "";
  while (/^\s*([-*+]|\d+[.)])\s/.test(last) && paragraphs.length > 0) {
    if (/[?？؟]/.test(last)) return true;
    last = paragraphs.pop()!;
  }
  return /[?？؟]/.test(last);
}

/** The turn the conversation ended with, where it is one that may bring
    the hint: it ended well, its answer asks nothing, it changed enough
    files, and nothing looks like a review. */
export function turnForReview(read: Read, folder: string): number | null {
  if (read.earlier === "loading" || read.earlier === "unread") return null;
  const id = Math.max(-1, ...Object.values(read.turns).map((turn) => turn.id));
  const turn = read.turns[id];
  if (turn === undefined || turn.outcome !== "done" || turn.notificationOnly || turn.limit !== null) return null;
  const words = read.entries
    .flatMap((entry) => (entry.kind === "agent" && entry.turn === id ? entry.parts : []))
    .findLast((part) => part.kind === "text");
  if (words === undefined || words.kind !== "text" || words.gap || endsAsking(words.text)) return null;
  if (changedIn(callsOf(read.entries, id), folder).size < FILES_FOR_REVIEW) return null;
  return reviewSeen(read) ? null : id;
}

/** Whether what is not committed in `folder` is the conversation's own
    work alone, with enough of it from the turn. */
export function onlyItsOwn(read: Read, turn: number, folder: string, uncommitted: Pick<ChangedFile, "path">[]): boolean {
  const own = changedIn(callsOf(read.entries), folder);
  const fromTurn = changedIn(callsOf(read.entries, turn), folder);
  return (
    uncommitted.every((file) => own.has(file.path)) &&
    uncommitted.filter((file) => fromTurn.has(file.path)).length >= FILES_FOR_REVIEW
  );
}

/** The team the hint offers: the one Chord ships for it, else the first
    where the lead builds and somebody always approves the change. */
export function reviewTeam(teams: readonly Team[]): Team | null {
  const fits = teams.filter(
    (team) => !team.build?.trim() && team.gates.some((gate) => gate.when === "change" && !gate.touches?.length),
  );
  return fits.find((team) => team.name === REVIEW_TEAM) ?? fits[0] ?? null;
}
