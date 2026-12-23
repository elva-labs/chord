/**
 * This machine's sessions that went on on another machine. The core sees
 * the move, keeps the checkout's own work on a local branch and takes the
 * newer work in when no other session here used the checkout since; the
 * account overview lists each such session as it stands.
 *
 * Its row stays where it was, marked with the machine it went on on in the
 * quieter hand. Opened, its conversation reads up to where it left, under a
 * strip that says when and where it went on, names the kept branch, offers
 * the newer work when the core did not take it by itself, and offers to
 * move it here, like any other session of another machine. Its composer is
 * off. One whose record that machine deleted can be started here instead,
 * once the user confirms it.
 */
import { apart } from "$lib/relay.svelte";
import { chordAccount } from "$lib/chordAccount.svelte";
import { core, type MovedAway } from "$lib/core";
import { clock } from "$lib/elsewhere.svelte";
import { hostOf } from "$lib/remotePath";
import type { Session } from "$lib/sessions.svelte";

export const movedAway = $state({
  /** The token whose newer work is being taken. */
  taking: null as string | null,
  reclaiming: null as string | null,
  /** The token being started here on the user's word. */
  starting: null as string | null,
  /** Why taking the newer work failed, by token. */
  failed: {} as Record<string, string>,
});

/** The session `token` as gone on on another machine, if it has. */
export function movedAwayOf(token: string): MovedAway | null {
  if (token === "") return null;
  return (chordAccount.overview.movedAway ?? []).find((one) => one.token === token) ?? null;
}

/** Whether the session `token` went on on another machine and no turn of
    it runs here any more: nothing of it here takes input. */
export function heldAway(token: string): boolean {
  if (movingHere(token)) return true;
  const one = movedAwayOf(token);
  return one !== null && one.stage !== "turn";
}

/** The move that holds the row here: it went on on another machine and
    runs no turn here, either past its turn or at rest, whatever stage was
    saved. Nothing types into it, sends to it or starts it here. A row of
    the same session open live on that machine is not held. */
export function heldHere(row: Pick<Session, "token" | "status" | "project">): MovedAway | null {
  const one = hostOf(row.project) === null ? movedAwayOf(row.token) : null;
  if (one === null) return null;
  return one.stage !== "turn" || row.status === "dormant" ? one : null;
}

/** Drops the move of the session `token` once it is brought back here.
    The overview stops listing it on the core's next pass; it is dropped
    here at once so the row it comes back to takes input from the start. */
export function broughtBack(token: string): void {
  const list = chordAccount.overview.movedAway ?? [];
  if (list.some((one) => one.token === token)) {
    chordAccount.overview.movedAway = list.filter((one) => one.token !== token);
  }
}

/** Why a held row takes nothing here, for the one asking. */
export function heldWords(name: string, one: MovedAway): string {
  return `${name} continues on ${movedMachine(one)}. Move it here first.`;
}

/** The machine it went on on, by name when the machines were listed. */
export function movedMachine(one: MovedAway): string {
  return one.machine === null ? "another machine" : apart(one.machine);
}

/** The row's second line. */
export function movedNote(one: MovedAway): string {
  if (one.stage === "turn") return "Its turn here is finishing";
  if (one.stage !== "done") return "Keeping its work here";
  if (one.deleted) return "No longer in the account";
  if (one.offer) return "Newer work to take";
  if (one.kept !== null) return "Later work kept on a branch";
  if (one.laid) return one.laidThere ? "Newer work is here" : `Matches ${movedMachine(one)}`;
  return `Continued on ${movedMachine(one)}`;
}

/** The strip's bold line: where and when it went on. */
export function stripTitle(one: MovedAway): string {
  return `Continued on ${movedMachine(one)} · ${clock(one.at)}`;
}

/** The strip's info tip: how this checkout stands, and the kept branch. */
export function stripTip(one: MovedAway): string {
  const parts: string[] = [];
  if (one.stage === "turn") parts.push("Its turn here finishes first; its result is kept.");
  else if (one.stage !== "done") parts.push("This checkout's work is being kept.");
  else if (one.laid && one.laidThere) parts.push("Newer work is here. No other session used this checkout.");
  else if (one.laid) parts.push(`This checkout matches what ${movedMachine(one)} took.`);
  else if (one.offer) parts.push(one.why ?? "The newer work was not taken by itself.");
  else if (one.why !== null) parts.push(one.why);
  else parts.push("Nothing here was newer than what went there.");
  if (one.kept !== null) parts.push(`Local work is kept on ${one.kept}.`);
  return parts.join(" ");
}

/** What the composer says in place of a field. */
export function movedComposer(one: MovedAway): string {
  if (one.deleted) return "This session is no longer in the account";
  return `This session continues on ${movedMachine(one)}`;
}

/** Takes the newer work into the checkout of the session `token`. The
    overview lists the answer once the core has it; the answer is adopted
    here at once so the strip says it. */
export async function takeNewerWork(token: string): Promise<void> {
  if (movedAway.taking !== null) return;
  movedAway.taking = token;
  delete movedAway.failed[token];
  try {
    const taken = await core().accountTakeNewerWork(token);
    const list = chordAccount.overview.movedAway ?? [];
    chordAccount.overview.movedAway = list.map((one) => (one.token === token ? taken : one));
  } catch (error) {
    movedAway.failed[token] = String(error).replace(/^Error: /, "");
  } finally {
    movedAway.taking = null;
  }
}

/** What starting a session here that its machine deleted may lead to. */
export function anywayDetail(one: MovedAway): string {
  return bothDetail(`still on ${movedMachine(one)}`);
}

/** The same of a session that may be `where`, as "still on" its machine. */
export function bothDetail(where: string): string {
  return `The account cannot tell whether it is ${where}. If it is, it can then run on both machines.`;
}

/** Frees the session `token` here, once the user confirmed that it is not
    on the machine that deleted it. Whether it may start here now. */
export async function startHereAnyway(token: string): Promise<boolean> {
  if (movedAway.starting !== null) return false;
  movedAway.starting = token;
  delete movedAway.failed[token];
  try {
    await core().sessionStartHereAnyway(token);
    broughtBack(token);
    const moving = chordAccount.overview.moving;
    if (moving?.includes(token)) chordAccount.overview.moving = moving.filter((one) => one !== token);
    return true;
  } catch (error) {
    movedAway.failed[token] = String(error).replace(/^Error: /, "");
    return false;
  } finally {
    movedAway.starting = null;
  }
}

/** A local process stopped for a move whose home is still being decided. */
export function movingHere(token: string): boolean {
  return chordAccount.overview.moving?.includes(token) === true;
}

export async function takeBack(token: string): Promise<void> {
  if (movedAway.reclaiming !== null) return;
  movedAway.reclaiming = token;
  delete movedAway.failed[token];
  try {
    await core().sessionTakeBack(token);
    // The overview unlocks the row only once the account confirms its home.
  } catch (error) {
    movedAway.failed[token] = String(error).replace(/^Error: /, "");
  } finally {
    movedAway.reclaiming = null;
  }
}
