/**
 * Which computer an action came from.
 *
 * Several Chord apps, each on a computer of its own, may act on one
 * session on a machine. The machine names the computer behind each
 * action; this window says so where it was another one, and nothing
 * where it was this one.
 */

import type { By, Present } from "$lib/core";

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
