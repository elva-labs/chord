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
 * rename the account did not take. A rename still on its way when another
 * machine's field opens ends on its own row: a name the account did not
 * take is said under that machine's name, until a later rename of it is
 * taken. A field whose row leaves the list closes and sends nothing.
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
  /** A rename from the open field is on its way. */
  saving: false,
  /** Why a rename sent from a field since put away was not taken, by the
      machine's device id, "" for this machine, said on its row until its
      field opens again. */
  failed: {} as Record<string, string>,
});

function keyOf(device: string | null): string {
  return device ?? "";
}

/** Why the last rename of the machine, this one where `device` is null,
    was not taken, where it was sent from a field since put away. */
export function failedOn(device: string | null): string | null {
  return renaming.failed[keyOf(device)] ?? null;
}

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
    it was does not close another field or take its focus. */
let generation = 0;
/** Counts the times the page opened, so a rename that ends after it closed
    leaves nothing behind for the next time. */
let page = 0;
/** Counts the renames sent, so one that ends after a later rename of the
    same machine says nothing on its row. */
let sent = 0;
/** The last rename sent of each machine, by its key. */
const lastSent: Record<string, number> = {};

/** Opens the field with the machine's name in it: this machine's where
    `device` is null, else the other machine's, `name`. */
export function startRename(device: string | null = null, name = "") {
  generation += 1;
  renaming.device = device;
  renaming.was = device === null ? thisMachineName() : name;
  renaming.draft = renaming.was;
  renaming.error = null;
  renaming.saving = false;
  delete renaming.failed[keyOf(device)];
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
  page += 1;
  renaming.open = false;
  renaming.device = null;
  renaming.error = null;
  renaming.draft = "";
  renaming.saving = false;
  renaming.failed = {};
}

/** Closes the field without sending where its row is no longer listed:
    `listed` holds the device ids of the machines listed, and `here`
    whether this machine's row is drawn. */
export function closeUnlisted(listed: readonly string[], here: boolean) {
  if (!renaming.open || renaming.saving) return;
  const device = renaming.device;
  if (device === null ? here : listed.includes(device)) return;
  cancelRename();
}

/** The field losing focus, as by a click away: keeps the name typed, as
    Return does, unless it is empty or the one held, which leaves the name
    as it was. Where it lost the focus because its row went away, as a
    machine's does while the relay is not connected, it closes and sends
    nothing. */
export async function leaveRename(kind: string, rowGone = false): Promise<void> {
  if (!renaming.open || renaming.saving) return;
  const name = renaming.draft.trim();
  if (rowGone || name === "" || name === renaming.was) {
    cancelRename();
    return;
  }
  await keepRename(kind);
}

/** Keeps the name typed: refused here with the reason under the field, or
    sent, the field closing once the account has it and the window names
    the machine by it. A name the same as the one the field opened with
    closes the field without sending. Answers whether this field closed: a
    rename that ends after another field opened leaves that one as it is,
    and says a name not taken on its own machine's row. */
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
  const myPage = page;
  const device = renaming.device;
  const mySend = ++sent;
  lastSent[keyOf(device)] = mySend;
  renaming.saving = true;
  renaming.error = null;
  try {
    const machines =
      device === null ? await core().accountMachineRename(name) : await core().accountMachineRename(name, device);
    // The account took the name and its machines were not read after:
    // the machine is named by it here until they are.
    chordAccount.machines =
      machines ??
      chordAccount.machines?.map((machine) =>
        (device === null ? machine.current : machine.id === device) ? { ...machine, label: name } : machine,
      ) ??
      null;
  } catch (error) {
    const said = (error instanceof Error ? error.message : String(error)).trim().replace(/\.$/, "");
    const why = `The name didn't change: ${said === "" ? "try again" : said}.`;
    if (mine !== generation) {
      if (myPage === page && lastSent[keyOf(device)] === mySend) renaming.failed[keyOf(device)] = why;
      return false;
    }
    renaming.saving = false;
    renaming.error = why;
    return false;
  }
  if (lastSent[keyOf(device)] === mySend) delete renaming.failed[keyOf(device)];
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
  if (mine !== generation) return false;
  renaming.saving = false;
  renaming.open = false;
  return true;
}
