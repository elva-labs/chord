import { core } from "$lib/core";
import { adoptOverview, chordAccount, thisMachineName } from "$lib/chordAccount.svelte";

/**
 * Renaming this machine, from its row in Settings › Machines.
 *
 * The name is this machine's name in the Chord account, the one every
 * machine signed in to the account shows for it. Rename opens a field with
 * the whole name chosen; Return keeps what is typed, as does a click away
 * unless the field is empty or unchanged, and Escape leaves the name as it
 * was. A name is refused here before anything is sent where it is
 * empty, longer than the account holds or has a line break or tab in it,
 * and the reason shows under the field, as does a rename the account did
 * not take. Only this machine is renamed from here: the account takes a
 * new name from a machine for itself alone.
 */

/** The most a name holds, in bytes of UTF-8, as the account's labels do. */
export const NAME_BYTES = 63;

export const renaming = $state({
  /** The field is open. */
  open: false,
  /** What the field holds. */
  draft: "",
  /** Why the last try was refused, shown under the field. */
  error: null as string | null,
  /** A rename is on its way. */
  saving: false,
});

/** Why a name is refused, worded for under the field, or null where it is
    taken. `kind` names this machine, as "Mac". */
export function nameRefused(name: string, kind: string): string | null {
  const trimmed = name.trim();
  if (trimmed === "") return `Give this ${kind} a name.`;
  if (new TextEncoder().encode(trimmed).length > NAME_BYTES) return "That name is too long. Make it shorter.";
  if (/\p{Cc}/u.test(trimmed)) return "A name can't hold line breaks or tabs.";
  return null;
}

/** Counts the times the field was put away, so a rename that ends after
    it was does not open it again or leave its reason behind. */
let generation = 0;

/** Opens the field with this machine's name in it. */
export function startRename() {
  generation += 1;
  renaming.draft = thisMachineName();
  renaming.error = null;
  renaming.open = true;
}

/** Closes the field and leaves the name as it was. */
export function cancelRename() {
  if (renaming.saving) return;
  renaming.open = false;
  renaming.error = null;
}

/** Puts the field away as the page opens: one left open, or with a reason
    from a rename that ended after the page closed, starts closed. */
export function resetRename() {
  generation += 1;
  renaming.open = false;
  renaming.error = null;
  renaming.draft = "";
}

/** The field losing focus, as by a click away: keeps the name typed, as
    Return does, unless it is empty or the one held, which leaves the name
    as it was. */
export async function leaveRename(kind: string): Promise<void> {
  if (!renaming.open || renaming.saving) return;
  const name = renaming.draft.trim();
  if (name === "" || name === thisMachineName()) {
    cancelRename();
    return;
  }
  await keepRename(kind);
}

/** Keeps the name typed: refused here with the reason under the field, or
    sent, the field closing once the account has it and the window names
    this machine by it. A name the same as the one held closes the field
    without sending. Answers whether the field closed. */
export async function keepRename(kind: string): Promise<boolean> {
  if (renaming.saving) return false;
  const name = renaming.draft.trim();
  const refused = nameRefused(name, kind);
  if (refused !== null) {
    renaming.error = refused;
    return false;
  }
  if (name === thisMachineName()) {
    cancelRename();
    return true;
  }
  const mine = generation;
  renaming.saving = true;
  renaming.error = null;
  try {
    chordAccount.machines = await core().accountMachineRename(name);
  } catch (error) {
    renaming.saving = false;
    if (mine !== generation) return false;
    const said = (error instanceof Error ? error.message : String(error)).trim().replace(/\.$/, "");
    renaming.error = `The name didn't change: ${said === "" ? "try again" : said}.`;
    return false;
  }
  // The field closes once the window names this machine by the new name,
  // so the old one never shows in between. Where the overview is not read
  // now, the next one the core tells has it.
  try {
    adoptOverview(await core().accountOverview());
  } catch {
    // Told next.
  }
  renaming.saving = false;
  if (mine === generation) renaming.open = false;
  return true;
}
