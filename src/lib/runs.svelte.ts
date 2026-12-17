import { untrack } from "svelte";
import { SvelteSet } from "svelte/reactivity";
import { core, type RunSeen, type RunState } from "$lib/core";
import { stepOf, type Step, type Working } from "$lib/runSteps";
import { byKey, byToken, isLive } from "$lib/sessions.svelte";
import { beganHere } from "$lib/teamSwitch.svelte";

/**
 * The team runs of the sessions on screen, as the core reads them. A view
 * follows its session's run while it is drawn; the core says when a run
 * moved, and every view following a session of that run reads it again,
 * once for a burst of moves. A change of the tree is not told: it shows
 * on the next read, when the view comes into sight or a turn of a session
 * in the run begins or ends.
 */

/** The run each followed session leads or is a member of, by session key;
    null where it is in none. */
export const runs = $state({ of: {} as Record<string, RunState | null> });

/** Why the core could not read the run of a followed session, by session
    key, until a read succeeds. */
export const unread = $state({ of: {} as Record<string, string> });

/** The sessions read to be in a run at some point while this window ran,
    by key: only such a session can say its run has ended. */
export const hadRun = new SvelteSet<string>();

/** How long a burst of moves is gathered before the runs are read. */
export const BURST = 100;

/** How many views follow each session. */
const followers = new Map<string, number>();
/** The one watch on each followed session's turns, however many follow. */
const watches = new Map<string, () => void>();
/** The last read asked for each session: an older answer is dropped. */
const latest = new Map<string, number>();
let reads = 0;
let moved: Set<string> | null = null;

/** Reads the run of a session, keeping what was read before where the
    core cannot say, with why it could not, and with `keepGone`, where the
    session is in no run. */
export async function readRun(key: string, keepGone = false): Promise<void> {
  const session = byKey(key);
  if (session === null) return;
  const read = ++reads;
  latest.set(key, read);
  let state: RunState | null;
  try {
    state = await core().runState(session.project, session.token);
  } catch (error) {
    if (latest.get(key) === read && followers.has(key)) {
      unread.of[key] = error instanceof Error ? error.message : String(error);
    }
    return;
  }
  if (latest.get(key) !== read || !followers.has(key)) return;
  delete unread.of[key];
  if (state === null && keepGone) return;
  if (state !== null) hadRun.add(key);
  runs.of[key] = state;
}

/** Follows a session's run while a view draws it. Answers the way to stop. */
export function followRun(key: string): () => void {
  followers.set(key, (followers.get(key) ?? 0) + 1);
  void readRun(key);
  if (!watches.has(key)) watches.set(key, watchTurns(key));
  return () => {
    const left = (followers.get(key) ?? 1) - 1;
    if (left > 0) {
      followers.set(key, left);
      return;
    }
    followers.delete(key);
    watches.get(key)?.();
    watches.delete(key);
    latest.delete(key);
    delete runs.of[key];
    delete unread.of[key];
  };
}

/** Reads a followed session's run again when a turn of it, or of any
    session in its run, begins or ends. A read that only learns who is in
    the run is no turn, so each session is compared with its own last. */
function watchTurns(key: string): () => void {
  const before = new Map<string, boolean>();
  return $effect.root(() => {
    $effect(() => {
      const own = byKey(key)?.token;
      const run = runs.of[key];
      const tokens = new Set(own === undefined ? [] : [own]);
      if (run != null) for (const token of [run.run.lead, ...(run.members ?? []).map((member) => member.token)]) tokens.add(token);
      let turned = false;
      for (const token of tokens) {
        const now = busy(token);
        if (before.has(token) && before.get(token) !== now) turned = true;
        before.set(token, now);
      }
      if (turned) untrack(() => void readRun(key));
    });
  });
}

function readMoved() {
  const leads = moved ?? new Set<string>();
  moved = null;
  for (const key of followers.keys()) {
    const session = byKey(key);
    if (session === null) continue;
    const known = runs.of[key];
    const ours = leads.has(session.token) || (known != null && leads.has(known.run.lead));
    // A session another started may have joined a run since it was read.
    if (ours || (known == null && session.delegated)) void readRun(key);
  }
}

let heardMoved: (lead: string) => void = () => {};

/** Hears that the run of a lead moved, by the lead's token, as the core
    says it. */
export function onRunMoved(handler: (lead: string) => void) {
  heardMoved = handler;
}

/** Hears the core say a run moved. */
export function runMoved(lead: string) {
  heardMoved(lead);
  if (moved === null) {
    moved = new Set();
    setTimeout(readMoved, BURST);
  }
  moved.add(lead);
}

/** Follows the core's word on runs for as long as the window is open. */
export function hearRuns(): Promise<() => void> {
  return core().onRunChanged(({ lead }) => runMoved(lead));
}

/** Whether a run's lead has no row in the window: the run is ended from
    one of its members then. */
export function leadGone(state: RunState): boolean {
  return byToken(state.run.lead) === null;
}

/** What the window shows of a run, which a waiver names. */
export function seenOf(state: RunState): RunSeen {
  return {
    plan: state.plan?.hash ?? null,
    changes: state.places.map((place) => ({
      folder: place.folder,
      change: "ok" in place.change ? place.change.ok : null,
      base: place.base,
    })),
  };
}

/** Waives a gate of the session's run, for `seen`, what the window showed
    of it when the user was asked why, saying why. Answers why the core
    refused, or null. A refusal reads the run again before it answers, so
    what moved on is shown, and keeps the gates in view when the run is
    gone, so the refusal is read where it was asked. */
export async function waive(key: string, gate: number, reason: string, seen: RunSeen): Promise<string | null> {
  const session = byKey(key);
  if (session === null) return "That session is gone.";
  try {
    await core().runWaive(session.project, session.token, gate, reason, seen);
  } catch (error) {
    await readRun(key, true);
    return error instanceof Error ? error.message : String(error);
  }
  await readRun(key);
  return null;
}

/** Allows another round of a gate of the session's run, in every place it
    waits for the user in, for `seen`, what the window showed of it.
    Answers why the core refused, or null. A refusal reads the run again
    before it answers, as a waiver's does. */
export async function allowRound(key: string, gate: number, seen: RunSeen): Promise<string | null> {
  const session = byKey(key);
  if (session === null) return "That session is gone.";
  try {
    await core().runAllowRound(session.project, session.token, gate, seen);
  } catch (error) {
    await readRun(key, true);
    return error instanceof Error ? error.message : String(error);
  }
  await readRun(key);
  return null;
}

/** Ends the run the session is in, by its lead's token. Answers why the
    core refused, or null once it is ended. */
export async function endRun(key: string): Promise<string | null> {
  const session = byKey(key);
  const state = runs.of[key];
  if (session == null || state == null) return "That session is gone.";
  try {
    await core().runEnd(session.project, state.run.lead);
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
  await readRun(key);
  return null;
}

const busy = (token: string) => {
  const session = byToken(token);
  return session !== null && isLive(session) && (session.working || session.needs === "permission");
};

/** Who of a run is at work now, by the rows the window has. */
export function workingOf(state: RunState): Working {
  return {
    lead: busy(state.run.lead),
    member: (agent) => (state.members ?? []).some((member) => member.agent === agent && busy(member.token)),
  };
}

/** The step a run is on, or null where its lead is not running, which
    leaves nothing to say of where it stands, except a hand-over the lead
    recorded that stands: that needs no live lead to be true. A run begun
    where its session was stands at Plan until the lead's next message. */
export function stepNow(state: RunState): Step | null {
  const lead = byToken(state.run.lead);
  const begun = beganHere(state.run.lead) && state.plan === null && state.handedOver == null;
  const step = begun ? "plan" : stepOf(state, workingOf(state));
  if (lead !== null && isLive(lead)) return step;
  return state.handedOver != null && step === "done" ? step : null;
}
