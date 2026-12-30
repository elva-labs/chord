import type { AnswerShown } from "$lib/chordAccount.svelte";
import type { AccountOverview, AccountPhone } from "$lib/core";

/**
 * Adding a machine or a phone on Your machines: a row each for a computer,
 * a server and a phone, which opens to its steps, and in which the
 * question that ends them is asked.
 *
 * The account says of a machine that asks which platform it is on, never
 * whether it is a server, so the row it asks in is chosen here, once: a
 * question does not move while it stands.
 */

export type AddKind = "computer" | "server" | "phone";
export const ADD_KINDS: AddKind[] = ["computer", "server", "phone"];

export const adding = $state({
  /** The rows are open under the row that adds one more. */
  shown: false,
  /** The row whose steps are open. */
  open: null as AddKind | null,
  /** The rows closed by hand while a question stands in them. */
  folded: [] as AddKind[],
  /** The row each machine asked in, by pairing. */
  as: {} as Record<string, AddKind>,
});

/** The row a machine that starts to ask is asked about in: the steps open
    are most likely the ones it followed, and Chord on a machine without a
    window is only there for Linux and macOS. */
export function rowFor(platform: string, open: AddKind | null, serversOff: boolean): AddKind {
  if (serversOff || platform === "windows") return "computer";
  if (open === "computer" || open === "server") return open;
  return platform === "linux" ? "server" : "computer";
}

/** The phone while it asks or is let in, which its row shows. */
export function phoneAsking(phone: AccountPhone | null | undefined): boolean {
  return phone?.status === "request" || phone?.status === "adding";
}

/** Whether an answer stands in the row its machine asked in: one still
    being let in does, and how one ended stands above the rows. */
export function answerInRow(answer: AnswerShown): boolean {
  return answer.state === "waiting" && adding.as[answer.pairing] !== undefined;
}

/** The rows with a question, or a machine being let in. */
export function rowsAsking(overview: AccountOverview): Set<AddKind> {
  const asking = new Set<AddKind>();
  for (const request of overview.requests) asking.add(adding.as[request.pairing] ?? "computer");
  for (const answer of overview.answers) if (answerInRow(answer)) asking.add(adding.as[answer.pairing]);
  if (phoneAsking(overview.phone)) asking.add("phone");
  return asking;
}

/** Gives each new question its row, whose steps are open again if the
    machine is turned away, and forgets those no longer told. */
export function seat(overview: AccountOverview, serversOff: boolean) {
  const told = new Set([...overview.requests, ...overview.answers].map((one) => one.pairing));
  for (const pairing of Object.keys(adding.as)) if (!told.has(pairing)) delete adding.as[pairing];
  for (const request of overview.requests) {
    adding.as[request.pairing] ??= rowFor(request.platform, adding.open, serversOff);
    adding.open ??= adding.as[request.pairing];
  }
  if (phoneAsking(overview.phone)) adding.open ??= "phone";
  const asking = rowsAsking(overview);
  if (adding.folded.some((kind) => !asking.has(kind))) adding.folded = adding.folded.filter((kind) => asking.has(kind));
}

/** Closes the rows, once something was added. */
export function closeAdding() {
  adding.shown = false;
  adding.open = null;
}

export function resetAdding() {
  closeAdding();
  adding.folded = [];
  adding.as = {};
}
