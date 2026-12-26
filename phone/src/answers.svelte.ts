/**
 * The answers given on this phone to what a session's agent asks, until it
 * is known what became of each. One is only ever used for the request it was
 * given to: it names the run, the time that serves it and the mark the
 * request was put with, and the computer uses it for no other.
 *
 * An answer goes straight to the computer where the conversation is
 * connected, and is left in the account at the same time, both under one
 * id, which the computer uses once. With the computer away it waits in the
 * account. A secret answer is never kept here, nor left there: it only goes
 * straight. Declining to give one holds no secret, and may wait.
 *
 * What became of it              What is shown
 * The computer used it           Nothing: the agent goes on
 * The request was over           A quiet line that it was not used
 * Refused, the request open      The request again, with why, once it is
 *                                taken back
 * Taken back                     The request again, as it was answered
 * It waited for three days       A quiet line that it was not used
 *
 * An answer is taken back in the account first, and at the computer too
 * where it may have it. The request takes another only once no one uses the
 * first.
 *
 * An answer goes straight only once the phone's disk says that it does, and
 * is taken back only once that says so. So of one that an app left behind,
 * only what its disk says did not go straight did not.
 */

import { SvelteSet } from "svelte/reactivity";
import type { Request } from "$lib/conversation.svelte";
import { cut } from "$lib/requestAsk";
import { choiceLabel } from "$lib/thread";
import type { PermissionChoice } from "./core";
import { ANOTHER_RUN, NOT_RUNNING, completed, outOfReach, unsure, words, type ConversationMethod, type MailAsk, type MailStand, type MailState } from "./phone";
import { dropsAt, forgotten, ranOut } from "./waits";
import type { AskDraft, Mail, Standing, TakenStates } from "./outbox.svelte";

type Asked = Request["asked"];

/** What an answer says: a permission's choice, with the words of a deny, or
    a question's answers, null where it is declined. */
export type Given = { choice: PermissionChoice; message?: string } | { answers: string[][] | null };

/** The request an answer is for, as it was put. */
export interface AskedOnce { request: string; run: string; instance: string; mark: string }

export interface SentAnswer extends AskedOnce {
  id: string;
  /** When it was given, in milliseconds. */
  at: number;
  asked: Asked;
  given: Given;
  mail: Mail;
  /** The account does not take it, so it goes only straight. */
  only?: boolean;
  /** Why it is taken back, where the user did not ask for that. */
  why?: Reopened;
}

/** An answer that was not used, or whose use can't be told, until it was
    seen: `late` where the request was over, `used` where it was taken back
    after it was used. */
export interface Unused { id: string; label: string; why: "late" | "expired" | "computer-gone" | "session-gone" | "moved" | "unknown" | "used"; /** Its computer is no longer in the account. */ gone?: boolean }

/** Why a request takes an answer again: the phone could not leave it in the
    account, or what the computer said. */
export type Reopened = { away: true } | { why: string } | null;

/** The conversation on screen, told what becomes of its answers. */
export interface ShownAnswers {
  /** The computer hears this phone in this conversation now. */
  live(): boolean;
  given(answer: SentAnswer): void;
  over(answer: SentAnswer): void;
  reopened(answer: SentAnswer, why: Reopened): void;
  /** The answer has no way through the account and goes as one that is not
      kept here. Answers whether its request still waits as it was put. */
  plain(answer: SentAnswer): boolean;
  restored(): void;
}

/** What the answers need of the session's outbox. */
export interface Post {
  ready(): Promise<unknown>;
  save(): Promise<void>;
  /** The same, answering whether it is on the phone's disk now. */
  keeps(): Promise<boolean>;
  call<T>(method: ConversationMethod, params: Record<string, unknown>): Promise<T>;
  mail(ask: MailAsk): Promise<unknown>;
  seal(answer: SentAnswer): Promise<{ from: string; written: number } | null>;
  /** Has the account give the answer to no one, and forgets its bytes. */
  letGo(id: string): void;
  forget(id: string): void;
  keepAsk(request: string, draft: AskDraft): void;
  draft(text: string): void;
}

/** Whether what is kept as `id` was ever sealed, as far as the page and the
    phone's disk can tell; null where the phone did not say. The disk keeps
    no trace of one that old, so it may have been. */
export async function wasSealed(mail: (ask: MailAsk) => Promise<unknown>, id: string, { from, reached }: Mail, at?: number): Promise<boolean | null> {
  if (from !== undefined || reached !== "phone" || forgotten({ at })) return true;
  const sealed = await mail({ ask: "sealed", messages: [id] }).catch(() => null) as string[] | null | undefined;
  return sealed ? sealed.includes(id) : null;
}

const OFFLINE_AFTER = 5000;
const TRIES = [2000, 60_000] as const;

/** What the computer says where the request takes no answer any more. */
const isOver = (why: string) => why === ANOTHER_RUN || why === NOT_RUNNING || why.includes("is not waiting on that") || why.includes("was taken back");
const CANT_TELL = "can't tell whether that answer was used";
const TOO_OLD = "that answer is too old";
const BEING_GIVEN = "that answer is being given";

/** Whether what `given` says holds a secret, which stays off the disk and
    out of the account. */
export function holdsSecret(asked: Asked, given: Given): boolean {
  return asked.type === "questionAsked" && "answers" in given && given.answers !== null && asked.questions.some((question) => question.secret);
}

/** What the answer is called in a line: the choice's words, or what was
    answered. */
export function labelOf({ asked, given }: Pick<SentAnswer, "asked" | "given">): string {
  if ("answers" in given) return given.answers === null ? "Skip" : cut(given.answers.map((each) => each.join(", ")).join("; "));
  const offer = asked.type === "permissionAsked" ? asked.choices.find((each) => each.choice === given.choice) : undefined;
  return offer?.label ?? choiceLabel(offer ?? { choice: given.choice, remembers: null, message: false });
}

/** The draft the answer was given from. */
function draftOf({ asked, given }: SentAnswer): AskDraft {
  if (!("answers" in given) || asked.type !== "questionAsked") return { picked: [], own: [], secret: [], deny: "message" in given ? given.message ?? "" : "" };
  const options = asked.questions.map((question) => new Set(question.options.map((option) => option.label)));
  const of = (at: number, picked: boolean) => (given.answers?.[at] ?? []).filter((each) => options[at].has(each) === picked);
  return {
    picked: options.map((_, at) => of(at, true)),
    own: options.map((_, at) => of(at, false).join("\n")),
    secret: asked.questions.map((question) => question.secret === true),
    deny: "",
  };
}

/** The request an answer is for, as it was put. An older computer gives no
    mark. */
export interface Put { request: string; run: string | null; instance: string | null; mark?: string }

/** What is kept for a request goes by all that names the one time it was
    put: ids are used again. */
export const askKeyOf = ({ instance, run, request, mark }: Put) => JSON.stringify([instance, run, request, mark ?? null]);

export class Answers {
  readonly #post: Post;
  shown: ShownAnswers | null = null;
  list = $state<SentAnswer[]>([]);
  unused = $state<Unused[]>([]);
  /** Those the phone's disk says go straight to the computer. */
  #direct = new Set<string>();
  /** Those on their way straight to the computer. */
  #going = new SvelteSet<string>();
  #sealing = new Map<string, Promise<void>>();
  #leaving = new Set<string>();
  #backing = new Set<string>();
  /** Those that waited too long, while the account is asked. */
  #ending = new Set<string>();
  #pauses = new Set<() => void>();
  #checksSoon = false;
  #looking = false;
  #cleared = false;

  constructor(post: Post) {
    this.#post = post;
  }

  /** The answer given to a request as it was put, or none. */
  to(asked: Asked): SentAnswer | null {
    return this.list.find((answer) => answer.request === asked.request && answer.mark === asked.mark) ?? null;
  }

  /** Whether the answer is on its way straight to the computer, which says
      in a moment what became of it. */
  going(answer: SentAnswer): boolean {
    return this.#going.has(answer.id) && !answer.mail.back;
  }

  standing(answer: SentAnswer, now = Date.now()): Standing {
    const { mail } = answer;
    if (mail.back) return { at: mail.gone ? "unsure" : "back", take: false };
    if (mail.direct && mail.reached !== "computer" && ranOut(answer, now)) return { at: "unseen", take: true };
    if (mail.reached !== "phone") return { at: mail.reached, take: true };
    return mail.offline ? { at: "offline", take: true } : { at: "sending", take: mail.slow === true };
  }

  /** When the answer, which waited for a day, is dropped. Null for one the
      computer may have, which is never said to be dropped. */
  drops(answer: SentAnswer, now: number): string | null {
    const { back, direct, reached } = answer.mail;
    return back || direct || reached === "computer" ? null : dropsAt(answer, now);
  }

  computerAway() {
    for (const { mail } of this.list) if (mail.reached === "account") mail.reached = "away";
  }

  nudge() {
    for (const end of [...this.#pauses]) end();
  }

  #pause(ms: number): Promise<void> {
    return new Promise((resolve) => {
      const end = () => { clearTimeout(timer); this.#pauses.delete(end); resolve(); };
      const timer = setTimeout(end, ms);
      this.#pauses.add(end);
    });
  }

  #kept(answer: SentAnswer) { return !this.#cleared && this.list.includes(answer); }
  #waits(answer: SentAnswer) { return this.#kept(answer) && !answer.mail.back; }
  #live() { return this.shown?.live() === true; }

  /** Sends the answer to the request `once`. */
  give(once: AskedOnce, asked: Asked, given: Given) {
    const live = this.#live();
    this.unused = [];
    this.list.push({ ...once, id: crypto.randomUUID(), at: Date.now(), asked: $state.snapshot(asked) as Asked, given, mail: { reached: "phone", direct: live } });
    const answer = this.list.at(-1)!;
    if (live) void this.#straight(answer, true);
    void this.#leave(answer);
  }

  #seal(answer: SentAnswer): Promise<void> {
    const under = this.#sealing.get(answer.id);
    if (under) return under;
    if (answer.mail.from !== undefined || answer.only) return Promise.resolve();
    const sealing = (async () => {
      await this.#post.ready();
      if (!this.#kept(answer)) return;
      await this.#post.save();
      if (!this.#kept(answer)) return;
      const sealed = await this.#post.seal(answer);
      if (sealed === null) {
        if (!this.#kept(answer)) return;
        // One of an app that ended may be in the account all the same.
        if (answer.mail.tried) return this.#giveUp(answer, { away: true });
        if (!this.#live() || answer.mail.back) return this.#reopen(answer, answer.mail.back ? null : { away: true });
        this.#remove(answer);
        this.#post.keepAsk(askKeyOf(answer), draftOf(answer));
        if (!this.shown?.plain(answer)) this.#over(answer, "late");
        return;
      }
      Object.assign(answer.mail, { ...sealed, tried: true });
      if (!this.#kept(answer)) { if (!this.#cleared) this.#post.letGo(answer.id); return; }
      await this.#post.save();
    })().finally(() => this.#sealing.delete(answer.id));
    this.#sealing.set(answer.id, sealing);
    return sealing;
  }

  async #asked(ask: "deposit" | "takeBack", message: string): Promise<MailState> {
    try { return await this.#post.mail({ ask, message }) as MailState; } catch { return "busy"; }
  }

  /** Leaves the answer in the account, trying until that says how it
      stands. */
  async #leave(answer: SentAnswer) {
    if (this.#leaving.has(answer.id)) return;
    this.#leaving.add(answer.id);
    const { mail } = answer;
    const since = Date.now();
    let wait: number = TRIES[0];
    try {
      await this.#seal(answer);
      while (this.#waits(answer) && mail.reached === "phone" && !answer.only && !ranOut(answer)) {
        const state = await this.#asked("deposit", answer.id);
        if (!this.#waits(answer)) return;
        if (state === "refused") {
          // Why, only its stand says.
          mail.reached = "account";
          mail.offline = mail.slow = false;
          void this.look();
          return;
        }
        if (state !== "offline" && state !== "busy") return this.#stood(answer, state);
        mail.asked = true;
        const left = since + OFFLINE_AFTER - Date.now();
        if (state === "busy") {
          mail.offline = false;
          if (left <= 0) mail.slow = true;
        } else if (navigator.onLine === false || left <= 0) mail.offline = true;
        await this.#pause(!mail.offline && !mail.slow && left > 0 ? Math.min(wait, left) : wait);
        wait = Math.min(wait * 2, TRIES[1]);
      }
    } finally {
      this.#leaving.delete(answer.id);
    }
  }

  /** Takes in how the account says the answer stands. */
  #stood(answer: SentAnswer, state: MailState, stand?: MailStand) {
    const { mail } = answer;
    mail.offline = mail.slow = false;
    switch (state) {
      case "waiting":
        if (mail.reached === "phone") mail.reached = "account";
        if (stand?.expires !== undefined) mail.expires = stand.expires;
        return;
      case "taken":
        mail.reached = "computer";
        void this.check([answer]);
        return;
      case "unfit":
        answer.only = true;
        this.#post.forget(answer.id);
        if (!mail.direct) this.#notTaken(answer);
        return;
      case "offline": case "busy":
        return;
      case "taken-back":
        // Taken back by an app that ended before it kept that.
        mail.back = true;
        void this.#takeBack(answer);
        return;
      case "refused":
        if (stand?.moved) return this.#over(answer, "moved");
        if (stand?.sessionGone) return this.#over(answer, "session-gone");
        if (stand?.requestOver) return this.#over(answer, "late");
        return this.#reopen(answer, { why: "The computer refused the answer." });
      case "expired":
        // One that may have gone straight, only the computer knows.
        if (mail.direct) void this.check([answer]);
        else this.#over(answer, forgotten(answer) ? "unknown" : state);
        return;
      case "computer-gone": case "computer-gone-unsure":
        this.#computerGone(answer, state);
    }
  }

  /** Ends the answers that waited too long. Those the account holds are ended
      once it was asked how they stand. */
  #endOld() {
    const old = this.list.filter((answer) => this.#waits(answer) && answer.mail.reached !== "computer" && ranOut(answer));
    const straight = old.filter(({ mail }) => mail.direct);
    if (straight.length > 0) void this.check(straight);
    for (const answer of old) if (!answer.mail.direct && answer.mail.reached === "phone") void this.#end(answer);
  }

  async #end(answer: SentAnswer) {
    const { id, mail } = answer;
    if (this.#ending.has(id)) return;
    this.#ending.add(id);
    const still = () => this.#waits(answer) && ranOut(answer) && !mail.direct;
    try {
      await this.#post.ready();
      await this.#sealing.get(id);
      if (!still()) return;
      if (mail.tried && !answer.only) {
        const state = await this.#asked("takeBack", id);
        if (!still() || state === "offline" || state === "busy" || state === "waiting") return;
        if (state === "refused") {
          mail.reached = "account";
          void this.look();
          return;
        }
        if (state === "taken" || state === "computer-gone" || state === "computer-gone-unsure") return this.#stood(answer, state);
        // It may have been taken so long ago that the account forgot it.
        if (state === "expired" && forgotten(answer)) return this.#over(answer, "unknown");
        if (state !== "taken-back" && state !== "expired") {
          // Not taken back, so the computer may have it from the account.
          mail.direct = true;
          void this.#post.save();
          void this.check([answer]);
          return;
        }
      }
      this.#over(answer, "expired");
    } finally {
      this.#ending.delete(id);
    }
  }

  /** Asks the account about the answers it holds. */
  async look() {
    this.#endOld();
    const there = this.list.filter(({ mail }) => (mail.reached === "account" || mail.reached === "away") && !mail.back);
    if (this.#looking || there.length === 0) return;
    this.#looking = true;
    try {
      const stands = await this.#post.mail({ ask: "stands", messages: there.map(({ id }) => id) }).catch(() => null) as Record<string, MailStand> | null | undefined;
      if (!stands) return;
      for (const answer of there) {
        if (!this.#waits(answer) || answer.mail.reached === "computer") continue;
        const stand = stands[answer.id];
        if (stand) {
          this.#stood(answer, stand.state, stand);
          // The account's clock may be behind.
          if (stand.state === "waiting" && ranOut(answer) && !answer.mail.direct) void this.#end(answer);
        } else if (ranOut(answer)) {
          if (!answer.mail.direct) void this.#end(answer);
        } else {
          // One the account lost is left there once more.
          answer.mail.reached = "phone";
          answer.mail.asked = true;
          void this.#leave(answer);
        }
      }
    } finally {
      this.#looking = false;
    }
  }

  /** Gives the answer straight to the computer. `first` where it can't have
      gone there before. */
  async #straight(answer: SentAnswer, first = false) {
    if (this.#going.has(answer.id) || !this.#waits(answer)) return;
    this.#going.add(answer.id);
    const { id, request, run, instance, mark, mail, asked } = answer;
    try {
      await this.#seal(answer);
      if (!this.#waits(answer)) return;
      if (!this.#live()) {
        if (first) this.#never(answer);
        return;
      }
      if (!this.#direct.has(id)) {
        const before = mail.direct && !first;
        mail.direct = true;
        if (await this.#post.keeps()) this.#direct.add(id);
        if (!this.#waits(answer)) return;
        if (!this.#direct.has(id)) {
          if (!before) this.#never(answer);
          this.#checkSoon();
          return;
        }
        if (!this.#live()) {
          if (!before) this.#never(answer);
          return;
        }
      }
      await this.#post.call(asked.type === "permissionAsked" ? "integrated_answer" : "integrated_reply",
        { ...$state.snapshot(answer.given), request, run, instance, mark, answer: id, signed: { from: mail.from, written: mail.written } });
      if (this.#kept(answer)) this.done(answer);
    } catch (error) {
      if (!this.#kept(answer)) return;
      if (completed(error)) return this.done(answer);
      // The take-back asks the computer itself.
      if (mail.back) return;
      const why = words(error);
      if (outOfReach(error)) {
        if (first) this.#never(answer);
        if (answer.only && first) this.#notTaken(answer);
      } else if (unsure(error) || why === BEING_GIVEN) this.#checkSoon();
      else if (why.includes(CANT_TELL)) this.#over(answer, "unknown");
      else if (why.includes(TOO_OLD) && ranOut(answer)) this.#over(answer, "expired");
      else if (isOver(why)) await this.check([answer], () => true);
      else this.#giveUp(answer, { why });
    } finally {
      this.#going.delete(id);
    }
  }

  /** The answer did not go straight, however far it was from that. */
  #never(answer: SentAnswer) {
    answer.mail.direct = false;
    this.#direct.delete(answer.id);
  }

  #checkSoon() {
    if (this.#checksSoon) return;
    this.#checksSoon = true;
    void this.#pause(TRIES[0]).then(() => {
      this.#checksSoon = false;
      if (!this.#cleared) void this.check();
    });
  }

  /** What the computer made of the answers `ids`; null where it did not
      say. */
  async #states(ids: string[]): Promise<TakenStates | null> {
    if (!this.#live()) return null;
    try {
      return (await this.#post.call<{ states?: TakenStates } | null>("integrated_taken", { messages: ids }))?.states ?? {};
    } catch { return null; }
  }

  /** Asks the computer what became of the answers. `gone` says of one
      whether its request is open there no more. */
  async check(of: readonly SentAnswer[] = this.list, gone: (answer: SentAnswer) => boolean = () => false) {
    const asked = of.filter((answer) => this.#waits(answer));
    if (asked.length === 0) return;
    const states = await this.#states(asked.map(({ id }) => id));
    if (states === null) {
      if (this.#live()) this.#checkSoon();
      return;
    }
    for (const answer of asked) {
      if (!this.#waits(answer)) continue;
      switch (states[answer.id]) {
        case "given": this.done(answer); break;
        case "passed": this.#over(answer, "late"); break;
        case "refused": this.#giveUp(answer, { why: "The computer refused the answer." }); break;
        case "unknown": this.#over(answer, "unknown"); break;
        case "held": case "handing":
          answer.mail.reached = "computer";
          this.#checkSoon();
          break;
        default:
          if (gone(answer)) this.#over(answer, "late");
          // By then the computer may have let go of what it knew of it.
          else if (forgotten(answer)) this.#over(answer, "unknown");
          else if (answer.mail.reached !== "computer" && ranOut(answer)) this.#over(answer, "expired");
          else if (answer.mail.reached === "phone") void this.#straight(answer);
          else if (answer.mail.reached === "computer") this.#checkSoon();
      }
    }
  }

  #remove(answer: SentAnswer) {
    this.list = this.list.filter((each) => each !== answer);
  }

  /** The computer used the answer. */
  done(answer: SentAnswer) {
    if (answer.mail.back) this.unused = [...this.unused, { id: answer.id, label: labelOf(answer), why: "used" }];
    this.#remove(answer);
    this.#post.forget(answer.id);
    this.shown?.given(answer);
    void this.#post.save();
  }

  /** The answer is used for nothing, or no one can tell. The user's own
      words are theirs again, except for a secret. */
  #over(answer: SentAnswer, why: Unused["why"], gone = false) {
    this.unused = [...this.unused, { id: answer.id, label: labelOf(answer), why, ...(gone ? { gone } : {}) }];
    this.#remove(answer);
    this.#post.letGo(answer.id);
    const { own, secret, deny } = draftOf(answer);
    const text = [...own.filter((_, at) => !secret[at]), deny].map((each) => each.trim()).filter((each) => each !== "").join("\n");
    if (text !== "") this.#post.draft(text);
    this.shown?.over(answer);
    void this.#post.save();
  }

  /** The computer is no longer in the account. Where it may have had the
      answer before, no one can tell whether it used it. */
  #computerGone(answer: SentAnswer, state: "computer-gone" | "computer-gone-unsure") {
    if (state === "computer-gone-unsure" || answer.mail.direct) this.#over(answer, "unknown", true);
    else this.#over(answer, state);
  }

  #open(answer: SentAnswer, why: Reopened) {
    this.#post.keepAsk(askKeyOf(answer), draftOf(answer));
    this.shown?.reopened(answer, why);
    void this.#post.save();
  }

  /** Has the request take an answer again, with why, once no one uses this
      one: what the computer refused may still be in the account. */
  #giveUp(answer: SentAnswer, why: Reopened) {
    if (answer.mail.back) return;
    answer.why = why;
    this.#back(answer);
  }

  /** The account does not take the answer, and it did not go straight. Where
      the account may have it from before, the computer is asked first. */
  #notTaken(answer: SentAnswer) {
    if (answer.mail.asked) this.#giveUp(answer, { why: "Answer again." });
    else this.#reopen(answer, { away: true });
  }

  /** The request takes an answer again. No one uses this one any more. */
  #reopen(answer: SentAnswer, why: Reopened) {
    this.#remove(answer);
    this.#post.letGo(answer.id);
    this.#open(answer, why);
  }

  /** Takes the answer back, so that the request can be answered another
      way. */
  change(id: string) {
    const answer = this.list.find((each) => each.id === id);
    if (answer !== undefined && !answer.mail.back) this.#back(answer);
  }

  #back(answer: SentAnswer) {
    answer.mail.back = true;
    this.nudge();
    void this.#takeBack(answer);
  }

  async #takeBack(answer: SentAnswer) {
    const { id, mail } = answer;
    if (this.#backing.has(id)) return;
    this.#backing.add(id);
    let wait: number = TRIES[0];
    try {
      await this.#sealing.get(id);
      while (this.#kept(answer) && !await this.#post.keeps()) {
        await this.#pause(wait);
        wait = Math.min(wait * 2, TRIES[1]);
      }
      wait = TRIES[0];
      // The account takes no more word of it.
      if (answer.only && mail.tried) mail.gone = true;
      let atComputer = mail.reached === "computer" || mail.gone === true || answer.only === true;
      if (this.#kept(answer) && !mail.tried && !mail.direct) return this.#reopen(answer, answer.why ?? null);
      while (this.#kept(answer)) {
        if (!atComputer) {
          const state = await this.#asked("takeBack", id);
          if (!this.#kept(answer)) return;
          if (state === "computer-gone-unsure" || (state === "computer-gone" && mail.direct)) return this.#computerGone(answer, state);
          if (state === "taken") atComputer = true;
          else if (state !== "offline" && state !== "busy" && state !== "waiting") {
            // What the computer refused it uses no more, however it came.
            const sealed = state !== "unfit" || await wasSealed((ask) => this.#post.mail(ask), id, mail, answer.at);
            if (!this.#kept(answer)) return;
            const ended = state === "unfit" ? !sealed : state !== "expired" || !forgotten(answer);
            if (sealed !== null) {
              if ((ended && !mail.direct) || state === "refused") return this.#reopen(answer, answer.why ?? null);
              atComputer = mail.gone = true;
              void this.#post.save();
            }
          }
        }
        if (atComputer && this.#live() && await this.#withdrawn(answer)) return;
        if (!this.#kept(answer)) return;
        await this.#pause(wait);
        wait = Math.min(wait * 2, TRIES[1]);
      }
    } finally {
      this.#backing.delete(id);
    }
  }

  /** Has the computer not use the answer. Answers whether it said. */
  async #withdrawn(answer: SentAnswer): Promise<boolean> {
    const { id, mail } = answer;
    try {
      await this.#post.call("integrated_withdraw", { message: id, ...(mail.from === undefined ? {} : { signed: { from: mail.from, written: mail.written } }) });
    } catch (error) {
      if (!this.#kept(answer)) return true;
      if (!completed(error)) {
        if (outOfReach(error) || unsure(error)) return false;
        const states = await this.#states([id]);
        const state = states?.[id];
        if (!this.#kept(answer)) return true;
        // One it does not know may still come, until it is too old to be used.
        const over = states !== null && state === undefined && ranOut(answer);
        if (over && forgotten(answer)) { this.#over(answer, "unknown"); return true; }
        if (state === "given") { this.done(answer); return true; }
        if (state === "unknown") { this.#over(answer, "unknown"); return true; }
        if (state !== "passed" && state !== "refused" && !over) return false;
      }
    }
    if (this.#kept(answer)) this.#reopen(answer, answer.why ?? null);
    return true;
  }

  /** The user saw what was not used. */
  seen() {
    if (this.unused.length > 0) this.unused = [];
  }

  edited() {
    void this.unused.length;
    for (const { mail, only, why } of this.list) {
      void only; void why; void mail.from; void mail.reached; void mail.tried; void mail.offline; void mail.back; void mail.direct; void mail.gone; void mail.expires;
    }
  }

  saved() {
    return { ...(this.list.length ? { answers: this.list } : {}), ...(this.unused.length ? { unused: this.unused } : {}) };
  }

  restore({ answers = [], unused = [] }: { answers?: SentAnswer[]; unused?: Unused[] }) {
    const known = (list: { id: string }[], id: string) => list.some((each) => each.id === id);
    this.unused = [...unused.filter(({ id }) => !known(this.unused, id)), ...this.unused];
    // It may have been sealed as the app closed, and left there since. It
    // went straight too, unless the disk says that it did not.
    const back = answers.filter(({ id }) => !known(this.list, id)).map((answer) => ({ ...answer, mail: { ...answer.mail, slow: false, tried: true, asked: true, direct: answer.mail.direct !== false } }));
    if (back.length === 0) return;
    this.list = [...back, ...this.list];
    const restored = this.list.slice(0, back.length);
    this.shown?.restored();
    for (const answer of restored) {
      if (answer.mail.back) void this.#takeBack(answer);
      else if (answer.mail.reached === "phone") void this.#leave(answer);
    }
    void this.look();
  }

  clear() {
    this.#cleared = true;
    this.list = [];
    this.unused = [];
    this.nudge();
  }
}
