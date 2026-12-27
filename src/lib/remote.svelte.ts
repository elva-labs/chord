/**
 * Projects on other machines, and the dialog that reaches them.
 *
 * A project's path says where it is: `chord://<machine id>/path` is on one
 * of the account's machines, reached through the relay. The core routes
 * everything by it. A host is what comes before the path.
 *
 * The dialog opens a folder on another machine, creates a project or
 * clones a repository here or there. Paths in the form keep their machine throughout.
 */

import {
  core, type Core, type MachineList, type CloneAddress, type CloneCandidate, type CloneCheck,
  type CloneTarget, type CloneJob, type ProjectIdentity, type RemoteDirs,
} from "$lib/core";
import { lookAgain, readRelay, relayMachine, relayName } from "$lib/relay.svelte";
import { ensureSessionStore } from "$lib/sessionStore";
import { CHORD, SSH, folderAbove, hostOf, isFromSsh, pathOn } from "$lib/remotePath";
import { clones, diagnostic, dismissClone, refreshClones, startClone, retryTransport } from "$lib/cloneJobs.svelte";
import { machineLists } from "$lib/machineLists.svelte";
import { hostFor } from "$lib/machineGroups";
import { lastSegment } from "$lib/paths";
import { lastUsed, sortProjects } from "$lib/projects.svelte";
import { activate, openPath, workspace } from "$lib/workspace.svelte";

export { asSeenFrom, besideProject, CHORD, hostOf, isFromSsh, isRemote, parentOf, pathOn } from "$lib/remotePath";

export type Step = "pick" | "browse" | "place";
export const choices = [
  { id: "open", label: "Open a folder", local: false },
  { id: "new", label: "New project", local: true },
  { id: "clone", label: "Clone a repository", local: true },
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
  resetClone();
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
  resumeClone();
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
    void refreshClones(opened.host);
    remote.target = opened.host;
    remote.device = device;
    remote.version = opened.version;
    remote.canCreate = opened.canCreateProject;
    remote.listing = listing;
    remote.place = startingPlace(opened.host, listing.path);
    remote.step = "browse";
    resumeClone();
  });
}

export function closeRemote() {
  resetClone();
  generation++;
  remote.busy = false;
  remote.open = false;
}

export function switchChoice(choice: Choice) {
  if (remote.busy) return;
  if (remote.choice === choice) return;
  resetClone();
  remote.choice = choice;
  if (choice === "clone") void loadClone();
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
    const changed = remote.place !== path;
    remote.place = path;
    if (changed && remote.choice === "clone" && clone.pick) void checkClone();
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
  if (pendingProject) {
    pendingProject(path);
    closeRemote();
    return;
  }
  const completed = clone.openFailed === path && clone.jobId;
  closeRemote();
  if (await openPath(path) && completed) dismissClone(completed);
}

export function resetRemote() {
  reset();
  remote.open = false;
}

type Picked = { name: string; address: CloneAddress; source: string | ProjectIdentity };
type PublicKey = Awaited<ReturnType<Core["clonePublicKey"]>>;

function initialClone() {
  return {
    loading: true, invalid: false, supported: true, query: "", known: [] as CloneCandidate[],
    parsed: null as CloneAddress | null, parsing: false, pick: null as Picked | null,
    name: "", checking: false, answer: null as CloneCheck | null,
    target: null as CloneTarget | null, edited: false, why: false,
    setup: false, key: undefined as PublicKey | undefined, waiting: false,
    error: "", targetError: "", destination: "", openFailed: "", jobId: "", retry: "",
  };
}
export const clone = $state(initialClone());
let attempt = 0;
let targetRequest = 0;
let parsing: Promise<void> | undefined;

let pendingProject: ((path: string | null, cloned?: string) => void) | undefined;

export function finishCloneInDialog(machine: MachineList | undefined, parent: string, pick: Picked,
  answer: CloneCheck, target: CloneTarget, signal: AbortSignal, onCloned?: (path: string) => void) {
  if (remote.open) throw new Error("Finish the open project dialog first.");
  reset();
  Object.assign(remote, { open: true, step: "browse", choice: "clone", target: hostOf(parent),
    device: machine?.device ?? "", place: parent, canCreate: true });
  Object.assign(clone, { loading: false, name: pick.name, pick, answer, target });
  return new Promise<string | null>(resolve => {
    const key = hostOf(parent) ?? "";
    const cancel = () => {
      if (pendingProject === finish) closeRemote();
      else if (suspended.get(key)?.resume === finish) {
        suspended.delete(key);
        finish(null);
      }
    };
    const finish = (path: string | null, cloned?: string) => {
      if (cloned) onCloned?.(cloned);
      if (pendingProject === finish) pendingProject = undefined;
      signal.removeEventListener("abort", cancel);
      resolve(path);
    };
    pendingProject = finish;
    signal.addEventListener("abort", cancel, { once: true });
  });
}

function resetClone() {
  pendingProject?.(null);
  attempt++;
  targetRequest++;
  Object.assign(clone, initialClone());
}

const suspended = new Map<string, { place: string; form: ReturnType<typeof initialClone>; resume?: typeof pendingProject }>();

export function suspendClone() {
  suspended.get(remote.target ?? "")?.resume?.(null);
  suspended.set(remote.target ?? "", { place: remote.place, form: $state.snapshot(clone), resume: pendingProject });
  pendingProject = undefined;
  closeRemote();
}

function resumeClone() {
  const host = remote.target ?? "";
  const saved = suspended.get(host);
  if (!saved) return;
  suspended.delete(host);
  remote.choice = "clone";
  pendingProject = saved.resume;
  remote.place = saved.place;
  Object.assign(clone, saved.form);
  void checkClone();
}

export async function loadClone() {
  const turn = ++attempt;
  const host = remote.target ?? "";
  clone.loading = true;
  clone.error = "";
  try {
    const available = await core().cloneAvailable(host);
    if (turn !== attempt) return;
    if (!available.supported) {
      clone.supported = false;
      remote.version = available.version ?? remote.version;
      return;
    }
    if (!remote.place && !host) {
      const home = await core().cloneHome();
      if (turn !== attempt) return;
      remote.place = home;
    }
    const projects = workspace.open.flatMap(({ path, identity, name }) => identity && !isFromSsh(path)
      ? [{ identity, name, machine: hostOf(path) ?? "", lastUsed: lastUsed(path) }] : []);
    for (const machine of machineLists.machines) {
      const source = hostFor(machine);
      if (!source || machine.state !== "online") continue;
      for (const project of machine.projects) {
        if (!project.identity) continue;
        const used = machine.rows.filter(row => row.project === project.path).map(row => row.lastTurn ?? row.started ?? 0);
        projects.push({ identity: project.identity, name: project.name, machine: source, lastUsed: Math.max(0, ...used) || null });
      }
    }
    const known = await core().cloneKnown(host, projects);
    if (turn === attempt) clone.known = known;
  } catch (error) {
    if (turn === attempt) clone.error = diagnostic(error);
  } finally {
    if (turn === attempt) clone.loading = false;
  }
}

export function matches() {
  const q = clone.query.trim().toLowerCase();
  const exact = clone.known.find(row => row.address && row.identity.remote === clone.parsed?.remote);
  const hits = clone.known.filter(row => (row.name + " " + row.identity.remote).toLowerCase().includes(q));
  return exact ? [exact, ...hits.filter(row => row !== exact)] : hits;
}

/** Reject credentials before the field paints or an address crosses the relay. */
export function queryClone(value: string) {
  parsing = parseQuery(value);
  return parsing;
}

async function parseQuery(value: string) {
  const turn = ++attempt;
  clone.parsed = null;
  clone.parsing = false;
  clone.error = "";
  clone.invalid = false;
  const raw = value.replace(/^\s*git\s+clone\s+/i, "");
  const clean = raw.replace(/#.*$/, "").replace(/\?tab=[a-z0-9_-]+$/i, "");
  // Only a leading SSH login may contain @. A colon before it can
  // separate a password, while one after it belongs to the host or path.
  const rest = raw.trimStart().replace(/^(?:ssh:\/\/)?[\w.-]+@/, "");
  if (rest.includes("@") || clean.includes("?") || /(?:gh[pousr]_|github_pat_|glpat-)[a-z0-9_-]{8,}/i.test(raw)) {
    clone.query = "";
    clone.invalid = true;
    clone.error = "Give the address without a token or password.";
    return;
  }
  clone.query = clean;
  const q = clean.trim();
  if (!q || !/[/:]/.test(q)) return;
  clone.parsing = true;
  try {
    const address = await core().cloneParse(remote.target ?? "", q);
    if (turn === attempt) clone.parsed = address;
  } catch {
    // A partial address is also a search.
  } finally {
    if (turn === attempt) clone.parsing = false;
  }
}

export function changeRepository() {
  if (pendingProject) return closeRemote();
  const { query, known } = clone;
  resetClone();
  clone.loading = false;
  clone.known = known;
  return queryClone(query);
}

export async function pickFirst() {
  if (clone.parsing) {
    const turn = attempt;
    await parsing;
    if (turn !== attempt) return;
  }
  const first = matches().find(row => row.address);
  return pickClone(clone.parsed && first?.identity.remote !== clone.parsed.remote ? undefined : first);
}

export async function pickClone(row?: CloneCandidate) {
  const address = row ? row.address : clone.parsed;
  if (!address) return;
  const name = lastSegment(address.path).replace(/\.git$/, "");
  clone.pick = { address, name: row?.name ?? name, source: row?.identity ?? clone.query.trim() };
  clone.name = name;
  const running = clones.rows.find(({ job }) => hostOf(job.path) === remote.target
    && job.remote === address.remote && (job.state === "running" || job.state === "cancelling"));
  if (running) {
    remote.place = folderAbove(running.job.path) ?? remote.place;
    clone.name = lastSegment(running.job.path);
  }
  return checkClone();
}

export async function checkClone(trust = false) {
  const pick = clone.pick;
  if (!pick) return;
  const running = clones.rows.find(({ job }) => job.path === joinFolder(remote.place, clone.name.trim())
    && job.remote === pick.address.remote && (job.state === "running" || job.state === "cancelling"));
  if (running) {
    clone.destination = running.job.path;
    clone.jobId = running.job.id;
    return;
  }
  if (trust && (clone.answer?.state !== "unknownKey" || clone.answer.published === false)) return;
  const turn = ++attempt;
  targetRequest++;
  const host = remote.target ?? "";
  const parent = remote.place;
  const key = clone.answer;
  Object.assign(clone, { checking: true, answer: null, target: null, setup: false, why: false,
    waiting: false, error: "", targetError: "" });
  try {
    if (trust && key?.state === "unknownKey") {
      await core().cloneTrust(host, key, parent);
      if (turn !== attempt) return;
    }
    const answer = await core().cloneCheck(host, pick.source, parent);
    if (turn !== attempt) return;
    if (answer.state === "readable") {
      clone.answer = answer;
      return inspectTarget(clone.name);
    }
    // A copy on disk can still open while the server is out of reach.
    if (answer.state === "refused" || answer.state === "unreachable" || answer.state === "noGit") {
      const request = ++targetRequest;
      const { first, ssh, https } = pick.address;
      const target = await core().cloneTarget(parent, clone.name.trim(), first === "ssh" ? ssh : https).catch(() => null);
      if (request === targetRequest && target === "same") clone.target = target;
    }
    if (turn === attempt) clone.answer = answer;
  } catch (error) {
    if (turn === attempt) clone.error = diagnostic(error);
  } finally {
    if (turn === attempt) clone.checking = false;
  }
}

export async function secondCopy() {
  const base = clone.name.trim();
  const turn = ++targetRequest;
  const answer = clone.answer;
  if (answer?.state !== "readable") {
    clone.target = null;
    return;
  }
  clone.waiting = true;
  try {
    for (let n = 2; turn === targetRequest && n <= 100; n++) {
      const name = base + "-" + n;
      const target = await core().cloneTarget(remote.place, name, answer.url);
      if (turn !== targetRequest) return;
      if (target === "absent") {
        clone.name = name;
        clone.edited = true;
        clone.target = target;
        return;
      }
    }
    if (turn === targetRequest) clone.edited = true;
  } catch (error) {
    if (turn === targetRequest) clone.error = diagnostic(error);
  } finally {
    if (turn === targetRequest) clone.waiting = false;
  }
}

export async function inspectTarget(value: string) {
  const turn = ++targetRequest;
  clone.name = value;
  clone.error = "";
  clone.target = null;
  clone.targetError = "";
  const name = value.trim();
  if (!name || clone.answer?.state !== "readable") return;
  if (/^(?:\.{1,2}|\.git|git~1)$/i.test(name) || /[\\/]/.test(name)) {
    clone.targetError = "Choose another folder name.";
    return;
  }
  try {
    const target = await core().cloneTarget(remote.place, name, clone.answer.url);
    if (turn === targetRequest) clone.target = target;
  } catch (error) {
    if (turn === targetRequest) clone.targetError = diagnostic(error);
  }
}

export function setupBack() {
  attempt++;
  clone.setup = clone.waiting = false;
  clone.error = "";
}

export async function setupClone(make = false) {
  if (make && clone.key !== null) return;
  const turn = ++attempt;
  clone.setup = clone.waiting = true;
  clone.key = undefined;
  clone.error = "";
  const host = remote.target ?? "";
  try {
    const key = await (make ? core().cloneMakeKey(host) : core().clonePublicKey(host));
    if (turn === attempt) clone.key = key;
  } catch (error) {
    if (turn === attempt) clone.error = diagnostic(error);
  } finally {
    if (turn === attempt) clone.waiting = false;
  }
}

export function joinFolder(parent: string, name: string) {
  const sep = pathOn(parent).includes("\\") ? "\\" : "/";
  return parent.replace(/[\\/]$/, "") + sep + name.replaceAll("/", sep);
}

export function existingClone() {
  const root = joinFolder(remote.place, clone.name.trim());
  const source = clone.pick?.source;
  return typeof source === "object" && source.subpath ? joinFolder(root, source.subpath) : root;
}

export async function submitClone() {
  if (clone.answer?.state !== "readable" || clone.target !== "absent" || remote.busy || clone.destination) return;
  const turn = ++attempt;
  clone.name = clone.name.trim();
  clone.destination = joinFolder(remote.place, clone.name);
  clone.error = "";
  const source = clone.pick?.source;
  const retry = clone.retry;
  try {
    const job = await startClone(remote.place, clone.name, clone.answer.url, clone.destination, clone.pick!.address.remote, typeof source === "object" ? source.subpath : null);
    if (turn === attempt) clone.jobId = job.id;
    if (retry) dismissClone(retry);
  } catch (error) {
    if (turn !== attempt) return;
    clone.destination = "";
    await inspectTarget(clone.name);
    if (turn === attempt) clone.error = diagnostic(error);
  }
}

export function cloneFinished(job: CloneJob, openError?: string) {
  if (!remote.open || (clone.jobId ? clone.jobId !== job.id : clone.destination !== job.path)) return;
  if (openError) {
    attempt++;
    clone.jobId = job.id;
    clone.openFailed = job.project;
    clone.error = openError;
  } else if (job.state === "complete") {
    const resume = pendingProject;
    resume?.(job.project, job.path);
    closeRemote();
    if (!resume) activate(job.project);
  } else if (job.state === "failed") {
    attempt++;
    clone.destination = clone.jobId = "";
    clone.retry = job.id;
    clone.target = null;
    clone.answer = null;
    clone.error = diagnostic(job.message || "Could not clone this repository.");
  } else void changeRepository();
}

/** A retry checks access again. The job carries a normalised remote,
    never the original URL or any credential. */
export async function retryClone(job: CloneJob) {
  const parent = folderAbove(job.path);
  if (!parent) return;
  const host = hostOf(parent);
  suspended.delete(host ?? "");
  if (host) {
    const machine = relayMachine(host.slice(CHORD.length));
    openRemote();
    if (!machine) return;
    const current = generation;
    await openMachine(machine.device);
    if (generation !== current || remote.target !== host) return;
  } else openNewProject();
  remote.place = parent;
  remote.choice = "clone";
  const loading = loadClone();
  const turn = attempt;
  await loading;
  if (attempt !== turn || !clone.supported || clone.error) return;
  try {
    const transport = retryTransport(job.id);
    const ssh = transport === "ssh" || job.remote.split("/")[0].includes("@") || job.remote.includes("/~");
    const address = await core().cloneParse(host ?? "", (ssh ? "ssh://" : "https://") + job.remote);
    if (attempt !== turn) return;
    const subpath = job.project.slice(job.path.length + 1).replaceAll("\\", "/") || null;
    clone.name = lastSegment(job.path);
    clone.edited = clone.name !== lastSegment(address.path).replace(/\.git$/, "");
    const source = transport !== "auto" && !subpath ? address.ssh : { remote: job.remote, subpath };
    clone.pick = { name: clone.name, address, source };
    clone.retry = job.id;
    await checkClone();
  } catch (error) {
    if (turn !== attempt) return;
    clone.loading = false;
    clone.error = diagnostic(error);
  }
}
