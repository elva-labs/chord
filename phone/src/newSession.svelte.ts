import { conversationBegan } from "$lib/firstConversations";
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
  trust?: boolean;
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
  taking?: Tracked;
  chooseProject?: boolean;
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
  #taking = $state.raw<Tracked>();
  taking = $derived(!!this.#taking);
  #chooseProject = false;

  /** True when the action should continue in New session. */
  async takeStopped(phone: Phone, row: Tracked, save: () => Promise<void>, action: "remove" | "cancel" | "retry" = "remove") {
    const { machine, job } = row;
    const selected = this.machine === machine && this.project === job.project;
    const sameStart = this.#attempt?.machine === machine && this.#attempt.job?.id === job.id;
    // A queued message can only replace its own unacknowledged copy.
    // Without one, the draft belongs to the clone by selection alone.
    const own = selected && (!job.text || (sameStart && this.text === job.text));
    const occupied = this.sending || this.creation.making || (!!this.text && !own);
    if (this.taking || (job.text && occupied)) {
      throw new Error("Finish or clear your draft in New session first. Your message stays here.");
    }
    const retry = action === "retry";
    // Seal a separate copy before dismissal. The visible draft stays unchanged until acknowledgement.
    this.#taking = row;
    try {
      // Keep the stopped row available if the computer refuses the new clone.
      if (retry && occupied) await this.creation.retryInBackground(phone, row, save);
      await save();
      try {
        await projectCall(phone, machine, { op: "remove", id: job.id });
      } catch (error) {
        // The followed list can confirm dismissal before a lost reply.
        if (error instanceof ProjectError && error.kind !== "unknownJob") throw error;
        if (!(error instanceof ProjectError) && this.creation.jobs.some(r => r.machine === machine && r.job.id === job.id)) {
          this.creation.keepStopped(row);
          throw error;
        }
      }
      this.creation.forget(machine, job.id);
      if (occupied) return false;
      this.#attempt = undefined;
      if (job.text) {
        this.pickMachine(machine);
        this.text = job.text;
      }
      if (job.text || selected) {
        this.pick("", []);
        this.#chooseProject = !!this.text;
      }
      return retry || (action === "cancel" && !!this.text);
    } finally {
      this.#taking = undefined;
    }
  }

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
  private activeJob = $derived(this.creation.jobs.find(row => row.machine === this.machine && row.job.project === this.project &&
    (row.job.state === "ready" || row.job.state === "cloning") && !row.job.text)?.job);
  retryJob = $derived((!this.activeJob || this.activeJob.id === this.#attempt?.job?.id) && this.#attempt?.machine === this.machine && this.#attempt.project === this.project &&
    this.#attempt.agent === this.agent && this.#attempt.text === this.text ? this.#attempt.job : undefined);
  job = $derived(this.retryJob ?? this.activeJob);
  selected = $derived(this.available.find(p => p.value === this.project));
  agents = $derived(this.selected?.agents ?? []);
  chosen = $derived(this.agents.find(a => a.value === this.agent));
  canStart = $derived(!this.loading && !this.sending && !this.taking && (!!this.chosen || !!this.retryJob) && !!this.text.trim());
  #load = 0;
  uncertain = $derived(!!this.#attempt && !this.sending);

  saved(): SavedStart | undefined {
    const { editing, active, jobs } = this.creation;
    if (!this.#taking && !this.text && !this.#attempt && !editing && !jobs.length) return;
    return {
      taking: this.#taking, chooseProject: this.#chooseProject,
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
    this.#chooseProject = !!saved.chooseProject;
    if (saved.taking) this.creation.keepStopped(saved.taking);
  }

  open(list: SessionsList, chip: string | null) {
    const edit = this.creation.editing;
    if (this.sending || this.taking || this.creation.active || edit?.name || edit?.query || edit?.pending || this.text || this.#attempt) return;
    const latest = recent(list.sessions).find(row => list.machines.some(m => m.device === row.machine));
    this.pickMachine(chip ?? latest?.machine ?? list.machines.find(m => !unavailable(m))?.device ?? list.machines[0]?.device ?? "");
  }

  pickMachine(machine: string) {
    if (this.machine === machine) return;
    this.#chooseProject = false;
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
      if (!this.project && !this.#chooseProject) this.pick(this.projects[0]?.value ?? "", rows);
      else if (!this.agent && this.selected) this.pick(this.project, rows);
    } catch (error) {
      if (load === this.#load) this.error = words(error);
    } finally {
      if (load === this.#load) this.loading = false;
    }
  }

  pick(project: string, rows: ListedSession[]) {
    this.#chooseProject = false;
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
    let job = this.job;
    if (job?.url && !trust && !this.retryJob) return;
    const retry = this.#attempt;
    const same = retry && retry.job?.id === job?.id && retry.machine === machine && retry.project === project && retry.agent === agent && retry.text === text;
    const now = Date.now();
    // Job retention begins at creation on the computer. Allow a day for clock skew.
    const expired = retry?.job ? now - retry.job.at >= 29 * 86400_000 : retry && now - retry.at >= 30 * 86400_000;
    if (same && expired) {
      this.error = "This start is too old to retry safely. Check the session list before starting another.";
      return;
    }
    const scoped = accountPhone(phone);
    const confirmed = same ? (retry.trust ?? !!retry.job?.url) : trust;
    this.#attempt = same ? retry : { machine, project, agent, text, job, trust: confirmed, id: job?.id ?? crypto.randomUUID(), at: now };
    let { id } = this.#attempt;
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
      let token: string | null = null;
      if (job) {
        try {
          const result = await projectCall<Job>(scoped, machine, { op: "start", id: job.id, agent, text, trust: confirmed });
          this.creation.remember(machine, result);
          token = result.token;
        } catch (error) {
          if (error instanceof ProjectError && error.kind === "trustRequired" && !confirmed) {
            this.#attempt = undefined;
            return { needsTrust: job.id };
          }
          if (!(error instanceof ProjectError) || error.kind !== "unknownJob") throw error;
          this.creation.forget(machine, job.id);
          job = undefined;
          id = crypto.randomUUID();
          this.#attempt = { machine, project, agent, text, id, at: now };
          await save();
        }
      }
      if (!job) {
        ({ token } = await scoped.conversationCall<{ token: string }>(
          machine, "", "phone_start", { id, project, agent, text },
        ));
      }
      this.#attempt = undefined;
      if (this.text === text && this.machine === machine && this.project === project && this.agent === agent) {
        this.text = "";
        this.pickMachine("");
      }
      await save().catch(() => {});
      if (!token) return { queued: true as const };
      conversationBegan();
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
