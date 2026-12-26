import { accountPhone, words, type FollowedMachine, type ListedSession, type Phone, type SessionsList } from "./phone";

interface Option { value: string; name: string }
interface Project extends Option { agents: Option[] }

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

export interface SavedStart { text: string; attempt?: Attempt }

export class NewSession {
  machine = $state("");
  projects = $state<Project[]>([]);
  project = $state("");
  agent = $state("");
  text = $state("");
  error = $state("");
  loading = $state(false);
  sending = $state(false);
  agents = $derived(this.projects.find(p => p.value === this.project)?.agents ?? []);
  #load = 0;
  #attempt = $state.raw<Attempt>();

  saved(): SavedStart | undefined {
    return this.text || this.#attempt ? { text: this.text, attempt: this.#attempt } : undefined;
  }

  restore(saved?: SavedStart) {
    if (!saved || this.#attempt) return;
    if (!this.text) this.text = saved.text;
    this.#attempt = saved.attempt;
  }

  open(list: SessionsList, chip: string | null) {
    if (this.sending) return;
    const latest = recent(list.sessions).find(row => list.machines.some(m => m.device === row.machine));
    const retry = this.#attempt?.machine;
    this.machine = chip ?? (list.machines.some(m => m.device === retry) ? retry : undefined)
      ?? latest?.machine ?? list.machines.find(m => !unavailable(m))?.device ?? list.machines[0]?.device ?? "";
  }

  async load(phone: Phone, rows: ListedSession[], reason: string | null) {
    const load = ++this.#load;
    const machine = this.machine;
    const used = recent(rows.filter(row => row.machine === machine));
    this.error = "";
    this.projects = [];
    this.project = this.agent = "";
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
      // Reconnecting can change the order, including when the lost reply was a success.
      const retry = this.#attempt;
      if (retry?.machine === machine && projects.some(p => p.value === retry.project)) {
        this.pick(retry.project, rows);
        if (this.agents.some(a => a.value === retry.agent)) this.agent = retry.agent;
      } else {
        this.pick(this.projects[0]?.value ?? "", rows);
      }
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
    if (this.sending || !this.text.trim() || !this.agent || !this.project) return;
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
        this.error = "Could not save this start on the phone. Nothing was sent. Try again.";
        return;
      }
      const { token } = await scoped.conversationCall<{ token: string }>(
        machine, "", "phone_start", { id, project, agent, text },
      );
      this.#attempt = undefined;
      this.text = "";
      await save().catch(() => {});
      return { machine, token, first: { id, text } };
    } catch (error) {
      this.error = words(error);
    } finally {
      this.sending = false;
    }
  }
}

export const draft = $state({ current: new NewSession() });
export function forgetStart() { draft.current = new NewSession(); }
