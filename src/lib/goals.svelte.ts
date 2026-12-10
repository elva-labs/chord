import { SvelteMap } from "svelte/reactivity";
import { core, type GoalTarget, type HarnessId, type SessionGoal, type SessionGoalCheck } from "$lib/core";
import type { Entry } from "$lib/conversation.svelte";
import { harnessDescriptor, harnessProfile } from "$lib/harness.svelte";
import { hostOf } from "$lib/remote.svelte";
import { clock, tokens } from "$lib/thread";

/**
 * Each conversation's goal as the window knows it, and what the window
 * says of it: the goal line over the composer, the goal's lines in the
 * thread, and the note on its row.
 *
 * The core keeps the goals, in the session store of the machine the
 * conversation runs on. The window takes them from each snapshot of that
 * store and from the goal events, and asks the core to set, clear, pause
 * and resume one, and to change its budget. Every change heard after a machine's first snapshot is
 * one that happened while the window watched, and leaves a line in the
 * thread where the conversation stood then. Those lines are the window's
 * own and are not kept.
 *
 * The core keeps the checks of each conversation's goals in its store,
 * those of a goal since replaced or cleared too, so the thread's check
 * lines are drawn from it, in any window and after a reload. Each check
 * goes in the turn it judged, known by the line Chord sent after it, else
 * the text the turn ended with, else by time against each turn's end. A
 * core that keeps no checks has the checks heard while the window runs
 * drawn where the thread stood then.
 */

/** The goal turns in a row without a message from the user after which the
    core stops a goal, until Resume. */
export const GOAL_TRIES = 5;

/** A conversation's goal by its machine and its id. */
export function goalKey(host: string | null, conversation: string): string {
  return `${host ?? ""}\n${conversation}`;
}

const kept = new SvelteMap<string, SessionGoal>();
/** The machines whose first snapshot was taken: a goal there that changes
    from then on changes while the window watches. */
const heard = new Set<string>();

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

/** A check of a goal, as the thread says it, and what places it in the
    turn it judged. */
export interface GoalCheckSaid {
  /** When, in milliseconds since the epoch. */
  at: number;
  /** Why it was not met; null for a check that found it met. */
  reason: string | null;
  /** Chord's judge made it. */
  chord: boolean;
  /** The goal's tries in a row once work went on after it. */
  tries: number;
  /** The line Chord sent the session on with after it, where it is kept. */
  sent: string | null;
  /** The id of that line, which the next turn took. */
  line: string | null;
  /** The block of text the turn it judged ended with, or the agent's
      message holding it. */
  text: string | null;
  /** The agent entry the thread ended with when the window heard it, for
      a check of a core that keeps none. */
  entry: string | null;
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

export type GoalItem = GoalLine | GoalChecks;

const lines = new SvelteMap<string, GoalItem[]>();
let ids = 0;
/** The checks each core keeps, by conversation. */
const logged = new SvelteMap<string, GoalCheckSaid[]>();
/** The machines whose core keeps no checks. */
const unlogged = new Set<string>();
/** The checks heard of a goal whose core keeps none, by conversation. */
const heardOf = new SvelteMap<string, GoalCheckSaid[]>();
/** The id of the check line ending each agent entry, which stays the same
    as the line is drawn again. */
const checkIds = new Map<string, number>();

/** Where a conversation stands, as a view on screen says it: the entry the
    thread ends with, and whether a turn runs. */
export interface GoalAnchor {
  after: string | null;
  /** The last agent entry. */
  agent: string | null;
  running: boolean;
  /** The harness the session runs on, where the view knows it. */
  harness?: HarnessId | null;
}

const anchors = new Map<string, () => GoalAnchor>();

/** A view tells where its conversation stands while it is on the page;
    answers the call that stops it. */
export function anchorGoal(key: string, anchor: () => GoalAnchor): () => void {
  anchors.set(key, anchor);
  return () => {
    if (anchors.get(key) === anchor) anchors.delete(key);
  };
}

/** The goal of a conversation, or null where it has none or no id yet. */
export function goalOf(project: string, conversation: string | null): SessionGoal | null {
  if (conversation === null) return null;
  return kept.get(goalKey(hostOf(project), conversation)) ?? null;
}

/** What the thread draws of a conversation's goal. */
export function goalLinesOf(project: string, conversation: string | null): GoalItem[] {
  if (conversation === null) return [];
  return lines.get(goalKey(hostOf(project), conversation)) ?? [];
}

/** Every check of a conversation's goals the window knows, oldest first:
    those its core keeps, or for a core that keeps none, those heard. */
export function goalChecksOf(project: string, conversation: string | null): GoalCheckSaid[] {
  if (conversation === null) return [];
  const key = goalKey(hostOf(project), conversation);
  return logged.get(key) ?? heardOf.get(key) ?? [];
}

/** A check as the core keeps it, as the thread says it. */
function keptCheck(check: SessionGoalCheck): GoalCheckSaid {
  return {
    at: check.ms ?? check.at * 1000,
    reason: check.met ? null : (check.reason ?? ""),
    chord: check.engine === "chord",
    tries: check.tries,
    sent: check.sent ?? null,
    line: check.line ?? null,
    text: check.after ?? null,
    entry: null,
  };
}

type AgentEntry = Extract<Entry, { kind: "agent" }>;

/** Whether `entry` holds the block of text `text` names, or is the agent's
    message whose blocks it names. */
function holds(entry: AgentEntry, text: string): boolean {
  return entry.parts.some(
    (part) => (part.kind === "text" || part.kind === "thinking") && (part.block === text || part.block.startsWith(`${text}#`)),
  );
}

/** When the agent entry `entry` was last heard of: its end, once it has one. */
function endOf(entry: AgentEntry): number | null {
  let end = entry.at;
  for (const part of entry.parts) if (end === null || part.until > end) end = part.until;
  return end;
}

/** The index in `entries` of the agent entry ending the turn `check`
    judged: the last before the message of the line Chord sent after it,
    else the one holding the text the turn ended with, else the one the
    thread ended with when it was heard, else by time, the last to end
    before it. A check before every turn's end goes with the first. */
function placed(check: GoalCheckSaid, entries: Entry[]): number {
  const agentBefore = (end: number) => {
    for (let i = end - 1; i >= 0; i--) if (entries[i].kind === "agent") return i;
    return -1;
  };
  if (check.line !== null) {
    const taken = entries.findIndex((entry) => entry.kind === "user" && entry.message === check.line);
    if (taken >= 0) {
      const at = agentBefore(taken);
      if (at >= 0) return at;
    }
  }
  if (check.text !== null) {
    const text = check.text;
    const at = entries.findLastIndex((entry) => entry.kind === "agent" && holds(entry, text));
    if (at >= 0) return at;
  }
  if (check.entry !== null) {
    const at = entries.findIndex((entry) => entry.kind === "agent" && entry.key === check.entry);
    if (at >= 0) return at;
  }
  const ended = entries.findLastIndex((entry) => {
    if (entry.kind !== "agent") return false;
    const end = endOf(entry);
    return end !== null && end <= check.at;
  });
  return ended >= 0 ? ended : entries.findIndex((entry) => entry.kind === "agent");
}

/** The check lines of a thread holding `entries`: the checks of each turn
    as one line ending the agent entry the turn ended with, in the order
    of the thread. */
export function goalCheckLines(checks: GoalCheckSaid[], entries: Entry[]): GoalChecks[] {
  const groups = new Map<number, GoalChecks>();
  for (const check of checks) {
    const at = placed(check, entries);
    if (at < 0) continue;
    const entry = entries[at] as AgentEntry;
    const said = { at: check.at, reason: check.reason, sent: check.sent };
    const group = groups.get(at);
    if (group === undefined) {
      groups.set(at, {
        kind: "checks",
        id: 0,
        after: entry.key,
        turn: entry.turn,
        checks: [said],
        met: check.reason === null,
        chord: check.chord,
        tries: check.tries,
      });
      continue;
    }
    group.checks.push(said);
    if (group.met && check.reason !== null) continue;
    group.met = check.reason === null;
    group.chord = check.chord;
    group.tries = check.tries;
  }
  const ordered = [...groups.entries()].sort(([a], [b]) => a - b).map(([, group]) => group);
  for (const group of ordered) {
    group.checks.sort((a, b) => a.at - b.at);
    let id = checkIds.get(group.after);
    if (id === undefined) checkIds.set(group.after, (id = ++ids));
    group.id = id;
  }
  return ordered;
}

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

/** Takes the goals of one machine's session store snapshot, and the
    checks it keeps, absent from a core that keeps none. The first is taken
    as it is; each later one changes the goals that differ. */
export function takeStoredGoals(
  host: string | null,
  goals: Record<string, SessionGoal> | undefined,
  checks?: Record<string, SessionGoalCheck[]>,
) {
  const first = !heard.has(host ?? "");
  heard.add(host ?? "");
  const prefix = goalKey(host, "");
  if (checks === undefined) unlogged.add(host ?? "");
  else {
    unlogged.delete(host ?? "");
    for (const key of [...logged.keys()]) {
      if (key.startsWith(prefix) && !(key.slice(prefix.length) in checks)) logged.delete(key);
    }
    for (const [conversation, kept] of Object.entries(checks)) {
      const key = goalKey(host, conversation);
      const said = kept.map(keptCheck);
      if (JSON.stringify(logged.get(key)) !== JSON.stringify(said)) logged.set(key, said);
    }
  }
  const now = goals ?? {};
  for (const key of [...kept.keys()]) {
    if (key.startsWith(prefix) && !(key.slice(prefix.length) in now)) change(key, null, !first);
  }
  for (const [conversation, goal] of Object.entries(now)) change(goalKey(host, conversation), goal, !first);
}

/** Listens for the goal events of every core; answers the call that stops. */
export async function followGoals(): Promise<() => void> {
  const stops = await Promise.all([
    core().onGoalChanged((event) => change(goalKey(event.host ?? null, event.conversation), event.goal, true)),
    core().onGoalCleared((event) => change(goalKey(event.host ?? null, event.conversation), null, true)),
  ]);
  return () => stops.forEach((stop) => stop());
}

/** Keeps a goal, and where `watched`, writes in the thread what changed. */
function change(key: string, next: SessionGoal | null, watched: boolean) {
  const before = kept.get(key) ?? null;
  if (next === null) kept.delete(key);
  else if (before === null || !same(before, next)) kept.set(key, next);
  else return;
  if (watched) said(key, before, next);
}

function same(a: SessionGoal, b: SessionGoal): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** The tokens and time spent on a goal, as its line says them. */
export function spent(goal: SessionGoal): string {
  return `${tokens(goal.tokensUsed)} tokens · ${minutes(goal.secondsUsed)}`;
}

/** Seconds worked on a goal, in minutes or hours and minutes. */
export function minutes(seconds: number): string {
  const all = Math.max(0, Math.round(seconds / 60));
  if (all < 60) return `${all} min`;
  const rest = all % 60;
  return rest === 0 ? `${Math.floor(all / 60)} h` : `${Math.floor(all / 60)} h ${rest} min`;
}

/** What changed from `before` to `next`, written where the conversation
    stands. */
function said(key: string, before: SessionGoal | null, next: SessionGoal | null) {
  const anchor: GoalAnchor = anchors.get(key)?.() ?? { after: null, agent: null, running: false };
  const items = [...(lines.get(key) ?? [])];
  const line = (kind: GoalLineKind, detail: string | null = null) =>
    items.push({ kind: "line", id: ++ids, line: kind, at: Date.now(), detail, after: anchor.after });
  const fresh = next !== null && (before === null || before.generation !== next.generation);
  if (next === null) {
    if (before !== null) line("cleared");
  } else if (fresh) {
    line("set", next.budget === undefined ? null : `${tokens(next.budget)} token budget`);
  } else if (before !== null) {
    if (unlogged.has(key.slice(0, key.indexOf("\n")))) heardChecks(key, before, next, anchor);
    if (!before.paused && next.paused) line("paused", anchor.running ? "this turn finishes, then no more" : null);
    const resumed = (before.paused && !next.paused) || (before.status === "stopped" && next.status === "active");
    if (resumed) line("resumed");
    if (next.budget !== before.budget) {
      const raised = next.budget === undefined || (before.budget !== undefined && next.budget > before.budget);
      const detail = next.budget === undefined ? "no limit" : `${tokens(next.tokensUsed)} of ${tokens(next.budget)} tokens`;
      line(raised ? "budgetRaised" : "budgetLowered", detail);
    }
    if (next.status !== before.status) {
      if (next.status === "met") line("met", `${tokens(next.tokensUsed)} tokens, ${minutes(next.secondsUsed)}`);
      else if (next.status === "stuck") line("stuck");
      else if (next.status === "stopped") line("stopped");
      else if (next.status === "budgetSpent") line("budgetSpent", `${tokens(next.tokensUsed)} tokens, ${minutes(next.secondsUsed)}`);
    }
  }
  lines.set(key, items);
}

/** The checks made from `before` to `next` of a goal whose core keeps
    none, a last check that changed and its being found met, drawn with
    the agent entry the thread ended with as they were heard. A goal its
    harness finds met with no check has none, as the core keeps it. */
function heardChecks(key: string, before: SessionGoal, next: SessionGoal, anchor: GoalAnchor) {
  const checks: GoalCheckSaid[] = [];
  const chord = next.engine === "chord";
  const heard = { sent: null, line: null, text: null, entry: anchor.agent };
  const check = next.lastCheck;
  if (check !== undefined && check.at !== before.lastCheck?.at)
    checks.push({ at: check.at * 1000, reason: check.reason, chord, tries: next.tries, ...heard });
  const harness = anchor.harness == null ? undefined : harnessDescriptor(anchor.harness);
  const judged = chord || (harness?.goalMetChecked ?? true);
  if (judged && next.status === "met" && before.status !== "met")
    checks.push({ at: Date.now(), reason: null, chord, tries: next.tries, ...heard });
  if (checks.length > 0) heardOf.set(key, [...(heardOf.get(key) ?? []), ...checks]);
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

/** How far a goal's budget is spent, from 0 to 1, or null where it has
    none. */
export function budgetShare(goal: SessionGoal): number | null {
  if (goal.budget === undefined || goal.budget <= 0) return null;
  return Math.min(1, Math.max(0, goal.tokensUsed / goal.budget));
}

/** A budget as the form writes it, which reads back as the same number:
    in millions with one decimal, or thousands, where it is exactly that. */
export function budgetWritten(budget: number | undefined): string {
  if (budget === undefined) return "";
  if (budget >= 1_000_000 && budget % 100_000 === 0) return `${budget / 1_000_000}M`;
  if (budget % 1000 === 0) return `${budget / 1000}k`;
  return String(budget);
}

/** Tokens spent, as the form says what a budget must be more than: as the
    composer says them where that is exact, else every token of them, so
    that a figure written above what is said is never refused. */
export function spentWritten(spent: number): string {
  const said = tokens(spent);
  return readBudget(said) === spent ? said : spent.toLocaleString("en-US");
}

/** The budget Raise budget offers for `goal`: twice its total, or twice
    what was spent where that is more, in whole thousands. */
export function raisedBudget(goal: SessionGoal): number {
  const from = Math.max(goal.budget ?? 0, goal.tokensUsed, BUDGET_FLOOR);
  return Math.ceil((from * 2) / 1000) * 1000;
}

/** The smallest budget the form takes: less is spent before a turn ends. */
export const BUDGET_FLOOR = 1000;

type BudgetRead = { budget: number | null } | { refused: string | null };

/** Reads the budget written in the form. A number may end in k or M for
    thousands or millions, and may group its digits with spaces or
    underscores, or with commas in groups of three. A decimal is written
    with a point; a comma anywhere else is refused, never guessed at. The
    refusal is null while what is written is a number not yet finished.
    For a goal with `spent` tokens spent on it, the budget is its total,
    and one at or below what was spent is refused. */
function budgetRead(text: string, spent = 0): BudgetRead {
  const written = text.trim().replace(/[_\s]/g, "");
  if (written === "") return { budget: null };
  const match = /^(\d{1,3}(?:,\d{3})+|\d+)(\.\d*)?([kKmM])?$/.exec(written);
  if (match === null) {
    if (/^\d+,\d{1,2}[kKmM]?$/.test(written)) return { refused: "Write a decimal with a point, such as 1.5M." };
    return { refused: "Write a number of tokens, such as 200k." };
  }
  if (match[2] === "." && match[3] === undefined) return { refused: null };
  const scale = match[3] === undefined ? 1 : match[3].toLowerCase() === "k" ? 1000 : 1_000_000;
  const budget = Math.round(Number(match[1].replace(/,/g, "") + (match[2] ?? "")) * scale);
  if (!Number.isSafeInteger(budget)) return { refused: "Write a number of tokens, such as 200k." };
  if (budget < BUDGET_FLOOR) return { refused: "A budget is at least 1k tokens." };
  if (spent > 0 && budget <= spent) return { refused: `More than the ${spentWritten(spent)} spent so far.` };
  return { budget };
}

/** The budget written in the form: null for none, the tokens it allows, or
    undefined where what is written is not a budget the form takes. */
export function readBudget(text: string, spent = 0): number | null | undefined {
  const read = budgetRead(text, spent);
  return "budget" in read ? read.budget : undefined;
}

/** Why the form refuses the budget written in it, or null where it takes
    it or the number is still being written. */
export function budgetRefusal(text: string, spent = 0): string | null {
  const read = budgetRead(text, spent);
  return "refused" in read ? read.refused : null;
}

/** Who checks a goal, in the small text under it opened: Chord where its
    judge runs it, and the harness in its own words where its own goals do. */
export function whoChecks(goal: SessionGoal, harness: HarnessId): string {
  if (goal.engine === "chord") {
    const judge = goal.judge;
    if (judge === undefined || judge.model.trim() === "") return "Chord checks after each turn";
    return `Chord checks after each turn, with ${judge.model} through ${harnessProfile(judge.harness).product}`;
  }
  const product = harnessProfile(harness).product;
  const words = harnessDescriptor(harness)?.goalCheck ?? "";
  return words.trim() === "" ? `${product} checks the goal itself` : words.replaceAll("{product}", product);
}

/** Who checks a goal set now for a session of `harness`, as the form says. */
export function whoWillCheck(harness: HarnessId, engine: SessionGoal["engine"] | null): string {
  return whoChecks({ engine: engine ?? "native" } as SessionGoal, harness);
}

/** What a goal's row note says until the session is looked at, and in which
    colour: a goal met, or one that stopped short of it. */
export function goalNote(goal: SessionGoal | null): { text: string; tone: "ok" | "warm" } | null {
  switch (goal?.status) {
    case "met":
      return { text: "Goal met", tone: "ok" };
    case "stopped":
      return { text: "Goal stopped", tone: "warm" };
    case "stuck":
      return { text: "Goal stuck", tone: "warm" };
    case "budgetSpent":
      return { text: "Goal budget spent", tone: "warm" };
    default:
      return null;
  }
}

/** For each session, the goal's setting and status last seen with the
    session on screen: its row's note shows once for each change. */
const noteSeen = new SvelteMap<string, string>();
const noteMark = (goal: SessionGoal) => `${goal.generation}\n${goal.status}`;

/** The note on a session's row for its goal: while the session is unread,
    once for each change the user has not yet seen. */
export function rowGoalNote(sessionKey: string, goal: SessionGoal | null, unread: boolean) {
  const note = goalNote(goal);
  if (note === null || goal === null || !unread) return null;
  return noteSeen.get(sessionKey) === noteMark(goal) ? null : note;
}

/** The session on screen shows where its goal stands. */
export function sawGoal(sessionKey: string, goal: SessionGoal | null) {
  if (goal === null) return;
  const mark = noteMark(goal);
  if (noteSeen.get(sessionKey) !== mark) noteSeen.set(sessionKey, mark);
}

/** When a goal was set, and by whom, as its opened line says it. */
export function setSaid(goal: SessionGoal, harness: HarnessId): string {
  const when = clock(goal.setAt * 1000);
  return goal.origin === "harness" ? `In ${harnessProfile(harness).product}, at ${when}` : `By you, at ${when}`;
}

// ---- asking the core ----

/** A goal request of the window, answered with why it was refused, or null
    once the core took it; what it kept is taken at once. */
async function ask(target: GoalTarget, request: () => Promise<SessionGoal | boolean>): Promise<string | null> {
  try {
    const answer = await request();
    const key = goalKey(hostOf(target.project), target.conversation);
    if (typeof answer === "object") change(key, answer, true);
    else if (answer) change(key, null, true);
    return null;
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}

export const setGoal = (target: GoalTarget, objective: string, budget: number | null = null) =>
  ask(target, () => core().goalSet(target, objective, budget));
export const clearGoal = (target: GoalTarget, generation: string) =>
  ask(target, () => core().goalClear(target, generation));
export const pauseGoal = (target: GoalTarget, generation: string) =>
  ask(target, () => core().goalPause(target, generation));
export const resumeGoal = (target: GoalTarget, generation: string) =>
  ask(target, () => core().goalResume(target, generation));
/** Gives the goal `budget` tokens in all, null for no limit, keeping what
    was spent on it. */
export const budgetGoal = (target: GoalTarget, generation: string, budget: number | null) =>
  ask(target, () => core().goalBudget(target, generation, budget));

// ---- the form ----

/** An open goal form: the objective and the budget written in it, and
    whether the keyboard starts in the budget's field. */
export interface GoalForm {
  draft: string;
  budget: string;
  toBudget: boolean;
}

/** The goal forms open, by session key. */
export const goalForms = new SvelteMap<string, GoalForm>();

/** Opens the goal form of a session, with `draft` written in it, and the
    budget where one is given. */
export function openGoalForm(sessionKey: string, draft: string, budget?: number, toBudget = false) {
  goalForms.set(sessionKey, { draft, budget: budgetWritten(budget), toBudget });
}

export function closeGoalForm(sessionKey: string) {
  goalForms.delete(sessionKey);
}

/** Forgets every goal, for a window that starts over. */
export function resetGoals() {
  kept.clear();
  heard.clear();
  lines.clear();
  logged.clear();
  unlogged.clear();
  heardOf.clear();
  checkIds.clear();
  anchors.clear();
  goalForms.clear();
}
