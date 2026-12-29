/** What the pages say of a team's run, from the summary on its rows and,
    where the sheet has read it, its detail. */
import { clock } from "$lib/thread";
import { shortLinks } from "$lib/runSteps";
import type { ApprovalSummary, ListedSession, PhoneApproval, TeamRunSummary, WaitingApproval } from "./phone";

export type Stage = "plan" | "change";

export const LEAD = "Lead";

export const open = ({ standing }: Pick<ApprovalSummary, "standing">) => standing === "waiting" || standing === "outOfDate";

/** The round the user would allow next. */
export const nextRound = ({ rounds, allowed }: Pick<WaitingApproval, "rounds" | "allowed">) => rounds + allowed + 1;

const sentence = (text: string) => text.charAt(0).toLocaleUpperCase() + text.slice(1);
const times = (count: number) => (count === 1 ? "once" : count === 2 ? "twice" : `${count} times`);

/** "Reviewer asked for changes 3 times", without the name. */
export const asked = (count: number) => (count === 0 ? "waits for you" : `asked for changes ${times(count)}`);

/** Who waits, and the words after it. */
export function waitWords(waiting: readonly Pick<WaitingApproval, "who">[]): { who: string; rest: string } | null {
  if (waiting.length === 0) return null;
  return waiting.length === 1
    ? { who: waiting[0].who, rest: " waits for you" }
    : { who: `${waiting.length} approvals`, rest: " wait for you" };
}

/** What the conversation's top bar says of the run, in place of the
    agent's product. `spoken` keeps the words the line has no room for. A
    step is only said while the computer tells it. */
export function lineOf(run: TeamRunSummary, waiting: readonly WaitingApproval[], live: boolean): { text: string; spoken: string; yours: boolean } {
  const say = (text: string, spoken = text, yours = false) => ({ text, spoken, yours });
  if (run.agent !== null) return say(live && run.words ? sentence(run.words) : run.agent);
  if (waiting.length > 0) {
    const { who, rest } = waitWords(waiting)!;
    return say("Waits for you", who + rest, true);
  }
  const count = `${run.passed} of ${run.of}`;
  const approvals = `${count} approval${run.of === 1 ? "" : "s"}`;
  const review = (words: string) => (run.of === 0 ? say(words) : say(`${words} · ${count}`, `${words}, ${approvals}`));
  switch (live ? run.step : null) {
    case "plan": return say("Planning");
    case "planGates": return review("Plan in review");
    case "build": return say(remakes(run) ? "Making changes" : "Building");
    case "changeGates": return review("In review");
    case "handOver": return say("Handing over");
    case "done": return say(run.handedOver ? "Handed over" : "Done");
    case null: return say(run.handedOver ? "Handed over" : run.of === 0 ? run.team : approvals);
  }
}

/** Whether the builder works on a change an approver has looked at. */
function remakes(run: TeamRunSummary) {
  return run.hasChange && ((run.when === "change" && (run.round ?? 1) > 1) ||
    run.approvals.some(({ when, standing }) => when === "change" && standing === "outOfDate"));
}

/** Drawn as a tick, a dash, a full dot, an empty one, or the user's ring. */
export type Mark = "done" | "waived" | "now" | "todo" | "yours";

/** One line of the run's flow. `pane` is what a press opens in the sheet,
    `session` the session it opens. */
export interface FlowRow {
  key: string;
  name: string;
  stage: boolean;
  sub: string | null;
  standing: string | null;
  mark: Mark;
  pane?: string;
  session?: string;
}

/** Whether `who` reads for `approval` now. */
export function reading(run: TeamRunSummary, approval: Pick<ApprovalSummary, "who" | "when" | "standing">, sessions: readonly ListedSession[]): boolean {
  if (!open(approval)) return false;
  const at = run.step === "planGates" ? "plan" : run.step === "changeGates" ? "change" : run.step === null ? run.when : null;
  return at === approval.when && sessions.some(({ teamRun, running }) => running === true && teamRun?.lead === run.lead && teamRun.agent === approval.who);
}

export interface Shown {
  run: TeamRunSummary;
  waiting: readonly WaitingApproval[];
  /** The run as the sheet read it, where that is how it stands. */
  gates: readonly PhoneApproval[] | null;
  /** The computer's sessions. */
  sessions: readonly ListedSession[];
  live: boolean;
}

export function standingWords({ run, waiting, gates, sessions, live }: Shown, approval: ApprovalSummary): { words: string; mark: Mark; round: string | null } {
  if (waiting.some(({ id }) => id === approval.id)) return { words: "Waits for you", mark: "yours", round: null };
  const known = gates?.find(({ id }) => id === approval.id);
  switch (approval.standing) {
    case "approved": return { words: "Approved", mark: "done", round: null };
    case "kept": return { words: "Approved, kept", mark: "done", round: null };
    case "waived": return { words: "Waived by you", mark: "waived", round: null };
    case "notNeeded": return { words: "Not needed", mark: "waived", round: null };
  }
  const reads = live && reading(run, approval, sessions);
  const refused = known !== undefined && known.verdict?.approved === false;
  const round = known === undefined || known.asks === 0 || (refused && !reads) ? null
    : known.asks >= known.rounds ? `round ${known.rounds + known.allowed}` : `round ${known.asks + 1} of ${known.rounds}`;
  if (reads) return { words: "Reading", mark: "now", round };
  if (approval.standing === "outOfDate") return { words: "Out of date", mark: "todo", round };
  return { words: refused ? "Asked for changes" : "Not yet", mark: "todo", round };
}

/** The run from its plan to its hand-over, one line each. */
export function flowOf(shown: Shown, at: { hasPlanText: boolean; builder: string | null }): FlowRow[] {
  const { run, live, gates } = shown;
  const step = live && shown.waiting.length === 0 ? run.step : null;
  const approvals = (when: Stage) => run.approvals.filter((approval) => approval.when === when).map((approval): FlowRow => {
    const { words, mark, round } = standingWords(shown, approval);
    const told = mark === "yours" || (gates !== null && words !== "Not yet" && words !== "Not needed");
    return { key: `gate:${approval.id}`, name: approval.who, stage: false, sub: round, standing: words, mark, ...(told ? { pane: `gate:${approval.id}` } : {}) };
  });
  const building = step === "build";
  return [
    { key: "plan", name: "Plan", stage: true, sub: run.planner ?? LEAD, standing: step === "plan" ? "Writing" : null,
      mark: step === "plan" ? "now" : run.hasPlan ? "done" : "todo", ...(run.hasPlan && at.hasPlanText ? { pane: "plan" } : {}) },
    ...approvals("plan"),
    { key: "build", name: "Build", stage: true, sub: run.builder ?? LEAD, standing: building ? (remakes(run) ? "Making changes" : "Building") : null,
      mark: building ? "now" : run.hasChange ? "done" : "todo", ...(at.builder ? { session: at.builder } : {}) },
    ...approvals("change"),
    run.handedOver
      ? { key: "hand", name: "Hand over", stage: true, sub: shortLinks(run.handedOver.line), standing: moment(run.handedOver.at), mark: "done", pane: "hand" }
      : { key: "hand", name: "Hand over", stage: true, sub: null, standing: step === "handOver" ? LEAD : null, mark: step === "handOver" ? "now" : "todo" },
  ];
}

/** A time of the run, in seconds: the clock today, the day before it on
    another day. */
export function moment(at: number, now = Date.now()): string {
  const day = new Date(at * 1000);
  if (day.toDateString() === new Date(now).toDateString()) return clock(at * 1000);
  return `${day.toLocaleDateString([], { month: "short", day: "numeric" })}, ${clock(at * 1000)}`;
}

/** What stands over the words an approver gave. */
export function askedLine(gate: PhoneApproval, reads: boolean): string {
  const what = gate.when === "plan" ? "the plan" : "the change";
  if (gate.asks === 0) return reads ? `Reading ${what}.` : `Has not answered on ${what} yet.`;
  return [
    reads ? `Reading ${what} again.` : null,
    gate.allowed > 0 && !gate.atLimit ? `You allowed round ${gate.rounds + gate.allowed}.` : null,
    `Asked for changes ${gate.asks <= gate.rounds ? `${gate.asks} of ${gate.rounds} times` : times(gate.asks)}.`,
    gate.verdict?.approved === false ? `Last at ${moment(gate.verdict.at)}:` : null,
  ].filter(Boolean).join(" ");
}

/** What waiving this approval leaves: what else the stage waits for. */
export function waiveLeaves(run: TeamRunSummary, id: number, when: Stage): string {
  const held = run.approvals.filter((approval) => approval.id !== id && approval.when === when && open(approval)).map(({ who }) => `the ${who}`);
  const last = held.pop();
  if (last === undefined) return `The ${when} goes on without it.`;
  return `The ${when} then waits only for ${held.length ? `${held.join(", ")} and ${last}` : last}.`;
}
