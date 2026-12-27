import { accountPhone, refused, words, type FollowedMachine, type ListedSession, type Phone, type SessionsList } from "./phone";

import { Projects, projectCall, ProjectError, type Creation, type Job, type Project, type Tracked } from "./projects.svelte";

export function unavailable(machine: FollowedMachine | undefined) {
  if (machine?.follows === "update" || (machine?.follows === "held" && !machine.phoneStart)) return "Update Chord on this computer.";
  if (machine?.state === "closed") return "This computer is closed to other devices.";
  if (machine?.state !== "online" || machine.follows !== "held") return "This computer is away.";
  return null;
}

function recent(rows: ListedSession[]) {
  const time = (row: ListedSession) => row.lastTurn ?? row.started ?? 0;
  return rows.filter(row => row.starter == null).sort((a, b) => time(b) - time(a));
}

interface Attempt {
  machine: string;
  project: string;
  agent: string;
  text: string;
  id: string;
  at: number;
  job?: Job;
}

export interface SavedStart {
  text: string;
  machine?: string;
  project?: string;
  agent?: string;
  attempt?: Attempt;
  editing?: Creation;
  active?: boolean;
  jobs?: Tracked[];
}

export class NewSession {
  machine = $state("");
  projects = $state<Project[]>([]);
  project = $state("");
  agent = $state("");
  text = $state("");
  error = $state("");
  loading = $state(false);
  sending = $state(false);
  creation = new Projects();
  available = $derived.by(() => {
    const byPath = new Map<string, Project>();
    for (const { machine, job } of this.creation.jobs) {
      if (machine !== this.machine || job.text || (job.state !== "ready" && job.state !== "cloning")) continue;
      byPath.set(job.project, { value: job.project, name: job.name, agents: job.agents, signedOut: job.signedOut });
    }
    for (const project of this.projects) {
      if (!byPath.has(project.value)) byPath.set(project.value, project);
    }
    return [...byPath.values()];
  });
  #attempt = $state.raw<Attempt>();
  retryJob = $derived(this.#attempt?.machine === this.machine && this.#attempt.project === this.project &&
    this.#attempt.agent === this.agent && this.#attempt.text === this.text ? this.#attempt.job : undefined);
  job = $derived(this.retryJob ?? this.creation.jobs.find(row => row.machine === this.machine && row.job.project === this.project &&
    (row.job.state === "ready" || row.job.state === "cloning") && !row.job.text)?.job);
  selected = $derived(this.available.find(p => p.value === this.project));
  agents = $derived(this.selected?.agents ?? []);
  chosen = $derived(this.agents.find(a => a.value === this.agent));
  canStart = $derived(!this.loading && !this.sending && (!!this.chosen || !!this.retryJob) && !!this.text.trim());
  #load = 0;
  uncertain = $derived(!!this.#attempt && !this.sending);

  saved(): SavedStart | undefined {
    const { editing, active, jobs } = this.creation;
    if (!this.text && !this.#attempt && !editing && !jobs.length) return;
    return {
      editing: $state.snapshot(editing), active, jobs, text: this.text,
      machine: this.machine, project: this.project, agent: this.agent, attempt: this.#attempt,
    };
  }

  restore(saved?: SavedStart) {
    if (!saved || this.#attempt) return;
    this.creation.jobs = saved.jobs ?? [];
    this.creation.editing = saved.editing;
    this.creation.active = !!saved.active;
    if (!this.text) {
      this.text = saved.text;
      this.machine = saved.machine ?? saved.attempt?.machine ?? "";
      this.project = saved.project ?? saved.attempt?.project ?? "";
      this.agent = saved.agent ?? saved.attempt?.agent ?? "";
    }
    this.#attempt = saved.attempt;
  }

  open(list: SessionsList, chip: string | null) {
    if (this.sending || this.creation.editing || (this.machine && (this.text || this.#attempt || this.project))) return;
    const latest = recent(list.sessions).find(row => list.machines.some(m => m.device === row.machine));
    this.machine = chip ?? latest?.machine ?? list.machines.find(m => !unavailable(m))?.device ?? list.machines[0]?.device ?? "";
  }

  pickMachine(machine: string) {
    if (this.machine === machine) return;
    this.creation.editing = undefined;
    this.creation.active = false;
    this.projects = [];
    this.project = this.agent = "";
    this.machine = machine;
  }

  async load(phone: Phone, rows: ListedSession[], reason: string | null) {
    const load = ++this.#load;
    const machine = this.machine;
    const used = recent(rows.filter(row => row.machine === machine));
    this.error = "";
    this.projects = [];
    this.loading = !reason;
    if (reason) return;
    try {
      const projects = await accountPhone(phone).conversationCall<Project[]>(machine, "", "phone_projects");
      if (load !== this.#load) return;
      const order = [...new Set(used.map(row => row.project))];
      const rank = (project: Project) => {
        const index = order.indexOf(project.value);
        return index < 0 ? order.length : index;
      };
      this.projects = projects.sort((a, b) => rank(a) - rank(b));
      if (!this.project) this.pick(this.projects[0]?.value ?? "", rows);
      else if (!this.agent && this.selected) this.pick(this.project, rows);
    } catch (error) {
      if (load === this.#load) this.error = words(error);
    } finally {
      if (load === this.#load) this.loading = false;
    }
  }

  pick(project: string, rows: ListedSession[]) {
    this.project = project;
    const last = recent(rows).find(row => row.machine === this.machine && row.project === project &&
      this.agents.some(agent => agent.value === row.harness));
    this.agent = last?.harness ?? this.agents[0]?.value ?? "";
  }

  use(project: string, rows: ListedSession[]) {
    this.pick(project, rows);
    this.creation.active = false;
    this.creation.editing = undefined;
    this.error = "";
  }

  resume(machine: string, job: Job) {
    this.pickMachine(machine);
    this.error = "";
    this.pick(job.project, []);
    if (job.agent && this.agents.some(a => a.value === job.agent)) this.agent = job.agent;
    this.creation.active = false;
  }

  async start(phone: Phone, save: () => Promise<void>, trust = false) {
    if (!this.canStart) return;
    const { machine, project, agent, text } = this;
    const job = this.job;
    if (job?.url && !trust && !this.retryJob) return;
    const retry = this.#attempt;
    const same = retry && retry.machine === machine && retry.project === project && retry.agent === agent && retry.text === text;
    const now = Date.now();
    if (same && now - retry.at >= 30 * 86400_000) {
      this.error = "This start is too old to retry safely. Check the session list before starting another.";
      return;
    }
    const scoped = accountPhone(phone);
    this.#attempt = same ? retry : { machine, project, agent, text, job, id: job?.id ?? crypto.randomUUID(), at: now };
    const { id } = this.#attempt;
    this.sending = true;
    this.error = "";
    try {
      try {
        await save();
      } catch {
        this.#attempt = retry;
        this.error = "Could not save this start on the phone. Nothing was sent. Try again.";
        return;
      }
      let token: string | null;
      if (job) {
        const result = await projectCall<Job>(scoped, machine, { op: "start", id: job.id, agent, text, trust: !!job.url });
        this.creation.remember(machine, result);
        token = result.token;
      } else {
        ({ token } = await scoped.conversationCall<{ token: string }>(
          machine, "", "phone_start", { id, project, agent, text },
        ));
      }
      this.#attempt = undefined;
      this.text = "";
      this.pickMachine("");
      await save().catch(() => {});
      if (!token) return { queued: true as const };
      // A project job has a private start id. Its first message comes from history.
      return { machine, token, first: job ? undefined : { id, text } };
    } catch (error) {
      if (!same && (refused(error) || error instanceof ProjectError)) this.#attempt = retry;
      this.error = words(error);
    } finally {
      this.sending = false;
    }
  }
}

export const draft = $state({ current: new NewSession() });
export function forgetStart() { draft.current = new NewSession(); }
