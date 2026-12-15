/**
 * Projects on other machines, and the dialog that reaches them.
 *
 * A project's path says where it is: `chord://<machine id>/path` is on one
 * of the account's machines, reached through the relay. The core routes
 * everything by it. A host is what comes before the path.
 *
 * The dialog lists the account's machines that the relay reaches. One is
 * picked, its folders are browsed, and one is opened like any other.
 */

import { core, type RemoteDirs } from "$lib/core";
import { lookAgain, readRelay, relayName } from "$lib/relay.svelte";
import { ensureSessionStore } from "$lib/sessionStore";
import { CHORD, SSH, isFromSsh } from "$lib/remotePath";
import { openPath } from "$lib/workspace.svelte";

export { asSeenFrom, besideProject, CHORD, hostOf, isFromSsh, isRemote, parentOf, pathOn } from "$lib/remotePath";

export type Step = "pick" | "browse";

export const remote = $state({
  open: false,
  step: "pick" as Step,
  /** The host the connection is open to, once it is. */
  target: null as string | null,
  listing: null as RemoteDirs | null,
  busy: false,
  error: null as string | null,
});

/** The machine's name as the window shows it: one of the account's from
    the device list, and one kept from ssh by the name ssh knew it by. */
export function machineName(host: string): string {
  if (isFromSsh(host)) return host.slice(host.indexOf("@") === -1 ? SSH.length : host.indexOf("@") + 1);
  return relayName(host.slice(CHORD.length)) ?? "another machine";
}

function reset() {
  remote.step = "pick";
  remote.target = null;
  remote.listing = null;
  remote.busy = false;
  remote.error = null;
}

export function openRemote() {
  reset();
  remote.open = true;
  void lookAgain();
  void readRelay();
}

/** One of the account's machines, by its device: opened through the
    relay, then its folders. */
export async function openMachine(device: string) {
  remote.busy = true;
  remote.error = null;
  try {
    const opened = await core().relayOpen(device);
    remote.target = opened.host;
    void ensureSessionStore(`${opened.host}/`);
    void readRelay();
    await browse("");
  } catch (error) {
    remote.error = String(error);
  } finally {
    remote.busy = false;
  }
}

export function closeRemote() {
  remote.open = false;
}

/** Lists a directory on the machine; "" is its home. */
export async function browse(path: string) {
  if (remote.target === null) return;
  remote.busy = true;
  remote.error = null;
  try {
    remote.listing = await core().remoteDirs(remote.target, path);
    remote.step = "browse";
  } catch (error) {
    remote.error = String(error);
  } finally {
    remote.busy = false;
  }
}

/** Opens a folder on the machine as a project, like any other. */
export async function choose(path: string) {
  closeRemote();
  await openPath(path);
}

/** Test seam. */
export function resetRemote() {
  reset();
  remote.open = false;
}
