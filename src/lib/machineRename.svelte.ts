import { core } from "$lib/core";
import { adoptOverview, chordAccount, thisMachineName } from "$lib/chordAccount.svelte";

/**
 * Renaming this machine, from its row in Settings › Machines.
 *
 * The name is this machine's name in the Chord account, the one every
 * machine signed in to the account shows for it. Rename opens a field with
 * the name in it; Return keeps what is typed and Escape leaves the name as
 * it was. A name is refused here before anything is sent where it is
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

/** Opens the field with this machine's name in it. */
export function startRename() {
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

/** Keeps the name typed: refused here with the reason under the field, or
    sent, the field closing once the account has it. A name the same as the
    one held closes the field without sending. Answers whether the field
    closed. */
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
  renaming.saving = true;
  renaming.error = null;
  try {
    chordAccount.machines = await core().accountMachineRename(name);
    renaming.open = false;
  } catch (error) {
    const said = (error instanceof Error ? error.message : String(error)).trim().replace(/\.$/, "");
    renaming.error = `The name didn't change: ${said === "" ? "try again" : said}.`;
    return false;
  } finally {
    renaming.saving = false;
  }
  // The new name is everywhere in the window at once: the overview names
  // this machine by it. Were it not read now, the next one told has it.
  try {
    adoptOverview(await core().accountOverview());
  } catch {
    // The overview the core tells next names it.
  }
  return true;
}
