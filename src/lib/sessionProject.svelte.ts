import { windowStorage } from "$lib/windowStorage";
import { core, type MachineList, type ProjectIdentity, type CloneJob } from "$lib/core";
import { isActive, lastUsed } from "$lib/projects.svelte";
import { hostFor } from "$lib/machineGroups";
import { machineLists } from "$lib/machineLists.svelte";
import { besideProject, folderAbove, hostOf, pathOn } from "$lib/remotePath";
import { lastSegment } from "$lib/paths";
import { cancelClone, cloneRow, diagnostic, dismissClone, startClone } from "$lib/cloneJobs.svelte";
import { finishCloneInDialog, joinFolder } from "$lib/remote.svelte";
import { openProject, workspace } from "$lib/workspace.svelte";

export function matchesProject(a: ProjectIdentity | null | undefined, b: ProjectIdentity) {
  return a?.remote === b.remote && (a.subpath ?? "") === (b.subpath ?? "");
}

export function checkouts(
  identity: ProjectIdentity,
  host: string | null,
  machine: Pick<MachineList, "projects" | "rows"> | undefined = machineLists.machines.find(m => hostFor(m) === host),
) {
  const paths = new Map<string, { active: boolean; used: number }>();
  for (const p of workspace.open) {
    if (hostOf(p.path) === host && matchesProject(p.identity, identity))
      paths.set(p.path, { active: isActive(p.path, workspace.active), used: lastUsed(p.path) ?? 0 });
  }
  if (machine && host) {
    for (const p of machine.projects) {
      if (!matchesProject(p.identity, identity)) continue;
      const path = besideProject(host, p.path);
      const used = machine.rows.reduce((at, row) => row.project === p.path
        ? Math.max(at, row.lastTurn ?? row.started ?? 0) : at, lastUsed(path) ?? 0);
      paths.set(path, { active: !p.inactive, used });
    }
  }
  return [...paths].sort(([, a], [, b]) => Number(b.active) - Number(a.active) || b.used - a.used)
    .map(([path]) => path);
}

export function projectAt(identity: ProjectIdentity, host: string | null) {
  return checkouts(identity, host)[0];
}

/** A machine list can still be on its way when a move or start reaches the host. */
export async function confirmedProject(identity: ProjectIdentity, machine?: MachineList, signal?: AbortSignal) {
  const host = machine ? hostFor(machine) : null;
  const tried = new Set<string>();
  async function find(paths: string[]) {
    for (const path of paths) {
      signal?.throwIfAborted();
      if (tried.has(path)) continue;
      tried.add(path);
      if (hostOf(path) !== host) throw new Error("The project is on another machine.");
      try {
        const info = await core().projectInfo(path);
        if (hostOf(info.path) !== host || !matchesProject(info.identity, identity))
          throw new Error("Could not open the same repository on that machine.");
        return info;
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        if (message !== "No such folder" && message !== "No such folder: " + pathOn(path)) throw error;
      }
    }
  }
  const known = await find(checkouts(identity, host));
  if (known || !host) return known;
  signal?.throwIfAborted();
  const { projects, rows } = await core().sessionsHeld(host, true);
  if (!projects) return find(checkouts(identity, host));
  const localRows = rows.map(row => ({ ...row, project: pathOn(row.project) }));
  return find(checkouts(identity, host, { projects, rows: localRows }));
}

export function destinationHint(identity: ProjectIdentity | null | undefined, host: string | null) {
  if (!identity) return undefined;
  const paths = checkouts(identity, host);
  if (!paths.length) return host ? cloneHint(identity) : cloneHint(identity).replace(" there first", " here first");
  return paths.length > 1 ? pathOn(paths[0]) : undefined;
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

export const preparations = $state<Record<string, { text: string; waiting?: boolean; job?: string; cancel?: () => void }>>({});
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
    const saved = windowStorage.getItem("chord.cloneParent." + (host ?? ""));
    if (saved && hostOf(saved) === host) return saved;
  } catch { /* The home folder works without storage. */ }
  return host ? (await core().remoteDirs(host, "")).path : core().cloneHome();
}

type Copy = {
  controller: AbortController;
  tokens: Set<string>;
  result: Promise<string | null>;
  job?: string;
  cloned?: string;
  waiting?: boolean;
};
const copies = new Map<string, Copy>();

export function shareCopy(key: string, token: string, signal: AbortSignal, start: (copy: Copy) => Promise<string | null>, onCloned?: (path: string) => void) {
  let task = copies.get(key);
  if (!task) {
    const created: Copy = { controller: new AbortController(), tokens: new Set(), result: Promise.resolve(null) };
    copies.set(key, created);
    created.result = start(created).finally(() => {
      if (copies.get(key) === created) copies.delete(key);
    });
    task = created;
  }
  const current = task;
  current.tokens.add(token);
  showCopy(current);
  return new Promise<string | null>((resolve, reject) => {
    const cancel = () => {
      current.tokens.delete(token);
      if (!current.tokens.size) {
        copies.delete(key);
        current.controller.abort();
      }
      resolve(null);
    };
    signal.addEventListener("abort", cancel, { once: true });
    current.result.finally(() => {
      if (current.cloned && !signal.aborted) onCloned?.(current.cloned);
    }).then(resolve, reject).finally(() => signal.removeEventListener("abort", cancel));
  });
}

function showCopy(task: Copy) {
  for (const token of task.tokens) {
    const line = preparations[token];
    if (!line) continue;
    line.job = task.job;
    if (task.waiting) {
      line.waiting = true;
      line.text = "Waiting for the clone dialog.";
    }
  }
}

async function copy(task: Copy, identity: ProjectIdentity, machine: MachineList | undefined) {
  const signal = task.controller.signal;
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
  if (target !== "absent" || answer.state !== "readable") {
    task.waiting = true;
    showCopy(task);
    return finishCloneInDialog(machine, parent, { name, address, source: identity }, answer, target, signal, path => { task.cloned = path; });
  }

  let finish!: (job: CloneJob, error?: string) => void;
  const done = new Promise<string>((resolve, reject) => {
    finish = (job, error) => {
      if (job.state === "complete") task.cloned = job.path;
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
    task.job = job.id;
    showCopy(task);
  }
  return done;
}

/** All paths are qualified until the take-in request crosses the relay. */
export async function prepareProject(token: string, identity: ProjectIdentity, machine?: MachineList, controller?: AbortController, onCloned?: (path: string) => void) {
  const host = machine ? hostFor(machine) : null;
  const abort = controller ?? new AbortController();
  const where = machine ? " on " + (machine.name || "another computer") : "";
  const cancel = preparations[token]?.cancel ?? (() => abort.abort());
  preparations[token] = { text: `Checking projects${where}…`, cancel };
  try {
    const existing = await confirmedProject(identity, machine, abort.signal);
    if (abort.signal.aborted) return null;
    const action = existing ? "Opening" : "Cloning";
    preparations[token] = { text: `${action} ${lastSegment(identity.remote)}${where}…`, cancel };
    const path = existing?.path ?? await shareCopy(JSON.stringify([host, identity.remote, identity.subpath ?? null]), token, abort.signal, task => copy(task, identity, machine), onCloned);
    if (!path || abort.signal.aborted) return null;
    if (hostOf(path) !== host) throw new Error("The project is on another machine.");
    const opened = await openProject(path, "background", existing);
    if (abort.signal.aborted) return null;
    if (!opened && workspace.error) throw new Error(workspace.error);
    if (!opened || hostOf(opened) !== host || !matchesProject(identityOf(opened), identity))
      throw new Error("Could not open the same repository on that machine.");
    return opened;
  } catch (error) {
    if (abort.signal.aborted) return null;
    throw new Error(diagnostic(error));
  } finally {
    if (!controller && !abort.signal.aborted) delete preparations[token];
  }
}
