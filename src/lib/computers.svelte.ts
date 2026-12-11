/**
 * Which computer an action came from.
 *
 * Several Chord apps, each on a computer of its own, may act on one
 * session on a machine. The machine names the computer behind each
 * action; this window says so where it was another one, and nothing
 * where it was this one.
 */

import type { By, ConductAsking, ConductRequest, Present, PtySized } from "$lib/core";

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
  delete conductedThere[id];
}

/** The calls another computer carries out, by id: the calling session's
    token, the tool and its arguments as the agent gave them, and that
    computer's name. The latest few are kept, for the calling agent's
    thread to say where each was carried out. */
const conductedThere = $state<Record<string, { session: string; tool: string; args: string; label: string }>>({});
const CONDUCTED_KEPT = 200;

/** The arguments of a call as the agent gave them, written one way
    whatever their order, less the deadline the tool server adds. */
function argsKey(args: unknown): string {
  const sorted = (value: unknown): unknown =>
    Array.isArray(value)
      ? value.map(sorted)
      : value !== null && typeof value === "object"
        ? Object.fromEntries(
            Object.keys(value)
              .sort()
              .map((key) => [key, sorted((value as Record<string, unknown>)[key])]),
          )
        : value;
  const own: Record<string, unknown> =
    args !== null && typeof args === "object" && !Array.isArray(args) ? { ...(args as Record<string, unknown>) } : {};
  delete own.deadline;
  return JSON.stringify(sorted(own));
}

/** Takes in that another computer carries out a call of a session's. */
export function heardConductedThere(request: ConductRequest) {
  if (request.session === null || request.conductor === undefined) return;
  const label = Object.values(clients.byHost)
    .flat()
    .find((one) => one.client === request.conductor)?.label;
  conductedThere[request.id] = {
    session: request.session,
    tool: request.tool,
    args: argsKey(request.arguments),
    label: label || "another computer",
  };
  const ids = Object.keys(conductedThere);
  for (const old of ids.slice(0, Math.max(0, ids.length - CONDUCTED_KEPT))) delete conductedThere[old];
}

/** Where a call a session made on a conductor's tool was carried out,
    where that was another computer: its name, and whether it waits on
    the user there now. Null for a call carried out here. */
export function conductedElsewhere(
  session: string | null,
  tool: string,
  args: unknown,
): { label: string; waiting: boolean } | null {
  if (session === null) return null;
  const key = argsKey(args);
  const found = Object.entries(conductedThere).findLast(
    ([, one]) => one.session === session && one.tool === tool && one.args === key,
  );
  if (found === undefined) return null;
  return { label: found[1].label, waiting: asksThere[found[0]] !== undefined };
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
