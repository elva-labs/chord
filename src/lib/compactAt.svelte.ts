/**
 * The context, in tokens, at which a Claude Code session compacts its
 * conversation on its own: one choice for the user's own sessions and one
 * for the sessions other sessions start.
 *
 * Every turn reads the whole context, so a smaller one costs less per
 * turn. Each choice is a figure, none for the agent's own limit, or no
 * choice at all: the user's own sessions then keep the agent's limit, and
 * started ones compact at STARTED_COMPACT_AT. Both are settings kept with
 * the others for the machine, and the user's alone to change. A session
 * takes the figure when it starts or is resumed, and a running one before
 * the next message sent to it while it rests, as `integrated.svelte`
 * says. A started conversation in Chord goes on from its notes at its
 * figure rather than compacting, and Claude Code is told a figure above
 * it, for a turn that runs on past it.
 */

import type { Settings } from "$lib/core";
import { persist } from "$lib/persist";

/** The fewest tokens a session compacts at: Claude Code takes no fewer. */
export const FEWEST_COMPACT_AT = 100_000;
/** The most tokens a session compacts at: the largest context a model
    holds. */
export const MOST_COMPACT_AT = 1_000_000;
/** Where a started session compacts while the user has not chosen. */
export const STARTED_COMPACT_AT = 300_000;
/** How far above the figure a conversation that goes on from its notes
    there has Claude Code compact on its own. Claude Code compacts some
    30,000 to 35,000 tokens below the figure it is given, so this leaves
    the turn that crosses the figure room to end before Claude Code
    compacts it, as it still does a turn that runs on past that. */
export const BACKSTOP_ABOVE = 100_000;
/** The choice of the agent's own limit, as the settings keep it. */
export const NO_COMPACT_AT = "none";

/** A kind of session's choice: a figure, none for the agent's own limit,
    or null where the user has not chosen. */
export type CompactChoice = number | typeof NO_COMPACT_AT | null;

export const compactAt = $state({
  /** The choice for the user's own sessions. */
  own: null as CompactChoice,
  /** The choice for a session another session started. */
  started: null as CompactChoice,
});

/** Whether a figure is one a session may compact at. */
export function fitsCompactAt(value: unknown): value is number {
  return (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= FEWEST_COMPACT_AT &&
    value <= MOST_COMPACT_AT
  );
}

/** The figure a kind of session compacts at now, or null for the agent's
    own limit. */
export function compactFigure(which: "own" | "started"): number | null {
  const chosen = compactAt[which];
  if (chosen === null) return which === "started" ? STARTED_COMPACT_AT : null;
  return chosen === NO_COMPACT_AT ? null : chosen;
}

/** Where Claude Code is told to compact a conversation that goes on from
    its notes at `figure`: above it, never past the largest context a
    model holds. */
export function backstopFor(figure: number): number {
  return Math.min(figure + BACKSTOP_ABOVE, MOST_COMPACT_AT);
}

/** The other machines whose core says what a Claude Code run was started
    with, by host: a run there can go on from its notes at its figure. */
const sayingHosts = new Set<string>();

/** Hears what the core of the machine `host`, null for this one, says a
    run was started with. */
export function heardRanWith(host: string | null, ran: RanWith) {
  if (host !== null && ran.compactsAsSet !== undefined) sayingHosts.add(host);
}

/** Whether a run on the machine `host`, null for this one, can go on from
    its notes at its figure, so is told the figure above it: on this
    machine, whose core is the window's own, and on another once its core
    has said what a run there was started with. A core that does not say
    is told the figure itself, and its runs compact there. */
export function backstopsOn(host: string | null): boolean {
  return host === null || sayingHosts.has(host);
}

/** What the core says a Claude Code run was started with: the figure it
    was given, null for none, and whether the user's own Claude Code figure
    wins over it. Either is missing where the core does not say. */
export interface RanWith {
  compactAt?: number | null;
  compactsAsSet?: boolean;
}

/** Whether a Claude Code run started as `ran` says compacts elsewhere than
    `wanted`, the figure its session is given now: never where the core did
    not say what it gave the run, nor where the user's own Claude Code
    figure wins, which a start again would not change. */
export function figureChanged(ran: RanWith | null, wanted: number | null): boolean {
  if (ran === null || ran.compactAt === undefined || ran.compactsAsSet !== false) return false;
  return ran.compactAt !== wanted;
}

/** This part of the settings. */
export function compactAtSettings(): Pick<Settings, "ownCompactAt" | "startedCompactAt"> {
  return { ownCompactAt: compactAt.own, startedCompactAt: compactAt.started };
}

/** A choice as the core gives it: a figure that does not fit is no
    choice. */
function choiceOf(value: unknown): CompactChoice {
  return value === NO_COMPACT_AT || fitsCompactAt(value) ? value : null;
}

/** Takes the core's word for the machine. */
export function adoptCompactAt(own: unknown, started: unknown) {
  compactAt.own = choiceOf(own);
  compactAt.started = choiceOf(started);
}

/** Sets where the user's own sessions compact. */
export function setOwnCompactAt(choice: CompactChoice) {
  compactAt.own = choice;
  persist({ ownCompactAt: choice });
}

/** Sets where started sessions compact. */
export function setStartedCompactAt(choice: CompactChoice) {
  compactAt.started = choice;
  persist({ startedCompactAt: choice });
}

/** Test seam. */
export function resetCompactAt() {
  compactAt.own = null;
  compactAt.started = null;
  sayingHosts.clear();
}
