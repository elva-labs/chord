import type { Choice } from "$lib/runChoices";
import { accountPhone, type FollowedMachine, type ListedSession, type Phone } from "./phone";

export interface Option { value: string; name: string; unverified?: boolean }
export interface Project extends Option { agents: Option[]; signedOut?: boolean }
export interface Place { path: string; label: string; count: number; home: boolean }
export interface Repository { name: string; remote: string; address: string }
export interface Job {
  at: number;
  id: string;
  path: string;
  name: string;
  project: string;
  url: string | null;
  state: "cloning" | "ready" | "starting" | "started" | "failed" | "cancelled";
  percent: number;
  agent: string | null;
  text: string | null;
  token: string | null;
  kind: string | null;
  agents: Option[];
  signedOut: boolean;
  /** What the folder has for the agent now, when that needs trust. */
  has?: string[];
}

export interface Choices { places: Place[]; repositories: Repository[]; jobs: Job[] }
export type Target = { state: "free" } | { state: "project"; project: string };
export type Check = { state: "readable"; url: string } | {
  state: "unknownKey"; url: string; host: string; port: number; fingerprint: string; published: boolean | null;
};
export type Make = { op: "make"; name: string; path: string; id: string }
  | { op: "clone"; name: string; path: string; id: string; url: string };
export interface Creation {
  clone: boolean;
  name: string;
  path: string;
  query: string;
  repo?: Repository;
  pending?: Make;
  error?: string;
}
export interface Tracked { machine: string; job: Job; at: number; label?: string; removing?: boolean; retry?: Creation }

export function canRetryStart(job: Job) {
  return job.state === "failed" && job.percent === 100 && !!job.agent && !!job.text &&
    (job.kind === "startFailed" || job.kind === "interrupted");
}

export class ProjectError extends Error {
  constructor(public kind: string, message?: string, public has?: string[]) {
    super(message || problem(kind));
  }
}

export function problem(kind: string) {
  switch (kind) {
    case "invalidName": return "Choose a name for one folder.";
    case "invalidPlace": return "Choose another place.";
    case "taken": return "Choose another name or place.";
    case "invalidAddress": return "Enter owner/repo or a Git address.";
    case "changedKey": return "The server’s key has changed. Someone may be in between.";
    case "wrongKey": return "This is not the key the server publishes. Someone may be in between.";
    case "unreachable": return "The computer can’t reach the server.";
    case "noGit": return "Install Git on this computer.";
    case "agentUnavailable": return "Choose an available agent.";
    case "trustRequired": return "Trust this folder before starting.";
    case "tooMany": return "This computer has reached its project limit for this phone. Remove a stopped project or try again later.";
    case "unknownJob": return "This computer no longer has this project request.";
    case "conflict": return "This request has already been used. Check the session list.";
    case "cloneFailed": return "Check access to the repository on the computer and try again.";
    case "interrupted": return "Chord stopped before the clone was done.";
    case "gone": return "The folder is no longer there.";
    case "noAccess": return "Chord may not look in this folder on the computer.";
    case "noAnswer": return "The computer doesn’t answer for this folder. Try again.";
    case "refused": return "The computer refused this request.";
    case "startFailed": return "The session could not start.";
    default: return "The request failed. Try again.";
  }
}

export async function projectCall<T>(phone: Phone, machine: string, params: Record<string, unknown>) {
  const result = await accountPhone(phone).conversationCall<T & { state?: string; kind?: string; message?: string; has?: string[] }>(
    machine, "", "phone_project", params,
  );
  if (result.state === "error") throw new ProjectError(result.kind ?? "failed", result.message, result.has);
  return result as T;
}

/** The places as a sheet offers them. The first has the latest project. */
export function placeChoices(places: Place[], path: string): Choice[] {
  return places.map((place, i) => ({
    name: place.label, value: place.path, on: place.path === path,
    about: i === 0 && place.count ? "Your latest project is here" : place.home ? "Home folder" : place.count + (place.count === 1 ? " project" : " projects"),
  }));
}

export function repository(address: string): Repository | undefined {
  address = address.trim();
  if (/^[.-]|[?#%\s]/.test(address)) return;
  const short = /^[\w.-]+\/[\w.-]+$/.test(address);
  const url = /^(https|ssh):\/\/([^/]+)\/(.+)$/.exec(address);
  const scp = /^(?:[\w.-]+@)?([\w.-]{2,}|\[[\da-f:]+\]):(?![:/]{2})(.+)$/i.exec(address);
  let remote: string;
  if (short) remote = "github.com/" + address;
  else if (url) {
    const [, protocol, authority, path] = url;
    if (authority.includes("@") && (protocol === "https" || !/^[\w.-]+@[^@]+$/.test(authority))) return;
    remote = authority.replace(/^[^@]+@/, "") + "/" + path;
  } else if (scp && scp[1].toLowerCase() !== "file") {
    remote = scp[1] + "/" + scp[2].replace(/^\//, "");
  } else return;
  remote = remote.replace(/\/$/, "").replace(/\.git$/, "");
  return { name: remote.split("/").at(-1)!, remote, address };
}

export interface Suggestion extends Repository { computer: string; device: string }

export function suggestions(here: Repository[], elsewhere: Suggestion[], sessions: ListedSession[]) {
  const seen = new Set(here.map(repo => repo.remote));
  const recent = new Map<string, number>();
  for (const row of sessions) {
    const key = row.machine + "\n" + row.projectName;
    recent.set(key, Math.max(recent.get(key) ?? 0, row.lastTurn ?? row.started ?? 0));
  }
  const time = (repo: Suggestion) => recent.get(repo.device + "\n" + repo.name) ?? 0;
  return [...elsewhere].sort((a, b) => time(b) - time(a)).filter(repo => {
    if (seen.has(repo.remote)) return false;
    seen.add(repo.remote);
    return true;
  });
}

/** A list can lose a machine's jobs when it goes to sleep. Keep the last
    progress with the sealed draft until the machine answers again. */
export class Projects {
  jobs = $state.raw<Tracked[]>([]);
  editing = $state<Creation>();
  active = $state(false);
  making = $state(false);
  /** The jobs that open a folder which was there before. A Job does not say
      so, and one of these is asked for again in another way. */
  opened = $state.raw<{ id: string; at: number }[]>([]);

  opens(job: Job) {
    return job.kind === "gone" || job.kind === "trustRequired" || this.opened.some(({ id }) => id === job.id);
  }

  opening(id: string) {
    // The computer keeps a job for 30 days.
    this.opened = [...this.opened.filter(old => old.id !== id && Date.now() - old.at < 31 * 86400_000), { id, at: Date.now() }];
  }

  begin(clone: boolean) {
    if (this.editing?.clone !== clone) this.editing = { clone, name: "", path: "", query: "" };
    this.active = true;
  }

  forget(machine: string, id: string) {
    this.opened = this.opened.filter(job => job.id !== id);
    this.jobs = this.jobs.filter(row => row.machine !== machine || row.job.id !== id);
  }

  // Keep the sealed message available for another Remove after a lost reply.
  keepStopped(row: Tracked) {
    this.jobs = this.jobs.filter(old => old.machine !== row.machine || old.job.id !== row.job.id);
    this.jobs = [{ ...row, removing: true }, ...this.jobs];
  }

  remember(machine: string, job: Job, label?: string) {
    if (job.state === "started") this.forget(machine, job.id);
    const old = this.jobs.find(row => row.machine === machine && row.job.id === job.id);
    const rest = this.jobs.filter(row => row !== old);
    this.jobs = job.state === "started" ? rest : [
      { ...old, machine, job, label: label ?? old?.label, at: job.at ?? old?.at ?? Date.now() }, ...rest,
    ];
  }

  follow(host: FollowedMachine, sessions: ListedSession[] = []) {
    if (host.state === "closed") {
      this.jobs = this.jobs.filter(row => row.machine !== host.device);
      return;
    }
    if (!host.projectJobs) return;
    if (host.follows !== "held" && this.jobs.some(row => row.machine === host.device)) return;
    const jobs = host.projectJobs.filter(job => job.state !== "ready" || job.agent ||
      !sessions.some(s => s.machine === host.device && s.project === job.project));
    const ids = new Set(jobs.map(job => job.id));
    this.jobs = this.jobs.filter(row => row.machine !== host.device || row.removing || ids.has(row.job.id));
    for (const job of jobs) this.remember(host.device, job);
  }

  async retryStart(phone: Phone, { machine, job }: Tracked, trust = false) {
    const { id, agent, text, url } = job;
    if (!agent || !text || !canRetryStart(job)) return;
    // The same phone already confirmed this agent for this clone.
    const result = await projectCall<Job>(phone, machine, { op: "start", id, agent, text, trust: trust || !!url });
    this.remember(machine, result);
    return result;
  }

  async retryInBackground(phone: Phone, row: Tracked, save: () => Promise<void>) {
    const { name, path, url } = row.job;
    if (!url) return;
    const retry = row.retry ?? { clone: true, name, path, query: url };
    this.jobs = this.jobs.map(r => r.machine === row.machine && r.job.id === row.job.id ? { ...r, retry } : r);
    await this.submit(phone, row.machine, save, retry, url, row.label);
  }

  async make(phone: Phone, machine: string, save: () => Promise<void>, url?: string, label?: string) {
    const edit = this.editing;
    if (!edit || this.making) return;
    this.making = true;
    try {
      const job = await this.submit(phone, machine, save, edit, url, label);
      // Only the editor that still owns the screen may select the project.
      if (this.editing !== edit) return;
      this.editing = undefined;
      if (!this.active) return;
      this.active = false;
      return job;
    } finally {
      this.making = false;
    }
  }

  private async submit(phone: Phone, machine: string, save: () => Promise<void>, edit: Creation, url?: string, label?: string) {
    const { name, path } = edit;
    const previous = edit.pending;
    const id = previous?.id ?? crypto.randomUUID();
    edit.pending ??= url ? { op: "clone", name, path, id, url } : { op: "make", name, path, id };
    const scoped = accountPhone(phone);
    try {
      try {
        await save();
      } catch {
        edit.pending = previous;
        throw new Error("Could not save this request on the phone. Nothing was sent. Try again.");
      }
      const job = await projectCall<Job>(scoped, machine, $state.snapshot(edit.pending));
      this.remember(machine, job, label);
      return job;
    } catch (error) {
      if (error instanceof ProjectError) {
        edit.pending = undefined;
        if (error.kind === "tooMany" && url) {
          throw new ProjectError("tooMany", "This phone can run three clones at a time on this computer. Wait for one to finish or cancel one, then try again.");
        }
      }
      throw error;
    }
  }
}
