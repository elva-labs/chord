import { core } from "$lib/core";
import { adoptOverview, chordAccount, thisMachineName } from "$lib/chordAccount.svelte";
import { readRelay } from "$lib/relay.svelte";

/**
 * Renaming a machine of the account, this one or another, from its row in
 * Settings › Machines.
 *
 * The name is the machine's name in the Chord account, the one every
 * machine signed in to the account shows for it. Rename opens a field with
 * the whole name chosen; Return keeps what is typed, as does a click away
 * unless the field is empty or unchanged, and Escape leaves the name as it
 * was. One field is open at a time. A name is refused here before anything
 * is sent where it is empty, longer than the account holds or has a line
 * break or tab in it, and the reason shows under the field, as does a
 * rename the account did not take.
 */

/** The most a name holds, in bytes of UTF-8, as the account's labels do. */
export const NAME_BYTES = 63;

export const renaming = $state({
  /** The field is open. */
  open: false,
  /** The device id of the machine being renamed, null for this one. */
  device: null as string | null,
  /** The name the field opened with. */
  was: "",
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

/** Opens the field with the machine's name in it: this machine's where
    `device` is null, else the other machine's, `name`. */
export function startRename(device: string | null = null, name = "") {
  generation += 1;
  renaming.device = device;
  renaming.was = device === null ? thisMachineName() : name;
  renaming.draft = renaming.was;
  renaming.error = null;
  renaming.open = true;
}

/** Whether the field is open on this machine's row, where `device` is
    null, or on the other machine's. */
export function renamingOn(device: string | null): boolean {
  return renaming.open && renaming.device === device;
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
  renaming.device = null;
  renaming.error = null;
  renaming.draft = "";
}

/** The field losing focus, as by a click away: keeps the name typed, as
    Return does, unless it is empty or the one held, which leaves the name
    as it was. */
export async function leaveRename(kind: string): Promise<void> {
  if (!renaming.open || renaming.saving) return;
  const name = renaming.draft.trim();
  if (name === "" || name === renaming.was) {
    cancelRename();
    return;
  }
  await keepRename(kind);
}

/** Keeps the name typed: refused here with the reason under the field, or
    sent, the field closing once the account has it and the window names
    the machine by it. A name the same as the one the field opened with
    closes the field without sending. Answers whether the field closed. */
export async function keepRename(kind: string): Promise<boolean> {
  if (renaming.saving) return false;
  const name = renaming.draft.trim();
  const refused = nameRefused(name, kind);
  if (refused !== null) {
    renaming.error = refused;
    return false;
  }
  if (name === renaming.was) {
    cancelRename();
    return true;
  }
  const mine = generation;
  const device = renaming.device;
  renaming.saving = true;
  renaming.error = null;
  try {
    chordAccount.machines =
      device === null ? await core().accountMachineRename(name) : await core().accountMachineRename(name, device);
  } catch (error) {
    renaming.saving = false;
    if (mine !== generation) return false;
    const said = (error instanceof Error ? error.message : String(error)).trim().replace(/\.$/, "");
    renaming.error = `The name didn't change: ${said === "" ? "try again" : said}.`;
    return false;
  }
  // The field closes once the window names the machine by the new name,
  // so the old one never shows in between. Where the overview or the
  // machines are not read now, the next change the core tells has them.
  if (device === null) {
    try {
      adoptOverview(await core().accountOverview());
    } catch {
      // Told next.
    }
  }
  await readRelay();
  renaming.saving = false;
  if (mine === generation) renaming.open = false;
  return true;
}
