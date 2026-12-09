/**
 * Which computer an action came from.
 *
 * Several Chord apps, each on a computer of its own, may act on one
 * session on a machine. The machine names the computer behind each
 * action; this window says so where it was another one, and nothing
 * where it was this one.
 */

import type { By, ConductAsking, Present, PtySized } from "$lib/core";

export const clients = $state({
  /** This app as the machines know it, once the app said. */
  me: null as By | null,
  /** The computers connected to each machine, this one among them, by
      host. */
  byHost: {} as Record<string, Present[]>,
});

/** Whether `by` names this computer, or nobody: an action of this window's
    own, or of a desktop's own core, which names no client. */
export function here(by: By | null | undefined): boolean {
  if (by === null || by === undefined || by.client === "") return true;
  return clients.me !== null && by.client === clients.me.client;
}

/** The name of the computer an action came from, where it was another
    computer than this one; null for an action of this one. */
export function elsewhere(by: By | null | undefined): string | null {
  if (here(by)) return null;
  return (by as By).label === "" ? "another computer" : (by as By).label;
}

/** The other computers connected to a machine, oldest first. */
export function othersOn(host: string): Present[] {
  return (clients.byHost[host] ?? []).filter((present) => !here(present));
}

/** "studio", "studio and lab", "studio, lab and box": the other computers
    on a machine, as a sentence names them, or null where there are none. */
export function othersNamed(host: string): string | null {
  const names = othersOn(host).map((present) => present.label || "another computer");
  if (names.length === 0) return null;
  if (names.length === 1) return names[0];
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** The computer a refusal of another computer's doing names: the one
    other computer on the machine, or "another computer" where there are
    several or none is known. */
export function theOtherOn(host: string | null): string {
  const others = host === null ? [] : othersOn(host);
  return others.length === 1 && others[0].label !== "" ? others[0].label : "another computer";
}

/** Whether this window carries out an agent's call: one that names no
    conductor, as a computer's own core never does, or names this app. */
export function conductsHere(request: { conductor?: string }): boolean {
  return request.conductor === undefined || clients.me === null || request.conductor === clients.me.client;
}

/** The calls another computer carries out that wait on the user there,
    by id: the calling session's token and that computer's name. */
const asksThere = $state<Record<string, { session: string; label: string }>>({});

/** Takes in that another computer's call put a question to the user, or
    has it answered. */
export function heardAsking(news: ConductAsking) {
  if (!news.asking || news.session === null || here({ client: news.conductor, label: "" })) {
    delete asksThere[news.id];
    return;
  }
  const label = (clients.byHost[news.host] ?? []).find((one) => one.client === news.conductor)?.label;
  asksThere[news.id] = { session: news.session, label: label || "another computer" };
}

/** A call that is over, or that this window carries out now. */
export function callSettled(id: string) {
  delete asksThere[id];
}

/** The computer a session waits on the user on, by its token, where it
    is another one than this: null where it waits on nobody elsewhere. */
export function waitsThere(token: string): string | null {
  return Object.values(asksThere).find((one) => one.session === token)?.label ?? null;
}

/** The size each terminal on a machine runs at and whose window it is
    sized for, by pty id, as the machine last said. */
const ptySizes = $state<Record<string, PtySized>>({});

/** Takes in the size a terminal on a machine runs at. */
export function heardSized(sized: PtySized) {
  ptySizes[sized.id] = sized;
}

/** The size a terminal runs at where it is sized for another computer's
    window, with that computer's name; null where it is sized for this
    one, or nothing was said. */
export function sizedElsewhere(id: string | null): { cols: number; rows: number; label: string } | null {
  const sized = id === null ? undefined : ptySizes[id];
  if (sized === undefined) return null;
  const label = elsewhere(sized.by);
  return label === null ? null : { cols: sized.cols, rows: sized.rows, label };
}

/** Test seam: forgets every size heard. */
export function resetSizes() {
  for (const id of Object.keys(ptySizes)) delete ptySizes[id];
}
