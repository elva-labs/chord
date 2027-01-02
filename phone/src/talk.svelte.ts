import { cards, unpaired, Files, type Presentation } from "./presentations";
import { cutAtGap, forThread, joinHistory, historyStart, restoreHistory, resetPrefix, uncertainStart, type HistoryRead, type ReadHistory } from "./historyParts";
import { accountPhone, connected } from "./phone";
import { following } from "./sessions.svelte";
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
 * the conversation is read again from its last known item, and once more where it was told
 * so while it was read.
 *
 * Every call names the session it is of. What the user writes goes through
 * the session's outbox, which delivers it and starts a session that runs no
 * process; a conversation read again shows what the outbox still holds.
 *
 * An answer to what the agent asks goes through the outbox too, where the
 * account may hold it. While the computer is away the request it is for is
 * put back from there, so that the answer can still be changed.
 *
 * The conversation outlives the screen while the app is locked, so it
 * catches up from where it was once the screen is back.
 */

import { Conversation, type Message, type Request } from "$lib/conversation.svelte";
import { ahead } from "$lib/instructions";
import { withImagesOf } from "$lib/historyImages";
import { aroundSnapshot, runOf, seqOf, snapshotSeq } from "$lib/snapshotPlace";
import { carrySteps, placeSteps } from "$lib/steps.svelte";
import { isOwn, mcpName } from "$lib/thread";
import type { Part } from "$lib/conversation.svelte";
import type { CurrentPlan, HistoryOf, IntegratedHistory, IntegratedImage, IntegratedRunsOn, IntegratedSnapshot, IntegratedSettings, HarnessMode, ReadsOnlyHold, PermissionChoice } from "./core";
import { askKeyOf, holdsSecret, type Given, type Put, type SentAnswer } from "./answers.svelte";
import { onceOpen } from "./gate.svelte";
import { phoneWords } from "$lib/instructions";
import { outboxOf, type Outbox } from "./outbox.svelte";
import { ANOTHER_RUN, unsure, completed, NO_CONVERSATION, NOT_RUNNING, words, type ListedSession, type ConversationItem, type ConversationMethod, type FollowedEvent, type Phone } from "./phone";

/** Stream sequence and run id are separate from the request in a snapshot. */
function content(asked: Request["asked"]) {
  return JSON.stringify({ ...asked, id: undefined, seq: undefined });
}

async function evidence(params: Record<string, unknown>, reply: boolean, secrets: number[]): Promise<string> {
  const answers = Array.isArray(params.answers) ? params.answers.map((value, at) => secrets.includes(at) ? null : value) : null;
  const text = JSON.stringify(reply ? answers : [params.choice ?? null, params.message ?? null]);
  const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** Where reading the conversation stands. */
export type Phase = "reading" | "open" | "failed";

/** The conductor's calls that wait on the desktop's own window. */
const WINDOW_TOOLS = ["secret_ask", "start"];

/** Whether something the agent waits on can be settled only in a window
    on the machine: a request to open a web page in its browser, or a call
    of Chord's own tools that the window carries out. */
export function onlyOnTheMachine(conversation: Conversation, shown?: Request): boolean {
  if (shown?.asked.type === "permissionAsked" && shown.asked.conduct) return false;
  if ((shown ? [shown] : conversation.open).some((request) => request.asked.type === "permissionAsked" && request.asked.page !== undefined))
    return true;
  const waits = (parts: Part[]): boolean =>
    parts.some((part) => {
      if (part.kind !== "tool") return false;
      const named = mcpName(part.name);
      if ((!shown || ("call" in shown.asked && shown.asked.call === part.call)) && !part.done && named !== null && isOwn(named.server) && WINDOW_TOOLS.includes(named.tool)) return true;
      return waits(part.parts);
    });
  const turn = conversation.turn;
  return turn !== null && conversation.entries.some((entry) => entry.kind === "agent" && entry.turn === turn.id && waits(entry.parts));
}

type HarnessControls = { modes: HarnessMode[]; readsOnly: ReadsOnlyHold; compact: boolean };

type OpenStages = Omit<import("./phone").DrawTiming, "drawn">;

export class Talk {
  readonly machine: string;
  readonly token: string;
  conversation = $state(new Conversation());
  canCutHistory?: () => boolean;
  /** A snapshot from the machine has settled the initial request list. */
  requestsLoaded = $state(false);
  cacheRead = $state(false);
  phase = $state<Phase>("reading");
  /** Why the conversation could not be read. */
  why = $state<string | null>(null);
  /** A process runs for the session; null until it is known. */
  running = $state<boolean | null>(null);
  /** Why the last change of model or effort was refused. */
  configureError = $state<string | null>(null);

  run = $state<string | null>(null);
  reconnectingRequest = $state.raw<Request["asked"] | null>(null);
  answerNotice = $state<string | null>(null);
  get #answers() { return this.#outbox.deliveries; }
  #timers = new Set<ReturnType<typeof setTimeout>>();
  #phone: Phone;
  #openedAt = performance.now();
  #drawn = false;
  #times: OpenStages = {};

  #mark(stage: keyof OpenStages) {
    if (!this.#drawn) this.#times[stage] = performance.now();
  }

  drawn(tappedAt = this.#openedAt) {
    if (this.#drawn || this.#closed) return;
    this.#drawn = true;
    const elapsed = (at?: number) => at === undefined ? undefined : Math.max(0, Math.round(at - tappedAt));
    void this.#phone.conversationDrawn?.({
      drawn: elapsed(performance.now())!,
      cache: elapsed(this.#times.cache),
      follow: elapsed(this.#times.follow),
      snapshot: elapsed(this.#times.snapshot),
      history: elapsed(this.#times.history),
    }).catch(() => {});
  }

  #outbox: Outbox;
  /** The last item taken, and the last the app told, which is further on
      while some are asked for. */
  #last = 0;
  #newest = 0;
  #following = $state(false);
  #refollowing = false;
  #closed = $state(false);
  #closing: Promise<void> = Promise.resolve();
  /** Events heard while the conversation is read, or while the session
      starts, laid once that is done. */
  #held: FollowedEvent[] | null = null;
  /** Those held for the start under way. */
  #heldForStart: FollowedEvent[] | null = null;
  /** The place of the snapshot laid last, where its core says. */
  #laid: number | undefined;
  #reading = $state.raw<Promise<void> | null>(null);
  readonly files: Files;
  presentations = $state.raw<Presentation[]>([]);
  presented = $state.raw(new Map<string, Presentation>());
  media = $state.raw<Presentation[] | null>(null);
  // A journal received during a history read wins. A complete history
  // invalidates older pending requests, but never a newer live refresh.
  #requested = 0;
  #applied = 0;

  #readingDescriptions() {
    return { requested: ++this.#requested, applied: this.#applied };
  }

  /** A verified tap can supply a marked request before the first live snapshot. */
  fromNotice(request: string, shown: import("./notifications.svelte").PresentedNotice) {
    const { asked, run, instance, mark } = shown;
    if (this.requestsLoaded || this.#closed || !run || !instance || !mark ||
        asked?.type !== "questionAsked" || asked.request !== request || asked.mark !== mark ||
        !asked.questions?.length) return;
    const known = this.conversation.requests.find(q => q.request === request);
    if (known && (known.state !== "open" || known.asked.mark !== mark)) return;
    this.instance = instance;
    this.run = run;
    if (!known) this.conversation.apply(asked);
    this.phase = "open";
  }

  async presentation(id: string) {
    const rows = await this.#call<Presentation[]>("phone_presentations", { history: true });
    return rows.find(row => row.id === id);
  }

  lastPresentation = $state<string>();
  #mediaRevision = 0;
  async readMedia() {
    const revision = ++this.#mediaRevision;
    const rows = await this.#call<Presentation[]>("phone_presentations");
    if (this.#closed || revision !== this.#mediaRevision) return;
    this.media = rows;
    this.#keepHistory();
  }

  #journalPending = false;
  #journalSupported = false;
  #presentationEvents = false;
  #presentationHeard = false;
  #possiblePresentation = false;
  #checkedJournal = false;
  #subscription = 0;

  // Messages replayed after a lock or disconnect use the phone clock.
  // Capture it before asking for the gap, while still in the replayed turn.
  #liveAt() {
    const turn = this.conversation.turn;
    const inStream = turn || this.#held?.some(event => event.type === "turnStarted") ||
      this.#live.at(-1)?.event.type === "turnEnded";
    return inStream ? Math.max(turn?.startedAt ?? 0, Date.now()) : undefined;
  }

  async #subscribe(liveAt?: number) {
    const generation = ++this.#subscription;
    const after = this.presentations.at(-1)?.id ?? "";
    const rows = await this.#call<Presentation[]>("phone_presentation_follow", { after }).catch(() => null);
    if (this.#closed || generation !== this.#subscription) return;
    this.#presentationEvents = Array.isArray(rows);
    if (!Array.isArray(rows)) {
      void this.#refreshPresentations();
      return;
    }
    this.#receivePresentations(rows, liveAt);
  }

  // A phone can hear an event while the computer is still reconnecting.
  #connection(list: import("./phone").SessionsList) {
    const supported = !!list.machines.find(m => m.device === this.machine)?.phonePresentations;
    const available = this.#active && supported && !this.#journalSupported;
    this.#journalSupported = supported;
    this.#activity(() => { this.#connected = connected(list, this.machine); });
    if (available && this.#active && this.#following && this.#journalPending) void this.#refreshPresentations();
  }

  #pair(rows: Presentation[]) {
    this.presentations = rows;
    this.presented = cards(this.conversation, rows);
  }

  #descriptions(history: ReadHistory, revision: { requested: number; applied: number }) {
    if (revision.applied !== this.#applied) {
      history.presentations = this.presentations;
      history.earlierPresentations = false;
    } else if (history.presentations) {
      if (this.#arrivals.size) history.presentations = this.#withArrivals(history.presentations, revision.requested);
      this.#applied = revision.requested;
      if (revision.requested === this.#requested) this.#journalPending = false;
    }
    const missing = !history.presentations;
    history.presentations ??= this.presentations;
    this.#pair(history.presentations);
    if (history.earlierPresentations) void this.#refreshPresentations();
    else if (missing) this.#checkJournalOnce();
    else if (history.presentations.length >= 128) void this.readMedia().catch(() => {});
  }

  // An event can cross a history or journal read in flight. Retain the
  // new ids alongside older rows that only the reply knows about.
  #arrivals = new Map<string, number>();
  #withArrivals(rows: Presentation[], since: number) {
    const byId = new Map(rows.map(row => [row.id, row]));
    for (const row of this.presentations) {
      if ((this.#arrivals.get(row.id) ?? 0) > since) byId.set(row.id, row);
    }
    return [...byId.values()].sort((a, b) => a.at - b.at).slice(-128);
  }

  #receivePresentations(rows: Presentation[], liveAt?: number) {
    const known = new Map(this.presentations.map(row => [row.id, row]));
    const additions = rows.filter(row => !known.has(row.id));
    if (!additions.length) return;
    for (const row of additions) {
      this.#arrivals.delete(row.id);
      this.#arrivals.set(row.id, ++this.#requested);
      known.set(row.id, liveAt === undefined ? row : { ...row, liveAt });
    }
    while (this.#arrivals.size > 128) this.#arrivals.delete(this.#arrivals.keys().next().value!);
    this.#pair([...known.values()].sort((a, b) => a.at - b.at).slice(-128));
    if (this.#history) this.#history.presentations = this.presentations;
    this.#saveNow();
    this.lastPresentation = this.presentations.at(-1)?.id;
  }

  #checkJournalOnce() {
    if (this.#journalSupported && !this.#presentationEvents && !this.#checkedJournal)
      void this.#refreshPresentations();
  }

  // Paging back and refreshing just the journal both leave live messages
  // on the phone clock. A full history read supplies both times together.
  #keepLiveTimes(rows: Presentation[], heardAt?: number) {
    const previous = new Map(this.presentations.map(row => [row.id, row]));
    return rows.map((row, i) => {
      const known = previous.get(row.id);
      // A legacy tool completion identifies only the newest addition.
      const liveAt = known ? known.liveAt : i === rows.length - 1 ? heardAt : undefined;
      return liveAt === undefined ? row : { ...row, liveAt };
    });
  }

  async #refreshPresentations(heardAt?: number) {
    this.#checkedJournal = true;
    this.#journalPending = true;
    const revision = ++this.#requested;
    const rows = await this.#call<Presentation[]>("phone_presentations", { history: true }).catch(() => null);
    if (!rows || this.#closed || revision < this.#applied) return;
    if (revision === this.#requested) this.#journalPending = false;
    this.#applied = revision;
    const placed = this.#keepLiveTimes(rows, heardAt);
    this.#pair(this.#arrivals.size ? this.#withArrivals(placed, revision) : placed);
    if (this.#history) this.#history.presentations = this.presentations;
    if (this.#history) this.#history.earlierPresentations = false;
    this.#saveNow();
    if (this.media || rows.length >= 128) void this.readMedia().catch(() => {});
  }

  #history = $state.raw<ReadHistory | null>(null);
  #reset = false;

  get beginning() { return historyStart(this.#history, this.#live); }
  get hasEarlier() { return this.beginning.before !== undefined; }

  get timed() {
    // Live events extend the loaded interval before the first transcript read.
    if (!this.#history?.items.length) void this.conversation.revision;
    const { from } = this.beginning;
    return unpaired(this.presentations, this.media, this.presented)
      .filter(row => row.at >= from);
  }

  #record(read: HistoryRead) {
    void this.#phone.historyState?.(read, this.beginning.state).catch(() => {});
  }

  #accept(history: ReadHistory, read: HistoryRead) {
    this.#history = history;
    this.#earlierState();
    this.#record(read);
  }
  #sentAfterCursor = new Map<string, string>();
  #live: IntegratedHistory["items"] = [];
  #boundaryTries = 0;
  #readAfterCompaction = false;
  #turnWithoutMessages = false;
  #provisional = new Set<string>();

  #dropProvisional(keys: Set<string>) {
    this.conversation.entries = this.conversation.entries.filter(e => !keys.has(e.key));
    for (const key of keys) this.#provisional.delete(key);
  }

  #saveTimer: ReturnType<typeof setTimeout> | null = null;

  #keepHistory() {
    if (!this.#phone.historyCache || !this.#history || this.#closed) return;
    if (this.#saveTimer !== null) return;
    this.#saveTimer = setTimeout(() => {
      this.#saveTimer = null;
      this.#saveNow();
    }, 3000);
  }
  #saveNow() {
    if (this.#saveTimer !== null) clearTimeout(this.#saveTimer);
    this.#saveTimer = null;
    if (!this.#closed && (this.#history || this.presentations.length)) void this.#phone.historyCache?.(this.machine, this.token, {
      ...(this.#history ?? { items: [], cut: true, presentations: this.presentations }), media: this.media ?? undefined,
      live: this.#live.filter(item => !["compacting", "compacted"].includes(item.event.type)),
      models: $state.snapshot(this.conversation.ready?.models ?? this.conversation.inheritedModels),
    }).catch(() => {});
  }
  #thread(history: ReadHistory, items = history.items) {
    const of: HistoryOf = { agent: "claude-code", project: this.machine, session: this.token };
    const head = history.part?.head;
    const rows = items.map(item => withImagesOf(forThread(item, head), of));
    // The prompt for a split turn can still be on the preceding page.
    // Keep its id in the stored events for delivery checks and the next join.
    if (historyStart(history).state !== "start") {
      const first = rows.findIndex(row => row.event.type === "turnStarted");
      const row = rows[first];
      if (row?.event.type === "turnStarted" && row.event.messages.length) {
        const known = new Set(rows.slice(0, first).flatMap(({ event }) => event.type === "message" ? [event.message] : []));
        rows[first] = { ...row, event: { ...row.event, messages: row.event.messages.filter(id => known.has(id)) } };
      }
    }
    return { items: rows, cut: history.cut };
  }

  /** A briefing can arrive before its transcript and link. */
  #briefed(conversation: Conversation, message: string, text: string | null) {
    if (!text || ahead(text).briefing === undefined) return;
    const at = conversation.entries.findIndex(entry => entry.kind === "user" && entry.message === message);
    if (at < 0 || conversation.entries[at].wentOn) return;
    if (conversation.began?.after === (conversation.entries[at - 1]?.key ?? null)) {
      conversation.wentOn = true;
    } else {
      conversation.entries[at].wentOn = true;
    }
  }

  #earlierRetryAt = 0;
  readingEarlier = $state(false);

  #earlierState() {
    this.conversation.earlierMore = this.hasEarlier ? (beforeLay) => this.earlier(beforeLay) : null;
    this.conversation.earlierMoreLoading = this.readingEarlier;
    this.conversation.earlierCut = this.beginning.state === "cut";
  }

  /** Rebuilds the joined history with its visible entry anchored. */
  async earlier(beforeLay?: () => void) {
    if (Date.now() < this.#earlierRetryAt || !this.hasEarlier || this.readingEarlier || !this.#active || this.#closed) return;
    this.readingEarlier = true;
    this.conversation.earlierMoreWhy = null;
    this.#earlierState();
    try {
      // The scroll to the top may be the only one. Wait for a reconnect
      // and use its cursor, even when it finishes during the earlier read.
      while (this.#active && !this.#closed) {
        if (this.#reading) { await this.#reading; continue; }
        const kept = this.#history;
        const { before } = this.beginning;
        if (!kept?.part || !before) return;
        const revision = this.#readingDescriptions();
        const provisionalBefore = new Set(this.#provisional);
        const read = await this.#call<ReadHistory | null>("integrated_history", { part: { before } });
        if (this.#closed) return;
        if (this.#history !== kept) continue;
        if (!read) throw new Error("Earlier messages are unavailable.");
        if (read.part?.unlinked) { await this.#readAgain(); return; }
        if (!read.part || read.part.missing) { this.#reset = true; await this.#readAgain(); return; }
        if (read.part.before && (!read.part.ids.length || read.part.ids[0] === before))
          throw new Error("Earlier messages are unavailable.");
        const joined = joinHistory(kept, read, "before");
        this.#dropProvisional(provisionalBefore);
        beforeLay?.();
        // The thread tells messages, replies and calls it has from new ones
        // by their names. These have none, and stand there already.
        const known = new Set(kept.items);
        const unnamed = ["plan", "compacted", "notice", "goal", "reviewStarted", "reviewed"];
        const items = joined.items.filter(item => !known.has(item) || !unnamed.includes(item.event.type));
        this.conversation.lay(this.#thread(joined, items), null);
        this.#hideRemoved(this.conversation);
        if (joined.presentations) joined.presentations = this.#keepLiveTimes(joined.presentations);
        this.#descriptions(joined, revision);
        this.#accept(joined, "earlier");
        this.#keepHistory();
        return;
      }
    } catch (error) {
      this.#record("failed");
      this.conversation.earlierMoreWhy = words(error);
      this.#earlierRetryAt = Date.now() + 3000;
    }
    finally { this.readingEarlier = false; this.#earlierState(); }
  }
  catchingUp = $state(false);
  #retryTimer: ReturnType<typeof setTimeout> | null = null;
  #retryDelay = 1000;
  #emptyTries = 0;
  #retryPending = false;
  #unlocked = true;
  #visible = document.visibilityState !== "hidden";
  #connected = true;
  #deferred = new Set<() => void>();

  get #active() { return this.#unlocked && this.#visible && this.#connected; }

  #activity(change: () => void) {
    const was = this.#active;
    change();
    if (!this.#active) {
      if (this.#retryTimer !== null) clearTimeout(this.#retryTimer);
      this.#retryTimer = null;
    } else if (!was && !this.#closed) {
      this.reconnectingRequest = null;
      this.#retryDelay = 1000;
      for (const work of this.#deferred) work();
      this.#deferred.clear();
      if (this.#journalPending) void this.#refreshPresentations();
      if (this.#retryPending) void this.#readAgain();
      else void this.catchUp().then(() => this.#checkAnswers());
    }
  }

  #scheduleRetry() {
    this.#retryPending = true;
    if (!this.#active || this.#closed) return;
    this.#retryTimer = setTimeout(() => {
      this.#retryTimer = null;
      if (!this.#closed && this.#active) void this.#readAgain();
    }, this.#retryDelay);
    this.#retryDelay = Math.min(this.#retryDelay * 2, 60000);
  }
  /** Told to read again while it is read. */
  #again = false;
  #catching = $state(false);

  get followed() { return this.#following && !this.#closed; }
  get caughtUp() { return this.#reading === null && this.requestsLoaded && !this.#catching && !this.catchingUp && this.phase === "open"; }
  #stop: () => void = () => {};
  /** The turn last marked read, by the machine's clock. */
  #marked: number | null = null;

  constructor(phone: Phone, machine: string, token: string) {
    this.#phone = accountPhone(phone);
    this.files = new Files(this.#phone, machine, token);
    const list = following.list;
    if (list !== null) this.#connected = connected(list, machine);
    this.machine = machine;
    this.token = token;
    this.#outbox = outboxOf(machine, token);
    this.#outbox.shown = {
      failed: (id, error) => {
        const message = this.conversation.messages[id];
        if (message?.state === "queued") message.state = "sending";
        this.conversation.sendFailed(id, error);
      },
      removed: id => this.conversation.forget(id, true),
      uncertain: (id, error) => this.conversation.apply({ type: "message", message: id, state: "dropped", error, text: null, images: [] }),
      sending: (id) => { const message = this.conversation.messages[id]; if (message) message.state = "sending"; },
      waiting: (id) => { const message = this.conversation.messages[id]; if (message) message.state = "queued"; },
      starting: () => this.#starts(),
      started: (runs) => void this.#started(runs),
      readAgain: () => {
        if (!this.#closed) void this.#readAgain();
      },
    };
    this.#outbox.answers.shown = {
      live: () => !this.#closed && this.#active && this.#following,
      given: (answer) => {
        const key = askKeyOf(answer);
        if (this.#openFor(answer) === undefined) return;
        // The computer tells the request answered next.
        this.#answers.set(key, { run: answer.run, state: "taken", error: null, evidence: null, reply: false, secrets: [] });
      },
      over: (answer) => {
        if (this.#openFor(answer) === undefined) {
          // Put again under its id, it waits for an answer of its own.
          const again = this.conversation.open.find((open) => open.request === answer.request);
          if (again && this.#outbox.answers.to(again.asked) === null && !this.#answers.has(this.askKey(again.request))) this.conversation.answering(answer.request, false);
          return;
        }
        this.conversation.apply({ type: "withdrawn", request: answer.request });
        if (this.#active) void this.#readAgain(true);
      },
      reopened: (answer, why) => {
        const open = this.#openFor(answer);
        if (open === undefined) return;
        this.conversation.answering(answer.request, false, why !== null && "why" in why ? `Not sent. ${why.why}` : null);
        if (why !== null && "away" in why) this.reconnectingRequest = open.asked;
      },
      plain: (answer) => {
        if (this.#openFor(answer) === undefined) return false;
        void this.#answerPlain(answer, answer.asked.type === "permissionAsked" ? "integrated_answer" : "integrated_reply", answer.given);
        return true;
      },
      restored: () => {
        this.#putAsked();
        void this.#checkAnswers();
      },
    };
    this.#showUnsent(this.conversation);
    void this.#outbox.asksLeaves(this.#phone);
  }

  get closed(): boolean {
    return this.#closed;
  }

  /** The session is being started again. */
  get starting(): boolean {
    return this.#outbox.starting;
  }

  /** Follows the session and reads its conversation. */
  async open() {
    try {
      const cached = await this.#phone.historyCache?.(this.machine, this.token);
      if (this.#closed) return;
      if (cached && this.phase !== "open") {
        const { live, media, ...history } = cached;
        this.media = media ?? null;
        const restored = restoreHistory(history);
        this.conversation.inheritedModels = cached.models ?? [];
        this.#live = (live ?? []).filter(item => !["compacting", "compacted"].includes(item.event.type));
        this.conversation.lay(this.#thread(restored, [...restored.items, ...this.#live]), null);
        for (const { event } of this.#live) {
          if (event.type === "message") this.#briefed(this.conversation, event.message, event.text);
        }
        this.#pair(history.presentations ?? []);
        placeSteps(this.conversation, cached.plan);
        this.#showUnsent(this.conversation);
        this.#accept(restored, "cache");
        this.phase = "open";
      }
      this.#putAsked();
    } catch { /* An unavailable cache leaves the live read available. */ }
    this.#mark("cache");
    this.cacheRead = true;
    const stop = await this.#phone.onConversation((item) => this.#heard(item));
    if (this.#closed) {
      stop();
      return;
    }
    // A newer event wins over a snapshot requested during open or unlock.
    let revision = 0;
    const refresh = async () => {
      const requested = ++revision;
      const list = await this.#phone.sessions().catch(() => null);
      if (this.#closed || revision !== requested || !list?.inAccount) return;
      this.#connection(list);
    };
    const gate = await this.#phone.onGate((view) => {
      revision++;
      this.#activity(() => { this.#unlocked = view.state === "open"; });
      if (view.state === "open") void refresh();
    });
    const sessions = await this.#phone.onSessions((list) => {
      revision++;
      this.#connection(list);
    });
    const visibility = () => { if (document.visibilityState === "hidden") this.#saveNow(); this.#activity(() => { this.#visible = document.visibilityState !== "hidden"; }); };
    document.addEventListener("visibilitychange", visibility);
    this.#stop = () => { stop(); gate(); sessions(); document.removeEventListener("visibilitychange", visibility); };
    if (this.#closed) { this.#stop(); return; }
    await refresh();
    await this.#readAgain();
  }

  /** Reads the conversation again after it could not be read. */
  retry(): Promise<void> {
    if (this.phase !== "open") this.phase = "reading";
    this.why = null;
    return this.#readAgain();
  }

  /** Lets the session go. What was written to it stays in its outbox. */
  close() {
    if (this.#closed) return this.#closing;
    this.#saveNow();
    this.#closed = true;
    if (this.#retryTimer !== null) clearTimeout(this.#retryTimer);
    if (this.#saveTimer !== null) clearTimeout(this.#saveTimer);
    this.#deferred.clear();
    this.#outbox.shown = null;
    this.#outbox.answers.shown = null;
    this.#stop();
    for (const timer of this.#timers) clearTimeout(timer);
    return this.#closing = this.#phone.conversationUnfollow(this.machine, this.token).catch(() => {});
  }

  /** Asks of this session, waiting out a lock of the app. */
  #call<T>(method: ConversationMethod, params: Record<string, unknown> = {}): Promise<T> {
    return onceOpen(() => this.#phone.conversationCall<T>(this.machine, this.token, method, params));
  }

  #heard(item: ConversationItem) {
    if (this.#closed || item.machine !== this.machine || item.token !== this.token) return;
    this.#newest = Math.max(this.#newest, item.n);
    if (!this.#following || item.n <= this.#last) return;
    if (item.n > this.#last + 1) void this.catchUp();
    else this.#take(item);
  }

  #take(item: ConversationItem) {
    this.#last = item.n;
    if (item.again !== undefined) {
      if (item.again === "journal") { void this.#subscribe(this.#liveAt()); return; }
      if (this.#refollowing) return;
      void this.#readAgain();
      return;
    }
    if (item.presentation) {
      this.#receivePresentations([item.presentation], this.#liveAt());
      return;
    }
    if (item.event === undefined) return;
    if (item.event.type === "turnStarted") this.#turnWithoutMessages = item.event.messages.length === 0;
    if (item.event.type === "compacted") {
      this.#boundaryTries = 3;
      this.#readAfterCompaction = true;
    }
    const readAfterTurn = item.event.type === "turnEnded" && this.#readAfterCompaction;
    if (readAfterTurn) {
      this.#readAfterCompaction = this.#turnWithoutMessages;
      this.#boundaryTries = 3;
    }
    if (item.event.type === "turnEnded") this.#turnWithoutMessages = false;
    if (this.#held !== null) this.#held.push(item.event);
    else this.#apply(this.conversation, item.event);
    if (readAfterTurn) void this.#readAgain();
  }

  #apply(conversation: Conversation, event: FollowedEvent, live = this.#live) {
    // What it says of a message counts also where the snapshot has it.
    const { id: _run, ...body } = event;
    if (body.type === "message") {
      if (body.state === "dropped" && this.#outbox.removed.includes(body.message)) return;
      const local = this.#outbox.unsent.find(message => message.id === body.message);
      if (local?.state === "waiting" && conversation.messages[body.message]) conversation.messages[body.message].state = "sending";
      if (local?.images.length && !body.images.length) body.images = local.images;
    }
    const gotThere = this.#outbox.heard(body);
    const seq = seqOf(event);
    // The snapshot laid holds it already.
    if (seq !== undefined && this.#laid !== undefined && seq <= this.#laid) return;
    if (body.type === "message" && gotThere) {
      // The machine has it, though the answer to sending it was lost.
      const message = conversation.messages[body.message];
      if (message?.state === "failed") {
        message.state = "sending";
        message.error = null;
      }
    }
    const wasCompacting = conversation.compacting;
    const before = event.id === this.run && (body.type === "permissionAsked" || body.type === "questionAsked") ? conversation.open.find(({ request }) => request === body.request)?.asked : undefined;
    conversation.apply(body);
    if (body.type === "turnEnded" || (body.type === "text" && body.done) || (body.type === "command" && body.state !== "queued" && body.state !== "running")) this.offersMoved += 1;
    if (body.type === "message") this.#briefed(conversation, body.message, body.text);
    // Put anew under its id, it is another request, which takes nothing of
    // what was begun for the one before.
    if (before !== undefined && before.mark !== (body as Request["asked"]).mark) this.#returnDraft(this.#keyOf(before));
    // A run that ended ends no message that waits in the account.
    for (const { id, mail, state } of this.#outbox.unsent) {
      if (mail === undefined || state === "dropped" || state === "failed" || conversation.messages[id]?.state !== "dropped") continue;
      conversation.forget(id, true);
      this.#showUnsent(conversation);
    }
    if (body.type === "compacted") {
      const entry = conversation.entries.findLast(e => e.kind === "compaction");
      if (entry) this.#provisional.add(entry.key);
    }
    // A subagent can present files too. Only the computer needs to
    // know whether the journal is available when the list is stale.
    if (body.type === "turnStarted") {
      this.#presentationHeard = false;
      this.#possiblePresentation = false;
    }
    if (body.type === "toolStarted" && (body.kind === "agent" || body.kind === "subagents" ||
        /(?:^|[_.:/])present$/i.test(body.name))) this.#possiblePresentation = true;
    if (this.#presentationEvents) {
      if ((body.type === "toolStarted" && this.presentations.some(row => row.call === body.call)) ||
          (body.type === "toolFinished" && this.presentations.some(row => !row.call))) {
        this.#pair(this.presentations);
      }
    } else if (body.type === "toolFinished" && conversation.call(body.call)?.name === "mcp__chord__present") {
      this.#presentationHeard = true;
      // A history read can deliver the description before its live step.
      if (this.presented.size < this.presentations.length) this.#pair(this.presentations);
      void this.#refreshPresentations(conversation.turn?.messages.length ? Date.now() : undefined);
    } else if (body.type === "turnEnded" && this.#journalSupported && !this.#presentationHeard) {
      // The stream need not include the step that wrote the journal.
      if (this.#possiblePresentation) void this.#refreshPresentations();
      else this.#checkJournalOnce();
    }
    if (["message", "turnStarted", "turnEnded", "text", "thinking", "toolStarted", "toolInput", "toolFinished", "command", "commandOutput", "plan", "compacting", "compacted", "compactFailed"].includes(body.type)) {
      if (!["compacted", "compacting"].includes(body.type)) live.push({ at: Date.now(), event: body });
      if (live === this.#live) {
        if (body.type === "turnEnded") this.#saveNow(); else this.#keepHistory();
      }
    }
    if (body.type === "compacted" || (wasCompacting && (body.type === "turnEnded" || (body.type === "state" && body.state === "idle")))) {
      this.#saveNow();
      void this.#readAgain();
    }
    if (body.type === "turnEnded" && event.id === this.run) this.#stopping = null;
    if (body.type === "answered" || body.type === "withdrawn") {
      // Another device may have answered the same request, and with the same
      // choice, so the computer is asked for each answer by its own id.
      const sent = this.#outbox.answers.list.filter((answer) => answer.request === body.request && answer.run === event.id);
      if (sent.length > 0) void this.#outbox.answers.check(sent, () => true);
    }
    if (body.type === "permissionAsked" || body.type === "questionAsked") {
      const before = this.#outbox.answers.list.find((answer) => answer.request === body.request && answer.mark !== body.mark);
      if (before) void this.#outbox.answers.check([before], () => true);
    }
    if (body.type === "answered" && event.id === this.run) {
      const key = this.askKey(body.request, conversation);
      const attempt = this.#answers.get(key);
      this.#answers.delete(key);
      if (attempt) void (async () => {
        const same = attempt.state === "taken" || (attempt.evidence !== null && attempt.evidence === await evidence(body as unknown as Record<string, unknown>, attempt.reply, attempt.secrets));
        if (this.#closed) return;
        if (same) this.#outbox.answered(key);
        else this.#returnDraft(key);
        this.#answers.delete(key);
      })();
      else this.#returnDraft(key);
    }
  }

  /** Asks for what came since the last item heard: what came while the
      app was locked, or past a gap, until none told is missing. Where it
      is gone, reads the conversation again. */
  async catchUp() {
    if (this.#closed || this.#catching || !this.#active) return;
    if (this.catchingUp) {
      await this.#readAgain();
      return;
    }
    if (!this.#following) return;
    this.#catching = true;
    let gone = false;
    try {
      let since: number;
      do {
        since = this.#last;
        const items = await onceOpen(() => this.#phone.conversationSince(since));
        if (this.#closed || !this.#following) return;
        // Read again meanwhile: what came since then counts.
        if (this.#last < since) return;
        if (items === null) {
          gone = this.#last === since;
          continue;
        }
        for (const item of items)
          if (this.#following && item.machine === this.machine && item.token === this.token && item.n === this.#last + 1)
            this.#take(item);
      } while (!gone && this.#following && this.#newest > this.#last && this.#last > since);
    } catch {
      gone = true;
    } finally {
      this.#catching = false;
    }
    if (gone) await this.#readAgain();
  }

  /** Counts what may have changed the commands the agent offers. */
  offersMoved = $state(0);
  /** Whether the run's harness takes commands from a phone; null while no
      run says. */
  takesCommands = $state<boolean | null>(null);
  /** The commands being stopped or taken back. */
  ending = $state.raw<ReadonlySet<string>>(new Set());

  /** Stops a command that runs, or takes back one that waits, whichever
      device it was started from. Says whether that was done. */
  async endCommand(id: string, runs: boolean): Promise<boolean> {
    if (this.#closed || this.ending.has(id) || (runs && this.run === null)) return false;
    this.stopError = null;
    this.ending = new Set([...this.ending, id]);
    try {
      if (runs) await this.#phone.conversationCall(this.machine, this.token, "integrated_stop_command", { run: this.run, instance: this.instance, command: id });
      else await this.#phone.conversationCall(this.machine, this.token, "integrated_withdraw", { message: id });
    } catch (error) {
      if (!completed(error)) {
        this.stopError = words(error);
        this.ending = new Set([...this.ending].filter((other) => other !== id));
        return false;
      }
    }
    if (!runs) this.conversation.forget(id);
    return true;
  }

  /** Follows anew and reads from the last known history item, once at a time, and
      again where it is told to while it reads. */
  #readAgain(quiet = false): Promise<void> {
    if (this.#retryTimer !== null) clearTimeout(this.#retryTimer);
    this.#retryTimer = null;
    if (this.#closed) return Promise.resolve();
    if (!this.#active) { this.#retryPending = true; return Promise.resolve(); }
    this.#retryPending = false;
    this.#again = true;
    if (this.#reading !== null) return this.#reading;
    this.#reading = (async () => {
      try {
        while (this.#again && !this.#closed && this.#active) {
          this.#again = false;
          await this.#readOnce();
        }
      } catch (error) {
        this.#record("failed");
        const open = this.phase === "open";
        this.phase = open || quiet ? "open" : !this.#active ? "reading" : "failed";
        this.why = open || !this.#active ? null : words(error);
        const held = this.#held ?? [];
        this.#held = null;
        for (const event of held) this.#apply(this.conversation, event);
        this.catchingUp = true;
        this.#scheduleRetry();
      } finally {
        this.#reading = null;
      }
      // Told to once more as the last reading failed.
      if (this.#again && !this.#closed) await this.#readAgain();
    })();
    return this.#reading;
  }

  /** A changed tool result can invalidate the last cursor during a lock.
      Recover the visible interval before publishing a replacement. */
  async #joinRead(kept: ReadHistory | null, read: ReadHistory, reset = false): Promise<ReadHistory> {
    let tail = joinHistory(reset ? null : kept, read, "after");
    if (!(reset || read.part?.missing) || !kept?.part || kept.part.head !== tail.part?.head ||
        !tail.part || tail.part.unlinked) return tail;

    // Limit automatic paging to the amount previously held. A longer gap
    // remains reachable through the ordinary earlier cursor.
    let budget = kept.items.length;
    while (tail.part?.ids.length) {
      const prefix = resetPrefix(kept, tail);
      if (prefix) {
        const joined = joinHistory(prefix, { ...tail, part: { ...tail.part, missing: false } }, "after");
        return { ...joined, part: { ...joined.part!, missing: true } };
      }
      const before = tail.part.ids[0];
      if (before === kept.part.ids[0]) {
        if (historyStart(kept).before && historyStart(tail).state === "start") return uncertainStart(tail);
        break;
      }
      if (budget <= 0 || tail.items[0].at <= kept.items[0].at) break;
      // Even a purported start needs checking when it would erase earlier
      // replies already seen in the same conversation.
      const page = await this.#call<ReadHistory | null>("integrated_history", { part: { before } }).catch(() => null);
      if (this.#closed || this.#again) return tail;
      if (!page?.part || page.part.missing || page.part.ids[0] === before || (!page.items.length && page.part.before)) {
        return uncertainStart(tail);
      }
      tail = joinHistory(tail, page, "before");
      budget -= page.items.length;
      if (!page.items.length || !tail.part?.before) break;
    }
    return tail;
  }

  async #readOnce() {
    const provisionalBefore = new Set(this.#provisional);
    this.#held = [];
    this.#refollowing = true;
    this.#subscription++;
    try {
      const followed = await onceOpen(() => this.#closed ? Promise.resolve(this.#last) : this.#phone.conversationFollow(this.machine, this.token));
      this.#presentationEvents = typeof followed !== "number" && followed.presentationEvents;
      this.#last = Math.max(this.#last, typeof followed === "number" ? followed : followed.n);
    } finally { this.#refollowing = false; }
    if (this.#closed) return;
    this.#mark("follow");
    this.#following = true;
    // Told between the answer and here.
    if (this.#newest > this.#last) void this.catchUp();
    const held = this.#outbox.held;
    const snapshotting = this.#call<IntegratedSnapshot>("integrated_snapshot").catch((error: unknown) => {
      if (words(error) === NOT_RUNNING) return null;
      throw error;
    });
    void snapshotting.then(() => this.#mark("snapshot"), () => this.#mark("snapshot"));
    const presentationRevision = this.#readingDescriptions();
    const keptHistory = this.#reset ? null : this.#history;
    const reading = () =>
      this.#call<ReadHistory | null>("integrated_history", { part: keptHistory?.part?.ids.length ? { after: (keptHistory.part.cursor ?? keptHistory.part.ids.at(-1)) } : {} }).then(
        (read) => ({ read, why: null }),
        (error: unknown) => ({ read: null, why: words(error) }),
      ).finally(() => this.#mark("history"));
    // The history is read after, so it has what the computer says was taken.
    const keeping = this.#outbox.kept(this.#phone, this.#outbox.uncertain);
    const [snapshot, taken, first] = await Promise.all([snapshotting, keeping, keeping.then(reading)]);
    if (this.#closed || this.#again) return;
    const waiting = snapshot?.messages ?? [];
    let readSince: IntegratedHistory["items"] = [];
    let completeSince = false;
    let joinedFrom = this.#history;
    const collect = async (read: ReadHistory | null): Promise<ReadHistory | null> => {
      // The row can name a new run before the computer records its link.
      // Keep the old cursor through the empty-history retries. A recorded
      // replacement or rewind takes effect immediately.
      if (read?.part?.unlinked && keptHistory?.part?.head && read.part.head !== keptHistory.part.head && this.#emptyTries < 3) {
        completeSince = false;
        return null;
      }
      readSince = read?.items ?? [];
      completeSince = read?.part !== undefined && !read.part.missing && !read.part.shortened;
      joinedFrom = this.#history;
      let combined = read === null ? null : await this.#joinRead(joinedFrom, read, this.#reset);
      if (this.#closed || this.#again) return combined;
      while (combined?.part?.after) {
        const next = await this.#call<ReadHistory | null>("integrated_history", { part: { after: (combined.part.cursor ?? combined.part.ids.at(-1)) } });
        if (this.#closed || this.#again) return combined;
        if (!next) throw new Error("History was unavailable during catch-up.");
        if (next.part?.after && (next.part.cursor ?? next.part.ids.at(-1)) === (combined.part.cursor ?? combined.part.ids.at(-1))) throw new Error("History did not advance.");
        readSince = [...readSince, ...next.items];
        completeSince &&= next.part !== undefined && !next.part.missing && !next.part.shortened;
        combined = await this.#joinRead(combined, next);
        if (this.#closed || this.#again) return combined;
      }
      return combined;
    };
    // Delivery checks outside the thread read only the current transcript.
    const current = (history: ReadHistory | null) => history?.part?.head
      ? { ...history, items: history.items.filter(item => item.scope === history.part?.head) }
      : history;
    let earlier = { ...first, read: await collect(first.read) };
    if (this.#closed || this.#again) return;
    // Taken between the two answers: the run no longer has it, and the
    // history had it only after.
    if (earlier.why === null && this.#outbox.missing(held, { history: current(earlier.read), waiting }).length > 0) {
      const later = await reading();
      if (this.#closed || this.#again) return;
      if (later.why === null) earlier = { ...later, read: await collect(later.read) };
      if (this.#closed || this.#again) return;
    }
    if (earlier.why !== null && earlier.why !== NO_CONVERSATION) throw { message: earlier.why };
    // An earlier page can land between two forward pages. A catch-up
    // assembled without it would undo the scroll when it replaces the view.
    if (this.#history !== joinedFrom) { this.#again = true; return; }
    const beforeGap = earlier.read;
    if (earlier.read) earlier.read = cutAtGap(earlier.read, this.canCutHistory);
    const reset = earlier.read?.part?.missing === true;
    const incomplete = earlier.read === null || (!reset && earlier.read.items.length === 0 && (this.conversation.entries.length > 0 || this.conversation.below.length > 0));
    // An empty read cannot erase messages already shown.
    const stays = incomplete && (snapshot !== null || this.phase === "open");
    this.#dropProvisional(provisionalBefore);
    const fresh = stays ? this.conversation : new Conversation();
    fresh.inheritedModels = this.conversation.ready?.models ?? this.conversation.inheritedModels;
    // The images of what was read come apart and are read when drawn, by
    // the session they are of.
    if (earlier.read === null && fresh !== this.conversation) fresh.unread(earlier.why);
    else if (earlier.read !== null && (earlier.read.items.length > 0 || reset))
      fresh.lay(
        this.#thread(earlier.read),
        snapshot === null ? null : runOf(snapshot),
      );
    const last = earlier.read?.items.at(-1);
    if (last?.scope && earlier.read?.part?.head && last.scope !== earlier.read.part.head) {
      // The fresh run has no transcript yet.
      fresh.beganHere(snapshot?.resumedAt ?? Date.now());
      fresh.wentOn = true;
    }
    // Events held during the read belong with the transcript they replay
    // over, including calls needed to pair cards on an offline start.
    const live: IntegratedHistory["items"] = earlier.read !== null && !stays ? [] : this.#live;
    this.#lay(fresh, snapshot, earlier.read?.plan, live);
    // A session with nothing said in it has an empty history.
    const none = earlier.why === null || earlier.why === NO_CONVERSATION;
    const covered = completeSince ? [...this.#sentAfterCursor].filter(([id, cursor]) =>
      cursor === (keptHistory?.part?.cursor ?? keptHistory?.part?.ids.at(-1)) && !readSince.some(({ event }) =>
        event.type === "message" && event.text?.trim() === this.#outbox.unsent.find((message) => message.id === id)?.text.trim()),
    ).map(([id]) => id) : [];
    const idle = this.#outbox.reconcile(held, { taken, idle: snapshot === null, history: stays ? null : current(earlier.read) ?? (none ? { items: [], cut: false } : null), waiting, covered, partial: earlier.read?.part !== undefined && (earlier.read.part.before || earlier.read.part.shortened) });
    this.#outbox.sendOn(this.#phone, idle);
    this.#showUnsent(fresh);
    const open = new Set(fresh.open.map(({ asked }) => this.#keyOf(asked)));
    for (const id of this.#outbox.asked) {
      if (!open.has(id)) this.#returnDraft(id);
    }
    for (const key of this.#answers.keys()) {
      if (!open.has(key)) this.#answers.delete(key);
    }
    for (const request of fresh.open) {
      const answer = this.#answers.get(this.#keyOf(request.asked));
      if (answer?.state === "unsure") {
        this.#answers.delete(this.#keyOf(request.asked));
        this.answerNotice = "The answer did not get there. Answer again.";
        fresh.answering(request.request, false, this.answerNotice);
        continue;
      }
      if (answer) fresh.answering(request.request, answer.error === null, answer.error);
      else if (this.#outbox.answers.to(request.asked)) fresh.answering(request.request, true);
    }
    fresh.interrupting = this.#stopping !== null && this.#stopping === this.run && fresh.turn !== null;
    if (!incomplete) this.#emptyTries = 0;
    this.catchingUp = false;
    this.#retryDelay = 1000;
    if (fresh !== this.conversation) carrySteps(this.conversation, fresh);
    this.conversation = fresh;
    if (earlier.read !== null) {
      this.#descriptions(earlier.read, presentationRevision);
      if (stays && this.#history) this.#history.presentations = this.presentations;
    } else this.#checkJournalOnce();
    if (this.#presentationEvents) void this.#subscribe();
    if (earlier.read !== null && !stays) {
      this.#live = live;
      if (reset && historyStart(earlier.read).state === "unknown") fresh.earlierMoreWhy = "Earlier messages are unavailable.";
      this.#accept(earlier.read, beforeGap !== earlier.read ? "gap" : reset || this.#reset ? "reset" : keptHistory ? "catchup" : "tail");
      this.#reset = false;
    } else this.#earlierState();
    this.running = snapshot !== null;
    this.offersMoved += 1;
    this.requestsLoaded = true;
    this.phase = "open";
    this.why = null;
    void this.#checkAnswers();
    this.#keepHistory();
    if ((stays && this.#emptyTries++ < 3) || this.#boundaryTries > 0) {
      this.#boundaryTries = Math.max(0, this.#boundaryTries - 1);
      this.#scheduleRetry();
    }
  }

  #hideRemoved(conversation: Conversation) {
    for (const id of this.#outbox.removed) {
      if (conversation.messages[id]?.state === "dropped") conversation.forget(id, true);
    }
  }

  /** Shows the messages the agent has not taken alongside what was read. */
  #showUnsent(conversation: Conversation) {
    this.#hideRemoved(conversation);
    for (const { id, text, images, state, error, at } of this.#outbox.unsent) {
      const known = conversation.messages[id];
      if (known !== undefined) {
        // A receipt can omit the attachments independently of its text.
        if (!known.text) known.text = text;
        if (images.length) known.images = images;
        if (state === "waiting" && !known.placed) known.state = "queued";
        if (at !== undefined && (!known.placed || known.state === "dropped")) known.at = at;
        continue;
      }
      if (state === "dropped") {
        conversation.apply({ type: "message", message: id, state, error, text, images }, at);
        continue;
      }
      conversation.sending(id, text, images);
      if (at !== undefined) conversation.messages[id].at = at;
      if (state === "failed") conversation.sendFailed(id, error ?? "");
      if (state === "held") conversation.messages[id].state = "sent";
      if (state === "waiting") conversation.messages[id].state = "queued";
    }
  }

  /** Lays the events held around `snapshot`, where there is one, and
      takes the events as they come from here. From a core that does not
      say where the snapshot stands among them, what the events say the
      session waits on counts over it. `plan` is the list of steps told
      with the history. */
  #lay(conversation: Conversation, snapshot: IntegratedSnapshot | null, plan?: CurrentPlan, live = this.#live) {
    this.harnessControls = (snapshot as (IntegratedSnapshot & { phoneHarness?: HarnessControls }) | null)?.phoneHarness ?? null;
    this.takesCommands = snapshot === null ? null : snapshot.phoneCommands === true;
    this.controlsAvailable = (snapshot as (IntegratedSnapshot & { phoneComposer?: boolean }) | null)?.phoneComposer === true;
    this.instance = snapshot?.instance ?? null;
    this.run = snapshot?.run ?? null;
    const held = this.#held ?? [];
    this.#held = null;
    this.#laid = undefined;
    if (snapshot === null) {
      placeSteps(conversation, plan);
      for (const event of held) this.#apply(conversation, event, live);
      return;
    }
    const { before, after, marked } = aroundSnapshot(held, snapshot);
    for (const event of before) this.#apply(conversation, event, live);
    conversation.restore(snapshot, marked ? [] : held);
    for (const message of snapshot.messages) this.#briefed(conversation, message.message, message.text);
    this.syncConduct(this.#listed(), conversation);
    placeSteps(conversation, snapshot.plan);
    placeSteps(conversation, plan);
    this.#hideRemoved(conversation);
    conversation.late = conversation.earlier !== "read";
    this.#laid = snapshotSeq(snapshot);
    for (const event of after) this.#apply(conversation, event, live);
  }

  #listed() {
    return following.list?.sessions.find(row => row.machine === this.machine && row.token === this.token);
  }

  /** Conduct questions follow the held run, independently of its transcript. */
  syncConduct(row: ListedSession | undefined, conversation = this.conversation) {
    if (!row?.held || row.token !== this.token || row.machine !== this.machine ||
        row.run !== this.run || row.instance !== this.instance) return;
    const questions = row.conduct ?? [];
    for (const { asked } of conversation.open) {
      if (asked.type !== "permissionAsked" || !asked.conduct) continue;
      if (questions.some(q => q.request === asked.request && q.mark === asked.mark)) continue;
      conversation.apply({ type: "withdrawn", request: asked.request });
      this.#answers.delete(this.#keyOf(asked));
      const sent = this.#outbox.answers.to(asked);
      if (sent) void this.#outbox.answers.check([sent], () => true);
    }
    for (const q of questions) {
      if (q.session !== this.token || conversation.open.some(r => r.request === q.request && r.asked.mark === q.mark)) continue;
      conversation.apply({
        type: "permissionAsked", request: q.request, mark: q.mark, conduct: q, choices: q.choices,
        tool: "start", call: null, parent: null, description: null, input: null, truncated: false, path: null, readsOnly: false,
      });
    }
  }

  /** The session starts again: what its new run says is held until it is
      taken up. */
  #starts() {
    if (this.#reading !== null) return;
    this.#held = [];
    this.#heldForStart = this.#held;
  }

  /** Takes up the new run where the thread stands. Where the conversation
      was read during the start, it is read again instead. */
  async #started(runs: boolean) {
    const held = this.#heldForStart;
    this.#heldForStart = null;
    const ours = () => held !== null && this.#held === held && this.#reading === null;
    if (!runs) {
      if (ours()) this.#lay(this.conversation, null);
      return;
    }
    this.running = true;
    try {
      if (ours()) {
        const snapshot = await this.#call<IntegratedSnapshot>("integrated_snapshot");
        if (this.#closed) return;
        if (ours()) {
          this.conversation.beganHere(Date.now());
          this.#lay(this.conversation, snapshot);
          return;
        }
      }
    } catch {
      // Read whole below.
    }
    if (!this.#closed) await this.#readAgain();
  }

  instance = $state<string | null>(null);
  #stopping: string | null = null;
  stopError = $state<string | null>(null);

  /** Stops the turn shown, once, without replaying through a lock. */
  async stop() {
    const run = this.run;
    if (this.#closed || run === null || this.conversation.turn === null || this.conversation.interrupting) return;
    this.stopError = null;
    this.#stopping = run;
    this.conversation.interrupting = true;
    try {
      await this.#phone.conversationCall(this.machine, this.token, "integrated_interrupt", { run, instance: this.instance });
    } catch (error) {
      if (this.#closed || this.run !== run) return;
      if (completed(error)) return;
      if (unsure(error)) {
        this.stopError = "Checking whether Stop got there…";
        void this.#settleStop(run);
      } else {
        this.#stopping = null;
        this.conversation.interrupting = false;
        this.stopError = `Stop was not sent. ${words(error)}`;
      }
    }
  }

  #snapshot(): Promise<IntegratedSnapshot | null> {
    return this.#phone.conversationCall<IntegratedSnapshot>(this.machine, this.token, "integrated_snapshot").catch((error: unknown) => {
      if (words(error) === NOT_RUNNING) return null;
      throw error;
    });
  }

  async #settleStop(run: string) {
    try {
      const snapshot = await this.#snapshot();
      if (this.#closed || this.run !== run) return;
      this.stopError = snapshot?.run === run && snapshot.turn ? "Stop did not get there. Try again." : null;
      await this.#readAgain(true);
      this.#stopping = null;
      this.conversation.interrupting = false;
    } catch {
      this.#later(() => void this.#settleStop(run), 2000);
    }
  }

  #returnDraft(key: string) {
    const draft = this.#outbox.ask(key);
    const secret = draft?.own.some((words, at) => words !== "" && draft.secret[at]);
    if (this.#outbox.wordsBack(key)) this.answerNotice = "The request is settled. Your words are in the composer.";
    else if (secret) this.answerNotice = "The request is settled. Its secret answer was cleared.";
  }

  /** The request put as `put` says, where it still waits so. */
  #openFor(put: Put): Request | undefined {
    if (this.run !== put.run || this.instance !== put.instance) return undefined;
    return this.conversation.open.find(({ asked }) => asked.request === put.request && asked.mark === put.mark);
  }

  /** Puts the requests that sent answers are for into a conversation the
      computer has not told yet, as while it is away. */
  #putAsked() {
    if (this.requestsLoaded || this.#closed) return;
    for (const answer of this.#outbox.answers.list) {
      if (this.#openFor(answer) !== undefined || (this.run !== null && this.run !== answer.run)) continue;
      this.run = answer.run;
      this.instance = answer.instance;
      this.conversation.apply(answer.asked);
      this.conversation.answering(answer.request, true);
      this.phase = "open";
    }
  }

  /** Asks the computer what became of the answers sent to it. */
  async #checkAnswers() {
    if (!this.requestsLoaded || this.#closed) return;
    await this.#outbox.answers.check(undefined, (answer) => this.#openFor(answer) === undefined);
  }

  #keyOf({ request, mark }: Request["asked"]): string {
    return askKeyOf({ request, mark, run: this.run, instance: this.instance });
  }

  /** What is kept for the request goes by this, as it was put last. */
  askKey(request: string, { requests } = this.conversation): string {
    return askKeyOf({ request, mark: requests.find((known) => known.request === request)?.asked.mark, run: this.run, instance: this.instance });
  }

  answer(request: string, choice: PermissionChoice, message?: string) {
    return this.#answer(request, "integrated_answer", { choice, message });
  }

  reply(request: string, answers: string[][] | null) {
    return this.#answer(request, "integrated_reply", { answers });
  }

  #later(work: () => void, ms: number) {
    const timer = setTimeout(() => { this.#timers.delete(timer); if (!this.#closed) { if (this.#active) work(); else this.#deferred.add(work); } }, ms);
    this.#timers.add(timer);
  }

  async #answer(request: string, method: "integrated_answer" | "integrated_reply", params: Record<string, unknown>) {
    const run = this.run;
    const key = this.askKey(request);
    const asked = this.conversation.open.find(ask => ask.request === request)?.asked;
    if (this.#closed || run === null || !asked || this.#answers.get(key)?.error === null || this.#outbox.answers.to(asked)) return;
    const given = params as Given;
    const { mark } = asked;
    if (this.instance !== null && mark !== undefined && this.#outbox.leaves && !holdsSecret(asked, given)) {
      this.#answers.delete(key);
      this.#outbox.answered(key);
      this.reconnectingRequest = null;
      this.conversation.answering(request, true);
      this.#outbox.answers.give({ request, run, instance: this.instance, mark }, asked, given);
      return;
    }
    await this.#answerPlain({ request, run, instance: this.instance, mark }, method, params);
  }

  /** Gives an answer only straight to the computer, and keeps none of its
      words. It goes to the request put as `put` says, or nowhere. */
  async #answerPlain(put: Put, method: "integrated_answer" | "integrated_reply", params: Record<string, unknown>) {
    const { request, run, instance, mark } = put;
    const key = askKeyOf(put);
    const asked = this.#openFor(put)?.asked;
    if (this.#closed || run === null || !asked) return;
    if (!this.#active) {
      this.conversation.answering(request, false);
      this.reconnectingRequest = asked;
      return;
    }
    const original = content(asked);
    const answer = { run, state: "flight" as "flight" | "taken" | "unsure", error: null as string | null, evidence: null as string | null, reply: method === "integrated_reply", secrets: [] as number[] };
    this.#answers.set(key, answer);
    this.conversation.answering(request, true);
    try {
      answer.secrets = asked.type === "questionAsked" ? asked.questions.flatMap((question, at) => question.secret ? [at] : []) : [];
      answer.evidence = await evidence(params, answer.reply, answer.secrets);
      if (this.#answers.get(key) !== answer) return;
      const current = this.#openFor(put);
      if (this.#closed || !current || content(current.asked) !== original) {
        this.#answers.delete(key);
        if (current) this.conversation.answering(request, false, "Couldn't verify the request. Answer again.");
        return;
      }
      if (!this.#active) {
        this.#answers.delete(key);
        this.conversation.answering(request, false);
        this.reconnectingRequest = current.asked;
        return;
      }
      await this.#phone.conversationCall(this.machine, this.token, method, { ...params, request, run, instance, ...(mark === undefined ? {} : { mark }) });
      answer.state = "taken";
      answer.evidence = null;
      this.#outbox.answered(key);
    } catch (error) {
      if (completed(error)) {
        answer.state = "taken";
        answer.evidence = null;
        this.#outbox.answered(key);
        return;
      }
      const why = words(error);
      if (this.#closed) {
        answer.state = unsure(error) ? "unsure" : "taken";
        answer.error = unsure(error) ? null : `Not sent. ${why}`;
        return;
      }
      if (unsure(error)) {
        answer.state = "unsure";
        this.answerNotice = "Checking whether the answer got there…";
        void this.#settleAnswer(put, answer);
      } else if (asked.type === "permissionAsked" && asked.conduct && why.includes("is not waiting on that")) {
        this.#answers.delete(key);
        this.answerNotice = "This question was already answered or withdrawn.";
        this.conversation.apply({ type: "withdrawn", request });
      } else if (why === ANOTHER_RUN || why.includes("is not waiting on that")) {
        this.#later(() => void this.#settleAnswer(put, answer), 1000);
      } else {
        answer.state = "taken";
        answer.error = `Not sent. ${why}`;
        if (this.#openFor(put)) this.conversation.answering(request, false, `Not sent. ${why}`);
      }
    }
  }

  async #settleAnswer(put: Put, answer: { state: "flight" | "taken" | "unsure"; error: string | null }) {
    const key = askKeyOf(put);
    if (this.#answers.get(key) !== answer) return;
    try {
      const snapshot = await this.#snapshot();
      if (this.#closed || this.#answers.get(key) !== answer) return;
      this.#answers.delete(key);
      const row = this.#listed();
      const matches = (ask: { request: string; mark?: string }) => ask.request === put.request && ask.mark === put.mark;
      const open = snapshot?.run === put.run && (snapshot.requests.some(matches) ||
        (row?.held && row.run === put.run && row.instance === put.instance && row.conduct?.some(matches)));
      this.answerNotice = open ? "The answer did not get there. Answer again." : "The request is settled, by this answer or another.";
      await this.#readAgain(true);
      if (open && this.#openFor(put)) this.conversation.answering(put.request, false, this.answerNotice);
    } catch {
      this.#later(() => void this.#settleAnswer(put, answer), 2000);
    }
  }

  /** Sends a message, starting the session again first where it runs no
      process. */
  async send(text: string, images: IntegratedImage[] = [], id = this.#outbox.idFor(text, images), userRequest?: string) {
    const cursor = (this.#history?.part?.cursor ?? this.#history?.part?.ids.at(-1));
    if (cursor) this.#sentAfterCursor.set(id, cursor);
    // One still in the outbox is counted there, by what becomes of it.
    const excluded = new Set(this.#outbox.unsent.map((message) => message.id));
    const head = this.#history?.part?.head;
    for (const { scope, event } of this.#history?.items ?? []) {
      if (scope && scope !== head && event.type === "message") excluded.add(`${scope}:${event.message}`);
    }
    const alike = this.phase !== "open" || this.catchingUp || this.#history?.cut || this.#history?.part?.shortened ? -1 : Object.values(this.conversation.messages).filter(
      (message) => message.placed && !excluded.has(message.id) && phoneWords(message.text).trim() === text.trim(),
    ).length;
    this.markRead(this.#marked, true);
    this.#outbox.answers.seen();
    this.conversation.sending(id, text, images);
    const sending = this.#outbox.send(this.#phone, id, text, images, alike, undefined, userRequest);
    this.#showUnsent(this.conversation);
    await sending;
  }

  /** A dropped receipt consumes the id in the run. A refused or
      unconfirmed attempt keeps its id so it cannot arrive twice. */
  retryMessage(id: string) {
    if (this.#outbox.removing(id)) return;
    const pending = this.#outbox.unsent.find(message => message.id === id);
    if (!pending || (pending.state !== "dropped" && pending.state !== "failed")) return;
    const message = this.conversation.messages[id];
    if (!message) return;
    if (pending.missingImages) {
      this.#outbox.putBack(message);
      this.conversation.forget(id, true);
      this.#outbox.attachments.failed = true;
      this.#outbox.attachments.openPicker();
      return;
    }
    this.#outbox.settle(id);
    this.conversation.forget(id, true);
    const used = pending.spent || (pending.state === "dropped" && !pending.doubtful);
    void this.send(pending.text, pending.images, used ? crypto.randomUUID() : id, pending.userRequest);
  }

  removeMessage(id: string) {
    void this.#outbox.requestRemoval(this.#phone, id);
  }

  undoRemoval() {
    this.#outbox.undoRemoval(this.#phone);
    this.#showUnsent(this.conversation);
  }

  /** Puts a message that was not sent, or not answered, back into the
      composer. */
  putBack(message: Message) {
    this.#outbox.putBack(message);
    this.conversation.forget(message.id, true);
  }

  /** Sends the messages that wait for the running turn now. */
  async sendNow() {
    await this.#call("integrated_send_now").catch((error) => { if (!completed(error)) throw error; });
  }

  /** Takes a message that waits back into the composer, once the agent
      let go of it. */
  async takeBack(message: Message) {
    if (this.#outbox.removing(message.id)) return;
    if (this.#outbox.takeBackMailed(this.#phone, message.id)) return;
    if (!this.#outbox.withdrawing(message)) {
      this.answerNotice = "Can’t take this message back. Its images would exceed the phone’s saved image limit.";
      return;
    }
    this.answerNotice = null;
    await this.#call("integrated_withdraw", { message: message.id }).catch((error) => {
      if (!completed(error)) { this.answerNotice = words(error); throw error; }
    });
    this.#outbox.withdrawn(message.id);
    this.conversation.forget(message.id);
  }

  /** Switches the model, effort or permission mode. */
  async configure(change: Partial<Pick<IntegratedSettings, "model" | "effort" | "mode">>) {
    this.configureError = null;
    try {
      const settings = await this.#call<IntegratedRunsOn>("integrated_configure", change);
      this.conversation.settings = { model: settings.model, mode: settings.mode, effort: settings.effort };
    } catch (error) {
      if (!completed(error)) this.configureError = words(error);
    }
  }

  harnessControls = $state<HarnessControls | null>(null);
  controlsAvailable = $state(false);
  compactUnavailable = $state(false);
  compactError = $state<string | null>(null);

  /** Asks the machine to compact, after its current turn where one runs. */
  async compact() {
    this.compactError = null;
    try {
      await this.#call("integrated_compact");
    } catch (error) {
      if (words(error).startsWith("no such method")) this.compactUnavailable = true;
      else if (!completed(error)) this.compactError = words(error);
    }
  }

  /** Marks the session read on its machine, as far as its turn at `turn`,
      by the machine's clock, once for each turn. */
  markRead(turn: number | null, writing = false) {
    if (this.#closed || (!writing && turn !== null && this.#marked === turn)) return;
    this.#marked = turn;
    void this.#call("sessions_held_read", { turn }).catch((error) => {
      if (!completed(error)) this.#marked = null;
    });
  }
}

let current: Talk | null = null;
let stopping: Promise<void> = Promise.resolve();

function stopCurrent(): Promise<void> {
  const closed = current?.close();
  if (closed !== undefined) stopping = Promise.all([stopping, closed]).then(() => {});
  return stopping;
}

/** The conversation of `token` on `machine`: the one open already, caught
    up, or a new one, which lets the last go. */
export function talkFor(phone: Phone, machine: string, token: string, first?: { id: string; text: string }): Talk {
  if (current !== null && !current.closed && current.machine === machine && current.token === token) {
    void current.catchUp();
    return current;
  }
  const shown = shownTalk(machine, token);
  const stopped = stopCurrent();
  const talk = new Talk(phone, machine, token);
  if (first) {
    talk.conversation.apply({ type: "message", message: first.id, text: first.text, images: [], state: "sent", error: null }, Date.now());
  }
  if (shown?.phase === "open") {
    talk.conversation = shown.conversation;
    talk.presentations = shown.presentations;
    talk.presented = shown.presented;
    talk.media = shown.media;
    talk.phase = "open";
    talk.catchingUp = true;
  }
  current = talk;
  void stopped.then(() => talk.open());
  return talk;
}

/** The thread already shown for this session, including a closed follow. */
export function shownTalk(machine: string, token: string): Talk | null {
  return current?.machine === machine && current.token === token ? current : null;
}

/** Lets the conversation open go, as when the screen leaves it. */
export function closeTalk() {
  void stopCurrent();
  current = null;
}
