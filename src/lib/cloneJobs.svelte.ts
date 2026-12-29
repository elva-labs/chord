import { windowStorage } from "$lib/windowStorage";
import { core, type CloneJob } from "$lib/core";
import { hostOf, folderAbove } from "$lib/remotePath";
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
type Transport = "auto" | "ssh" | "forge";
interface Claim {
  path: string;
  remote: string;
  previous: string[];
  transport: Transport;
}

// Only the reply identifies our job. A lost reply can be recovered by
// destination and remote, excluding jobs already there before dispatch.
const owned = new Map<string, Transport>();
const claims = new Set<Claim>();
const starting = new Map<Claim, Map<string, CloneJob>>();

export function retryTransport(id: string) {
  return owned.get(id) ?? "auto";
}

function matches(claim: Claim, job: CloneJob) {
  return claim.path === job.path && claim.remote === job.remote && !claim.previous.includes(job.id);
}
const pending = new Set<string>();
const snapshots = new Map<string, number>();
let listening: Promise<() => void> | undefined;
let finished: (job: CloneJob, openError?: string) => void = () => {};

export function diagnostic(error: unknown) {
  return String(error).replace(/^Error: /, "")
    .replace(/^Clone interrupted\. Check the staging folder at (.+)$/, "Chord stopped before the clone was done. What was fetched is in $1 and can be deleted.")
    .replace(/(https?:\/\/|ssh:\/\/)[^\s/]*@/gi, "$1")
    .replace(/(?:gh[pousr]_|github_pat_|glpat-)[a-z0-9_-]{8,}/gi, "[redacted]")
    .replace(/([?&][^=\s]+)=\S+/g, "$1=[redacted]");
}

function save() {
  try {
    const hosts = new Set(pending);
    for (const { job } of clones.rows) hosts.add(hostOf(job.path) ?? "");
    for (const claim of claims) hosts.add(hostOf(claim.path) ?? "");
    windowStorage.setItem(KEY, JSON.stringify({
      hosts: [...hosts], ids: [...owned.keys()], claims: [...claims],
      ssh: [...owned.keys()].filter(id => retryTransport(id) === "ssh"),
      forge: [...owned.keys()].filter(id => retryTransport(id) === "forge"),
    }));
  } catch {
    // Following the jobs in this window still works.
  }
}

export function dismissClone(id: string) {
  owned.delete(id);
  clones.rows = clones.rows.filter(row => row.job.id !== id);
  save();
}

export function cloneRow(id: string) {
  return clones.rows.find(row => row.job.id === id);
}

function active(job: CloneJob) {
  return job.state === "running" || job.state === "cancelling";
}

type Completion = (job: CloneJob, error?: string) => void;
const completions = new Map<string, Completion>();
function complete(job: CloneJob, error?: string) {
  const callback = completions.get(job.id);
  completions.delete(job.id);
  if (callback) callback(job, error);
  else finished(job, error);
}

/** Progress, the start reply and snapshots can arrive in any order. */
export async function receiveClone(job: CloneJob) {
  if (!owned.has(job.id)) {
    const claim = [...claims].find(c => matches(c, job));
    if (!claim) return;
    const early = starting.get(claim);
    if (early) {
      const prior = early.get(job.id);
      if (!prior || active(prior)) early.set(job.id, job);
      return;
    }
    claims.delete(claim);
    owned.set(job.id, claim.transport);
  }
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
    complete(job);
    return;
  }
  if (job.state === "complete") return openCompleted(job);
  complete(job);
  dismissClone(job.id);
}

async function openCompleted(job: CloneJob) {
  const already = workspace.open.some(project => project.path === job.project);
  const path = await openProject(job.project, "background");
  const current = cloneRow(job.id);
  if (!current) return;
  if (!path) {
    current.error = "Cloned, but the project could not open.";
    complete(job, current.error);
    return;
  }
  if (!already) touch(path, current.at);
  const parent = folderAbove(job.path);
  try {
    if (parent) windowStorage.setItem("chord.cloneParent." + (hostOf(parent) ?? ""), parent);
  } catch { /* A running core still lists recent jobs. */ }
  complete({ ...job, project: path });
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
    for (const claim of claims) {
      if (!starting.has(claim) && (hostOf(claim.path) ?? "") === machine) claims.delete(claim);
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
    const saved = JSON.parse(windowStorage.getItem(KEY) ?? "{}");
    for (const id of saved.ids ?? []) {
      owned.set(id, saved.ssh?.includes(id) ? "ssh" : saved.forge?.includes(id) ? "forge" : "auto");
    }
    for (const claim of saved.claims ?? []) {
      claim.transport ??= claim.ssh ? "ssh" : "auto";
      claims.add(claim);
    }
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

export async function startClone(parent: string, name: string, url: string, path: string, remote: string, subpath?: string | null, done?: Completion) {
  await listen();
  const host = hostOf(parent) ?? "";
  const previous = (await core().cloneJobs(host)).filter(job => job.path === path).map(job => job.id);
  // Forge identities omit the SSH login. Ask the core for the forge's
  // SSH spelling on retry rather than treating the host as a local alias.
  const forge = /^(?:ssh:\/\/)?[\w.-]+@/.test(url) && !remote.split("/")[0].includes("@");
  const transport = url.startsWith("https://") ? "auto" : forge ? "forge" : "ssh";
  const claim: Claim = { path, remote, previous, transport };
  const early = new Map<string, CloneJob>();
  claims.add(claim);
  starting.set(claim, early);
  save();
  let job: CloneJob;
  try {
    job = await core().cloneStart(parent, name, url, subpath);
  } catch (error) {
    const first = early.values().next().value;
    if (!first) {
      const recovered = await core().cloneJobs(host).then(jobs => jobs.find(one => matches(claim, one))).catch(() => undefined);
      if (!recovered) {
        starting.delete(claim);
        if (!done) await refreshClones(host);
        else {
          claims.delete(claim);
          save();
        }
        throw error;
      }
      job = recovered;
    } else job = first;
  }
  starting.delete(claim);
  claims.delete(claim);
  owned.set(job.id, claim.transport);
  if (done) completions.set(job.id, done);
  void receiveClone(early.get(job.id) ?? job);
  return job;
}
