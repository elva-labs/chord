/**
 * Projects on other machines, and the dialog that reaches them.
 *
 * A project's path says where it is: `chord://<machine id>/path` is on one
 * of the account's machines, reached through the relay. The core routes
 * everything by it. A host is what comes before the path.
 *
 * The dialog opens an existing folder on another machine or makes a new
 * one here or there. Paths in the form keep their machine throughout.
 */

import { core, type RemoteDirs } from "$lib/core";
import { lookAgain, readRelay, relayName } from "$lib/relay.svelte";
import { ensureSessionStore } from "$lib/sessionStore";
import { CHORD, SSH, folderAbove, hostOf, isFromSsh } from "$lib/remotePath";
import { sortProjects } from "$lib/projects.svelte";
import { openPath, workspace } from "$lib/workspace.svelte";

export { asSeenFrom, besideProject, CHORD, hostOf, isFromSsh, isRemote, parentOf, pathOn } from "$lib/remotePath";

export type Step = "pick" | "browse" | "place";
export const choices = [
  { id: "open", label: "Open a folder", local: false },
  { id: "new", label: "New project", local: true },
] as const;
export type Choice = (typeof choices)[number]["id"];

export const remote = $state({
  open: false,
  step: "pick" as Step,
  /** The host the connection is open to, once it is. */
  target: null as string | null,
  listing: null as RemoteDirs | null,
  choice: "open" as Choice,
  device: "",
  version: "",
  canCreate: false,
  place: "",
  name: "",
  taken: null as string | null,
  busy: false,
  error: null as string | null,
});

/** The machine's name as the window shows it: one of the account's from
    the device list, and one kept from ssh by the name ssh knew it by. */
export function machineName(host: string): string {
  if (isFromSsh(host)) return host.slice(host.indexOf("@") === -1 ? SSH.length : host.indexOf("@") + 1);
  return relayName(host.slice(CHORD.length)) ?? "another machine";
}

// Answers to a closed dialog must not change the next one.
let generation = 0;

function reset() {
  generation++;
  remote.step = "pick";
  remote.choice = "open";
  remote.target = null;
  remote.device = "";
  remote.version = "";
  remote.canCreate = false;
  remote.listing = null;
  remote.place = "";
  remote.name = "";
  remote.taken = null;
  remote.busy = false;
  remote.error = null;
}

export function openRemote() {
  reset();
  remote.open = true;
  void lookAgain();
  void readRelay();
}

/** The most recently used project on this machine, beside its siblings.
    The home path is empty here and qualified on another machine. */
function startingPlace(host: string | null, home: string): string {
  const paths = workspace.open.map(({ path }) => path).filter((path) => hostOf(path) === host);
  const latest = sortProjects(paths, "used")[0];
  return latest ? folderAbove(latest) ?? home : home;
}

export function openNewProject() {
  reset();
  remote.step = "browse";
  remote.choice = "new";
  remote.canCreate = true;
  remote.place = startingPlace(null, "");
  remote.open = true;
}

async function request<T>(work: () => Promise<T>, accept: (result: T) => void | Promise<void>) {
  if (remote.busy) return;
  const current = generation;
  remote.busy = true;
  remote.error = null;
  try {
    const result = await work();
    if (generation !== current) return;
    // The first row must be enabled when the new listing takes focus.
    remote.busy = false;
    await accept(result);
  } catch (error) {
    if (generation !== current) return;
    remote.busy = false;
    remote.error = String(error).replace(/^Error: /, "");
    if (remote.target && remote.choice === "new" && remote.error.startsWith("no such method")) {
      remote.canCreate = false;
      remote.error = null;
    }
  }
}

export function openMachine(device: string) {
  return request(async () => {
    const opened = await core().relayOpen(device);
    void ensureSessionStore(`${opened.host}/`);
    void readRelay();
    const listing = await core().remoteDirs(opened.host, "");
    return { opened, listing };
  }, ({ opened, listing }) => {
    remote.target = opened.host;
    remote.device = device;
    remote.version = opened.version;
    remote.canCreate = opened.canCreateProject;
    remote.listing = listing;
    remote.place = startingPlace(opened.host, listing.path);
    remote.step = "browse";
  });
}

export function closeRemote() {
  generation++;
  remote.busy = false;
  remote.open = false;
}

export function switchChoice(choice: Choice) {
  if (remote.busy) return;
  remote.choice = choice;
  remote.error = null;
  remote.taken = null;
}

export function editName(name: string) {
  remote.name = name;
  remote.taken = null;
  remote.error = null;
}

export function browse(path: string) {
  const host = remote.target;
  if (host === null) return;
  return request(() => core().remoteDirs(host, path), (listing) => {
    remote.listing = listing;
  });
}

export function changePlace() {
  const host = remote.target;
  if (host === null) {
    return request(() => core().pickProject(remote.place), (place) => {
      if (place !== null) usePlace(place);
    });
  }
  const place = remote.place;
  const current = generation;
  return request(async () => {
    try {
      return { listing: await core().remoteDirs(host, place), error: null };
    } catch (error) {
      if (current !== generation || !place) throw error;
      const listing = await core().remoteDirs(host, "");
      return { listing, error: "Can't open that folder. It may have moved or been deleted. Showing the home folder." };
    }
  }, ({ listing, error }) => {
    remote.error = error;
    remote.listing = listing;
    remote.step = "place";
  });
}

export function usePlace(path?: string) {
  if (path !== undefined) {
    remote.place = path;
    remote.taken = null;
  }
  remote.error = null;
  remote.step = "browse";
}

export function createProject() {
  const name = remote.name.trim();
  if (remote.busy || !remote.canCreate || !name || remote.taken !== null) return;
  remote.name = name;
  return request(() => core().createProject(remote.place, name), async ({ path, taken }) => {
    if (taken) remote.taken = path;
    else await choose(path);
  });
}

export async function choose(path: string) {
  closeRemote();
  await openPath(path);
}

export function resetRemote() {
  reset();
  remote.open = false;
}
