/**
 * The approvals of a team's run as the phone reads and answers them, one
 * for each lead. It outlives the pages, so an answer on its way when the
 * app locks, or when the user goes elsewhere, is still followed.
 *
 * An answer goes to the computer once. One whose reply is lost may have
 * been taken, so the run is read again and nothing is sent by itself. What
 * is typed for a waiver is kept with the words written to the lead, which
 * the phone seals.
 */
import { onceOpen } from "./gate.svelte";
import { outboxOf, type Outbox } from "./outbox.svelte";
import { accountPhone, completed, LOCKED, outOfReach, unsure, words, type Phone, type PhoneApprovals, type PhoneApprovalsAllowed, type TeamRunSummary } from "./phone";
import { following } from "./sessions.svelte";
import { open } from "./teamRun";

const AGAIN = 2000;
const UNTOLD = "untold";
const reasonOf = (gate: number) => `reason:${gate}`;

/** One answer to an approval that waits: another round, or a waiver. */
export interface Decision {
  gate: number;
  /** What was on screen as it was given, by the computer's own mark. */
  seen: string;
  /** Why it is waived; null allows another round. */
  reason: string | null;
}

/** An allowed round the lead has not been told of. */
export interface Untold { message: string; text: string }

export class Approvals {
  detail = $state.raw<PhoneApprovals | null>(null);
  /** Why the last read failed. */
  failed = $state<string | null>(null);
  /** The answer on its way. */
  busy = $state.raw<Decision | null>(null);
  /** The answer whose reply never came. */
  lost = $state.raw<Decision | null>(null);
  /** Why an approval's last answer did not go through. */
  problems = $state.raw<Record<number, string>>({});
  /** The approval whose last answer was for work that has changed since, so
      its reason is no longer one for what is there. */
  moved = $state<number | null>(null);
  /** An answer was refused, and the run is not read again yet. */
  behind = $state(false);
  /** Counts the times it is to be read again although the run's revision is the same. */
  again = $state(0);
  /** The approvals settled here, with the revision that still says that
      they wait. */
  #settled = $state.raw<ReadonlyMap<number, string | undefined>>(new Map());
  #asked = 0;
  #laid = 0;
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(readonly machine: string, readonly lead: string, readonly box: Outbox) {}

  /** The run as the sessions list has it. */
  get run(): TeamRunSummary | undefined {
    return following.list?.sessions.find((row) => row.machine === this.machine && row.token === this.lead)?.teamRun;
  }

  /** The approvals that wait for the user, without those just settled. */
  waiting(run: TeamRunSummary) {
    return run.waiting.filter(({ id }) => this.#settled.get(id) !== run.revision);
  }

  /** What is typed to waive an approval, and the mark of the work that was
      on screen as the user chose to waive it. */
  draft(gate: number): { reason: string; seen: string } | null {
    const kept = this.box.approvals[reasonOf(gate)];
    return kept ? { reason: kept[0], seen: kept[1] } : null;
  }

  /** Begins a waiver of the work marked `seen`, with what was typed for the
      approval before. Nothing else sets the mark. */
  begin(gate: number, seen: string) {
    this.#write(gate, this.draft(gate)?.reason ?? "", seen);
    this.forgive(gate);
  }

  /** Keeps what is typed for a waiver that was begun. */
  type(gate: number, reason: string) {
    const draft = this.draft(gate);
    if (draft) this.#write(gate, reason, draft.seen);
  }

  #write(gate: number, reason: string, seen: string) {
    this.box.approvals = { ...this.box.approvals, [reasonOf(gate)]: [reason, seen] };
  }

  #drop(...keys: string[]) {
    if (!keys.some((key) => key in this.box.approvals)) return;
    this.box.approvals = Object.fromEntries(Object.entries(this.box.approvals).filter(([key]) => !keys.includes(key)));
  }

  /** Lets go of what was typed for approvals the run no longer asks for,
      and of a round the lead has no more use of. */
  tidy(run: TeamRunSummary | undefined) {
    const kept = new Set(run?.approvals.filter(open).map(({ id }) => reasonOf(id)));
    if (run === undefined || this.untold(run)) kept.add(UNTOLD);
    this.#drop(...Object.keys(this.box.approvals).filter((key) => !kept.has(key)));
  }

  /** The round of this run its lead is to be told of: while its approval is
      still open and has not asked for yet another. */
  untold(run: TeamRunSummary): Untold | null {
    const kept = this.box.approvals[UNTOLD];
    if (!kept) return null;
    const [message, text, gate, allowed] = kept;
    const of = (approval: { id: number }) => approval.id === Number(gate);
    if (!run.approvals.some((approval) => of(approval) && open(approval))) return null;
    return run.waiting.some((approval) => of(approval) && approval.allowed >= Number(allowed)) ? null : { message, text };
  }

  told() {
    this.#drop(UNTOLD);
  }

  /** Takes a problem away, as the user looks at the approval afresh. */
  forgive(gate: number) {
    if (this.lost?.gate === gate) return;
    this.#problem(gate, null);
  }

  #problem(gate: number, text: string | null, moved = false) {
    if (moved) this.moved = gate;
    else if (this.moved === gate) this.moved = null;
    const { [gate]: _, ...rest } = this.problems;
    this.problems = text === null ? rest : { ...rest, [gate]: text };
  }

  /** Reads the run. `token` is the session on screen, the lead or one of
      its members. */
  async read(phone: Phone, token: string, place: string) {
    const turn = ++this.#asked;
    clearTimeout(this.#timer);
    try {
      const scoped = accountPhone(phone);
      const detail = await onceOpen(() => scoped.conversationCall<PhoneApprovals>(this.machine, token, "phone_approvals", {}));
      if (turn < this.#laid) return;
      this.#laid = turn;
      this.detail = detail;
      this.failed = null;
      this.behind = false;
      this.#found(detail, place);
    } catch (error) {
      if (turn < this.#laid || turn !== this.#asked) return;
      this.failed = words(error);
      this.#timer = setTimeout(() => { this.again += 1; }, AGAIN);
    }
  }

  /** What a read says of the answer whose reply was lost. */
  #found(detail: PhoneApprovals, place: string) {
    const { lost } = this;
    if (lost === null) return;
    this.lost = null;
    const gate = detail.gates.find(({ id }) => id === lost.gate);
    if (gate && open(gate) && gate.atLimit) {
      const moved = gate.seen !== lost.seen;
      this.#problem(lost.gate, moved
        ? `The work has changed, and this still waits for you on ${place}. This is how it stands now.`
        : `This still waits for you on ${place}. Answer it again.`, moved);
      return;
    }
    this.#problem(lost.gate, null);
    this.#settle(lost.gate);
  }

  #settle(gate: number) {
    this.#drop(reasonOf(gate));
    this.#settled = new Map([...this.#settled, [gate, this.run?.revision]]);
  }

  /** Sends an answer, once. Answers whether the computer took it. */
  async decide(phone: Phone, token: string, decision: Decision, place: string): Promise<boolean> {
    if (this.busy !== null || this.lost !== null) return false;
    const { gate, seen, reason } = decision;
    const allowed = this.detail?.gates.find(({ id }) => id === gate)?.allowed ?? 0;
    this.busy = decision;
    this.#problem(gate, null);
    try {
      const scoped = accountPhone(phone);
      if (reason === null) {
        const reply = await scoped.conversationCall<PhoneApprovalsAllowed>(this.machine, token, "phone_approvals_allow_round", { gate, seen });
        if (reply?.told === false) this.box.approvals = { ...this.box.approvals, [UNTOLD]: [reply.message, reply.text, String(gate), String(allowed + 1)] };
      } else {
        await scoped.conversationCall(this.machine, token, "phone_approvals_waive", { gate, seen, reason: reason.trim() });
      }
      this.#settle(gate);
      return true;
    } catch (error) {
      if (completed(error)) {
        this.#settle(gate);
        return true;
      }
      if (unsure(error)) {
        this.lost = decision;
        this.#problem(gate, `No word from ${place} yet. This says how it went once ${place} answers.`);
      } else {
        this.behind = true;
        this.#problem(gate, refusal(error, reason !== null, place), changed(error));
      }
      return false;
    } finally {
      // A read asked for before the answer says how it stood before it.
      this.#laid = ++this.#asked;
      this.busy = null;
      this.again += 1;
    }
  }
}

/** Whether an answer was refused as it was for work that is there no more. */
const changed = (error: unknown) => words(error).includes("has changed");

/** Why an answer was refused, in the page's words. */
export function refusal(error: unknown, waives: boolean, place: string): string {
  const said = words(error);
  const nothing = waives ? "nothing was waived" : "nothing was allowed";
  if (changed(error)) return `The work changed after you opened this, so ${nothing}. This is how it stands now.`;
  if (said.includes("no longer available")) return `This run has ended or its lead is gone from ${place}, so ${nothing}.`;
  if (said.includes("Only a paired phone")) return `${place} takes no answers from this phone, so ${nothing}. Answer on ${place}.`;
  if (said.includes("could not be recorded")) return `${place} could not save your answer, so ${nothing}. Try again.`;
  if (said === LOCKED || said.startsWith("The command answered after Chord locked")) return `Chord was locked, so ${nothing}. Answer again.`;
  if (outOfReach(error)) return `${place} is away, so ${nothing}. Answer when it is back.`;
  return `${nothing.charAt(0).toUpperCase()}${nothing.slice(1)}. ${said.replace(/\bgate\b/gi, "approval")}`;
}

const stores = new WeakMap<Outbox, Approvals>();

/** The approvals of the team that `lead` leads. They go with what is
    written to the lead, as when the phone leaves the account. */
export function approvalsOf(machine: string, lead: string): Approvals {
  const box = outboxOf(machine, lead);
  let store = stores.get(box);
  if (!store) stores.set(box, store = new Approvals(machine, lead, box));
  return store;
}
