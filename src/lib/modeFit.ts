import type { HarnessId, HarnessMode } from "$lib/core";
import type { Policy } from "$lib/coreTypes";
import { harnessDescriptor } from "$lib/harness.svelte";

/*
 * Each harness's permission modes are the core's description of it: what
 * each is called, where it stands on one scale shared by every harness, so
 * that a mode of one can be held to a mode of another, whether a session
 * starts in it, and whether it is kept as the user's last choice. A harness
 * the core did not describe has no modes here, and a mode it does not
 * list stands nowhere.
 */

function modesOf(agent: HarnessId): readonly HarnessMode[] {
  return harnessDescriptor(agent)?.modes ?? [];
}

function entry(agent: HarnessId, mode: string): HarnessMode | null {
  return modesOf(agent).find((each) => each.id === mode) ?? null;
}

/** The modes Chord starts a session of the agent in, widest
    first; of two on one step, the one its menu lists first, which is the
    one a session of another agent is given. */
function startedIn(agent: HarnessId): HarnessMode[] {
  return modesOf(agent)
    .filter((each) => each.startable)
    .sort((one, other) => other.standing - one.standing);
}

/** What a mode is called, else the agent's own name for it. */
export function modeName(agent: HarnessId, mode: string): string {
  return entry(agent, mode)?.label ?? mode;
}

/** A line on what a mode lets a session do, where the harness has one. */
export function modeAbout(agent: HarnessId, mode: string): string | null {
  return entry(agent, mode)?.description ?? null;
}

/** Where a mode stands on the scale: 0 cannot edit, 1 asks before anything
    changes, 5 asks nothing. Null for a mode the harness does not list. */
export function standing(agent: HarnessId, mode: string): number | null {
  return entry(agent, mode)?.standing ?? null;
}

/**
 * The mode a session of `agent` begins in when a session of `from` that
 * runs in `mode` starts it: that mode itself where the agents are one and
 * it is one the workbench starts a session in, else the widest one that
 * goes no further. Where none goes no further, as a Codex session started
 * from Claude Code's Plan, the narrowest. Null where `mode` is not on the
 * scale, and where `agent` has no mode a session starts in.
 */
export function fitMode(from: HarnessId, mode: string, agent: HarnessId): string | null {
  const most = standing(from, mode);
  if (most === null) return null;
  const modes = startedIn(agent);
  if (modes.length === 0) return null;
  if (from === agent && modes.some((each) => each.id === mode)) return mode;
  return (modes.find((each) => each.standing <= most) ?? modes[modes.length - 1]).id;
}

/** Where a mode that asks before anything changes stands. */
const ASKS = 1;

/** What a session of the agent is held by, widest first: its permission
    modes, or for a harness Chord judges for, the policies. */
function holds(agent: HarnessId): { id: string; standing: number }[] {
  const policies = harnessDescriptor(agent)?.conversationPolicies;
  return policies === undefined ? startedIn(agent) : [...policies].sort((one, other) => other.standing - one.standing);
}

function heldAt(agent: HarnessId, mode: string | null): number | null {
  if (mode === null) return null;
  return harnessDescriptor(agent)?.conversationPolicies?.find((each) => each.id === mode)?.standing ?? standing(agent, mode);
}

/** Whether `mode` is known to go no further than `than`, by the harness's
    modes or policies. False where either stands nowhere. */
export function knownWithin(agent: HarnessId, mode: string, than: string): boolean {
  const at = heldAt(agent, mode), most = heldAt(agent, than);
  return at !== null && most !== null && at <= most;
}

/** The policy a kept mode names, for a harness that goes by policies. */
export function policyKept(agent: HarnessId, mode: string | null): Policy | null {
  return harnessDescriptor(agent)?.conversationPolicies?.find((each) => each.id === mode)?.id ?? null;
}

/** A kept mode as the harness names it itself: none for a policy. */
export function nativeMode(agent: HarnessId, mode: string | null): string | null {
  return policyKept(agent, mode) === null ? mode : null;
}

/**
 * What a session that ran in `mode` of `from` is held by on a conversation
 * of `to`, for which `kept` is known: the narrower of the two. Where the
 * mode for that one is not known, its agent decides, unless `mode` cannot
 * edit or asks before anything changes, which is kept; `most` is how far
 * the agent may then go, unless Chord judges for it. `readsOnly` is
 * whether the session has to read only as well, since no mode of `to` is as
 * narrow as one that cannot edit. The core has the same rule.
 */
export function modeGoesOn(
  from: HarnessId, mode: string | null, to: HarnessId, kept: string | null,
): { mode: string | null; readsOnly: boolean; most?: string } {
  const at = heldAt(from, mode);
  const own = heldAt(to, kept);
  const offered = holds(to);
  const within = (at: number) => (from === to ? mode : (offered.find((each) => each.standing <= at) ?? offered.at(-1))?.id) ?? null;
  // A policy has no transcript mode to consult at start.
  const judged = harnessDescriptor(to)?.conversationPolicies !== undefined;
  if (at === null || (own === null ? !judged && at > ASKS : own <= at)) {
    const open = at !== null && kept === null && !judged;
    const most = open ? within(at) : null;
    return { mode: kept, readsOnly: false, ...(most === null ? {} : { most }) };
  }
  const next = within(at);
  return { mode: next ?? kept, readsOnly: at === 0 && heldAt(to, next) !== 0 };
}

/** Whether a mode of `from` can be fitted to `agent` at all: the modes of
    both are known, and `agent` has one a session starts in. */
export function fitsBetween(from: HarnessId, agent: HarnessId): boolean {
  return modesOf(from).length > 0 && startedIn(agent).length > 0;
}

/** The narrowest mode the workbench starts a session of the agent in; of
    two on one step, the one its menu lists first. Null where it starts
    one in none. */
export function narrowestMode(agent: HarnessId): string | null {
  const modes = startedIn(agent);
  const least = modes.at(-1);
  return least === undefined ? null : (modes.find((each) => each.standing === least.standing) ?? least).id;
}

/** The nearest mode below `mode` that the workbench starts a session of
    the agent in. Null where none is, and for a mode not on the scale. */
export function nextNarrower(agent: HarnessId, mode: string): string | null {
  const at = standing(agent, mode);
  if (at === null) return null;
  return startedIn(agent).find((each) => each.standing < at)?.id ?? null;
}

/** Whether a new session begins in a mode the user last chose: one its
    harness keeps. A mode not on the scale is not known well enough to
    begin in. */
export function carriedOver(agent: HarnessId, mode: string): boolean {
  return entry(agent, mode)?.kept === true;
}

/** The mode a session of the agent begins in unless told otherwise, the
    one that asks before anything changes. Null for a harness with no
    modes. */
export function firstMode(agent: HarnessId): string | null {
  return modesOf(agent).find((each) => each.asksFirst)?.id ?? null;
}

/** Whether a reviewer of the agent's own, rather than the user, answers
    what a mode asks. */
export function reviewed(agent: HarnessId, mode: string): boolean {
  return entry(agent, mode)?.storedAs != null;
}

/** Where a mode that asks for nothing stands. */
const UNGUARDED = 5;

/** Whether a mode runs anything unasked. One the harness does not describe,
    such as a Codex approval policy and sandbox, goes by its sandbox. */
export function unguarded(agent: HarnessId, mode: string): boolean {
  const at = standing(agent, mode);
  return at === UNGUARDED || (at === null && /\bdanger-full-access$/.test(mode));
}

/** Whether a session that reads only in `mode` puts what its sandbox does
    not let a command do to the user, a reviewer of the agent's own set
    aside: in a harness that holds it by a read-only sandbox, in any mode
    that asks and in Full access while reading only is on. */
export function asksUserInSandbox(agent: HarnessId, mode: string): boolean {
  return harnessDescriptor(agent)?.readsOnly?.by === "sandbox" && (mode === "full-access" || !unguarded(agent, mode));
}

/** How the settings file holds a kept mode: as itself, or as another mode
    with a reviewer beside it. */
export function storedMode(agent: HarnessId, mode: string): { mode: string; reviewer?: string } {
  const stored = entry(agent, mode)?.storedAs ?? null;
  return stored === null ? { mode } : { mode: stored.mode, reviewer: stored.reviewer };
}

/** The mode the settings file means by a mode and the reviewer beside it. */
export function readStoredMode(agent: HarnessId, mode: string, reviewer: unknown): string {
  const found = modesOf(agent).find(
    (each) => each.storedAs !== null && each.storedAs.mode === mode && each.storedAs.reviewer === reviewer,
  );
  return found?.id ?? mode;
}

/** Whether `mode` lets a session of the agent go no further than `than`
    does. False for a mode off the scale. */
export function noWider(agent: HarnessId, mode: string, than: string): boolean {
  const at = standing(agent, mode);
  const most = standing(agent, than);
  return at !== null && most !== null && at <= most;
}

/** The narrower of two modes of one agent; either where the other is
    null. */
export function narrowerOf(agent: HarnessId, one: string | null, other: string | null): string | null {
  if (one === null) return other;
  if (other === null) return one;
  return (standing(agent, other) ?? Infinity) < (standing(agent, one) ?? Infinity) ? other : one;
}
