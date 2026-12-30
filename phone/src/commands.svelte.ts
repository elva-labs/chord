/**
 * The commands an agent offered in a session, and those started from this
 * phone, one store for each session. It outlives the pages, so a command on
 * its way when the app locks, or when the user goes elsewhere, is followed.
 *
 * A command is sent once, under an id that is on the phone's disk before.
 * Where the reply is lost the computer is asked what became of that id, and
 * nothing is sent again. Another run is another press on another sheet.
 */
import { untrack } from "svelte";
import { SvelteSet } from "svelte/reactivity";
import type { CommandState } from "$lib/conversation.svelte";
import { onceOpen } from "./gate.svelte";
import { keptOffers, putAway, REMEMBERED, type Ask, type Run, type Why } from "./commandRuns";
import { allOutboxes, outboxOf, saveStart, type Outbox } from "./outbox.svelte";
import { accountPhone, AWAY, completed, connected, LOCKED, refused, words, type Phone, type PhoneCommandOffers, type PhoneCommandState, type SessionsList } from "./phone";

const AGAIN = 2000;
const NONE: ReadonlySet<string> = new Set();

/** Whether what became of a run is not known yet. */
const open = ({ phase }: Run) => phase === "going" || phase === "lost";

export class Commands {
  /** What is offered is as the computer has it on this connection. */
  fresh = $state(false);
  /** Counts the times the offers are to be read although nothing was said. */
  again = $state(0);
  #reads = 0;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #asking = new SvelteSet<string>();
  /** The runs whose last question had no answer. */
  #unanswered = new SvelteSet<string>();
  /** Counts the questions to be asked again. */
  retries = $state(0);

  constructor(readonly machine: string, readonly token: string, readonly box: Outbox) {}

  get runs(): readonly Run[] { return this.box.commands.runs; }
  get offers(): PhoneCommandOffers | null { return this.box.commands.offers; }

  /** The commands offered in each block, as `#of` has them. No derived: the
      store outlives the page that first reads it, and a derived does not. */
  #marks = new Map<string, Set<string>>();
  #of: PhoneCommandOffers | null = null;

  offered(block: string): ReadonlySet<string> {
    const { offers } = this;
    if (offers !== this.#of) {
      this.#of = offers;
      this.#marks = new Map();
      for (const { block, command } of offers?.offers ?? []) this.#marks.set(block, (this.#marks.get(block) ?? new Set()).add(command));
    }
    return this.#marks.get(block) ?? NONE;
  }

  /** What a sheet for this command in this block shows now. */
  look(block: string, command: string): Ask | null {
    const { offers = [], folder = "" } = this.offers ?? {};
    const at = offers.find((offer) => offer.block === block && offer.command === command);
    return at ? { offer: at.offer, block, command, folder } : null;
  }

  /** What a sheet for a command that did not run shows, where it is still
      offered. */
  anew({ block, command }: Ask): Ask | null {
    const other = this.offers?.offers.find((offer) => offer.command === command);
    return this.look(block, command) ?? (other ? this.look(other.block, command) : null);
  }

  /** The run of the same command that decides whether it may run now: one
      not known, else the last the computer could not tell of. */
  last(command: string): Run | undefined {
    const same = this.runs.filter((run) => run.command === command);
    return same.find(open) ?? same.findLast(({ phase }) => phase === "unknown");
  }

  run(id: string): Run | undefined {
    return this.runs.find((run) => run.id === id);
  }

  #runs(runs: readonly Run[]) {
    this.box.commands = { ...this.box.commands, runs };
  }

  #set(id: string, change: Partial<Run>) {
    this.#runs(this.runs.map((run) => (run.id === id ? { ...run, ...change } : run)));
  }

  drop(id: string) {
    if (this.run(id)) this.#runs(this.runs.filter((run) => run.id !== id));
  }

  /** Puts away a run that came to nothing, with its row in the thread. */
  remove(id: string) {
    if (!this.run(id)) return;
    this.#away([id]);
    this.drop(id);
  }

  #away(ids: readonly string[]) {
    if (ids.length) this.box.commands = { ...this.box.commands, away: putAway(this.box.commands.away, ids) };
  }

  /** Whether the thread leaves out the row of this run. */
  away(id: string): boolean {
    return this.box.commands.away?.includes(id) === true;
  }

  /** The session or its computer is gone for good: nothing of it stays but
      the runs whose end is not known, for as long as a computer could tell. */
  gone() {
    const { runs, offers, away } = this.box.commands;
    const kept = runs.filter(({ phase, at }) => phase !== "refused" && Date.now() - at <= REMEMBERED);
    if (offers === null && !away?.length && kept.length === runs.length) return;
    this.stale();
    this.box.commands = { runs: kept, offers: null };
  }

  /** The connection is gone: what was offered may have changed since. */
  stale() {
    this.#reads += 1;
    clearTimeout(this.#timer);
    this.fresh = false;
  }

  /** Reads what is offered. Only the last read asked for counts. */
  async read(phone: Phone) {
    const turn = ++this.#reads;
    clearTimeout(this.#timer);
    try {
      const scoped = accountPhone(phone);
      const read = await onceOpen(() => scoped.conversationCall<PhoneCommandOffers>(this.machine, this.token, "phone_command_offers", {}));
      if (turn !== this.#reads) return;
      const offers = keptOffers(read);
      if (JSON.stringify(offers) !== JSON.stringify(this.offers)) this.box.commands = { ...this.box.commands, offers };
      this.fresh = true;
    } catch (error) {
      if (turn !== this.#reads) return;
      this.fresh = false;
      if (refused(error)) {
        this.none();
        return;
      }
      this.#timer = setTimeout(() => { this.again += 1; }, AGAIN);
    }
  }

  /** The computer offers nothing here. */
  none() {
    this.stale();
    if (this.offers !== null) this.box.commands = { ...this.box.commands, offers: null };
  }

  /** Runs what stood on the sheet, once. */
  async start(phone: Phone, ask: Ask, starts: boolean) {
    const before = this.last(ask.command);
    if (before && open(before)) return;
    const { offer, block, command, folder } = ask;
    const id = crypto.randomUUID();
    // The new run's row stands for those that came to nothing.
    const over = this.runs.filter((run) => run.command === command && run.phase !== "taken");
    this.#away(over.map((run) => run.id));
    this.#runs([
      ...this.runs.filter((run) => !over.includes(run)),
      { id, offer, block, command, folder, at: Date.now(), phase: "going", ...(starts ? { starts } : {}) },
    ]);
    const refuse = (why: Why) => { if (this.run(id)?.phase === "going") this.#set(id, { phase: "refused", why }); };
    try {
      await saveStart();
    } catch {
      refuse("unsaved");
      return;
    }
    // The phone left the account meanwhile.
    if (!this.run(id)) return;
    try {
      this.#told(id, await accountPhone(phone).conversationCall<PhoneCommandState>(this.machine, this.token, "phone_command_run", { id, offer, folder }));
    } catch (error) {
      const said = words(error);
      if (said === LOCKED) refuse("locked");
      else if (said === AWAY || said.startsWith("not connected")) refuse("away");
      else if (refused(error) && !completed(error)) refuse({ said });
      else if (this.run(id)?.phase === "going") this.#set(id, { phase: "lost" });
    } finally {
      this.again += 1;
    }
  }

  /** What the computer says became of a command. */
  #told(id: string, { state, reason }: PhoneCommandState) {
    const run = this.run(id);
    if (!run) return;
    switch (state) {
      case "queued": case "running":
        if (run.phase !== "taken" || (state === "queued" && !run.waited)) this.#set(id, { phase: "taken", waited: run.waited || state === "queued" });
        break;
      case "ended": this.drop(id); break;
      case "notRun":
        if (reason === "withdrawn") this.drop(id);
        else this.#set(id, { phase: "refused", why: reason ?? "never" });
        this.again += 1;
        break;
      case "unknown": this.#set(id, { phase: "unknown" }); break;
    }
  }

  /** What the conversation shows of a command started here. The computer
      says why one came to nothing. */
  heard(phone: Phone, id: string, state: CommandState) {
    const run = this.run(id);
    if (!run) return;
    if (state === "done" || state === "stopped" || state === "timedOut") this.drop(id);
    else if (!open(run) && run.phase !== "taken") return;
    else if (state === "failed" || state === "dropped") void this.ask(phone, id);
    else if ((state === "queued" && !run.waited) || (state === "running" && open(run))) this.#told(id, { state, reason: null });
  }

  /** Asks the computer what became of a command. A question that fails on
      the way says nothing, and is asked again. */
  async ask(phone: Phone, id: string) {
    if (this.#asking.has(id)) return;
    this.#asking.add(id);
    try {
      const scoped = accountPhone(phone);
      this.#told(id, await onceOpen(() => scoped.conversationCall<PhoneCommandState>(this.machine, this.token, "phone_command_state", { id })));
      this.#unanswered.delete(id);
    } catch {
      this.#unanswered.add(id);
      setTimeout(() => { this.retries += 1; }, AGAIN);
    } finally {
      this.#asking.delete(id);
    }
  }

  /** Whether the computer was asked about a run and did not answer. */
  unanswered(id: string): boolean {
    return this.#unanswered.has(id);
  }

  /** Whether the computer is being asked about a run, or will be again
      since it did not answer. */
  asks(id: string): boolean {
    return this.#asking.has(id) || this.#unanswered.has(id);
  }

  /** No computer can say any more what became of it. */
  untold(id: string) {
    this.#set(id, { phase: "unknown" });
  }
}

const stores = new WeakMap<Outbox, Commands>();

/** The commands of a session. They go with what is written to it, as when
    the phone leaves the account. */
export function commandsOf(machine: string, token: string): Commands {
  const box = outboxOf(machine, token);
  let store = stores.get(box);
  if (!store) stores.set(box, store = new Commands(machine, token, box));
  return store;
}

/** Asks after every command whose reply was lost once its computer is
    there, and after those it had each time it comes back, until it answers.
    Lets go of what is kept for a session its computer removed, or of a
    computer that left the account. One that is only away says neither. */
export function followCommands(phone: Phone, list: () => SessionsList | null): () => void {
  let before = new Set<string>();
  return $effect.root(() => {
    $effect(() => {
      const live = list();
      if (!live) return;
      const now = new Set(live.machines.filter((row) => connected(live, row.device) && row.phoneCommands).map((row) => row.device));
      const back = new Set([...now].filter((device) => !before.has(device)));
      before = now;
      for (const { machine, token, commands } of allOutboxes()) {
        if (commands.runs.length === 0 && commands.offers === null && !commands.away?.length) continue;
        const store = commandsOf(machine, token);
        void store.retries;
        const left = live.inAccount && live.relay.state === "connected" && !live.machines.some((row) => row.device === machine);
        const deleted = connected(live, machine) && live.machines.some((row) => row.device === machine && row.removed?.includes(token))
          && !live.sessions.some((row) => row.machine === machine && row.token === token);
        if (left || deleted) untrack(() => store.gone());
        for (const { id, phase, at } of commands.runs) {
          if (phase !== "lost" && !(phase === "taken" && (back.has(machine) || untrack(() => store.unanswered(id))))) continue;
          if (left || Date.now() - at > REMEMBERED) untrack(() => store.untold(id));
          else if (now.has(machine)) untrack(() => void store.ask(phone, id));
        }
      }
    });
  });
}
