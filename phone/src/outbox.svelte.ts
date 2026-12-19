import { untrack } from "svelte";
import { outOfReach, unsure, accountPhone } from "./phone";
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
 * Drafts and untaken messages are sealed in the platform keychain. Request
 * answers remain in memory. An ordinary lock of the phone leaves it as it
 * is, and a message the app refused while locked goes out once it opens.
 * It is cleared when the phone's screen lock is removed and when the phone
 * leaves the account.
 */

import type { Message } from "$lib/conversation.svelte";
import { onceOpen } from "./gate.svelte";
import { NO_CONVERSATION, NOT_RUNNING, completed, words, type ConversationMethod, type Phone } from "./phone";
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
  id: string;
  text: string;
  images: IntegratedImage[];
  /** On its way; with the machine, for the agent to take; not sent, or
      its answer lost; or let go of by a run that had not taken it. */
  state: "waiting" | "sending" | "held" | "failed" | "dropped";
  /** Why it was not sent or not taken. */
  error: string | null;
  /** How many messages of the same words stood in the thread when it was
      written; -1 where history had not been read. */
  alike: number;
  /** It may have got there without the phone having heard so. */
  doubtful: boolean;
  /** The user was asked whether to send it without knowing what became of
      those before it. */
  asked: boolean;
}

/** Where a session's history was read and what waits in its run. */
export interface Read {
  history: IntegratedHistory | null;
  /** The messages that wait, by the snapshot of the run; none without
      one. */
  waiting: IntegratedSnapshot["messages"];
}

/** Why a message is marked that neither the history nor the run has. */
const NOT_TAKEN = "the agent did not take it";

/** Why one is marked where the history could not be read. */
const UNSEEN = "the history could not be read, so whether the agent took it is not known";

const ASK_AGAIN =
  "an earlier try may have got there, and the history does not say for sure. Put it back and send it to send it anyway";

const UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;

/** Whether the history says the agent took `message`: under its id, or,
    where the harness keeps none of the ids it is given and numbers the
    messages itself, by its words, said once more than when it was
    written. */
function took(history: IntegratedHistory, message: Unsent): boolean {
  let alike = 0;
  for (const { event } of history.items) {
    if (event.type === "turnStarted" && event.messages.includes(message.id)) return true;
    if (event.type !== "message") continue;
    if (event.message === message.id) return true;
    if (!UUID.test(event.message) && event.text?.trim() === message.text.trim()) alike += 1;
  }
  return message.alike >= 0 && alike > message.alike;
}

const same = (message: Unsent, text: string, images: readonly IntegratedImage[]) =>
  message.text.trim() === text.trim() && JSON.stringify(message.images) === JSON.stringify(images);

/** The conversation on screen, told what becomes of its messages and of
    the start they share. */
export interface Shown {
  failed(id: string, error: string): void;
  waiting?(id: string): void;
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
  images = $state<IntegratedImage[]>([]);
  /** The session is being started again. */
  starting = $state(false);
  /** The conversation on screen, while the session's is. */
  shown: Shown | null = null;

  #unsent = $state<Unsent[]>([]);
  #wake: (() => void) | null = null;
  /** The answers not sent yet, by the request each is for. */
  #asks = new Map<string, AskDraft>();
  /** Messages put back into the composer that may have got there. */
  #doubts: Unsent[] = [];
  /** The delivery of the last message written. */
  #last: Promise<void> = Promise.resolve();
  #cleared = false;
  notice = $state<string | null>(null);
  #draftImagesMissing = false;

  constructor(machine: string, token: string) {
    this.machine = machine;
    this.token = token;
  }

  /** The messages not taken, in the order written. */
  get unsent(): readonly Unsent[] {
    return this.#unsent;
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
    this.images = [...images, ...this.images];
  }

  /** Puts a message that was not sent, or not taken, back into the
      composer. */
  putBack(message: Message) {
    this.draft(message.text, message.images);
    const here = this.#unsent.find((unsent) => unsent.id === message.id);
    this.settle(message.id);
    if (here?.doubtful || here?.asked) this.#doubts = [...this.#doubts.filter((doubt) => doubt.id !== here.id), here];
  }

  /** The agent took the message, or the user took it back. */
  settle(id: string) {
    this.#unsent = this.#unsent.filter((message) => message.id !== id);
    this.#wake?.();
  }

  /** Takes in what an event says of the messages here. Answers whether it
      shows that one marked as not sent got there after all. */
  heard(event: IntegratedEventBody): boolean {
    if (event.type === "turnStarted") {
      for (const id of event.messages) this.settle(id);
      return false;
    }
    if (event.type !== "message") return false;
    const { message: id, state } = event;
    const message = this.#unsent.find((unsent) => unsent.id === id);
    const failed = message?.state === "failed";
    if (state === "taken" || state === "withdrawn") this.settle(id);
    else if (message !== undefined && state === "dropped") {
      message.state = "dropped";
      message.error = event.error ?? NOT_TAKEN;
      message.doubtful = false;
    } else if (message !== undefined && message.state !== "dropped") this.#held(message);
    // A run that let one go takes the same words under a new id.
    if (state === "dropped" || state === "withdrawn") this.#doubts = this.#doubts.filter((doubt) => doubt.id !== id);
    return failed;
  }

  #held(message: Unsent) {
    message.state = "held";
    message.error = null;
    message.doubtful = false;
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
      .filter((message) => history === null || !took(history, message))
      .map((message) => message.id);
  }

  /** Lets go of the messages the history has, and marks those of `held`
      that neither it nor the run has as not taken. */
  reconcile(held: readonly string[], read: Read) {
    const missing = this.missing(held, read);
    for (const message of [...this.#unsent]) {
      const receipt = read.waiting.find((told) => told.message === message.id);
      if (receipt?.state === "taken") this.settle(message.id);
      else if (receipt?.state === "dropped") {
        message.state = "dropped";
        message.error = receipt.error;
        message.doubtful = false;
      } else if (receipt !== undefined) this.#held(message);
      else if (read.history !== null && took(read.history, message)) this.settle(message.id);
      else if (missing.includes(message.id)) {
        message.state = "dropped";
        message.error = read.history === null ? UNSEEN : NOT_TAKEN;
        message.doubtful = read.history === null;
      }
    }
  }

  /** The id to send a message under: the one it had where it was put back
      and is unchanged, and its machine may have it. */
  idFor(text: string, images: readonly IntegratedImage[]): string {
    return this.#doubts.find((doubt) => same(doubt, text, images))?.id ?? crypto.randomUUID();
  }

  /** Delivers a message once those before it were, starting the session
      again first where it runs no process. Resolves once it is sent or
      marked as not sent. */
  send(phone: Phone, id: string, text: string, images: IntegratedImage[], alike: number): Promise<void> {
    this.#draftImagesMissing = false;
    this.notice = null;
    let message: Unsent = { id, text, images, state: "sending", error: null, alike, doubtful: false, asked: false };
    this.#unsent.push(message);
    message = this.#unsent[this.#unsent.length - 1];
    const scoped = accountPhone(phone);
    const last = this.#last.then(() => this.#deliver(scoped, message));
    this.#last = last;
    return last;
  }

  async #deliver(phone: Phone, message: Unsent) {
    const waits = () => (message.state === "sending" || message.state === "waiting") && this.#unsent.includes(message);
    // A start that failed before it failed it too.
    if (!waits()) return;
    const { id, text, images } = message;
    const list = await phone.sessions().catch(() => null);
    if (list?.inAccount && !list.machines.some((machine) => machine.device === this.machine && machine.follows === "held")) {
      message.state = "waiting";
      this.shown?.waiting?.(id);
      await this.#whenBack(phone);
    }
    for (;;) {
    if (!waits()) return;
    try {
      if (await this.#gotThere(phone, message)) {
        if (waits()) this.#held(message);
        this.shown?.readAgain();
        return;
      }
      if (!waits()) return;
      const params = { message: id, text, images };
      message.doubtful = true;
      try { await persistNow?.(); }
      catch { message.state = "waiting"; this.shown?.waiting?.(id); await this.#whenBack(phone); continue; }
      if (!waits()) return;
      try {
        await this.#call(phone, "integrated_send", params);
      } catch (error) {
        if (words(error) !== NOT_RUNNING) throw error;
        await this.#startAgain(phone);
        if (!waits()) return;
        await this.#call(phone, "integrated_send", params);
      }
      if (waits()) this.#held(message);
      return;
    } catch (error) {
      if (!waits()) return;
      const why = words(error);
      if (outOfReach(error) || unsure(error)) {
        if (outOfReach(error)) message.doubtful = false;
        if (unsure(error)) this.#doubts = [...this.#doubts.filter((doubt) => doubt.id !== id), message];
        message.state = "waiting";
        this.shown?.waiting?.(id);
        await this.#whenBack(phone);
        continue;
      }
      if (why === `message ${id} was sent already`) {
        this.#held(message);
        this.shown?.readAgain();
      } else this.#fail(message, why);
      return;
    }
    }
  }

  /** Waits for following to report the machine, spacing failures while up. */
  async #whenBack(phone: Phone) {
    await new Promise<void>((resolve) => {
      let timer: ReturnType<typeof setTimeout> | null = null;
      let stop = () => {};
      let done = false;
      const finish = () => {
        if (done) return;
        done = true;
        if (timer !== null) clearTimeout(timer);
        stop();
        this.#wake = null;
        resolve();
      };
      this.#wake = finish;
      const check = (list: import("./phone").SessionsList) => {
        const up = list.machines.some((machine) => machine.device === this.machine && machine.follows === "held");
        if (!up && timer !== null) { clearTimeout(timer); timer = null; }
        if (up && timer === null) timer = setTimeout(finish, 2000);
      };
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
    const doubts = this.#doubts;
    const settled = () => (this.#doubts = this.#doubts.filter((doubt) => !doubts.includes(doubt)));
    if (doubts.every((doubt) => doubt.asked)) {
      settled();
      return false;
    }
    const waiting = async () => {
      try {
        return (await this.#call<IntegratedSnapshot>(phone, "integrated_snapshot")).messages;
      } catch (error) {
        if (words(error) === NOT_RUNNING) return [];
        throw error;
      }
    };
    // The run first: what it has no longer is in the history by then.
    const waits = await waiting();
    if (waits.some((receipt) => receipt.message === message.id)) {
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
    const got = doubts.filter(
      (doubt) => waits.some((told) => told.message === doubt.id) || (history !== null && took(history, doubt)),
    );
    settled();
    if (got.some((doubt) => doubt.id === message.id)) return true;
    const uncounted = doubts.some((doubt) => doubt.alike < 0 && !got.includes(doubt) && history?.items.some(({ event }) =>
      event.type === "message" && !UUID.test(event.message) && event.text?.trim() === doubt.text.trim()));
    if (uncounted || ((history === null || history.cut) && doubts.some((doubt) => !got.includes(doubt)))) {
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
    void this.images.length;
    for (const message of this.#unsent) {
      void message.state; void message.error; void message.doubtful; void message.asked;
    }
  }

  /** The durable words exclude all answers to requests. */
  saved(images: (images: IntegratedImage[]) => IntegratedImage[]) {
    const keep = (message: Unsent) => {
      const kept = images(message.images);
      if (kept.length !== message.images.length) this.notice = "Some images are too large to keep after Chord closes. The text is kept; attach those images again after reopening.";
      return { ...message, images: kept, missingImages: kept.length !== message.images.length };
    };
    const kept = images(this.images);
    if (this.images.length > 0) this.#draftImagesMissing = false;
    if (kept.length !== this.images.length) this.notice = "Some images are too large to keep after Chord closes. The text is kept; attach those images again after reopening.";
    return { machine: this.machine, token: this.token, text: this.text, images: kept,
      missingImages: this.#draftImagesMissing || kept.length !== this.images.length, unsent: this.#unsent.map(keep), doubts: this.#doubts.map(keep) };
  }

  /** Restores words and checks uncertain deliveries before any retry. */
  restore(phone: Phone, saved: ReturnType<Outbox["saved"]>) {
    this.text = saved.text;
    this.#draftImagesMissing = saved.missingImages;
    this.images = saved.images;
    this.notice = saved.missingImages ? "Some images were too large to keep. Attach them again." : null;
    this.#doubts = saved.doubts;
    this.#unsent = saved.unsent.map((message) => {
      if (message.missingImages) return { ...message, state: "dropped" as const, error: "Some images were too large to keep. Attach them again.", doubtful: true };
      if (message.state === "sending" || message.state === "waiting" || message.state === "held") {
        return { ...message, state: "waiting" as const, doubtful: message.doubtful || message.state === "held" };
      }
      return message;
    });
    const scoped = accountPhone(phone);
    for (const message of this.#unsent) {
      if (message.state !== "waiting") continue;
      if (message.doubtful) this.#doubts.push(message);
      this.#last = this.#last.then(() => this.#deliver(scoped, message));
    }
  }

  /** Forgets all of it. A message on its way is sent no more. */
  clear() {
    this.#cleared = true;
    this.#wake?.();
    this.#unsent = [];
    this.#doubts = [];
    this.#asks.clear();
    this.deliveries.clear();
    this.text = "";
    this.images = [];
  }
}

const boxes = new Map<string, Outbox>();
let revision = $state(0);

/** What was written to the session `token` of `machine`. */
export function outboxOf(machine: string, token: string): Outbox {
  const key = JSON.stringify([machine, token]);
  let box = boxes.get(key);
  if (box === undefined) {
    box = new Outbox(machine, token);
    boxes.set(key, box);
    revision = untrack(() => revision + 1);
  }
  return box;
}

/** Forgets what was written to every session. */
export function clearOutboxes() {
  for (const box of boxes.values()) box.clear();
  boxes.clear();
  loaded = false;
  outgoing.ready = false;
  outgoing.error = null;
  revision = untrack(() => revision + 1);
}

/** At most four MiB of encoded images are kept across every draft and message. */
export const IMAGE_BUDGET = 4 * 1024 * 1024;
export const outgoing = $state({ ready: false, error: null as string | null });
let loaded = false;
let persistNow: (() => Promise<void>) | null = null;

export function savedOutboxes() {
  void revision;
  let left = IMAGE_BUDGET;
  const images = (images: IntegratedImage[]) => images.filter((image) => {
    const size = new TextEncoder().encode(JSON.stringify(image)).byteLength;
    if (size > left) return false;
    left -= size;
    return true;
  });
  return JSON.stringify({ version: 1, boxes: [...boxes.values()].map((box) => box.saved(images)) });
}

/** Loads sealed words before editing, then writes after a pause and on background. */
export function followOutgoing(phone: Phone): () => void {
  const scoped = accountPhone(phone);
  let stopped = false;
  let dispose = () => {};
  let timer: ReturnType<typeof setTimeout> | null = null;
  let writes = Promise.resolve();
  let tracked = false;
  const flush = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
    const words = untrack(savedOutboxes);
    const write = writes.then(async () => { await scoped.outgoing?.(words); if (!stopped) outgoing.error = null; });
    writes = write.catch(() => { if (!stopped) outgoing.error = "What is written could not be kept on this phone. Keep Chord open and try again."; });
    return write;
  };
  const hidden = () => { if (document.visibilityState === "hidden") void flush().catch(() => {}); };
  void (async () => {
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
      if (stopped) return;
      loaded = true;
      persistNow = flush;
      outgoing.ready = true;
      dispose = $effect.root(() => {
        $effect(() => {
          void revision;
          for (const box of boxes.values()) box.edited();
          tracked = true;
          if (timer !== null) clearTimeout(timer);
          timer = setTimeout(() => void flush().catch(() => {}), 300);
        });
      });
      document.addEventListener("visibilitychange", hidden);
    } catch { outgoing.error = "What was written could not be read from this phone. Close Chord and try again."; }
  })();
  return () => { if (loaded && tracked) void flush().catch(() => {}); persistNow = null; stopped = true; dispose(); document.removeEventListener("visibilitychange", hidden); if (timer !== null) clearTimeout(timer); };
}
