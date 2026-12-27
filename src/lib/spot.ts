/** Where a reader is in a conversation, carried from a copy of it to the
    live conversation that takes its place. The two do not share their
    rows' keys, so a row is told by its kind and when it was written. */
import type { Entry } from "$lib/conversation.svelte";

export interface Spot {
  kind: Entry["kind"] | "result";
  /** When the row at the top of the view was written, in milliseconds. */
  at: number | null;
  /** How many rows of the same kind and time come before it. */
  nth: number;
  /** How far below the top of the view the row starts, in pixels. */
  offset: number;
}

const readers = new Map<string, () => Spot | null>();
const kept = new Map<string, Spot>();

/** The copy of the session `token` is on screen, and `read` says where its
    reader is. Answers the way to stop. */
export function readsAt(token: string, read: () => Spot | null): () => void {
  readers.set(token, read);
  return () => {
    if (readers.get(token) === read) readers.delete(token);
  };
}

/** Keeps where the reader of the copy of the session `token` is, for the
    conversation about to take its place. */
export function keepSpot(token: string) {
  const spot = readers.get(token)?.() ?? null;
  if (spot === null) kept.delete(token);
  else kept.set(token, spot);
}

/** The place kept for the session `token`, handed out once. */
export function takeSpot(token: string): Spot | null {
  const spot = kept.get(token) ?? null;
  kept.delete(token);
  return spot;
}
