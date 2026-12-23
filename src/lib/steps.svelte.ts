import type { Conversation, PlanPart, Turn } from "./conversation.svelte";

export const desktopSteps = Symbol("desktopSteps");

/** The latest top-level list since the user last wrote. A message taken
    during the same turn can split its run without ending its list. */
export function currentSteps(conversation: Conversation) {
  let message: string | null = null;
  let latest: Turn | undefined;
  for (let i = conversation.entries.length - 1; i >= 0; i--) {
    const entry = conversation.entries[i];
    if (entry.kind === "user") {
      const state = conversation.messages[entry.message]?.state;
      if (state !== "dropped" && state !== "failed") message ??= entry.message;
    }
    if (entry.kind !== "agent") continue;
    const turn = conversation.turns[entry.turn];
    if (!turn || (message && !turn.messages.includes(message))) return null;
    latest ??= turn;
    const plan = entry.parts.find((part): part is PlanPart => part.kind === "plan" && part.text === null);
    if (!plan) continue;
    const n = plan.steps.length;
    if (n < 2) return null;
    const done = plan.steps.filter((step) => step.status === "done").length;
    const complete = done === n;
    const active = plan.steps.some((step) => step.status === "active");
    const name = plan.progress ?? plan.steps.findLast((step) => step.status === "done")?.text;
    if (name === undefined) return null;
    const stopped = latest.outcome === "interrupted";
    const waiting = conversation.tasks.some((task) => task.kind === "agent" && !task.ambient && task.status === "running");
    const ended = latest.endedAt !== null && !stopped && !waiting && conversation.current === null;
    const count = `${done + Number(active)} of ${n}`;
    const label = complete
      ? `All ${n} steps done`
      : ended
        ? `Ended with ${n - done} of ${n} steps left`
        : name;
    return {
      plan, n, done, complete, label, count,
      prefix: complete || ended ? "" : stopped ? `Stopped at ${count}` : count,
      still: !complete && (stopped || ended),
      until: complete && latest.endedAt !== null ? latest.endedAt + 1500 : null,
    };
  }
  return null;
}

/** One control shared by the composer and the count beside a goal.
    History can open the same list only after this control leaves. */
export class Steps {
  #current = $derived.by(() => this.read());
  #expanded = $state<PlanPart | null>(null);
  #hovered = $state<PlanPart | null>(null);
  #gone = $state<PlanPart | null>(null);
  #held: PlanPart | null = null;
  leaving = $state(false);
  line = $derived(this.#current?.plan === this.#gone ? null : this.#current);
  open = $derived.by(() => {
    const plan = this.line?.plan;
    return !!plan && !this.asked() && (plan === this.#expanded || this.found(plan));
  });

  constructor(
    private read: () => ReturnType<typeof currentSteps>,
    public asked: () => boolean,
    private found: (plan: PlanPart) => boolean,
    private toComposer: () => void,
  ) {
    $effect(() => {
      const current = this.#current;
      this.leaving = false;
      if (!current || current.until === null || this.#gone === current.plan) return;
      if (this.open || this.#hovered === current.plan) {
        this.#held = current.plan;
        return;
      }
      const left = current.until - Date.now();
      if (left <= -340 && this.#held !== current.plan) {
        this.#gone = current.plan;
        return;
      }
      let finish: ReturnType<typeof setTimeout>;
      const timer = setTimeout(() => {
        if (matchMedia("(prefers-reduced-motion: reduce)").matches) this.#gone = current.plan;
        else {
          this.leaving = true;
          finish = setTimeout(() => (this.#gone = current.plan), 340);
        }
      }, Math.max(0, left));
      return () => {
        clearTimeout(timer);
        clearTimeout(finish);
      };
    });
  }

  toggle(keyboard: boolean) {
    if (this.asked()) return;
    if (keyboard && this.open && this.line?.complete) this.toComposer();
    this.#expanded = this.open ? null : this.line?.plan ?? null;
  }

  hover(on: boolean) {
    this.#hovered = on ? this.line?.plan ?? null : null;
  }
}
