/**
 * The conversation the phone shows: one session of one machine, built
 * from its events with the desktop's own `Conversation`.
 *
 * Opening it follows the session in the app's Rust first, so no event is
 * missed, then reads what the conversation said before, from where its
 * harness keeps it with its images apart, and the snapshot of its run,
 * which says what no transcript holds. The events heard meanwhile are laid
 * around the snapshot as a window lays them, and those after follow as
 * they come.
 *
 * Every item the app tells is numbered. One that comes after a gap, as
 * after the app was locked, has the page ask for those it missed; where
 * they are gone, where the machine could not send what came while its
 * connection was down, or where the session went on another run or ended,
 * the conversation is read again whole.
 *
 * A session that runs no process is started again from its conversation
 * when it is written to, once: the app refuses a second start, and the
 * message waits as sending until the new run takes it.
 *
 * The conversation outlives the screen while the app is locked, so it
 * catches up from where it was once the screen is back.
 */

import { Conversation, type Message } from "$lib/conversation.svelte";
import { withImagesOf } from "$lib/historyImages";
import { aroundSnapshot, runOf } from "$lib/snapshotPlace";
import { isOwn, mcpName } from "$lib/thread";
import type { Part } from "$lib/conversation.svelte";
import type { HistoryOf, IntegratedHistory, IntegratedImage, IntegratedRunsOn, IntegratedSnapshot, IntegratedSettings } from "./core";
import type { ConversationItem, ConversationMethod, FollowedEvent, Phone } from "./phone";

/** What the app answers when the session runs no process. */
export const NOT_RUNNING = "The session is not running.";

/** Where reading the conversation stands. */
export type Phase = "reading" | "open" | "failed";

/** The words of an error the app answered with. */
export function words(error: unknown): string {
  if (typeof error === "string") return error;
  if (error !== null && typeof error === "object" && "message" in error) {
    const message = (error as { message: unknown }).message;
    if (typeof message === "string") return message;
  }
  return "Something went wrong. Try again.";
}

/** The conductor's calls that wait on the desktop's own window. */
const WINDOW_TOOLS = ["secret_ask", "start"];

/** Whether something the agent waits on can be settled only in a window
    on the machine: a request to open a web page in its browser, or a call
    of Chord's own tools that the window carries out. */
export function onlyOnTheMachine(conversation: Conversation): boolean {
  if (conversation.open.some((request) => request.asked.type === "permissionAsked" && request.asked.page !== undefined))
    return true;
  const waits = (parts: Part[]): boolean =>
    parts.some((part) => {
      if (part.kind !== "tool") return false;
      const named = mcpName(part.name);
      if (!part.done && named !== null && isOwn(named.server) && WINDOW_TOOLS.includes(named.tool)) return true;
      return waits(part.parts);
    });
  const turn = conversation.turn;
  return turn !== null && conversation.entries.some((entry) => entry.kind === "agent" && entry.turn === turn.id && waits(entry.parts));
}

export class Talk {
  readonly machine: string;
  readonly token: string;
  conversation = $state(new Conversation());
  phase = $state<Phase>("reading");
  /** Why the conversation could not be read. */
  why = $state<string | null>(null);
  /** A process runs for the session; null until it is known. */
  running = $state<boolean | null>(null);
  /** The session is being started again. */
  starting = $state(false);
  /** Why the last change of model or effort was refused. */
  configureError = $state<string | null>(null);

  #phone: Phone;
  #last = 0;
  #following = false;
  #closed = false;
  /** Events heard while the conversation is read, laid once it is. */
  #held: FollowedEvent[] | null = null;
  #reading: Promise<void> | null = null;
  #start: Promise<void> | null = null;
  #catching = false;
  #stop: () => void = () => {};
  /** The turn last marked read, by the machine's clock. */
  #marked: number | null = null;

  constructor(phone: Phone, machine: string, token: string) {
    this.#phone = phone;
    this.machine = machine;
    this.token = token;
  }

  get closed(): boolean {
    return this.#closed;
  }

  /** Follows the session and reads its conversation. */
  async open() {
    const stop = await this.#phone.onConversation((item) => this.#heard(item));
    if (this.#closed) {
      stop();
      return;
    }
    this.#stop = stop;
    await this.#readAgain();
  }

  /** Reads the conversation again after it could not be read. */
  retry(): Promise<void> {
    this.phase = "reading";
    this.why = null;
    return this.#readAgain();
  }

  /** Lets the session go. */
  close() {
    if (this.#closed) return;
    this.#closed = true;
    this.#stop();
    void this.#phone.conversationUnfollow().catch(() => {});
  }

  #call<T>(method: ConversationMethod, params: Record<string, unknown> = {}): Promise<T> {
    return this.#phone.conversationCall<T>(method, params);
  }

  #heard(item: ConversationItem) {
    if (this.#closed || !this.#following || item.token !== this.token || item.n <= this.#last) return;
    if (item.n > this.#last + 1) {
      void this.catchUp();
      return;
    }
    this.#take(item);
  }

  #take(item: ConversationItem) {
    this.#last = item.n;
    if (item.again !== undefined) {
      void this.#readAgain();
      return;
    }
    if (item.event === undefined) return;
    if (this.#held !== null) this.#held.push(item.event);
    else this.#apply(this.conversation, item.event);
  }

  #apply(conversation: Conversation, event: FollowedEvent) {
    const { id: _run, ...body } = event;
    conversation.apply(body);
  }

  /** Asks for what came since the last item heard: what came while the
      app was locked, or past a gap. Where it is gone, reads the
      conversation again. */
  async catchUp() {
    if (this.#closed || !this.#following || this.#catching) return;
    this.#catching = true;
    try {
      const items = await this.#phone.conversationSince(this.#last);
      if (items === null) {
        await this.#readAgain();
        return;
      }
      for (const item of items) if (item.token === this.token && item.n === this.#last + 1) this.#take(item);
    } catch {
      // Asked again with the next item, or the next time the screen is back.
    } finally {
      this.#catching = false;
    }
  }

  /** Follows anew and reads the conversation whole, once at a time. */
  #readAgain(): Promise<void> {
    if (this.#reading !== null) return this.#reading;
    this.#reading = (async () => {
      try {
        this.#held = [];
        this.#following = false;
        this.#last = await this.#phone.conversationFollow(this.machine, this.token);
        if (this.#closed) return;
        this.#following = true;
        await this.#read();
      } catch (error) {
        this.phase = "failed";
        this.why = words(error);
        this.#held = null;
      } finally {
        this.#reading = null;
      }
    })();
    return this.#reading;
  }

  async #read() {
    const snapshotting = this.#call<IntegratedSnapshot>("integrated_snapshot").catch((error: unknown) => {
      if (words(error) === NOT_RUNNING) return null;
      throw error;
    });
    const history = this.#call<IntegratedHistory | null>("integrated_history").then(
      (read) => ({ read, why: null }),
      (error: unknown) => ({ read: null, why: words(error) }),
    );
    const [snapshot, earlier] = await Promise.all([snapshotting, history]);
    if (this.#closed) return;
    const fresh = new Conversation();
    // The images of what was read come apart and are read when drawn; the
    // app reads them where the followed session's history is kept.
    const of: HistoryOf = { agent: "claude-code", project: this.machine, session: this.token };
    if (earlier.read === null) fresh.unread(earlier.why);
    else if (earlier.read.items.length > 0)
      fresh.lay(
        { items: earlier.read.items.map((item) => withImagesOf(item, of)), cut: earlier.read.cut },
        snapshot === null ? null : runOf(snapshot),
      );
    this.#lay(fresh, snapshot);
    this.conversation = fresh;
    this.running = snapshot !== null;
    this.phase = "open";
    this.why = null;
  }

  /** Lays the events held around `snapshot`, where there is one, and
      takes the events as they come from here. */
  #lay(conversation: Conversation, snapshot: IntegratedSnapshot | null) {
    const held = this.#held ?? [];
    this.#held = null;
    if (snapshot === null) {
      for (const event of held) this.#apply(conversation, event);
      return;
    }
    const { before, after } = aroundSnapshot(held, snapshot);
    for (const event of before) this.#apply(conversation, event);
    conversation.restore(snapshot);
    conversation.late = conversation.earlier !== "read";
    for (const event of after) this.#apply(conversation, event);
  }

  /** Sends a message, starting the session again first where it runs no
      process. */
  async send(text: string, images: IntegratedImage[] = []) {
    const id = crypto.randomUUID();
    this.conversation.sending(id, text, images);
    try {
      await this.#send(id, text, images);
    } catch (error) {
      this.conversation.sendFailed(id, words(error));
    }
  }

  async #send(id: string, text: string, images: IntegratedImage[]) {
    try {
      await this.#call("integrated_send", { message: id, text, images });
      return;
    } catch (error) {
      if (words(error) !== NOT_RUNNING) throw error;
    }
    await this.#startAgain();
    await this.#call("integrated_send", { message: id, text, images });
  }

  /** Starts the session again from its conversation, and takes up its new
      run where the thread stands. A message written while it starts waits
      for the same start. */
  #startAgain(): Promise<void> {
    if (this.#start !== null) return this.#start;
    this.starting = true;
    this.#held = [];
    this.#start = (async () => {
      try {
        await this.#call("sessions_held_resume");
        this.running = true;
        const snapshot = await this.#call<IntegratedSnapshot>("integrated_snapshot");
        this.conversation.beganHere(Date.now());
        this.#lay(this.conversation, snapshot);
      } catch (error) {
        this.#lay(this.conversation, null);
        throw error;
      } finally {
        this.starting = false;
        this.#start = null;
      }
    })();
    return this.#start;
  }

  /** Sends the messages that wait for the running turn now. */
  async sendNow() {
    await this.#call("integrated_send_now");
  }

  /** Takes a message that waits back. Answers its text and images, for the
      composer, once the agent let go of it. */
  async takeBack(message: Message): Promise<{ text: string; images: IntegratedImage[] }> {
    await this.#call("integrated_withdraw", { message: message.id });
    return { text: message.text, images: message.images };
  }

  /** Switches the model or the effort. */
  async configure(change: Partial<Pick<IntegratedSettings, "model" | "effort">>) {
    this.configureError = null;
    try {
      const settings = await this.#call<IntegratedRunsOn>("integrated_configure", change);
      this.conversation.settings = { model: settings.model, mode: settings.mode, effort: settings.effort };
    } catch (error) {
      this.configureError = words(error);
    }
  }

  /** Marks the session read on its machine, as far as its turn at `turn`,
      by the machine's clock, once for each turn. */
  markRead(turn: number | null) {
    if (this.#closed || (turn !== null && this.#marked === turn)) return;
    this.#marked = turn;
    void this.#call("sessions_held_read", { turn }).catch(() => {
      this.#marked = null;
    });
  }
}

let current: Talk | null = null;

/** The conversation of `token` on `machine`: the one open already, caught
    up, or a new one, which lets the last go. */
export function talkFor(phone: Phone, machine: string, token: string): Talk {
  if (current !== null && !current.closed && current.machine === machine && current.token === token) {
    void current.catchUp();
    return current;
  }
  current?.close();
  const talk = new Talk(phone, machine, token);
  current = talk;
  void talk.open();
  return talk;
}

/** Lets the conversation open go, as when the screen leaves it. */
export function closeTalk() {
  current?.close();
  current = null;
}
