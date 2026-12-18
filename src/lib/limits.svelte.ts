import { folderForAccount } from "$lib/logins.svelte";
import type { HarnessId, IntegratedEventBody, IntegratedLimitWindow, LimitsState, LimitsTold } from "$lib/core";

/**
 * The usage limits of each account, as the agents report them.
 *
 * Limits belong to an account, not to a session: every session on an
 * account shows the same figures, integrated or in a terminal. So the
 * figures are kept by machine, agent and account, the machine being the
 * host a session's project is on, null for this one, and the account the
 * session's, null for the harnesses' own login. The same account name on two
 * machines is two logins. The report taken last wins, whoever sent it.
 * Reports come from the limits event, from the snapshot a window asks for
 * when it comes to a session late, and from the machine's own reads, which
 * the limits poll asks for.
 *
 * Beside each account's figures is where its machine's reads of them
 * stand: the last read that failed, when the next is due, and whether a
 * read waits on a turn. A machine whose core is older tells none, and its
 * figures show with no reason.
 *
 * Below the store is what the status bar and its popover say of a report:
 * the order and names of its windows, how near its end each is, which is
 * the most used, when each resets and how old the figures are.
 */

export type LimitsReport = Extract<IntegratedEventBody, { type: "limits" }>;

const known = $state<Record<string, LimitsReport>>({});
const states = $state<Record<string, LimitsState>>({});
/** The accounts a read by hand is out for. */
const byHand = $state<Record<string, true>>({});

function keyOf(host: string | null, agent: string, account: string | null, folder?: string): string {
  return JSON.stringify([host, agent, folder ?? folderForAccount(host, agent as HarnessId, account)]);
}

/** The report with the windows the other has that it lacks, each as the
    other last had it, so a window the account has does not leave because
    one report names fewer, as a push between reads does. The plan and the
    last read are the other's where the report has none. */
function filled(report: LimitsReport, other: LimitsReport): LimitsReport {
  const windows = report.windows.map((window) => ({ ...window }));
  for (const window of other.windows) {
    if (!windows.some((known) => known.kind === window.kind && known.model === window.model))
      windows.push({ ...window });
  }
  return {
    type: "limits",
    agent: report.agent,
    plan: report.plan ?? other.plan,
    readAt: report.readAt ?? other.readAt,
    takenAt: report.takenAt,
    windows,
  };
}

/** Takes a report of the limits of an account on a machine. Where its
    figures last moved before the held report's did, the held ones stand;
    of two that moved at the same second, the one with the later read
    stands. Either way a window only the other has is kept. A plan-only
    report (with no windows) updates the plan on held figures without
    moving their timestamps or dropping their windows. */
export function heardLimits(host: string | null, account: string | null, report: LimitsReport, folder?: string) {
  const key = keyOf(host, report.agent, account, folder);
  const held = known[key];
  if (held === undefined) {
    known[key] = filled(report, { ...report, windows: [] });
    return;
  }
  if (report.windows.length === 0 && held.windows.length > 0) {
    if (report.plan !== null && report.plan !== held.plan) known[key] = { ...held, plan: report.plan };
    return;
  }
  const older =
    held.takenAt > report.takenAt ||
    (held.takenAt === report.takenAt && (held.readAt ?? 0) > (report.readAt ?? 0));
  known[key] = older ? filled(held, report) : filled(report, held);
}

/** The last report for an agent under an account on a machine, or null
    before one. */
export function limitsOf(host: string | null, agent: HarnessId, account: string | null, folder?: string): LimitsReport | null {
  return known[keyOf(host, agent, account, folder)] ?? null;
}

/** Takes what a machine answered for an account: the figures alone, as an
    older core answers, or the figures with where its reads stand. */
export function heardAnswer(
  host: string | null,
  agent: HarnessId,
  account: string | null,
  answer: LimitsReport | LimitsTold | null | undefined,
  folder?: string,
) {
  if (answer === null || answer === undefined) return;
  if ("type" in answer) {
    heardLimits(host, account, answer, folder);
    return;
  }
  if (answer.limits !== null) heardLimits(host, account, answer.limits, folder);
  states[keyOf(host, agent, account, folder)] = answer.state;
}

/** Where the reads of an account stand, or null where its machine has not
    said. */
export function readStateOf(host: string | null, agent: HarnessId, account: string | null, folder?: string): LimitsState | null {
  return states[keyOf(host, agent, account, folder)] ?? null;
}

/** Marks a read by hand of an account as out, or no longer. */
export function readingByHand(host: string | null, agent: HarnessId, account: string | null, out: boolean, folder?: string) {
  const key = keyOf(host, agent, account, folder);
  if (out) byHand[key] = true;
  else delete byHand[key];
}

/** Whether a read by hand of an account is out. */
export function isReadingByHand(host: string | null, agent: HarnessId, account: string | null, folder?: string): boolean {
  return byHand[keyOf(host, agent, account, folder)] === true;
}

/** Test seam. */
export function resetLimits() {
  for (const key of Object.keys(known)) delete known[key];
  for (const key of Object.keys(states)) delete states[key];
  for (const key of Object.keys(byHand)) delete byHand[key];
}

// ---- what a report says ----

/** How near its end a window is: `warn` near it, `error` at it. */
export type Tone = "normal" | "warn" | "error";

/** One window as the bar and the popover show it. */
export interface Figure {
  kind: IntegratedLimitWindow["kind"];
  /** Short, for the bar: `5h`, `Week`, or the model a week counts alone. */
  label: string;
  /** In words, for the popover. */
  name: string;
  /** Percent used as shown, or null once the window has reset since the
      figures were taken, since what it holds now is not known. */
  percent: number | null;
  tone: Tone;
  /** Used up: the agent says so, or it is at 100%. */
  reached: boolean;
  /** When it starts over, in milliseconds, where the agent says. */
  resetsAt: number | null;
}

/** From this share used a window is near its end, whatever the agent
    reads. */
export const WARN_FROM = 80;
/** Figures older than this say how old they are. An account in use is
    read about every five minutes while a session of it works and the
    window is in use, and every half hour while none does, so figures this
    old mean nothing here moved them, its reads failed, or the window was
    left for a while. */
export const STALE_AFTER = 15 * 60_000;

const ORDER: IntegratedLimitWindow["kind"][] = ["session", "weekly", "weeklyScoped"];

function labelOf(window: IntegratedLimitWindow): string {
  if (window.kind === "session") return "5h";
  if (window.kind === "weekly") return "Week";
  return window.model ?? "Model";
}

function nameOf(window: IntegratedLimitWindow): string {
  if (window.kind === "session") return "Session (5 hours)";
  if (window.kind === "weekly") return "Week";
  return window.model === null ? "Week, one model" : `Week, ${window.model} only`;
}

/** A share as it is shown: whole, and 100 only when it is all used, so a
    window just short of its end never reads as at it. */
export function shownPercent(percent: number): number {
  if (percent >= 100) return 100;
  return Math.max(0, Math.min(99, Math.round(percent)));
}

/** How near its end a window is, by its share used first: at 100% or
    where the agent says reached it is at its end, from `WARN_FROM` it is
    near it whatever the agent reads, and below that it is near it only
    where the agent says warning. The agent's reading never lowers what the
    share says, since reads of one window differ in whether they carry one. */
export function toneOf(window: IntegratedLimitWindow): Tone {
  if (window.severity === "reached" || window.percent >= 100) return "error";
  if (window.percent >= WARN_FROM || window.severity === "warning") return "warn";
  return "normal";
}

/** The windows of a report in a steady order, the session window first.
    One that has reset since the figures were taken is drawn as reset. */
export function figuresOf(report: LimitsReport, now: number): Figure[] {
  return [...report.windows]
    .sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind))
    .map((window) => {
      const resetsAt = window.resetsAt === null ? null : window.resetsAt * 1000;
      const over = resetsAt !== null && resetsAt <= now;
      const tone = over ? "normal" : toneOf(window);
      return {
        kind: window.kind,
        label: labelOf(window),
        name: nameOf(window),
        percent: over ? null : shownPercent(window.percent),
        tone,
        reached: tone === "error",
        resetsAt,
      };
    });
}

const RANK: Record<Tone, number> = { normal: 0, warn: 1, error: 2 };

/** The figure that stands for the rest where only one fits: the nearest
    its end, then the most used, then the first. */
export function topFigure(figures: Figure[]): Figure | null {
  let top: Figure | null = null;
  for (const figure of figures) {
    if (
      top === null ||
      RANK[figure.tone] > RANK[top.tone] ||
      (RANK[figure.tone] === RANK[top.tone] && (figure.percent ?? -1) > (top.percent ?? -1))
    )
      top = figure;
  }
  return top;
}

const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/** A time of day as the user's own clock writes it. */
export function clock(at: number): string {
  return new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

function midnight(at: number): number {
  const day = new Date(at);
  day.setHours(0, 0, 0, 0);
  return day.getTime();
}

/** When a window resets, as a person says it: `in 2 h 10 min` within a
    few hours, then the day and the time, `Thursday 9:00`, or `Thu 9:00`
    where room is short. */
export function resetWhen(resetsAt: number, now: number, short = false): string {
  const minutes = Math.max(1, Math.floor((resetsAt - now) / 60_000));
  if (minutes < 6 * 60) {
    const hours = Math.floor(minutes / 60);
    const rest = minutes % 60;
    if (hours === 0) return `in ${rest} min`;
    return rest === 0 ? `in ${hours} h` : `in ${hours} h ${rest} min`;
  }
  const days = Math.round((midnight(resetsAt) - midnight(now)) / 86_400_000);
  const time = clock(resetsAt);
  if (days === 0) return `today ${time}`;
  if (days === 1) return `tomorrow ${time}`;
  const name = DAYS[new Date(resetsAt).getDay()];
  if (days < 7) return `${short ? name.slice(0, 3) : name} ${time}`;
  const date = new Date(resetsAt).toLocaleDateString([], { day: "numeric", month: "short" });
  return `${date} ${time}`;
}

/** What the popover says of when a window resets, or did. */
export function resetWords(figure: Figure, now: number): string {
  if (figure.resetsAt === null) return figure.reached ? "Reached" : "";
  if (figure.percent === null) return `Reset at ${clock(figure.resetsAt)}`;
  const when = `resets ${resetWhen(figure.resetsAt, now)}`;
  return figure.reached ? `Reached, ${when}` : when;
}

/** An age in words, such as `3 hours ago`. */
function aged(ms: number): string {
  const minutes = Math.floor(Math.max(0, ms) / 60_000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return hours === 1 ? "an hour ago" : `${hours} hours ago`;
  const days = Math.floor(hours / 24);
  return days === 1 ? "a day ago" : `${days} days ago`;
}

/** How old a report's figures are by `now`: as old as its oldest, which
    is the last read the agent answered, or the report itself where no
    read was answered. A push between reads moves only the windows it
    names, so a newer figure does not make the rest newer; `moved` says a
    push came a minute or more after the read, and `newer` how old the
    figures it moved are. */
export function ageOf(
  report: Pick<LimitsReport, "readAt" | "takenAt">,
  now: number,
): { stale: boolean; moved: boolean; long: string; newer: string } {
  const ms = now - (report.readAt ?? report.takenAt) * 1000;
  return {
    stale: ms >= STALE_AFTER,
    moved: report.readAt !== null && report.takenAt - report.readAt >= 60,
    long: aged(ms),
    newer: aged(now - report.takenAt * 1000),
  };
}

const PLANS: Record<string, string> = {
  free: "Free",
  pro: "Pro",
  plus: "Plus",
  max: "Max",
  team: "Team",
  business: "Business",
  enterprise: "Enterprise",
  edu: "Edu",
};

/** A plan as a person reads it: the agents' own ids, `team` and `max`, as
    Team and Max, with a tier after the plan as it is written, `max_20x` as
    Max 20x, and a display name or any other value as the agent wrote it. */
export function planName(plan: string | null): string | null {
  const id = plan?.trim() ?? "";
  if (id === "") return null;
  if (/\s/.test(id)) return id;
  const words = id.split(/[_-]+/);
  const known = words.findIndex((word) => PLANS[word.toLowerCase()] !== undefined);
  if (known === -1) return id;
  return [PLANS[words[known].toLowerCase()], ...words.slice(known + 1)].join(" ");
}
