import { windowStorage } from "$lib/windowStorage";
import type { IntegratedQuestion } from "$lib/core";

/**
 * What the user picked and wrote of a question before they sent it, kept in
 * the window's storage by conversation and request, so that a question
 * that comes back after a restart or a reload comes back as the user left
 * it. The words typed for a secret question are never kept. A draft goes
 * once its question is answered; the oldest go once more than `KEEP`
 * are kept, so one whose question was withdrawn does not stay for long.
 *
 * A question put back after a restart goes by an id of its own, its old
 * one after `restored:` and a number where that was taken, since the next
 * run of the agent may ask another question under the old id. Its draft,
 * kept under the old id, moves to the new one the first time it is read,
 * so that the other question starts empty.
 *
 * An id is also used again while the window stands, so a draft keeps the
 * mark its question was put with, and is not given to one put with
 * another. A question put back after a restart gets another mark each
 * time and an id no other question takes, so it goes by its id alone.
 */

const KEY = "chord.askDrafts";

/** How many drafts are kept at most. */
export const KEEP = 50;

export interface KeptDraft {
  picked: string[][];
  own: string[];
}

interface Stored extends KeptDraft {
  at: number;
  /** The mark of the question it is for; absent where the core gave none. */
  mark?: string;
}

function read(): Record<string, Stored> {
  try {
    const raw = windowStorage.getItem(KEY);
    const parsed: unknown = raw === null ? {} : JSON.parse(raw);
    return parsed !== null && typeof parsed === "object" && !Array.isArray(parsed)
      ? (parsed as Record<string, Stored>)
      : {};
  } catch {
    return {};
  }
}

function write(drafts: Record<string, Stored>) {
  try {
    windowStorage.setItem(KEY, JSON.stringify(drafts));
  } catch {
    // A draft that cannot be kept is lost only to a restart.
  }
}

const keyOf = (conversation: string, request: string) => `${conversation}\n${request}`;

const strings = (value: unknown): string[] =>
  Array.isArray(value) ? value.filter((each): each is string => typeof each === "string") : [];

/** The id a question put back after a restart went by before it, or null
    for one that was not put back. */
export function askedAs(request: string): string | null {
  const match = /^restored:(?:\d+:)?(.+)$/u.exec(request);
  return match === null ? null : match[1];
}

/** The draft kept for the question `request` of `conversation`, if any;
    for one put back after a restart, the draft kept under its old id,
    moved to it. None for a question put with another `mark` than the one
    the draft is for, which stays kept, since the question it is for may
    yet be put back. */
export function keptDraft(conversation: string, request: string, mark?: string): KeptDraft | null {
  const drafts = read();
  let kept = drafts[keyOf(conversation, request)];
  const before = askedAs(request);
  if (kept === undefined && before !== null && keyOf(conversation, before) in drafts) {
    kept = drafts[keyOf(conversation, before)];
    delete drafts[keyOf(conversation, before)];
    drafts[keyOf(conversation, request)] = kept;
    write(drafts);
  }
  if (kept === undefined || kept === null || typeof kept !== "object") return null;
  if (before === null && mark !== undefined && kept.mark !== undefined && kept.mark !== mark) return null;
  return {
    picked: Array.isArray(kept.picked) ? kept.picked.map(strings) : [],
    own: strings(kept.own),
  };
}

/** Keeps what the user gave the questions so far, leaving out the words of
    a secret one. */
export function keepDraft(
  conversation: string,
  request: string,
  draft: KeptDraft,
  questions: IntegratedQuestion[],
  mark?: string,
) {
  const drafts = read();
  drafts[keyOf(conversation, request)] = {
    picked: questions.map((_, at) => [...(draft.picked[at] ?? [])]),
    own: questions.map((question, at) => (question.secret ? "" : (draft.own[at] ?? ""))),
    at: Date.now(),
    ...(mark === undefined ? {} : { mark }),
  };
  const oldest = Object.entries(drafts)
    .sort(([, a], [, b]) => (a?.at ?? 0) - (b?.at ?? 0))
    .slice(0, Math.max(0, Object.keys(drafts).length - KEEP));
  for (const [key] of oldest) delete drafts[key];
  write(drafts);
}

/** Lets go of the draft for a question that was answered. */
export function dropDraft(conversation: string, request: string) {
  const drafts = read();
  if (!(keyOf(conversation, request) in drafts)) return;
  delete drafts[keyOf(conversation, request)];
  write(drafts);
}
