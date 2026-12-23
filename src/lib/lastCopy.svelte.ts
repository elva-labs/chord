/**
 * Whether another machine's session can move here, by one rule for every
 * place that offers it: the line above its composer, the tag beside its
 * name, its row's menu, and the strip of one that went on there.
 */
import type { ElsewhereSession, NoCopy } from "$lib/core";
import { keptNotes } from "$lib/elsewhere.svelte";
import { capsOf } from "$lib/harness.svelte";
import { openOnOf } from "$lib/openable";
import { openOn } from "$lib/openOn.svelte";

export const lastCopy = $state({
  /** Why a session's copy could not be read, by token, and the head of the
      copy that is said of: a newer one is another. */
  unread: {} as Record<string, { head: string; why: NoCopy }>,
});

/** The reasons that stand until the account holds another copy. A move
    would read the same copy and stop on the same. */
const LOST: NoCopy[] = ["notSynced", "removed", "damaged", "newer"];

/** Whether `one` can move here. A machine that can be opened sends its
    latest first. Otherwise the move goes on from the account's copy, so
    not where that is known to be missing or not to read here. A session
    whose agent carries no conversation starts here from its notes. */
export function canMoveHere(one: ElsewhereSession): boolean {
  if (openOnOf(one)?.kind === "open" && openOn.failed[one.token] === undefined) return true;
  const copy = one.copy ?? null;
  if (copy === null) return one.harness !== null && !capsOf(one.harness).carries && keptNotes(one.notes);
  const unread = lastCopy.unread[one.token];
  return unread?.head !== copy.head || !LOST.includes(unread.why);
}

/** Test seam. */
export function resetLastCopy() {
  lastCopy.unread = {};
}
