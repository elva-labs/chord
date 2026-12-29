import { draft as startDraft, forgetStart, type SavedStart } from "./newSession.svelte";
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
 * It went to another computer   Held there, whose word counts from then on
 * Account: its session moved    Sent on there, once, as another message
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
 * Where the account takes messages and the computer collects them, words are
 * also left in the account, beside the direct way and under the same id,
 * which the computer takes once. Images go with them where both take those,
 * and else only directly. Such a message is done
 * with the phone once the account has it. How far it came only goes on,
 * never back. It is sealed as soon as it is written, and from then on the
 * phone's system may leave it there too, also while the app is closed. What
 * it learned is read as the app opens. It is left there in the order written,
 * and tried without a limit until the account answers. One the user takes
 * back is taken back in the account first, and stays, said to be taken back,
 * until the account or the computer answered. One that ends here otherwise
 * is taken back there too, so nothing said to be not sent arrives later. One
 * whose removal is undone waits under its id until the account answered:
 * ended there, its words go as another message, and taken, it is the
 * computer's under the id it had. A message goes to the computer only once
 * the phone kept that it does: after a restart, one not kept so is given
 * back on the account's word alone.
 *
 * One the computer refused since its session moved is no agent's, however
 * it went there. Its words go to the session's new computer as another
 * message, whose id is chosen when the refusal is read. The message is
 * replaced by that one in a single save, before the new one is sealed or
 * sent, so an app that ends in between finds one of the two. Where they
 * can't go there, the message says where the session is.
 *
 * What waited for three days since it was written goes nowhere any more: it
 * is not sent, and its words stay to be put back. One the account may have is
 * taken back there first, and one the computer may have, by the direct way, is
 * said to be not sent only once the computer knows nothing of it.
 *
 * The answers given to what the agent asks are in `answers`, which has ways
 * of its own and shares this file. Drafts, untaken words and those answers
 * are sealed in an account-bound no-backup file. Its independent random key
 * is held by the platform keychain. An answer begun and not sent, and a
 * secret one, remain in memory. An ordinary lock of the phone leaves it as it
 * is, and a message the app refused while locked goes out once it opens.
 * It is cleared when the phone's screen lock is removed and when the phone
 * leaves the account.
 */

import { untrack } from "svelte";
import { Answers, wasSealed, type SentAnswer } from "./answers.svelte";
import { Attachments, MADE_ROOM } from "./attachments.svelte";
import { restoredCommands, type SavedCommands } from "./commandRuns";
import { outOfReach, unsure, refused, accountPhone, connected } from "./phone";
import type { Message } from "$lib/conversation.svelte";
import type { MailOnward, MailOrphan, MailStand, MailState } from "./phone";
import { phoneWords } from "$lib/instructions";
import { onceOpen } from "./gate.svelte";
import { dropsAt, forgotten, ranOut } from "./waits";
import { AWAY, NO_CONVERSATION, NOT_OPEN, NOT_RUNNING, completed, words, type ConversationMethod, type Phone, type SessionsList } from "./phone";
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

/** What is kept of a message that is left in the account too. */
export interface Mail {
  /** What the computer knows it by, once it is sealed: the phone, and when
      it was written, in seconds. */
  from?: string;
  written?: number;
  /** How far it came: kept here; in the account; there, and the computer
      was away since; at the computer. */
  reached: "phone" | "account" | "away" | "computer";
  /** It is sealed, or may be, so the account may have it. */
  tried?: boolean;
  /** The account was not reached for a while. */
  offline?: boolean;
  /** The account answered, but does not take it for now. */
  slow?: boolean;
  /** It was, or may have been, asked to take it and did not say. */
  asked?: boolean;
  /** It went to the computer directly, or may have. It goes only once this
      is on the phone's disk. */
  direct?: boolean;
  /** The user takes it back. */
  back?: boolean;
  /** The account gives it to no one any more or does not say so, and the
      computer, which may have it, has not said that no agent gets it. */
  gone?: boolean;
  /** When the account drops it, in milliseconds by the phone's clock. */
  expires?: number;
}

/** How many images of a message the account has. */
export interface SentImages { sent: number; of: number }

/** Where a message left in the account is, for its line. */
export interface Standing {
  /** Its images are on their way into the account. */
  images?: SentImages | null;
  at: "sending" | "offline" | "account" | "away" | "computer" | "back" | "unsure" | "unseen" | "late" | "onward";
  /** The computer it goes on to. */
  machine?: string;
  /** It can be taken back. */
  take: boolean;
}

/** A message its agent has not taken. */
export interface Unsent {
  mail?: Mail;
  /** It was removed and the removal undone, after the account was asked for
      it back. It goes nowhere until the account answered that. */
  undone?: boolean;
  /** The account may have it and takes no more word of it, so it goes only
      directly. What the computer knows it by is kept, to ask for it back. */
  unsaid?: Pick<Mail, "from" | "written">;
  /** Its id is used up: sent again, it goes under another. */
  spent?: boolean;
  /** When the words were written, in milliseconds. Older copies may omit it. */
  at?: number;
  id: string;
  text: string;
  userRequest?: string;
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
  /** It came here along with its session, and this computer has not said yet
      that it knows it. */
  moved?: boolean;
  /** It was refused since its session moved, and its words go on to the
      machine `to`, there under `id`. */
  onward?: { to: string; id: string };
  /** The refused message these words were in before. */
  was?: string;
  /** The message before it that was not sent on along with it. */
  behind?: string;
  /** How often its words were sent on. */
  hops?: number;
  /** Where its session went, for one that was not sent on. */
  movedTo?: string;
  /** The account says that this machine is not of it. */
  movedOut?: boolean;
  /** Its computer is no longer in the account and may have taken it before,
      so no one can tell whether an agent read it. */
  machineGone?: boolean;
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

/** Why a message is marked that the agent may have read, in the computer's
    words. */
export const CANT_TELL = "Chord can't tell whether the agent read the message";

/** What the computer answers a message with that it had and let go of. */
const LET_GO = "the session let go of that message before the agent took it";

/** What the computer answers one with that it never had and that is too old
    to be taken. */
const TOO_OLD = "the message is too old to be taken";

/** Why a message ended without its agent. */
export const SESSION_GONE = "this session was deleted on the computer";
export const EXPIRED = "it waited for the computer for 3 days";
export const COMPUTER_GONE = "the computer was removed from the account";
export const NOT_ACCEPTED = "the computer refused the message";
export const SESSION_MOVED = "the session moved to another machine";
export const UNREADABLE = "an image could not be read";
const ENDS: Partial<Record<MailState, string>> = { refused: NOT_ACCEPTED, expired: EXPIRED, "computer-gone": COMPUTER_GONE };

/** What the computer answers a signed message with as its session's run
    ends. */
const NO_RUN = "the session does not run";

/** How long the account may be out of reach before a message says that it
    waits for internet, and the waits between two tries. */
const OFFLINE_AFTER = 5000;
const TRIES = [2000, 60_000] as const;

/** How often the phone is asked how far the images of a message are. */
const COUNT_EVERY = 500;

/** How often the account is asked about what it holds while the page is
    shown. */
const LOOK_EVERY = 20_000;

/** How long a computer that is up and answers may not know a message that went
    to it with its session, or not list the session of one sent on to it. It
    takes in what came along just after the session. */
const COMES_ALONG = 10 * 60_000;

const online = () => typeof navigator === "undefined" || navigator.onLine !== false;

/** When a message was written, as the time of day there, in RFC 3339. */
export function localTime(at: number): string {
  const date = new Date(at);
  const off = -date.getTimezoneOffset();
  const two = (value: number) => String(Math.floor(value)).padStart(2, "0");
  const local = new Date(at + off * 60_000).toISOString().slice(0, 19);
  return `${local}${off < 0 ? "-" : "+"}${two(Math.abs(off) / 60)}:${two(Math.abs(off) % 60)}`;
}

/** Whether the account has not answered yet what became of a message whose
    removal was undone. */
const asksBack = ({ state, mail, undone }: Unsent) => state === "waiting" && undone === true && mail !== undefined && !mail.back && mail.reached !== "computer";

/** Whether the message has images, here or no more. */
const pictured = ({ images, missingImages }: Pick<Unsent, "images" | "missingImages">) => images.length > 0 || missingImages === true;

/** Whether the message still goes to the computer from here. */
const goes = (message: Unsent) => (message.state === "sending" || message.state === "waiting") && !message.mail?.back && !message.onward && !asksBack(message);

/** Whether the account may have the message, and so the computer by it. */
const inAccount = ({ mail }: Unsent) => mail !== undefined && (mail.tried === true || mail.reached !== "phone");

/** Whether the computer may have the message, by the direct way or as one it
    said it holds. */
const mightHave = (message: Unsent) => message.mail?.direct === true || message.doubtful || message.state === "held";

/** Whether the message waited too long to be sent and no computer has it. */
const lapsed = (message: Unsent) => goes(message) && ranOut(message) && !mightHave(message);

/** Why neither the run nor history can establish the delivery. */
const UNSEEN = "whether the agent took it is not known";

const ASK_AGAIN =
  "an earlier try may have got there, and the history does not say for sure. Put it back and send it to send it anyway";

const UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;

function renumbered(event: IntegratedEventBody, message: Unsent) {
  // A transcript may retain the words but omit any or all attachments.
  if (event.type !== "message" || UUID.test(event.message) || event.text === null) return false;
  return phoneWords(event.text).trim() === message.text.trim();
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
    nothing. Of the `ahead` messages of the same words that words in the
    history may be of before they are this one's, `unclear` may never have
    got there: words that those would account for may then be this one's. */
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
  if (!sameRun && history !== null && (message.doubtful || message.state === "held") && unclear > 0 && took(history, message, ahead - unclear)) return "ask";
  if (partial && (message.heldBefore || message.state === "held")) return covered?.includes(message.id) ? "dropped" : "ask";
  const ambiguous = message.alike < 0 && history?.items.some(({ event }) => renumbered(event, message));
  if (ambiguous) return "ask";
  if (message.heldBefore || message.state === "held") return history !== null && !history.cut ? "dropped" : "ask";
  if (sameRun) return "retry";
  return history === null || history.cut ? "ask" : "retry";
}

/** Whether the computer itself says that no agent gets the message, which a
    history without it does not. */
const letGo = ({ id }: Unsent, { waiting, taken }: Pick<Read, "waiting" | "taken">) =>
  ["passed", "refused"].includes(taken?.[id] ?? "") || waiting.some((receipt) => receipt.message === id && receipt.state === "dropped");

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
  #text = $state("");
  mixedDraft = false;
  get text() { return this.#text; }
  set text(value: string) {
    this.#text = value;
    if (!value) this.mixedDraft = false;
  }
  /** The answers given to what the agent asks. */
  readonly answers: Answers;
  readonly attachments = new Attachments((image) => fits(this, [image]));
  get images() { return this.attachments.images; }
  set images(value: IntegratedImage[]) { this.attachments.images = value; }
  /** What is written for the approvals of the team this session leads,
      each under a name of its own. */
  approvals = $state.raw<Record<string, string[]>>({});
  /** The offered commands sent from here whose end is not known, or that
      did not run, and what the computer offered last. */
  commands = $state.raw<SavedCommands>({ runs: [], offers: null });
  /** The session is being started again. */
  starting = $state(false);
  /** The conversation on screen, while the session's is. */
  shown: Shown | null = null;

  #unsent = $state<Unsent[]>([]);
  /** Since when its computer lists other sessions and not this one, in
      milliseconds; 0 while it is listed. */
  unlistedSince = $state(0);
  #wake: ((id?: string) => void) | null = null;
  /** The answers not sent yet, by the request each is for. */
  #asks = new Map<string, AskDraft>();
  /** Messages put back into the composer that may have got there. */
  #doubts: Unsent[] = [];
  /** A snapshot or cached receipt can repeat a refusal after dismissal.
      Only its id survives. The last removal can be undone in memory. */
  #removed = $state<string[]>([]);
  #undo = $state.raw<{ message: Unsent; index: number; mail?: Mail; answer?: MailState; timer: ReturnType<typeof setTimeout> | null } | null>(null);
  /** The account took the last message sealed for this computer, or would
      take one. */
  leaves = $state(false);
  /** The same of a message with images. */
  #leavesImages = $state(false);
  /** The message whose images are on their way into the account. */
  #uploading = $state.raw<{ id: string; images: SentImages | null } | null>(null);
  /** Messages taken back after the agent had read them. */
  #late = $state<string[]>([]);
  /** Messages that ended here, to be taken back in the account. */
  #cancels = $state<string[]>([]);
  #cancelling = new Set<string>();
  /** Messages done with whose sealed bytes may still be on the phone. */
  #gone = $state<string[]>([]);
  #sealing = new Map<string, Promise<void>>();
  /** The messages are being sealed, one after another. */
  #sealsAll = false;
  /** Some were sealed since the words were last kept for that. */
  #sealed = false;
  #leaving = false;
  #looking = false;
  /** Those that waited too long, while the account is asked. */
  #ending = new Set<string>();
  #carrying = false;
  /** Until the phone kept that a message came here, by its id. */
  #carried = new Map<string, Promise<void>>();
  /** How long this computer was up without listing the session, for each
      message sent on here that waits for that. */
  #unlisted = new Map<string, number>();
  #phone: Phone | null = null;
  /** The pauses under way, each ended early by a nudge. */
  #pauses = new Set<() => void>();
  /** The delivery of the last message written. */
  #last: Promise<void> = Promise.resolve();
  #cleared = false;
  notice = $state<string | null>(null);

  get pending() {
    return this.unsent.length > 0 || this.text !== "" || this.images.length > 0 || this.attachments.needsReattachment || this.answers.list.length > 0;
  }

  constructor(machine: string, token: string) {
    this.machine = machine;
    this.token = token;
    this.answers = new Answers({
      ready: async () => { await loadingWords; },
      save: () => this.#save(),
      keeps: () => this.#keeps(),
      call: (method, params) => this.#phone ? this.#call(this.#phone, method, params) : Promise.reject({ message: AWAY }),
      mail: async (ask) => this.#phone?.mail?.(ask),
      seal: (answer) => this.#sealAnswer(answer),
      letGo: (id) => this.#letGoOf(id),
      forget: (id) => this.#forget(id),
      keepAsk: (request, draft) => this.keepAsk(request, draft),
      draft: (text) => this.draft(text, []),
    });
  }

  /** Where the message `id` stands, for one left in the account; null for
      any other. */
  standing(id: string, now = Date.now()): Standing | null {
    if (this.#late.includes(id)) return { at: "late", take: false };
    const at = this.#unsent.findIndex((message) => message.id === id);
    const message = this.#unsent[at];
    const { mail, state, onward, was } = message ?? {};
    if (onward) return { at: "onward", machine: onward.to, take: true };
    if (state === "failed" || state === "dropped") return null;
    if (at >= 0 && this.#unseen(message, now)) return { at: "unseen", take: true };
    if (mail === undefined) return null;
    if (was !== undefined && mail.reached === "phone" && !mail.offline && !mail.back) return { at: "onward", machine: this.machine, take: true };
    if (mail.back) return { at: mail.gone ? "unsure" : "back", take: false };
    if (mail.from === undefined && !(pictured(message) ? this.#leavesImages : this.leaves)) return null;
    if (asksBack(message)) return { at: mail.offline ? "offline" : "sending", take: true };
    if (mail.reached !== "phone") return { at: mail.reached, take: true };
    // It goes once those before it went, which only the computer takes.
    if (this.#unsent.slice(0, at).some((before) => goes(before) && !lapsed(before) && before.mail === undefined)) return null;
    if (mail.offline) return { at: "offline", take: true };
    // Images may take minutes, and can be taken back all the while.
    if (this.#uploading?.id === id) return { at: "sending", take: true, images: this.#uploading.images };
    return { at: "sending", take: mail.slow === true };
  }

  /** Whether the message waited too long to be sent, and only the computer
      knows whether it has it. */
  #unseen(message: Unsent, now: number) {
    return goes(message) && message.mail?.reached !== "computer" && ranOut(message, now) && (mightHave(message) || message.unsaid !== undefined);
  }

  /** When the message `id`, which waited for a day, is dropped. Null for one
      the computer may have, which is never said to be dropped. */
  drops(id: string, now: number): string | null {
    const message = this.#unsent.find((message) => message.id === id);
    if (message === undefined || !goes(message) || message.mail?.reached === "computer" || mightHave(message) || message.unsaid) return null;
    return dropsAt(message, now);
  }

  /** Something here waits to get to the computer. */
  get waits(): boolean {
    return this.#unsent.some(goes) || this.answers.list.length > 0;
  }

  /** Those in the account wait for the computer, which is away. */
  computerAway() {
    for (const { mail } of this.#unsent) if (mail?.reached === "account") mail.reached = "away";
    this.answers.computerAway();
  }

  /** Asks whether a message to this computer would be left in the
      account. */
  async asksLeaves(phone: Phone) {
    const scoped = accountPhone(phone);
    this.#phone ??= scoped;
    const asks = (images: boolean) => scoped.mail?.({ ask: "leaves", machine: this.machine, images }).catch(() => null);
    const [leaves, images] = await Promise.all([asks(false), asks(true)]);
    if (typeof leaves === "boolean") this.leaves = leaves;
    if (typeof images === "boolean") this.#leavesImages = images;
  }

  /** Ends the pauses between tries, as once there is internet again. */
  nudge() {
    for (const end of [...this.#pauses]) end();
    this.answers.nudge();
  }

  #pause(ms: number): Promise<void> {
    return new Promise((resolve) => {
      const end = () => {
        clearTimeout(timer);
        this.#pauses.delete(end);
        resolve();
      };
      const timer = setTimeout(end, ms);
      this.#pauses.add(end);
    });
  }

  async #save() {
    try { await persistNow?.(); } catch { /* It goes on from memory when a save fails. */ }
  }

  /** Keeps that the message goes to the computer now. Answers whether it
      may: one the account may have too does not where that was not kept. */
  async #keptGoing(message: Unsent): Promise<boolean> {
    return await this.#keeps() || message.mail === undefined;
  }

  /** Saves, and answers whether what is so now is on the disk. */
  async #keeps(): Promise<boolean> {
    try {
      // Before the saved words are read, none of them say otherwise.
      if (persistNow) await persistNow();
      else if (loaded) return false;
      return true;
    } catch (error) { return completed(error); }
  }

  #forget(id: string) {
    const mail = this.#phone?.mail;
    if (mail === undefined) return;
    this.#gone = [...this.#gone.filter((each) => each !== id), id];
    void mail({ ask: "forget", messages: [id] }).then(() => { this.#gone = this.#gone.filter((each) => each !== id); }).catch(() => {});
  }

  /** Seals the message, once, for the account and the computer. */
  #seal(message: Unsent): Promise<void> {
    const under = this.#sealing.get(message.id);
    if (under) return under;
    const sealing = (async () => {
      const mail = message.mail;
      const phone = this.#phone;
      if (mail === undefined || mail.from !== undefined || !phone?.mail) return;
      await loadingWords;
      await this.#carried.get(message.id);
      const ours = () => !this.#cleared && this.#unsent.includes(message) && message.mail === mail;
      if (!ours()) return;
      const before = this.#unsent.slice(0, this.#unsent.indexOf(message)).findLast((item) => item.state !== "failed" && item.state !== "dropped" && !item.mail?.back && !asksBack(item));
      const at = message.at ?? Date.now();
      const ask = { ask: "seal", machine: this.machine, token: this.token, message: message.id, text: message.text, written: at, at: localTime(at), after: before?.id ?? message.behind ?? null, ...(message.was === undefined ? {} : { was: message.was }), ...(message.images.length ? { images: message.images } : {}) } as const;
      this.#gone = this.#gone.filter((each) => each !== message.id);
      const seal = async (): Promise<{ from: string; written: number } | null> => {
        try { return await onceOpen(() => phone.mail!(ask)) as { from: string; written: number } | null; } catch (error) {
          // The answer was kept back by a lock. The same bytes are found.
          return completed(error) && ours() ? seal() : null;
        }
      };
      // Without its images it is another message.
      const sealed = message.missingImages ? null : await seal();
      if (!ours()) {
        const undone = this.#unsent.find((item) => item.id === message.id && asksBack(item))?.mail;
        if (sealed !== null && undone) Object.assign(undone, { from: sealed.from, written: sealed.written });
        else if (sealed !== null && !this.#cancels.includes(message.id)) this.#forget(message.id);
        return;
      }
      if (pictured(message)) this.#leavesImages = sealed !== null;
      else this.leaves = sealed !== null;
      if (sealed !== null) {
        mail.from = sealed.from;
        mail.written = sealed.written;
        mail.tried = true;
        this.#sealed = true;
      } else if (!mail.back) message.mail = undefined;
    })().finally(() => this.#sealing.delete(message.id));
    this.#sealing.set(message.id, sealing);
    return sealing;
  }

  async #sealAnswer({ id, at, request, run, instance, mark, given }: SentAnswer): Promise<{ from: string; written: number } | null> {
    const mail = this.#phone?.mail;
    if (mail === undefined) return null;
    this.#gone = this.#gone.filter((each) => each !== id);
    const answer = { request, run, instance, asked: mark, ...$state.snapshot(given) };
    const ask = { ask: "seal", machine: this.machine, token: this.token, message: id, text: "", written: at, at: localTime(at), after: null, answer } as const;
    while (!this.#cleared) {
      try { return await onceOpen(() => mail(ask)) as { from: string; written: number } | null; } catch (error) {
        // The answer was kept back by a lock. The same bytes are found.
        if (!completed(error)) return null;
      }
    }
    return null;
  }

  /** Has the account give what was sealed under `id` to no one. */
  #letGoOf(id: string) {
    if (this.#cancels.includes(id)) return;
    this.#cancels = [...this.#cancels, id];
    void this.#cancel(id);
  }

  /** Seals the messages that are to be left in the account, in the order
      written, up to one that goes only directly. The phone's system leaves
      them there where the app is closed before it did. */
  async #sealAll() {
    if (this.#sealsAll || !this.#phone?.mail) return;
    this.#sealsAll = true;
    try {
      await loadingWords;
      while (!this.#cleared) {
        const ahead = this.#unsent.filter((message) => goes(message) && !ranOut(message));
        const next = ahead.find(({ mail }) => mail === undefined || mail.from === undefined);
        if (next?.mail === undefined) return;
        await this.#seal(next);
      }
    } finally {
      this.#sealsAll = false;
    }
  }

  /** The next message to leave in the account: the first not there, unless
      one before it goes only directly. */
  #toLeave(): Unsent | undefined {
    for (const message of this.#unsent) {
      if (!goes(message) || ranOut(message)) continue;
      if (message.mail === undefined) return undefined;
      if (message.mail.reached === "phone") return message;
    }
  }

  /** Leaves the messages in the account, one after another. */
  async #leave() {
    void this.#sealAll();
    const phone = this.#phone;
    if (this.#leaving || !phone?.mail) return;
    this.#leaving = true;
    let failing = { id: "", since: 0, wait: TRIES[0] as number };
    try {
      for (;;) {
        const message = this.#toLeave();
        if (message === undefined || this.#cleared) return;
        await this.#seal(message);
        const mail = message.mail;
        if (mail === undefined || !goes(message) || ranOut(message) || !this.#unsent.includes(message)) continue;
        if (this.#sealed) {
          this.#sealed = false;
          await this.#save();
          if (!goes(message) || !this.#unsent.includes(message)) continue;
        }
        const counted = pictured(message) ? this.#counts(message) : null;
        const state = await this.#asked({ ask: "deposit", message: message.id }).finally(counted);
        if (this.#cleared) return;
        if (!this.#unsent.includes(message) || message.mail !== mail || mail.back) continue;
        if (state !== "offline" && state !== "busy") {
          failing.id = "";
          this.#answered(message, state);
          continue;
        }
        if (failing.id !== message.id) failing = { id: message.id, since: Date.now(), wait: TRIES[0] };
        mail.asked = true;
        const left = failing.since + OFFLINE_AFTER - Date.now();
        if (state === "busy") {
          mail.offline = false;
          if (left <= 0) mail.slow = true;
        } else if (!online() || left <= 0) mail.offline = true;
        await this.#pause(!mail.offline && !mail.slow && left > 0 ? Math.min(failing.wait, left) : failing.wait);
        failing.wait = Math.min(failing.wait * 2, TRIES[1]);
      }
    } finally {
      this.#leaving = false;
    }
  }

  async #asked(ask: { ask: "deposit" | "takeBack"; message: string }): Promise<MailState> {
    try { return await this.#phone!.mail!(ask) as MailState; } catch { return "busy"; }
  }

  /** Follows how many of the message's images the account has, until what it
      answers is called. */
  #counts(message: Unsent): () => void {
    const { id, mail } = message;
    let asking = false;
    const own = () => this.#uploading?.id === id;
    const count = async () => {
      if (mail) mail.offline = !online();
      if (asking) return;
      asking = true;
      const images = await this.#phone?.mail?.({ ask: "sent", message: id }).catch(() => null) as SentImages | null | undefined;
      asking = false;
      if (own() && images) this.#uploading = { id, images };
    };
    this.#uploading = { id, images: null };
    const timer = setInterval(() => void count(), COUNT_EVERY);
    return () => {
      clearInterval(timer);
      if (own()) this.#uploading = null;
    };
  }

  /** Takes in what the account said of the message as it was left there. */
  #answered(message: Unsent, state: MailState) {
    if (state !== "refused") return this.#stood(message, state);
    // Why, only its stand says.
    const mail = message.mail!;
    if (mail.reached === "phone") mail.reached = "account";
    mail.offline = mail.slow = false;
    void this.look();
  }

  /** Takes in what the account said while the app was closed or asleep. */
  async learn() {
    const waits = () => this.#unsent.filter((message) => goes(message) && message.mail?.reached === "phone");
    const said = await saidOf(this.#phone, waits());
    if (this.#cleared) return;
    for (const message of waits()) if (said[message.id]) this.#answered(message, said[message.id]);
  }

  /** Takes in how the account says the message stands. */
  #stood(message: Unsent, state: MailState, stand?: MailStand) {
    const mail = message.mail!;
    mail.offline = mail.slow = false;
    switch (state) {
      case "waiting":
        if (mail.reached === "phone") mail.reached = "account";
        if (stand?.expires !== undefined) mail.expires = stand.expires;
        return;
      case "taken":
        // An agent that has it already is heard from, or found in the history.
        mail.reached = "computer";
        if (goes(message)) this.#held(message);
        this.#wake?.(message.id);
        return;
      case "unfit":
        // Only the direct way goes on.
        if (mail.asked || mail.reached !== "phone") message.unsaid = { from: mail.from, written: mail.written };
        message.mail = undefined;
        this.#forget(message.id);
        void this.#leave();
        return;
      case "offline": case "busy":
        return;
      case "taken-back": case "unreadable":
        // Taken back by an app that ended before it kept that, or since an
        // image does not read.
        if (!mightHave(message)) break;
        mail.back = true;
        void this.#save();
        void this.#bringBack(message);
        return;
      case "refused":
        if (!stand?.moved) break;
        // The user removed it, and now no agent gets it.
        if (message.error === MAY_ARRIVE) this.withdrawn(message.id);
        else this.#movedOn(message, stand.moved.to);
        return;
      case "computer-gone":
        if (!mightHave(message)) break;
        return this.#goneUnsure(message);
      case "computer-gone-unsure":
        return this.#goneUnsure(message);
    }
    const old = ranOut(message);
    const might = mightHave(message);
    if (state === "expired" && !might && forgotten(message)) return this.#mayBeThere(message);
    message.mail = undefined;
    message.spent = true;
    this.#forget(message.id);
    if (state === "taken-back" && !old) this.#letGo(message);
    else if (message.doubtful || (might && state === "expired")) {
      message.doubtful = true;
      return;
    }
    else {
      message.state = "dropped";
      // The computer calls a message it can't open unreadable too.
      const unreadable = pictured(message) && (stand?.unreadable === true || state === "unreadable");
      message.error = stand?.sessionGone ? SESSION_GONE : unreadable ? UNREADABLE : state === "taken-back" ? EXPIRED : ENDS[state] ?? NOT_ACCEPTED;
      message.doubtful = false;
    }
    this.#wake?.(message.id);
    this.shown?.uncertain?.(message.id, message.error!);
    void this.#leave();
  }

  /** Ends the messages that waited too long and that no computer has. Those
      the account holds are ended once it was asked how they stand. */
  #endOld() {
    for (const message of this.#unsent)
      if (message.onward ? ranOut(message) : lapsed(message) && (message.mail === undefined || message.mail.reached === "phone")) void this.#end(message);
  }

  async #end(message: Unsent) {
    const { id } = message;
    if (this.#ending.has(id)) return;
    this.#ending.add(id);
    const still = () => !this.#cleared && this.#unsent.includes(message) && (message.onward ? ranOut(message) : lapsed(message));
    try {
      await loadingWords;
      await this.#sealing.get(id);
      if (!still()) return;
      // One that was refused is no agent's already.
      if (!message.onward && message.unsaid) return this.#mayBeThere(message);
      if (!message.onward && inAccount(message) && this.#phone?.mail) {
        const state = await this.#asked({ ask: "takeBack", message: id });
        if (!still() || state === "offline" || state === "busy" || state === "waiting") return;
        if (state === "taken" || state === "refused" || state === "computer-gone" || state === "computer-gone-unsure") return this.#answered(message, state);
        if (state === "expired" && forgotten(message)) return this.#mayBeThere(message);
        if (state === "unfit") {
          // Not taken back, so the account may have it, unless it was never
          // sealed.
          const sealed = await this.#wasSealed(message);
          if (!still() || sealed === null) return;
          if (sealed) return this.#mayBeThere(message);
        }
        message.mail = undefined;
        message.spent = true;
        this.#forget(id);
      }
      this.#expire(message);
    } finally {
      this.#ending.delete(id);
    }
  }

  #wasSealed({ id, mail, at }: Unsent): Promise<boolean | null> {
    return wasSealed((ask) => this.#phone!.mail!(ask), id, mail!, at);
  }

  /** The message waited too long, and no agent gets it. */
  #expire(message: Unsent) {
    this.#ended(message);
    message.onward = message.moved = undefined;
    message.state = "dropped";
    message.error = EXPIRED;
    message.doubtful = message.asked = false;
    this.#doubts = this.#doubts.filter((doubt) => doubt.id !== message.id);
    this.#wake?.(message.id);
    this.shown?.uncertain?.(message.id, EXPIRED);
    void this.#save();
    void this.#leave();
  }

  /** The account does not say how the message ended, so the computer may
      have taken it there. That one is asked. The sealed file goes only once
      the doubt is kept, since without both the message seems never sealed. */
  #mayBeThere(message: Unsent) {
    message.mail = message.unsaid = message.undone = undefined;
    message.doubtful = true;
    this.#doubts = [...this.#doubts.filter((doubt) => doubt.id !== message.id), message];
    this.#wake?.(message.id);
    this.#goesOn(message);
    void this.#untilKept().then(() => { if (!this.#cleared) this.#forget(message.id); });
  }

  /** Ends a message that waited too long and that the computer may have, by
      what that knows of it. Answers false where it holds the message, which
      then goes on. */
  async #endThere(phone: Phone, message: Unsent): Promise<boolean> {
    const states = await this.kept(phone, [message.id]);
    if (!this.#unsent.includes(message) || !goes(message)) return true;
    const state = states?.[message.id];
    if (state === "held" || state === "handing") return false;
    if (state === "given") {
      this.#taken(message.id);
      this.shown?.readAgain();
    } else if (states !== null && state === undefined && !forgotten(message)) this.#expire(message);
    else {
      if (state === "passed" || state === "refused") this.#letGo(message);
      else if (state === "unknown") this.#cantTell(message);
      else {
        this.#ended(message);
        message.state = "dropped";
        message.error = UNSEEN;
        message.doubtful = true;
      }
      this.shown?.uncertain?.(message.id, message.error!);
    }
    return true;
  }

  /** The session of a refused message went to the machine `to`, and its
      words go there too. */
  #movedOn(message: Unsent, to: string | null) {
    if (to === null) return this.#staysHere(message);
    message.onward = { to, id: crypto.randomUUID() };
    message.state = "waiting";
    message.spent = true;
    message.error = null;
    message.doubtful = message.heldBefore = false;
    message.moved = undefined;
    this.#doubts = this.#doubts.filter((doubt) => doubt.id !== message.id);
    this.#wake?.(message.id);
    this.shown?.waiting?.(message.id);
    void this.#save();
    void this.#carryOn();
    void this.#leave();
  }

  /** The words can't go on by themselves, and the message says why. */
  #staysHere(message: Unsent, to?: string, out = false) {
    message.mail = message.onward = message.moved = undefined;
    message.spent = true;
    message.state = "dropped";
    message.error = SESSION_MOVED;
    message.movedTo = to;
    message.movedOut = out || undefined;
    message.doubtful = false;
    this.#doubts = this.#doubts.filter((doubt) => doubt.id !== message.id);
    this.#forget(message.id);
    this.#wake?.(message.id);
    this.shown?.uncertain?.(message.id, SESSION_MOVED);
    void this.#leave();
  }

  /** Sends on what was refused since the session moved, one after another
      in the order written. */
  async #carryOn() {
    const phone = this.#phone;
    if (this.#carrying || !phone?.mail) return;
    this.#carrying = true;
    let wait: number = TRIES[0];
    /** How long one waited for those written before it. */
    let behind = { id: "", waited: 0 };
    try {
      await loadingWords;
      for (;;) {
        const message = this.#unsent.find(({ onward }) => onward !== undefined);
        const onward = message?.onward;
        if (this.#cleared || message === undefined || onward === undefined) return;
        if (ranOut(message)) { this.#expire(message); continue; }
        if (behind.id !== message.id) behind = { id: message.id, waited: 0 };
        // Those before it are most often refused in the same moment.
        if (behind.waited < COMES_ALONG && this.#unsent.slice(0, this.#unsent.indexOf(message)).some(goes)) {
          const since = Date.now();
          await this.look();
          await this.#pause(TRIES[0]);
          behind.waited += Math.min(Date.now() - since, TRIES[1]);
          continue;
        }
        const asks = { ask: "onward", machine: onward.to, images: pictured(message), missing: message.missingImages === true, hops: message.hops ?? 0 } as const;
        const may = await onceOpen(() => phone.mail!(asks)).catch(() => "later") as MailOnward;
        if (this.#cleared) return;
        // It was taken back or removed meanwhile.
        if (!this.#unsent.includes(message) || message.onward !== onward) continue;
        if (may === "collects") this.#handOver(message, onward.to, onward.id, (message.hops ?? 0) + 1);
        else if (may === "gone" || may === "collects-none") this.#staysHere(message, onward.to, may === "gone");
        else {
          await this.#pause(wait);
          wait = Math.min(wait * 2, TRIES[1]);
          continue;
        }
        wait = TRIES[0];
      }
    } finally {
      this.#carrying = false;
    }
  }

  /** Has the session's outbox at the machine `to` send the words of
      `message` under `id`, in place of it. Both change in one step, so
      that every save holds the words once. */
  #handOver({ id: was, text, at, ...message }: Unsent, to: string, id: string, hops: number) {
    const place = this.#unsent.findIndex((item) => item.id === was);
    const behind = this.#unsent.slice(0, place).findLast((item) => (goes(item) || item.state === "held") && !item.mail?.back)?.id;
    this.#unsent = this.#unsent.filter((item) => item.id !== was);
    this.#doubts = this.#doubts.filter((doubt) => doubt.id !== was);
    this.#gone = [...this.#gone.filter((each) => each !== was), was];
    const kept = outboxOf(to, this.token).#takeOver(this.#phone!, {
      at, id, was, text, userRequest: message.userRequest, hops, images: message.images, ...(message.missingImages ? { missingImages: true } : {}), state: "waiting", error: null, alike: -1, doubtful: false, asked: false,
      ...(behind === undefined ? {} : { behind }), mail: { reached: "phone" },
    });
    // Until then its sealed file may be all that is left of the words.
    void kept.then(() => { if (!this.#cleared) this.#forget(was); });
    this.#wake?.(was);
    this.shown?.removed?.(was);
    void this.#leave();
  }

  /** Sends words that were refused elsewhere. Resolves once the phone kept
      that they are here, before which they go nowhere. */
  #takeOver(phone: Phone, came: Unsent): Promise<void> {
    this.#phone ??= phone;
    const later = this.#unsent.findIndex((item) => (item.at ?? 0) > (came.at ?? 0));
    this.#unsent.splice(later < 0 ? this.#unsent.length : later, 0, came);
    const message = this.#unsent.find(({ id }) => id === came.id)!;
    const kept = this.#untilKept().finally(() => this.#carried.delete(came.id));
    this.#carried.set(came.id, kept);
    this.#last = this.#last.then(() => this.#deliver(phone, message));
    this.shown?.readAgain();
    void this.#leave();
    return kept;
  }

  /** Saves until it succeeds. */
  async #untilKept() {
    while (!this.#cleared) {
      try {
        if (persistNow) return await persistNow();
      } catch (error) { if (completed(error)) return; }
      await this.#pause(TRIES[0]);
    }
  }

  /** Sends the words of a message that could not go on by itself to its
      session at `machine`. */
  sendThere(phone: Phone, id: string, machine: string) {
    const message = this.#unsent.find((item) => item.id === id);
    if (message?.error !== SESSION_MOVED || (message.movedOut && message.movedTo === machine)) return;
    this.#phone = accountPhone(phone);
    this.#handOver(message, machine, crypto.randomUUID(), 0);
  }

  /** Asks the account about a message the computer says it refused, since
      only the account has the reason. Answers whether it settled it. */
  async #refusedThere(phone: Phone, message: Unsent): Promise<boolean> {
    const mail = accountPhone(phone).mail;
    if (!mail || !inAccount(message) || !(goes(message) || (message.state === "held" && !message.mail?.back))) return false;
    const stands = await onceOpen(() => mail({ ask: "stands", messages: [message.id] })).catch(() => null) as Record<string, MailStand> | null;
    // One whose reason can't be read yet is as good as no answer.
    if (stands === null || stands[message.id]?.state === "busy") throw { message: "The account did not say why.", unsure: true };
    if (!this.#unsent.includes(message) || message.onward || message.mail === undefined || message.mail.back) return true;
    const stand = stands[message.id];
    if (stand?.state !== "refused") return false;
    message.doubtful = false;
    this.#stood(message, "refused", stand);
    return true;
  }

  /** Asks the account about the messages it holds. */
  async look() {
    void this.answers.look();
    this.#endOld();
    const phone = this.#phone;
    const there = this.#unsent.filter((message) => (message.mail?.reached === "account" || message.mail?.reached === "away") && !message.mail.back && !message.onward && !asksBack(message));
    if (this.#looking || !phone?.mail || there.length === 0) return;
    this.#looking = true;
    try {
      const stands = await phone.mail({ ask: "stands", messages: there.map((message) => message.id) }).catch(() => null) as Record<string, MailStand> | null;
      if (stands === null || this.#cleared) return;
      const still = (message: Unsent) => this.#unsent.includes(message) && message.mail !== undefined && !message.mail.back && !message.onward && !asksBack(message) && message.mail.reached !== "computer";
      for (const message of there) {
        if (!still(message)) continue;
        const stand = stands[message.id];
        if (stand === undefined && ranOut(message)) {
          if (lapsed(message)) void this.#end(message);
          else this.#stood(message, "expired");
          continue;
        }
        // One the account lost is left there once more.
        const state = stand?.state ?? await this.#asked({ ask: "deposit", message: message.id });
        if (!still(message)) continue;
        this.#stood(message, state, stand);
        // The account's clock may be behind.
        if (state === "waiting" && lapsed(message)) void this.#end(message);
      }
    } finally {
      this.#looking = false;
    }
  }

  /** Has the account let go of a message that ended here. Each is asked for
      at once, since the phone's system leaves none there that was asked
      back. */
  async #cancel(id: string) {
    if (this.#cancelling.has(id) || !this.#phone?.mail) return;
    this.#cancelling.add(id);
    let wait: number = TRIES[0];
    try {
      await this.#sealing.get(id);
      while (this.#cancels.includes(id) && !this.#cleared) {
        const state = await this.#asked({ ask: "takeBack", message: id });
        // Undone meanwhile, what it says is asked for there.
        if (this.#cleared || !this.#cancels.includes(id)) return;
        if (state === "offline" || state === "busy" || state === "waiting") {
          await this.#pause(wait);
          wait = Math.min(wait * 2, TRIES[1]);
          continue;
        }
        this.#cancels = this.#cancels.filter((each) => each !== id);
        if (this.#undo?.message.id === id) this.#undo.answer = state;
        this.#forget(id);
      }
    } finally {
      this.#cancelling.delete(id);
    }
  }

  /** The message ended here, so the account is not to give it out. */
  #ended(message: Unsent) {
    const mail = message.mail;
    if (mail === undefined) return;
    message.mail = undefined;
    if (mail.tried || this.#sealing.has(message.id)) {
      message.spent = true;
      this.#cancels = [...this.#cancels, message.id];
      void this.#cancel(message.id);
    } else this.#forget(message.id);
  }

  /** Takes a message left in the account back into the composer. Answers
      whether it is one. */
  takeBackMailed(phone: Phone, id: string): boolean {
    const message = this.#unsent.find((item) => item.id === id);
    // The account may have this one, though it takes no more word of it.
    if (message?.unsaid && !message.onward) {
      message.mail ??= { ...message.unsaid, reached: "account", tried: true, direct: mightHave(message) };
      message.unsaid = undefined;
    }
    if (message?.mail === undefined) return false;
    if (message.mail.back) return true;
    this.#phone = accountPhone(phone);
    // One that was refused is no agent's already.
    if (message.onward || !(this.#sealing.has(id) || inAccount(message) || mightHave(message))) {
      this.#cameBack(message);
      return true;
    }
    message.mail.back = true;
    this.#wake?.(id);
    void this.#save();
    void this.#bringBack(message);
    void this.#leave();
    return true;
  }

  /** The message is no one's but the user's again. */
  #cameBack(message: Unsent) {
    this.settle(message.id);
    this.shown?.removed?.(message.id);
    this.#intoDraft(message.text, message.images, message);
    void this.#save();
  }

  /** Takes the message back in the account, and where the computer has it or
      may have it also there, as where the account does not say that it ended.
      The words are the user's again only
      once no agent can be given them. */
  async #bringBack(message: Unsent) {
    const { id } = message;
    const phone = this.#phone!;
    const going = () => !this.#cleared && this.#unsent.includes(message) && message.mail?.back === true;
    let wait: number = TRIES[0];
    await this.#sealing.get(id);
    if (!going()) return;
    let atComputer = !inAccount(message);
    /** It may get to the computer yet, which does not know it by then. */
    let mayCome = message.mail?.from !== undefined;
    if (atComputer && !mightHave(message)) return this.#cameBack(message);
    while (going()) {
      if (!atComputer) {
        const state = await this.#asked({ ask: "takeBack", message: id });
        if (!going()) return;
        if (state === "taken") atComputer = true;
        else if (state === "unfit") {
          const sealed = await this.#wasSealed(message);
          if (!going()) return;
          if (sealed === false && !mightHave(message)) return this.#cameBack(message);
          if (sealed !== null) {
            atComputer = true;
            mayCome ||= sealed;
            message.mail!.gone = true;
            void this.#save();
          }
        } else if (state !== "offline" && state !== "busy" && state !== "waiting") {
          if (state === "computer-gone-unsure" || (state === "computer-gone" && mightHave(message))) return this.#goneUnsure(message);
          const known = state !== "expired" || !forgotten(message);
          if (state === "refused" || (known && !mightHave(message))) return this.#cameBack(message);
          atComputer = true;
          message.mail!.gone = true;
          void this.#save();
        }
      }
      if (atComputer) {
        try {
          await this.#withdraw(phone, message);
          if (going()) this.#cameBack(message);
          return;
        } catch (error) {
          if (!going()) return;
          if (completed(error)) return this.#cameBack(message);
          if (refused(error)) {
            const fate = await this.#fate(phone, message).catch(() => null);
            if (!going()) return;
            if (fate === "taken") {
              this.#taken(id);
              this.shown?.readAgain();
              return;
            }
            // One it does not know may still be on its way there, until it is
            // too old to be taken. After long it may have forgotten it.
            const lost = fate === "absent" && mayCome && forgotten(message);
            if (fate === "unknown" || lost) return this.#uncertain(message);
            if (fate === "dropped" || (fate === "absent" && (!mayCome || ranOut(message)))) return this.#cameBack(message);
          }
        }
      }
      await this.#pause(wait);
      wait = Math.min(wait * 2, TRIES[1]);
    }
  }

  #uncertain(message: Unsent) {
    this.#cantTell(message);
    this.shown?.uncertain?.(message.id, message.error!);
  }

  /** Its computer may have taken the message before it was removed from the
      account, and can't be asked any more. */
  #goneUnsure(message: Unsent) {
    message.mail = message.unsaid = message.undone = undefined;
    message.spent = message.machineGone = true;
    this.#doubts = this.#doubts.filter((doubt) => doubt.id !== message.id);
    this.#forget(message.id);
    this.#uncertain(message);
    this.#wake?.(message.id);
    void this.#save();
    void this.#leave();
  }

  /** Asks the computer to give the message to no agent, also one that has
      not got there yet where the computer knows it by its signature. */
  #withdraw(phone: Phone, { id, mail }: Unsent) {
    const signed = mail?.from === undefined ? {} : { signed: { from: mail.from, written: mail.written } };
    return this.#call(phone, "integrated_withdraw", { message: id, ...signed });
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
      if (!asking) await this.#withdraw(scoped, message).catch(() => {});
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
      await this.#withdraw(scoped, message);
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
    const read = { waiting: snapshot?.messages ?? [], history, taken };
    const next = deliveryDecision(message, read, sameRun, this.#ahead(message), this.#unclear(message));
    if (next === "dropped" && message.mail?.from !== undefined && !letGo(message, read)) return "absent";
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
    const mail = message.onward ? undefined : message.mail;
    if (mail) this.#ended(message);
    this.settle(id);
    this.shown?.removed?.(id);
    this.#undo = { message, index, mail, timer: null };
    if (persistNow) void persistNow().catch(() => {});
    else if (!loadingWords) this.pendingRemoval?.();
    return true;
  }

  undoRemoval(phone: Phone) {
    if (!this.#undo) return;
    const { message, index, mail, answer } = this.#undo;
    this.#expireUndo();
    this.#removed = this.#removed.filter(id => id !== message.id);
    // A delivery awaiting the connection for the removed item must not
    // resume alongside this one.
    const undone = mail !== undefined && message.state === "waiting";
    const asked = this.#cancels.includes(message.id);
    this.#unsent.splice(index, 0, undone ? { ...message, spent: undefined, undone: true, mail: { ...mail, tried: true } } : { ...message });
    const restored = this.#unsent.find(item => item.id === message.id)!;
    this.#phone = accountPhone(phone);
    if (restored.onward) void this.#carryOn();
    else if (undone) {
      this.#cancels = this.#cancels.filter((id) => id !== message.id);
      if (asked) void this.#askBack(restored);
      // One the account was not asked for never left the phone.
      else this.#wentBack(restored, answer ?? "taken-back");
    } else if (restored.state === "waiting") {
      if (restored.doubtful) this.#doubts.push(restored);
      this.#goesOn(restored);
      void this.#leave();
    }
    void persistNow?.().catch(() => {});
  }

  /** Has the message delivered after those before it. */
  #goesOn(message: Unsent) {
    const phone = this.#phone!;
    this.#last = this.#last.then(() => this.#deliver(phone, message));
  }

  /** Asks the account what became of a message whose removal was undone,
      until it answers. */
  async #askBack(message: Unsent) {
    const asks = () => !this.#cleared && this.#unsent.includes(message) && asksBack(message);
    let wait: number = TRIES[0];
    await this.#sealing.get(message.id);
    while (asks()) {
      const state = await this.#asked({ ask: "takeBack", message: message.id });
      if (!asks()) return;
      if (state !== "offline" && state !== "busy" && state !== "waiting") return this.#wentBack(message, state);
      message.mail!.offline = state === "offline";
      await this.#pause(wait);
      wait = Math.min(wait * 2, TRIES[1]);
    }
  }

  /** The account answered the take-back of a message whose removal was
      undone. */
  #wentBack(message: Unsent, state: MailState) {
    if (state === "taken") {
      this.#held(message);
      void this.#save();
      // What was told of it while it was removed is read now.
      this.shown?.readAgain();
      return;
    }
    if (state === "unfit") {
      // The account did not say that it ended, so it keeps its id, which
      // the computer takes once, and goes only directly.
      const mail = message.mail!;
      if (mail.from !== undefined || mail.asked || mail.reached !== "phone") message.unsaid = { from: mail.from, written: mail.written };
      message.mail = undefined;
      this.#goesOn(message);
      void this.#leave();
      return;
    }
    if (state === "computer-gone-unsure" || (state === "computer-gone" && mightHave(message))) return this.#goneUnsure(message);
    if (state === "expired" && forgotten(message)) return this.#mayBeThere(message);
    // The account gives out nothing more under the old id. Both change in
    // one step, and nothing goes under the new one until that is kept.
    const was = message.id;
    const id = crypto.randomUUID();
    this.#unsent.splice(this.#unsent.indexOf(message), 1, { ...message, id, undone: undefined, mail: { reached: "phone" } });
    const again = this.#unsent.find((item) => item.id === id)!;
    this.#gone = [...this.#gone.filter((each) => each !== was), was];
    const kept = this.#untilKept().finally(() => this.#carried.delete(id));
    this.#carried.set(id, kept);
    void kept.then(() => { if (!this.#cleared) this.#forget(was); });
    this.#goesOn(again);
    void this.#leave();
    this.shown?.removed?.(was);
    this.shown?.readAgain();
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
    this.#intoDraft(phoneWords(message.text), message.images, here);
    if (!here?.spent && (here?.doubtful || here?.asked)) this.#doubts = [...this.#doubts.filter((doubt) => doubt.id !== here.id), here];
  }

  /** The same for the words of `message`, which says so where its images are
      not here any more. */
  #intoDraft(text: string, images: readonly IntegratedImage[], message: Unsent | undefined) {
    if (text.trim() && text.trim() !== message?.userRequest) this.mixedDraft = true;
    this.draft(text, images);
    if (!message?.missingImages || this.#cleared) return;
    this.attachments.failed = true;
    this.attachments.problem ??= message.released ? MADE_ROOM : NO_IMAGE;
  }

  /** The messages of the same words that words in the history may be of
      before they are this one's: those before it that the agent may have
      taken. One that may still arrive holds up none written after it, so
      for that one they are also those after it that may have got there. */
  #twins(message: Unsent) {
    const at = this.#unsent.findIndex((item) => item.id === message.id);
    if (at < 0) return [];
    const overtaken = message.state === "dropped" && message.doubtful;
    return this.#unsent.filter((item, place) => place !== at && item.text.trim() === message.text.trim() && item.state !== "failed" && !item.onward &&
      (item.doubtful || (place < at ? item.state !== "dropped" : item.state === "held" || item.state === "sending" || inAccount(item))) &&
      (place < at || overtaken));
  }

  /** How many those are: each would account for one in the history. */
  #ahead(message: Unsent) {
    return this.#twins(message).length;
  }

  /** How many of them may never have got there, or come after it. */
  #unclear(message: Unsent) {
    const at = this.#unsent.findIndex((item) => item.id === message.id);
    return this.#twins(message).filter((item) => item.doubtful || this.#unsent.indexOf(item) > at).length;
  }

  /** The agent took the message. The history has it from now on, so it
      counts among the words the others were written behind. */
  #taken(id: string) {
    const at = this.#unsent.findIndex((message) => message.id === id);
    if (this.#unsent[at]?.mail?.back) this.#late = [...this.#late, id];
    if (at >= 0) for (const other of this.#unsent) {
      if (other.id !== id && other.alike >= 0 && other.text.trim() === this.#unsent[at].text.trim()) other.alike += 1;
    }
    this.settle(id);
  }

  /** The message is no longer kept here. */
  settle(id: string) {
    if (this.#undo?.message.id === id) this.#expireUndo();
    if (this.#unsent.some((message) => message.id === id && message.mail !== undefined)) this.#forget(id);
    this.#unsent = this.#unsent.filter((message) => message.id !== id);
    this.#doubts = this.#doubts.filter((message) => message.id !== id);
    this.#wake?.(id);
    // One behind it may be next.
    void this.#leave();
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
    // It says no more of one whose words go on elsewhere.
    else if (message?.onward) return false;
    else if (message?.mail?.back && state === "dropped") this.#cameBack(message);
    else if (message !== undefined && state === "dropped") {
      this.#ended(message);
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
    this.#withdrawals.set(message.id, { text: phoneWords(message.text), images: message.images });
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
    if (message?.mail?.back) return this.#cameBack(message);
    if (message?.undone && !this.#withdrawals.has(id)) {
      // The computer let go of it since the account was asked for it back,
      // and the user has put the words back since. It may say so again.
      if (message.state === "dropped") return;
      this.#letGo(message);
      this.#wake?.(id);
      this.shown?.readAgain();
      return;
    }
    const draft = this.#withdrawals.get(id);
    this.#withdrawals.delete(id);
    this.#doubts = this.#doubts.filter((doubt) => doubt.id !== id);
    this.settle(id);
    if (draft) this.#intoDraft(draft.text, draft.images, message);
  }

  #held(message: Unsent) {
    message.state = "held";
    message.moved = undefined;
    message.error = null;
    message.doubtful = false;
    if (message.mail) message.mail.reached = "computer";
  }

  /** What the computer kept of the messages `ids`, or null where it keeps
      nothing. One it has not claimed yet is the account's still and left
      out, so that the account is asked on. Fails only where asking again may
      answer. */
  async kept(phone: Phone, ids: string[]): Promise<TakenStates | null> {
    if (ids.length === 0) return null;
    try {
      const answer = await this.#call<{ states: TakenStates; waits?: Record<string, string>; moved?: Record<string, string> } | null>(phone, "integrated_taken", { messages: ids });
      if (!answer?.states) return null;
      for (const [id, machine] of Object.entries(answer.moved ?? {})) this.#goAlong(phone, id, machine);
      const claimed = ([id]: [string, unknown]) => answer.waits?.[id] !== "claim" ||
        this.#unsent.some((message) => message.id === id && message.mail?.reached === "computer");
      const states = Object.fromEntries(Object.entries(answer.states).filter(claimed));
      for (const [id, state] of Object.entries(states)) {
        const message = state === "refused" ? this.#unsent.find((message) => message.id === id) : undefined;
        if (message && await this.#refusedThere(phone, message)) delete states[id];
      }
      return states;
    } catch (error) {
      if (outOfReach(error) || unsure(error)) throw error;
      if (completed(error)) throw { message: words(error), unsure: true };
      return null;
    }
  }

  /** The message went to `machine` along with its session. It is kept with
      what was written to the session there until that one says what became
      of it. */
  #goAlong(phone: Phone, id: string, machine: string) {
    const message = this.#unsent.find((message) => message.id === id);
    if (message === undefined || machine === this.machine || message.state === "failed" || message.state === "dropped") return;
    this.#unsent = this.#unsent.filter((item) => item !== message);
    this.#doubts = this.#doubts.filter((doubt) => doubt.id !== id);
    outboxOf(machine, this.token).#cameAlong(phone, message);
    this.#wake?.(id);
    this.shown?.removed?.(id);
    void this.#save();
    void this.#leave();
  }

  #cameAlong(phone: Phone, { mail, ...message }: Unsent) {
    if (this.#cleared || this.#unsent.some(({ id }) => id === message.id)) return;
    this.#phone ??= accountPhone(phone);
    // The account gave it out already, or has it for the other computer.
    const came: Unsent = { ...message, ...(mail ? { mail: { ...mail, reached: "computer" } } : {}), state: "held", error: null, doubtful: false, run: null, instance: null, moved: true };
    const later = this.#unsent.findIndex((item) => (item.at ?? 0) > (came.at ?? 0));
    this.#unsent.splice(later < 0 ? this.#unsent.length : later, 0, came);
    this.shown?.readAgain();
    const here = this.#unsent.find(({ id }) => id === message.id)!;
    if (here.mail?.back) void this.#bringBack(here);
    else void this.#askAfter(phone, here);
  }

  /** Asks this computer about a message that came to it with its session,
      until it knows it. One that answers for long that it does not never
      will, however much of the time in between it is away. */
  async #askAfter(phone: Phone, message: Unsent) {
    const asks = () => !this.#cleared && this.#unsent.includes(message) && message.moved === true && message.state === "held" && !message.mail?.back;
    let unknown = 0;
    /** When it last answered so, unless it was out of reach since. */
    let last: number | null = null;
    let wait: number = TRIES[0];
    while (asks()) {
      const list = await phone.sessions().catch(() => null);
      const gone = list?.inAccount === true && list.relay.state === "connected" && !list.machines.some(({ device }) => device === this.machine);
      let unknownThere = gone;
      if (list !== null && connected(list, this.machine)) {
        try {
          const states = await this.kept(phone, [message.id]);
          const state = states?.[message.id];
          if (!asks()) return;
          if (state !== undefined) {
            if (state === "given") this.#taken(message.id);
            else if (state === "held" || state === "handing") this.#held(message);
            else {
              if (state === "unknown") this.#cantTell(message);
              else this.#letGo(message);
              this.shown?.uncertain?.(message.id, message.error!);
            }
            this.shown?.readAgain();
            return;
          }
          unknownThere = states !== null;
        } catch { /* It is asked again. */ }
      }
      if (!asks()) return;
      if (unknownThere) {
        const now = Date.now();
        // The app may have been suspended for longer than it paused.
        unknown += Math.min(now - (last ?? now), TRIES[1]);
        last = now;
        if (unknown >= COMES_ALONG) return this.#uncertain(message);
      } else last = null;
      await this.#pause(wait);
      wait = Math.min(wait * 2, TRIES[1]);
    }
  }

  /** The messages whose fate the computer may know better than a run's
      receipts and the history. */
  get uncertain(): string[] {
    return this.#unsent.filter((message) => message.state === "held" || message.doubtful || (message.mail?.tried && !message.onward)).map((message) => message.id);
  }

  /** The computer can't tell whether the agent read it. Only the user sends
      it again, as another message. */
  #cantTell(message: Unsent) {
    this.#ended(message);
    message.state = "dropped";
    message.error = CANT_TELL;
    message.moved = undefined;
    message.doubtful = false;
    message.asked = false;
  }

  /** Sends on the messages `ids`, which wait at the computer with no run to
      take them: the session is started again for them. */
  sendOn(phone: Phone, ids: readonly string[]) {
    const scoped = accountPhone(phone);
    for (const message of this.#unsent.filter((message) => message.state === "held" && !message.mail?.back && ids.includes(message.id))) {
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
      if (message.onward) continue;
      const receipt = read.waiting.find((receipt) => receipt.message === message.id);
      const inHistory = read.history !== null && took(read.history, message, this.#ahead(message));
      // The computer may not have taken in yet what came with the session.
      if (message.moved && receipt === undefined && read.taken?.[message.id] === undefined && !(read.history !== null && named(read.history, message))) continue;
      // A read started before this delivery cannot declare its receipt missing.
      if (receipt === undefined && !inHistory && read.taken?.[message.id] === undefined && !(message.state === "held" && held.includes(message.id))) continue;
      switch (deliveryDecision(message, read, false, this.#ahead(message), this.#unclear(message))) {
        case "taken":
          if (receipt?.state === "withdrawn") this.withdrawn(message.id);
          else this.#taken(message.id);
          break;
        case "held":
          // One on its way is asked about as it goes.
          if (receipt === undefined && message.mail === undefined && (message.state === "waiting" || message.state === "sending")) break;
          this.#held(message);
          this.#wake?.(message.id);
          if (receipt === undefined && read.idle) idle.push(message.id);
          break;
        case "unknown": this.#cantTell(message); break;
        case "dropped":
          if (message.mail?.back) {
            if (letGo(message, read)) this.#cameBack(message);
            break;
          }
          if (asksBack(message)) break;
          this.#ended(message);
          message.state = "dropped";
          message.error = receipt?.error ?? NOT_TAKEN;
          message.doubtful = false;
          break;
        case "ask":
          // One that may still arrive says so already.
          if (message.mail?.back || asksBack(message) || (message.state === "dropped" && message.doubtful)) break;
          this.#ended(message);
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
  send(phone: Phone, id: string, text: string, images: IntegratedImage[], alike: number, prepare?: () => Promise<unknown>, userRequest?: string): Promise<void> {
    const behind = this.#unsent.some(goes);
    const scoped = accountPhone(phone);
    this.#phone = scoped;
    const left = scoped.mail !== undefined && (images.length > 0 || text.trim() !== "");
    let message: Unsent = { at: Date.now(), id, text, userRequest, images, state: behind ? "waiting" : "sending", error: null, alike, doubtful: false, asked: false, ...(left ? { mail: { reached: "phone" as const } } : {}) };
    this.#unsent.push(message);
    message = this.#unsent[this.#unsent.length - 1];
    if (behind) this.shown?.waiting?.(id);
    void this.#leave();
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

  /** The message before this one that its agent is not known to have, for
      the computer to give them in that order. It keeps them so by itself
      where none was left in the account. */
  #behind(message: Unsent): string | undefined {
    const before = this.#unsent.slice(0, this.#unsent.indexOf(message)).filter((item) => (goes(item) || item.state === "held") && !item.mail?.back);
    return [...before, message].some(({ mail }) => mail !== undefined) ? before.at(-1)?.id ?? message.behind : undefined;
  }

  async #deliver(phone: Phone, message: Unsent) {
    const waits = () => goes(message) && this.#unsent.includes(message);
    // A start that failed before it failed it too.
    if (!waits()) return;
    const { id, text, images } = message;
    if (!ranOut(message)) await this.#seal(message);
    if (!waits()) return;
    const list = await phone.sessions().catch(() => null);
    if (!waits()) return;
    if (list?.inAccount && !connected(list, this.machine)) {
      message.state = "waiting";
      this.shown?.waiting?.(id);
      await this.#whenBack(phone, message);
    }
    for (;;) {
      if (!waits()) return;
      if (lapsed(message)) return this.#endOld();
      const earlier = this.#unsent.slice(0, this.#unsent.indexOf(message)).find((before) => goes(before) && !lapsed(before));
      if (earlier) { await this.#deliver(phone, earlier); continue; }
      try {
        if (await this.#gotThere(phone, message)) {
          if (waits()) this.#held(message);
          this.shown?.readAgain();
          return;
        }
        if (!waits()) return;
        if (ranOut(message) && await this.#endThere(phone, message)) return;
        if (!waits()) return;
        if (message.missingImages) {
          // What is sealed on the phone or in the account has them.
          if (message.mail?.from !== undefined) {
            message.state = "waiting";
            this.shown?.waiting?.(id);
            await this.#whenBack(phone, message);
            continue;
          }
          message.state = "dropped";
          message.error = NO_IMAGE;
          this.shown?.uncertain?.(id, NO_IMAGE);
          return;
        }
        const { from, written } = message.mail ?? {};
        const after = this.#behind(message);
        const params = { message: id, text, userRequest: message.userRequest, images, ...(message.at === undefined ? {} : { written: message.at }), ...(from === undefined ? {} : { signed: { from, written } }), ...(after === undefined ? {} : { after }) };
        if (message.run === undefined) {
          const snapshot = await this.#call<IntegratedSnapshot>(phone, "integrated_snapshot").catch((error) => {
            if (this.#awaitsListing(message, error)) throw error;
            return null;
          });
          if (!waits()) return;
          message.run = snapshot?.run ?? null;
          message.instance = snapshot?.instance ?? null;
        }
        const previouslyDoubtful = message.doubtful;
        const previouslyDirect = message.mail?.direct;
        const neverLeft = () => {
          message.doubtful = previouslyDoubtful;
          if (message.mail) message.mail.direct = previouslyDirect;
        };
        /** Answers whether it may go now. Tried again after a while. */
        const leaves = async () => {
          message.doubtful = true;
          if (message.mail) message.mail.direct = true;
          if (await this.#keptGoing(message)) return true;
          neverLeft();
          if (!waits()) return false;
          message.state = "waiting";
          this.shown?.waiting?.(id);
          await this.#whenBack(phone, message);
          return false;
        };
        if (!await leaves()) continue;
        if (!waits()) return;
        message.state = "sending";
        this.shown?.sending?.(id);
        try {
          await this.#call(phone, "integrated_send", params).catch((error) => { if ((outOfReach(error) && !previouslyDoubtful) || words(error) === NOT_OPEN) neverLeft(); throw error; });
        } catch (error) {
          if (words(error) !== NOT_RUNNING) throw error;
          neverLeft();
          await this.#startAgain(phone);
          if (!waits()) return;
          const snapshot = await this.#call<IntegratedSnapshot>(phone, "integrated_snapshot").catch(() => null);
          if (!waits()) return;
          message.run = snapshot?.run ?? null;
          message.instance = snapshot?.instance ?? null;
          if (!await leaves()) continue;
          if (!waits()) return;
          await this.#call(phone, "integrated_send", params);
        }
        if (waits()) this.#held(message);
        void this.#leave();
        return;
      } catch (error) {
        if (!waits()) return;
        const why = words(error);
        if (this.#awaitsListing(message, error)) {
          // Asked again first, so that it is not sent only to be refused.
          if (!message.doubtful) message.run = message.instance = undefined;
          message.state = "waiting";
          this.shown?.waiting?.(id);
          const since = Date.now();
          await this.#whenBack(phone, message);
          // No longer than the computer was up for, and those behind it wait
          // for the same.
          const up = Math.min(Date.now() - since, TRIES[0]);
          for (const item of this.#unsent) if (item.was !== undefined && goes(item)) this.#unlisted.set(item.id, (this.#unlisted.get(item.id) ?? 0) + up);
          continue;
        }
        if (outOfReach(error) || unsure(error) || (why === NO_RUN && message.mail !== undefined)) {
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
          if (why === LET_GO) {
            let settled = false;
            try { settled = await this.#refusedThere(phone, message); } catch {
              if (!waits()) return;
              message.state = "waiting";
              this.shown?.waiting?.(id);
              await this.#whenBack(phone, message);
              continue;
            }
            if (settled || !waits()) return;
          }
          if (why === CANT_TELL) this.#cantTell(message);
          else this.#letGo(message);
          this.shown?.uncertain?.(id, message.error!);
        } else if (why === TOO_OLD && ranOut(message)) this.#expire(message);
        else this.#fail(message, why);
        return;
    }
    }
  }

  /** Whether the message was sent on here and may still wait for this
      computer to list its session, which it does soon after the move. */
  #awaitsListing(message: Unsent, error: unknown): boolean {
    return message.was !== undefined && words(error) === NOT_OPEN && (this.#unlisted.get(message.id) ?? 0) < COMES_ALONG;
  }

  #letGo(message: Unsent) {
    this.#ended(message);
    message.moved = undefined;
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
        if (up && timer === null) timer = setTimeout(finish, TRIES[0]);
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
    this.#ended(message);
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
    // It went to another computer with its session, which is asked from now on.
    if (!this.#unsent.includes(message) || message.onward) return true;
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
        // Its computer takes the id once, whatever the history says.
        if (message.mail !== undefined && doubts.every((doubt) => doubt.id === message.id)) return false;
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
    if (decisions.some(({ doubt, next }) => next === "ask" && (doubt.id !== message.id || message.mail === undefined))) {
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
      // The computer may have started it for a message it collected.
      if (words(error).endsWith("runs already")) { runs = true; return; }
      if (!outOfReach(error) && !unsure(error))
        for (const message of this.#unsent) if (goes(message)) this.#fail(message, words(error));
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
      void message.state; void message.error; void message.doubtful; void message.asked; void message.moved; void message.undone; void message.unsaid;
      void message.onward; void message.was; void message.movedTo; void message.movedOut;
      const mail = message.mail;
      void mail?.from; void mail?.reached; void mail?.tried; void mail?.offline; void mail?.back; void mail?.direct; void mail?.gone; void mail?.expires;
    }
    this.answers.edited();
    void this.#cancels.length;
    void this.#gone.length;
    void this.unlistedSince;
    void this.approvals;
    void this.commands;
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
      ...(this.text && !this.mixedDraft ? { typedDraft: true } : {}),
      ...(this.#removed.length ? { removed: this.#removed } : {}),
      ...(this.#cancels.length ? { cancels: this.#cancels } : {}),
      ...(this.#gone.length ? { gone: this.#gone } : {}),
      ...(this.images.length ? { addedAt: this.attachments.addedAt } : {}),
      ...(this.attachments.released ? { released: true } : {}),
      ...(this.unlistedSince ? { unlistedSince: this.unlistedSince } : {}),
      ...(Object.keys(this.approvals).length ? { approvals: this.approvals } : {}),
      ...(this.commands.runs.length || this.commands.offers || this.commands.away?.length ? { commands: this.commands } : {}),
      missingImages: this.attachments.needsReattachment, unsent: this.#unsent, doubts, ...this.answers.saved() };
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
    if (goes(message)) this.#ended(message);
    message.state = "dropped";
    message.error = MADE_ROOM;
    this.#wake?.(message.id);
    this.shown?.uncertain?.(message.id, MADE_ROOM);
  }

  forgetImages() {
    this.#expireUndo();
    const lost = this.images.length > 0 || this.attachments.needsReattachment;
    this.attachments.clear();
    if (lost) {
      this.attachments.failed = true;
      this.attachments.problem = "The session was removed. Its draft images were discarded.";
    }
    this.notice = null;
    this.#withdrawals.clear();
    for (const message of [...this.#unsent, ...this.#doubts]) {
      if (!message.images.length) continue;
      message.images = [];
      message.missingImages = true;
      this.#ended(message);
      message.state = "dropped";
      message.error = "Session gone. Its images were removed.";
    }
    this.#wake?.();
  }

  /** Restores words and checks uncertain deliveries before any retry.
      `said` is what the account said of messages while the app was closed. */
  restore(phone: Phone, saved: ReturnType<Outbox["saved"]>, said: Record<string, MailState> = {}) {
    this.#phone ??= accountPhone(phone);
    this.#cancels = [...new Set([...(saved.cancels ?? []), ...this.#cancels])];
    for (const id of this.#cancels) void this.#cancel(id);
    this.answers.restore(saved);
    if (saved.text && !saved.typedDraft) this.mixedDraft = true;
    this.text = [saved.text, this.text].filter((text) => text !== "").join("\n");
    const pending = [...this.#unsent];
    this.images = [...saved.images, ...this.images];
    for (const image of this.images.slice(0, saved.images.length)) confirmed.add(image);
    this.attachments.addedAt ||= saved.addedAt ?? 0;
    if (saved.released) this.attachments.released = true;
    this.approvals = { ...saved.approvals, ...this.approvals };
    this.commands = restoredCommands(saved.commands, this.commands);
    this.unlistedSince ||= saved.unlistedSince ?? 0;
    if (saved.missingImages) this.attachments.failed = true;
    this.#removed = [...new Set([...(saved.removed ?? []), ...this.#removed])];
    const omitted = new Set(this.#removed);
    for (const message of saved.unsent) {
      if (!message.released && message.mail?.from === undefined && !message.text.trim() && !message.images.some(image => image.data)) omitted.add(message.id);
    }
    this.#doubts = [...saved.doubts.filter(item => !omitted.has(item.id) && !this.#doubts.some(live => live.id === item.id)), ...this.#doubts];
    const remaining = saved.unsent.filter(item => !omitted.has(item.id));
    const restored = remaining.filter((saved) => !pending.some((live) => live.id === saved.id)).map((message) => {
      if (message.moved || (message.released && message.state === "dropped")) return message;
      if (message.missingImages && message.state !== "held" && message.mail?.from === undefined) return { ...message, state: "dropped" as const, error: NO_IMAGE, doubtful: true };
      if (message.state === "sending" || message.state === "waiting" || message.state === "held") {
        // It may have been sealed as the app closed, and left there since.
        const mail = message.mail && { ...message.mail, slow: false, tried: true, asked: true };
        return { ...message, ...(mail ? { mail } : {}), state: "waiting" as const, doubtful: message.doubtful || message.state === "held", heldBefore: message.state === "held" || message.heldBefore };
      }
      return message;
    });
    const merged = new Map([...restored, ...pending].map((message) => [message.id, message]));
    const order = new Set([...remaining, ...pending].map((message) => message.id));
    this.#unsent = [...order].map((id) => merged.get(id)!);
    this.#wake?.();
    const scoped = accountPhone(phone);
    for (const message of this.#unsent.filter((message) => restored.some((saved) => saved.id === message.id))) {
      if (message.onward) continue;
      if (message.moved && !message.mail?.back) { void this.#askAfter(scoped, message); continue; }
      if (message.state !== "waiting" && !message.moved) continue;
      if (message.mail?.back) { void this.#bringBack(message); continue; }
      if (asksBack(message)) { void this.#askBack(message); continue; }
      if (message.doubtful) {
        this.#doubts = [...this.#doubts.filter(doubt => doubt.id !== message.id), message];
      }
      this.#last = this.#last.then(() => this.#deliver(scoped, message));
      const state = said[message.id];
      if (state && goes(message) && message.mail?.reached === "phone") this.#answered(message, state);
    }
    void this.#leave();
    void this.look();
    void this.#carryOn();
  }

  /** Forgets all of it. A message on its way is sent no more. */
  clear() {
    this.#expireUndo();
    this.#removed = [];
    this.#cleared = true;
    this.#wake?.();
    this.nudge();
    this.#cancels = [];
    this.#gone = [];
    this.#late = [];
    this.#unsent = [];
    this.#doubts = [];
    this.#asks.clear();
    this.approvals = {};
    this.commands = { runs: [], offers: null };
    this.answers.clear();
    this.#withdrawals.clear();
    this.deliveries.clear();
    this.text = "";
    this.attachments.clear();
  }
}

/** The budget counts the base64 strings as they appear in the sealed file. */
const MAX_IMAGES = 12;
const MAX_DATA = 8 * 1024 * 1024;

/** How long a session must be off its computer's list, and an image kept
    for it, before the image may make room. One that was closed or did not
    start is off the list too, and may be opened again. */
const OFF_LIST = 7 * 24 * 60 * 60 * 1000;
interface Holder { at: number; images: readonly IntegratedImage[]; release: (() => void) | null }

/** Whether `extra` fits beside every image kept. Where it does not, the
    oldest images of sessions their computers have long not listed make
    room, and only where that is enough. */
function fits(owner: Outbox, extra: readonly IntegratedImage[], moving?: string) {
  let count = 0;
  let bytes = 0;
  const add = (images: readonly IntegratedImage[], sign = 1) => {
    count += sign * images.length;
    for (const image of images) bytes += sign * image.data.length;
  };
  const within = () => count <= MAX_IMAGES && bytes <= MAX_DATA;
  add(extra);
  noteListed();
  const now = Date.now();
  const spare: Holder[] = [];
  for (const box of new Set([...boxes.values(), owner])) {
    const holders = box.holders(box === owner ? moving : undefined);
    for (const { images } of holders) add(images);
    if (box !== owner && lists(box) === false)
      spare.push(...holders.filter(({ at, release }) => release !== null && now - Math.max(at, box.unlistedSince) > OFF_LIST));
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

/** Whether its computer lists the session; null where it does not say. One
    that is away says nothing of its sessions, nor does one that lists none,
    as while it quits. */
function lists({ machine, token }: Outbox): boolean | null {
  const list = listed?.();
  if (!list?.inAccount || !connected(list, machine)) return null;
  const rows = list.sessions.filter((row) => row.machine === machine);
  return rows.length === 0 ? null : rows.some((row) => row.token === token);
}

/** Keeps since when each session is off its computer's list. */
function noteListed() {
  for (const box of boxes.values()) {
    const there = lists(box);
    if (there) box.unlistedSince = 0;
    else if (there === false) box.unlistedSince ||= Date.now();
  }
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
  forgetStart();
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

/** A start must survive losing the reply before it goes over the connection. */
export async function saveStart() {
  if (!loaded || !persistNow) throw new Error("Saved words are unavailable.");
  await persistNow();
}

export function savedOutboxes() {
  void revision;
  return JSON.stringify({ version: 1, start: startDraft.current.saved(), boxes: [...boxes.values()].map((box) => box.saved()) });
}

type Saved = ReturnType<Outbox["saved"]>;

/** Adds to `saved` the messages sealed on the phone that it does not hold,
    as when it could not be written after they were. They may have gone
    anywhere already, always under the id they keep. */
async function withOrphans(phone: Phone, saved: Saved[]): Promise<Saved[]> {
  const known = saved.flatMap((box) => [...(box.cancels ?? []), ...(box.answers ?? []).map((answer) => answer.id), ...box.unsent.map((message) => message.id)]);
  // The words of one that was sent on are in the message that took its place.
  const before = saved.flatMap((box) => box.unsent.flatMap(({ was }) => was === undefined ? [] : [was]));
  const gone = [...before, ...saved.flatMap((box) => [...(box.gone ?? []), ...(box.removed ?? [])])];
  // Left where they are, they are found the next time.
  const orphans = await phone.mail?.({ ask: "orphans", messages: known, gone }).catch(() => null) as MailOrphan[] | null | undefined;
  for (const { machine, token, message: id, text, from, written, was, answer, images = [], missingImages } of orphans ?? []) {
    // The words went on under this id, which the page could not keep.
    if (was) for (const box of saved) {
      box.unsent = box.unsent.filter((message) => message.id !== was);
      box.doubts = box.doubts.filter((message) => message.id !== was);
    }
    let box = saved.find((box) => box.machine === machine && box.token === token);
    if (box === undefined) saved.push(box = { machine, token, text: "", images: [], missingImages: false, unsent: [], doubts: [] });
    // An answer the page does not know of is done with, and is no message.
    if (answer) {
      box.cancels = [...(box.cancels ?? []), id];
      continue;
    }
    // The app ended as this was sent, before it kept that the draft is gone.
    if (!was && !missingImages && !box.missingImages && box.text.trim() === text.trim() && JSON.stringify(box.images) === JSON.stringify(images))
      Object.assign(box, { text: "", images: [], addedAt: undefined });
    const at = written * 1000;
    const next = box.unsent.findIndex((message) => (message.at ?? 0) > at);
    box.unsent.splice(next < 0 ? box.unsent.length : next, 0,
      { at, id, text, images, ...(missingImages ? { missingImages } : {}), state: "waiting", error: null, alike: -1, doubtful: true, asked: false, ...(was ? { was } : {}), mail: { reached: "phone", from, written, tried: true, direct: true } });
  }
  return saved;
}

/** What the account said of `messages` as they were left there, also by the
    phone's system. The account is asked nothing. */
async function saidOf(phone: Phone | null, messages: readonly Unsent[]): Promise<Record<string, MailState>> {
  if (!phone?.mail || messages.length === 0) return {};
  const said = await phone.mail({ ask: "said", messages: messages.map(({ id }) => id) }).catch(() => null);
  return (said ?? {}) as Record<string, MailState>;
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
  const look = () => {
    if (stopped || document.visibilityState === "hidden") return;
    for (const box of boxes.values()) void box.learn().then(() => { box.nudge(); void box.look(); });
  };
  const looks = setInterval(() => {
    if (document.visibilityState !== "hidden") for (const box of boxes.values()) void box.look();
  }, LOOK_EVERY);
  document.addEventListener("visibilitychange", look);
  window.addEventListener("online", look);
  let joined = "";
  const connects = $effect.root(() => {
    $effect(() => {
      const live = list?.();
      const now = live ? live.machines.filter((row) => connected(live, row.device)).map((row) => row.device).sort().join() : "";
      const more = now !== joined && now !== "";
      joined = now;
      if (more) untrack(look);
    });
  });
  const hidden = () => {
    if (document.visibilityState !== "hidden") return;
    void flush().catch(() => {});
    // The phone asks its system once more to leave them, where that failed.
    for (const box of boxes.values()) void box.learn();
  };
  const load = async () => {
    try {
      if (!loaded && scoped.outgoing) {
        const words = await scoped.outgoing();
        if (stopped) return;
        const saved = words === null ? { version: 1, boxes: [] } : JSON.parse(words) as { version: number; boxes: Saved[]; start?: SavedStart };
        if (saved.version !== 1 || !Array.isArray(saved.boxes)) throw new Error("Unknown saved words");
        // Nothing is sealed until this is answered or fails.
        const all = await withOrphans(scoped, saved.boxes);
        const said = await saidOf(scoped, all.flatMap((box) => box.unsent.filter(({ mail }) => mail?.reached === "phone")));
        if (stopped) return;
        startDraft.current.restore(saved.start);
        for (const box of all) outboxOf(box.machine, box.token).restore(scoped, box, said);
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
        untrack(noteListed);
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
        startDraft.current.saved();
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
    connects();
    clearInterval(looks);
    document.removeEventListener("visibilitychange", look);
    window.removeEventListener("online", look);
    document.removeEventListener("visibilitychange", hidden);
    if (timer !== null) clearTimeout(timer);
    if (checkpoint !== null) clearTimeout(checkpoint);
  };
}

/** The message with this id, or whose words were in it before they went on
    to another computer, and the session it is written to. */
export function writtenTo(id: string): { machine: string; token: string; id: string } | null {
  for (const { machine, token, unsent } of boxes.values()) {
    const message = unsent.find((message) => message.id === id || message.was === id);
    if (message) return { machine, token, id: message.id };
  }
  return null;
}

/** Everything written, per session. */
export function allOutboxes(): Outbox[] {
  void revision;
  return [...boxes.values()];
}

/** Sessions whose words still need the person, even when absent from the list. */
export function pendingOutboxes() {
  void revision;
  return [...boxes.values()].filter((box) => box.pending);
}
