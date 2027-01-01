<script lang="ts">
  import { fromAction } from "svelte/attachments";
  /**
   * A session's conversation, pushed over the list: its top bar, with the
   * way back, the session's name, and its project, machine and agent; then
   * the conversation in a card that wears the accent along its top, drawn
   * by the desktop's own thread, and at its foot the composer, or what the
   * agent waits on in its place.
   *
   * A session on a machine that is away keeps its composer available;
   * one that runs in a terminal is read on the desktop. What only a
   * window on the machine can settle says to answer it there.
   *
   * The conversation stays followed while the app is locked over it, and
   * catches up once the screen is back.
   */
  import { onDestroy, setContext, tick, untrack } from "svelte";
  import { innerHeight, innerWidth } from "svelte/reactivity/window";
  import { HISTORY_IMAGE_POLICY, type HistoryImagePolicy } from "$lib/historyImages";
  import { SETTLE } from "$lib/components/AskChoices.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import RequestCard from "$lib/components/conversation/RequestCard.svelte";
  import { messageSender } from "$lib/messageSender";
  import Thread from "$lib/components/conversation/Thread.svelte";
  import type { Command, CommandLine, Message } from "$lib/conversation.svelte";
  import type { RequestAnswers } from "$lib/requestAsk";
  import { Steps, currentSteps, shownSteps } from "$lib/steps.svelte";
  import SessionMenu from "../components/SessionMenu.svelte";
  import PresentationCard from "../components/PresentationCard.svelte";
  import Media from "../components/Media.svelte";
  import PresentationSheet from "../components/PresentationSheet.svelte";
  import Viewer from "../components/PresentationViewer.svelte";
  import Markdown from "$lib/components/conversation/Markdown.svelte";
  import { renderSaid } from "$lib/markdown";
  import { closingFor, questionFor, unpaired, type Presentation } from "../presentations";
  import { openPicture, type OpenPicture } from "../pictures";
  import PictureViewer from "../components/PictureViewer.svelte";
  import Picture from "../components/Picture.svelte";
  import Composer from "../components/Composer.svelte";
  import AnswerCard from "../components/AnswerCard.svelte";
  import ApprovalCard from "../components/ApprovalCard.svelte";
  import ApprovalsSheet from "../components/ApprovalsSheet.svelte";
  import RunSheet from "../components/RunSheet.svelte";
  import StepsBox from "../components/StepsBox.svelte";
  import { CANT_TELL, COMPUTER_GONE, EXPIRED, MAY_ARRIVE, NO_IMAGE, SESSION_GONE, SESSION_MOVED, UNREADABLE, outboxOf, outgoing, type Standing, type Unsent } from "../outbox.svelte";
  import type { Unused } from "../answers.svelte";
  import { approvalsOf } from "../approvals.svelte";
  import { refusal, type Ask } from "../commandRuns";
  import { commandsOf } from "../commands.svelte";
  import { lineOf, waitWords } from "../teamRun";
  import { screen } from "../screen.svelte";
  import { MADE_ROOM } from "../attachments.svelte";
  import { core } from "../core";
  import { phone } from "../phone";
  import { beforeLock, ownSheet, placeOf } from "../place.svelte";
  import { restTaps } from "../rest";
  import { back, current, home, push, sheetClosed } from "../route.svelte";
  import { directView } from "../direct.svelte";
  import { demo } from "../demo/demo.svelte";
  import { delayedNotice } from "../recovery.svelte";
  import { awayOf, display, following, machineName } from "../sessions.svelte";
  import { onlyOnTheMachine, shownTalk, talkFor, type Talk } from "../talk.svelte";

  setContext<HistoryImagePolicy>(HISTORY_IMAGE_POLICY, {
    tile: Picture,
    unavailable(image) {
      const of = image.from;
      if (!of) return null;
      const computer = following.list?.machines.find((item) => item.device === of.project);
      const row = following.list?.sessions.find((item) => item.machine === of.project && item.token === of.session);
      return display.pending(of.project) || (computer?.follows === "held" && row?.held === true) ? null : `Image not kept on this phone. Opens when ${machineName(computer)} is back.`;
    },
  });

  import { followPresence } from "../presence.svelte";
  import HintRow from "../components/HintRow.svelte";
  import { firstSeen, hintMayCome } from "../hints.svelte";
  import {message,type Destination} from "../notifications.svelte";
  let { machine, token, notice, unsent, first }: { first?: { id: string; text: string }; notice?:Destination; machine: string; token: string; unsent?: string } = $props();

  const page = placeOf();
  const listed = $derived(display.retained(machine, token) ?? following.list?.sessions.find((s) => s.machine === machine && s.token === token));
  // Once the machine confirms this session, normal conversation recovery
  // owns subsequent disconnects and partial lists.
  let opened = $state(false);
  let timedOut = $state(false);
  let tappedTurn = $state<number | null>();
  let focused = $state(false);
  let remembered = $state<typeof listed>(undefined);
  let expired = $state(false);
  const where = $derived(following.list?.machines.find((m) => m.device === machine));
  const followed = $derived(following.list?.relay.state === "connected" && where?.follows === "held");
  const kept = $derived(remembered?.machine === machine && remembered?.token === token ? remembered : undefined);
  $effect(() => {
    if (listed !== undefined) { remembered = listed; expired = false; return; }
    if (!followed || (kept === undefined && !notice?.presentation && !page.viewer && !page.picture && !page.media)) return;
    const timer = setTimeout(() => { expired = true; }, 5000);
    return () => clearTimeout(timer);
  });
  const session = $derived(listed ?? (expired ? undefined : kept));
  const computer = $derived(where ?? display.previous(machine));
  let named = $state<string>();
  $effect(() => { if (computer) named = machineName(computer); });
  const place = $derived(computer ? machineName(computer) : named ?? machineName(undefined));
  // A connected list holds every computer of the account.
  const removed = $derived(following.list?.inAccount === true && following.list.relay.state === "connected" && !where && !display.pending(machine));
  /** The machine tells this session over its connection. */
  const reachable = $derived(followed && session?.held === true);
  const shown = $derived(notice?.presentation);
  const reply = $derived(page.reply);
  const opening = $derived(!!notice && !opened && !shown);
  const relay = $derived(following.list?.relay.state);
  const reason = $derived(relay === "waiting" || relay === "unavailable" ? "This phone is offline."
    : relay !== "connected" ? "Connecting…" : where ? awayOf(where, Date.now())?.text ?? `Connecting to ${place}…` : `Looking for ${place}…`);
  /** Why neither the session nor what it presented can come back. */
  const lost = $derived(removed ? `${named ?? notice?.name ?? "This computer"} was removed from your account.`
    : expired && !listed ? `This session is no longer on ${place}.` : undefined);
  const failed = $derived(relay === "unavailable" || relay === "waiting" || relay === "blocked" ||
    (relay === "connected" && (where?.state === "offline" || where?.follows === "update")));
  $effect(() => {
    if (!notice || opened) return;
    if (followed && listed?.held) {
      tappedTurn = session?.lastTurn;
      opened = true;
      return;
    }
    const timer = setTimeout(() => { timedOut = true; }, 5000);
    return () => clearTimeout(timer);
  });
  const restoring = $derived(display.pending(machine));
  const away = $derived(!followed && !restoring);
  const terminal = $derived((session ?? kept)?.terminal === true);

  /** What the agent is called, and the product it is, by its harness. */
  const HARNESSES: Record<string, { agent: string; product: string }> = {
    "claude-code": { agent: "Claude", product: "Claude Code" },
    codex: { agent: "Codex", product: "Codex" },
  };
  const harnessId = $derived(session?.harness ?? notice?.harness);
  const harness = $derived(harnessId == null ? null : (HARNESSES[harnessId] ?? { agent: harnessId, product: harnessId }));
  const agent = $derived(harness?.agent ?? "the agent");

  /** The run of the team this session leads or is a member of, and whether
      its computer tells it now. */
  const run = $derived(!terminal && (!reachable || where?.phoneApprovals === true) ? session?.teamRun : undefined);
  const lead = $derived(run?.lead);
  const team = $derived(lead === undefined ? null : approvalsOf(machine, lead));
  const waitsForYou = $derived(run && team ? team.waiting(run) : []);
  const line = $derived(run && lineOf(run, waitsForYou, reachable));
  /** An allowed round the lead has not been told of. */
  const untold = $derived(run && team ? team.untold(run) : null);

  let talk = $state<Talk | null>(null);
  const media = $derived(page.media);
  const menu = $derived(page.menu);
  const tapped = $derived(!!shown && page.viewer === shown.id && !media);
  const viewing = $derived(page.row);
  const unavailable = $derived(terminal || expired);
  untrack(() => {
    const route = current();
    if (shown && !terminal && route.screen === "session" && !route.viewerClosed && !page.viewer) {
      if (shown.row) page.select(shown.row);
      else page.viewer = shown.id;
      page.reply = { request: notice?.request ?? null, finishedAt: shown.finishedAt };
    }
  });
  function closeViewer() {
    const route = current();
    if (route.screen === "session" && route.notice === notice) route.viewerClosed = true;
    page.select();
  }
  let replied = $state(false);
  let readFailed = $state(false);
  let attempt = $state(0);
  function sent() {
    replied = true;
    restTaps("answer");
    closeViewer();
    void tick().then(() => thread?.toFoot());
  }

  $effect(() => {
    if (!talk?.cacheRead) return;
    if (shown && notice?.request && !reachable && !talk.requestsLoaded) {
      const current = talk;
      const request = notice.request;
      untrack(() => current.fromNotice(request, shown));
    }
  });

  // Pin the chosen row for the visit. A refreshed journal or Media list
  // may omit it while the conversation is catching up.
  $effect(() => {
    const id = page.viewer;
    readFailed = false;
    if (!id || viewing || !talk?.cacheRead) return;
    const known = talk.presentations.find(row => row.id === id) ?? talk.media?.find(row => row.id === id);
    if (known) { page.row = known; return; }
    if (!reachable || !talk.caughtUp) return;
    void attempt;
    let active = true;
    void talk.presentation(id).then(row => {
      if (!active) return;
      if (row) page.row = row;
      else readFailed = true;
    }, () => { if (active) readFailed = true; });
    return () => { active = false; };
  });
  const supported = $derived(followed ? !!where?.phonePresentations : !!(where?.phonePresentations || talk?.presentations.length || talk?.media));
  const subtitle = $derived([session?.title, session?.projectName, place].filter(Boolean).join(" · "));
  const presented = $derived(talk?.presented);
  const timed = $derived(talk ? unpaired(talk.presentations, talk.media, talk.presented) : []);
  const results = $derived(timed.map(({ id, at, liveAt }) => ({ id, at: liveAt ?? at, render: timedCard })).sort((a, b) => a.at - b.at));
  setContext("thread-tool-result", (call: string) => presented?.has(call) ? presentation : undefined);

  const showCatchUp = delayedNotice(() =>
    reachable && talk?.phase === "open" && talk.catchingUp
  );

  // The conversation is followed once its machine can tell it, and kept
  // through a drop of the connection.
  $effect(() => {
    if (talk === null || talk.machine !== machine || talk.token !== token) talk = shownTalk(machine, token);
    if (talk && (!talk.closed || listed === undefined)) return;
    if (page.viewer || page.picture || page.media || (!terminal && (shown || session || kept || outbox.pending || first))) {
      talk = talkFor(phone(), machine, token, first);
    }
  });

  $effect(() => {
    const current = talk;
    const row = listed;
    if (!current?.requestsLoaded || !row?.held) return;
    void current.run;
    void current.instance;
    void current.conversation;
    void row.conduct;
    untrack(() => current.syncConduct(row));
  });

  $effect(() => {
    if (reachable && listed?.held) approvalsOf(machine, lead ?? token).tidy(run);
  });

  /** The run is read while its sheet is open, and until it is known what
      became of an answer whose reply was lost. */
  const revision = $derived(run?.revision);
  const readsRun = $derived(run !== undefined && reachable && talk?.followed === true && (page.run !== null || team?.lost != null));
  $effect(() => {
    const store = team;
    if (!readsRun || !store) return;
    void revision;
    void store.again;
    untrack(() => void store.read(phone(), token, place));
  });

  // The sheet stays open over a run that ends, and says so.
  let lastRun = $state.raw<{ run: NonNullable<typeof run>; team: NonNullable<typeof team> }>();
  $effect(() => { if (run && team) lastRun = { run, team }; });
  ownSheet(page, "run", () => run || lastRun ? true : reachable && listed ? false : null);

  async function openSession(to: string) {
    page.run = null;
    await tick();
    await sheetClosed();
    push({ screen: "session", machine, token: to });
  }

  /** Sends the lead what the computer could not tell it, under the id the
      computer gave it. */
  function tellLead() {
    if (!untold || !talk) return;
    const { text, message } = untold;
    team?.told();
    void talk.send(text, [], message);
  }

  let omitted = false;
  $effect(() => {
    if (listed === undefined) omitted = true;
    else if (omitted) { omitted = false; void talk?.retry(); }
  });

  const conversation = $derived(talk?.machine === machine && talk.token === token ? talk.conversation : null);


  // Reading the session here marks it read on its machine, as far as its
  // last turn.
  $effect(() => {
    if (!reachable || talk === null || talk.phase !== "open" || session === undefined || !session.unread) return;
    if (notice?.request && (!focused || session.lastTurn === tappedTurn)) return;
    talk.markRead(session.lastTurn);
  });

  /** What is written to this session and not sent, kept apart from the
      screen so a lock or a way back to the list loses none of it. */
  const outbox = $derived(outboxOf(machine, token));

  const writing = $derived(!!outbox.text || outbox.attachments.images.length > 0);
  $effect(() => { page.writing = writing; });

  const commands = $derived(commandsOf(machine, token));
  /** The computer takes the commands offered here from a phone; while it is
      out of reach, whether it did. */
  const takes = $derived(!terminal && !expired && (followed ? where?.phoneCommands === true && talk?.takesCommands !== false : commands.offers !== null));

  // The offers are read once the conversation is, and again as anything
  // moves that may have changed them.
  $effect(() => {
    if (!(takes && reachable && talk?.followed)) untrack(() => commands.stale());
  });
  $effect(() => {
    if (!followed || !talk?.caughtUp) return;
    if (!takes) { untrack(() => commands.none()); return; }
    if (!reachable) return;
    void talk.offersMoved;
    void talk.run;
    void talk.instance;
    void commands.again;
    untrack(() => void commands.read(phone()));
  });

  // Each command started here has a row until the thread has its own.
  $effect(() => {
    if (!conversation || !talk) return;
    for (const run of commands.runs) {
      const row = conversation.commands[run.id];
      if (row !== undefined && row.state !== "sending") {
        const { state } = row;
        untrack(() => commands.heard(phone(), run.id, state));
      } else if (row === undefined && !(run.phase === "taken" && talk.ending.has(run.id))) {
        untrack(() => {
          conversation.running(run.id, run.command);
          conversation.commands[run.id].at = run.at;
        });
        if (run.phase === "taken" && reachable) untrack(() => void commands.ask(phone(), run.id));
      }
    }
    for (const { id, state } of Object.values(conversation.commands))
      if ((commands.away(id) && (state === "sending" || state === "dropped" || state === "failed")) || (state === "sending" && !commands.run(id))) untrack(() => conversation.forget(id, true));
  });

  /** For how many minutes the command that runs has printed nothing, as far
      as this phone has heard. */
  let quiet = $state(0);
  const running = $derived(conversation?.commandRunning ?? null);
  $effect(() => {
    quiet = 0;
    if (running === null || !reachable) return;
    void running.output.length;
    const at = Date.now();
    const timer = setInterval(() => { quiet = Math.floor((Date.now() - at) / 60_000); }, 5000);
    return () => clearInterval(timer);
  });

  function lookAt(ask: Ask | null) {
    if (ask === null) return;
    restTaps("page");
    page.command = ask;
  }

  function runCommand(ask: Ask) {
    restTaps("page");
    page.command = null;
    void commands.start(phone(), ask, talk?.run === null);
  }

  /** One taken back is over, whatever was asked about it meanwhile. */
  async function takeBack(id: string) {
    const from = commands;
    if (await talk?.endCommand(id, false)) from.drop(id);
  }

  /** The same command as on the sheet, where it runs in this session or
      waits to. */
  const already = $derived.by(() => {
    const words = page.command?.command;
    if (words === undefined) return null;
    if (running?.text === words) return "running";
    const waits = Object.values(conversation?.commands ?? {}).some(({ id, text, state }) => {
      const run = commands.run(id);
      return text === words && (state === "queued" || (state === "sending" && run?.phase === "taken" && run.waited));
    });
    return waits ? "waiting" : null;
  });

  /** What a command's row says that the thread does not know. */
  function says(command: Command): CommandLine | null {
    const { id, state, text } = command;
    const run = commands.run(id);
    if (run?.phase === "refused" || run?.phase === "unknown") {
      const why = run.phase === "unknown" ? { text: `${place} can’t tell whether it ran.`, again: true } : refusal(run, place);
      const anew = why.again && takes ? commands.anew(run) : null;
      return {
        text: why.text, bad: run.phase === "refused",
        acts: [
          ...(anew ? [{ label: "Run again", name: `Run ${text} again`, testid: "run-again", run: () => lookAt(anew) }] : []),
          { label: "Remove", name: `Remove ${text}`, testid: "remove-command", run: () => commands.remove(id) },
        ],
      };
    }
    const gone = relay === "connected" ? `${place} went away` : "this phone went offline";
    const asks = removed ? undefined : `Asks ${place} when it is back`;
    // The computer has it, and the thread not yet, or it came to nothing
    // and the computer is asked why.
    if (run?.phase === "taken" && (state === "sending" || state === "dropped")) {
      if (away) return state === "sending" ? { text: `${place} got this`, more: asks } : { text: "Not run", more: asks };
      return { text: state === "dropped" || commands.asks(id) ? `Asking ${place}…` : `${place} got this` };
    }
    if (state === "sending") {
      if (!run) return null;
      if (run.phase === "lost" || away) return { text: "Not known if it started", more: reachable ? `Asking ${place}…` : `Asks ${place} when it is back` };
      return { text: run.starts ? "Starting the session" : "Sending" };
    }
    if (!takes) return null;
    const ending = talk?.ending.has(id) === true;
    if (state === "running") {
      if (away) return { text: `Was running when ${gone}` };
      if (ending) return { text: "Stopping", dot: true };
      return {
        text: quiet > 0 && running?.id === id ? `Running, nothing new for ${quiet} min` : "Running", dot: true,
        ...(quiet > 0 && running?.id === id ? { more: `If it waits for somebody, that is on ${place}.` } : {}),
        acts: talk?.run && reachable ? [{ label: "Stop", name: `Stop ${text}`, testid: "stop-command", run: () => void talk?.endCommand(id, true) }] : [],
      };
    }
    if (state === "queued") {
      if (away) return { text: `Was waiting when ${gone}` };
      if (ending) return { text: "Taking back" };
      return {
        text: "Waiting for the agent to finish what it is doing",
        acts: !reachable ? [] : [{ label: "Take back", name: `Take back ${text}`, testid: "take-back-command", run: () => void takeBack(id) }],
      };
    }
    return null;
  }

  /** A tap near a mark is the nearest mark's, unless it is on something
      that takes taps itself. */
  function nearest(event: MouseEvent) {
    if (!takes || (event.target as HTMLElement).closest("button, a, summary, input, textarea") || !getSelection()?.isCollapsed) return;
    let best: HTMLElement | null = null;
    let far = 24;
    for (const mark of card?.querySelectorAll<HTMLElement>("button.run") ?? []) {
      const { left, right, top, bottom } = mark.getBoundingClientRect();
      const off = Math.hypot(event.clientX - (left + right) / 2, event.clientY - (top + bottom) / 2);
      if (off <= far) { far = off; best = mark; }
    }
    best?.click();
  }

  /** The sheet left the keyboard's place to the mark it was opened from. */
  let looked: Ask | null = null;
  $effect(() => { if (page.command) looked = page.command; });
  function toMark() {
    const block = looked && card?.querySelector(`[data-find="${CSS.escape(looked.block)}"]`);
    const mark = [...(block?.querySelectorAll<HTMLElement>("button.run") ?? [])].find((button) => button.getAttribute("aria-label") === `Run ${looked?.command}`);
    (mark ?? card)?.focus({ preventScroll: true });
  }
  ownSheet(page, "command", () => takes || commands.offers !== null && !terminal && !expired ? true : followed ? false : null);

  $effect(() => { page.writing = !!outbox.text || outbox.attachments.images.length > 0; });

  // The thread can recycle the tile that opened the full-size image.
  setContext<OpenPicture>(openPicture, (image, thumbnail) => {
    const message = Object.values(conversation?.messages ?? {}).find(item => item.images.includes(image));
    page.choose(0);
    page.picture = { image, thumbnail, message: message?.id, index: message?.images.indexOf(image) ?? 0 };
  });

  const failures = $derived.by(() => {
    const actions = new Map<string, { reason: string; again?: string; retry: () => void; remove?: () => void }>();
    for (const pending of outbox.unsent) {
      if (pending.state !== "failed" && pending.state !== "dropped") continue;
      const { id } = pending;
      actions.set(id, {
        reason: failureReason(pending),
        ...(pending.error === CANT_TELL && !pending.machineGone ? { again: "Send again" } : {}),
        retry: () => talk?.retryMessage(id),
        // Sent again, it would only end the same way.
        ...(pending.error === EXPIRED || pending.error === UNREADABLE ? { again: "Put back in the composer", retry: () => putBack(id) }
          : pending.error === SESSION_GONE || pending.error === COMPUTER_GONE || pending.machineGone
            ? { again: "Copy the message", retry: () => void core().copyText(pending.text).catch(() => {}) }
          : pending.error === SESSION_MOVED ? movedAction(pending) : {}),
        // Back in the composer it is gone from here too.
        ...(pending.error === EXPIRED || pending.error === UNREADABLE ? {} : { remove: () => talk?.removeMessage(id) }),
      });
    }
    return actions;
  });

  let visibility = $state<DocumentVisibilityState>(document.visibilityState);
  const told = new Set<string>();
  // Reading here that a message was not sent takes its notice away, or
  // keeps it from coming.
  $effect(() => {
    if (visibility !== "visible" || conversation === null || terminal) return;
    const messages = outbox.unsent.filter(({ id, state, doubtful }) => state === "dropped" && !doubtful && !told.has(id)).map(({ id }) => id);
    if (messages.length === 0) return;
    for (const id of messages) told.add(id);
    void phone().mail?.({ ask: "seen", messages }).catch(() => { for (const id of messages) told.delete(id); });
  });

  let thread = $state<Thread>();
  $effect(() => {
    const current = talk;
    const view = thread;
    if (!current || !view) return;
    // Rows are keyed by their number from the top, which a cut changes. Only
    // a reader at the foot keeps their place through one.
    const spot = page.spot;
    current.canCutHistory = () => !page.spot && !view.spot();
    const stop = beforeLock(locking => {
      if (locking) page.spot ??= view.spot();
    });
    let active = true;
    if (spot) void tick().then(async () => {
      if (!active) return;
      await view.goToSpot(spot);
      if (active) page.spot = null;
    });
    return () => {
      active = false;
      stop();
      current.canCutHistory = undefined;
    };
  });
  let sought = false;
  // A tapped notice opens the conversation at its message, once.
  $effect(() => {
    if (sought || unsent === undefined || !thread || !card || !conversation?.messages[unsent]) return;
    sought = true;
    const id = unsent;
    // The thread goes to its own place first, in the frame after it is laid out.
    void tick().then(() => requestAnimationFrame(() => requestAnimationFrame(() => showMessage(id))));
  });

  function showMessage(id: string) {
    const said = card?.querySelector<HTMLElement>(`[data-message="${CSS.escape(id)}"]`);
    if (!said || !card) return;
    const at = said.getBoundingClientRect();
    const view = card.getBoundingClientRect();
    if (at.top < view.top || at.bottom > view.bottom) {
      const range = document.createRange();
      range.selectNode(said);
      void thread?.center(() => range);
    }
    (said.querySelector(".bubble") ?? said).animate([{ boxShadow: "0 0 0 4px var(--accent-soft)" }, { boxShadow: "none" }], { duration: 2400, easing: "ease-out" });
  }

  function putBack(id: string) {
    const message = conversation?.messages[id];
    if (message) talk?.putBack(message);
  }

  /** The computer that has the session now, where the account lists it. */
  function movedTo(pending: Unsent) {
    const to = pending.movedTo ?? following.list?.sessions.find((row) => row.token === token && row.machine !== machine)?.machine;
    return following.list?.machines.find((row) => row.device === to);
  }

  function movedAction(pending: Unsent) {
    const to = movedTo(pending);
    return to === undefined || pending.movedOut
      ? { again: "Copy the message", retry: () => void core().copyText(pending.text).catch(() => {}) }
      : { again: "Send it there", retry: () => outbox.sendThere(phone(), pending.id, to.device) };
  }

  function failureReason(pending: Unsent) {
    return pending.error === MAY_ARRIVE ? MAY_ARRIVE
      : pending.error === SESSION_GONE ? `Not sent. This session was deleted on ${place}.`
      : pending.error === SESSION_MOVED ? `Not sent. The session moved to ${machineName(movedTo(pending))}.`
      : pending.error === EXPIRED ? `Not sent. It waited 3 days for ${place}.`
      : pending.error === COMPUTER_GONE ? `Not sent. ${place} was removed from your account.`
      : pending.error === UNREADABLE ? "Not sent. An image could not be read."
      : pending.machineGone ? `${place} was removed from your account. Chord can’t tell whether ${agent} read this message.`
      : pending.error === CANT_TELL ? `${place} can’t tell whether ${agent} read it.`
      : pending.missingImages ? pending.released ? MADE_ROOM : NO_IMAGE
      : pending.error === "Not confirmed by the agent. It may still arrive." ? pending.error
      : pending.asked || (pending.state === "dropped" && pending.doubtful) ? "The computer didn’t confirm delivery. This message may still arrive."
      : /too large|too big/i.test(pending.error ?? "") ? "This message is too large to send."
      : pending.state === "dropped" ? "The agent didn’t take this message."
      : !pending.images.length ? "The computer couldn’t accept this message."
      : pending.images.length === 1 ? "The computer couldn’t accept the image." : "The computer couldn’t accept the images.";
  }

  const queued = $derived(conversation?.waiting.filter((message) => message.state === "queued") ?? []);
  const agentWaitLine = $derived(conversation !== null && conversation.open.length > 0
    ? "Waits for the turn. Answer the request below to send it now"
    : "Waiting for the agent to finish what it is doing");
  // Once a message is said to wait for the computer, it does until the
  // computer has it, however the connection comes and goes.
  $effect(() => {
    if (away) outbox.computerAway();
    void outbox.unsent.map((message) => message.mail?.reached);
  });

  /** Why a message at the computer is not with the agent, in few words. */
  function onComputer(waits: Message["waits"]) {
    return waits === "account" ? `On ${place}, waits for your account`
      : waits === "closed" ? `On ${place}, closed to other devices`
      : conversation?.open.length ? `On ${place}, waits for your answer`
      : `On ${place}`;
  }

  /** The time, while something waits to get to the computer. */
  let now = $state(Date.now());
  $effect(() => {
    if (!outbox.waits) return;
    const tick = () => { now = Date.now(); };
    tick();
    const timer = setInterval(tick, 30_000);
    document.addEventListener("visibilitychange", tick);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", tick);
    };
  });

  /** When what waited for a day is dropped, and what would keep it from
      that. */
  function dropsLine(at: string | null, { offline }: { offline?: boolean } = {}) {
    return at === null ? null
      : `Dropped ${at} if ${offline ? "still offline" : away ? `${place} stays away` : `${place} doesn’t take it`}`;
  }

  function standing(id: string) {
    const waits = conversation?.messages[id]?.waits;
    const at = outbox.standing(id, now);
    if (at === null) return waits === undefined ? null : { icon: "checks", text: onComputer(waits), take: !conversation?.messages[id]?.sender, send: false };
    return standingLine(at, waits);
  }

  function sendingImages(images: Standing["images"]) {
    return images && images.of > 1 && images.sent > 0 ? `Sending, ${images.sent} of ${images.of} images` : "Sending";
  }

  function standingLine(at: Standing, waits?: Message["waits"]) {
    const { take } = at;
    switch (at.at) {
      case "sending": return { icon: "ring", text: at.images !== undefined ? sendingImages(at.images) : take && away ? `Goes when ${place} is back` : "Sending", take, send: false };
      case "offline": return { icon: "phone", text: "Waits for internet", take, send: false };
      case "account": return { icon: "check", text: away ? `Sent, waits for ${place}` : "Sent", take, send: false };
      case "away": return { icon: "check", text: `Sent, waits for ${place}`, take, send: false };
      case "computer": return { icon: "checks", text: onComputer(waits), take, send: waits === undefined && !away && conversation?.turn != null && !conversation.open.length };
      case "back": return { icon: "ring", text: "Taking back", take, send: false };
      case "unsure": return { icon: "ring", text: "Not known if it was stopped", take, send: false };
      case "onward": return { icon: "ring", text: `Goes on to ${machineName(following.list?.machines.find((row) => row.device === at.machine))}`, take, send: false };
      case "unseen": return { icon: "ring", text: `Not known if ${place} got it`, take, send: false };
      case "late": return { icon: "checks", text: `${agent} had already read it`, take, send: false, read: true };
    }
  }
  const waiting = $derived({
    standing,
    drops: (id: string) => dropsLine(outbox.drops(id, now), outbox.unsent.find((message) => message.id === id)?.mail),
    sendNow: () => void talk?.sendNow().catch(() => {}),
    remove: (id: string) => outbox.unsent.some(item => item.id === id && item.state === "waiting" && !item.heldBefore)
      ? () => talk?.removeMessage(id) : null,
    // One the agent took already stays in the thread.
    takeBack: (message: Message) => {
      if (outbox.unsent.some((unsent) => unsent.id === message.id && !unsent.mail && unsent.state === "waiting" && !unsent.doubtful && !unsent.unsaid && !unsent.heldBefore)) talk?.putBack(message);
      else void talk?.takeBack(message).catch(() => {});
    },
    lineFor: (id: string) => outbox.unsent.some((message) => message.id === id && message.state === "waiting" && !message.heldBefore)
      ? reachable || restoring ? "Waiting to send" : `Goes when ${place} is back`
      : agentWaitLine,
    line: agentWaitLine,
    canSend: queued.length > 0 && !outbox.unsent.some((message) => message.state === "waiting"),
    canTake: true,
    title: `Adds ${queued.length > 1 ? `the ${queued.length} waiting messages` : "this"} to the running turn`,
    takeTitle: "Takes it back into the composer",
    takeChord: "",
  });

  /** The requests with an answer that is not with the computer in a moment,
      and those that wait for one. */
  const answered = $derived(conversation?.open.flatMap(({ asked }) => {
    const answer = outbox.answers.to(asked);
    return answer === null || outbox.answers.going(answer) ? [] : [answer];
  }) ?? []);
  const toAnswer = $derived(conversation?.open.filter(({ asked }) => !answered.some((answer) => answer.request === asked.request)) ?? []);

  /** An answer that was not used, in a line that asks for nothing. */
  function unusedLine({ label, why, gone }: Unused) {
    switch (why) {
      case "late": return `Your answer, ${label}, came too late and was not used.`;
      case "expired": return `Your answer, ${label}, was not used. It waited 3 days for ${place}.`;
      case "computer-gone": return `Your answer, ${label}, was not used. ${place} was removed from your account.`;
      case "session-gone": return `Your answer, ${label}, was not used. This session was deleted on ${place}.`;
      case "moved": return `Your answer, ${label}, was not used. The session moved to another computer.`;
      case "unknown": return gone ? `${place} was removed from your account. Chord can’t tell whether your answer, ${label}, was used.`
        : `${place} can’t tell whether your answer, ${label}, was used.`;
      case "used": return `Your answer, ${label}, had already been used.`;
    }
  }
  // It stays until the user leaves the conversation or writes again.
  onDestroy(() => { if (conversation !== null) outbox.answers.seen(); });

  /** A phone on its side has no room to spare over the composer. */
  const low = $derived((innerHeight.current ?? 0) <= 500);
  /** The row the last message sent brought, by its number, 0 for none. */
  let hinted = $state(0);
  let messages = 0;
  function messageSent() {
    hinted = !low && hintMayCome(where) ? ++messages : 0;
  }
  // A session started here opens with its first message just sent.
  untrack(() => { if (first && firstSeen(first.id)) messageSent(); });

  let chosen = $state<string | null>(null);
  const target = $derived(notice?.request && !focused ? notice.request : null);
  const asked = $derived(target ? toAnswer.find(ask => ask.request === target) ?? null : toAnswer.find((ask) => ask.request === chosen) ?? toAnswer.find((ask) => !onlyOnTheMachine(conversation!, ask)) ?? toAnswer[0] ?? null);
  $effect(() => { chosen = asked?.request ?? null; });

  ownSheet(page, "menu", () => session ? true : null);
  // Restored before the requests were read, or asked during the lock.
  ownSheet(page, "sheet", () => asked || answered.length > 0 || terminal ? false : null);

  const closing = $derived((tapped || reply) && page.viewer && talk && conversation && !(notice?.request ?? reply?.request) && !asked && !media && !replied
    ? closingFor(conversation, talk.presented, shown ?? { id: page.viewer, row: viewing, finishedAt: reply?.finishedAt }) : null);
  const plain = $derived(closing !== null);
  const foldedLine = $derived.by(() => {
    if (!closing) return `Answer ${agent}`;
    const fragment = document.createElement("template");
    fragment.innerHTML = renderSaid(closing);
    return fragment.content.textContent?.trim() || `Answer ${agent}`;
  });
  const docked = $derived.by(() => {
    if (media || onlyThere || asked?.asked.type !== "questionAsked") return false;
    if (tapped || reply) return (notice?.request ?? reply?.request) === asked.request && (!shown?.mark || shown.mark === asked.asked.mark);
    return !!viewing && !!conversation && !!talk && questionFor(conversation, talk.presented, asked.request) === viewing.id;
  });

  /** What waits for the user has a row where the composer shows. It takes
      the place of a list of steps left from a turn that is over, and makes
      room for the keyboard. */
  const waitRow = $derived(run?.agent === null && asked === null && answered.length === 0 && !plain ? waitWords(waitsForYou) : null);
  /** The approval the lead asks for one more round of. The run may say that
      it waits later than the question comes. A computer that does not tell
      its runs does not name the approval, and its question says all. */
  const roundFor = $derived.by(() => {
    const conduct = asked?.asked.type === "permissionAsked" ? asked.asked.conduct : undefined;
    if (conduct?.kind !== "gate" || !(run || where?.phoneApprovals || conduct.who)) return null;
    const of = ({ id }: { id: number }) => id === conduct.gate;
    const known = run?.approvals.find(of);
    return {
      conduct, approval: run?.waiting.find(of) ?? null, who: conduct.who ?? known?.who ?? "An approver",
      look: known ? () => { page.run = [`gate:${known.id}`]; } : null,
    };
  });
  const typing = $derived((screen.insets.keyboard ?? 0) > 0);

  let card = $state<HTMLElement | null>(null);
  let stepsBox = $state<StepsBox | null>(null);
  // The composer is no place to put the focus here: it raises the keyboard.
  const toCard = () => card?.focus({ preventScroll: true });
  const steps = new Steps(
    () => conversation === null || (expired && listed === undefined) ? null : currentSteps(conversation),
    () => asked !== null,
    () => false,
    toCard,
  );
  setContext(shownSteps, steps);

  function leave() {
    stepsBox?.release();
    back();
  }
  /** An answer waits in the account while the computer is away. */
  const leaves = $derived(outbox.leaves && asked?.asked.mark !== undefined && talk?.instance != null);
  const secretAway = $derived(away && leaves && asked?.asked.type === "questionAsked" && asked.asked.questions.some((question) => question.secret));
  const answerNote = $derived.by(() => {
    if (reachable) return undefined;
    if (!leaves || secretAway) return reason;
    if (relay === "connected" && where?.state === "asleep" && where.follows === "away")
      return `${place} is asleep. Your answer is sent when it wakes.`;
    return `${reason} Your answer waits for the connection.`;
  });
  const onlyThere = $derived(conversation !== null && asked !== null && onlyOnTheMachine(conversation, asked));

  /** The request on screen, and whether something covers it. */
  let before: { request: string; covered: boolean } | null = null;
  $effect.pre(() => {
    const request = asked?.request ?? null;
    const covered = menu || media || page.run !== null || page.command !== null || !!page.picture || (!!page.viewer && !docked);
    if (before && before.request !== request && !before.covered) restTaps("answer");
    before = request === null ? null : { request, covered };
  });

  $effect(() => followPresence(phone(), machine, token, () => {
    if (!conversation || terminal) return null;
    if (!reachable || failed || !talk?.followed || where?.notifications === false) return "front";
    // The page can retain an old row while the host is reconnecting.
    const live = following.list?.sessions.find(row => row.machine === machine && row.token === token);
    if (!live?.held) return "front";
    const current = talk.caughtUp && !menu && !media && page.run === null && page.command === null && !page.picture && (!page.viewer || docked || plain);
    return {
      finished: current && !conversation.working && !live.running && !asked,
      request: current && !onlyThere ? asked?.request ?? null : null,
      lastTurn: live.lastTurn,
      waits: live.waits,
    };
  }, () => talk?.run ?? null));

  /** Something lies over the composer. */
  const covering = $derived(menu || media || !!page.sheet || !!page.picture || !!page.viewer || !!page.run || !!page.command);

  // The second callback follows a paint opportunity for the mounted thread.
  $effect(() => {
    const opened = talk;
    const route = current();
    if (!opened || !thread || route.screen !== "session" || opened.token !== route.token || opened.machine !== route.machine) return;
    const start = route.tappedAt;
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => opened.drawn(start));
    });
    return () => cancelAnimationFrame(frame);
  });

  const direct = directView();
  $effect.pre(() => {
    if (demo()) return;
    direct(machine, !!talk?.followed && talk.requestsLoaded, typing || covering || toAnswer.length > 0);
  });
  onDestroy(() => direct("", false, false));

  let settled = $state(false);
  $effect(() => {
    void talk?.run;
    void talk?.instance;
    void asked?.request;
    void asked?.asked.mark;
    settled = false;
    const timer = setTimeout(() => { settled = true; }, SETTLE);
    return () => clearTimeout(timer);
  });
  const reconnecting = $derived((innerWidth.current ?? 0) <= 360
    ? `Not sent. ${place} is reconnecting.`
    : `Not sent. ${place} is reconnecting. Answer again when it is back.`);
  const unanswered: RequestAnswers = {
    answer: (request, choice, words) => void talk?.answer(request, choice, words),
    openPage() {},
    reply: (request, answers) => void talk?.reply(request, answers),
    draft: (request) => outbox.ask(talk!.askKey(request)) ?? { picked: [], own: [] },
    keepDraft: (request, questions, draft) => outbox.keepAsk(talk!.askKey(request), { picked: draft.picked.map((picked, at) => questions[at]?.secret ? [] : picked), own: draft.own.map((words, at) => questions[at]?.secret ? "" : words), secret: questions.map((question) => question.secret === true) }),
    denyWords: (request) => outbox.ask(talk!.askKey(request))?.deny ?? "",
    keepDenyWords: (request, words) => outbox.keepAsk(talk!.askKey(request), { deny: words ?? "" }),
  };

  /** Why nothing can be sent now, where nothing can. */
  const off = $derived(talk?.starting ? "Starting the session again" : null);
  $effect(() => {
    // What a notification opened asks for an answer the session can no longer take.
    if (shown && page.viewer === shown.id && (terminal || (expired && !listed))) {
      untrack(closeViewer);
      return;
    }
    if (page.viewer || page.picture || media) return;
    if (opening && notice && followed && !listed?.held) {
      message(`This session is no longer on ${notice.name ?? place}.`);
      untrack(leave);
    } else if (target && reachable && talk?.requestsLoaded && asked === null) {
      if (shown) { focused = true; return; }
      message("This notification has expired. Open a session from the list.");
      untrack(leave);
    }
  });
  function focusRequest(node: HTMLElement) {
    if (!notice || !target || asked?.request !== target) return;
    chosen = target;
    const card = node.querySelector(".ask-card");
    if (!card) return;
    focused = true;
    if (docked) return;
    card.scrollIntoView({ block: "nearest" });
    card.animate([
      { boxShadow: "inset 0 0 0 2px var(--accent), 0 0 0 4px var(--accent-soft)" },
      { boxShadow: "none" },
    ], { duration: 2400, easing: "ease-out" });
  }
</script>

<svelte:document bind:visibilityState={visibility} />

<main class={["conversation", { pending: tapped && !talk && !terminal }]} data-testid="conversation" data-token={token}>
  <header class="top">
    <button class="ib" aria-label="Back" data-testid="back" onclick={leave}><Icon name="up" size={20} /></button>
    {#if line}
      <button class={["tt", { yours: line.yours }]} aria-haspopup="dialog" data-testid="run-line" onclick={() => (page.run = ["run"])}>
        <b dir="auto" data-testid="conversation-title">{session?.title ?? harness?.product ?? "Session"}</b>
        <small><span class="where" aria-hidden="true"><span class="st">{line.text}</span> · {[session?.projectName, place].filter(Boolean).join(" · ")}</span><Icon name="down" size={13} /><span class="sr-only">{line.spoken}. {[session?.projectName, place].filter(Boolean).join(", ")}. Opens the team’s run.</span></small>
      </button>
    {:else}
    <span class="tt">
      <b dir="auto" data-testid="conversation-title">{session?.title ?? notice?.title ?? harness?.product ?? "Session"}</b>
      <small>{[session?.projectName ?? notice?.project, where ? place : notice?.name ?? place, harness?.product].filter(Boolean).join(" · ")}</small>
    </span>
    {/if}
    <button class="ib more" aria-label="Session menu" data-testid="top-menu" onclick={() => (page.menu = true)}>···</button>
  </header>

  {#if removed && session === undefined && (talk === null || opening)}
    <div class="card plain">
      <p class="line" data-testid="conversation-gone">{lost}</p>
      {@render toSessions()}
    </div>
  {:else if opening && notice && !reachable}
    <div class="card plain">
      {#if failed || timedOut}
        <p class="line" data-testid="conversation-away">Opens when {notice.name ?? place} is back.</p>
      {:else}
        <p class="line quiet" data-testid="conversation-reading">Reading the conversation…</p>
      {/if}
    </div>
  {:else if session === undefined && (talk === null || terminal)}
    <div class="card">
      <p class="note" data-testid="conversation-gone">This session is no longer on {place}.</p>
      {#if conversation !== null}<Thread sender={messageSender} {conversation} stalled root={kept?.project ?? ""} intro={null} {agent} />{/if}
    </div>
  {:else if terminal}
    <div class="card plain"><p class="line" data-testid="conversation-terminal">Runs in a terminal on {place}. Read it on the desktop.</p></div>
  {:else if talk === null}
    <div class="card plain"><p class="line" data-testid="conversation-away">Opens when {place} is back.</p></div>
  {:else if conversation !== null}
    {const unread = $derived(conversation.entries.length === 0 && conversation.below.length === 0)}
    <!-- The marks take the keyboard; this only widens them for a thumb. -->
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class={["card", { unread: unread && (talk.phase === "failed" || away) }]} data-card onclick={nearest} bind:this={card} tabindex="-1" data-testid="conversation-card" data-phase={talk.phase}>
      {#if lost && !(removed && unread && talk.phase === "reading")}<div class="gone"><p data-testid="conversation-gone">{lost}</p>{@render toSessions()}</div>{/if}
      {#if talk.phase === "failed"}
        <div class="status">
        <p class="line" data-testid="conversation-failed">{talk.why}</p>
        <button class="again" data-testid="conversation-again" onclick={() => void talk?.retry()}>Try again</button>
        </div>
      {/if}
      {#if talk.phase === "reading" && conversation.entries.length === 0 && conversation.below.length === 0}
        {#if removed}
          <div class="status"><p class="line" data-testid="conversation-gone">{lost}</p>{@render toSessions()}</div>
        {:else}
        <div class="status"><p class={["line", { quiet: !away }]} data-testid="conversation-reading">{!away ? "Reading the conversation…" : `Opens when ${place} is back.`}</p></div>
        {/if}
      {/if}
      {#if talk.phase === "open" || conversation.entries.length > 0 || conversation.below.length > 0}
        <Thread
          bind:this={thread}
          sender={messageSender}
          {results}
          autoEarlier
          {conversation}
          stalled={away || expired || !session?.held}
          root={session?.project ?? kept?.project ?? ""}
          intro={null}
          {agent}
          onPutBack={(message) => talk?.putBack(message)}
          {failures}
          {waiting}
          onRun={takes ? (command, block) => lookAt(commands.look(block, command)) : undefined}
          offered={(block) => commands.offered(block)}
          {says}
        />
      {/if}
      {#if shown?.row && !reachable && !talk.presentations.some(row => row.id === shown?.id) && !talk.media?.some(row => row.id === shown?.id)}
        <div class="saved-card">
          <PresentationCard row={shown.row} files={talk.files} online={false} open={() => page.select(shown?.row)} />
        </div>
      {/if}
      {#if away && talk.phase === "open" && !lost}
        <p class="note" data-testid="conversation-stalled">{place} is away. The conversation goes on when it is back.</p>
      {:else if showCatchUp()}
        <p class="note" data-testid="conversation-catching-up">Catching up…</p>
      {/if}
      {#if untold}
        <div class="undo untold" role="status" data-testid="lead-untold">
          <span>The round is allowed, but the lead was not told.</span>
          {#if token === lead}<button onclick={tellLead} data-testid="tell-lead">Tell the lead</button>
          {:else}<button onclick={() => void openSession(lead!)} data-testid="to-lead">Open the lead</button>{/if}
        </div>
      {/if}
      {#if outbox.undoable}
        <div class="undo" role="status" data-testid="removed-message">
          Message removed
          <button onclick={() => talk?.undoRemoval()} data-testid="undo-remove">Undo</button>
        </div>
      {/if}
      {#if !waitRow || conversation.turn !== null}<StepsBox bind:this={stepsBox} {steps} onGone={toCard} />{/if}
      {#if answered.length > 0}
        <div class="answers">
          {#each answered as answer (answer.id)}
            <AnswerCard {answer} {conversation} line={standingLine(outbox.answers.standing(answer, now))} drops={dropsLine(outbox.answers.drops(answer, now), answer.mail)} onChange={() => outbox.answers.change(answer.id)} />
          {/each}
        </div>
      {/if}
      {#each outbox.answers.unused as unused (unused.id)}
        <p class="gone-by" role="status" data-testid="answer-unused">{unusedLine(unused)}</p>
      {/each}
      {#if asked !== null && onlyThere}
        <div class="dock">
          <div class="ask" data-testid="answer-there">
            <span class="ring"></span>
            <p><b>{agent}</b> waits on something only a window on {place} can settle. Answer on {place}.</p>
          </div>
        </div>
      {:else if asked !== null}
        {#if !docked}{@render question(false)}{/if}
      {:else if answered.length === 0 && !plain}
        <div role="status">
          {#key hinted}
            {#if hinted > 0 && !low && !waitRow}
              <HintRow {writing} inView={visibility === "visible" && !covering} onLeft={toCard} />
            {/if}
          {/key}
        </div>
        {#if waitRow && !typing}
          <button class="wait-row" aria-haspopup="dialog" data-testid="approval-waits" onclick={() => (page.run = [waitsForYou.length === 1 ? `gate:${waitsForYou[0].id}` : "run"])}>
            <i class="hole"></i><span><b>{waitRow.who}</b><em>{waitRow.rest}</em></span><Icon name="chev" size={14} />
          </button>
        {/if}
        {@render composer(false)}
      {/if}
      {#if outbox.notice || outgoing.error}<p class="note" role="status">{outbox.notice ?? outgoing.error}</p>{/if}
      {#if talk.compactError}<p class="note error" role="alert">{talk.compactError}</p>{/if}
      {#if talk.answerNotice}<p class="note" role="status">{talk.answerNotice}</p>{/if}
      {#if talk.stopError}<p class="note error" role="alert">{talk.stopError}</p>{/if}
      {#if talk.configureError !== null}
        <p class="note error" role="alert" data-testid="configure-error">{talk.configureError}</p>
      {/if}
    </div>
  {/if}
</main>

{#snippet toSessions()}
  <button class="again" data-testid="to-sessions" onclick={home}>Go to sessions</button>
{/snippet}

{#snippet question(inside: boolean)}
  {#if talk && conversation && asked}
    {#if secretAway}<p class="note" data-testid="secret-away">A secret answer is never left in your account. Answer when {place} is back.</p>{/if}
    <div class={["dock", { sheet: inside }]} {@attach fromAction(focusRequest)} data-testid="conversation-ask">
      {const request = $derived(talk.reconnectingRequest === asked.asked ? { ...asked, error: reconnecting } : asked)}
      {const armed = $derived(settled && (reachable || restoring || leaves) && talk.run !== null && team?.busy == null)}
      {#key JSON.stringify([talk.instance, talk.run])}
        {#if roundFor}
        <ApprovalCard {request} {...roundFor} {armed} answer={(choice) => unanswered.answer(request.request, choice)} />
        {:else}
        <RequestCard touch place={session?.projectName ? `In ${session.projectName} on ${place}.` : `On ${place}.`}
          {request}
          {conversation} {agent} who={null} root={session?.project ?? kept?.project ?? ""}
          {armed}
          id="phone-ask" answers={unanswered} onAnswered={inside ? sent : undefined}
          questionNote={inside ? answerNote : undefined}>
          {#snippet aside()}{#if toAnswer.length > 1}<span>{toAnswer.length - 1} more waiting</span>{/if}{/snippet}
        </RequestCard>
        {/if}
      {/key}
    </div>
  {/if}
{/snippet}

{#snippet composer(inside: boolean)}
  {#if talk && conversation}
    <Composer {page} answer={inside}
      {conversation}
      {agent}
      running={talk.running === true}
      {off}
      bind:text={outbox.text}
      attachments={outbox.attachments}
      harnessModes={talk.harnessControls?.modes ?? []}
      controlsAvailable={talk.controlsAvailable}
      compactAvailable={talk.controlsAvailable && talk.harnessControls?.compact === true && !talk.compactUnavailable}
      onCompact={() => void talk?.compact()}
      onStop={() => void talk?.stop()}
      onSend={(said, attached, request) => {
        void talk?.send(said, attached, undefined, outbox.mixedDraft ? undefined : request);
        messageSent();
        if (inside) sent();
      }}
      onConfigure={(change) => void talk?.configure(change)}
    />
  {/if}
{/snippet}

{#snippet presentation(call: string)}
  {const row = $derived(presented?.get(call))}
  {@render presentationCard(row)}
{/snippet}

{#snippet timedCard(id: string)}
  {@render presentationCard(timed.find(row => row.id === id))}
{/snippet}

{#snippet presentationCard(row: Presentation | undefined)}
  {#if talk && row}
    <PresentationCard {row} files={talk.files} online={reachable} open={() => page.select(row)} />
  {/if}
{/snippet}
{#if page.picture}
  {const picture = $derived(page.picture)}
  <PictureViewer image={picture.image ?? (picture.message ? conversation?.messages[picture.message]?.images[picture.index] : undefined)}
    thumbnail={picture.thumbnail} gone={lost ? toSessions : undefined} reason={lost} point={page.point} online={reachable} reached={state => page.reached(state)} close={() => page.picture = undefined} />
{/if}
{#if talk && media}
  <Media reason={lost ?? reason} gone={lost ? toSessions : undefined} {talk} {subtitle} online={reachable && talk.followed} close={() => page.media = false} open={row => page.select(row)} />
{/if}
{#if talk && page.viewer}
  <Viewer {page} retry={!viewing && reachable && (readFailed || talk.phase === "failed") ? () => {
    if (talk?.phase === "failed") void talk.retry();
    else attempt++;
  } : undefined} gone={lost ? toSessions : undefined} reason={removed ? lost! : unavailable ? "This presentation is no longer available." : reason} row={viewing} files={talk.files} online={reachable && talk.followed}
    loading={reachable && !viewing && !unavailable}
    {place} {subtitle} close={closeViewer}>
    {#snippet dock()}
      {#if docked && asked?.asked.type === "questionAsked"}
        {#key asked.asked.mark ?? asked.request}
          <PresentationSheet bind:folded={page.folded} line={asked.asked.questions[0]?.question ?? "Answer"}>
            {@render question(true)}
          </PresentationSheet>
        {/key}
      {:else if plain}
        <PresentationSheet bind:folded={page.folded} line={foldedLine}>
          {#if closing}<div class="closing" dir="auto"><Markdown text={closing} /></div>{/if}
          {#if !reachable}<p class="sleep">{reason}</p>{/if}
          <div class="reply">{@render composer(true)}</div>
        </PresentationSheet>
      {:else if tapped && notice?.request && !talk?.requestsLoaded}
        <p class="sleep">{reachable ? "Reading the question…" : reason}</p>
      {/if}
    {/snippet}
  </Viewer>
{/if}
{#if page.run && lastRun}
  <ApprovalsSheet {page} store={lastRun.team} run={run ?? lastRun.run} ended={run === undefined && reachable} {token} {place}
    sessions={following.list?.sessions.filter((row) => row.machine === machine) ?? []}
    live={reachable && run !== undefined && talk?.followed === true}
    away={away ? (relay === "connected" ? `${place} is away.` : "This phone is offline.") : null}
    lastSeen={where?.lastSeen} openSession={(to) => void openSession(to)} />
{/if}
{#if page.command}
  <RunSheet ask={page.command} store={commands} {place} {agent} live={takes && reachable && talk?.followed === true}
    away={relay !== "connected" ? "This phone is offline. Run it when it is connected."
      : where?.state === "asleep" ? `${place} is asleep. Run it when ${place} is awake.`
      : away ? `${place} is away. Run it when it is back.` : `Connecting to ${place}…`}
    holds={conversation?.readsOnly ? "reads" : conversation?.settings?.mode === "plan" ? "plan" : null}
    {already}
    onClose={() => { restTaps("page"); page.command = null; }} onLook={lookAt} onRun={runCommand} onGone={toMark} />
{/if}
{#if menu && session}<SessionMenu onMedia={supported && talk ? () => page.media = true : undefined} session={{ ...session, run: talk?.run, instance: talk?.instance, running: conversation?.turn != null }} top onClose={() => (page.menu = false)} onUnread={leave} />{/if}

<style>
  .saved-card { margin: 6px 12px; max-height: 28%; overflow-y: auto; }
  .pending { visibility: hidden; }
  .sleep, .closing { margin: 0; padding: 0 14px 10px; overflow-wrap: anywhere; }
  .sleep { font-size: 13px; color: var(--quiet-ink); }
  .closing { overflow-y: auto; }
  .reply { flex: none; padding: 0 9px 9px; }
  .dock.sheet { margin: 0; max-height: none; flex: 1 1 auto; }
  .dock.sheet :global(.ask-card) { min-width: 0; --indent: 0px; padding: 0 14px 12px; box-shadow: none; }
  .dock.sheet :global(.what) { font-size: 13px; color: var(--quiet-ink); }
  .dock.sheet :global(.ring) { display: none; }
  .dock.sheet :global(.question .ask) { font-weight: 600; }
  .dock.sheet :global(.options) { counter-reset: option; }
  .dock.sheet :global(.option) { position: relative; counter-increment: option; padding-right: 28px; }
  .dock.sheet :global(.option::after) {
    content: counter(option); position: absolute; right: 10px; top: 11px;
    color: var(--quiet-ink); font-size: 12px;
  }
  .dock.sheet :global(input) { font-size: 16px; }
  .undo {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: center;
    gap: 12px;
    color: var(--ink-2);
    font-size: 14px;
  }
  .undo button {
    padding: 0 12px;
    min-height: 48px;
    background: none;
    border: 0;
    color: var(--accent);
    font: inherit;
  }
  .untold { padding: 0 6px 0 16px; }
  .untold button { flex: none; }
  .status { flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 12px; }
  .card.unread { box-shadow: var(--card-cast); }
  .status .line { flex: none; }

  .conversation {
    height: 100vh;
    height: 100dvh;
    display: flex;
    flex-direction: column;
    padding: var(--inset-top) var(--inset-right) calc(max(var(--inset-bottom), var(--inset-keyboard)) + 6px) var(--inset-left);
    background: var(--deep);
    color: var(--ink);
  }

  .top {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 60px;
    padding: 0 8px 0 6px;
  }

  .ib {
    flex: none;
    width: 40px;
    height: 40px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--ink);
  }

  .ib,
  .again,
  .card :global(button.planned),
  .card :global(.state .link) {
    position: relative;
  }

  /* Each takes presses over 48 pixels each way, however small it is
     drawn. */
  .ib::after,
  .again::after,
  .card :global(button.planned)::after,
  .card :global(.state .link)::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: max(100%, 48px);
    height: 48px;
    translate: -50% -50%;
  }

  .card :global(.state .link) {
    display: inline-block;
  }

  .card :global(.state .acts) {
    margin-right: 0;
  }

  .card :global(.state .acts .link + .link) {
    margin-left: 12px;
  }

  /* What is written right to left reads so, each paragraph by its own
     first letters. */
  .card :global(.bubble p),
  .card :global(.md :is(p, li, h1, h2, h3, h4, h5, h6)) {
    unicode-bidi: plaintext;
    text-align: start;
  }

  .more { font-size: 24px; font-weight: 600; }

  .ib :global(svg) {
    transform: rotate(-90deg);
  }

  .tt {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .tt b,
  .tt small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tt b {
    font-size: 17px;
    font-weight: 600;
    color: var(--accent);
  }

  .tt small {
    font-size: 12.5px;
    color: var(--ground-quiet);
  }

  button.tt {
    align-self: stretch;
    justify-content: center;
    padding: 0 4px 0 0;
    border: 0;
    background: none;
    font: inherit;
    text-align: left;
  }

  button.tt small { display: flex; align-items: center; gap: 3px; }
  .where { position: relative; overflow: hidden; text-overflow: ellipsis; }
  .st { color: var(--ink-2); font-weight: 500; }
  .yours .st { color: var(--accent); font-weight: 600; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }

  .wait-row {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 48px;
    margin: 0 10px 8px;
    padding: 0 12px 0 14px;
    border: 0;
    border-radius: 14px;
    background: var(--field-bg);
    box-shadow: inset 0 0 0 1px var(--accent);
    color: var(--ink);
    font: inherit;
    font-size: 14.5px;
    text-align: left;
  }

  .wait-row span { flex: 1; min-width: 0; display: flex; white-space: pre; }
  .wait-row b { min-width: 0; overflow: hidden; text-overflow: ellipsis; font-weight: 600; }
  .wait-row em { flex: none; font-style: normal; }
  .wait-row :global(svg) { color: var(--ink-3); }
  .hole { flex: none; width: 9px; height: 9px; border-radius: 50%; box-shadow: inset 0 0 0 1.75px var(--accent); }

  .card {
    --conv-gutter: 16px;
    --conv-wide: 16px;
    --conv-measure: 140ch;
    flex: 1;
    min-height: 0;
    margin: 0 6px;
    display: flex;
    flex-direction: column;
    position: relative;
    overflow: hidden;
    border-radius: var(--card-radius);
    background: var(--card-bg);
    box-shadow: var(--card-cast), inset 0 2px 0 var(--accent);
  }

  /* Drawn to be seen as something to press without a pointer over it,
     inside the line's own height. */
  .card :global(button.run) { width: 22px; height: 22px; margin: -4px 1px -3px 5px; border-radius: 50%; color: var(--accent); background: var(--accent-soft); }
  /* In a block it may use the block's own padding before it wraps. */
  .card :global(.md pre button.run) { margin-right: -9px; }
  .card :global(button.run svg) { width: 14px; height: 14px; }
  .card :global(.md .code:has(button.run) > pre) { padding-right: 12px; }

  .card:focus {
    outline: none;
  }

  .card.plain {
    box-shadow: var(--card-cast);
    justify-content: center;
    align-items: center;
    gap: 12px;
  }

  .line {
    margin: 0;
    padding: 0 24px;
    text-align: center;
    font-size: 15px;
    color: var(--ink-2);
  }

  .line.quiet {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--quiet-ink);
  }

  .again {
    height: 38px;
    padding: 0 16px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface-2);
    color: var(--ink);
    font: inherit;
  }

  .note {
    flex: none;
    margin: 0 10px 10px;
    font-size: 13.5px;
    color: var(--ink-2);
  }

  .gone {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    padding: 14px 24px;
    text-align: center;
    font-size: 15px;
    color: var(--ink-2);
  }

  .gone p {
    margin: 0;
  }

  .note.error {
    color: var(--del);
  }

  .gone-by {
    flex: none;
    margin: 0 10px 10px;
    font-size: 13.5px;
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }

  .answers {
    flex: 0 1 auto;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0 10px 10px;
  }

  .dock {
    flex: none;
    max-height: 85%;
    min-height: 0;
    --ask-size: 14.5px;
    --ask-what-size: 15px;
    margin: 0 10px 10px;
    display: flex;
    overflow: hidden;
  }

  /* The agent's steps keep their line over what it asks. */
  :global([data-testid="steps-box"]) + .dock { max-height: calc(85% - 56px); }

  .dock :global(.ask-card) { flex: 1; min-height: 0; overflow: hidden; }
  .dock :global(.what), .dock :global(.actions), .dock :global(.means) { flex-shrink: 0; }
  .dock :global(.conduct) { --indent: 0px; line-height: 1.35; }
  .dock :global(.conduct .what) { flex-wrap: wrap; row-gap: 2px; }
  .dock :global(.conduct .what p) { flex-basis: calc(100% - 17px); }
  .dock :global(.conduct .what b) {
    display: inline-block;
    max-width: 100%;
    vertical-align: bottom;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .dock :global(.conduct .fact) { flex: none; font-size: 13px; }
  .dock :global(.conduct .thing) { flex: 0 1 auto; min-height: 0; }
  .dock :global(.conduct .what > span:last-child:not(.ring)) { margin-left: 17px; font-size: 12px; color: var(--ink-2); }
  .dock :global(.conduct .choice) { width: 100%; white-space: normal; text-align: left; }
  .dock :global(.conduct .scope) { margin: -2px 0 2px; }
  .dock :global(.option) { padding: 9px 10px; border-radius: 9px; }
  .dock :global(.question .ask), .dock :global(.option .label) { font-size: 15px; }
  .dock :global(.hint) { font-size: 13px; line-height: 1.4; }
  .dock :global(.chip) { display: inline-block; margin: 0 6px 0 0; }
  .dock :global(input) { height: 40px; background: transparent; font-size: 14.5px; }
  .dock :global(.box) { width: 20px; height: 20px; }
  .dock :global(.choice) { min-height: 40px; height: auto; position: relative; }
  .dock :global(.choice::after) { content: ""; position: absolute; inset: -4px 0; }
  .ask {
    display: flex;
    gap: 10px;
    align-items: baseline;
    padding: 14px 14px 12px;
    border-radius: 12px;
    background: var(--surface);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, var(--rule));
    color: var(--ink);
    font-size: 15px;
  }

  .ask p {
    margin: 0;
  }

  .ask b {
    font-weight: 600;
  }

  .ring {
    flex: none;
    align-self: flex-start;
    width: 9px;
    height: 9px;
    margin-top: 6px;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1.75px var(--accent);
  }

  @media (max-height: 500px) {
    .top {
      min-height: 44px;
    }

    /* The composer comes first where both have no room. */
    .card :global(.frame) {
      overflow: clip;
    }

    .note {
      margin-bottom: 4px;
      font-size: 12px;
      line-height: 16px;
    }
  }
</style>
