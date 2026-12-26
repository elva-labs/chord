import { core, type MachineList, type ProjectIdentity, type CloneJob } from "$lib/core";
import { hostFor } from "$lib/machineGroups";
import { machineLists } from "$lib/machineLists.svelte";
import { besideProject, folderAbove, hostOf } from "$lib/remotePath";
import { lastSegment } from "$lib/paths";
import { cancelClone, cloneRow, diagnostic, dismissClone, startClone } from "$lib/cloneJobs.svelte";
import { finishCloneInDialog, joinFolder } from "$lib/remote.svelte";
import { openProject, workspace } from "$lib/workspace.svelte";

export function matchesProject(a: ProjectIdentity | null | undefined, b: ProjectIdentity) {
  return a?.remote === b.remote && (a.subpath ?? "") === (b.subpath ?? "");
}

export function projectAt(identity: ProjectIdentity, host: string | null) {
  const local = workspace.open.find(p => hostOf(p.path) === host && matchesProject(p.identity, identity));
  if (local || !host) return local?.path;
  const project = machineLists.machines.find(m => hostFor(m) === host)?.projects.find(p => matchesProject(p.identity, identity));
  return project && besideProject(host, project.path);
}

export function identityOf(path: string) {
  return workspace.open.find(p => p.path === path)?.identity ??
    machineLists.machines.find(m => hostFor(m) === hostOf(path))?.projects.find(p => besideProject(path, p.path) === path)?.identity;
}

export function sourceOf(token: string, machineId: string) {
  const machine = machineLists.machines.find(m => m.machine === machineId);
  return machine?.rows.find(r => r.token === token)?.identity;
}

export function cloneHint(identity: ProjectIdentity) {
  return `Clones ${lastSegment(identity.remote).replace(/\.git$/, "")} there first`;
}

export const preparations = $state<Record<string, { text: string; job?: string; cancel?: () => void }>>({});
export function notice(token: string, text: string) {
  preparations[token] = { text };
}
export function cancelPreparation(token: string) {
  const line = preparations[token];
  delete preparations[token];
  line?.cancel?.();
}

async function parentFor(host: string | null) {
  const jobs = await core().cloneJobs(host ?? "");
  const previous = jobs.findLast(job => job.state === "complete" && hostOf(job.path) === host);
  const parent = previous && folderAbove(previous.path);
  if (parent) return parent;
  try {
    const saved = localStorage.getItem("chord.cloneParent." + (host ?? ""));
    if (saved && hostOf(saved) === host) return saved;
  } catch { /* The home folder works without storage. */ }
  return host ? (await core().remoteDirs(host, "")).path : core().cloneHome();
}

async function copy(token: string, identity: ProjectIdentity, machine: MachineList | undefined, signal: AbortSignal) {
  const host = machine ? hostFor(machine) : null;
  const api = core();
  if (!(await api.cloneAvailable(host ?? "")).supported) throw new Error("Needs a newer Chord");
  const parent = await parentFor(host);
  if (hostOf(parent) !== host) throw new Error("The folder is on another machine.");
  const ssh = identity.remote.split("/")[0].includes("@") || identity.remote.includes("/~");
  const address = await api.cloneParse(host ?? "", (ssh ? "ssh://" : "https://") + identity.remote);
  if (address.remote !== identity.remote ||
      (identity.subpath && identity.subpath.split("/").some(part => !part || part === "." || part === ".." || /[\\:]/.test(part))))
    throw new Error("Invalid repository address or project folder.");
  const name = lastSegment(address.path).replace(/\.git$/, "");
  const path = joinFolder(parent, name);
  signal.throwIfAborted();
  const target = await api.cloneTarget(parent, name, ssh ? address.ssh : address.https);
  signal.throwIfAborted();
  if (target === "same") return identity.subpath ? joinFolder(path, identity.subpath) : path;
  const answer = await api.cloneCheck(host ?? "", identity, parent);
  signal.throwIfAborted();
  if (target !== "absent" || answer.state !== "readable")
    return finishCloneInDialog(machine, parent, { name, address, source: identity }, answer, target, signal);

  let finish!: (job: CloneJob, error?: string) => void;
  const done = new Promise<string>((resolve, reject) => {
    finish = (job, error) => {
      if (job.state === "complete" && !error) resolve(job.project);
      else {
        dismissClone(job.id);
        reject(new Error(error || job.message || "The clone was cancelled."));
      }
    };
  });
  const job = await startClone(parent, name, answer.url, path, identity.remote, identity.subpath, finish);
  const stop = () => void cancelClone(cloneRow(job.id)?.job ?? job);
  if (signal.aborted) stop();
  else {
    signal.addEventListener("abort", stop, { once: true });
    if (preparations[token]) preparations[token].job = job.id;
  }
  return done;
}

/** All paths are qualified until the take-in request crosses the relay. */
export async function prepareProject(token: string, identity: ProjectIdentity, machine?: MachineList) {
  const host = machine ? hostFor(machine) : null;
  const abort = new AbortController();
  const where = machine ? " on " + (machine.name || "another computer") : "";
  const existing = projectAt(identity, host);
  const action = existing ? "Opening" : "Cloning";
  preparations[token] = { text: `${action} ${lastSegment(identity.remote)}${where}…`, cancel: () => abort.abort() };
  try {
    const path = existing ?? await copy(token, identity, machine, abort.signal);
    if (!path || abort.signal.aborted) return null;
    if (hostOf(path) !== host) throw new Error("The project is on another machine.");
    const opened = await openProject(path, "background");
    if (abort.signal.aborted) return null;
    if (!opened || hostOf(opened) !== host || !matchesProject(identityOf(opened), identity))
      throw new Error("Could not open the same repository on that machine.");
    return opened;
  } catch (error) {
    if (abort.signal.aborted) return null;
    throw new Error(diagnostic(error));
  } finally {
    if (!abort.signal.aborted) delete preparations[token];
  }
}
