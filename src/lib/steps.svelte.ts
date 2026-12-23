import { onDestroy } from "svelte";
import type { CurrentPlan } from "$lib/core";
import { newListKey, type Conversation, type Entry, type Part, type PlanPart, type Turn } from "./conversation.svelte";

export const shownSteps = Symbol("shownSteps");

/** How long a finished list stays after its turn, and how long it takes to
    leave. */
const LINGER = 1500;
const LEAVE = 340;

type Run = Extract<Entry, { kind: "agent" }>;

/** What the agent did since the user last wrote, newest first. A message
    taken during the same turn can split its run without ending its list. */
function sinceMessage(conversation: Conversation) {
  let message: string | null = null;
  // A turn read from its middle names no messages, so one it took stands
  // between two such runs.
  let midway = false;
  const runs: { run: Run; turn: Turn }[] = [];
  for (let i = conversation.entries.length - 1; i >= 0; i--) {
    const entry = conversation.entries[i];
    if (entry.kind === "user") {
      const state = conversation.messages[entry.message]?.state;
      if (state !== "dropped" && state !== "failed") message ??= entry.message;
    }
    if (entry.kind !== "agent") continue;
    const turn = conversation.turns[entry.turn];
    if (!turn) break;
    const unnamed = turn.messages.length === 0;
    if (message === null) midway = unnamed;
    else if (!turn.messages.includes(message) && !(midway && unnamed)) break;
    runs.push({ run: entry, turn });
  }
  return { message, runs };
}

const isList = (part: Part): part is PlanPart => part.kind === "plan" && part.text === null;

/** The latest top-level list since the user last wrote. */
export function currentSteps(conversation: Conversation) {
  const { runs } = sinceMessage(conversation);
  const held = runs.find(({ run }) => run.parts.some(isList));
  if (!held) return null;
  const plan = held.run.parts.find(isList)!;
  const latest = runs[0].turn;
  const n = plan.steps.length;
  if (n < 2) return null;
  const done = plan.steps.filter((step) => step.status === "done").length;
  const complete = done === n;
  const active = plan.steps.some((step) => step.status === "active");
  const name = plan.progress ?? plan.steps.findLast((step) => step.status === "done")?.text;
  if (name === undefined) return null;
  const stopped = latest.outcome === "interrupted";
  // A finished list goes with the turn that finished it: one the agent
  // begins by itself after does not hold it.
  const over = held.turn.endedAt ?? latest.endedAt;
  const waiting = conversation.tasks.some((task) => !task.ambient && task.status === "running");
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
    until: complete && over !== null ? over + LINGER : null,
  };
}

/** Puts a list told beside what was read where the work it is of begins.
    What was read counts over it, and so does a message the user wrote
    since. */
export function placeSteps(to: Conversation, told: CurrentPlan | undefined) {
  if (!told) return;
  const { message, runs } = sinceMessage(to);
  if (runs.length === 0 || runs.some(({ run }) => run.parts.some(isList))) return;
  if (message !== null && !told.messages.includes(message)) {
    // Some agents' records name the messages their own way: there the time
    // tells which came first.
    const at = to.messages[message]?.at ?? null;
    if (told.messages.some((id) => id in to.messages) || at === null || at > told.at) return;
  }
  const active = told.steps.find((step) => step.status === "active");
  runs[runs.length - 1].run.parts.unshift({
    kind: "plan", call: null, text: null, steps: told.steps,
    at: told.at, until: told.at, listKey: newListKey(),
    ...(active ? { progress: active.text } : {}),
  });
}

/** What a part is known by in every read of its conversation. */
const nameOf = (part: Part) => (part.kind === "tool" ? part.call : "block" in part ? part.block : null);

/** Takes the list `from` shows into a fresh read of the same conversation,
    so an open list stays open and a line that left stays gone. Some agents
    keep no lists in their records: there the one known goes on, unless the
    turn ended unheard, which leaves nothing to say how far it got. */
export function carrySteps(from: Conversation, to: Conversation) {
  const before = sinceMessage(from);
  const now = sinceMessage(to);
  const held = before.runs.find(({ run }) => run.parts.some(isList));
  if (!held || before.message !== now.message) return;
  const plan = held.run.parts.find(isList)!;
  const same = now.runs.filter(({ turn }) => turn.messages.join() === held.turn.messages.join());
  const known = now.runs.flatMap(({ run }) => run.parts.find(isList) ?? [])[0];
  if (known) {
    if (same.some(({ run }) => run.parts.includes(known))) known.listKey = plan.listKey;
    return;
  }
  if (same.length === 0 || (from.current !== null && to.current === null)) return;
  // It stands after what it stood after, or where the turn begins.
  const above = held.run.parts.slice(0, held.run.parts.indexOf(plan)).map(nameOf).reverse();
  let into = same[same.length - 1].run;
  let at = 0;
  for (const name of above) {
    const found = name === null ? undefined : same.find(({ run }) => run.parts.some((part) => nameOf(part) === name));
    if (!found) continue;
    into = found.run;
    at = into.parts.findIndex((part) => nameOf(part) === name) + 1;
    break;
  }
  into.parts.splice(at, 0, $state.snapshot(plan) as PlanPart);
}

/** One control shared by the composer and the count beside a goal.
    History can open the same list only after this control leaves. */
export class Steps {
  #current = $derived.by(() => this.read());
  #key = $derived(this.#current?.plan.listKey ?? null);
  #expanded = $state<string | null>(null);
  #hovered = $state<string | null>(null);
  #gone = $state<string | null>(null);
  /** The list last shown before its turn ended. One first met finished has
      no line to take away. */
  #met: string | null = null;
  /** When the end of that list's turn was first seen here. */
  #ended: { key: string; at: number } | null = null;
  #going: { key: string; timer: ReturnType<typeof setTimeout> } | null = null;
  leaving = $state(false);
  line = $derived(this.#key === this.#gone && this.#current?.complete !== false ? null : this.#current);
  open = $derived.by(() => {
    const plan = this.line?.plan;
    return !!plan && !this.asked() && (this.#key === this.#expanded || this.found(plan));
  });

  constructor(
    private read: () => ReturnType<typeof currentSteps>,
    public asked: () => boolean,
    private found: (plan: PlanPart) => boolean,
    private toComposer: () => void,
  ) {
    $effect(() => {
      const current = this.#current;
      const key = this.#key;
      const over = current !== null && current.until !== null;
      // Taken up again, a list that left finishes anew.
      if (current && !current.complete) this.#gone = null;
      if (current && !over) {
        this.#met = key;
        this.#ended = null;
      } else if (key !== null && this.#ended?.key !== key) this.#ended = { key, at: Date.now() };
      const stays = !over || this.#gone === key || this.open || this.#hovered === key;
      // What the conversation says meanwhile does not start the leaving over.
      if (!stays && this.#going?.key === key) return;
      this.#stay();
      if (stays || key === null) return;
      if (this.#met !== key) {
        this.#gone = key;
        return;
      }
      // The end can be told by another machine's clock, ahead of this one.
      const left = Math.max(0, Math.min(current!.until!, this.#ended!.at + LINGER) - Date.now());
      const timer = setTimeout(() => this.#leave(key), left);
      return () => clearTimeout(timer);
    });
    onDestroy(() => this.#stay());
  }

  #leave(key: string) {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
      this.#gone = key;
      return;
    }
    this.leaving = true;
    const timer = setTimeout(() => {
      this.#gone = key;
      this.#stay();
    }, LEAVE);
    this.#going = { key, timer };
  }

  #stay() {
    clearTimeout(this.#going?.timer);
    this.#going = null;
    this.leaving = false;
  }

  toggle(keyboard: boolean) {
    if (this.asked()) return;
    if (keyboard && this.open && this.line?.complete) this.toComposer();
    this.#expanded = this.open ? null : this.#key;
  }

  hover(on: boolean) {
    this.#hovered = on && this.line ? this.#key : null;
  }
}
