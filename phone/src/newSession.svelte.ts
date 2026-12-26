import { accountPhone, refused, words, type FollowedMachine, type ListedSession, type Phone, type SessionsList } from "./phone";

interface Option { value: string; name: string; unverified?: boolean }
interface Project extends Option { agents: Option[]; signedOut?: boolean }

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
}

export interface SavedStart { text: string; machine?: string; project?: string; agent?: string; attempt?: Attempt }

export class NewSession {
  machine = $state("");
  projects = $state<Project[]>([]);
  project = $state("");
  agent = $state("");
  text = $state("");
  error = $state("");
  loading = $state(false);
  sending = $state(false);
  selected = $derived(this.projects.find(p => p.value === this.project));
  agents = $derived(this.selected?.agents ?? []);
  chosen = $derived(this.agents.find(a => a.value === this.agent));
  canStart = $derived(!this.loading && !this.sending && !!this.chosen && !!this.text.trim());
  #load = 0;
  #attempt = $state.raw<Attempt>();
  uncertain = $derived(!!this.#attempt && !this.sending);

  saved(): SavedStart | undefined {
    return this.text || this.#attempt ? { text: this.text, machine: this.machine, project: this.project, agent: this.agent, attempt: this.#attempt } : undefined;
  }

  restore(saved?: SavedStart) {
    if (!saved || this.#attempt) return;
    if (!this.text) {
      this.text = saved.text;
      this.machine = saved.machine ?? saved.attempt?.machine ?? "";
      this.project = saved.project ?? saved.attempt?.project ?? "";
      this.agent = saved.agent ?? saved.attempt?.agent ?? "";
    }
    this.#attempt = saved.attempt;
  }

  open(list: SessionsList, chip: string | null) {
    if (this.sending || (this.machine && (this.text || this.#attempt || this.project))) return;
    const latest = recent(list.sessions).find(row => list.machines.some(m => m.device === row.machine));
    this.machine = chip ?? latest?.machine ?? list.machines.find(m => !unavailable(m))?.device ?? list.machines[0]?.device ?? "";
  }

  pickMachine(machine: string) {
    if (this.machine === machine) return;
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

  async start(phone: Phone, save: () => Promise<void>) {
    if (!this.canStart) return;
    const { machine, project, agent, text } = this;
    const retry = this.#attempt;
    const same = retry && retry.machine === machine && retry.project === project && retry.agent === agent && retry.text === text;
    const now = Date.now();
    if (same && now - retry.at >= 30 * 86400_000) {
      this.error = "This start is too old to retry safely. Check the session list before starting another.";
      return;
    }
    const scoped = accountPhone(phone);
    this.#attempt = same ? retry : { machine, project, agent, text, id: crypto.randomUUID(), at: now };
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
      const { token } = await scoped.conversationCall<{ token: string }>(
        machine, "", "phone_start", { id, project, agent, text },
      );
      this.#attempt = undefined;
      this.text = "";
      this.pickMachine("");
      await save().catch(() => {});
      return { machine, token, first: { id, text } };
    } catch (error) {
      if (!same && refused(error)) this.#attempt = retry;
      this.error = words(error);
    } finally {
      this.sending = false;
    }
  }
}

export const draft = $state({ current: new NewSession() });
export function forgetStart() { draft.current = new NewSession(); }
