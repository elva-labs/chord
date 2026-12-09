import type { ChangedFile, ReviewTarget, ReviewTargets } from "$lib/core";
import { ago } from "$lib/sessions.svelte";

/**
 * Code review in a conversation whose agent reviews when asked: what the
 * target picker offers, read from the project's git state, and what Chord
 * makes of a review once the agent wrote it.
 *
 * The picker offers four targets: the changes not committed, the branch
 * against a base branch, one of the recent commits, and the user's own
 * words. A target with nothing to review is offered greyed out, saying
 * why, and the mark starts on the first one that has something.
 */

export type TargetId = "uncommitted" | "base" | "commit" | "custom";

/** A target in the picker, in its words. `extra` is what its right side
    says; `next` marks one that opens a step of its own. */
export interface TargetRow {
  id: TargetId;
  name: string;
  about: string;
  off: boolean;
  files: { count: number; add: number; del: number } | null;
  commits: number | null;
  next: boolean;
}

const plural = (count: number, one: string, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;

/** The four targets as the git state has them: `status` the files not
    committed, `targets` the branches and commits; null for either while it
    is read, or where it could not be. `agent` names who reviews. */
export function targetRows(
  status: ChangedFile[] | null,
  targets: ReviewTargets | null,
  agent: string,
): TargetRow[] {
  const changed = status ?? [];
  const nothingUncommitted = status !== null && changed.length === 0;
  const branch = targets?.branch ?? null;
  const defaultBranch = targets?.defaultBranch ?? null;
  const branches = targets?.branches ?? [];
  const onDefault = branch !== null && branch === defaultBranch;
  const base = defaultBranch === null ? null : (branches.find((known) => known.name === defaultBranch) ?? null);
  const noBase = targets !== null && (onDefault || branches.length === 0 || branch === null);
  const noCommits = targets !== null && targets.commits.length === 0;
  return [
    {
      id: "uncommitted",
      name: "Uncommitted changes",
      about: nothingUncommitted ? "Nothing uncommitted" : "Staged, unstaged and untracked files",
      off: nothingUncommitted,
      files:
        status === null || nothingUncommitted
          ? null
          : {
              count: changed.length,
              add: changed.reduce((sum, file) => sum + file.add, 0),
              del: changed.reduce((sum, file) => sum + file.del, 0),
            },
      commits: null,
      next: false,
    },
    {
      id: "base",
      name: "Against a base branch",
      about: !noBase
        ? base !== null && branch !== null
          ? `${branch} against ${base.name}, by default`
          : branch !== null
            ? `${branch} against a branch you pick`
            : "The branch against a branch you pick"
        : onDefault
          ? `On ${branch}, the default branch`
          : branch === null
            ? "No branch is checked out"
            : "No other branch to compare with",
      off: noBase,
      files: null,
      commits: noBase || base === null ? null : base.ahead,
      next: !noBase,
    },
    {
      id: "commit",
      name: "A commit",
      about: noCommits
        ? "No commits yet"
        : branch !== null
          ? `One of the recent commits on ${branch}`
          : "One of the recent commits",
      off: noCommits,
      files: null,
      commits: null,
      next: !noCommits,
    },
    {
      id: "custom",
      name: "Custom instructions",
      about: `Say what ${agent} should look at`,
      off: false,
      files: null,
      commits: null,
      next: true,
    },
  ];
}

/** The first row that has something, or 0 where none has. */
export function firstOn(rows: readonly { off: boolean }[]): number {
  const at = rows.findIndex((row) => !row.off);
  return at === -1 ? 0 : at;
}

/** The mark moved a step up or down past the rows that are off, round the
    ends; where it stands where none is on. */
export function stepMark(rows: readonly { off: boolean }[], from: number, step: 1 | -1): number {
  const count = rows.length;
  for (let moved = 1; moved <= count; moved++) {
    const at = (((from + step * moved) % count) + count) % count;
    if (!rows[at].off) return at;
  }
  return from;
}

/** What a count of files and lines says on the right of a target. */
export function filesSaid(files: NonNullable<TargetRow["files"]>): string {
  return plural(files.count, "file");
}

/** A count of commits, in words. */
export function commitsSaid(count: number): string {
  return plural(count, "commit");
}

/** A branch to review against, as its step lists it. */
export interface BranchRow {
  name: string;
  ahead: number;
  isDefault: boolean;
  about: string;
}

/** The branches to review against, the default first as the core lists
    them, narrowed to those whose name holds what is typed. */
export function branchRows(targets: ReviewTargets | null, filter: string): BranchRow[] {
  if (targets === null) return [];
  const query = filter.trim().toLowerCase();
  const current = targets.branch ?? "This branch";
  return targets.branches
    .filter((branch) => query === "" || branch.name.toLowerCase().includes(query))
    .map((branch) => ({
      name: branch.name,
      ahead: branch.ahead,
      isDefault: branch.name === targets.defaultBranch,
      about:
        branch.ahead === 0
          ? `${current} has nothing on top of it`
          : `${current} has ${commitsSaid(branch.ahead)} on top of it`,
    }));
}

/** A commit to review, as its step lists it. */
export interface CommitRow {
  sha: string;
  short: string;
  subject: string;
  age: string;
}

/** The recent commits, newest first, narrowed to those whose hash starts
    with what is typed or whose subject holds it. */
export function commitRows(targets: ReviewTargets | null, filter: string, now = Date.now()): CommitRow[] {
  if (targets === null) return [];
  const query = filter.trim().toLowerCase();
  return targets.commits
    .filter(
      (commit) =>
        query === "" || commit.sha.toLowerCase().startsWith(query) || commit.subject.toLowerCase().includes(query),
    )
    .map((commit) => ({
      sha: commit.sha,
      short: commit.sha.slice(0, 7),
      subject: commit.subject,
      age: ago(commit.time, now),
    }));
}

/** What `/review` followed by words asks for: a review by those words. */
export function customTarget(words: string): ReviewTarget | null {
  const instructions = words.trim();
  return instructions === "" ? null : { type: "custom", instructions };
}

/** A priority mark as the agent writes one ahead of a finding, such as
    `[P1]`. */
export const PRIORITY = /\[P(\d)\]/g;

/**
 * Whether a review found nothing to fix. The agent writes each finding as
 * an item of a list, most often under a priority mark such as `[P1]`; a
 * review with no priority mark and no item of a list found nothing.
 */
export function foundNothing(review: string): boolean {
  if (/\[P\d\]/.test(review)) return false;
  return !/^\s*(?:[-*+]|\d+[.)])\s+\S/m.test(review);
}

/** What Fix these writes into the composer: a message asking the agent to
    fix what the review found, for the user to send as it is or change. */
export function fixMessage(): string {
  return "Fix the issues the review found.";
}

/** Whether a review's target, in the agent's words, is the changes not
    committed, the one target Chord's diff view shows. `asked` is the
    target the window asked for, where it did. */
export function reviewsUncommitted(asked: ReviewTarget["type"] | null, target: string): boolean {
  if (asked !== null) return asked === "uncommittedChanges";
  return /^(?:uncommitted|current|working[- ]tree) changes$/i.test(target.trim());
}

/** What a review's card heads it with: its target in the agent's words,
    a commit by its hash alone, since the line above it has the subject. */
export function cardTarget(target: string): string {
  const commit = /^(commit \S+?):\s/.exec(target);
  return commit === null ? target : commit[1];
}

/** What a session's row says while a review runs: what it reviews. */
export function reviewingSaid(target: string): string {
  return target.trim() === "" ? "Reviewing" : `Reviewing ${target.trim()}`;
}

/** What a session's row says of a review done that was not yet looked at. */
export const REVIEW_DONE = "Review done";
