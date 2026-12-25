import { core, type CloneJob } from "$lib/core";
import { hostOf } from "$lib/remotePath";
import { touch } from "$lib/projects.svelte";
import { openProject, workspace } from "$lib/workspace.svelte";

/** The core owns jobs. Remember which machines to ask even when the new
    project will be the first open one there. Keep no clone URLs on disk. */
const KEY = "chord.clones";
export interface CloneRow {
  job: CloneJob;
  at: number;
  error?: string;
}
export const clones = $state({ rows: [] as CloneRow[] });
const retired = new Set<string>();
const pending = new Set<string>();
const snapshots = new Map<string, number>();
let listening: Promise<() => void> | undefined;
let finished: (job: CloneJob) => void = () => {};

export function diagnostic(error: unknown) {
  return String(error).replace(/^Error: /, "")
    .replace(/(https?:\/\/|ssh:\/\/)[^\s/]*@/gi, "$1")
    .replace(/(?:gh[pousr]_|github_pat_|glpat-)[a-z0-9_-]{8,}/gi, "[redacted]")
    .replace(/([?&][^=\s]+)=\S+/g, "$1=[redacted]");
}

function save() {
  try {
    const hosts = new Set(pending);
    for (const { job } of clones.rows) hosts.add(hostOf(job.path) ?? "");
    localStorage.setItem(KEY, JSON.stringify({ hosts: [...hosts], retired: [...retired].slice(-512) }));
  } catch {
    // Following the jobs in this window still works.
  }
}

export function dismissClone(id: string) {
  retired.add(id);
  clones.rows = clones.rows.filter(row => row.job.id !== id);
  save();
}

export function cloneRow(id: string) {
  return clones.rows.find(row => row.job.id === id);
}

function active(job: CloneJob) {
  return job.state === "running" || job.state === "cancelling";
}

/** Progress, the start reply and snapshots can arrive in any order. */
export async function receiveClone(job: CloneJob) {
  if (retired.has(job.id)) return;
  const row = cloneRow(job.id);
  if (row) {
    const old = row.job;
    if (!active(old) || (job.state === "running" && (old.state === "cancelling" || old.percent > job.percent))) return;
    row.job = job;
    row.error = undefined;
  } else {
    clones.rows.push({ job, at: Date.now() });
    save();
  }
  if (active(job)) return;
  if (job.state === "failed") {
    finished(job);
    return;
  }
  if (job.state === "complete") return openCompleted(job);
  finished(job);
  dismissClone(job.id);
}

async function openCompleted(job: CloneJob) {
  const already = workspace.open.some(project => project.path === job.project);
  const path = await openProject(job.project, "background");
  const current = cloneRow(job.id);
  if (!current) return;
  if (!path) {
    current.error = "Cloned, but the project could not open.";
    finished({ ...job, state: "failed", message: current.error });
    return;
  }
  if (!already) touch(path, current.at);
  finished({ ...job, project: path });
  dismissClone(job.id);
}

export async function cancelClone(job: CloneJob) {
  try {
    await receiveClone(await core().cloneCancel(hostOf(job.path) ?? "", job.id));
  } catch (error) {
    const row = cloneRow(job.id);
    if (row && active(row.job)) row.error = diagnostic(error);
  }
}

export async function refreshClones(machine: string) {
  const request = (snapshots.get(machine) ?? 0) + 1;
  snapshots.set(machine, request);
  const before = clones.rows.filter(row => (hostOf(row.job.path) ?? "") === machine && active(row.job));
  try {
    const jobs = await core().cloneJobs(machine);
    if (snapshots.get(machine) !== request) return;
    for (const job of jobs) {
      const row = cloneRow(job.id);
      if (row?.job.state === "complete" && row.error && job.state === "complete") {
        row.error = undefined;
        void openCompleted(row.job);
      } else void receiveClone(job);
    }
    for (const row of before) {
      if (active(row.job) && !jobs.some(job => job.id === row.job.id)) {
        void receiveClone({ ...row.job, state: "failed", message: "The machine has no record of this clone." });
      }
    }
    pending.delete(machine);
    save();
  } catch {
    // The next connection will ask again.
  }
}

function listen() {
  return listening ??= core().onCloneProgress(job => void receiveClone(job));
}

export async function followClones(done: typeof finished) {
  finished = done;
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    for (const id of saved.retired ?? []) retired.add(id);
    for (const host of saved.hosts ?? []) if (host.startsWith("chord://")) pending.add(host);
  } catch {
    // A broken record cannot prevent recovery on this computer.
  }
  const stop = await listen();
  for (const host of ["", ...pending]) void refreshClones(host);
  return () => {
    stop();
    listening = undefined;
    finished = () => {};
  };
}

export async function startClone(parent: string, name: string, url: string, subpath?: string | null) {
  await listen();
  const host = hostOf(parent) ?? "";
  pending.add(host);
  save();
  let job: CloneJob;
  try {
    job = await core().cloneStart(parent, name, url, subpath);
  } catch (error) {
    // A reply lost after dispatch can still have left a job there.
    void refreshClones(host);
    throw error;
  }
  pending.delete(host);
  void receiveClone(job);
  return job;
}
