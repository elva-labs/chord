/**
 * Projects on other machines, and the dialog that reaches them.
 *
 * A project's path says where it is: `ssh://user@host/path` is on a
 * machine reached over ssh, and `chord://<machine id>/path` on one of the
 * account's machines, reached through the relay. The core routes
 * everything by it. A host is what comes before the path: `user@host` for
 * ssh, and the whole `chord://<machine id>` for the relay.
 *
 * The dialog lists the account's machines that the relay reaches, and
 * below them the two ssh ways in: a token pasted from `chord-remote
 * connect` run on the machine, or the name of a host the user's own ssh
 * setup already reaches. Whichever way, the machine's folders are then
 * browsed and one is opened like any other.
 */

import { core, type RemoteDirs, type RemoteHosts } from "$lib/core";
import { lookAgain, readRelay, relayName } from "$lib/relay.svelte";
import { ensureSessionStore } from "$lib/sessionStore";
import { CHORD, SCHEME, isRelayHost, rootOf } from "$lib/remotePath";
import { openPath } from "$lib/workspace.svelte";

export { CHORD, SCHEME, hostOf, isRelayHost, isRemote, parentOf, pathOn, rootOf } from "$lib/remotePath";

export type Step = "connect" | "browse";

export const remote = $state({
  open: false,
  step: "connect" as Step,
  hosts: { configured: [], saved: [] } as RemoteHosts,
  /** What the machine printed, pasted. */
  token: "",
  /** A host the user's own ssh reaches, `name` or `user@name`. */
  host: "",
  /** The target the connection is open to, once it is. */
  target: null as string | null,
  listing: null as RemoteDirs | null,
  busy: false,
  error: null as string | null,
});

/** The machine's name as the window shows it: for one of the account's
    machines, its name from the device list; for an ssh host, the host
    without the user. */
export function machineName(host: string): string {
  if (isRelayHost(host)) return relayName(host.slice(CHORD.length)) ?? "another machine";
  return host.slice(host.indexOf("@") + 1);
}

/** What a project's row shows for the machine it is on: the name for one
    of the account's machines, the `user@host` for an ssh one. */
export function hostLabel(host: string): string {
  return isRelayHost(host) ? machineName(host) : host;
}

/** Whether pasted text has the shape of a token, so the field can say so
    before anything is sent. */
export function looksLikeToken(text: string): boolean {
  return /^awb1\.[A-Za-z0-9_-]+$/.test(text.trim());
}

function reset() {
  remote.step = "connect";
  remote.token = "";
  remote.target = null;
  remote.listing = null;
  remote.busy = false;
  remote.error = null;
}

export async function openRemote() {
  reset();
  remote.open = true;
  void lookAgain();
  void readRelay();
  try {
    remote.hosts = await core().remoteHosts();
  } catch {
    // Nothing to suggest is not an error; the field takes any name.
  }
}

/** One of the account's machines, by its device: opened through the
    relay, then its folders. */
export async function openMachine(device: string) {
  remote.busy = true;
  remote.error = null;
  try {
    const opened = await core().relayOpen(device);
    remote.target = opened.host;
    void ensureSessionStore(`${rootOf(opened.host)}/`);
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
  remote.token = "";
}

/** The token, pasted: the machine's key, address and user come with it. */
export async function pair() {
  const token = remote.token.trim();
  if (token === "") {
    remote.error = "Paste what the machine printed.";
    return;
  }
  if (!looksLikeToken(token)) {
    remote.error = "That is not a token from chord-remote connect.";
    return;
  }
  remote.busy = true;
  remote.error = null;
  try {
    const opened = await core().remotePair(token);
    remote.token = "";
    remote.target = opened.host;
    void ensureSessionStore(`${SCHEME}${opened.host}/`);
    await browse("");
  } catch (error) {
    remote.error = String(error);
  } finally {
    remote.busy = false;
  }
}

/** A host the user's own ssh reaches, by name. */
export async function connect() {
  const target = remote.host.trim();
  if (target === "") {
    remote.error = "Say which host.";
    return;
  }
  remote.busy = true;
  remote.error = null;
  try {
    await core().remoteConnect(target);
    remote.target = target;
    void ensureSessionStore(`${SCHEME}${target}/`);
    await browse("");
  } catch (error) {
    remote.error = String(error);
    // A paired machine is reached at the address its token carried, and
    // addresses move. A new token from it brings the new one.
    if (remote.hosts.saved.some((saved) => saved.target === target)) {
      remote.error +=
        " If the machine's address has changed, run chord-remote connect there again and paste the new token.";
    }
  } finally {
    remote.busy = false;
  }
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
  remote.host = "";
  remote.hosts = { configured: [], saved: [] };
}
