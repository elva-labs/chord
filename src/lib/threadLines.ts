/**
 * The lines a thread draws between its entries that come from outside the
 * conversation: where a fork begins or was made, the goal's changes, and
 * its checks of a turn. The window that keeps the goal and the forks hands
 * them to the thread in these shapes.
 */

/** The goal turns in a row without a message from the user after which the
    core stops a goal, until Resume. */
export const GOAL_TRIES = 5;

/** A change of the goal, as the thread says it where it happened. */
export type GoalLineKind =
  | "set"
  | "paused"
  | "resumed"
  | "met"
  | "stuck"
  | "stopped"
  | "budgetSpent"
  | "budgetRaised"
  | "budgetLowered"
  | "cleared";

/** A goal line in the thread, after the entry `after`, or before every
    entry where there was none. */
export interface GoalLine {
  kind: "line";
  id: number;
  line: GoalLineKind;
  /** When, in milliseconds since the epoch. */
  at: number;
  /** What follows the words, as the tokens and time spent or what a pause
      lets finish. */
  detail: string | null;
  after: string | null;
}

/** The checks of the goal in one turn, drawn as one line at the turn's end
    in the agent entry `after`. */
export interface GoalChecks {
  kind: "checks";
  id: number;
  after: string;
  turn: number;
  /** Each check that found the goal not met, with why and when, and the
      line Chord sent after it; a met check is the last and has no reason. */
  checks: { at: number; reason: string | null; sent: string | null }[];
  met: boolean;
  /** Chord judged them, and asked the agent to go on after each. */
  chord: boolean;
  /** The goal's tries in a row after the last of them. */
  tries: number;
}

/** A line of the goal the thread draws. */
export type GoalItem = GoalLine | GoalChecks;

/** A line Chord sent, folded to what it asked: from "Keep working
    towards the goal" on, the goal's first sentence; the first sentence of
    a line without it. `more` says whether the line holds more than that. */
export function sentFolded(text: string): { folded: string; more: boolean } {
  const whole = text.trim();
  const ask = /keep working towards? the goal:?\s*/i.exec(whole);
  const folded =
    ask === null ? firstSentence(whole) : `${ask[0].trim()} ${firstSentence(whole.slice(ask.index + ask[0].length))}`.trim();
  return { folded, more: folded.replace(/\s+/g, " ") !== whole.replace(/\s+/g, " ") };
}

/** The first sentence or line of `text`. */
function firstSentence(text: string): string {
  const trimmed = text.trim();
  const end = /[.!?](?=\s|$)|\n/.exec(trimmed);
  if (end === null) return trimmed;
  return trimmed.slice(0, end[0] === "\n" ? end.index : end.index + 1).trim();
}

/** The goal's words for a check line in the thread. */
export function checksSaid(group: GoalChecks): { count: string; verdict: string; then: string | null } {
  const n = group.checks.length;
  const count = group.chord ? (n === 1 ? "Goal check" : `${n} goal checks`) : n === 1 ? "1 goal check" : `${n} goal checks`;
  const then = group.chord && !group.met && group.tries > 0 ? `asked to go on, ${group.tries} of ${GOAL_TRIES}` : null;
  return { count, verdict: group.met ? "met" : "not yet", then };
}

/** What the thread's goal line says. */
export function lineSaid(kind: GoalLineKind): string {
  switch (kind) {
    case "set":
      return "Goal set";
    case "paused":
      return "Goal paused";
    case "resumed":
      return "Goal resumed";
    case "met":
      return "Goal met";
    case "stuck":
      return "Stuck";
    case "stopped":
      return `Goal stopped after ${GOAL_TRIES} tries`;
    case "budgetSpent":
      return "Budget spent";
    case "budgetRaised":
      return "Budget raised";
    case "budgetLowered":
      return "Budget lowered";
    case "cleared":
      return "Goal cleared";
  }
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
