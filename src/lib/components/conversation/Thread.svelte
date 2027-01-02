<script lang="ts">
  import InfoTip from "$lib/components/InfoTip.svelte";
  import { aroundTextSize } from "$lib/textSize.svelte";
  import { setContext, tick, untrack } from "svelte";
  import { windowFrames, appFrames } from "$lib/mcpApp";
  import { waitsForTurn, waitsLine, type Command, type CommandLine, type Conversation, type Entry, type Message } from "$lib/conversation.svelte";
  import { placeResults, type TimedResult, clock, commandEnd, drawnPart, lineCount, liveRun, notRead, nowDoing, QUIET_MS, replyMarkdown, speaker, startedIds, timeBreaks, tokens, toHear, turnFailure, exactTime, dayName } from "$lib/thread";
  import { ahead, agentAt, ownImages, reportsShown, spoken, wakeShown, withoutPluginLead } from "$lib/instructions";
  import { sentParts, unsent } from "$lib/mention";
  import { mentionsOf } from "$lib/mentioned.svelte";
  import type { Spot } from "$lib/spot";
  import { threadHost, type Sender } from "$lib/threadHost";
  import { shareFolds } from "$lib/folds";
  import { shareAsking } from "$lib/stepAsking";
  import { askingOf } from "$lib/subagents";
  import { renderSaid } from "$lib/markdown";
  import { reduced } from "$lib/motion";
  import { elsewhere } from "$lib/computers.svelte";
  import Copy from "./Copy.svelte";
  import Icon from "./Icon.svelte";
  import Parts from "./Parts.svelte";
  import Plain from "./Plain.svelte";
  import Sent from "./Sent.svelte";
  import SentImages from "./SentImages.svelte";
  import ReviewCard from "./ReviewCard.svelte";
  import type { ReviewTarget } from "$lib/core";
  import { checksSaid, lineSaid, sentFolded, type ForkLine, type GoalChecks, type GoalItem, type GoalLine } from "$lib/threadLines";

  /**
   * The thread: who said what, in the order it happened. The user's words
   * sit to the right in a tinted bubble under "You", and what another
   * session sent sits there too, in a plain bubble under that session's
   * name; the agent's run on the left under its name, down a quiet line at
   * the side. Messages that wait for the agent stand under the thread until
   * a turn takes them. A command the user ran with a leading `!` sits on
   * the user's side in the shell's type, with what it printed under it; one
   * that waits, or runs while a turn does, stands under the thread until it
   * is over. The workbench's own sentence after a started
   * session's prompt is never shown as part of it, only behind a fold.
   *
   * The thread stays at its foot while it is there and new content comes,
   * and stays where the user scrolled to otherwise, with a way back down.
   *
   * A long thread draws only the entries in and near the view; the space
   * of the others stands above and below them at the height they were
   * drawn at, or at the height drawn entries average before they ever
   * were. What the reader looks at stays where it is when anything drawn
   * above it changes height or entries come above it. A short one is drawn
   * whole.
   */
  interface Standing {
    icon: string;
    text: string;
    take: boolean;
    send: boolean;
    /** It stays under a message the agent has read. */
    read?: boolean;
  }
  interface Failure {
    reason: string;
    again?: string;
    retry: () => void;
    /** None where the other act takes it out of the thread. */
    remove?: () => void;
  }
  interface Props {
    autoEarlier?: boolean;
    recoveredApps?: import("svelte").Snippet;
    results?: TimedResult[];
    chatCards?: import("svelte").Snippet<[number]>;
    conversation: Conversation;
    reviewerNotice?: {
      machine: string;
      dismissed: (id: string) => boolean;
      settings: () => void;
      dismiss: (id: string) => void;
    };
    /** The session's machine is out of reach: the thread stops where its
        stream stopped, with nothing said as live. */
    stalled?: boolean;
    /** The other machine it runs on. */
    machine?: string | null;
    copy?: boolean;
    /** It moved here from another machine: where from and when, where its
        work is, and the way to send it back while there is one. */
    arrived?: { earlier?: string; notesMissing?: boolean; notesTooLarge?: boolean; switchFromNotes?: boolean; to?: boolean; machine: string; at: number; queued: boolean; tip: string; onUndo: (() => void) | null } | null;
    /** The folder paths in the thread are shown from. */
    root: string | null;
    /** What stands above a thread with nothing in it yet. */
    intro: string | null;
    /** A quieter line under it. */
    introMore?: string | null;
    /** The agent's own name, for a run on its default model. */
    agent: string;
    /** Whether each run goes under the model its turn ran on; else under
        the agent's name. */
    models?: boolean;
    /** A message that failed to send is taken back into the composer. */
    onPutBack?: (message: Message) => void;
    /** Local failures stand at the time they were written. */
    failures?: ReadonlyMap<string, Failure>;
    /** The session that sent a message, or null for the user. */
    sender?: (message: Message) => Sender | null;
    /** What opens a file a message mentions, or null for one the viewer
        does not show. */
    opener?: (path: string) => (() => void) | null;
    /** Opens an image the user sent in the viewer, by its source and the
        name to show it under. Absent where a thread has no viewer. */
    onImage?: (picture: { src: string; caption: string }) => void;
    /** Room kept at the top for what stands over it, such as the find
        bar, in pixels. */
    room?: number;
    /** Whether the thread is on screen, where it draws its text at the
        size chosen for conversations and keeps the reader's place as that
        changes. Absent where the text has no such size. */
    inView?: boolean;
    /** What the messages that wait can do: be sent now, all of them, or
        each of the user's own be taken back. Absent where a thread offers
        neither. */
    waiting?: {
      sendNow: () => void;
      takeBack: (message: Message) => void;
      remove?: (id: string) => (() => void) | null;
      /** The line under each, which says what it waits for. */
      line: string;
      lineFor?: (id: string) => string;
      /** How far a message came that has a line of its own from the
          moment it is sent until it is read, always one row: an icon, the
          words, and what can be done there. Null for any other. */
      standing?: (id: string) => Standing | null;
      /** When one that waited for long is dropped, in a row of its own
          under that. */
      drops?: (id: string) => string | null;
      /** Whether they can be sent now. */
      canSend: boolean;
      /** Whether a message can be taken back: not while they are on
          their way. */
      canTake: boolean;
      /** What sending now does, for its tooltip. */
      title: string;
      /** What taking one back does, and the chord for the newest. */
      takeTitle: string;
      takeChord: string;
    };
    /** The message the list over the composer marks to go back to before:
        drawn as a draft under a line, and what would leave with it faded. */
    marked?: string | null;
    /** Opens the choices to go back to before a message of the user's
        own, while the session can go back: on each one in the
        conversation the agent runs now. */
    onGoBack?: ((message: Message) => void) | null;
    /** Undoes going back, from the line that marks it. */
    onUndo?: () => void;
    /** Signs in again to the MCP server named, from the note that says it
        needs it. None where the browser it would open is not the one the
        agent signs in from: the note then says how to sign in there. */
    onSignIn?: ((server: string) => void) | null;
    /** What the user's commands can do: be stopped while they run, taken
        back while they wait, and put back in the composer when they never
        reached the agent. Absent where a thread offers none of it. */
    commands?: {
      stop: (command: Command) => void;
      takeBack: (command: Command) => void;
      putBack: (command: Command) => void;
    };
    /** Runs a command the agent wrote for the user to run, from the mark
        beside it in the agent's reply. Absent where a thread offers no
        mark. */
    onRun?: (command: string, block: string) => void;
    /** The commands in a block of text that have the mark, where not every
        one has. */
    offered?: (block: string) => ReadonlySet<string>;
    /** What to say under a command in place of the thread's own line; null
        leaves that. */
    says?: (command: Command) => CommandLine | null;
    /** What the agent of that title sets the session to, its model, effort
        and reading only, for the fold a message it went out as shows.
        Empty where it sets none or is not known. */
    agentSettings?: (title: string) => string;
    /** The goal's lines: each change of it after the entry it followed, and
        its checks of a turn as one line at the turn's end. */
    goalLines?: GoalItem[];
    /** What a review's card offers: writing a message asking to fix what
        it found into the composer, and opening the changes it looked at,
        for a review whose target the viewer shows. Absent where a thread
        offers neither. */
    reviews?: {
      fix: (target: string) => void;
      changes: (asked: ReviewTarget | null, target: string) => (() => void) | null;
    };
    /** Where the conversation was forked, or this fork begins, each after
        the entry it follows. */
    forkLines?: ForkLine[];
    /** Forks a new session from before a message of the user's own, while
        the session can fork there: on each one but the first. */
    onForkHere?: ((message: Message) => boolean) | null;
    /** Starts the fork from before a message. */
    onFork?: (message: Message) => void;
  }

  let {
    machine = null,
    copy = false,
    arrived = null,
    autoEarlier = false,
    recoveredApps,
    results = [],
    chatCards,
    conversation,
    stalled = false,
    root,
    reviewerNotice,
    intro,
    introMore = null,
    agent,
    models = true,
    onPutBack,
    failures,
    sender,
    opener,
    onImage,
    room = 0,
    inView,
    waiting,
    marked = null,
    onGoBack = null,
    onUndo,
    onSignIn = null,
    commands,
    onRun,
    offered,
    says,
    agentSettings,
    goalLines = [],
    reviews,
    forkLines = [],
    onForkHere = null,
    onFork,
  }: Props = $props();

  type ReviewEntry = Extract<Entry, { kind: "review" }>;
  /** Each turn's review, by the turn. */
  let reviewOf = $derived(
    new Map(
      conversation.entries.flatMap((entry) => (entry.kind === "review" ? [[entry.turn, entry] as const] : [])),
    ),
  );
  /** A review the user stopped: its turn ended interrupted before the
      agent wrote it. */
  function stopped(review: ReviewEntry): boolean {
    return review.review === null && conversation.turns[review.turn]?.outcome === "interrupted";
  }
  /** Whether a stopped review's line stands under its started line, as no
      run of its turn draws anything to stand under. */
  function stoppedUnderStart(review: ReviewEntry): boolean {
    return (
      stopped(review) &&
      !conversation.entries.some((entry) => entry.kind === "agent" && entry.turn === review.turn && visible(entry))
    );
  }

  /** The fork lines, by the entry they follow: before every row where
      none, and after every row where it is no longer drawn. */
  let forkAfter = $derived.by(() => {
    const after = new Map<string, ForkLine[]>();
    const first: ForkLine[] = [];
    const last: ForkLine[] = [];
    for (const line of forkLines) {
      if (line.after === null) first.push(line);
      else if (!rowAt.has(line.after)) last.push(line);
      else after.set(line.after, [...(after.get(line.after) ?? []), line]);
    }
    return { after, first, last };
  });

  /** The goal's checks of each turn, by the agent entry they end. */
  let goalChecks = $derived(
    new Map(goalLines.flatMap((item) => (item.kind === "checks" ? [[item.after, item] as const] : []))),
  );
  /** The goal's changes, by the entry they follow: before every row where
      there was none, and after every row where it is no longer drawn. */
  let goalAfter = $derived.by(() => {
    const after = new Map<string, GoalLine[]>();
    const first: GoalLine[] = [];
    const last: GoalLine[] = [];
    for (const item of goalLines) {
      if (item.kind !== "line") continue;
      if (item.after === null) first.push(item);
      else if (!rowAt.has(item.after)) last.push(item);
      else after.set(item.after, [...(after.get(item.after) ?? []), item]);
    }
    return { after, first, last };
  });
  /** The goal check lines opened. */
  let checksOpen = $state(new Set<number>());
  function toggleChecks(id: number) {
    const next = new Set(checksOpen);
    if (!next.delete(id)) next.add(id);
    checksOpen = next;
  }
  /** The lines Chord sent shown whole, by check line and place in it. */
  let sentOpen = $state(new Set<string>());
  function toggleSent(id: string) {
    const next = new Set(sentOpen);
    if (!next.delete(id)) next.add(id);
    sentOpen = next;
  }


  /** A message's first words, to tell its buttons from another's. */
  function shortly(text: string): string {
    const line = text.trim().split("\n")[0] ?? "";
    return line.length > 40 ? `${line.slice(0, 39)}…` : line;
  }

  /** The last message that waits for a turn, under which sending them
      all now is offered. */
  let lastQueued = $derived(conversation.waiting.findLast(waitsForTurn)?.id ?? null);
  /** The newest of the user's own messages that wait, which the chord
      takes back. */
  let newestOwn = $derived(
    conversation.waiting.findLast(
      (said) => waitsForTurn(said) && (sender?.(said) ?? null) === null && elsewhere(said.by) === null,
    )?.id ?? null,
  );

  shareFolds(() => conversation.opened);

  /** The calls whose subagent asks now, which their steps say. */
  let asking = $derived(askingOf(conversation));
  shareAsking(() => asking);

  /** The messages whose workbench sentence stands open, and the commands
      whose output stands open whole. */
  let unfolded = $state<Record<string, boolean>>({});

  /** A command's output past this many lines shows only its last ones,
      until all of it is opened. */
  const TAIL = 12;

  const host = threadHost();
  const { timeOf, leftOutOf, sessionName } = host;
  const Started = host.started;

  function goToSender(from: Sender) {
    if (from.key !== null) host.goTo?.(from.key);
  }

  let scroller = $state<HTMLDivElement | null>(null);
  /** Whether the thread is at its foot, and so follows what comes. */
  let pinned = true;
  /** Something came while the user was scrolled up. */
  let behind = $state(false);

  /** The agent's last run in the running turn, where what it is doing now
      is said. */
  let liveKey = $derived(liveRun(conversation, stalled));

  /** The last run of each turn, which says how the turn ended. */
  let lastOfTurn = $derived.by(() => {
    const last = new Map<number, string>();
    for (const entry of conversation.entries) if (entry.kind === "agent") last.set(entry.turn, entry.key);
    return new Set(last.values());
  });

  /** The agent each turn worked as, by the turn's id: the one the last
      message so far to go out as one went out as, the user's or the prompt
      of a session started as one. */
  let workedAs = $derived.by(() => {
    const titles = new Map<number, string>();
    let title: string | null = null;
    for (const turn of Object.values(conversation.turns).sort((a, b) => a.id - b.id)) {
      for (const id of turn.messages) {
        const said = conversation.messages[id];
        const from = said === undefined ? null : (sender?.(said) ?? null);
        if (said === undefined || from?.workbench) continue;
        const agent = from?.plugin ? agentAt(ahead(said.text).rest)?.agent : spoken(said.text, from === null).agent;
        title = agent?.title ?? title;
      }
      if (title !== null) titles.set(turn.id, title);
    }
    return titles;
  });

  /** A plugin's words as they were sent, after what the workbench put
      ahead of them: a briefing, the user's unanswered messages it carried,
      and the agent note ahead of its start prompt, each where it has one. */
  function pluginWords(text: string) {
    const before = ahead(text);
    const led = agentAt(before.rest);
    return {
      text: withoutPluginLead(led?.rest ?? before.rest),
      instructions: null,
      reports: null,
      filesBack: null,
      briefing: before.briefing,
      carried: before.carried,
      agent: led?.agent,
    };
  }

  /** A cheap reading of what the thread holds, which changes whenever
      something new comes: more entries, a longer last part, a request,
      more output from the command that runs. */
  function pulse(): string {
    const last = conversation.entries[conversation.entries.length - 1];
    let tail = "";
    if (last?.kind === "agent") {
      const part = last.parts[last.parts.length - 1];
      if (part !== undefined)
        tail =
          part.kind === "text" || part.kind === "thinking"
            ? `${part.text.length}`
            : part.kind === "tool"
              ? `${part.done}:${part.output.length}`
              : part.kind;
      tail = `${last.parts.length}:${tail}`;
    }
    const command = conversation.commandRunning;
    const printed = command === null ? "" : `${command.id}:${command.output.length}`;
    return `${conversation.entries.length}|${conversation.below.length}|${tail}|${conversation.open.length}|${liveKey}|${printed}`;
  }

  let col = $state<HTMLDivElement | null>(null);
  /** The user opened a fold at the foot, and the thread has not gone on to
      its foot since. */
  let foldOpened = false;

  /** The name of a file the user opened or came back from, kept at the
      height it stands at as the viewer beside the thread changes the
      thread's width or the text changes size, until they scroll or
      anything else moves the thread. While there is one, it is the place
      kept, and not the line at the top of the view. */
  let holding: { node: HTMLElement; top: number } | null = null;

  /** Keeps `node` at the height it stands at while the thread's width
      changes, or at the one it is held at already; false when it is out of
      view. Out of view itself, the thread keeps what it held. */
  export function hold(node: HTMLElement): boolean {
    if (scroller === null || !scroller.contains(node)) return false;
    if (holding?.node === node) return true;
    if (!shown()) return false;
    holding = null;
    heard();
    const view = scroller.getBoundingClientRect();
    const box = node.getBoundingClientRect();
    if (box.bottom <= view.top || box.top >= view.bottom) return false;
    // Opening the viewer ends the wheel gesture before the browser
    // reflows the thread around the held name.
    scrolledBy = Number.NEGATIVE_INFINITY;
    holding = { node, top: box.top - view.top };
    return true;
  }

  /** Puts the name held back at its height once the thread has another
      width or text size, or is back in view. The thread follows its foot
      from there only if that is where the view then stands. False, and
      nothing is held, where the name is no longer drawn. */
  function settle(held: NonNullable<typeof holding>): boolean {
    if (scroller === null || !scroller.contains(held.node)) {
      holding = null;
      return false;
    }
    scroller.scrollTop += held.node.getBoundingClientRect().top - scroller.getBoundingClientRect().top - held.top;
    lastTop = scroller.scrollTop;
    pinned = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 2;
    footTop = pinned ? scroller.scrollTop : Number.NEGATIVE_INFINITY;
    if (pinned) behind = false;
    if (windowed) mark();
    return true;
  }

  // Marks new content as come while the user is scrolled up.
  $effect(() => {
    pulse();
    untrack(() => {
      heard();
      // What comes moves the thread only where it follows its foot, and
      // not while it is out of view.
      if (pinned && shown()) holding = null;
      if (!pinned || holding !== null) behind = true;
      // In a long thread its size changes as rows are drawn around the
      // view, so new content is followed here rather than by its size.
      else if (windowed || foldOpened)
        void tick().then(() => {
          if (scroller !== null) toEnd(scroller);
        });
      announce();
    });
  });

  // Follows the thread's own size while at the foot, so text that is drawn
  // a frame after it arrives, or grows as a whole replaces its pieces, is
  // followed all the same; and the size of the space it is shown in, which
  // shrinks as the dock or the composer under it grows.
  $effect(() => {
    if (col === null || scroller === null) return;
    const scrolled = scroller;
    const column = col;
    let height = 0;
    let across: number | null = null;
    const observer = new ResizeObserver((entries) => {
      if (!shown()) {
        if (holding !== null) returning = true;
        return;
      }
      // The column keeps its width until we can read the line before
      // it wraps. Its own resize reports the new layout before paint.
      const width = entries.find((entry) => entry.target === scrolled)?.contentRect.width;
      if (width !== undefined && width !== across) {
        const first = across === null;
        const reflowed = entries.some((entry) => entry.target === column);
        across = width;
        // A change of font can have moved the rows at the old width
        // already. Keep their place before taking the line, and finish
        // both changes before another scroll can arrive.
        if (!first && !returning) {
          if (reflowed && windowed && !following()) keep();
          remember();
        }
        column.style.width = `${width}px`;
        if (!reflowed) return;
      }
      const back = returning;
      returning = false;
      const previousHeight = height;
      height = viewHeight = scrolled.clientHeight;
      clamped = 0;
      if (back && holding !== null && settle(holding)) {
        if (windowed) requestAnimationFrame(look);
        return;
      }
      // Keep the last line above a growing composer when the fold left
      // it within half a view of the old bottom edge.
      if (foldOpened && height < previousHeight && scrolled.scrollHeight - scrolled.scrollTop - previousHeight < previousHeight / 2)
        foldOpened = false;
      if (back && !following()) putBack();
      heard();
      // Which rows to draw is worked out again a frame on: drawing them
      // now would change the size this has just been told of.
      if (windowed) requestAnimationFrame(look);
      if (!following()) {
        // The place is kept, and what stands at the top of the view then is
        // the line read from here on: the block kept can have moved wholly
        // above the view, and a change that comes before the thread looks
        // again keeps the line that is read now.
        if (windowed) {
          keep();
          mark();
        }
        return;
      }
      toEnd(scrolled);
    });
    observer.observe(col);
    observer.observe(scroller);
    return () => observer.disconnect();
  });

  // What the user sends goes on screen: the thread goes to its foot.
  let lastSent = 0;
  $effect(() => {
    const now = conversation.sentHere;
    untrack(() => {
      if (now > lastSent && scroller !== null) {
        follow();
        void tick().then(() => {
          if (scroller !== null) toEnd(scroller);
        });
      }
      lastSent = now;
    });
  });

  /** What waited under the thread when it was last followed. */
  let waitingThen = "";
  // What waits under the thread stands at its foot, under the newest of
  // what was said: while the thread follows its foot, a message that comes
  // to wait, or whose line under it changes, is brought wholly into view
  // once it is laid out, even just after a press in the thread, such as on
  // its own Send now.
  $effect(() => {
    const below = conversation.below.map((item) =>
      item.kind === "message" ? `${item.message.id}:${item.message.state}` : `${item.command.id}:${item.command.state}`,
    );
    const now = `${below.join(",")}|${waiting?.line}|${waiting?.canSend}|${waiting?.canTake}`;
    untrack(() => {
      if (now === waitingThen) return;
      waitingThen = now;
      if (!pinned || scroller === null) return;
      void tick().then(() =>
        requestAnimationFrame(() => {
          // A fold may have opened since this follow was scheduled.
          if (!foldOpened && scroller !== null) toEnd(scroller);
        }),
      );
    });
  });

  /** The last position seen or set here. A delayed scroll event for a
      position we set tells us nothing about the reader. */
  let lastTop = 0;
  /** Where the thread last put the view at its foot. */
  let footTop = Number.NEGATIVE_INFINITY;

  function toEnd(node: HTMLDivElement) {
    if (!pinned || !shown()) return;
    if (pending || dragging) {
      deferred = true;
      return;
    }
    node.scrollTop = node.scrollHeight;
    lastTop = footTop = node.scrollTop;
    foldOpened = false;
  }

  /** Whether the thread is laid out. A session not in front is not, so
      the conversations behind it cost nothing when the window is laid
      out; its sizes and its scroll position then read as nothing and are
      left alone. */
  function shown(): boolean {
    return scroller !== null && scroller.getClientRects().length > 0;
  }

  /** While a fold opens or a screen reader has moved the view far from
      the last rows, layout keeps the place in view. The next reply still
      takes a pinned thread to its foot. */
  function following(): boolean {
    if (!pinned || foldOpened || scroller === null) return false;
    if (!windowed || anchor === null || scroller.scrollTop === footTop) return true;
    return scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < Math.max(800, 2 * scroller.clientHeight);
  }

  /** When the user last scrolled the thread themselves: the wheel, a
      touch, a key that scrolls, or the scrollbar, and the momentum that
      goes on from it, scroll by scroll, after a finger has left. */
  let scrolledBy = Number.NEGATIVE_INFINITY;
  /** The scroll bar is held down, for as long as it is. */
  let dragging = false;
  let finger: Touch | undefined;
  const SCROLL_KEYS = new Set(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End", " "]);

  /** A follow between the input and the browser's movement can cancel
      the movement. Hold writes for a few frames and check where the
      view landed before catching up. */
  let pending = 0;
  let deferred = false;
  let footThen = Infinity;

  function resume() {
    if (!deferred || scroller === null) return;
    deferred = false;
    toEnd(scroller);
  }

  function pause() {
    cancelAnimationFrame(pending);
    let frames = 3;
    function frame() {
      if (--frames) pending = requestAnimationFrame(frame);
      else {
        pending = 0;
        heard();
        resume();
      }
    }
    pending = requestAnimationFrame(frame);
  }

  function follow() {
    scrolledBy = Number.NEGATIVE_INFINITY;
    holding = null;
    pinned = true;
    behind = false;
  }

  function userScrolls(delta = 0) {
    if (scroller === null) return;
    // A reversal can arrive before the first movement's scroll event.
    if (pending) heard();
    scrolledBy = performance.now();
    footThen = delta > 0 ? scroller.scrollHeight - scroller.clientHeight : Infinity;
    if (delta > 0 && endShows()) follow();
    else if (delta < 0 && pinned) pause();
  }

  function leaveFoot() {
    pinned = false;
    foldOpened = false;
    if (deferred) behind = true;
  }

  /** Take in a movement even before its scroll event. On the way down
      the foot the reader reached can already have moved on. */
  function heard() {
    if (scroller === null || !shown()) return;
    const top = scroller.scrollTop;
    if (top === lastTop) return;
    const down = top > lastTop;
    // A view that grows past the foot is scrolled back by the browser,
    // before the text wraps to its new width.
    if (!down && scroller.clientHeight > viewHeight && endShows()) clamped += lastTop - top;
    lastTop = top;
    if (!dragging && performance.now() - scrolledBy > 1000) return;
    scrolledBy = performance.now();
    holding = null;
    const foot = scroller.scrollHeight - scroller.clientHeight;
    if (down && Math.min(foot - top, Math.abs(footThen - top)) <= 32) {
      // Layout can shift the view down while an upward gesture is
      // pending. Only a reversal can end that gesture before it moves.
      const awaitingUp = pending && pinned && footThen === Infinity;
      if (!awaitingUp) follow();
      toEnd(scroller);
    } else if (top < foot && (!down || foldOpened)) {
      // Scrolling into an open fold also chooses a place to read.
      leaveFoot();
    }
    footThen = Infinity;
  }

  /** What the arrows walk in the thread: its folds, steps and links, and
      the folds an agent wrote, in the order they stand, while they are
      drawn. A file an answer names more than once is one stop, where it is
      named first, but for the one the keyboard is on. */
  function items(): HTMLElement[] {
    if (col === null) return [];
    const named = new Set<string>();
    return [...col.querySelectorAll<HTMLElement>("[data-thread-item], a[href], summary, [data-file-link]")].filter((item) => {
      if (item.getClientRects().length === 0 || (item as HTMLButtonElement).disabled) return false;
      const file = item.dataset.fileLink;
      if (file === undefined) return true;
      const once = `${item.closest<HTMLElement>("[data-row]")?.dataset.row}\n${file}`;
      const first = !named.has(once);
      named.add(once);
      return first || item === document.activeElement;
    });
  }

  /** The thread is one stop for Tab, as a list is. Up and Down move
      through what it holds, from where the keyboard is or, from the thread
      itself, from what is in view; Home and End go to the first and the
      last, and Escape goes back to the composer. The other keys that
      scroll scroll it. What is not drawn is drawn as the walk comes to it. */
  async function onThreadKey(e: KeyboardEvent) {
    // A shortcut of the app's opens no fold, and leaves a name held.
    if (!e.metaKey && !e.ctrlKey) holding = null;
    if (scroller === null) return;
    // Escape gives the keyboard back to the composer, as it does from the
    // palette, when there is one to type in.
    if (e.key === "Escape" && !e.metaKey && !e.ctrlKey && !e.altKey) {
      const field = scroller.closest("[data-session]")?.querySelector<HTMLElement>("[data-testid='composer-input']");
      if (field) {
        e.preventDefault();
        e.stopPropagation();
        field.focus();
      }
      return;
    }
    let all = items();
    const at = all.indexOf(document.activeElement as HTMLElement);
    // On the thread itself, Home and End scroll to the first and the last
    // here: the browser would scroll toward a height the thread no longer
    // has once it draws the rows there.
    if (windowed && at === -1 && (e.key === "Home" || e.key === "End") && !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey) {
      e.preventDefault();
      userScrolls();
      const home = e.key === "Home";
      if (!home) {
        pinned = true;
        behind = false;
      }
      await reveal(rows[home ? 0 : rows.length - 1].key, home ? "start" : "end");
      if (home) scroller.scrollTop = 0;
      else toEnd(scroller);
      look();
      return;
    }
    const walk = ["ArrowDown", "ArrowUp"].includes(e.key) || (at !== -1 && ["Home", "End"].includes(e.key));
    if (!walk || all.length === 0 || e.metaKey || e.ctrlKey || e.altKey) {
      if (SCROLL_KEYS.has(e.key)) {
        const up = e.key === "PageUp" || e.key === "Home" || e.key === "ArrowUp" || (e.key === " " && e.shiftKey);
        userScrolls(up ? -1 : 1);
      }
      return;
    }
    e.preventDefault();
    let next: HTMLElement | undefined;
    if (e.key === "Home" || e.key === "End") {
      const home = e.key === "Home";
      userScrolls();
      const row = rows.length === 0 ? null : await reveal(rows[home ? 0 : rows.length - 1].key, home ? "start" : "end");
      all = items();
      const inside = row === null ? [] : all.filter((item) => row.contains(item));
      // The last is what waits under the thread, where something does.
      next = home ? (inside[0] ?? all[0]) : all[all.length - 1];
      // At the last, the thread is at its foot, and follows it.
      if (!home) {
        pinned = true;
        behind = false;
      }
    } else if (at !== -1) {
      const down = e.key === "ArrowDown";
      next = all[at + (down ? 1 : -1)] ?? (await beyond(all[at], down)) ?? all[at];
    } else {
      const view = scroller.getBoundingClientRect();
      const seen = all.filter((item) => {
        const box = item.getBoundingClientRect();
        return box.bottom > view.top && box.top < view.bottom;
      });
      next = (e.key === "ArrowDown" ? seen[0] : seen[seen.length - 1]) ?? (e.key === "ArrowDown" ? all[0] : all[all.length - 1]);
    }
    if (next === undefined) return;
    userScrolls();
    // An item kept drawn far from the view is brought to it as a row not
    // drawn would be, so the rows around it are drawn as it comes.
    const row = windowed ? next.closest<HTMLElement>("[data-row]") : null;
    if (row !== null && scroller !== null) {
      const view = scroller.getBoundingClientRect();
      const box = row.getBoundingClientRect();
      if (box.bottom < view.top || box.top > view.bottom) await reveal(row.dataset.row!);
    }
    next.focus({ preventScroll: true });
    next.scrollIntoView({ block: "nearest" });
  }

  /** The next thing to walk to past what is drawn, drawing the rows that
      way until one holds something; nothing at the end of the thread. */
  async function beyond(from: HTMLElement, down: boolean): Promise<HTMLElement | undefined> {
    for (;;) {
      const { from: first, to } = range();
      const at = down ? to : first - 1;
      if (at < 0 || at >= rows.length) return undefined;
      userScrolls();
      const row = await reveal(rows[at].key);
      if (row === null) return undefined;
      const all = items();
      const here = all.indexOf(from);
      const next = here === -1 ? undefined : all[here + (down ? 1 : -1)];
      if (next !== undefined) return next;
      const inside = all.filter((item) => row.contains(item));
      if (inside.length > 0) return down ? inside[0] : inside[inside.length - 1];
    }
  }

  /** Whether the end of the thread is what is on screen. */
  export function endShows(): boolean {
    return scroller !== null && scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 2;
  }

  export function toFoot() {
    if (scroller === null) return;
    follow();
    moves += 1;
    scroller.scrollTo({ top: scroller.scrollHeight, behavior: "smooth" });
  }

  // The list over the composer brought a message into view; once it marks
  // none, closed or picked from, the thread follows its foot again.
  let wasMarked: string | null = null;
  $effect(() => {
    const now = marked;
    if (wasMarked !== null && now === null) untrack(toFoot);
    wasMarked = now;
  });

  function message(id: string): Message | null {
    return conversation.messages[id] ?? null;
  }

  let waitedClock = $state(Date.now());
  $effect(() => {
    const written = [...(failures?.keys() ?? [])].map(id => message(id)?.at)
      .concat(conversation.waiting.map((said) => said.written ?? said.at));
    if (written.length === 0) return;
    let timer: ReturnType<typeof setTimeout>;
    function updateClock() {
      const now = Date.now();
      waitedClock = now;
      const next = written.reduce<number>((soonest, at) =>
        at != null && at + QUIET_MS > now ? Math.min(soonest, at + QUIET_MS) : soonest, Infinity);
      if (Number.isFinite(next)) timer = setTimeout(updateClock, Math.min(next - now, QUIET_MS));
    }
    updateClock();
    return () => clearTimeout(timer);
  });

  /** When a message was written, where it says so: one read late, and one
      still not read minutes after. */
  function writtenShown(said: Message, at: number | null, noted: number | undefined): number | null {
    if (said.placed && said.state !== "dropped" && said.state !== "failed")
      return noted !== undefined || said.late === true ? (said.written ?? noted ?? null) : null;
    const since = said.written ?? at;
    const local = !said.placed || failures?.has(said.id) === true;
    return local && since !== null && waitedClock - since >= QUIET_MS ? since : null;
  }

  /** The error a session ended with is said where it offers to resume,
      and not again at the foot of the thread. */
  let endedWith = $derived.by(() => {
    if (conversation.ended === null) return null;
    const last = conversation.entries[conversation.entries.length - 1];
    return last?.kind === "note" && last.tone === "error" && last.signIn === undefined ? last.key : null;
  });

  function visible(entry: Entry): boolean {
    if (entry.key === endedWith) return false;
    if (entry.kind !== "agent") return true;
    if (entry.parts.some(drawnPart) || entry.key === liveKey) return true;
    const turn = conversation.turns[entry.turn];
    const review = reviewOf.get(entry.turn);
    // A review's run draws its card, and a stopped review says so on a
    // line of its own.
    if (review !== undefined && lastOfTurn.has(entry.key))
      return review.review !== null || turn?.outcome === "failed";
    return lastOfTurn.has(entry.key) && (turn?.outcome === "interrupted" || turn?.outcome === "failed");
  }

  /** Whether an entry draws anything: its own words, or the line where
      this run began after it. */
  function draws(entry: Entry): boolean {
    if (conversation.began !== null && entry.key === conversation.began.after) return true;
    if (entry.kind === "user") return message(entry.message) !== null;
    if (entry.kind === "note") return entry.key !== endedWith;
    return entry.kind === "compaction" || visible(entry);
  }

  /** The entries that draw something, in order: what the thread draws a
      window of. */
  let transcript = $derived.by(() => {
    const entries = conversation.entries.filter(draws);
    if (!failures?.size) return entries;
    // Refusals have no place in the transcript. Merge the local rows by
    // time without changing the order in which the agent saw other turns.
    const local: { entry: Extract<Entry, { kind: "user" }>; at: number }[] = [];
    for (const id of failures.keys()) {
      const said = message(id);
      if (said && (said.state === "dropped" || said.state === "failed")) {
        local.push({ entry: { kind: "user", message: id, key: `unsent-${id}` }, at: said.at ?? Infinity });
      }
    }
    local.sort((a, b) => a.at - b.at);
    const placed = new Set(local.map(row => row.entry.message));
    const joined: Entry[] = [];
    let next = 0;
    for (const entry of entries) {
      if (entry.kind === "user" && placed.has(entry.message)) continue;
      const at = writtenAt(entry);
      while (at !== null && next < local.length && local[next].at < at) joined.push(local[next++].entry);
      joined.push(entry);
    }
    return joined.concat(local.slice(next).map(row => row.entry));
  });
  function runEnd(entry: Extract<Entry, { kind: "agent" }>) {
    if (!lastOfTurn.has(entry.key)) return null;
    return entry.turn === conversation.current ? Infinity : conversation.turns[entry.turn]?.endedAt ?? null;
  }
  const placed = $derived(placeResults(transcript, results, writtenAt, runEnd, !!conversation.earlierMore || conversation.earlierCut || conversation.late));
  const rows = $derived(placed.rows);
  let rowAt = $derived(new Map(rows.map((entry, at) => [entry.key, at])));

  /** A thread of no more rows than this is drawn whole, as it costs
      little, and everything in it can be selected and read out at once. */
  const WHOLE_ROWS = 80;
  let windowed = $derived(rows.length > WHOLE_ROWS);

  /** The rows drawn, from the first to the last by key. Null until the
      thread has been looked at: then the last rows are drawn. */
  let win = $state<{ first: string; last: string; from: number; to: number } | null>(null);
  /** The space of the rows not drawn, above and below the rows drawn, and
      what the rows above add up to. The space above can stand off what
      they add up to: while the user scrolls it takes up what rows drawn
      above the view turned out to measure, so the view is not moved under
      them. It is what they add up to again once the first row is drawn. */
  let space = { above: 0, below: 0, base: 0 };
  const FIRST_DRAWN = 16;

  /** The rows drawn, as indices: from the first to just after the last. */
  function range(): { from: number; to: number } {
    const count = rows.length;
    if (!windowed) return { from: 0, to: count };
    if (win === null) return { from: Math.max(0, count - FIRST_DRAWN), to: count };
    const from = rowAt.get(win.first) ?? Math.min(win.from, count);
    const last = rowAt.get(win.last);
    const to = last === undefined ? Math.min(win.to, count) : last + 1;
    return to <= from ? { from: Math.max(0, count - FIRST_DRAWN), to: count } : { from, to };
  }

  // Keep the same keyed DOM nodes for running apps. Outside the window
  // their height is already included in the padding.
  // What the agent waited on the user for, which no work's time counts.
  setContext("thread-waits", () => conversation.requests);
  const frames = setContext(appFrames, windowFrames.thread());
  let parked = $derived.by(() => {
    const { from, to } = range();
    const keys = frames.rows();
    for (const key of keys) {
      const index = rowAt.get(key);
      if (index === undefined || (index >= from && index < to)) keys.delete(key);
    }
    return keys;
  });
  let drawn = $derived.by(() => {
    const { from, to } = range();
    const visible = rows.slice(from, to);
    if (!parked.size) return visible;
    const kept = [...parked].map(key => rows[rowAt.get(key)!]);
    return [...visible, ...kept].sort((a, b) => rowAt.get(a.key)! - rowAt.get(b.key)!);
  });

  /** The row of the marked message, and the rows after it, which would
      leave with it. */
  let markedKey = $derived(
    marked === null
      ? null
      : (rows.find((entry) => entry.kind === "user" && entry.message === marked)?.key ?? null),
  );
  let leaving = $derived.by(() => {
    if (markedKey === null) return new Set<string>();
    const at = rows.findIndex((entry) => entry.key === markedKey);
    return new Set(rows.slice(at + 1).map((entry) => entry.key));
  });

  let box = $state<HTMLDivElement | null>(null);
  /** The height each row was last drawn at, by key. */
  const heights = new Map<string, number>();
  /** The rows a selection lies in, by key, which stay drawn while it does
      and the view is no more than `HELD_REACH` rows from them. */
  let held: [string, string] | null = null;
  const HELD_REACH = 150;
  /** The row being brought into view, which stays drawn until it is. */
  let sought: string | null = null;
  /** What stood at the top of the view and how far below the top, when
      the thread was last looked at, and where it was scrolled to: the
      first row reaching into the view, and the innermost block of it that
      does, so the line read is what stays when the row reflows. */
  let anchor: { key: string; offset: number; block: Element; blockOffset: number } | null = null;
  let lookedTop = 0;


  /** The innermost block of a row that reaches into the view from above. */
  function blockAt(row: Element, top: number): Element {
    let at = row;
    for (let depth = 0; depth < 12; depth++) {
      let next: Element | null = null;
      for (const child of at.children) {
        const box = child.getBoundingClientRect();
        if (box.height > 0 && box.bottom > top) {
          next = child;
          break;
        }
      }
      if (next === null) break;
      at = next;
    }
    return at;
  }

  function rowNodes(): HTMLElement[] {
    return box === null ? [] : [...box.querySelectorAll<HTMLElement>(":scope > [data-row]")];
  }

  /** The height of a row never drawn: what the first rows drawn
      averaged, kept from then on, so the space of the rows not drawn
      changes only as rows are drawn. */
  let guess: number | null = null;

  /** The height of a row: as it was last drawn, or the guess. */
  function heightOf(key: string): number {
    return heights.get(key) ?? guess ?? 140;
  }

  function gapOf(): number {
    return box === null ? 0 : parseFloat(getComputedStyle(box).rowGap) || 0;
  }

  /** Where a row's top stands below the top of the box the rows are in:
      as drawn for the rows drawn, reckoned from them for the rest. */
  function topOf(row: number, gap: number): number {
    const { from } = range();
    let offset = space.above;
    for (let at = from; at < row; at++) offset += heightOf(rows[at].key) + gap;
    for (let at = from - 1; at >= row; at--) offset -= heightOf(rows[at].key) + gap;
    return offset;
  }

  /** What the rows from `from` to just before `to` add up to. */
  function sum(from: number, to: number, gap: number): number {
    let total = 0;
    for (let at = from; at < to; at++) total += heightOf(rows[at].key) + gap;
    return total;
  }

  /** Draws the space of the rows not drawn; with `grow`, only where it
      grows. Before the rows drawn change, the space grows and does not
      shrink, and it takes its size once they have: the thread is never
      short of its height on the way, which WebKit would answer by pulling
      the view up to fit. */
  function paint(grow = false) {
    if (box === null) return;
    const above = grow ? Math.max(space.above, parseFloat(box.style.paddingTop) || 0) : space.above;
    const below = grow ? Math.max(space.below, parseFloat(box.style.paddingBottom) || 0) : space.below;
    box.style.paddingTop = `${above}px`;
    box.style.paddingBottom = `${below}px`;
  }

  /**
   * Takes in where the thread stands: the heights of the rows drawn, the
   * row at the top of the view, and which rows to draw for the view and a
   * screen above and below it, or for the foot while it follows. Rows a
   * selection lies in stay drawn while the view is not far from them, and
   * the keyboard leaves a row before it goes.
   */
  function look() {
    if (scroller === null || box === null || !windowed || !shown()) return;
    // What moved under the reader since the thread last looked is put back
    // before the place is taken again. A browser tells of a scroll at the
    // frame after it, and rows can move in between: a type size, a font or
    // a width coming in.
    if (!following()) keep();
    for (const node of mark()) {
      const drawnAt = node.getBoundingClientRect();
      if (drawnAt.height > 0) heights.set(node.dataset.row!, drawnAt.height);
    }
    if (guess === null && heights.size > 0) {
      let total = 0;
      for (const height of heights.values()) total += height;
      guess = total / heights.size;
    }
    const count = rows.length;
    if (count === 0) {
      win = null;
      space = { above: 0, below: 0, base: 0 };
      return;
    }
    const spare = Math.max(400, scroller.clientHeight);
    const gap = gapOf();
    let from: number;
    let to: number;
    // The foot is drawn while the thread follows it and the view is there;
    // anywhere else, what is drawn is what is around the view.
    if (following()) {
      to = count;
      from = count;
      let filled = 0;
      while (from > 0 && filled < scroller.clientHeight + spare) {
        from -= 1;
        filled += heightOf(rows[from].key) + gap;
      }
    } else {
      // The view, a screen above and below it, measured from the top of
      // the box the rows are in.
      const seen = scroller.getBoundingClientRect().top - box.getBoundingClientRect().top;
      const start = seen - spare;
      const end = seen + scroller.clientHeight + spare;
      // From the first row drawn, back or on to the first row that reaches
      // into that, then on to the first past it.
      from = Math.min(range().from, count - 1);
      let top = topOf(from, gap);
      while (from > 0 && top > start) {
        from -= 1;
        top -= heightOf(rows[from].key) + gap;
      }
      while (from < count - 1 && top + heightOf(rows[from].key) < start) {
        top += heightOf(rows[from].key) + gap;
        from += 1;
      }
      to = from;
      while (to < count && top < end) {
        top += heightOf(rows[to].key) + gap;
        to += 1;
      }
      to = Math.max(to, from + 1);
    }
    // The rows a selection lies in, and the row the keyboard is on, stay
    // drawn while the view is not far from them.
    const active = document.activeElement;
    const focused =
      active instanceof HTMLElement && box.contains(active) ? active.closest<HTMLElement>("[data-row]")?.dataset.row : undefined;
    const kept: [string, string][] = [];
    if (held !== null) kept.push(held);
    if (focused !== undefined) kept.push([focused, focused]);
    for (const [first, last] of kept) {
      const lo = rowAt.get(first);
      const hi = rowAt.get(last);
      if (lo !== undefined && hi !== undefined && Math.max(to, hi + 1) - Math.min(from, lo) <= to - from + HELD_REACH) {
        from = Math.min(from, lo);
        to = Math.max(to, hi + 1);
      }
    }
    const aim = sought === null ? undefined : rowAt.get(sought);
    if (aim !== undefined) {
      from = Math.min(from, aim);
      to = Math.max(to, aim + 1);
    }
    const base = sum(0, from, gap);
    const off = space.above - space.base;
    space = { above: from === 0 ? 0 : Math.max(0, base + off), below: sum(to, count, gap), base };
    const next = { first: rows[from].key, last: rows[to - 1].key, from, to };
    if (win !== null && win.first === next.first && win.last === next.last) {
      paint();
      return;
    }
    paint(true);
    // The keyboard does not go with a row the thread stops drawing, which
    // it does only once the view is far from it.
    const at = focused === undefined ? undefined : rowAt.get(focused);
    if (at !== undefined && (at < from || at >= to)) scroller.focus({ preventScroll: true });
    win = next;
  }

  /** Takes what stands at the top of the view now as the line read: the
      first row reaching into the view, the innermost block of it that
      does, and where the view is scrolled to. Answers the rows drawn. */
  function mark(below = 0): HTMLElement[] {
    const nodes = rowNodes();
    if (scroller === null) return nodes;
    const view = scroller.getBoundingClientRect();
    anchor = null;
    for (const node of nodes) {
      const drawnAt = node.getBoundingClientRect();
      if (drawnAt.bottom > view.top + below) {
        const block = blockAt(node, view.top + below);
        anchor = {
          key: node.dataset.row!,
          offset: drawnAt.top - view.top - below,
          block,
          blockOffset: block.getBoundingClientRect().top - view.top - below,
        };
        break;
      }
    }
    lookedTop = scroller.scrollTop;
    return nodes;
  }

  /** Puts what stood at the top of the view back where it stood when the
      rows moved under it since the thread was looked at. A scroll since
      then, heard yet or not, is where the view is meant to be, and stays.
      While the user scrolls, the space above the rows drawn takes the
      change where it can: a scroll set then would stop theirs in WebKit. */
  function keep() {
    if (scroller === null || anchor === null || !shown()) return;
    const node = box?.querySelector<HTMLElement>(`:scope > [data-row="${CSS.escape(anchor.key)}"]`);
    if (node === null || node === undefined) return;
    // The block that stood there, or the row it was in when that block has
    // been drawn again since.
    const [kept, offset] = node.contains(anchor.block) ? [anchor.block, anchor.blockOffset] : [node, anchor.offset];
    const scrolled = scroller.scrollTop - lookedTop;
    const moved = kept.getBoundingClientRect().top - scroller.getBoundingClientRect().top - offset + scrolled;
    if (Math.abs(moved) < 0.5) return;
    const scrolling = dragging || performance.now() - scrolledBy < 1000 || performance.now() - glided < 1000;
    if (scrolling && range().from > 0 && space.above - moved >= 0) {
      space.above -= moved;
      paint();
      return;
    }
    const was = scroller.scrollTop;
    scroller.scrollTop += moved;
    lastTop = scroller.scrollTop;
    if (footTop === was) footTop = scroller.scrollTop;
    lookedTop += scroller.scrollTop - was;
  }

  /** The line that stood at the top of the view, by a character of it, and
      how far below the top, before the text rewraps or leaves view. */
  let line: { text: Text; at: number; offset: number } | null = null;
  /** The view's height at its last layout, and how far the browser has
      scrolled it back since as it grew. */
  let viewHeight = Infinity;
  let clamped = 0;
  /** The next layout has a line or a held file name to put back. */
  let returning = false;

  /** How far below the top of the view a character's line stands, or null
      where it is not drawn. */
  function lineOffset(text: Text, at: number): number | null {
    if (scroller === null || !scroller.contains(text) || at >= text.length) return null;
    const range = document.createRange();
    range.setStart(text, 0);
    range.setEnd(text, at + 1);
    const last = [...range.getClientRects()].at(-1);
    return last === undefined ? null : last.top - scroller.getBoundingClientRect().top;
  }

  /** Takes in the line at the top of the view. The character noted last
      stays while it stands where it did, so stepping the size up and down
      again ends at the line it began at. */
  function noteLine(below = 0) {
    if (scroller === null) return;
    mark(below);
    const now = line === null ? null : lineOffset(line.text, line.at);
    if (line !== null && now !== null && Math.abs(now - below - line.offset) < 1) return;
    line = null;
    const row = anchor === null ? null : box?.querySelector<HTMLElement>(`:scope > [data-row="${CSS.escape(anchor.key)}"]`);
    if (!row) return;
    const top = scroller.getBoundingClientRect().top + 2 + below;
    const range = document.createRange();
    const reaches = (text: Text, end: number) => {
      range.setStart(text, 0);
      range.setEnd(text, end);
      const drawnAt = range.getBoundingClientRect();
      return drawnAt.height > 0 && drawnAt.bottom > top;
    };
    const texts = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
    for (let next = texts.nextNode(); next !== null; next = texts.nextNode()) {
      const text = next as Text;
      if (text.data.trim() === "" || !reaches(text, text.length)) continue;
      let low = 0;
      let high = text.length - 1;
      while (low < high) {
        const middle = (low + high) >> 1;
        if (reaches(text, middle + 1)) high = middle;
        else low = middle + 1;
      }
      const offset = lineOffset(text, low);
      if (offset !== null) line = { text, at: low, offset: offset - below };
      return;
    }
  }

  /** Puts the line noted back where it stood, or where it is gone, what
      `keep` holds. */
  function putBack() {
    if (scroller === null) return;
    const now = line === null ? null : lineOffset(line.text, line.at);
    if (line === null || now === null) {
      lookedTop = scroller.scrollTop;
      keep();
    } else {
      scroller.scrollTop += now - line.offset;
      lastTop = scroller.scrollTop;
    }
    mark();
  }

  function remember() {
    heard();
    returning = holding !== null || !following();
    if (!returning) footTop = scroller!.scrollTop;
    else if (holding === null) noteLine(clamped);
    clamped = 0;
  }

  $effect.pre(() => {
    if (inView !== false) return;
    untrack(() => {
      if (shown()) remember();
    });
  });

  // A change of the conversations' text size leaves the reader where they
  // were: at the name held, at the foot, at the very top, or at the line
  // they read.
  const sized = $derived(inView !== undefined);
  $effect(() => {
    const view = scroller;
    if (!sized || view === null) return;
    return aroundTextSize(() => {
      if (!shown()) return () => {};
      heard();
      const held = holding;
      if (held !== null && view.contains(held.node)) return () => void settle(held);
      if (following()) return () => toEnd(view);
      if (view.scrollTop <= 0)
        return () => {
          view.scrollTop = 0;
          lastTop = 0;
          mark();
        };
      noteLine();
      return putBack;
    });
  });

  // A fold opened at the foot stays in view until more comes.
  function pressed(e: MouseEvent) {
    const fold = (e.target as Element).closest("summary, [aria-expanded]:not([aria-haspopup])");
    if (fold === null) return;
    const open = fold.matches("summary")
      ? (fold.parentElement as HTMLDetailsElement).open
      : fold.getAttribute("aria-expanded") === "true";
    foldOpened = pinned && !open;
  }

  // Once the rows drawn or the entries change: the foot while the thread
  // follows, what the reader looked at otherwise; then the rows for where
  // that leaves the view.
  let settling = 0;
  $effect(() => {
    void drawn;
    void win;
    untrack(() => {
      if (scroller === null) return;
      if (!windowed) {
        // Drawn whole, the thread is as a page is: the browser keeps the
        // reader's place, and its size says when to follow the foot. What
        // is drawn is kept as the window, so a thread that grows long goes
        // on from it.
        const first = rows[0]?.key;
        const last = rows[rows.length - 1]?.key;
        if (first === undefined || last === undefined) win = null;
        else if (win?.first !== first || win.last !== last) win = { first, last, from: 0, to: rows.length };
        space = { above: 0, below: 0, base: 0 };
        paint();
        return;
      }
      paint();
      // Where the user has scrolled counts before the thread moves.
      heard();
      if (following()) toEnd(scroller);
      else keep();
      // Drawing rows can call for others; a few rounds settle it.
      if (settling++ < 8) look();
      queueMicrotask(() => (settling = 0));
    });
  });

  // A selection holds the rows it lies in drawn.
  $effect(() => {
    const changed = () => {
      const selection = document.getSelection();
      const was = held;
      held = null;
      if (selection !== null && !selection.isCollapsed && box !== null) {
        const rowOf = (node: Node | null) =>
          (node instanceof Element ? node : node?.parentElement)?.closest<HTMLElement>("[data-row]") ?? null;
        const ends = [rowOf(selection.anchorNode), rowOf(selection.focusNode)].filter(
          (row): row is HTMLElement => row !== null && box!.contains(row),
        );
        if (ends.length > 0) {
          const at = ends.map((row) => rowAt.get(row.dataset.row!) ?? 0).sort((a, b) => a - b);
          held = [rows[at[0]].key, rows[at[at.length - 1]].key];
        }
      }
      if (was !== null && held === null) look();
    };
    document.addEventListener("selectionchange", changed);
    return () => document.removeEventListener("selectionchange", changed);
  });

  /**
   * Brings an entry into view, drawing it if it is not, and gives back
   * what it is drawn as: for find, and for opening the thread at a call.
   * The thread stops following its foot unless the entry is at it. With
   * `inside`, what in the entry matches it is what comes into view, and
   * the thread stops following its foot wherever the entry is, so what
   * comes after it in the same run leaves it where it was put.
   */
  export async function reveal(
    key: string,
    block: ScrollLogicalPosition = "nearest",
    inside: string | null = null,
  ): Promise<HTMLElement | null> {
    const at = rowAt.get(key);
    if (at === undefined || scroller === null || box === null) return null;
    holding = null;
    moves += 1;
    if (at < rows.length - 1 || inside !== null) {
      pinned = false;
      behind = false;
    }
    const find = () => box?.querySelector<HTMLElement>(`:scope > [data-row="${CSS.escape(key)}"]`) ?? null;
    sought = key;
    try {
      if (find() === null) {
        // To where the row is reckoned to stand, so the rows drawn with
        // it are the ones around it.
        const top = box.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop;
        scroller.scrollTop = top + topOf(at, gapOf());
        lastTop = scroller.scrollTop;
        look();
        await tick();
      }
      const row = find();
      ((inside === null ? null : row?.querySelector<HTMLElement>(inside)) ?? row)?.scrollIntoView({ block });
      lastTop = scroller.scrollTop;
    } finally {
      sought = null;
    }
    look();
    await tick();
    return find();
  }

  // The first message can sit below several screens of cards or contain
  // them itself. Start paging when scrolling up reaches that message.
  function nearStart(view: HTMLElement) {
    if (view.scrollTop < 200) return true;
    if (view.scrollTop >= lastTop || !results.length) return false;
    const first = rows.find(row => row.kind === "user" || row.kind === "agent");
    if (!first) return true;
    const node = rowNodes().find(row => row.dataset.row === first.key);
    if (!node) return false;
    const bounds = node.getBoundingClientRect();
    const top = view.getBoundingClientRect().top;
    return bounds.bottom >= top && bounds.top < top + 200;
  }

  /** Reads the messages before the first ones drawn and lays them above,
      with what was on screen where it stood. */
  export async function showEarlier() {
    const host = scroller;
    let key: string | undefined;
    let was: number | undefined;
    // Timed cards can move into a newly loaded turn. Follow the first
    // visible transcript row by its foot, below any changing date break.
    const moved = () => {
      const view = host?.getBoundingClientRect();
      if (!view) return;
      for (const node of rowNodes()) {
        const id = node.dataset.row!;
        const index = rowAt.get(id);
        if (index === undefined || rows[index].kind === "result") continue;
        const bounds = node.getBoundingClientRect();
        if (bounds.bottom <= view.top || bounds.top >= view.bottom) continue;
        key = id;
        was = bounds.bottom;
        break;
      }
    };
    moved();
    const first = rows[0]?.key;
    const count = rows.length;
    host?.addEventListener("scroll", moved);
    try { await conversation.earlierMore?.(moved); }
    finally { host?.removeEventListener("scroll", moved); }
    await tick();
    if (key === undefined || was === undefined || (rows.length === count && rows[0]?.key === first)) return;
    const row = await reveal(key, "start");
    if (row === null || scroller === null) return;
    scroller.scrollTop += row.getBoundingClientRect().bottom - was;
    lastTop = scroller.scrollTop;
    look();
  }

  // Room at the top comes and goes without moving what is in view: only a
  // thread at its top shows it.
  let roomWas = 0;
  $effect(() => {
    const now = room;
    untrack(() => {
      if (scroller === null || now === roomWas) return;
      const by = now - roomWas;
      roomWas = now;
      const top = scroller.scrollTop;
      scroller.style.setProperty("--room", `${now}px`);
      if (top <= 0) return;
      scroller.scrollTop = top + by;
      if (footTop === top) footTop = scroller.scrollTop;
      if (lookedTop === top) lookedTop = scroller.scrollTop;
      lastTop = scroller.scrollTop;
    });
  });

  /** The first row reaching into the view from above: where a search
      for new words starts. */
  export function topRow(): string | null {
    if (scroller === null) return null;
    const top = scroller.getBoundingClientRect().top;
    for (const node of rowNodes()) if (node.getBoundingClientRect().bottom > top) return node.dataset.row ?? null;
    return null;
  }

  /** Where the reader is in the thread, said so that another thread of the
      same conversation finds it; null at the foot, which a thread opens at. */
  export function spot(): Spot | null {
    if (scroller === null || pinned || !shown()) return null;
    const view = scroller.getBoundingClientRect().top;
    const node = rowNodes().find((one) => one.getBoundingClientRect().bottom > view);
    const at = node === undefined ? undefined : rowAt.get(node.dataset.row!);
    if (node === undefined || at === undefined) return null;
    const { kind } = rows[at];
    const when = writtenAt(rows[at]);
    const nth = rows.slice(0, at).filter((entry) => entry.kind === kind && writtenAt(entry) === when).length;
    return { kind, at: when, nth, offset: node.getBoundingClientRect().top - view };
  }

  /** Brings the thread to where the reader was in another thread of the
      same conversation: the same row, or the last one written before it
      where this thread does not have it. */
  export async function goToSpot(to: Spot) {
    const same = rows.filter((entry) => entry.kind === to.kind && writtenAt(entry) === to.at)[to.nth];
    const { at } = to;
    const row = same ?? (at === null ? undefined : rows.findLast((entry) => (writtenAt(entry) ?? Infinity) <= at));
    if (row === undefined || (await reveal(row.key, "start")) === null) return;
    const node = box?.querySelector<HTMLElement>(`:scope > [data-row="${CSS.escape(row.key)}"]`) ?? null;
    if (node === null || scroller === null) return;
    pinned = false;
    behind = false;
    const offset = same === undefined ? 0 : to.offset;
    scroller.scrollTop += node.getBoundingClientRect().top - scroller.getBoundingClientRect().top - offset;
    lastTop = scroller.scrollTop;
    if (windowed) mark();
    look();
  }

  /**
   * Puts what find found in the middle of the view, and into view across
   * a block that scrolls sideways. It glides there from near, and is there
   * at once from further than a screen away or where the system asks for
   * less motion. Rows drawn on the way can cut a glide short, so once the
   * thread is still the match is put in the middle at once if it is not
   * there, unless the user has scrolled since. `range` gives the match as
   * it is drawn then. The thread stops following its foot.
   */
  export async function center(range: () => Range | null) {
    const first = range();
    if (first === null || scroller === null) return;
    // A match in a fold an agent wrote shut is opened to.
    for (let node = first.startContainer.parentElement; node !== null; node = node.parentElement)
      if (node instanceof HTMLDetailsElement) node.open = true;
    const began = performance.now();
    const mine = ++moves;
    if (!place(first, true)) return;
    await still();
    if (scroller === null || scrolledBy > began || moves !== mine) return;
    const again = range();
    if (again === null) return;
    const at = again.getBoundingClientRect();
    const view = scroller.getBoundingClientRect();
    if (Math.abs(at.top + at.height / 2 - (view.top + view.height / 2)) > view.height / 4) place(again, false);
  }

  /** Scrolls a range to the middle of the view; answers whether it
      glides there. */
  function place(range: Range, glides: boolean): boolean {
    if (scroller === null) return false;
    const at = range.getBoundingClientRect();
    if (at.width === 0 && at.height === 0) return false;
    const view = scroller.getBoundingClientRect();
    const by = at.top + at.height / 2 - (view.top + view.height / 2);
    const glide = glides && !reduced() && Math.abs(by) <= scroller.clientHeight;
    const across = range.startContainer.parentElement?.closest<HTMLElement>("pre, [data-testid='diff']") ?? null;
    if (across !== null && across.scrollWidth > across.clientWidth) {
      const side = across.getBoundingClientRect();
      if (at.left < side.left || at.right > side.right)
        across.scrollTo({ left: across.scrollLeft + at.left - side.left - side.width / 3, behavior: glide ? "smooth" : "instant" });
    }
    if (Math.abs(by) < 1) return false;
    pinned = false;
    const top = Math.max(0, Math.min(scroller.scrollHeight - scroller.clientHeight, scroller.scrollTop + by));
    lastTop = top;
    // While it glides, rows drawn above the view take up their own
    // difference in height, as while the user scrolls, so nothing set
    // stops the glide.
    if (glide) glided = performance.now();
    scroller.scrollTo({ top, behavior: glide ? "smooth" : "instant" });
    return glide;
  }

  /** Waits until the thread has not moved for a few frames, or a second
      and a half has gone. */
  function still(): Promise<void> {
    return new Promise((resolve) => {
      let last = scroller?.scrollTop ?? 0;
      let same = 0;
      let left = 90;
      const check = () => {
        const now = scroller?.scrollTop ?? 0;
        same = now === last ? same + 1 : 0;
        last = now;
        left -= 1;
        if (same >= 3 || left <= 0) resolve();
        else requestAnimationFrame(check);
      };
      requestAnimationFrame(check);
    });
  }

  /** How many times the thread was sent somewhere on purpose: to a match,
      to an entry, or to its foot. */
  let moves = 0;

  /** When find last set the thread gliding. */
  let glided = Number.NEGATIVE_INFINITY;

  /**
   * What a screen reader hears of a long thread. Its log says nothing
   * itself there, since rows drawn as the reader scrolls would be read out
   * as if they had just come; what comes while the thread is open is said
   * here instead: a message, a block of the agent's text once it is whole,
   * and a note.
   */
  let said = $state("");
  const opened = Date.now();
  const told = new Set<string>();

  function plain(markdown: string): string {
    const made = document.createElement("template");
    made.innerHTML = renderSaid(markdown);
    return (made.content.textContent ?? "").trim();
  }

  function announce() {
    if (!windowed) return;
    const fresh = toHear(conversation, told, opened, {
      message: (message) => spoken(message.text, sender?.(message) == null).text,
      block: plain,
    });
    if (fresh.length > 0) said = fresh.join("\n\n");
  }

  /** Where this run began, when its line stands at the top: nothing
      before it is drawn yet, or nothing was found. */
  let beganAtTop = $derived(conversation.began !== null && conversation.began.after === null);

  /** The line where this run began, which always names its day. */
  let beganAt = $derived(
    conversation.began === null ? "" : `${dayName(conversation.began.at)} ${clock(conversation.began.at)}`,
  );

  /** When each row was written. */
  function writtenAt(entry: Entry | (TimedResult & { kind: "result" })): number | null {
    if (entry.kind === "result") return entry.at;
    if (entry.kind === "user") {
      const said = conversation.messages[entry.message];
      return said === undefined ? null : (said.at ?? timeOf(said.id));
    }
    if (entry.kind === "command") return conversation.commands[entry.command]?.at ?? null;
    return entry.kind === "agent" || entry.kind === "compaction" ? entry.at : null;
  }

  /** The times set between the rows, by the row each stands before. The row
      right under the line where this run began has none, since the line
      says the time. */
  let breaks = $derived.by(() => {
    const set = timeBreaks(rows.map((entry) => ({ key: entry.key, at: writtenAt(entry) })));
    const began = conversation.began;
    if (began !== null) {
      const at = began.after === null ? 0 : rows.findIndex((entry) => entry.key === began.after) + 1;
      if (at < rows.length) set.delete(rows[at].key);
    }
    return set;
  });
</script>

<div class="frame">
<!-- One stop for Tab, walked with the arrows; the pointer handlers only
     note that the user acted in the thread. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class={["thread", { foot: conversation.earlier === "loading" || conversation.earlier === "read", windowed }]}
  bind:this={scroller}
  onscroll={() => {
    const earlier = autoEarlier && scroller !== null && !conversation.earlierMoreLoading && conversation.earlierMore && nearStart(scroller);
    heard();
    look();
    if (earlier) void showEarlier();
  }}
  onpointerdown={(e) => {
    // A press on the scrollbar itself scrolls, until it is let go. The
    // scrollbar is at the thread's right edge, over it where it overlays;
    // a press on the thread's own margin elsewhere scrolls nothing.
    if (scroller !== null && e.target === scroller && e.offsetX >= scroller.clientWidth - 16) {
      userScrolls();
      dragging = true;
      const up = () => {
        heard();
        dragging = false;
        resume();
        window.removeEventListener("pointerup", up);
        window.removeEventListener("pointercancel", up);
      };
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", up);
    }
  }}
  onmousedown={(e) => {
    // The second press of a double click is no new one: the thread may be
    // on its way to the width the first one gave it.
    if (e.detail < 2) holding = null;
  }}
  onkeydowncapture={(e) => {
    // Plain Page Up on the thread itself scrolls when there is room
    // above. A reply can arrive before the key bubbles, and the movement
    // itself can come after the wait for a wheel ends.
    if (e.key !== "PageUp" || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    if (e.target === e.currentTarget && e.currentTarget.scrollTop > 0) leaveFoot();
  }}
  onkeydown={onThreadKey}
  onclickcapture={pressed}
  onwheel={(e) => {
    if (!e.ctrlKey && Math.abs(e.deltaY) >= Math.abs(e.deltaX)) userScrolls(e.deltaY);
  }}
  ontouchstart={(e) => { finger = e.touches.length === 1 ? e.touches[0] : undefined; }}
  ontouchmove={(e) => {
    if (finger === undefined || e.touches.length !== 1) return;
    const next = e.touches[0];
    const dy = finger.clientY - next.clientY;
    if (Math.abs(dy) > Math.abs(finger.clientX - next.clientX)) userScrolls(dy);
    finger = next;
  }}
  role="log"
  aria-live={windowed ? "off" : undefined}
  aria-label="The conversation"
  data-testid="thread"
  tabindex="0"
>
  <div class="col" bind:this={col}>
    {#if conversation.earlierMore}
      <p class="note"><button class="more-earlier" data-testid="show-earlier-messages" disabled={conversation.earlierMoreLoading} onclick={showEarlier}>Show earlier messages</button></p>
      {#if conversation.earlierMoreWhy !== null}
        <p class="note" data-testid="earlier-more-why">These messages {notRead(conversation.earlierMoreWhy)}</p>
      {/if}
    {/if}
    {#if conversation.earlierCut && !transcript[0]?.startCut}
      <p class="intro" data-testid="earlier-cut">Earlier messages are unavailable.</p>
    {/if}
    <!-- Earlier messages that could not be read are said to be missing for
         as long as the thread is drawn, above whatever comes after. -->
    {#if (conversation.late && conversation.earlier !== "loading") || (intro !== null && (conversation.earlier === "unread" || (conversation.entries.length === 0 && conversation.below.length === 0 && conversation.began === null && conversation.earlier !== "loading")))}
      <p class="intro" data-testid="thread-intro">
        {conversation.late ? `Earlier messages of this session ${notRead(conversation.earlierWhy)}` : intro}{#if introMore !== null && !conversation.late}<span class="can" data-testid="thread-intro-more">{introMore}</span>{/if}
      </p>
    {/if}
    {#if conversation.earlier === "loading"}
      <p class="now reading" data-testid="earlier-reading"><span class="caret"></span>Reading the earlier messages</p>
    {:else if conversation.earlier === "read" && beganAtTop}
      <p class="note" data-testid="earlier-none">
        <Icon name="info" size={13} />No earlier messages were found for this session.
      </p>
    {/if}
    {#if beganAtTop || (conversation.began === null && conversation.earlier !== "loading")}
      {@render runBegan()}
    {/if}

    {#each goalAfter.first as line (line.id)}<div class="row">{@render goalLine(line)}</div>{/each}
    {#each forkAfter.first as line (line.id)}<div class="row">{@render forkLine(line)}</div>{/each}
    {#if rows.length > 0}
    <div class="rows" bind:this={box} data-testid="thread-rows">
    {#each drawn as entry (entry.key)}
      <div class={["row", { leaves: leaving.has(entry.key), back: entry.key === markedKey }]} data-row={parked.has(entry.key) ? undefined : entry.key} hidden={parked.has(entry.key)}>
      {#if entry.key === markedKey}
        <div class="divider here" data-testid="back-here"><span>Back to here</span></div>
      {/if}
      {#if entry.wentOn}
        <div class="divider" data-testid="went-on"><span>Went on from its notes here</span></div>
        {#if entry.startCut}
          <p class="intro" data-testid="linked-start-cut">Earlier messages are unavailable.</p>
        {/if}
      {:else if breaks.has(entry.key)}
        {const when = $derived(writtenAt(entry))}
        <div class="divider quiet" data-testid="time-divider">
          <time class="num" datetime={when === null ? undefined : new Date(when).toISOString()} title={when === null ? undefined : exactTime(when)}>{breaks.get(entry.key)}</time>
        </div>
      {/if}
      {#if entry.kind === "result"}
        {@render entry.render(entry.id)}
      {:else if entry.kind === "user"}
        {const said = $derived(message(entry.message))}
        {#if said !== null}
          {@render userMessage(said)}
        {/if}
      {:else if entry.kind === "agent" && visible(entry)}
        {const turn = $derived(conversation.turns[entry.turn])}
        {const live = $derived(entry.key === liveKey)}
        {const doing = $derived(live ? nowDoing(conversation, entry.parts) : null)}
        {const as = $derived(workedAs.get(entry.turn))}
        {const review = $derived(lastOfTurn.has(entry.key) ? reviewOf.get(entry.turn) : undefined)}
        <article class="msg agent" data-testid="agent-run" data-turn={entry.turn} data-copy-host="message">
          <header class="who" title={entry.at === null ? undefined : exactTime(entry.at)}>
            {#if entry.at !== null}<time class="said-at" datetime={new Date(entry.at).toISOString()}>{exactTime(entry.at)}</time>{/if}<i class="mark"></i>{#if as !== undefined}<b data-testid="agent-run-as"><Plain text={as} /></b><span
                ><Plain text={speaker(conversation, models ? (turn?.model ?? null) : null, agent)} /></span
              >{:else}<b><Plain text={speaker(conversation, models ? (turn?.model ?? null) : null, agent)} /></b>{/if}
            {#if entry.parts.some((part) => part.kind === "text" && part.text.trim() !== "")}
              <Copy label="Copy as Markdown" text={() => replyMarkdown(entry.parts)} host="message" place="end" testid="copy-reply" />
            {/if}
          </header>
          <Parts row={entry.key} results={placed.within.get(entry.key)} parts={entry.parts} {root} onrun={onRun} {offered} review={reviewOf.has(entry.turn)} over={!live} />
          {#if lastOfTurn.has(entry.key)}{@render chatCards?.(entry.turn)}{/if}
          {#if Started !== null}<Started ids={startedIds(entry.parts)} />{/if}
          {#if goalChecks.has(entry.key)}{@render goalChecksLine(goalChecks.get(entry.key)!)}{/if}
          {#if live && doing !== null}
            <p class="now" data-testid="now"><span class="caret"></span><Plain text={doing} /></p>
          {/if}
          {#if review !== undefined && review.review !== null}
            <ReviewCard
              target={review.target}
              review={review.review}
              at={review.reviewedAt}
              onfix={reviews === undefined ? undefined : () => reviews.fix(review.target)}
              onchanges={reviews?.changes(review.asked, review.target) ?? undefined}
            />
          {/if}
          {#if review !== undefined && turn?.outcome === "interrupted"}
            <!-- A stopped review says so under the run, on a line of its own. -->
          {:else if lastOfTurn.has(entry.key) && turn?.outcome === "interrupted"}
            <p class="outcome" data-testid="turn-outcome">Interrupted</p>
          {:else if lastOfTurn.has(entry.key) && turn?.outcome === "failed" && turn.limit !== null}
            <p class="outcome" data-testid="turn-outcome">Stopped at the usage limit</p>
          {:else if lastOfTurn.has(entry.key) && turn?.outcome === "failed"}
            <p class="outcome bad" data-testid="turn-outcome">
              <Plain text={turnFailure(entry.parts, turn.error)} />
            </p>
          {/if}
        </article>
        {#if review !== undefined && stopped(review)}{@render reviewStopped(review)}{/if}
      {:else if entry.kind === "review"}
        <div class="divider goal review" title="Review started: {entry.target}" data-testid="review-started">
          <Icon name="review" size={13} /><span><b>Review started</b>{#if entry.target !== ""}{" · "}<Plain
                text={entry.target}
              />{/if}</span><time class="num tm" datetime={new Date(entry.at).toISOString()}>{clock(entry.at)}</time>
        </div>
        {#if stoppedUnderStart(entry)}{@render reviewStopped(entry)}{/if}
      {:else if entry.kind === "command"}
        {const command = $derived(conversation.commands[entry.command])}
        {#if command !== undefined}
          {@render commandEntry(command)}
        {/if}
      {:else if entry.kind === "note" && entry.key !== endedWith}
        {#if reviewerNotice && entry.reviewerOutage}
          {const notice = $derived(reviewerNotice)}
          {const outage = $derived(entry.reviewerOutage)}
          {#if !notice.dismissed(outage)}
            <div class="fallback" data-testid="reviewer-notice" data-find={entry.key}>
              <span role="status"><strong>Auto is asking you</strong><br />
                No reviewer is available on {notice.machine}. Chord will ask about unfamiliar commands.</span>
              <button class="link" data-thread-item onclick={notice.settings}
                data-testid="review-settings">Review settings</button>
              <button class="act" data-thread-item aria-label="Dismiss notice" onclick={() => notice.dismiss(outage)}
                data-testid="review-dismiss">×</button>
            </div>
          {/if}
        {:else}
        {const signIn = $derived(entry.signIn ?? null)}
        <p class="note {entry.tone}" data-testid="note" data-find={entry.key} data-sign-in={signIn?.state}>
          {#if signIn?.state === "signingIn"}<span class="spin" aria-hidden="true"></span>{:else}<Icon
              name={entry.tone === "info" ? "info" : "warn"}
              size={13}
            />{/if}<span><Plain text={entry.text} />{#if signIn !== null && onSignIn === null && signIn.state !== "done" && signIn.state !== "signingIn"}{" "}{#if signIn.login !== null}Run <code class="login">{signIn.login}</code> in a terminal
              on the machine {agent} runs on.{:else}Sign in to it from a terminal on the machine {agent} runs
              on.{/if}{/if}</span
          >
          {#if signIn !== null && onSignIn !== null && (signIn.state === "needed" || signIn.state === "failed")}
            <button
              class="act"
              tabindex="-1"
              data-thread-item
              onclick={() => onSignIn?.(signIn.server)}
              data-testid="sign-in">{signIn.state === "failed" ? "Try again" : "Sign in"}</button
            >
          {/if}
        </p>
        {/if}
      {:else if entry.kind === "rewound"}
        {const place = $derived(elsewhere(entry.by))}
        <div class="divider" data-testid="rewound">
          <span
            >Rewound here{#if place !== null}&nbsp;from <Plain text={place} />{/if}, <time class="num">{clock(entry.at)}</time></span
          >
          {#if entry.undo && onUndo !== undefined}
            <button class="link undo" tabindex="-1" data-thread-item onclick={onUndo} data-testid="rewound-undo">Undo</button>
          {/if}
        </div>
      {:else if entry.kind === "reread"}
        <div class="divider" data-testid="read-again">
          <span>{entry.text}</span>
        </div>
      {:else if entry.kind === "team"}
        <div class="divider" data-testid="team-line">
          <span><Plain text={entry.text} />, <time class="num">{dayName(entry.at)} {clock(entry.at)}</time></span>
        </div>
      {:else if entry.kind === "forgot"}
        <p class="forgot" data-testid="secret-forgotten">
          <Icon name="lock" size={12} /><span
            >You forgot <span class="secret-name">{entry.name}</span> at <time class="num" datetime={new Date(entry.at).toISOString()}
              >{clock(entry.at)}</time
            >. <Plain text={entry.agent} /> would have to ask for it again.</span
          >
        </p>
      {:else if entry.kind === "compaction"}
        <div class="divider" data-testid="compaction">
          <span>
            {#if !entry.done}
              Compacting the conversation…
            {:else if entry.failed}
              Not compacted{#if entry.error !== null}: <Plain text={entry.error} />{/if}
            {:else}
              Conversation compacted{entry.reason === "full" ? ", the context was full" : ""}{#if entry.tokensBefore !== null && entry.tokensAfter !== null}<span class="num"> · {tokens(entry.tokensBefore)} → {tokens(entry.tokensAfter)} tokens</span>{/if}
            {/if}
          </span>
        </div>
      {/if}
      {#each goalAfter.after.get(entry.key) ?? [] as line (line.id)}{@render goalLine(line)}{/each}
      {#each forkAfter.after.get(entry.key) ?? [] as line (line.id)}{@render forkLine(line)}{/each}
      {#if conversation.began !== null && entry.key === conversation.began.after}
        {@render runBegan()}
      {/if}
      </div>
    {/each}
    </div>
    {/if}
    {@render recoveredApps?.()}
    {#each goalAfter.last as line (line.id)}<div class="row">{@render goalLine(line)}</div>{/each}
    {#each forkAfter.last as line (line.id)}<div class="row">{@render forkLine(line)}</div>{/each}

    {#each conversation.below as item (item.kind === "message" ? item.message.id : item.command.id)}
      {#if item.kind === "message"}
        {#if item.message.state !== "failed" || !failures?.has(item.message.id)}
          {@render userMessage(item.message)}
        {/if}
      {:else}
        {@render commandEntry(item.command)}
      {/if}
    {/each}
  </div>
</div>

<p class="told" aria-live="polite" data-testid="thread-said">{said}</p>

{#if behind}
  <button class="latest" tabindex="0" onclick={toFoot} data-testid="jump-latest">
    <Icon name="down" size={12} />Latest
  </button>
{/if}
</div>

<!-- A review the user stopped, in the warm tone, when its turn ended. -->
{#snippet reviewStopped(review: ReviewEntry)}
  {const at = $derived(conversation.turns[review.turn]?.endedAt ?? null)}
  <div class="divider goal w review-stopped" data-testid="review-stopped">
    <Icon name="review-stop" size={13} /><span><b>Review stopped</b></span>{#if at !== null}<time
        class="num tm"
        datetime={new Date(at).toISOString()}>{clock(at)}</time
      >{/if}
  </div>
{/snippet}

{#snippet goalLine(line: GoalLine)}
  {const tone = $derived(line.line === "met" ? "ok" : line.line === "stuck" || line.line === "stopped" || line.line === "budgetSpent" ? "w" : "")}
  <div class="divider goal {tone}" data-testid="goal-thread-line" data-line={line.line}>
    <Icon
      name={tone === "ok" ? "goal-met" : tone === "w" ? "goal-warn" : line.line === "paused" ? "goal-pause" : "target"}
      size={13}
    /><span><b>{lineSaid(line.line)}</b>{#if line.detail !== null}{` · ${line.detail}`}{/if}</span><time
      class="num tm"
      datetime={new Date(line.at).toISOString()}>{clock(line.at)}</time
    >
  </div>
{/snippet}

{#snippet forkLine(line: ForkLine)}
  <div class="divider" data-testid="fork-line">
    <span><Plain text={line.text} /></span>
    {#if line.go !== null}
      {const go = $derived(line.go)}
      <button class="link go" tabindex="-1" data-thread-item onclick={go.to} data-testid="fork-line-go">{go.label}</button>
    {/if}
  </div>
{/snippet}

{#snippet goalChecksLine(group: GoalChecks)}
  {const said = $derived(checksSaid(group))}
  {const open = $derived(checksOpen.has(group.id))}
  <div class={["chk", { open }]} data-testid="goal-checks">
    <button class="line" tabindex="-1" data-thread-item onclick={() => toggleChecks(group.id)} aria-expanded={open} data-testid="goal-checks-line">
      <span class="chev"><Icon name="chev" size={12} /></span><span
        >{said.count}<span class="sep">{" · "}</span><span class={{ ok: group.met }}>{said.verdict}</span>{#if said.then !== null}<span
            class="sep">{" · "}</span
          >{said.then}{/if}</span
      >
    </button>
    {#if open}
      <ol data-testid="goal-checks-list">
        {#each group.checks as check, at (at)}
          <li><time class="num tm" datetime={new Date(check.at).toISOString()}>{clock(check.at)}</time>{#if check.reason === null}<span class="ok">Met</span>{:else}<q><Plain text={check.reason} /></q>{/if}</li>
          {#if check.sent !== null}
            {const line = $derived(sentFolded(check.sent))}
            {const whole = $derived(sentOpen.has(`${group.id}:${at}`))}
            <li data-testid="goal-check-sent">
              <span></span><span class="sent"
                >Chord sent{#if !whole}: <q><Plain text={line.folded} /></q>{/if}{#if line.more}<button
                    class="link"
                    tabindex="-1"
                    data-thread-item
                    onclick={() => toggleSent(`${group.id}:${at}`)}
                    aria-expanded={whole}
                    data-testid="goal-check-sent-more">{whole ? "Less" : "More"}</button
                  >{/if}{#if whole}<span class="whole" data-testid="goal-check-sent-whole"
                    ><Sent text={check.sent.trim()} mentions={[]} find="" /></span
                  >{/if}</span
              >
            </li>
          {/if}
        {/each}
      </ol>
    {/if}
  </div>
{/snippet}

{#snippet runBegan()}
  {#if arrived !== null}
    <div class="divider moved" data-testid="moved-here">
      <span
        >{arrived.to ? "Moved to" : "Moved here from"} {arrived.machine}{arrived.queued ? " with its queued messages" : ""} ·
        <time class="num">{clock(arrived.at)}</time>{#if arrived.switchFromNotes !== undefined}
          · {arrived.switchFromNotes ? "Goes on from notes" : "Whole conversation resumed"}{/if}{#if arrived.earlier === "command"}
          · Command history stayed behind{/if}{#if arrived.earlier === "missing"}
          · Latest conversation missing, earlier one moved{/if}{#if arrived.notesMissing}
          · {arrived.notesTooLarge ? "Notes didn’t fit" : "Notes couldn’t be moved"}{/if}</span
      ><InfoTip text={arrived.tip} label="About where its work is" size={13} testid="moved-here-info" />
      {#if arrived.onUndo !== null}
        <button class="link undo" onclick={arrived.onUndo} data-testid="moved-here-undo">Undo</button>
      {/if}
    </div>
  {:else if !copy && conversation.began !== null}
    <div class="divider" data-testid="run-began">
      <span
        >{conversation.afterLimit !== null
          ? "Went on by itself here after the usage limit reset"
          : conversation.wentOn
            ? "Went on from its notes here"
            : `Resumed ${machine === null ? "here" : `on ${machine}`}`},
        <time class="num">{beganAt}</time></span
      >
    </div>
  {/if}
{/snippet}

<!-- A message to the agent: the user's, another session's under its name,
     or the workbench's own, sent to a session that was idle, which says
     what the sessions it started did, each by the name its row has. -->
{#snippet drops(id: string)}
  {const line = $derived(waiting?.drops?.(id) ?? null)}
  {#if line !== null}<p class="state drops" data-testid="message-drops">{line}</p>{/if}
{/snippet}

{#snippet userMessage(said: Message)}
  {const from = $derived(sender?.(said) ?? null)}
  {const at = $derived(said.at ?? timeOf(said.id))}
  {const words = $derived(from?.workbench
    ? {
        text: wakeShown(spoken(said.text).text, sessionName) ?? spoken(said.text).text,
        instructions: null,
        reports: null,
        filesBack: null,
        briefing: spoken(said.text).briefing,
        carried: spoken(said.text).carried,
      }
    : from?.plugin
      ? pluginWords(said.text)
      : spoken(said.text, from === null))}
  {const putBack = $derived(from?.workbench ? undefined : onPutBack)}
  {const place = $derived(from === null ? elsewhere(said.by) : null)}
  {const images = $derived(ownImages(said.text, said.images))}
  {const written = $derived(from === null ? writtenShown(said, at, "written" in words ? words.written : undefined) : null)}
  {const failure = $derived((said.state === "dropped" || said.state === "failed") && failures?.get(said.id))}
  {const stands = $derived(waiting?.standing?.(said.id) ?? null)}
  <article
    class={["msg you", {
      from: from !== null,
      asked: from?.asked === true,
      waiting: !said.placed,
      dropped: !failure && (said.state === "dropped" || said.state === "failed"),
    }]}
    data-testid="user-message"
    data-message={said.id}
    data-state={said.state}
    data-from={from?.workbench ? "workbench" : from?.plugin ? "plugin" : from?.id}
    data-copy-host="message"
  >
    {#if words.text.trim() !== "" || images.length > 0 || failure}
    <header class="who" title={at === null ? undefined : exactTime(at)}>
      {#if at !== null}<time class="said-at" datetime={new Date(at).toISOString()}>{exactTime(at)}</time>{/if}
      {#if from === null}
        {#if words.text !== ""}
          <Copy label="Copy" name="Copy the message" text={() => unsent(words.text, mentionsOf(said.id)).draft} host="message" testid="copy-message" />
        {/if}
        {#if said.placed && onForkHere?.(said) === true}
          <button
            class="goback fork"
            tabindex="-1"
            data-thread-item
            onclick={() => onFork?.(said)}
            aria-label="Fork from before “{shortly(words.text)}”"
            data-testid="fork-here">Fork from here</button
          >
        {/if}
        {#if said.placed && onGoBack !== null && conversation.runsNow(said)}
          <button
            class="goback"
            tabindex="-1"
            data-thread-item
            onclick={() => onGoBack?.(said)}
            aria-label="Go back to before “{shortly(words.text)}”"
            data-testid="go-back-here">Go back to here</button
          >
        {/if}
        {#if written !== null}
          {const day = $derived(dayName(written))}
          <span class="when" data-testid="written-at">Written {day === "today" ? "" : day + " "}{clock(written)}</span>
        {/if}
        <b>You</b>
        {#if place !== null}<span class="place" data-testid="message-place">from <Plain text={place} /></span>{/if}
      {:else if from.asked}
        <i class="mark asker"></i><span class="sender" data-testid="message-sender"><Plain text={from.name} /></span><span>asked</span>
      {:else}
        <span>From</span><span class="sender" data-testid="message-sender"><Plain text={from.name} /></span>
        {#if from.key !== null && host.goTo !== null}<button class="link go" tabindex="-1" data-thread-item onclick={() => goToSender(from)} data-testid="message-sender-go"
            >Go to it</button
          >{/if}
      {/if}
      {#if from !== null && words.text !== ""}
        <Copy label="Copy" name="Copy the message" text={() => unsent(words.text, mentionsOf(said.id)).draft} host="message" place="end" testid="copy-message" />
      {/if}
    </header>
    <div class="bubble">
      {#if failure && !images.length && !words.text.trim()}<span>Image unavailable</span>{/if}
      {#if images.length > 0}<SentImages {images} onOpen={from === null ? onImage : undefined} />{/if}
      {#if words.text !== "" && from === null}<Sent text={words.text} mentions={mentionsOf(said.id)} find={said.id} {opener} />{:else if words.text !== ""}<p data-find={said.id}
          >{#each sentParts(words.text, mentionsOf(said.id)) as part, at (at)}{#if part.path === undefined}<Plain text={part.text} />{:else}{const open = $derived(opener?.(part.path) ?? null)}{#if open === null}<span class="mention" data-testid="message-mention"
                  ><Plain text={part.text} /></span
                >{:else}<button
                  class="mention link-file"
                  tabindex="-1"
                  data-thread-item
                  title="Open {part.path}"
                  onclick={open}
                  data-testid="message-mention"><Plain text={part.text} /></button
                >{/if}{/if}{/each}</p
        >{/if}
    </div>
    {/if}
    {#if words.agent !== undefined}
      {const shown = $derived(`${said.id}:agent`)}
      {const settings = $derived(agentSettings?.(words.agent.title) ?? "")}
      <button
        class="link instructions fold"
        tabindex="-1"
        data-thread-item
        onclick={() => (unfolded[shown] = !unfolded[shown])}
        aria-expanded={unfolded[shown] === true}
        data-testid="workbench-agent"
        ><span class={["chev", { open: unfolded[shown] }]}><Icon name="chev" size={12} /></span>As{" "}<b
          ><Plain text={words.agent.title} /></b
        >{#if settings !== ""}<span data-testid="workbench-agent-settings">{" · "}<Plain text={settings} /></span>{/if}</button
      >
      {#if unfolded[shown]}<p class="state briefing described" data-testid="workbench-agent-text"
          ><Plain text={words.agent.text} /></p
        >{/if}
    {/if}
    {#if "readsOnly" in words && words.readsOnly !== undefined}
      <p class="state turned" data-testid="workbench-reads-only"
        ><Icon name={words.readsOnly.on ? "lock" : "edit"} size={11} /><span
          >{words.readsOnly.on ? "Reads only from here" : "Changes files from here"}{#if words.readsOnly.by === "user"}{" · Approvals come to you"}{:else if words.readsOnly.by !== null}{" · Commands go by "}<Plain
              text={words.readsOnly.by.mode}
            />{/if}</span
        ></p
      >
    {/if}
    {#if "continued" in words && words.continued !== undefined}
      <p class="state continued" data-testid="workbench-continued">
        Told <Plain text={agent} /><InfoTip text={words.continued} label="What {agent} was told" size={13} testid="workbench-continued-info" />
      </p>
    {/if}
    {#if words.filesBack !== null}
      {const shown = $derived(`${said.id}:files`)}
      <button
        class="link instructions"
        tabindex="-1"
        data-thread-item
        onclick={() => (unfolded[shown] = !unfolded[shown])}
        aria-expanded={unfolded[shown] === true}
        data-testid="workbench-files">Files put back, from Chord</button
      >
      {#if unfolded[shown]}<p class="state reports" data-testid="workbench-files-text"
          ><Plain text={words.filesBack} /></p
        >{/if}
    {/if}
    {#if words.briefing !== undefined}
      {const shown = $derived(`${said.id}:briefing`)}
      <button
        class="link instructions"
        tabindex="-1"
        data-thread-item
        onclick={() => (unfolded[shown] = !unfolded[shown])}
        aria-expanded={unfolded[shown] === true}
        data-testid="workbench-briefing">Briefing</button
      >
      {#if unfolded[shown]}<p class="state briefing" data-testid="workbench-briefing-text"
          ><Plain text={words.briefing} /></p
        >{/if}
    {/if}
    {#if words.carried !== undefined}
      <p class="state" data-testid="workbench-carried">
        {words.carried.messages === 1
          ? "Your message the usage limit left unanswered went with it"
          : `Your ${words.carried.messages} messages the usage limit left unanswered went with it`}
      </p>
    {/if}
    {#if leftOutOf(said.id) !== null}
      {const lost = $derived(leftOutOf(said.id) ?? 0)}
      <p class="state" data-testid="workbench-uncarried">
        {lost === 1
          ? "1 earlier message the usage limit left unanswered could not go with it, since Chord could not tell it was yours: send it again"
          : `${lost} earlier messages the usage limit left unanswered could not go with it, since Chord could not tell they were yours: send them again`}
      </p>
    {/if}
    {#if words.reports !== null}
      {const shown = $derived(`${said.id}:reports`)}
      <button
        class="link instructions"
        tabindex="-1"
        data-thread-item
        onclick={() => (unfolded[shown] = !unfolded[shown])}
        aria-expanded={unfolded[shown] === true}
        data-testid="workbench-reports">Reports from Chord</button
      >
      {#if unfolded[shown]}<p class="state reports" data-testid="workbench-reports-text"
          >{reportsShown(words.reports, sessionName)}</p
        >{/if}
    {/if}
    {#if words.instructions !== null}
      <button
        class="link instructions"
        tabindex="-1"
        data-thread-item
        onclick={() => (unfolded[said.id] = !unfolded[said.id])}
        aria-expanded={unfolded[said.id] === true}
        data-testid="workbench-instructions">Instructions from Chord</button
      >
      {#if unfolded[said.id]}<p class="state" data-testid="workbench-instructions-text">{words.instructions}</p>{/if}
    {/if}
    {#if waiting && stands !== null && (!said.placed || stands.read)}
      {const send = $derived(stands.send && said.id === lastQueued && waiting.canSend)}
      <p class="state stands" data-testid="message-standing">
        <span class="say"><Icon name={stands.icon} size={14} /><span class="words">{stands.text}</span></span>{#if send || stands.take}<span class="acts"
            >{#if send}<button
                class="link"
                tabindex="-1"
                data-thread-item
                onclick={waiting.sendNow}
                title={waiting.title}
                aria-label="Send the waiting messages now"
                data-testid="send-now">Send now</button
              >{/if}{#if stands.take}<button
                class="link"
                tabindex="-1"
                data-thread-item
                onclick={() => waiting.takeBack(said)}
                title={waiting.takeTitle}
                aria-label="Take back “{shortly(words.text)}”"
                data-testid="take-back">Take back</button
              >{/if}</span
          >{/if}
      </p>
      {@render drops(said.id)}
    {:else if said.state === "queued"}
      {const last = $derived(waiting !== undefined && said.id === lastQueued)}
      {const send = $derived(waiting !== undefined && last && waiting.canSend)}
      {const take = $derived(waiting !== undefined && (from === null || from.plugin === true) && place === null && waiting.canTake)}
      {const remove = $derived(waiting?.remove?.(said.id))}
      <p class="state" data-testid="message-waiting">
        {waiting?.lineFor?.(said.id) ?? (said.waits && waitsLine(said.waits)) ?? waiting?.line ?? "Waiting for the agent to finish what it is doing"}{#if waiting !== undefined && (send || take)}<span
            class="acts"
            >{#if send}<button
                class="link"
                tabindex="-1"
                data-thread-item
                onclick={waiting.sendNow}
                title={waiting.title}
                aria-label="Send the waiting messages now"
                data-testid="send-now">Send now</button
              >{/if}{#if take}<button
                class="link"
                tabindex="-1"
                data-thread-item
                onclick={() => waiting.takeBack(said)}
                title={from !== null
                  ? "Takes it back: the agent is not given it"
                  : said.id === newestOwn && waiting.takeChord !== ""
                    ? `${waiting.takeTitle} (${waiting.takeChord})`
                    : waiting.takeTitle}
                aria-label="Take back “{shortly(words.text)}”"
                data-testid="take-back">Take back</button
              >{/if}{#if remove}<button class="link" data-thread-item onclick={remove} data-testid="remove-message">Remove</button>{/if}</span
          >{/if}
      </p>
      {@render drops(said.id)}
    {:else if said.state === "sending"}
      <p class="state">Sending</p>
    {:else if failure}
      <p class="state bad" data-testid="message-failure">
        {failure.reason}
        <span class="acts">
          <button class="link" data-thread-item onclick={failure.retry} data-testid="retry-message">{failure.again ?? "Try again"}</button>
          {#if failure.remove}<button class="link" data-thread-item onclick={failure.remove} data-testid="remove-message">Remove</button>{/if}
        </span>
      </p>
    {:else if said.state === "dropped"}
      <p class="state bad">
        {#if said.error === "Not confirmed by the agent. It may still arrive."}
          <Plain text={said.error} />
        {:else}
          Not answered{#if said.error}: <Plain text={said.error} />{/if}
        {/if}
        {#if putBack}
          <button class="link" tabindex="-1" data-thread-item onclick={() => putBack(said)} data-testid="put-back">Put back in the composer</button>
        {/if}
      </p>
    {:else if said.state === "failed"}
      <p class="state bad">
        Not sent{#if said.error}: <Plain text={said.error} />{/if}
        {#if putBack}
          <button class="link" tabindex="-1" data-thread-item onclick={() => putBack(said)} data-testid="put-back">Put back in the composer</button>
        {/if}
      </p>
    {/if}
  </article>
{/snippet}

<!-- A command of the user's: the line typed with its `!`, in the shell's
     type, and under it on the same side what it printed. Past a dozen
     lines the output shows its last ones, faded in from the top, and opens
     whole in place, as tall as a step's output, to scroll. -->
{#snippet commandEntry(command: Command)}
  {const lines = $derived(lineCount(command.output))}
  {const long = $derived(lines > TAIL)}
  {const all = $derived(long && unfolded[`${command.id}:all`] === true)}
  {const ended = $derived(commandEnd(command))}
  <article
    class={["msg you sh", { waiting: command.state === "queued", dropped: command.state === "unsent" }]}
    data-testid="command"
    data-state={command.state}
    data-copy-host="message"
  >
    <header class="who" title={command.at === null ? undefined : exactTime(command.at)}>
      <Copy label="Copy" name="Copy the command" text={() => `!${command.text}`} host="message" testid="copy-command" />
      {#if command.at !== null}<time class="said-at" datetime={new Date(command.at).toISOString()}>{exactTime(command.at)}</time>{/if}
      <b>You</b>
    </header>
    <div class="bubble">
      <p data-find={command.id} data-testid="command-line"><span class="bang">!</span><Plain text={command.text} /></p>
    </div>
    {#if command.output !== ""}
      <div class="copyable" data-copy-host="output">
        <pre class={["out", { tail: long && !all, all }]} data-find="{command.id}:output" data-testid="command-output"><Plain
            text={command.output}
          /></pre>
        <Copy label="Copy output" text={() => command.output} host="output" place="corner" testid="copy-command-output" />
      </div>
    {/if}
    {#if command.truncated}
      <p class="state" data-find-skip data-testid="command-cut">The output was cut short; this is all of it that was kept.</p>
    {:else if command.gap}
      <p class="state" data-find-skip>Some of the output did not reach the window; all of it shows once the command ends.</p>
    {/if}
    {const own = $derived(says?.(command) ?? null)}
    {#if own !== null}
      <p class="state" data-testid="command-state" role="status">
        {#if own.dot}<i class="dot"></i>{/if}<span class={{ bad: own.bad }}>{own.text}</span>{#if own.acts?.length}<span class="acts"
            >{#each own.acts as act (act.testid)}<button class="link" tabindex="-1" data-thread-item onclick={act.run} aria-label={act.name} data-testid={act.testid}>{act.label}</button>{/each}</span
          >{/if}
        {#if own.more}<br />{own.more}{/if}
      </p>
    {:else if command.state === "running"}
      <p class="state" data-testid="command-state">
        <i class="dot"></i>Running{#if commands !== undefined}<span class="acts"
            ><button
              class="link"
              tabindex="-1"
              data-thread-item
              onclick={() => commands.stop(command)}
              aria-label="Stop {command.text}"
              data-testid="stop-command">Stop</button
            ></span
          >{/if}
      </p>
    {:else if command.state === "queued"}
      <p class="state" data-testid="command-state">
        Waiting for the agent to finish what it is doing{#if commands !== undefined}<span class="acts"
            ><button
              class="link"
              tabindex="-1"
              data-thread-item
              onclick={() => commands.takeBack(command)}
              title="Take it back into the composer"
              aria-label="Take back {command.text}"
              data-testid="take-back-command">Take back</button
            ></span
          >{/if}
      </p>
    {:else if command.state === "unsent"}
      <p class="state bad" data-testid="command-state">
        Not run{#if command.error}: <Plain text={command.error} />{/if}
        {#if commands !== undefined}
          <button class="link" tabindex="-1" data-thread-item onclick={() => commands.putBack(command)} data-testid="put-back-command"
            >Put back in the composer</button
          >
        {/if}
      </p>
    {:else if ended !== null || long}
      <p class="state" data-testid="command-state">
        {#if ended !== null}<span class={{ bad: ended.bad }} data-testid="command-end"><Plain text={ended.text} /></span>{/if}{#if ended !== null && long}<span
            class="sep">·</span
          >{/if}{#if long}{lines.toLocaleString("en")} lines<span class="acts"
            ><button
              class="link"
              tabindex="-1"
              data-thread-item
              onclick={() => (unfolded[`${command.id}:all`] = !all)}
              aria-expanded={all}
              data-testid="command-all">{all ? "Show less" : "Show all"}</button
            ></span
          >{/if}
      </p>
    {/if}
  </article>
{/snippet}

<style>
  .frame {
    position: relative;
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  /* What is placed inside it, such as the words a Copy button says to a
     screen reader, scrolls with it and adds nothing to the pane's own
     size. Its room at the sides, less in a narrow pane, comes with the
     pane's width in the same layout, so a change of width moves the rows
     once. The room above and below is the same in a pane of any width, so a
     change of width alone moves nothing up or down. */
  .thread {
    /* The thread's rhythm: the room between two messages, which is also
       the room under the last before the dock or the composer. */
    --thread-gap: 22px;
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: hidden auto;
    padding: calc(var(--thread-gap) + var(--room, 0px))
      max(14px, min(var(--conv-gutter), var(--conv-wide))) var(--thread-gap);
  }

  /* A long thread keeps the reader's place itself, the same in every
     engine, as rows are drawn and left out around the view. */
  .thread.windowed,
  .thread.windowed :global(*) {
    overflow-anchor: none;
  }

  /* Heard, not seen. */
  .told {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: -1px;
    padding: 0;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: pre-wrap;
  }

  /* A thread that has earlier messages coming or read sits at the pane's
     foot while it is shorter than the pane, so what is read and laid above
     moves nothing under it. */
  .thread.foot {
    display: flex;
    flex-direction: column;
  }

  .col {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--thread-gap);
    font-size: var(--conv-size);
    line-height: 1.58;
    color: var(--ink);
  }

  .thread.foot .col {
    width: 100%;
    margin-top: auto;
  }

  .row[hidden] { display: none; }

  .rows,
  .row {
    display: flex;
    flex-direction: column;
    gap: var(--thread-gap);
    min-width: 0;
  }

  .intro {
    margin: 0;
    font-size: var(--conv-small);
    color: var(--ink-2);
    text-align: center;
  }

  .can {
    display: block;
    margin-top: 4px;
    color: var(--ink-3);
  }

  .msg {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }

  .who {
    display: flex;
    align-items: center;
    gap: 7px;
    font-family: var(--chrome);
    font-size: var(--conv-meta);
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
    color: var(--ink-2);
  }

  .who .when {
    color: var(--quiet-ink, color-mix(in srgb, var(--ink-2) 60%, var(--ink-3)));
    font-variant-numeric: tabular-nums;
    text-transform: none;
  }

  .who b {
    font-weight: 600;
    color: var(--ink);
  }

  .num {
    font-variant-numeric: tabular-nums;
  }

  .mark {
    width: 9px;
    height: 9px;
    border-radius: min(3px, var(--radius));
    background: var(--accent);
  }

  .you {
    align-items: flex-end;
  }

  /* A message of the user's own takes more of a narrow row, one 492px
     wide or narrower, as every row in a pane of 520px or less is. The row
     decides, in the same layout as the pane's width. */
  .bubble {
    max-width: max(min(82%, var(--conv-measure)), min(92%, calc((492.5px - 100%) * 1000)));
    padding: 9px 13px;
    border-radius: calc(var(--radius) * 2) calc(var(--radius) * 2) var(--radius-sm)
      calc(var(--radius) * 2);
    background: var(--accent-soft);
    color: var(--ink);
    user-select: text;
    -webkit-user-select: text;
  }

  .bubble p {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  /* A file the message mentions, in the accent; one the viewer shows
     opens there. */
  .mention {
    color: var(--accent);
  }

  .link-file {
    display: inline;
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    text-align: inherit;
    white-space: inherit;
    overflow-wrap: inherit;
    cursor: pointer;
  }

  .link-file:hover {
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  /* What the workbench or another session sent stands on the left, with
     everything not the user's: no bubble, in the quieter ink of the
     thread's own notes, lined up with the agent's text, so it reads as a
     notice from the app rather than as the user's words or the agent's. */
  .you.from {
    align-items: stretch;
    padding-left: 18px;
  }

  .you.from .bubble {
    max-width: var(--conv-measure);
    padding: 0;
    border-radius: 0;
    background: none;
    color: var(--ink-2);
  }

  /* What a subagent was asked by the session that started it: under that
     session's name, in a quiet box across the row. */
  .you.from.asked {
    padding-left: 0;
  }

  .you.from.asked .bubble {
    padding: 8px 12px;
    border-radius: var(--radius);
    background: var(--surface-2);
    color: var(--ink);
    font-size: var(--conv-small);
    line-height: 1.5;
  }

  .mark.asker {
    flex: none;
    background: var(--ink-3);
  }

  .you.from.waiting .bubble {
    box-shadow: none;
  }

  .you.from .state {
    text-align: left;
  }

  .you.from .link.instructions {
    align-self: flex-start;
  }

  /* A long sender's name gives way on one line, and the way to it and the
     time keep theirs whole. */
  .who .sender {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-weight: 600;
    color: var(--ink);
    text-transform: none;
    letter-spacing: normal;
  }

  .who .go {
    margin-left: 0;
  }

  .who .go,
  .who > span:first-child {
    flex: none;
    white-space: nowrap;
  }

  .link.instructions {
    margin: -2px 0 0;
    font-size: var(--conv-fine);
    color: var(--ink-2);
  }

  .link.instructions:hover {
    color: var(--ink);
  }

  .state.reports {
    white-space: pre-line;
  }

  .state.continued :global(button) {
    margin-left: 5px;
    vertical-align: middle;
  }

  /* An agent's fold: a chevron that turns as it opens, the agent's title
     in the ink, and what it sets the session to. */
  .link.fold {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }

  .fold .chev {
    display: inline-flex;
    color: var(--ink-3);
  }

  .fold .chev.open {
    transform: rotate(90deg);
  }

  .fold b {
    font-weight: 500;
    color: var(--ink);
  }

  /* The agent's description, set in from the thread under its fold. */
  .state.described {
    margin-left: 6px;
    padding-left: 12px;
    border-left: 2px solid var(--rule);
  }

  /* A briefing runs to a few thousand words: read as a block from the
     left, across the thread's width. */
  .state.briefing {
    align-self: stretch;
    text-align: left;
    white-space: pre-line;
  }

  .you.waiting .bubble {
    background: none;
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .you.dropped .bubble {
    opacity: 0.65;
  }

  /* A command of the user's, in the shell's type, its `!` in the accent. */
  .sh .bubble {
    padding: 7px 12px;
    font: var(--conv-fine) / 1.5 var(--mono);
  }

  .bang {
    padding-right: 0.15em;
    color: var(--accent);
    font-weight: 600;
  }

  /* What a command printed, as a step's output is drawn, as wide as it
     needs up to the column. */
  .copyable {
    position: relative;
    min-width: 0;
    max-width: 100%;
  }

  .out {
    margin: 0;
    padding: 7px 10px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--clear-surface);
    font: var(--conv-fine) / 1.5 var(--mono);
    color: var(--ink-2);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    text-align: left;
    user-select: text;
    -webkit-user-select: text;
  }

  /* Long output shows its last lines, TAIL of them, faded in from the
     top; it stays on its last line as more comes. */
  .out.tail {
    display: flex;
    flex-direction: column-reverse;
    max-height: calc(12lh + 16px);
    overflow: hidden;
    mask-image: linear-gradient(transparent, #000 44px);
  }

  .out.all {
    max-height: 280px;
    overflow: auto;
  }

  .state .bad {
    color: var(--del);
  }

  .state .sep {
    margin: 0 6px;
  }

  .state .dot {
    display: inline-block;
    width: var(--dot);
    height: var(--dot);
    margin: -1px 6px 0 0;
    border-radius: 50%;
    background: var(--add);
    vertical-align: middle;
    animation: breathe 1.6s ease-in-out infinite;
  }

  .state {
    margin: -2px 0 0;
    font-size: var(--conv-fine);
    color: var(--ink-2);
    text-align: right;
  }

  /* One row: a long name of a computer ends in an ellipsis. Only text far
     larger than usual takes the actions to a row of their own. */
  .state.stands {
    align-self: stretch;
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
  }

  /* The next line of the row above it, with the thread's 8px between rows
     taken off. */
  .state.drops {
    align-self: stretch;
    margin-top: -8px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .stands .say {
    flex: 1 1 9em;
    min-width: 0;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 5px;
  }

  .stands .say :global(svg) {
    flex: none;
  }

  .stands .words {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .state.turned {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 5px;
    color: var(--ink-3);
  }

  .state.bad {
    color: var(--del);
  }

  .link {
    margin-left: 6px;
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    color: var(--accent);
    cursor: pointer;
  }

  /* The actions on a waiting line wrap as one, never apart. Each has room
     inside it for the focus ring, which is drawn inside it, as everywhere,
     so the ring keeps off its words and off the row above; the last one's
     words end where the line's own would. */
  .acts {
    display: inline-block;
    margin: 0 -4px 0 2px;
    white-space: nowrap;
  }

  .acts .link {
    margin-left: 0;
    padding: 0 4px;
    border-radius: var(--radius-sm);
  }

  .agent {
    padding-left: 16px;
    border-left: 2px solid var(--rule);
  }

  .now {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    font-size: var(--conv-small);
    color: var(--ink-2);
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .now.reading {
    justify-content: center;
  }

  .caret {
    flex: none;
    width: 7px;
    height: 14px;
    border-radius: 2px;
    background: var(--accent);
    animation: breathe 1.1s ease-in-out infinite;
  }

  .outcome {
    margin: 0;
    font-size: var(--conv-meta);
    color: var(--ink-2);
  }

  .outcome.bad {
    color: var(--del);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .note {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    margin: 0;
    font-size: var(--conv-meta);
    color: var(--ink-2);
    text-align: center;
  }

  .more-earlier { border: 0; background: none; padding: 4px; font: inherit; color: inherit; cursor: pointer; }
  .more-earlier:hover { color: var(--ink); text-decoration: underline; }

  .fallback {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    background: color-mix(in srgb, var(--ansi-yellow) 14%, var(--surface));
    color: color-mix(in srgb, var(--ansi-yellow) 50%, var(--ink));
    border-radius: var(--radius-sm);
    padding: 12px 14px;
    font-size: var(--conv-meta);
    line-height: 1.5;
  }
  .fallback .act {
    color: inherit;
    background: var(--surface);
    border: 1px solid var(--rule);
    border-radius: var(--radius-sm);
    width: 28px;
    height: 28px;
    cursor: pointer;
  }
  .fallback span { flex: 1 1 220px; overflow-wrap: anywhere; }
  .fallback .link { color: inherit; text-decoration: underline; }

  .note.warning {
    color: var(--ink-2);
  }

  /* The command that signs in again from a terminal, for a session that
     runs on another machine. */
  .note .login {
    font-family: var(--mono);
    color: var(--ink);
    user-select: all;
  }

  /* The way to sign in again, on the note that says it is needed. */
  .note .act {
    flex: none;
    height: calc(24px * max(1, var(--text-scale, 1)));
    margin-left: 2px;
    padding: 0 9px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: inherit;
    font-size: var(--conv-meta);
    font-weight: 500;
    color: var(--ink);
    cursor: pointer;
  }

  .note .act:hover {
    background: var(--surface-2);
  }

  .note .act:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  /* A turning ring while the browser has the sign-in. */
  .note .spin {
    flex: none;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    border: 1.5px solid var(--ink-3);
    border-top-color: transparent;
    animation: note-turn 0.9s linear infinite;
  }

  @keyframes note-turn {
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .note .spin {
      animation: none;
    }
  }

  .note.error {
    color: var(--del);
  }

  .divider {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: var(--conv-meta);
    color: var(--ink-2);
  }

  .divider::before,
  .divider::after {
    content: "";
    flex: 1;
    height: 1px;
    background: var(--rule);
  }

  /* The words of a move, what is said of it and the way back read as one. */
  .divider.moved > .undo {
    margin-left: -4px;
  }

  /* A time between entries after a quiet while: its words alone, with the
     rules a step fainter than a note's. */
  .divider.quiet {
    gap: 12px;
    margin-bottom: 6px;
    color: var(--ink-3);
  }

  .divider.quiet::before,
  .divider.quiet::after {
    background: color-mix(in srgb, var(--rule) 55%, transparent);
  }

  /* While the list over the composer marks a message, the thread shows
     what going back to before it does: a line over it, the message drawn
     as a draft, and everything after it faded. */
  .divider.here {
    margin-bottom: 8px;
    color: var(--accent);
  }

  .divider.here::before,
  .divider.here::after {
    background: color-mix(in srgb, var(--accent) 45%, transparent);
  }

  .row.back :global(.msg.you .bubble) {
    outline: 1px dashed color-mix(in srgb, var(--accent) 60%, transparent);
    outline-offset: 2px;
  }

  .row.leaves {
    opacity: 0.38;
    transition: opacity var(--motion-fast, 120ms) ease;
  }

  .row.back ~ .row.leaves {
    filter: saturate(0.6);
  }

  /* A change of the goal: the change in words, coloured where it is met or
     stopped short, and when. */
  /* A secret forgotten: a quiet line of its own, centred, with the lock. */
  .forgot {
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 6px;
    margin: 6px 0 2px;
    font-size: var(--conv-meta);
    color: var(--ink-3);
    text-align: center;
  }

  .forgot :global(svg) {
    flex: none;
  }

  .divider.goal :global(svg) {
    flex: none;
    color: var(--ink-3);
  }

  .divider.goal b {
    font-weight: 500;
    color: var(--ink);
  }

  .divider.goal .tm {
    color: var(--ink-3);
  }

  .divider.goal.ok :global(svg),
  .divider.goal.ok b {
    color: var(--add);
  }

  .divider.goal.w :global(svg),
  .divider.goal.w b {
    color: var(--dormant);
  }

  /* A review's start keeps to one line, a long target cut short, its
     time whole. */
  .divider.review span {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .divider.review .tm {
    flex: none;
    white-space: nowrap;
  }

  /* The goal's checks in a turn: one quiet line, opened on its checks. */
  .chk {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }

  .chk .line {
    display: inline-flex;
    align-items: center;
    align-self: flex-start;
    gap: 6px;
    max-width: 100%;
    padding: 2px 6px 2px 2px;
    margin-left: -2px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    font-size: var(--conv-small);
    color: var(--ink-2);
    text-align: left;
    cursor: pointer;
  }

  .chk .line:hover {
    background: var(--surface-2);
    color: var(--ink);
  }

  .chk .chev {
    flex: none;
    display: grid;
    color: var(--ink-3);
    transition: transform 0.15s;
  }

  .chk.open .chev {
    transform: rotate(90deg);
  }

  .chk .sep {
    color: var(--ink-3);
  }

  .chk .ok {
    color: var(--add);
  }

  .chk ol {
    list-style: none;
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 3px 10px;
    margin: 0 0 2px 8px;
    padding: 2px 0 2px 10px;
    border-left: 1px solid var(--rule);
    font-size: var(--conv-small);
    color: var(--ink-2);
  }

  .chk li {
    display: contents;
  }

  .chk li .tm {
    color: var(--ink-3);
    white-space: nowrap;
  }

  .chk li q {
    quotes: none;
    color: var(--ink);
  }

  .chk li .sent {
    color: var(--ink-3);
  }

  .chk li .sent q {
    color: var(--ink-2);
  }

  .chk li .sent .whole {
    display: block;
    margin-top: 3px;
    color: var(--ink-2);
  }

  .divider .undo {
    flex: none;
  }

  /* Go back to here: quiet, shown as Copy is, while the pointer is over
     the message or the keyboard is on it. It stands before the name, which
     ends at the bubble's edge whether or not it is offered. */
  .goback {
    flex: none;
    height: calc(20px * max(1, var(--text-scale, 1)));
    margin: -3px -4px;
    padding: 0 7px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font-family: var(--chrome);
    font-size: var(--conv-fine);
    line-height: 1;
    color: var(--ink-2);
    white-space: nowrap;
    cursor: pointer;
    opacity: 0;
  }

  :global([data-copy-host="message"]:hover:not(:has([data-copy-host]:hover))) .goback,
  .goback:focus-visible {
    opacity: 1;
  }

  .goback:hover {
    background: var(--surface-2);
    color: var(--ink);
  }

  .latest {
    position: absolute;
    left: 50%;
    bottom: 10px;
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 4px 10px;
    border: 1px solid var(--divider, var(--rule));
    border-radius: calc(var(--radius) * 4);
    background: var(--paint-surface);
    box-shadow: 0 4px 14px color-mix(in srgb, black 14%, transparent);
    font: inherit;
    font-size: var(--conv-meta);
    color: var(--ink-2);
    cursor: pointer;
    z-index: 2;
  }

  .latest:hover {
    color: var(--ink);
  }

  @keyframes breathe {
    50% {
      opacity: 0.35;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .caret,
    .state .dot {
      animation: none;
    }
  }
  .said-at {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
