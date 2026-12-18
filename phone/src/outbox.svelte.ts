/**
 * What the user wrote to a session and its machine has not taken yet, per
 * session: the draft in its composer, the messages on their way or not
 * sent, and the start a message has the session make again.
 *
 * It is apart from the conversation on screen, so nothing written is lost
 * when that is read again or left. A message is delivered to the session
 * it was written to wherever the page has gone meanwhile, and one that
 * could not be sent is there again, marked, when its session is opened.
 *
 * It is kept in memory only. An ordinary lock of the phone leaves it as it
 * is, and a message the app refused while locked goes out once it opens.
 * It is cleared when the phone's screen lock is removed and when the phone
 * leaves the account.
 */

import { onceOpen } from "./gate.svelte";
import { NOT_RUNNING, words, type ConversationMethod, type Phone } from "./phone";
import type { IntegratedImage } from "./core";

/** A message its machine has not taken. */
export interface Unsent {
  id: string;
  text: string;
  images: IntegratedImage[];
  /** Why it was not sent; null while it is on its way. */
  error: string | null;
}

/** The conversation on screen, told what becomes of its messages and of
    the start they share. */
export interface Shown {
  failed(id: string, error: string): void;
  starting(): void;
  /** The start ended: with a new run, or with none. */
  started(runs: boolean): void;
}

export class Outbox {
  readonly machine: string;
  readonly token: string;
  /** What is written in the composer. */
  text = $state("");
  images = $state<IntegratedImage[]>([]);
  /** The session is being started again. */
  starting = $state(false);
  /** The conversation on screen, while the session's is. */
  shown: Shown | null = null;

  #unsent: Unsent[] = [];
  #start: Promise<void> | null = null;
  #cleared = false;

  constructor(machine: string, token: string) {
    this.machine = machine;
    this.token = token;
  }

  /** The messages not taken, in the order written. */
  get unsent(): readonly Unsent[] {
    return this.#unsent;
  }

  /** Puts words and images at the head of the draft. */
  putBack(text: string, images: readonly IntegratedImage[]) {
    if (this.#cleared) return;
    this.text = this.text === "" ? text : `${text}\n${this.text}`;
    this.images = [...images, ...this.images];
  }

  /** The machine has the message, or the user took it back. Answers
      whether it was here. */
  settle(id: string): boolean {
    const before = this.#unsent.length;
    this.#unsent = this.#unsent.filter((message) => message.id !== id);
    return this.#unsent.length < before;
  }

  /** Delivers a message, starting the session again first where it runs
      no process. Resolves once it is sent or marked as not sent. */
  async send(phone: Phone, id: string, text: string, images: IntegratedImage[]) {
    this.#unsent.push({ id, text, images, error: null });
    const message = { message: id, text, images };
    try {
      try {
        await this.#call(phone, "integrated_send", message);
      } catch (error) {
        if (words(error) !== NOT_RUNNING) throw error;
        await this.#startAgain(phone);
        await this.#call(phone, "integrated_send", message);
      }
      this.settle(id);
    } catch (error) {
      const why = words(error);
      const here = this.#unsent.find((unsent) => unsent.id === id);
      if (here === undefined) return;
      here.error = why;
      this.shown?.failed(id, why);
    }
  }

  #call<T>(phone: Phone, method: ConversationMethod, params: Record<string, unknown> = {}): Promise<T> {
    return onceOpen(() => {
      if (this.#cleared) return Promise.reject({ message: "What was written is no longer kept." });
      return phone.conversationCall<T>(this.machine, this.token, method, params);
    });
  }

  /** Starts the session again from its conversation. A message written
      while it starts waits for the same start. */
  #startAgain(phone: Phone): Promise<void> {
    if (this.#start !== null) return this.#start;
    this.starting = true;
    this.shown?.starting();
    this.#start = (async () => {
      let runs = false;
      try {
        const started = await this.#call<{ machine: string; token: string }>(phone, "sessions_held_resume");
        if (started.machine !== this.machine || started.token !== this.token)
          throw { message: "Another session was started." };
        runs = true;
      } finally {
        this.starting = false;
        this.#start = null;
        this.shown?.started(runs);
      }
    })();
    return this.#start;
  }

  /** Forgets all of it. A message on its way is sent no more. */
  clear() {
    this.#cleared = true;
    this.#unsent = [];
    this.text = "";
    this.images = [];
  }
}

const boxes = new Map<string, Outbox>();

/** What was written to the session `token` of `machine`. */
export function outboxOf(machine: string, token: string): Outbox {
  const key = JSON.stringify([machine, token]);
  let box = boxes.get(key);
  if (box === undefined) {
    box = new Outbox(machine, token);
    boxes.set(key, box);
  }
  return box;
}

/** Forgets what was written to every session. */
export function clearOutboxes() {
  for (const box of boxes.values()) box.clear();
  boxes.clear();
}
