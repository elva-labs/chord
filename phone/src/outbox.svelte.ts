/**
 * What the user wrote to a session and its agent has not taken yet, per
 * session: the draft in its composer, the messages on their way, waiting
 * there or not sent, and the start a message has the session make again.
 *
 * It is apart from the conversation on screen, so nothing written is lost
 * when that is read again or left. A message is delivered to the session
 * it was written to wherever the page has gone meanwhile. It is held until
 * an event or the history shows that the agent took it, or the user took it
 * back, so one that could not be sent, or whose run ended before the agent
 * took it, is there again, marked, when its session is opened.
 *
 * Delivery evidence              Next state
 * Run says taken/withdrawn       Settled
 * Run says queued/sent           Held
 * Run says dropped              Dropped, words available
 * History names it by id        Settled, whatever the computer says
 * Computer says given           Settled
 * Computer says held            Held, or sent on where no run is up
 * Computer says let go          Dropped, words available
 * Computer can't tell           Dropped, sent again only by the user
 * History proves taken          Settled
 * Formerly held, full absence   Dropped, never resent automatically
 * Same run and instance         Retry the same id through its receipt ledger
 * Missing/ambiguous history     Ask before sending again
 * Full absence, never held      Retry the same id
 *
 * Connection failures wait for following and retry without a limit, with
 * two seconds between attempts while reachable. Refusals are marked not
 * sent. Unanswered attempts check receipts and history before retrying.
 * Messages go one at a time, in the order written, each once the one
 * before it was answered.
 *
 * Where the answer to a message was lost, it may have got there. Put back
 * and sent again unchanged, it goes under the id it had, which its machine
 * takes once. Nothing is sent after it was put back until the history said
 * what became of it.
 *
 * An answer begun to something the agent asks is kept here too, by its
 * request: what is picked, and the words written. Where the request is
 * settled without it, the words go into the composer.
 *
 * A delayed restore merges saved words with edits already made. Delivery
 * waits for the read and sends saved messages before newer queued ones.
 *
 * Drafts and untaken words are sealed in an account-bound no-backup file.
 * Its independent random key is held by the platform keychain. Request
 * answers remain in memory. An ordinary lock of the phone leaves it as it
 * is, and a message the app refused while locked goes out once it opens.
 * It is cleared when the phone's screen lock is removed and when the phone
 * leaves the account.
 */

import { untrack } from "svelte";
import { Attachments, MADE_ROOM } from "./attachments.svelte";
import { outOfReach, unsure, refused, accountPhone, connected } from "./phone";
import type { Message } from "$lib/conversation.svelte";
import { writtenBefore } from "$lib/instructions";
import { onceOpen } from "./gate.svelte";
import { NO_CONVERSATION, NOT_RUNNING, completed, words, type ConversationMethod, type Phone, type SessionsList } from "./phone";
import type { IntegratedEventBody, IntegratedHistory, IntegratedImage, IntegratedSnapshot } from "./core";

/** What is picked and written so far for something the agent asked. */
export interface AskDraft {
  /** Per question, the options picked and the words written. */
  picked: string[][];
  own: string[];
  /** Per question, whether its answer is one not to show. */
  secret: boolean[];
  /** The words to go with a deny. */
  deny: string;
}

/** A message its agent has not taken. */
export interface Unsent {
  /** When the words were written, in milliseconds. Older copies may omit it. */
  at?: number;
  id: string;
  text: string;
  images: IntegratedImage[];
  /** On its way; with the machine, for the agent to take; not sent, or
      its answer lost; or let go of by a run that had not taken it. */
  state: "waiting" | "sending" | "held" | "failed" | "dropped";
  /** Why it was not sent or not taken. */
  error: string | null;
  /** How many messages of the same words stood in the thread when it was
      written, or were taken since from those before it; -1 where history
      had not been read. */
  alike: number;
  /** It may have got there without the phone having heard so. */
  doubtful: boolean;
  /** The user was asked whether to send it without knowing what became of
      those before it. */
  asked: boolean;
  heldBefore?: boolean;
  missingImages?: boolean;
  /** Its images went to make room for newer ones. */
  released?: boolean;
  run?: string | null;
  instance?: string | null;
}

/** What the computer kept of a message it was sent. */
export type TakenStates = Record<string, "held" | "handing" | "given" | "passed" | "refused" | "unknown">;

/** Where a session's history was read and what waits in its run. */
export interface Read {
  /** What the computer kept of the messages, by id; absent from one that
      keeps nothing. */
  taken?: TakenStates | null;
  /** No run is up to hand over what the computer holds. */
  idle?: boolean;
  partial?: boolean;
  covered?: readonly string[];
  history: IntegratedHistory | null;
  /** The messages that wait, by the snapshot of the run; none without
      one. */
  waiting: IntegratedSnapshot["messages"];
}

/** Why a message is marked that neither the history nor the run has. */
const NOT_TAKEN = "the agent did not take it";
export const MAY_ARRIVE = "The computer didn’t confirm removal. This message may still arrive.";
export const NO_IMAGE = "The image wasn’t saved on this phone.";

/** Why a message is marked that the computer was handing over as it
    stopped, in the computer's words. */
export const CANT_TELL = "Chord stopped just as the message was handed over, and can't tell whether the agent read it";

/** What the computer answers a message with that it had and let go of. */
const LET_GO = "the session let go of that message before the agent took it";

/** Why neither the run nor history can establish the delivery. */
const UNSEEN = "whether the agent took it is not known";

const ASK_AGAIN =
  "an earlier try may have got there, and the history does not say for sure. Put it back and send it to send it anyway";

const UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;

function renumbered(event: IntegratedEventBody, message: Unsent) {
  // A transcript may retain the words but omit any or all attachments.
  if (event.type !== "message" || UUID.test(event.message) || event.text === null) return false;
  return (writtenBefore(event.text)?.rest ?? event.text).trim() === message.text.trim();
}

/** Whether the history has `message` under its own id. */
const named = (history: IntegratedHistory, { id }: Unsent) =>
  history.items.some(({ event }) => event.type === "turnStarted" ? event.messages.includes(id) : event.type === "message" && event.message === id);

/** Whether the history says the agent took `message`: under its id, or,
    where the harness keeps none of the ids it is given and numbers the
    messages itself, by its words, said once more than when it was
    written and than the `ahead` messages of the same words sent before it
    account for. */
function took(history: IntegratedHistory, message: Unsent, ahead = 0): boolean {
  if (named(history, message)) return true;
  const alike = history.items.filter(({ event }) => renumbered(event, message)).length;
  // A local attachment still waiting for its first attempt cannot be
  // another device's picture with the same caption (often no caption).
  if ((message.released || (message.images.length && message.state === "waiting")) && !message.doubtful && !message.heldBefore) return false;
  return message.alike >= 0 && alike > message.alike + ahead;
}

/** Delivery evidence is read in this order; an absent receipt alone proves
    nothing. Of the `ahead` messages of the same words before this one,
    `unclear` may never have got there: words that those would account for
    may then be this one's. */
export function deliveryDecision(message: Unsent, { waiting, history, partial, covered, taken }: Read, sameRun = false, ahead = 0, unclear = 0): "taken" | "held" | "dropped" | "unknown" | "ask" | "retry" {
  const receipt = waiting.find((receipt) => receipt.message === message.id);
  if (receipt?.state === "taken" || receipt?.state === "withdrawn") return "taken";
  if (receipt?.state === "dropped") return "dropped";
  if (receipt !== undefined) return "held";
  // The agent has it, whatever became of it before.
  if (history !== null && named(history, message)) return "taken";
  switch (taken?.[message.id]) {
    case "given": return "taken";
    case "held": case "handing": return "held";
    case "passed": case "refused": return "dropped";
    case "unknown": return "unknown";
  }
  if (history !== null && took(history, message, ahead)) return "taken";
  if (!sameRun && history !== null && message.doubtful && unclear > 0 && took(history, message, ahead - unclear)) return "ask";
  if (partial && (message.heldBefore || message.state === "held")) return covered?.includes(message.id) ? "dropped" : "ask";
  const ambiguous = message.alike < 0 && history?.items.some(({ event }) => renumbered(event, message));
  if (ambiguous) return "ask";
  if (message.heldBefore || message.state === "held") return history !== null && !history.cut ? "dropped" : "ask";
  if (sameRun) return "retry";
  return history === null || history.cut ? "ask" : "retry";
}

const same = (message: Unsent, text: string, images: readonly IntegratedImage[]) =>
  message.text.trim() === text.trim() && (message.missingImages === true || JSON.stringify(message.images) === JSON.stringify(images));

/** The conversation on screen, told what becomes of its messages and of
    the start they share. */
export interface Shown {
  failed(id: string, error: string): void;
  removed?(id: string): void;
  waiting?(id: string): void;
  sending?(id: string): void;
  uncertain?(id: string, error: string): void;
  starting(): void;
  /** The start ended: with a new run, or with none. */
  started(runs: boolean): void;
  /** A message got there that the conversation does not show so. */
  readAgain(): void;
}

/** An answer on its way or taken: never its words, only a digest of them to
    tell by whether an answer seen at the machine is this one. */
export interface AskDelivery { run: string; state: "flight" | "taken" | "unsure"; error: string | null; evidence: string | null; reply: boolean; secrets: number[] }

export class Outbox {
  readonly deliveries = new Map<string, AskDelivery>();
  readonly machine: string;
  readonly token: string;
  /** What is written in the composer. */
  text = $state("");
  readonly attachments = new Attachments((image) => fits(this, [image]));
  get images() { return this.attachments.images; }
  set images(value: IntegratedImage[]) { this.attachments.images = value; }
  /** The session is being started again. */
  starting = $state(false);
  /** The conversation on screen, while the session's is. */
  shown: Shown | null = null;

  #unsent = $state<Unsent[]>([]);
  #wake: ((id?: string) => void) | null = null;
  /** The answers not sent yet, by the request each is for. */
  #asks = new Map<string, AskDraft>();
  /** Messages put back into the composer that may have got there. */
  #doubts: Unsent[] = [];
  /** A snapshot or cached receipt can repeat a refusal after dismissal.
      Only its id survives. The last removal can be undone in memory. */
  #removed = $state<string[]>([]);
  #undo = $state.raw<{ message: Unsent; index: number; timer: ReturnType<typeof setTimeout> | null } | null>(null);
  /** The delivery of the last message written. */
  #last: Promise<void> = Promise.resolve();
  #cleared = false;
  notice = $state<string | null>(null);

  get pending() {
    return this.unsent.length > 0 || this.text !== "" || this.images.length > 0 || this.attachments.needsReattachment;
  }

  constructor(machine: string, token: string) {
    this.machine = machine;
    this.token = token;
  }

  /** The messages not taken, in the order written. */
  get unsent(): readonly Unsent[] {
    return this.#unsent;
  }

  get removed() { return this.#removed; }
  get undoable() { return this.#undo?.timer != null ? this.#undo.message : undefined; }
  get undoImages() { return this.#undo?.message.images ?? []; }

  /** A save can finish after a second removal or a change of account. */
  get pendingRemoval() {
    const undo = this.#undo;
    if (!undo || undo.timer !== null) return null;
    return () => {
      if (this.#undo !== undo) return;
      this.#undo = { ...undo, timer: setTimeout(() => this.#expireUndo(), 5000) };
    };
  }

  #expireUndo() {
    if (this.#undo?.timer != null) clearTimeout(this.#undo.timer);
    this.#undo = null;
  }

  #removing = new Set<string>();

  removing(id: string) { return this.#removing.has(id); }

  /** A lost send reply leaves the computer free to deliver the message.
      Local retries stop even when the withdrawal itself loses its reply.
      A computer that refuses the withdrawal is asked what it has. A message
      already marked as one that may arrive leaves the phone at once. */
  async requestRemoval(phone: Phone, id: string) {
    const message = this.#unsent.find(item => item.id === id);
    if (!message) return;
    const scoped = accountPhone(phone);
    if (message.error === MAY_ARRIVE) {
      const asking = this.#removing.delete(id);
      this.remove(id);
      // The computer may be back since it was last asked.
      if (!asking) await this.#call(scoped, "integrated_withdraw", { message: id }).catch(() => {});
      return;
    }
    if (!(message.state === "waiting" && message.doubtful)) {
      this.remove(id);
      return;
    }
    this.#removing.add(id);
    message.state = "dropped";
    message.error = MAY_ARRIVE;
    this.#wake?.(id);
    void persistNow?.().catch(() => {});
    try {
      await this.#call(scoped, "integrated_withdraw", { message: id });
      if (this.#unsent.includes(message)) this.withdrawn(id);
    } catch (error) {
      const fate = completed(error) ? "dropped"
        : refused(error) ? await this.#fate(scoped, message).catch(() => "unknown" as const) : "unknown";
      if (!this.#unsent.includes(message) || message.error !== MAY_ARRIVE) return;
      if (fate === "dropped") this.withdrawn(id);
      // The computer let go of nothing, and its history may be behind. Put
      // back and sent again, it keeps its id, which is taken once.
      else if (fate === "absent") this.withdrawn(id, true);
      else if (fate === "unknown") this.shown?.uncertain?.(id, MAY_ARRIVE);
      else {
        if (fate === "taken") this.#taken(id);
        else this.#held(message);
        this.shown?.readAgain();
      }
    } finally {
      this.#removing.delete(id);
    }
  }

  /** What receipts and history say of a message whose withdrawal the
      computer refused. */
  async #fate(phone: Phone, message: Unsent): Promise<"taken" | "held" | "dropped" | "absent" | "unknown"> {
    const taken = await this.kept(phone, [message.id]);
    const snapshot = await this.#call<IntegratedSnapshot>(phone, "integrated_snapshot").catch((error) => {
      if (words(error) === NOT_RUNNING) return null;
      throw error;
    });
    const history = await this.#call<IntegratedHistory | null>(phone, "integrated_history").catch((error): IntegratedHistory => {
      if (words(error) === NO_CONVERSATION) return { items: [], cut: false };
      throw error;
    });
    const sameRun = snapshot?.run != null && snapshot.instance != null && snapshot.run === message.run && snapshot.instance === message.instance;
    const next = deliveryDecision(message, { waiting: snapshot?.messages ?? [], history, taken }, sameRun, this.#ahead(message), this.#unclear(message));
    return next === "ask" || next === "unknown" ? "unknown" : next === "retry" ? "absent" : next;
  }

  remove(id: string) {
    const index = this.#unsent.findIndex(message => message.id === id);
    const message = this.#unsent[index];
    if (!message || !(message.state === "dropped" || message.state === "failed" ||
        (message.state === "waiting" && !message.doubtful && !message.heldBefore))) return false;
    this.#expireUndo();
    this.#removed.push(id);
    this.#withdrawals.delete(id);
    this.settle(id);
    this.shown?.removed?.(id);
    this.#undo = { message, index, timer: null };
    if (persistNow) void persistNow().catch(() => {});
    else if (!loadingWords) this.pendingRemoval?.();
    return true;
  }

  undoRemoval(phone: Phone) {
    if (!this.#undo) return;
    const { message, index } = this.#undo;
    this.#expireUndo();
    this.#removed = this.#removed.filter(id => id !== message.id);
    // Give the restored item a new identity. A delivery awaiting the
    // connection for the removed item must not resume alongside this one.
    this.#unsent.splice(index, 0, { ...message });
    const restored = this.#unsent.find(item => item.id === message.id)!;
    if (restored.state === "waiting") {
      if (restored.doubtful) this.#doubts.push(restored);
      const scoped = accountPhone(phone);
      this.#last = this.#last.then(() => this.#deliver(scoped, restored));
    }
    void persistNow?.().catch(() => {});
  }

  /** The answer begun to `request`, or none. */
  ask(request: string): AskDraft | null {
    return this.#asks.get(request) ?? null;
  }

  /** Keeps the answer to `request` as it now stands. */
  keepAsk(request: string, change: Partial<AskDraft>) {
    if (this.#cleared) return;
    const was = this.#asks.get(request) ?? { picked: [], own: [], secret: [], deny: "" };
    const next = { ...was, ...change };
    next.own = next.own.map((text, at) => next.secret[at] ? "" : text);
    next.picked = next.picked.map((picked, at) => next.secret[at] ? [] : picked);
    this.#asks.set(request, next);
  }

  /** The requests an answer is begun to. */
  get asked(): string[] {
    return [...this.#asks.keys()];
  }

  /** Lets go of the answer to `request`, which was taken. */
  answered(request: string) {
    this.#asks.delete(request);
  }

  /** Puts the words written for `request`, which takes no answer any
      more, into the composer. A secret answer goes nowhere. Answers
      whether there were any. */
  wordsBack(request: string): boolean {
    const ask = this.#asks.get(request);
    this.#asks.delete(request);
    if (ask === undefined) return false;
    const words = [...ask.own.filter((_, at) => !ask.secret[at]), ask.deny].map((each) => each.trim()).filter((each) => each !== "");
    if (words.length === 0) return false;
    this.draft(words.join("\n"), []);
    return true;
  }

  /** Puts words and images at the head of the draft. */
  draft(text: string, images: readonly IntegratedImage[]) {
    if (this.#cleared) return;
    this.text = this.text === "" ? text : `${text}\n${this.text}`;
    if (!images.length) return;
    // A pick or another withdrawal may have used space while the computer
    // was answering. Keep the saved outbox within both limits.
    const kept: IntegratedImage[] = [];
    const missed: number[] = [];
    for (const [index, image] of images.entries()) {
      if (fits(this, [...kept, image])) kept.push(image);
      else missed.push(index + 1);
    }
    this.images = [...kept, ...this.images];
    if (kept.length) this.attachments.addedAt = Date.now();
    if (missed.length) {
      this.attachments.failed = true;
      this.attachments.problem = `Couldn’t keep ${missed.length === 1 ? "image" : "images"} ${missed.join(", ")}. The phone’s saved image limit was reached.`;
    }
  }

  /** Puts a message that was not sent, or not taken, back into the
      composer. */
  putBack(message: Message) {
    const here = this.#unsent.find((unsent) => unsent.id === message.id);
    this.settle(message.id);
    this.draft(message.text, message.images);
    if (here?.doubtful || here?.asked) this.#doubts = [...this.#doubts.filter((doubt) => doubt.id !== here.id), here];
  }

  /** How many messages of the same words stand before this one that the
      agent may have taken: each would account for one in the history. */
  #ahead(message: Unsent) {
    const at = this.#unsent.findIndex((item) => item.id === message.id);
    return this.#unsent.slice(0, Math.max(0, at)).filter((item) => item.text.trim() === message.text.trim() &&
      item.state !== "failed" && (item.state !== "dropped" || item.doubtful)).length;
  }

  /** How many of those ahead may never have got there. */
  #unclear(message: Unsent) {
    const at = this.#unsent.findIndex((item) => item.id === message.id);
    return this.#unsent.slice(0, Math.max(0, at)).filter((item) => item.text.trim() === message.text.trim() &&
      item.state !== "failed" && item.doubtful).length;
  }

  /** The agent took the message. The history has it from now on, so it
      counts among the words those after it were written behind. */
  #taken(id: string) {
    const at = this.#unsent.findIndex((message) => message.id === id);
    if (at >= 0) for (const later of this.#unsent.slice(at + 1)) {
      if (later.alike >= 0 && later.text.trim() === this.#unsent[at].text.trim()) later.alike += 1;
    }
    this.settle(id);
  }

  /** The message is no longer kept here. */
  settle(id: string) {
    if (this.#undo?.message.id === id) this.#expireUndo();
    this.#unsent = this.#unsent.filter((message) => message.id !== id);
    this.#doubts = this.#doubts.filter((message) => message.id !== id);
    this.#wake?.(id);
  }

  /** Takes in what an event says of the messages here. Answers whether it
      shows that one marked as not sent got there after all. */
  heard(event: IntegratedEventBody): boolean {
    if (event.type === "turnStarted") {
      for (const id of event.messages) this.#taken(id);
      return false;
    }
    if (event.type !== "message") return false;
    const { message: id, state } = event;
    const message = this.#unsent.find((unsent) => unsent.id === id);
    const failed = message?.state === "failed";
    if (state === "withdrawn") this.withdrawn(id);
    else if (state === "taken") this.#taken(id);
    else if (message !== undefined && state === "dropped") {
      message.state = "dropped";
      message.error = event.error ?? NOT_TAKEN;
      message.doubtful = false;
    } else if (message !== undefined && message.state !== "dropped") this.#held(message);
    // A run that let one go takes the same words under a new id.
    if (state === "dropped" || state === "withdrawn") this.#doubts = this.#doubts.filter((doubt) => doubt.id !== id);
    return failed;
  }

  #withdrawals = new Map<string, { text: string; images: IntegratedImage[] }>();

  withdrawing(message: Pick<Message, "id" | "sender" | "text" | "images">) {
    if (message.sender != null) return true;
    if (!fits(this, message.images, message.id)) return false;
    this.#withdrawals.set(message.id, { text: message.text, images: message.images });
    return true;
  }

  withdrawn(id: string, doubtful = false) {
    if (this.#removed.includes(id)) return;
    const message = this.#unsent.find(item => item.id === id);
    if (message && (this.removing(id) || message.error === MAY_ARRIVE)) {
      message.state = "dropped";
      message.doubtful = doubtful;
      message.error = NOT_TAKEN;
      this.remove(id);
      return;
    }
    const draft = this.#withdrawals.get(id);
    this.#withdrawals.delete(id);
    this.#doubts = this.#doubts.filter((doubt) => doubt.id !== id);
    this.settle(id);
    if (draft) this.draft(draft.text, draft.images);
  }

  #held(message: Unsent) {
    message.state = "held";
    message.error = null;
    message.doubtful = false;
  }

  /** What the computer kept of the messages `ids`, or null where it keeps
      nothing. Fails only where asking again may answer. */
  async kept(phone: Phone, ids: string[]): Promise<TakenStates | null> {
    if (ids.length === 0) return null;
    try {
      const answer = await this.#call<{ states: TakenStates } | null>(phone, "integrated_taken", { messages: ids });
      return answer?.states ?? null;
    } catch (error) {
      if (outOfReach(error) || unsure(error)) throw error;
      if (completed(error)) throw { message: words(error), unsure: true };
      return null;
    }
  }

  /** The messages whose fate the computer may know better than a run's
      receipts and the history. */
  get uncertain(): string[] {
    return this.#unsent.filter((message) => message.state === "held" || message.doubtful).map((message) => message.id);
  }

  /** The computer can't tell whether the agent read it. Only the user sends
      it again, as another message. */
  #cantTell(message: Unsent) {
    message.state = "dropped";
    message.error = CANT_TELL;
    message.doubtful = false;
    message.asked = false;
  }

  /** Sends on the messages `ids`, which wait at the computer with no run to
      take them: the session is started again for them. */
  sendOn(phone: Phone, ids: readonly string[]) {
    const scoped = accountPhone(phone);
    for (const message of this.#unsent.filter((message) => message.state === "held" && ids.includes(message.id))) {
      message.state = "waiting";
      message.doubtful = true;
      message.heldBefore = true;
      this.#doubts = [...this.#doubts.filter((doubt) => doubt.id !== message.id), message];
      this.#last = this.#last.then(() => this.#deliver(scoped, message));
    }
  }

  /** The messages with the machine now. */
  get held(): string[] {
    return this.#unsent.filter((message) => message.state === "held").map((message) => message.id);
  }

  /** The ones of `held` that nothing read accounts for. */
  missing(held: readonly string[], { history, waiting }: Read): string[] {
    return this.#unsent
      .filter((message) => message.state === "held" && held.includes(message.id))
      .filter((message) => !waiting.some((told) => told.message === message.id))
      .filter((message) => history === null || !took(history, message, this.#ahead(message)))
      .map((message) => message.id);
  }

  /** Lets go of the messages the history has, and marks those of `held`
      that neither it nor the run has as not taken. Answers those that wait
      at the computer with no run to take them. */
  reconcile(held: readonly string[], read: Read): string[] {
    const idle: string[] = [];
    for (const message of [...this.#unsent]) {
      const receipt = read.waiting.find((receipt) => receipt.message === message.id);
      const inHistory = read.history !== null && took(read.history, message, this.#ahead(message));
      // A read started before this delivery cannot declare its receipt missing.
      if (receipt === undefined && !inHistory && read.taken?.[message.id] === undefined && !(message.state === "held" && held.includes(message.id))) continue;
      switch (deliveryDecision(message, read, false, this.#ahead(message), this.#unclear(message))) {
        case "taken":
          if (receipt?.state === "withdrawn") this.withdrawn(message.id);
          else this.#taken(message.id);
          break;
        case "held":
          // One on its way is asked about as it goes.
          if (receipt === undefined && (message.state === "waiting" || message.state === "sending")) break;
          this.#held(message);
          if (receipt === undefined && read.idle) idle.push(message.id);
          break;
        case "unknown": this.#cantTell(message); break;
        case "dropped":
          message.state = "dropped";
          message.error = receipt?.error ?? NOT_TAKEN;
          message.doubtful = false;
          break;
        case "ask":
          message.state = "dropped";
          message.error = UNSEEN;
          message.doubtful = true;
          break;
        case "retry": break;
      }
    }
    return idle;
  }

  /** The id to send a message under: the one it had where it was put back
      and is unchanged, and its machine may have it. */
  idFor(text: string, images: readonly IntegratedImage[]): string {
    return this.#doubts.find((doubt) => same(doubt, text, images) && !this.#unsent.some((message) => message.id === doubt.id))?.id ?? crypto.randomUUID();
  }

  /** Delivers a message once those before it were, starting the session
      again first where it runs no process. Resolves once it is sent or
      marked as not sent. */
  send(phone: Phone, id: string, text: string, images: IntegratedImage[], alike: number, prepare?: () => Promise<unknown>): Promise<void> {
    const behind = this.#unsent.some((message) => message.state === "sending" || message.state === "waiting");
    let message: Unsent = { at: Date.now(), id, text, images, state: behind ? "waiting" : "sending", error: null, alike, doubtful: false, asked: false };
    this.#unsent.push(message);
    message = this.#unsent[this.#unsent.length - 1];
    if (behind) this.shown?.waiting?.(id);
    const scoped = accountPhone(phone);
    const last = this.#last.then(async () => {
      await loadingWords;
      if (prepare) {
        try { await prepare(); } catch (error) { this.#fail(message, words(error)); return; }
      }
      await this.#deliver(scoped, message);
    });
    this.#last = last;
    return last;
  }

  async #deliver(phone: Phone, message: Unsent) {
    const waits = () => (message.state === "sending" || message.state === "waiting") && this.#unsent.includes(message);
    // A start that failed before it failed it too.
    if (!waits()) return;
    const { id, text, images } = message;
    const list = await phone.sessions().catch(() => null);
    if (!waits()) return;
    if (list?.inAccount && !connected(list, this.machine)) {
      message.state = "waiting";
      this.shown?.waiting?.(id);
      await this.#whenBack(phone, message);
    }
    for (;;) {
      if (!waits()) return;
      const earlier = this.#unsent.slice(0, this.#unsent.indexOf(message)).find((item) => item.state === "sending" || item.state === "waiting");
      if (earlier) { await this.#deliver(phone, earlier); continue; }
      try {
        if (await this.#gotThere(phone, message)) {
          if (waits()) this.#held(message);
          this.shown?.readAgain();
          return;
        }
        if (!waits()) return;
        if (message.missingImages) {
          message.state = "dropped";
          message.error = NO_IMAGE;
          this.shown?.uncertain?.(id, NO_IMAGE);
          return;
        }
        const params = { message: id, text, images, ...(message.at === undefined ? {} : { written: message.at }) };
        if (message.run === undefined) {
          const snapshot = await this.#call<IntegratedSnapshot>(phone, "integrated_snapshot").catch(() => null);
          if (!waits()) return;
          message.run = snapshot?.run ?? null;
          message.instance = snapshot?.instance ?? null;
        }
        const previouslyDoubtful = message.doubtful;
        message.doubtful = true;
        try { await persistNow?.(); }
        catch { /* The in-memory delivery remains available when sealing fails. */ }
        if (!waits()) return;
        message.state = "sending";
        this.shown?.sending?.(id);
        try {
          await this.#call(phone, "integrated_send", params).catch((error) => { if (outOfReach(error) && !previouslyDoubtful) message.doubtful = false; throw error; });
        } catch (error) {
          if (words(error) !== NOT_RUNNING) throw error;
          message.doubtful = previouslyDoubtful;
          await this.#startAgain(phone);
          if (!waits()) return;
          const snapshot = await this.#call<IntegratedSnapshot>(phone, "integrated_snapshot").catch(() => null);
          if (!waits()) return;
          message.run = snapshot?.run ?? null;
          message.instance = snapshot?.instance ?? null;
          message.doubtful = true;
          try { await persistNow?.(); } catch { /* Sending remains available when a save fails. */ }
          if (!waits()) return;
          await this.#call(phone, "integrated_send", params);
        }
        if (waits()) this.#held(message);
        return;
      } catch (error) {
        if (!waits()) return;
        const why = words(error);
        if (outOfReach(error) || unsure(error)) {
          if (unsure(error) && message.doubtful) this.#doubts = [...this.#doubts.filter((doubt) => doubt.id !== id), message];
          message.state = "waiting";
          this.shown?.waiting?.(id);
          await this.#whenBack(phone, message);
          continue;
        }
        if (why === "that message was sent already" || why === `message ${id} was sent already`) {
          this.#held(message);
          this.shown?.readAgain();
        } else if (why === CANT_TELL || why === LET_GO) {
          if (why === CANT_TELL) this.#cantTell(message);
          else this.#letGo(message);
          this.shown?.uncertain?.(id, message.error!);
        } else this.#fail(message, why);
        return;
    }
    }
  }
  #letGo(message: Unsent) {
    message.state = "dropped";
    message.error = NOT_TAKEN;
    message.doubtful = false;
  }

  /** Waits for following to report the machine, spacing failures while up. */
  async #whenBack(phone: Phone, message: Unsent) {
    await new Promise<void>((resolve) => {
      let timer: ReturnType<typeof setTimeout> | null = null;
      let stop = () => {};
      let gateStop = () => {};
      let done = false;
      const finish = () => {
        if (done) return;
        done = true;
        if (timer !== null) clearTimeout(timer);
        stop();
        gateStop();
        this.#wake = null;
        resolve();
      };
      this.#wake = (id) => { if (id === undefined || id === message.id) finish(); };
      const check = (list: import("./phone").SessionsList) => {
        const up = connected(list, this.machine);
        if (!up && timer !== null) { clearTimeout(timer); timer = null; }
        if (up && timer === null) timer = setTimeout(finish, 2000);
      };
      void phone.onGate((view) => {
        if (view.state === "open" && !done) void phone.sessions().then(check).catch(() => {});
      }).then((stop) => { gateStop = stop; if (done) stop(); });
      void phone.onSessions(check).then((unlisten) => {
        stop = unlisten;
        if (done) stop();
        else void phone.sessions().then(check).catch(() => {});
      });
    });
  }

  #fail(message: Unsent, why: string) {
    if (message.asked) {
      message.state = "dropped";
      message.error = why;
      this.shown?.uncertain?.(message.id, why);
      return;
    }
    message.state = "failed";
    message.error = why;
    this.shown?.failed(message.id, why);
  }

  /** Reads what became of the messages put back that may have got there.
      Answers whether `message` is one of them and did. Where the machine
      answers and its history cannot be read, the user is asked once
      whether to send `message` anyway. */
  async #gotThere(phone: Phone, message: Unsent): Promise<boolean> {
    const doubts = this.#doubts.filter((doubt) => doubt.id === message.id || !this.#unsent.some((pending) => pending.id === doubt.id));
    const settled = () => (this.#doubts = this.#doubts.filter((doubt) => !doubts.includes(doubt)));
    if (doubts.every((doubt) => doubt.asked)) {
      settled();
      return false;
    }
    let run: string | null = null;
    let instance: string | null = null;
    const waiting = async () => {
      try {
        const snapshot = await this.#call<IntegratedSnapshot>(phone, "integrated_snapshot");
        run = snapshot.run ?? null;
        instance = snapshot.instance ?? null;
        return snapshot.messages;
      } catch (error) {
        if (words(error) === NOT_RUNNING) return [];
        throw error;
      }
    };
    // The run first: what it has no longer is in the history by then.
    const waits = await waiting();
    if (waits.some((receipt) => receipt.message === message.id && (receipt.state === "taken" || receipt.state === "withdrawn"))) {
      if (waits.some((receipt) => receipt.message === message.id && receipt.state === "withdrawn")) this.withdrawn(message.id);
      else this.#taken(message.id);
      this.#doubts = this.#doubts.filter((doubt) => doubt.id !== message.id);
      return true;
    }
    if (waits.some((receipt) => receipt.message === message.id && receipt.state !== "dropped" && receipt.state !== "withdrawn")) {
      this.#doubts = this.#doubts.filter((doubt) => doubt.id !== message.id);
      return true;
    }
    const taken = await this.kept(phone, doubts.map((doubt) => doubt.id));
    const own = taken?.[message.id];
    // Its run is over and it waits for the next one, which its machine then
    // hands it to: sent again, it has the session started.
    if (own === "held" || own === "handing") {
      if (run === null) return false;
      this.#doubts = this.#doubts.filter((doubt) => doubt.id !== message.id);
      return true;
    }
    let history: IntegratedHistory | null = null;
    try {
      history = await this.#call<IntegratedHistory | null>(phone, "integrated_history");
    } catch (error) {
      if (words(error) !== NO_CONVERSATION) {
        if (outOfReach(error) || unsure(error)) throw error;
        // Fails where the machine is away, and the doubts stay.
        await waiting();
        settled();
        message.asked = true;
        throw { message: ASK_AGAIN };
      }
    }
    if (message.error === MAY_ARRIVE) return true;
    const sameRun = run !== null && instance !== null && run === message.run && instance === message.instance;
    const decisions = doubts.map((doubt) => ({ doubt, next: deliveryDecision(doubt, { waiting: waits, history, taken }, sameRun && doubt.id === message.id, this.#ahead(doubt), this.#unclear(doubt)) }));
    for (const { doubt, next } of decisions) if (next === "taken") this.#taken(doubt.id);
    const got = decisions.filter(({ next }) => next === "taken" || next === "held").map(({ doubt }) => doubt);
    settled();
    if (got.some((doubt) => doubt.id === message.id)) return true;
    const next = decisions.find(({ doubt }) => doubt.id === message.id)?.next;
    if (next === "dropped" || next === "unknown") {
      if (next === "unknown") this.#cantTell(message);
      else this.#letGo(message);
      this.shown?.uncertain?.(message.id, message.error!);
      return true;
    }
    if (decisions.some(({ next }) => next === "ask")) {
      message.asked = true;
      throw { message: ASK_AGAIN };
    }
    if (got.length > 0) this.shown?.readAgain();
    return false;
  }

  #call<T>(phone: Phone, method: ConversationMethod, params: Record<string, unknown> = {}): Promise<T> {
    return onceOpen(() => {
      if (this.#cleared) return Promise.reject({ message: "What was written is no longer kept." });
      return phone.conversationCall<T>(this.machine, this.token, method, params);
    }).catch((error) => {
      if (completed(error)) {
        if (method === "integrated_send") return undefined as T;
        // These are the destination we supplied, never a suppressed result.
        if (method === "sessions_held_resume") return { machine: this.machine, token: this.token } as T;
      }
      throw error;
    });
  }

  /** Starts the session again from its conversation. Where that fails, the
      messages that wait for it are not sent either, so none goes ahead of
      one written before it. */
  async #startAgain(phone: Phone): Promise<void> {
    this.starting = true;
    this.shown?.starting();
    let runs = false;
    try {
      const started = await this.#call<{ machine: string; token: string }>(phone, "sessions_held_resume");
      if (started.machine !== this.machine || started.token !== this.token)
        throw { message: "Another session was started." };
      runs = true;
    } catch (error) {
      if (!outOfReach(error) && !unsure(error))
        for (const message of this.#unsent) if (message.state === "sending" || message.state === "waiting") this.#fail(message, words(error));
      throw error;
    } finally {
      this.starting = false;
      this.shown?.started(runs);
    }
  }

  /** Tracks edits without encoding large attachments on each keystroke. */
  edited() {
    void this.text;
    void this.attachments.needsReattachment;
    for (const message of this.#unsent) {
      void message.state; void message.error; void message.doubtful; void message.asked;
    }
  }

  /** Track attachment edits separately from typing so a new pick, removal
      or change of ownership goes to disk immediately. */
  imageState() {
    return [...(this.attachments.needsReattachment ? [this] : []), ...this.images,
      ...this.#unsent.flatMap((message) => message.images.length ? [message.id, ...message.images] : [])];
  }

  /** A retry record carries evidence only. Its pictures belong to the
      draft or the pending message and disappear when that owner goes. */
  saved() {
    const doubts = this.#doubts.map((message) => ({
      ...message, images: [] as IntegratedImage[], missingImages: message.missingImages || message.images.length > 0,
    }));
    return { machine: this.machine, token: this.token, text: this.text, images: this.images,
      ...(this.#removed.length ? { removed: this.#removed } : {}),
      ...(this.images.length ? { addedAt: this.attachments.addedAt } : {}),
      ...(this.attachments.released ? { released: true } : {}),
      missingImages: this.attachments.needsReattachment, unsent: this.#unsent, doubts };
  }

  /** Who holds images here, without the message `moving`. What the user can
      still undo has no way to let go of them. */
  holders(moving?: string): Holder[] {
    const draft = { at: this.attachments.addedAt, images: this.images, release: () => this.attachments.release() };
    const messages = this.#unsent.filter((message) => message.id !== moving)
      .map((message) => ({ at: message.at ?? 0, images: message.images, release: () => this.#release(message) }));
    return [draft, ...messages, { at: 0, images: this.undoImages, release: null }].filter(({ images }) => images.length > 0);
  }

  /** Lets go of a message's images. It cannot go without them. */
  #release(message: Unsent) {
    message.heldBefore ||= message.state === "held";
    message.doubtful ||= message.state === "held" || message.state === "sending";
    message.images = [];
    message.missingImages = true;
    message.released = true;
    message.state = "dropped";
    message.error = MADE_ROOM;
    this.#wake?.(message.id);
    this.shown?.uncertain?.(message.id, MADE_ROOM);
  }

  forgetImages() {
    this.#expireUndo();
    this.attachments.clear();
    this.notice = null;
    this.#withdrawals.clear();
    for (const message of [...this.#unsent, ...this.#doubts]) {
      if (!message.images.length) continue;
      message.images = [];
      message.missingImages = true;
      message.state = "dropped";
      message.error = "Session gone. Its images were removed.";
    }
    this.#wake?.();
  }

  /** Restores words and checks uncertain deliveries before any retry. */
  restore(phone: Phone, saved: ReturnType<Outbox["saved"]>) {
    this.text = [saved.text, this.text].filter((text) => text !== "").join("\n");
    const pending = [...this.#unsent];
    this.images = [...saved.images, ...this.images];
    for (const image of this.images.slice(0, saved.images.length)) confirmed.add(image);
    this.attachments.addedAt ||= saved.addedAt ?? 0;
    if (saved.released) this.attachments.released = true;
    if (saved.missingImages) this.attachments.failed = true;
    this.#removed = [...new Set([...(saved.removed ?? []), ...this.#removed])];
    const omitted = new Set(this.#removed);
    for (const message of saved.unsent) {
      if (!message.released && !message.text.trim() && !message.images.some(image => image.data)) omitted.add(message.id);
    }
    this.#doubts = [...saved.doubts.filter(item => !omitted.has(item.id) && !this.#doubts.some(live => live.id === item.id)), ...this.#doubts];
    const remaining = saved.unsent.filter(item => !omitted.has(item.id));
    const restored = remaining.filter((saved) => !pending.some((live) => live.id === saved.id)).map((message) => {
      if (message.released && message.state === "dropped") return message;
      if (message.missingImages && message.state !== "held") return { ...message, state: "dropped" as const, error: NO_IMAGE, doubtful: true };
      if (message.state === "sending" || message.state === "waiting" || message.state === "held") {
        return { ...message, state: "waiting" as const, doubtful: message.doubtful || message.state === "held", heldBefore: message.state === "held" || message.heldBefore };
      }
      return message;
    });
    const merged = new Map([...restored, ...pending].map((message) => [message.id, message]));
    const order = new Set([...remaining, ...pending].map((message) => message.id));
    this.#unsent = [...order].map((id) => merged.get(id)!);
    this.#wake?.();
    const scoped = accountPhone(phone);
    for (const message of this.#unsent.filter((message) => restored.some((saved) => saved.id === message.id))) {
      if (message.state !== "waiting") continue;
      if (message.doubtful) {
        this.#doubts = [...this.#doubts.filter(doubt => doubt.id !== message.id), message];
      }
      this.#last = this.#last.then(() => this.#deliver(scoped, message));
    }
  }

  /** Forgets all of it. A message on its way is sent no more. */
  clear() {
    this.#expireUndo();
    this.#removed = [];
    this.#cleared = true;
    this.#wake?.();
    this.#unsent = [];
    this.#doubts = [];
    this.#asks.clear();
    this.#withdrawals.clear();
    this.deliveries.clear();
    this.text = "";
    this.attachments.clear();
  }
}

/** The budget counts the base64 strings as they appear in the sealed file. */
const MAX_IMAGES = 12;
const MAX_DATA = 8 * 1024 * 1024;
interface Holder { at: number; images: readonly IntegratedImage[]; release: (() => void) | null }

/** Whether `extra` fits beside every image kept. Where it does not, the
    oldest images of sessions their computers no longer list make room,
    and only where that is enough. */
function fits(owner: Outbox, extra: readonly IntegratedImage[], moving?: string) {
  let count = 0;
  let bytes = 0;
  const add = (images: readonly IntegratedImage[], sign = 1) => {
    count += sign * images.length;
    for (const image of images) bytes += sign * image.data.length;
  };
  const within = () => count <= MAX_IMAGES && bytes <= MAX_DATA;
  add(extra);
  const spare: Holder[] = [];
  for (const box of new Set([...boxes.values(), owner])) {
    const holders = box.holders(box === owner ? moving : undefined);
    for (const { images } of holders) add(images);
    if (box !== owner && unlisted(box)) spare.push(...holders.filter(({ release }) => release !== null));
  }
  const going: Holder[] = [];
  for (const holder of spare.sort((a, b) => a.at - b.at)) {
    if (within()) break;
    add(holder.images, -1);
    going.push(holder);
  }
  if (!within()) return false;
  for (const { release } of going) release?.();
  return true;
}

/** The sessions as last told, for whether one is still there. */
let listed: (() => SessionsList | null) | null = null;

/** A connected computer does not list the session. One that is away says
    nothing of its sessions. */
function unlisted({ machine, token }: Outbox) {
  const list = listed?.();
  return !!list?.inAccount && connected(list, machine) &&
    !list.sessions.some((row) => row.machine === machine && row.token === token);
}

const boxes = new Map<string, Outbox>();
const confirmed = new WeakSet<IntegratedImage>();
// A last save across locking must finish before the next unlock writes.
let writes = Promise.resolve();
let revision = $state(0);

/** What was written to the session `token` of `machine`. */
export function outboxOf(machine: string, token: string): Outbox {
  const key = JSON.stringify([machine, token]);
  let box = boxes.get(key);
  if (box === undefined) {
    box = new Outbox(machine, token);
    boxes.set(key, box);
    queueMicrotask(() => { revision += 1; });
  }
  return box;
}

/** Forgets what was written to every session. */
export function clearOutboxes() {
  for (const box of boxes.values()) box.clear();
  boxes.clear();
  loaded = false;
  finishLoading?.();
  finishLoading = null;
  loadingWords = null;
  outgoing.ready = false;
  outgoing.error = null;
  revision = untrack(() => revision + 1);
}

export const outgoing = $state({ ready: false, error: null as string | null });
let loaded = false;
let loadingWords: Promise<void> | null = null;
let finishLoading: (() => void) | null = null;
let persistNow: (() => Promise<void>) | null = null;

export function savedOutboxes() {
  void revision;
  return JSON.stringify({ version: 1, boxes: [...boxes.values()].map((box) => box.saved()) });
}

/** How many reads of the saved words may fail before messages go without
    them. Reading goes on, and nothing is saved until it succeeds. */
const READS_BEFORE_SENDING = 3;

/** Loads sealed words before editing, then writes after a pause and on background. */
export function followOutgoing(phone: Phone, list?: () => SessionsList | null): () => void {
  const scoped = accountPhone(phone);
  const sessions = list ?? null;
  listed = sessions;
  let stopped = false;
  if (!loaded && loadingWords === null) loadingWords = new Promise<void>((resolve) => { finishLoading = resolve; });
  let dispose = () => {};
  let timer: ReturnType<typeof setTimeout> | null = null;
  let tracked = false;
  let previous: unknown[] = [];
  let failedReads = 0;
  let checkpoint: ReturnType<typeof setTimeout> | null = null;
  let retryRemoval: ReturnType<typeof setTimeout> | null = null;

  const flush = () => {
    if (!loaded || stopped) return Promise.resolve();
    if (timer !== null) clearTimeout(timer);
    timer = null;
    if (checkpoint !== null) clearTimeout(checkpoint);
    checkpoint = null;
    if (retryRemoval !== null) clearTimeout(retryRemoval);
    retryRemoval = null;
    const words = untrack(savedOutboxes);
    const drafts = untrack(() => [...boxes.values()].map(box => ({ box, images: box.images, removed: box.pendingRemoval })));
    const write = writes.then(async () => {
      try {
        await scoped.outgoing?.(words);
        if (!stopped) {
          outgoing.error = null;
          for (const { box, images, removed } of drafts) {
            removed?.();
            for (const image of images) confirmed.add(image);
            box.notice = null;
          }
        }
      } catch (error) {
        for (const { box, images } of drafts) {
          if (stopped || images !== box.images) continue;
          const missing = images.flatMap((image, index) => confirmed.has(image) ? [] : [index + 1]);
          box.notice = missing.length === 0 ? null
            : `${missing.length === 1 ? "Image" : "Images"} ${missing.join(", ")} could not be saved. Keep Chord open to send.`;
        }
        throw error;
      }
    });
    writes = write.catch(() => {
      if (stopped) return;
      if (drafts.some(({ box }) => box.pendingRemoval)) {
        outgoing.error = "Couldn’t save the removal. Keep Chord open while it tries again.";
        retryRemoval ??= setTimeout(() => void flush().catch(() => {}), 2000);
      } else {
        outgoing.error = "What is written could not be kept on this phone. Keep Chord open and try again.";
      }
    });
    return write;
  };
  const hidden = () => { if (document.visibilityState === "hidden") void flush().catch(() => {}); };
  const load = async () => {
    try {
      if (!loaded && scoped.outgoing) {
        const words = await scoped.outgoing();
        if (stopped) return;
        if (words !== null) {
          const saved = JSON.parse(words) as { version: number; boxes: ReturnType<Outbox["saved"]>[] };
          if (saved.version !== 1 || !Array.isArray(saved.boxes)) throw new Error("Unknown saved words");
          for (const box of saved.boxes) outboxOf(box.machine, box.token).restore(scoped, box);
        }
      }
    } catch {
      outgoing.ready = true;
      outgoing.error = "The saved words could not be read. Trying again…";
      failedReads += 1;
      if (failedReads >= READS_BEFORE_SENDING) finishLoading?.();
      if (!stopped) timer = setTimeout(() => void load(), 2000);
      return;
    }
    if (stopped) return;
    loaded = true;
    finishLoading?.();
    finishLoading = null;
    loadingWords = null;
    persistNow = flush;
    outgoing.ready = true;
    dispose = $effect.root(() => {
      $effect(() => {
        void revision;
        const live = list?.();
        for (const box of boxes.values()) {
          if (live?.inAccount && connected(live, box.machine) &&
              live.machines.some(row => row.device === box.machine && row.removed?.includes(box.token)) &&
              !live.sessions.some(row => row.machine === box.machine && row.token === box.token)) {
            untrack(() => box.forgetImages());
          }
        }
      });
      $effect(() => {
        void revision;
        for (const box of boxes.values()) box.edited();
        tracked = true;
        const images = [...boxes.values()].flatMap(box => box.imageState());
        const changed = images.length !== previous.length || images.some((item, index) => previous[index] !== item);
        previous = images;
        if (changed) {
          void flush().catch(() => {});
          return;
        }
        if (timer !== null) clearTimeout(timer);
        timer = setTimeout(() => void flush().catch(() => {}), 300);
        checkpoint ??= setTimeout(() => void flush().catch(() => {}), 3000);
      });
    });
    document.addEventListener("visibilitychange", hidden);
  };
  void load();
  return () => {
    if (loaded && tracked) void flush().catch(() => {});
    persistNow = null;
    if (listed === sessions) listed = null;
    stopped = true;
    dispose();
    document.removeEventListener("visibilitychange", hidden);
    if (timer !== null) clearTimeout(timer);
    if (checkpoint !== null) clearTimeout(checkpoint);
  };
}

/** Sessions whose words still need the person, even when absent from the list. */
export function pendingOutboxes() {
  void revision;
  return [...boxes.values()].filter((box) => box.pending);
}
