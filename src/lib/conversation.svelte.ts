import type {
  AgentSetting,
  By,
  IntegratedCommandState,
  IntegratedEventBody,
  IntegratedFileChange,
  IntegratedHistory,
  IntegratedImage,
  IntegratedPlanStep,
  IntegratedQuestion,
  IntegratedSettings,
  IntegratedSnapshot,
  IntegratedState,
  IntegratedToolKind,
  IntegratedUsage,
  PermissionChoice,
  PermissionDecision,
  ReviewTarget,
} from "$lib/core";
import { SvelteSet } from "svelte/reactivity";
import { asks, mcpName, phraseText, QUIET_MS } from "$lib/thread";

/**
 * One integrated session's conversation, built from the core's events and
 * nothing else.
 *
 * The thread is a list of entries in the order they happened: the user's
 * messages, the agent's runs, and the few things that belong to neither,
 * such as a compaction or a notice. A run holds what the agent said and did
 * in order: text and thinking as they stream, tool calls with their input,
 * output and result, plans, and the questions it asked. A subagent's own
 * text and calls hang under the call that started it, and so do the tasks a
 * call started.
 *
 * Events can arrive with pieces missing: a gap in a streamed block, which a
 * skipped event marks and the whole that follows mends; a block that ends
 * with no whole, which the end of its turn or of the session closes; a call
 * or a subagent that a window coming late never saw start. None of these
 * is an error here: what is known is drawn, and nothing waits for what will
 * not come.
 *
 * What the conversation said before the window took it up, read from where
 * the agent keeps it, comes as the same events with the time each
 * happened, and is laid above whatever the thread already holds. What it
 * holds twice, a call, a block or a message both read and heard, is drawn
 * once, by its id.
 */

/** Where a run of a conversation began: `at`, when, or null where no run
    has begun since, and `since`, the time from which what was read belongs
    to it, or null where all of it is from before. */
export interface Run {
  at: number | null;
  since: number | null;
}

export type MessageState =
  /** Handed to the core, with no word back yet. */
  | "sending"
  /** Went to the agent with nothing ahead of it. */
  | "sent"
  /** Waits behind a running turn. */
  | "queued"
  /** In a turn: taken into the running one, or answered by one. */
  | "taken"
  /** Will not be answered: the agent refused, discarded or cancelled it. */
  | "dropped"
  /** Never reached the core. */
  | "failed";

export interface Message {
  /** Kept only in the composing window for a message taken back. */
  userRequest?: string;
  id: string;
  text: string;
  images: IntegratedImage[];
  state: MessageState;
  error: string | null;
  /** When the window first heard of it; null for one read from a snapshot. */
  at: number | null;
  /** Whether it stands in the thread, rather than waiting under it. */
  placed: boolean;
  /** The agent's id for the conversation it stands in, where known: one
      that went on from its notes, or was started again as a new one, is
      another than the one the agent runs now. */
  conversationId?: string | null;
  /** A command about the session's goal, drawn as a goal line rather
      than in the thread. */
  goal?: boolean;
  /** The computer that sent it, where the machine named one. */
  by?: By;
  sender?: import("$lib/coreTypes").MessageSender | null;
  /** When a phone's message was written, where the phone said. */
  written?: number;
  /** Its agent read it late: minutes after it was written, or after a
      newer message of the user's. Unset until it is read. */
  late?: boolean;
  /** Why it waits on its machine and is not with the agent, where it
      does. */
  waits?: import("$lib/coreTypes").MessageWaits;
}

/** Whether a message waits with the agent for a turn, and not on its
    machine for something else. */
export function waitsForTurn(message: Message): boolean {
  return message.state === "queued" && message.waits === undefined;
}

/** What a message that waits on its machine waits for. */
export function waitsLine(waits: import("$lib/coreTypes").MessageWaits): string {
  return waits === "closed"
    ? "Not given to the agent yet. Waits until other devices may open the computer again"
    : "Not given to the agent yet. Waits until your account confirms the phone wasn’t removed";
}

/** What was said before, as it is laid: each item with the agent's id for
    the conversation it was read from, where known. */
export interface Earlier {
  items: (IntegratedHistory["items"][number] & { conversationId?: string; wentOn?: boolean; startCut?: boolean })[];
  cut: boolean;
}

export type CommandState =
  /** Handed to the core, with no word back yet. */
  | "sending"
  /** Never reached the core. */
  | "unsent"
  | Exclude<IntegratedCommandState, "withdrawn">;

/** A command of the user's: a line typed with a leading `!`, which runs
    in the session's folder and whose output the agent takes without a
    turn, unless the agent offered it. */
export interface Command {
  id: string;
  /** The command as typed, without its `!`. */
  text: string;
  state: CommandState;
  /** What it printed: as it streams while it runs, then all of it that
      was kept once it is over. */
  output: string;
  /** How it exited, where it did. */
  exitCode: number | null;
  /** The output was cut short past what is kept. */
  truncated: boolean;
  /** Why it could not run, or never reached the core. */
  error: string | null;
  /** Pieces of the output were left out on the way, and no end has
      mended it. */
  gap: boolean;
  /** When the window first heard of it; null for one read from a snapshot. */
  at: number | null;
  /** Whether it stands in the thread, rather than under it. */
  placed: boolean;
}

/** What is said under a command, with what can be done about it. */
export interface CommandLine {
  text: string;
  /** A second line. */
  more?: string;
  /** Marked as at work. */
  dot?: boolean;
  bad?: boolean;
  acts?: { label: string; name: string; testid: string; run: () => void }[];
}

/** Whether a command has run its course, or never will. */
export function commandOver(state: CommandState): boolean {
  return state !== "sending" && state !== "queued" && state !== "running";
}

/** What stands under the thread rather than in it: a message that waits
    or failed to send, or a command that waits, failed to send, or runs
    while a turn does. */
export type Below = { kind: "message"; message: Message } | { kind: "command"; command: Command };

interface Timed {
  /** When the window first heard of it. */
  at: number;
  /** When it was last heard of: its end, once it has one. */
  until: number;
}

export interface TextPart extends Timed {
  kind: "text" | "thinking";
  block: string;
  text: string;
  done: boolean;
  /** Pieces of it were left out on the way, and no whole has mended it. */
  gap: boolean;
}

export interface Task extends Timed {
  task: string;
  call: string | null;
  kind: "agent" | "shell" | "other";
  description: string | null;
  prompt: string | null;
  background: boolean;
  /** Housekeeping the agent does on its own account. */
  ambient: boolean;
  status: "running" | "completed" | "failed" | "stopped" | "lost";
  summary: string | null;
  /** The tool it last said it was using. */
  tool: string | null;
  /** A subagent's kind as its agent named it apart from the call that
      started it. */
  role: string | null;
  /** The name its agent gave a subagent, where it gives one. */
  nickname: string | null;
  /** The conversation of its own a subagent works in, where it has one;
      each run of work in it is a task of its own. */
  thread: string | null;
}

/** An automatic start is consumed once, even if the row is drawn again. */
export class AppView {
  token = $state<string | null>(null);
  failed = $state(false);

  title = $state<string | null>(null);
  private automatic: boolean;

  constructor(readonly server: string, readonly tool: string, token: string | null, readonly presented = false, title?: string | null) {
    this.token = token;
    this.automatic = presented;
    this.title = title ?? null;
  }

  get name() {
    return this.title || (this.presented ? "App" : this.tool);
  }

  takeAutomaticStart() {
    const start = this.automatic && this.token !== null;
    this.automatic = false;
    return start;
  }
}

type Decision = PermissionDecision & { modeLabel: string };
export interface ToolCall extends Timed {
  decisions?: Decision[];
  /** A reviewer is asked whether the call may run. */
  checking?: boolean;
  kind: "tool";
  call: string;
  parent: string | null;
  app?: AppView;
  /** The agent's own name for the tool. */
  name: string;
  tool: IntegratedToolKind;
  /** The input once whole, in the agent's own shape. */
  input: unknown;
  /** The input as it streams, as JSON text. */
  inputText: string;
  inputDone: boolean;
  inputTruncated: boolean;
  /** The output as it streams, for an agent that streams it. */
  output: string;
  /** Pieces of the input or output were left out on the way. */
  gap: boolean;
  done: boolean;
  error: boolean;
  /** The result as text, once finished. */
  result: string | null;
  truncated: boolean;
  changes: IntegratedFileChange[];
  /** What a subagent this call started said and did. */
  parts: Part[];
  /** The tasks this call started. */
  tasks: Task[];
  /** How the user answered a permission the call asked for, and on
      which computer, where the machine named one. */
  answer: { choice: PermissionChoice; message: string | null; by?: By } | null;
  /** The agent withdrew a permission the call asked for before it was
      answered. */
  withdrawn: boolean;
  /** The call is how the agent keeps or proposes its plan: a plan event
      named it. */
  plan: boolean;
}

export interface PlanPart extends Timed {
  kind: "plan";
  call: string | null;
  text: string | null;
  steps: IntegratedPlanStep[];
  /** Words held between finishing one step and starting another. */
  progress?: string;
  /** Distinguishes a list from a written plan recorded at the same time. */
  listKey?: string;
}

export interface QuestionPart extends Timed {
  kind: "question";
  /** The window's own name for the part, unique among every part it
      draws: a request id can be asked again in one run of the agent. */
  key: string;
  request: string;
  questions: IntegratedQuestion[];
  /** Per question, the answer; null in place of a secret one. */
  answers: (string[] | null)[] | null;
  /** `inChat`: the user's message settled it in place of an answer. */
  outcome: "open" | "answered" | "declined" | "inChat" | "withdrawn";
  /** The computer it was settled on, where the machine named one. */
  by?: By;
}

export type Part = TextPart | ToolCall | PlanPart | QuestionPart;

export interface Turn {
  id: number;
  /** A notification that completed without work after a usage limit.
      The user's messages the limit left unanswered still go with the
      next message. */
  notificationOnly?: true;
  /** The messages it answers; none for a turn the agent began itself. */
  messages: string[];
  /** The model it ran on, as the session's settings had it at its start. */
  model: string | null;
  startedAt: number | null;
  endedAt: number | null;
  outcome: "done" | "interrupted" | "failed" | null;
  error: string | null;
  durationMs: number | null;
  usage: IntegratedUsage | null;
  totalCostUsd: number | null;
  /** Everything the turn has changed so far, for an agent that keeps it. */
  diff: { diff: string; truncated: boolean } | null;
  /** A request to the model failed and the agent tries again. */
  retrying: { message: string; attempt: number | null; attempts: number | null } | null;
  /** The usage limit the agent said refused the turn, where it failed so:
      the window used up and when it resets, in seconds. */
  limit: { window: string | null; resetsAt: number | null } | null;
  /** What the turn reviews, in the agent's words, for a turn that is a
      review; null for any other. */
  review: string | null;
}

/** Where signing in again to an MCP server stands, why it failed, and
    the command that signs in from a terminal. */
export interface SignIn {
  server: string;
  state: "needed" | "signingIn" | "done" | "failed";
  error: string | null;
  login: string | null;
}

/** What the note of a sign-in says, and in what tone. */
export function signInNote(signIn: SignIn): { text: string; tone: "info" | "error" } {
  const server = signIn.server;
  switch (signIn.state) {
    case "needed":
      return { text: `The ${server} MCP server needs you to sign in again.`, tone: "info" };
    case "signingIn":
      return { text: `Signing in to ${server} in your browser`, tone: "info" };
    case "done":
      return { text: `Signed in to ${server}. Its tools are there from the next message.`, tone: "info" };
    case "failed": {
      const why = signIn.error?.trim().replace(/\.$/, "") ?? "";
      return { text: why === "" ? `Signing in to ${server} failed.` : `Signing in to ${server} failed: ${why}.`, tone: "error" };
    }
  }
}

export type Entry = { wentOn?: boolean; startCut?: boolean } & (
  | { kind: "user"; key: string; message: string }
  | { kind: "command"; key: string; command: string }
  | { kind: "agent"; key: string; turn: number; parts: Part[]; at: number | null }
  | {
      kind: "note";
      key: string;
      tone: "info" | "warning" | "error";
      text: string;
      at: number;
      /** The note tells where signing in again to an MCP server stands,
          and changes with it. */
      signIn?: SignIn;
      reviewerOutage?: string;
    }
  | {
      kind: "compaction";
      key: string;
      done: boolean;
      /** It ended without compacting: it failed, or its turn ended first. */
      failed: boolean;
      error: string | null;
      reason: "asked" | "full" | null;
      tokensBefore: number | null;
      tokensAfter: number | null;
      at: number;
    }
  /** Where the conversation went back to before a message, which left
      with everything after it; `undo` while going back can be undone. */
  | { kind: "rewound"; key: string; at: number; undo: boolean; by?: By }
  /** Where the conversation was read again from its machine. */
  | { kind: "reread"; key: string; text: string }
  /** Where the session took up a team, left one or switched, in `text`. */
  | { kind: "team"; key: string; at: number; text: string }
  /** Where the user forgot a secret the session held, by its name, and
      the agent that would have to ask for it again. */
  | { kind: "forgot"; key: string; at: number; name: string; agent: string }
  /** A review began, above the run of its turn: what it reviews in the
      agent's words, and the target the window asked for where it did. `review` is what the agent wrote, once the review is done. */
  | {
      kind: "review";
      key: string;
      at: number;
      turn: number;
      target: string;
      asked: ReviewTarget | null;
      review: string | null;
      reviewedAt: number | null;
    });

type Asked = Extract<IntegratedEventBody, { type: "permissionAsked" | "questionAsked" }>;
export type Ready = Extract<IntegratedEventBody, { type: "ready" }>;

export interface Request {
  request: string;
  asked: Asked;
  state: "open" | "answered" | "withdrawn";
  answer: {
    choice: PermissionChoice;
    answers: (string[] | null)[] | null;
    message: string | null;
    by?: By;
  } | null;
  /** An answer is on its way from this window. */
  answering: boolean;
  /** Why the core refused this window's answer. */
  error: string | null;
  at: number | null;
  /** When this window heard of it, where it was asked before that. */
  joined?: number;
  /** When it was answered or withdrawn, once it was. */
  until?: number;
}

/** Counts question parts across every conversation in the window, so a
    part copied into a fork keeps a key no part there has. */
let questionCount = 0;

/** Counts the lists of steps the same way, so one carried into a fresh
    read of its conversation is known there. */
let listCount = 0;
export const newListKey = () => `steps-${++listCount}`;

export class Conversation {
  /** The agent's id for the conversation, the one resuming takes. */
  sessionId = $state<string | null>(null);
  /** What the agent said of itself and what it offers, once ready, with
      its commands as they now are. */
  ready = $state<Ready | null>(null);
  /** The models a fork's original offered, which name the models in the
      thread it takes up until the fork is ready and offers its own. */
  inheritedModels = $state<Ready["models"]>([]);
  settings = $state<IntegratedSettings>({ model: null, mode: null, effort: null });
  /** Whether the session reads only, as the core last said: the agent's
      own tools that change files are refused. */
  readsOnly = $state(false);
  /** It reads only because nothing said whether it does as it started,
      not because that was chosen. */
  precaution = false;
  /** The last event was the agent being ready, which a session that
      started reading only says so right after. */
  #justReady = false;
  /** The efforts the model it runs on takes. */
  efforts = $state<string[]>([]);
  /** The agent's own settings, such as Codex's speed, as the agent last
      told them; none for an agent that has none. */
  agentSettings = $state<AgentSetting[]>([]);
  /** The session's state, as its last state event said. */
  state = $state<IntegratedState | null>(null);
  entries = $state<Entry[]>([]);
  messages = $state<Record<string, Message>>({});
  commands = $state<Record<string, Command>>({});
  /** Message and command ids in the order the window heard of them. */
  order = $state<string[]>([]);
  turns = $state<Record<number, Turn>>({});
  /** The running turn's id. */
  current = $state<number | null>(null);
  /** The usage limit that refused the last turn, until another begins. */
  stoppedAt = $state<Turn["limit"]>(null);
  requests = $state<Request[]>([]);
  /** Every task heard of, in the order they started. */
  tasks = $state<Task[]>([]);
  context = $state<{ used: number | null; size: number | null } | null>(null);
  compacting = $state(false);
  /** An interrupt was asked for and the turn has not ended yet. */
  interrupting = $state(false);
  /** How many streamed pieces were left out on the way, all told. */
  skipped = $state(0);
  /** The agent said the account it runs under is not signed in. */
  notLoggedIn = $state(false);
  errors = $state<{ kind: string; message: string }[]>([]);
  /** How the agent ended, and the computer that stopped it, where the
      machine named one. */
  ended = $state<{ code: number | null; clean: boolean; by?: By } | null>(null);
  /** Rebuilt from a snapshot: the turns before it are in the transcript. */
  late = $state(false);
  /** Where reading what was said before stands: not asked for, on its
      way, laid in the thread, or not read, for an agent whose history is
      not read here or a read that failed. */
  earlier = $state<"loading" | "read" | "unread" | null>(null);
  /** Why what was said before could not be read, where the read failed
      and said why. */
  earlierWhy = $state<string | null>(null);
  /** What was read leaves out the start of the conversation, it being
      too long to hold. */
  earlierCut = $state(false);
  earlierMore = $state<((beforeLay?: () => void) => Promise<void>) | null>(null);
  earlierMoreLoading = $state(false);
  /** Why the messages asked for last could not be read. */
  earlierMoreWhy = $state<string | null>(null);
  /** Where this run of a conversation it resumed began: after the entry
      with this key, or at the top while nothing before it is drawn, at
      this time. */
  began = $state<{ after: string | null; at: number } | null>(null);
  /** This run went on fresh from the conversation's notes rather than
      resuming it whole. */
  wentOn = $state(false);
  /** This run went on by itself once the usage limit that cut the one
      before it short had reset, at this time; null otherwise. */
  afterLimit = $state<number | null>(null);
  /** How many messages this window has sent. */
  sentHere = $state(0);
  /** The folds of the thread that stand open, by `foldKey`. Kept with the
      conversation, so a fold stays open while the thread does not draw it. */
  opened = new SvelteSet<string>();
  /** A model chosen while a turn ran, which the turn after it runs on. */
  nextModel = $state<{ model: string | null; turn: number } | null>(null);
  /** When the latest turn to end ended; null before any has. */
  turnEnded = $state<number | null>(null);
  /** The team lines kept for this conversation from before the window
      took it up, each drawn where it stood once what was said before is
      laid. */
  keptTeamLines: () => { text: string; at: number }[] = () => [];
  /** Goes up whenever what the thread holds may change, so what follows
      it, find among them, knows when to read it again without reading all
      of it to tell. */
  revision = $state(0);
  historyRevision = $state(0);

  #clock: () => number;
  #blocks = new Map<string, TextPart>();
  #calls = new Map<string, ToolCall>();
  // ACP can ask before announcing the tool.
  #earlyDecisions = new Map<string, Decision[]>();
  #taskIndex = new Map<string, Task>();
  #turnCount = 0;
  /** The usage limit the agent last said refused the running turn. */
  #limitHeard: Turn["limit"] = null;
  /** The target this window asked the agent to review, until the review
      begins. */
  #reviewAsked: ReviewTarget | null = null;
  /** Turns made for runs no turn of the agent's held: what a subagent this
      window never saw start said, or what a window that came late heard of
      a turn before it knew one ran. */
  #loose = new Set<number>();
  #entryCount = 0;
  #revisions = 0;
  /** A quiet line that goes under what was said before, once that is
      laid. */
  #underEarlier: string | null = null;
  /** What was said before is being laid: a command read stands where the
      transcript has it. */
  #laying = false;
  /** The conversation the item being laid was read from, where known. */
  #layingIn: string | null = null;
  /** Prompts this window contributed after the snapshot, while the
      transcript could still be recording them. */
  #capturedAt?: number;
  #duringRead: Map<string, number> | null = null;
  /** After the history deadline the main thread can run on. Only events
      needing a call from the outstanding page still wait for it. */
  #withoutCall: { event: IntegratedEventBody; at: number }[] = [];

  #finishRead() {
    this.#duringRead = null;
    for (const { event, at } of this.#withoutCall.splice(0)) this.apply(event, at);
  }

  #beforeLive(items: Earlier["items"]) {
    const sentHere = this.#duringRead;
    if (!sentHere?.size) return items;
    // The live stream owns the turn from its prompt onward. Antigravity
    // numbers prompts and replies by step, independently of live ids.
    const first = items.findIndex(({ event, at }) => {
      if (event.type !== "message") return false;
      if (sentHere.has(event.message)) return true;
      if (!event.text) return false;
      for (const [id, sent] of sentHere) {
        const live = this.messages[id];
        if (live && live.state !== "failed" && at >= (this.#capturedAt ?? sent) && live.text.trim() === event.text.trim()) return true;
      }
      return false;
    });
    return first < 0 ? items : items.slice(0, first);
  }
  /** The conversation a fork's thread was copied from, until something is
      said in the fork: its messages are the fork's own from then. */
  #inherited: string | null = null;
  /** What the thread held before it went back, while that can be undone. */
  #before: {
    entries: Entry[];
    messages: Record<string, Message>;
    commands: Record<string, Command>;
    order: string[];
    turns: Record<number, Turn>;
  } | null = null;

  constructor(clock: () => number = Date.now) {
    this.#clock = clock;
  }

  /** Marks what the thread holds as changing. Written, never read, here,
      so a change made while something reads the conversation does not
      make that read again for its own sake. */
  #changed() {
    this.revision = ++this.#revisions;
  }

  /** The model the session goes on to once the running turn ends, when it
      was changed during the turn; null otherwise. */
  get modelAfterTurn(): string | null {
    const next = this.nextModel;
    return next !== null && this.current === next.turn ? next.model : null;
  }

  get turn(): Turn | null {
    return this.current === null ? null : (this.turns[this.current] ?? null);
  }

  /** What the running turn reviews, in the agent's words, while it is a
      review; null otherwise. */
  get reviewing(): string | null {
    return this.turn?.review ?? null;
  }

  /** This window asked the agent to review this target: the review that
      begins next is of it. Null where the asking failed. */
  reviewAsked(target: ReviewTarget | null) {
    this.#reviewAsked = target;
  }

  /** The requests still waiting for an answer, in the order asked. */
  get open(): Request[] {
    return this.requests.filter((request) => request.state === "open");
  }

  /** The messages not standing in the thread: sending, waiting, or failed
      to send, in the order sent. */
  get waiting(): Message[] {
    return this.order
      .map((id) => this.messages[id])
      .filter((message) => message !== undefined && !message.placed);
  }

  /**
   * The messages a usage limit left unanswered, in the order written, for
   * the next message sent to carry: from the first turn the limit refused
   * on, each turn's messages that it refused, that failed, was stopped or
   * ended unanswered, and each message the agent never took (one that
   * failed to send, or that the core dropped or holds no more). A message
   * that carried the ones before it (`carries`) stands for them all, so
   * the backlog starts again from it. It ends at a turn that answered a
   * message that carried it, or, where none carried it yet, at a turn
   * that answered one after the limit reset, or at any such turn where
   * when it resets is not known. A message `aside` from them, a command
   * sent alone, is none of them, and a turn of only such messages neither
   * opens the backlog nor ends it, unless the limit refused it: then it
   * opens the backlog with all its messages, which never reached the
   * agent. None while a turn runs or a message is on its way to the
   * agent, which then carries them or is answered with them, except a
   * turn or a message aside from them.
   */
  unanswered(
    carries: (message: Message) => boolean = () => false,
    aside: (message: Message) => boolean = () => false,
  ): Message[] {
    const asideOnly = (turn: Turn | undefined) =>
      turn !== undefined &&
      turn.messages.length > 0 &&
      turn.messages.every((id) => this.messages[id] !== undefined && aside(this.messages[id]));
    if (this.current !== null && !asideOnly(this.turns[this.current])) return [];
    // The core says it is idle only with nothing of the window's waiting
    // in it: a message still sent or queued then was left behind.
    const idle = this.state === "idle";
    const held = (message: Message) => (message.state === "sent" || waitsForTurn(message)) && idle;
    const ahead = (message: Message | undefined) =>
      message !== undefined &&
      (message.state === "sending" || ((message.state === "sent" || waitsForTurn(message)) && !held(message)));
    if (this.order.some((id) => ahead(this.messages[id]) && !aside(this.messages[id]))) return [];
    const of = new Map<string, Turn>();
    for (const turn of Object.values(this.turns))
      if (!this.#loose.has(turn.id)) for (const id of turn.messages) of.set(id, turn);
    const untaken = (message: Message) =>
      message.state === "failed" || message.state === "dropped" || held(message);
    const items: ({ turn: Turn } | { message: Message })[] = [];
    const seen = new Set<number>();
    const listed = new Set<string>();
    for (const entry of this.entries) {
      let turn: Turn | undefined;
      if (entry.kind === "agent") turn = this.#loose.has(entry.turn) ? undefined : this.turns[entry.turn];
      else if (entry.kind === "user") {
        turn = of.get(entry.message);
        const message = this.messages[entry.message];
        if (turn === undefined && message !== undefined && untaken(message)) {
          items.push({ message });
          listed.add(message.id);
        }
      }
      if (turn === undefined || seen.has(turn.id)) continue;
      seen.add(turn.id);
      items.push({ turn });
    }
    // What never stood in the thread goes where it was sent among the
    // turns, or last where when is not known.
    for (const message of this.waiting) {
      if (listed.has(message.id) || of.has(message.id) || !untaken(message)) continue;
      const at = message.at;
      const before =
        at === null
          ? -1
          : items.findIndex((item) => "turn" in item && item.turn.startedAt !== null && item.turn.startedAt > at);
      items.splice(before === -1 ? items.length : before, 0, { message });
    }
    let open = false;
    let backlog: Message[] = [];
    let resetsAt: number | null = null;
    let carried = false;
    const add = (message: Message) => {
      if (carries(message)) {
        backlog = [message];
        carried = true;
      } else backlog.push(message);
    };
    for (const item of items) {
      if ("message" in item) {
        if (open && !aside(item.message)) add(item.message);
        continue;
      }
      const { turn } = item;
      const all = turn.messages.map((id) => this.messages[id]).filter((message) => message !== undefined);
      const messages = all.filter((message) => !aside(message));
      if (all.length > 0 && messages.length === 0 && turn.limit === null) continue;
      if (turn.limit !== null) {
        open = true;
        resetsAt = turn.limit.resetsAt;
        all.forEach(add);
        continue;
      }
      if (!open) continue;
      if (turn.outcome !== "done" || turn.notificationOnly) {
        messages.forEach(add);
        continue;
      }
      const after = resetsAt === null || (turn.startedAt !== null && turn.startedAt >= resetsAt * 1000);
      if (messages.some(carries) || (messages.length > 0 && !carried && after)) {
        open = false;
        backlog = [];
        resetsAt = null;
        carried = false;
      }
    }
    return backlog;
  }

  /** A message that failed to send went with the one sent now, which
      carried it to the agent: it stands in the thread as taken, where it
      can no longer be put back to be sent twice. */
  wentWith(id: string) {
    const message = this.messages[id];
    if (message === undefined || message.placed || message.state !== "failed") return;
    this.#changed();
    message.state = "taken";
    message.error = null;
    this.#place(message);
  }

  /** The messages and commands not standing in the thread, in the order
      sent: what `waiting` holds, and the commands that wait, failed to
      send, or run while a turn does. */
  get below(): Below[] {
    const below: Below[] = [];
    for (const id of this.order) {
      const message = this.messages[id];
      if (message !== undefined) {
        if (!message.placed) below.push({ kind: "message", message });
        continue;
      }
      const command = this.commands[id];
      if (command !== undefined && !command.placed) below.push({ kind: "command", command });
    }
    return below;
  }

  /** Whether a command of the user's is on its way to the core, waits,
      or runs. */
  get commanding(): boolean {
    return Object.values(this.commands).some((command) => !commandOver(command.state));
  }

  /** The command that runs now, or null; one runs at a time. */
  get commandRunning(): Command | null {
    for (const id of this.order) {
      const command = this.commands[id];
      if (command?.state === "running") return command;
    }
    return null;
  }

  /** Whether the agent is at work on something: a turn, a compaction, a
      message about to start a turn, or a subagent that will report. */
  get working(): boolean {
    return this.current !== null || this.state === "working" || this.compacting;
  }

  call(id: string): ToolCall | null {
    return this.#calls.get(id) ?? null;
  }

  /** The window is sending a message under an id it chose. */
  sending(id: string, text: string, images: IntegratedImage[] = [], userRequest?: string) {
    this.#changed();
    this.#goneOn();
    if (this.messages[id] !== undefined) return;
    this.messages[id] = {
      id,
      text,
      images,
      ...(userRequest === undefined ? {} : { userRequest }),
      state: "sending",
      error: null,
      at: this.#clock(),
      placed: false,
    };
    this.#duringRead?.set(id, this.messages[id].at!);
    this.order.push(id);
    this.sentHere += 1;
  }

  /** The window is running a command, the line typed after a `!`, under
      an id it chose. */
  running(id: string, text: string) {
    this.#changed();
    this.#goneOn();
    if (this.commands[id] !== undefined) return;
    this.commands[id] = {
      id,
      text,
      state: "sending",
      output: "",
      exitCode: null,
      truncated: false,
      error: null,
      gap: false,
      at: this.#clock(),
      placed: false,
    };
    this.order.push(id);
    this.sentHere += 1;
  }

  /** The core refused the command: it never ran. */
  runFailed(id: string, error: string) {
    this.#changed();
    const command = this.commands[id];
    if (command === undefined || command.state !== "sending") return;
    command.state = "unsent";
    command.error = error;
  }

  /** The core refused the message: it never reached the agent. */
  sendFailed(id: string, error: string) {
    this.#changed();
    const message = this.messages[id];
    if (message === undefined || message.state !== "sending") return;
    message.state = "failed";
    message.error = error;
  }

  /** A failed message or command is taken back, its words to be sent
      again, or one that waits was withdrawn. With `retryDropped` also one
      that came to nothing and stands in the thread. */
  forget(id: string, retryDropped = false) {
    this.#changed();
    const message = this.messages[id];
    const command = this.commands[id];
    if (retryDropped && message?.state === "dropped" && message.placed) {
      this.entries = this.entries.filter(entry => entry.kind !== "user" || entry.message !== id);
      delete this.messages[id];
    } else if (retryDropped && command?.placed && (command.state === "dropped" || command.state === "failed")) {
      this.entries = this.entries.filter((entry) => entry.kind !== "command" || entry.command !== id);
      delete this.commands[id];
    } else if (message !== undefined && !message.placed) delete this.messages[id];
    else if (command !== undefined && !command.placed) delete this.commands[id];
    else return;
    this.order = this.order.filter((known) => known !== id);
  }

  /** The window lets the agent's run go: every request still open is
      withdrawn, since no answer reaches the process that asked it. */
  letGo() {
    this.#changed();
    const now = this.#clock();
    for (const request of this.requests) if (request.state === "open") this.#withdraw(request.request, now);
  }

  /** This window is answering a request. */
  answering(request: string, on: boolean, error: string | null = null) {
    const found = this.requests.find((known) => known.request === request);
    if (found === undefined) return;
    found.answering = on;
    found.error = error;
  }

  /** Whether nothing has been said or done in the conversation: no message
      sent, by this window or another, no turn run, nothing asked and
      nothing of an earlier run read or due. Notes the agent made as it
      started may stand. */
  get untouched(): boolean {
    return (
      this.order.length === 0 &&
      Object.keys(this.turns).length === 0 &&
      this.requests.length === 0 &&
      !this.compacting &&
      !this.late &&
      this.earlier === null &&
      this.began === null &&
      this.entries.every((entry) => entry.kind === "note")
    );
  }

  /** Whether a message stands in the conversation the agent runs now, the
      only one it can go back in: not in one this went on from, such as
      one before its notes. One whose conversation is not known is taken
      to. */
  runsNow(message: Message): boolean {
    const id = message.conversationId ?? null;
    return id === null || this.sessionId === null || id === this.sessionId;
  }

  /** The session starts again on another run before anything was said in
      it: nothing its last run said stands. With the same agent, what the
      agent offers, the mode and the effort stay until the new run says its
      own, so the controls that show them stay as they were; the model is
      the one the new run is started on. */
  restarted(model: string | null, sameAgent: boolean) {
    this.sessionId = null;
    if (sameAgent) this.settings = { ...this.settings, model };
    else {
      this.ready = null;
      this.settings = { model, mode: null, effort: null };
      this.efforts = [];
      this.agentSettings = [];
    }
    this.state = null;
    this.entries = [];
    this.messages = {};
    this.commands = {};
    this.order = [];
    this.turns = {};
    this.current = null;
    this.requests = [];
    this.tasks = [];
    this.context = null;
    this.compacting = false;
    this.interrupting = false;
    this.skipped = 0;
    this.notLoggedIn = false;
    this.errors = [];
    this.ended = null;
    this.nextModel = null;
    this.#before = null;
    this.opened.clear();
    this.#blocks.clear();
    this.#calls.clear();
    this.#duringRead = null;
    this.#withoutCall = [];
    this.#earlyDecisions.clear();
    this.#taskIndex.clear();
    this.#loose.clear();
  }

  /**
   * The conversation went back to before `message`: its entry and every
   * one after it leave the thread, with the messages and turns they held,
   * and a line marks the place, at `at`. The team lines among them stay,
   * going back leaving the team as it is. What left is kept until anything
   * is said from there, for undoing it. Answers the ids of the messages
   * that left, oldest first; none where the thread does not hold the
   * message.
   */
  rewound(message: string, at: number, by?: By): string[] {
    const index = this.entries.findIndex((entry) => entry.kind === "user" && entry.message === message);
    if (index < 0) return [];
    this.#changed();
    const left = this.entries.slice(index);
    this.#before = {
      entries: this.entries,
      messages: { ...this.messages },
      commands: { ...this.commands },
      order: [...this.order],
      turns: { ...this.turns },
    };
    const gone = left.flatMap((entry) => (entry.kind === "user" ? [entry.message] : []));
    const ran = new Set(left.flatMap((entry) => (entry.kind === "command" ? [entry.command] : [])));
    const ended = new Set(left.flatMap((entry) => (entry.kind === "agent" ? [entry.turn] : [])));
    const messages = { ...this.messages };
    for (const id of gone) delete messages[id];
    const commands = { ...this.commands };
    for (const id of ran) delete commands[id];
    const turns = { ...this.turns };
    for (const id of ended) delete turns[id];
    this.messages = messages;
    this.commands = commands;
    this.turns = turns;
    this.order = this.order.filter((id) => !gone.includes(id) && !ran.has(id));
    this.current = null;
    this.entries = this.entries.slice(0, index);
    for (const entry of left) if (entry.kind === "team") this.#push({ ...entry });
    this.#push({ kind: "rewound", key: "", at, undo: false, ...(by === undefined ? {} : { by }) });
    return gone;
  }

  /** The session took up a team here, left one or switched, as `text`
      says, at `at`. */
  teamLine(text: string, at: number) {
    this.#changed();
    this.#push({ kind: "team", key: "", at, text });
  }

  /** The user forgot the secret `name` at `at`; `agent` would have to ask
      for it again. */
  forgotLine(name: string, agent: string, at: number) {
    this.#changed();
    this.#push({ kind: "forgot", key: "", at, name, agent });
  }

  /**
   * Takes up what `from` holds as far as the message of the user's
   * `before` names, or all of it, as a fork of it goes on from there: the
   * messages, commands, turns and lines in its thread, copied, each
   * message as one of `from`'s conversation until something is said in
   * the fork, which keeps nothing of them before. Until the fork is ready,
   * it shows the original's settings and names its models as the original
   * did. Lines that only mark where
   * `from` went back or was read again stay behind. Answers the key of the
   * last entry taken, or null where none was.
   */
  inherit(from: Conversation, before: string | null): string | null {
    const cut =
      before === null ? -1 : from.entries.findIndex((entry) => entry.kind === "user" && entry.message === before);
    const taken = (cut < 0 ? from.entries : from.entries.slice(0, cut)).filter(
      (entry) => entry.kind !== "rewound" && entry.kind !== "reread",
    );
    const copy = <T>(value: T): T => structuredClone($state.snapshot(value)) as T;
    const said = new Set(taken.flatMap((entry) => (entry.kind === "user" ? [entry.message] : [])));
    const ran = new Set(taken.flatMap((entry) => (entry.kind === "command" ? [entry.command] : [])));
    const ended = new Set(taken.flatMap((entry) => (entry.kind === "agent" ? [entry.turn] : [])));
    this.#changed();
    if (this.ready === null) {
      this.inheritedModels = copy(from.ready?.models ?? from.inheritedModels);
      this.settings = copy(from.settings);
      this.agentSettings = copy(from.agentSettings);
    }
    const inherited = copy(taken);
    for (const entry of inherited) {
      if (entry.kind !== "agent") continue;
      for (const part of entry.parts) {
        if (part.kind === "tool" && part.app) part.app = new AppView(part.app.server, part.app.tool, null);
      }
    }
    this.entries = [...inherited, ...this.entries];
    for (const id of said) {
      const message = from.messages[id];
      if (message !== undefined) this.messages[id] = { ...copy(message), conversationId: message.conversationId ?? from.sessionId };
    }
    for (const id of ran) {
      const command = from.commands[id];
      if (command !== undefined) this.commands[id] = copy(command);
    }
    for (const id of ended) {
      const turn = from.turns[id];
      if (turn !== undefined) this.turns[id] = copy(turn);
    }
    this.order = [...from.order.filter((id) => said.has(id) || ran.has(id)), ...this.order];
    this.#inherited = from.sessionId;
    this.#turnCount = Math.max(this.#turnCount, ...ended);
    for (const entry of this.entries) {
      const n = Number(entry.key.slice(1));
      if (Number.isFinite(n)) this.#entryCount = Math.max(this.#entryCount, n);
    }
    return taken.at(-1)?.key ?? null;
  }

  /** Going back can be undone from the line that marks it, or no longer. */
  undoable(on: boolean) {
    const line = this.entries.findLast((entry) => entry.kind === "rewound");
    if (line === undefined || line.kind !== "rewound") return;
    line.undo = on && this.#before !== null;
  }

  /** Going back is undone: what left the thread is back, and the line that
      marked the place goes. False where there is nothing to undo. */
  unrewound(): boolean {
    const before = this.#before;
    if (before === null) return false;
    this.#changed();
    this.#before = null;
    this.entries = before.entries;
    this.messages = before.messages;
    this.commands = before.commands;
    this.order = before.order;
    this.turns = before.turns;
    return true;
  }

  /** Something is said from where the conversation went back to, which
      makes that its place: going back is not undone any more. */
  #goneOn() {
    if (this.#before === null) return;
    this.#before = null;
    this.undoable(false);
  }

  /**
   * This run answered nothing, and the session starts again as if it had
   * not been: the messages sent in it, its turns and the notes the agent
   * made leave the thread, and what is from before it stays. Answers the
   * messages that left, in the order sent, the ones that never stood in
   * the thread among them.
   */
  unsaid(): Message[] {
    this.#changed();
    const after = this.began?.after ?? null;
    const from = after === null ? 0 : this.entries.findIndex((entry) => entry.key === after) + 1;
    const gone = new Set<string>(this.order.filter((id) => this.messages[id]?.placed === false));
    for (const entry of this.entries.slice(from)) if (entry.kind === "user") gone.add(entry.message);
    const left = this.order.flatMap((id) => (gone.has(id) && this.messages[id] !== undefined ? [{ ...this.messages[id] }] : []));
    this.entries = this.entries.filter(
      (entry, at) => at < from || (entry.kind !== "user" && entry.kind !== "agent" && entry.kind !== "note"),
    );
    this.order = this.order.filter((id) => !gone.has(id));
    this.messages = Object.fromEntries(Object.entries(this.messages).filter(([id]) => !gone.has(id)));
    const drawn = new Set(this.entries.flatMap((entry) => (entry.kind === "agent" ? [entry.turn] : [])));
    this.turns = Object.fromEntries(Object.entries(this.turns).filter(([, turn]) => drawn.has(turn.id)));
    this.current = null;
    this.stoppedAt = null;
    this.#before = null;
    return left;
  }

  /** A handle belongs only to the live run that issued it. */
  retireApps() {
    for (const call of this.#calls.values()) if (call.app) call.app.token = null;
  }

  /** The session starts again after it ended: what ended it is over, and
      the thread goes on under it. */
  resumed() {
    this.retireApps();
    this.#changed();
    this.ended = null;
    this.notLoggedIn = false;
    this.state = null;
    this.interrupting = false;
    this.compacting = false;
  }

  /** This run begins after what the thread holds now; with nothing in
      it, there is nothing before it to set it apart from. */
  beganHere(at: number) {
    const last = this.entries[this.entries.length - 1];
    this.began = last === undefined ? null : { after: last.key, at };
  }

  /** This run begins before what was said before is in: its line stands
      at the top, what this run says goes under it, and what was said
      before goes above it once read. */
  beganAbove(at: number) {
    this.began = { after: null, at };
  }

  /** What was said before was not read, and `why` where the read said:
      no line stands for it. The kept team lines stand above what the
      thread holds, all of it being from after them. */
  unread(why: string | null = null) {
    this.earlier = "unread";
    this.#finishRead();
    this.earlierWhy = why;
    if (this.began?.after === null) this.began = null;
    const lines = this.#teamLinesToPlace();
    if (lines.length === 0 && this.#underEarlier === null) return;
    this.#changed();
    const later = this.entries;
    this.entries = [];
    for (const line of lines) this.#push({ kind: "team", key: "", at: line.at, text: line.text });
    this.#placeUnderEarlier();
    this.entries = [...this.entries, ...later];
  }

  /** A quiet line under what was said before, as a read again is drawn:
      what happened to the session before this run. While what was said
      before is on its way, the line waits to go under it; otherwise it
      goes at the end, above where this run began when that line is
      already drawn there. */
  lineUnderEarlier(text: string) {
    if (this.earlier === "loading") {
      this.#underEarlier = text;
      return;
    }
    const last = this.entries[this.entries.length - 1]?.key ?? null;
    const line = this.#push({ kind: "reread", key: "", text });
    if (this.began !== null && this.began.after === last) this.began = { ...this.began, after: line.key };
  }

  /** Places the line waiting to go under what was said before, if one
      is: whether one was. */
  #placeUnderEarlier(): boolean {
    if (this.#underEarlier === null) return false;
    this.#push({ kind: "reread", key: "", text: this.#underEarlier });
    this.#underEarlier = null;
    return true;
  }

  /** The kept team lines the thread does not draw yet, oldest first. */
  #teamLinesToPlace(): { text: string; at: number }[] {
    const drawn = new Set(this.entries.flatMap((entry) => (entry.kind === "team" ? [`${entry.at} ${entry.text}`] : [])));
    return this.keptTeamLines()
      .filter((line) => !drawn.has(`${line.at} ${line.text}`))
      .sort((a, b) => a.at - b.at);
  }

  /**
   * Lays what the conversation said and did before above what the thread
   * holds, each event at the time it happened, and marks where `run`
   * began: before the first of the main thread's events from its `since`
   * on, or after all of it, where a line already stands at the top or the
   * run has a time. A turn left open by what was read is this run's,
   * which the session's own events and snapshot settle, unless all of it
   * is from before, or the thread already has a turn running: then it is
   * over, and with all of it from before its calls with no finish failed,
   * unless a line waits to go under it saying why it stopped.
   * The kept team lines go where they stood: each before the first of the
   * main thread's events after it, else after all that was read.
   */
  lay(history: Earlier, run: Run | null) {
    this.#changed();
    const lines = this.#teamLinesToPlace();
    let line = 0;
    const later = this.entries;
    const running = this.current;
    this.entries = [];
    this.current = null;
    let after: string | null | undefined;
    // What was said before tells which turns a limit refused, never that
    // one stops the conversation now.
    const stoppedAt = this.stoppedAt;
    const limitHeard = this.#limitHeard;
    this.#laying = true;
    for (const item of this.#beforeLive(history.items)) {
      if (item.wentOn && this.current !== null) {
        this.#endRead(this.current, "stopped");
        this.current = null;
      }
      const main = !("parent" in item.event) || item.event.parent === null;
      for (; main && line < lines.length && lines[line].at <= item.at; line++)
        this.#push({ kind: "team", key: "", at: lines[line].at, text: lines[line].text });
      if (after === undefined && run !== null && run.since !== null && main && item.at >= run.since)
        after = this.entries[this.entries.length - 1]?.key ?? null;
      this.#layingIn = item.conversationId ?? null;
      const start = this.entries.length;
      this.apply(item.event, item.at);
      if (item.wentOn && this.entries.length > start) {
        this.entries[start].wentOn = true;
        this.entries[start].startCut = item.startCut;
      }
      if (item.event.type === "turnStarted" && item.model !== undefined) {
        const turn = this.turn;
        if (turn !== null) turn.model = item.model;
      }
    }
    for (; line < lines.length; line++) this.#push({ kind: "team", key: "", at: lines[line].at, text: lines[line].text });
    // A line that says why the conversation stopped says what became of
    // the turn it cut short: its calls stopped, not failed.
    const said = this.#placeUnderEarlier();
    this.#laying = false;
    this.#layingIn = null;
    this.stoppedAt = stoppedAt;
    this.#limitHeard = limitHeard;
    if (after === undefined) after = this.entries[this.entries.length - 1]?.key ?? null;
    const left = this.current;
    // A turn read in two parts has its list once, as it stands in the later.
    const goesOn = later.slice(0, later.findIndex((entry) => entry.kind === "user") >>> 0);
    // Its end is read again with the first part; there its later runs are
    // the ones heard from no start.
    const loose = goesOn.some((entry) => entry.kind === "agent" && this.#loose.has(entry.turn));
    const halved = left ?? (loose ? this.entries.findLast((entry) => entry.kind === "agent")?.turn : undefined);
    if (halved !== undefined && goesOn.some((entry) => entry.kind === "agent" && this.#planIn(entry.parts, true)))
      for (const entry of this.entries)
        if (entry.kind === "agent" && entry.turn === halved)
          entry.parts = entry.parts.filter((part) => part.kind !== "plan" || part.text !== null);
    this.entries = [...this.entries, ...later];
    this.current = running;
    if (left !== null) {
      const over = run !== null && run.since === null;
      if (over || running !== null || later.length > 0) this.#endRead(left, !over ? null : said ? "stopped" : "failed");
      else this.current = left;
    }
    if (run !== null && run.since !== null) {
      if (after !== null) this.began = { after, at: run.at ?? run.since };
    } else if (run !== null) {
      const at = this.began?.after === null ? this.began.at : run.at;
      if (at !== null) this.began = { after, at };
    }
    this.earlierCut = history.cut;
    this.historyRevision++;
    this.earlier = "read";
    this.#finishRead();
    this.earlierWhy = null;
    this.late = false;
  }

  /** Ends a turn that was read with no end: its blocks are whole, and
      its calls with no finish `failed`, as the core says of a live
      session's when its turn ends, or `stopped` with it, as the end of a
      session nobody heard leaves them. */
  #endRead(id: number, calls: "failed" | "stopped" | null) {
    const turn = this.turns[id];
    if (turn === undefined) return;
    turn.endedAt = turn.endedAt ?? turn.startedAt;
    // It ended once the last of what was read of it was over.
    let last = turn.endedAt ?? Number.NEGATIVE_INFINITY;
    for (const entry of this.entries) {
      if (entry.kind !== "agent" || entry.turn !== id) continue;
      for (const part of entry.parts) {
        if ((part.kind === "text" || part.kind === "thinking") && !part.done) part.done = true;
        if (calls !== null && part.kind === "tool" && !part.done) {
          part.done = true;
          part.error = calls === "failed";
          part.result = part.output;
          part.inputDone = true;
        }
        last = Math.max(last, part.until);
      }
    }
    if (last > (this.turnEnded ?? Number.NEGATIVE_INFINITY)) this.turnEnded = last;
  }

  /** Every event of the session, in the order it came, at the time it
      happened: now, unless it says. */
  apply(event: IntegratedEventBody, at?: number) {
    this.#changed();
    const now = at ?? this.#clock();
    if (!this.#laying && this.earlier === "loading") {
      const parent = event.type !== "questionAsked" && event.type !== "permissionAsked" &&
        "parent" in event && event.parent;
      const call = event.type === "toolInput" || event.type === "toolOutput" || event.type === "toolFinished" ||
        event.type === "mcpApp" ? event.call : null;
      if ((parent && !this.#calls.has(parent)) || (call && !this.#calls.has(call))) {
        this.#withoutCall.push({ event, at: now });
        return;
      }
    }
    const starts = !this.#laying && this.#justReady;
    if (!this.#laying) this.#justReady = event.type === "ready";
    switch (event.type) {
      case "ready":
        this.sessionId = event.sessionId;
        this.ready = event;
        this.settings = { ...this.settings, model: event.model, mode: event.mode, effort: event.effort };
        this.readsOnly = false;
        this.efforts = [...event.efforts];
        break;
      case "commands":
        if (this.ready !== null) this.ready = { ...this.ready, commands: event.commands };
        break;
      case "conversationPolicy":
        this.settings = { ...this.settings, policy: event.policy };
        break;
      case "configured":
        if (this.current !== null && event.model !== this.settings.model)
          this.nextModel = { model: event.model, turn: this.current };
        this.settings = { ...this.settings, model: event.model, mode: event.mode, effort: event.effort };
        this.efforts = [...event.efforts];
        break;
      case "readsOnly":
        this.readsOnly = event.on;
        if (!starts) this.precaution = false;
        break;
      case "agentSettings":
        this.agentSettings = event.settings;
        break;
      case "message":
        this.#message(event, now);
        break;
      case "command":
        this.#command(event, now);
        break;
      case "commandOutput": {
        const command = this.commands[event.command];
        if (command === undefined || commandOver(command.state)) break;
        command.state = "running";
        command.output += event.delta;
        break;
      }
      case "turnStarted":
        this.#goneOn();
        this.#limitHeard = null;
        this.#startTurn(event.messages, now);
        break;
      case "turnEnded":
        this.#endTurn(event, now);
        break;
      case "limitReached":
        this.#limitHeard = { window: event.window, resetsAt: event.resetsAt };
        break;
      case "text":
      case "thinking":
        this.#streamed(event.type, event.block, event.parent, event.text, event.done, now);
        break;
      case "permissionChecking": {
        const call = this.#calls.get(event.call);
        if (call !== undefined && !call.done) call.checking = true;
        break;
      }
      case "permissionChecked": {
        const call = this.#calls.get(event.call);
        if (call !== undefined) call.checking = false;
        break;
      }
      case "permissionDecision": {
        const call = this.#calls.get(event.call);
        if (call !== undefined) call.checking = false;
        const decision = { ...event.decision, modeLabel: event.modeLabel };
        if (call) call.decisions = [...(call.decisions ?? []), decision];
        else this.#earlyDecisions.set(event.call, [...(this.#earlyDecisions.get(event.call) ?? []), decision]);
        break;
      }
      case "toolStarted": {
        if (this.#calls.has(event.call)) break;
        this.#settleRetry();
        const parts = this.#container(event.parent, now);
        parts.push({
          kind: "tool",
          call: event.call,
          parent: event.parent,
          name: event.name,
          tool: event.kind,
          input: null,
          inputText: "",
          inputDone: false,
          inputTruncated: false,
          output: "",
          gap: false,
          done: false,
          error: false,
          result: null,
          truncated: false,
          changes: [],
          parts: [],
          tasks: [],
          answer: null,
          withdrawn: false,
          plan: false,
          at: now,
          until: now,
        });
        const made = parts[parts.length - 1] as ToolCall;
        this.#calls.set(event.call, made);
        if (this.#earlyDecisions.has(event.call)) {
          made.decisions = this.#earlyDecisions.get(event.call);
          this.#earlyDecisions.delete(event.call);
        }
        // A task heard of before its call, from a snapshot, is the call's.
        for (const task of this.tasks) if (task.call === event.call) made.tasks.push(task);
        break;
      }
      case "toolInput": {
        const call = this.#calls.get(event.call);
        if (call === undefined || call.inputDone) break;
        call.until = now;
        if (event.delta !== null) call.inputText += event.delta;
        else {
          call.input = event.input;
          call.inputDone = true;
          call.inputTruncated = event.truncated;
        }
        break;
      }
      case "toolOutput": {
        const call = this.#calls.get(event.call);
        if (call === undefined || call.done) break;
        call.output += event.delta;
        call.until = now;
        break;
      }
      case "mcpApp": {
        const call = this.#calls.get(event.call);
        if (call?.tool === "mcp" && call.done && !call.error && !call.parent && !call.app) {
          const tool = event.tool ?? mcpName(call.name)?.tool ?? call.name;
          call.app = new AppView(event.server, tool, this.#laying ? null : event.token, event.autoOpen === true, event.title);
        }
        break;
      }
      case "toolFinished": {
        const call = this.#calls.get(event.call);
        if (call === undefined) break;
        if (call.done) {
          // A step closed with nothing as its turn ended takes the result
          // its tool comes to after that.
          if (call.error && call.result === "" && call.changes.length === 0) {
            call.error = event.error;
            call.result = event.output;
            call.truncated = event.truncated;
            call.changes = event.changes;
          }
          break;
        }
        call.done = true;
        call.checking = false;
        call.error = event.error;
        call.result = event.output;
        call.truncated = event.truncated;
        call.changes = event.changes;
        call.gap = false;
        call.until = now;
        // A transcript holds the presentation's text, never a live handle.
        if (this.#laying && !call.error && !call.parent && call.tool === "mcp" && call.name === "mcp__chord__present_app")
          call.app = new AppView("chord", "present_app", null);
        // A call that never said its input whole has what streamed of it,
        // and a subagent's blocks end with the call that started it.
        if (!call.inputDone) call.inputDone = true;
        this.#closeParts(call.parts, now);
        break;
      }
      case "plan": {
        if (event.call !== null) {
          const call = this.#calls.get(event.call);
          if (call !== undefined) call.plan = true;
        }
        if (event.parent !== null && !this.#calls.has(event.parent)) break;
        const list = event.text === null;
        // A message taken mid-turn or a compaction can split the run.
        const top = list && event.parent === null && this.current !== null;
        const parts = top ? this.#listRun() ?? this.#container(null, now) : this.#container(event.parent, now);
        let plan = this.#planIn(parts, list);
        if (plan === null) {
          plan = {
            kind: "plan",
            call: event.call,
            text: event.text,
            steps: event.steps,
            at: now,
            until: now,
            ...(list ? { listKey: newListKey() } : {}),
          };
          parts.push(plan);
        } else {
          plan.text = event.text;
          plan.steps = event.steps;
          plan.call = event.call;
          plan.until = now;
        }
        const active = event.steps.find((step) => step.status === "active");
        if (active) plan.progress = active.text;
        else if (event.steps.every((step) => step.status === "done")) delete plan.progress;
        break;
      }
      case "turnDiff": {
        const turn = this.turn;
        if (turn !== null) turn.diff = { diff: event.diff, truncated: event.truncated };
        break;
      }
      case "permissionAsked":
      case "questionAsked": {
        const call = event.call === null ? undefined : this.#calls.get(event.call);
        if (call !== undefined) call.checking = false;
        this.#asked(event, now);
        break;
      }
      case "answered": {
        const request = this.requests.find((known) => known.request === event.request);
        if (request === undefined || request.state !== "open") break;
        request.state = "answered";
        request.until = now;
        request.answering = false;
        const by = event.by === undefined ? {} : { by: event.by };
        request.answer = {
          choice: event.choice,
          answers: event.answers,
          message: event.message,
          ...by,
        };
        if (request.asked.type === "permissionAsked" && request.asked.call !== null) {
          const call = this.#calls.get(request.asked.call);
          if (call !== undefined) call.answer = { choice: event.choice, message: event.message, ...by };
        }
        const question = request.asked.type === "questionAsked" ? this.#question(event.request) : null;
        if (question !== null) {
          question.outcome =
            event.inChat !== undefined ? "inChat" : event.choice === "deny" ? "declined" : "answered";
          question.answers = event.answers;
          question.until = now;
          if (event.by !== undefined) question.by = event.by;
        }
        break;
      }
      case "withdrawn":
        this.#withdraw(event.request, now);
        break;
      case "taskStarted": {
        if (this.#taskIndex.has(event.task)) break;
        const task: Task = {
          task: event.task,
          call: event.call,
          kind: event.kind,
          description: event.description,
          prompt: event.prompt,
          background: event.background,
          ambient: event.ambient,
          status: "running",
          summary: null,
          tool: null,
          role: event.role ?? null,
          nickname: event.nickname ?? null,
          thread: event.thread ?? null,
          at: now,
          until: now,
        };
        const call = event.call === null ? undefined : this.#calls.get(event.call);
        let live: Task;
        if (call !== undefined) {
          call.tasks.push(task);
          live = call.tasks[call.tasks.length - 1];
          this.tasks.push(live);
        } else {
          this.tasks.push(task);
          live = this.tasks[this.tasks.length - 1];
        }
        this.#taskIndex.set(event.task, live);
        break;
      }
      case "taskProgress": {
        const task = this.#taskIndex.get(event.task);
        if (task === undefined) break;
        if (event.tool !== null) task.tool = event.tool;
        if (event.description !== null) task.description = event.description;
        if (event.role !== undefined && event.role !== null) task.role = event.role;
        if (event.nickname !== undefined && event.nickname !== null) task.nickname = event.nickname;
        task.until = now;
        break;
      }
      case "taskFinished": {
        const task = this.#taskIndex.get(event.task);
        if (task === undefined || task.status !== "running") break;
        task.status = event.status;
        task.summary = event.summary;
        task.until = now;
        const call = task.call === null ? undefined : this.#calls.get(task.call);
        if (call !== undefined) this.#closeParts(call.parts, now);
        break;
      }
      case "compacting":
        this.compacting = true;
        this.#push({
          kind: "compaction",
          key: "",
          done: false,
          failed: false,
          error: null,
          reason: null,
          tokensBefore: null,
          tokensAfter: null,
          at: now,
        });
        break;
      case "compacted": {
        this.compacting = false;
        const open = this.entries.findLast(
          (entry) => entry.kind === "compaction" && !entry.done,
        );
        if (open !== undefined && open.kind === "compaction") {
          open.done = true;
          open.reason = event.reason;
          open.tokensBefore = event.tokensBefore;
          open.tokensAfter = event.tokensAfter;
        } else
          this.#push({
            kind: "compaction",
            key: "",
            done: true,
            failed: false,
            error: null,
            reason: event.reason,
            tokensBefore: event.tokensBefore,
            tokensAfter: event.tokensAfter,
            at: now,
          });
        break;
      }
      case "compactFailed":
        this.#compactionOver(event.error, now);
        break;
      case "reviewStarted":
        this.#reviewStarted(event.target, now);
        break;
      case "reviewed":
        this.#reviewed(event.review, now);
        break;
      case "context":
        this.context = { used: event.used, size: event.size };
        break;
      case "notice":
        this.#push({
          kind: "note",
          key: "",
          tone: event.level === "warning" ? "warning" : "info",
          reviewerOutage: event.reviewerOutage,
          text: event.message,
          at: now,
        });
        break;
      case "mcpSignIn":
        this.#signIn(event, now);
        break;
      case "skipped":
        this.skipped += event.pieces;
        for (const block of this.#blocks.values()) if (!block.done) block.gap = true;
        for (const call of this.#calls.values()) if (!call.done) call.gap = true;
        for (const command of Object.values(this.commands))
          if (command.state === "running") command.gap = true;
        break;
      case "retrying": {
        const turn = this.turn;
        if (turn !== null)
          turn.retrying = {
            message: event.message,
            attempt: event.attempt,
            attempts: event.attempts,
          };
        break;
      }
      case "state":
        this.state = event.state;
        // An interrupt while no turn ran is over once the state is told: it
        // stopped what the session waited on, or there was nothing to stop.
        if (this.current === null) this.interrupting = false;
        break;
      case "error":
        this.errors.push({ kind: event.kind, message: event.message });
        if (event.kind === "notLoggedIn") this.notLoggedIn = true;
        else this.#push({ kind: "note", key: "", tone: "error", text: event.message, at: now });
        break;
      case "ended":
        this.#end(event.code, event.clean, now, false, event.by);
        break;
    }
  }

  /**
   * Takes what a window that comes late reads: the state, the settings and
   * what the agent offers, the requests still open and the messages no
   * turn has taken. It reflects every event before it, so it is laid over
   * whatever was heard before it, and the events after it follow as usual.
   *
   * `heard` are events played just before it that may have come after it:
   * from a core that does not mark the snapshot's place among its events,
   * those heard while it was on its way, with none of the session's events
   * after the first of them left out. Where they say what the session
   * waits on, whether a turn runs or which requests are open, the last of
   * them that says so wins over the snapshot: one from before it agrees
   * with it, and one from after it is newer.
   */
  restore(snapshot: IntegratedSnapshot, heard: readonly IntegratedEventBody[] = []) {
    this.retireApps();
    this.#changed();
    const now = this.#clock();
    this.late = true;
    this.#capturedAt = snapshot.capturedAt;
    if (this.earlier === "loading" || this.earlier === null) this.#duringRead = new Map();
    if (snapshot.ready !== null) {
      this.sessionId = snapshot.ready.sessionId;
      this.ready = snapshot.ready;
    }
    const { model, mode, effort, readsOnly } = snapshot.settings;
    this.settings = { model, mode, effort, policy: snapshot.settings.policy };
    this.readsOnly = readsOnly ?? false;
    this.precaution = snapshot.precaution ?? false;
    this.efforts = [...snapshot.efforts];
    this.agentSettings = snapshot.agentSettings ?? [];
    let state = snapshot.state;
    let turn = snapshot.turn;
    const open = new Map(snapshot.requests.map((asked) => [asked.request, asked]));
    for (const event of heard)
      if (event.type === "state") state = event.state;
      else if (event.type === "turnStarted") turn = true;
      else if (event.type === "turnEnded") turn = false;
      else if (event.type === "permissionAsked" || event.type === "questionAsked") open.set(event.request, event);
      else if (event.type === "answered" || event.type === "withdrawn") open.delete(event.request);
    this.state = state;
    if (turn && this.current === null) this.#adoptTurn();
    else if (!turn && this.current !== null) this.#closeTurn(now);
    if (!turn)
      for (const entry of this.entries)
        if (entry.kind === "agent" && this.#loose.has(entry.turn)) this.#closeParts(entry.parts, now);
    for (const request of this.requests)
      if (request.state === "open" && !open.has(request.request))
        this.#withdraw(request.request, now);
    for (const asked of open.values()) this.#asked(asked, null);
    // The tasks still running, which no transcript holds: one whose call
    // is not heard of yet joins it when it comes.
    for (const started of snapshot.tasks ?? []) this.apply(started, now);
    // The commands that wait or run, a running one with its output so far.
    for (const told of snapshot.commands ?? []) this.#command(told, now, null);
    for (const told of snapshot.messages) {
      const known = this.messages[told.message];
      // One the agent took stands in the transcript, where it was said:
      // it is drawn from there, and only a message shown here is settled.
      if (told.state === "taken" && known === undefined) continue;
      if (told.state === "dropped" || told.state === "taken" || told.waits !== undefined) {
        this.#message(told, now);
        continue;
      }
      if (known === undefined) {
        this.messages[told.message] = {
          id: told.message,
          ...(told.by === undefined ? {} : { by: told.by }),
          ...(told.sender === undefined ? {} : { sender: told.sender }),
          text: told.text ?? "",
          images: told.images,
          state: told.state === "queued" ? "queued" : "sent",
          error: null,
          at: null,
          placed: false,
        };
        this.order.push(told.message);
      } else {
        if (known.state === "sending" || known.waits !== undefined) known.state = told.state === "queued" ? "queued" : "sent";
        delete known.waits;
        if (told.by !== undefined) known.by = told.by;
        if (told.sender !== undefined) known.sender = told.sender;
      }
    }
  }

  /** Marks where the conversation was read again: after the `said`th
      message the user sent, or at its end when it has fewer. */
  readAgainAt(said: number, text: string) {
    let seen = 0;
    let at = this.entries.length;
    for (const [index, entry] of this.entries.entries()) {
      if (entry.kind !== "user") continue;
      seen += 1;
      if (seen === said) {
        at = index + 1;
        break;
      }
    }
    const line: Entry = { kind: "reread", key: `e${++this.#entryCount}`, text };
    this.entries = [...this.entries.slice(0, at), line, ...this.entries.slice(at)];
  }

  /** A quiet line at the end of the thread, as a read again is drawn:
      what happened to the session between two runs. */
  lineAtEnd(text: string) {
    this.#push({ kind: "reread", key: "", text });
  }

  /** Signing in to a server changes the note that tells of it, which
      stays where it first stood; a server that needs signing in again
      once that is done gets a note of its own. */
  #signIn(event: Extract<IntegratedEventBody, { type: "mcpSignIn" }>, now: number) {
    const signIn: SignIn = {
      server: event.server,
      state: event.state,
      error: event.error ?? null,
      login: event.login ?? null,
    };
    const told = signInNote(signIn);
    const last = this.entries.findLast((entry) => entry.kind === "note" && entry.signIn?.server === event.server);
    if (last?.kind === "note" && !(last.signIn?.state === "done" && event.state === "needed")) {
      last.signIn = signIn;
      last.text = told.text;
      last.tone = told.tone;
      return;
    }
    this.#push({ kind: "note", key: "", ...told, at: now, signIn });
  }

  #push(entry: Entry): Entry {
    entry.key = `e${++this.#entryCount}`;
    this.entries.push(entry);
    return this.entries[this.entries.length - 1];
  }

  #message(event: Extract<IntegratedEventBody, { type: "message" }>, now: number) {
    // Older hosts give no snapshot time. Use the earliest observation
    // of the prompt, including a dated echo from the run.
    const sent = this.#duringRead?.get(event.message);
    if (!this.#laying && sent !== undefined && now < sent) this.#duringRead?.set(event.message, now);
    let message = this.messages[event.message];
    if (message === undefined) {
      this.messages[event.message] = {
        id: event.message,
        text: event.text ?? "",
        images: event.images,
        state: "sending",
        error: null,
        at: now,
        placed: false,
      };
      this.order.push(event.message);
      message = this.messages[event.message];
    } else if (event.text !== null && (message.text === "" || message.state === "sending" || message.state === "queued")) {
      message.text = event.text;
      message.images = event.images;
    }
    if (event.sender !== undefined) message.sender = event.sender;
    if (event.goal === true) message.goal = true;
    if (event.written !== undefined) message.written = event.written;
    if (event.by !== undefined && event.state !== "withdrawn" && message.by === undefined) message.by = event.by;
    const waited = message.waits !== undefined;
    delete message.waits;
    switch (event.state) {
      case "sent":
        if (message.state === "sending" || waited) message.state = "sent";
        if (this.current === null) {
          this.#place(message);
          this.#read(message, now);
        }
        break;
      case "queued":
        if (event.waits !== undefined && message.state !== "taken") {
          message.state = "queued";
          message.error = null;
          message.waits = event.waits;
        } else if (message.state === "sending") message.state = "queued";
        break;
      case "taken":
        message.error = null;
        message.state = "taken";
        if (!message.placed) {
          this.#place(message);
          this.#read(message, now);
          const turn = this.turn;
          if (turn !== null) {
            if (!turn.messages.includes(message.id)) turn.messages.push(message.id);
            // What the agent says after it took the message follows it.
            this.#push({ kind: "agent", key: "", turn: turn.id, parts: [], at: now });
          }
        }
        break;
      case "dropped":
        message.state = "dropped";
        message.error = event.error;
        if (!message.placed) this.#place(message);
        break;
      // Taken back before the agent took it: its words went back to the
      // composer of the window that took it, and it leaves every thread.
      case "withdrawn":
        this.forget(message.id);
        break;
    }
  }

  #place(message: Message) {
    if (message.placed) return;
    message.placed = true;
    if (message.goal === true) return;
    message.conversationId = this.#laying ? this.#layingIn : this.sessionId;
    this.#push({ kind: "user", key: "", message: message.id });
    if (!this.#laying) this.#adopt();
  }

  /** The agent reads a message at `now`, null where that is not known. */
  #read(message: Message, now: number | null) {
    const { written } = message;
    if (written === undefined || message.late !== undefined || now === null) return;
    message.late = now - written >= QUIET_MS || Object.values(this.messages).some((other) =>
      other !== message && other.placed && !other.sender && (other.written ?? other.at ?? 0) > written);
  }

  /** Something is said in a fork: the messages copied from the
      conversation it was forked from stand in the fork's own conversation,
      which the harness keeps from now, so they can be gone back to and
      forked from there. */
  #adopt() {
    const from = this.#inherited;
    if (from === null || this.sessionId === null) return;
    this.#inherited = null;
    for (const message of Object.values(this.messages))
      if (message.conversationId === from) message.conversationId = this.sessionId;
  }

  /** Where a command stands. One that has begun stands in the thread once
      no turn runs: it runs under a running turn until that ends, as the
      agent takes it then. */
  #command(event: Extract<IntegratedEventBody, { type: "command" }>, now: number, at: number | null = now) {
    let command = this.commands[event.command];
    if (command === undefined) {
      if (event.state === "withdrawn") return;
      this.commands[event.command] = {
        id: event.command,
        text: event.text,
        state: "sending",
        output: "",
        exitCode: null,
        truncated: false,
        error: null,
        gap: false,
        at,
        placed: false,
      };
      this.order.push(event.command);
      command = this.commands[event.command];
    } else if (command.text === "") command.text = event.text;
    switch (event.state) {
      // Taken back before it ran: its line went back to the composer of
      // the window that took it, and it leaves every thread.
      case "withdrawn":
        this.forget(command.id);
        return;
      case "queued":
        if (command.state === "sending") command.state = "queued";
        return;
      case "running":
        if (commandOver(command.state)) return;
        command.state = "running";
        // A window that comes late has the output so far.
        if (event.output !== null) command.output = event.output;
        break;
      default:
        command.state = event.state;
        command.output = event.output ?? command.output;
        command.exitCode = event.exitCode;
        command.truncated = event.truncated;
        command.error = event.error;
        command.gap = false;
        break;
    }
    if (this.current === null || this.#laying) this.#placeCommand(command);
  }

  #placeCommand(command: Command) {
    if (command.placed) return;
    command.placed = true;
    this.#push({ kind: "command", key: "", command: command.id });
    if (!this.#laying) this.#adopt();
  }

  /** The commands that began while a turn ran take their place in the
      thread once it is over. */
  #placeCommands() {
    if (this.#laying) return;
    for (const id of this.order) {
      const command = this.commands[id];
      if (command === undefined || command.placed) continue;
      if (command.state === "running" || (commandOver(command.state) && command.state !== "unsent"))
        this.#placeCommand(command);
    }
  }

  #startTurn(messages: string[], now: number | null) {
    if (this.current !== null) this.#closeTurn(now ?? this.#clock());
    this.stoppedAt = null;
    for (const id of messages) {
      let message = this.messages[id];
      if (message === undefined) {
        this.messages[id] = {
          id,
          text: "",
          images: [],
          state: "taken",
          error: null,
          at: now,
          placed: false,
        };
        this.order.push(id);
        message = this.messages[id];
      }
      message.state = "taken";
      message.error = null;
      this.#place(message);
      this.#read(message, now);
    }
    const id = ++this.#turnCount;
    this.turns[id] = {
      id,
      messages: [...messages],
      model: this.settings.model,
      startedAt: now,
      endedAt: null,
      outcome: null,
      error: null,
      durationMs: null,
      usage: null,
      totalCostUsd: null,
      diff: null,
      retrying: null,
      limit: null,
      review: null,
    };
    this.current = id;
    this.#push({ kind: "agent", key: "", turn: id, parts: [], at: now });
  }

  /** A review began in the running turn, or in one of its own where none
      runs: its line stands above the turn's run while nothing was drawn in
      that run yet, and at the end of the thread otherwise. */
  #reviewStarted(target: string, now: number) {
    if (this.current === null) this.#startTurn([], now);
    const turn = this.turn!;
    turn.review = target;
    const asked = this.#reviewAsked;
    this.#reviewAsked = null;
    const line: Entry = {
      kind: "review",
      key: `e${++this.#entryCount}`,
      at: now,
      turn: turn.id,
      target,
      asked,
      review: null,
      reviewedAt: null,
    };
    const last = this.entries.length - 1;
    const run = this.entries[last];
    if (run?.kind === "agent" && run.turn === turn.id && run.parts.length === 0) this.entries.splice(last, 0, line);
    else this.entries.push(line);
  }

  /** The agent wrote its review: the running turn's review has it, or one
      whose start was never heard stands for it at the end. */
  #reviewed(review: string, now: number) {
    const turn = this.current;
    const open = this.entries.findLast((entry) => entry.kind === "review" && (turn === null || entry.turn === turn));
    if (open !== undefined && open.kind === "review") {
      open.review = review;
      open.reviewedAt = now;
      return;
    }
    if (turn === null) this.#startTurn([], now);
    const id = this.current!;
    this.turns[id].review = "";
    this.#push({
      kind: "review",
      key: "",
      at: now,
      turn: id,
      target: "",
      asked: null,
      review,
      reviewedAt: now,
    });
  }

  /** A compaction ends without compacting: the open one says so, or one
      that never said it began. */
  #compactionOver(error: string | null, now: number) {
    this.compacting = false;
    const open = this.entries.findLast((entry) => entry.kind === "compaction" && !entry.done);
    if (open !== undefined && open.kind === "compaction") {
      open.done = true;
      open.failed = true;
      open.error = error;
    } else
      this.#push({
        kind: "compaction",
        key: "",
        done: true,
        failed: true,
        error,
        reason: null,
        tokensBefore: null,
        tokensAfter: null,
        at: now,
      });
  }

  #endTurn(event: Extract<IntegratedEventBody, { type: "turnEnded" }>, now: number) {
    // A compaction is over with its turn, as the core counts it, whether
    // or not the agent said how it went.
    if (this.compacting) this.#compactionOver(null, now);
    if (this.current === null) this.#startTurn([], now);
    const turn = this.turn!;
    turn.outcome = event.outcome;
    turn.error = event.error;
    turn.durationMs = event.durationMs;
    turn.usage = event.usage;
    turn.totalCostUsd = event.totalCostUsd;
    turn.limit = event.outcome === "failed" ? this.#limitHeard : null;
    this.stoppedAt = turn.limit;
    this.#limitHeard = null;
    this.#closeTurn(now);
  }

  /** Ends the running turn here: its blocks are as whole as they will get. */
  #closeTurn(now: number) {
    const turn = this.turn;
    if (turn === null) return;
    turn.endedAt = now;
    turn.retrying = null;
    if (this.turnEnded === null || now > this.turnEnded) this.turnEnded = now;
    // No run of a turn numbered before this one stands after this one's
    // first run, so the walk back from the end stops at such a run.
    for (let at = this.entries.length - 1; at >= 0; at--) {
      const entry = this.entries[at];
      if (entry.kind !== "agent") continue;
      if (entry.turn === turn.id) this.#closeParts(entry.parts, now);
      else if (entry.turn < turn.id) break;
    }
    this.current = null;
    this.interrupting = false;
    this.#placeCommands();
  }

  /** The blocks in these parts that are still streaming end where they are. */
  #closeParts(parts: Part[], now: number) {
    for (const part of parts) {
      if ((part.kind === "text" || part.kind === "thinking") && !part.done) {
        part.done = true;
        part.until = now;
      } else if (part.kind === "tool") part.checking = false;
    }
  }

  #streamed(
    kind: "text" | "thinking",
    block: string,
    parent: string | null,
    text: string,
    done: boolean,
    now: number,
  ) {
    let part = this.#blocks.get(block);
    if (part === undefined) {
      this.#settleRetry();
      const parts = this.#container(parent, now);
      parts.push({ kind, block, text, done, gap: false, at: now, until: now });
      part = parts[parts.length - 1] as TextPart;
      this.#blocks.set(block, part);
      return;
    }
    if (done) {
      // A whole Claude block can identify a reply first streamed as thinking.
      part.kind = kind;
      part.text = text;
      part.done = true;
      part.gap = false;
    } else if (!part.done) part.text += text;
    part.until = now;
  }

  /** Where something said under `parent` goes: under the call that
      started its subagent, or in the agent's run in the main thread. A
      subagent whose call this window never saw speaks in the main run. */
  #container(parent: string | null, now: number): Part[] {
    if (parent !== null) {
      const call = this.#calls.get(parent);
      if (call !== undefined) return call.parts;
    }
    const last = this.entries[this.entries.length - 1];
    const current = this.current;
    if (last?.kind === "agent" && (current === null || last.turn === current)) return last.parts;
    // Outside a turn only a subagent this window never saw start speaks
    // in the main thread: it gets a run of its own, in no running turn.
    const turn = current ?? this.#looseTurn(now);
    const entry = this.#push({ kind: "agent", key: "", turn, parts: [], at: now });
    return entry.kind === "agent" ? entry.parts : [];
  }

  /** The turn a snapshot says runs, which this window heard of only from
      the middle: what it heard of it before the snapshot, in runs no turn
      held, is that turn's, so the turn's end closes it. */
  #adoptTurn() {
    const trailing: Entry[] = [];
    for (let at = this.entries.length - 1; at >= 0; at--) {
      const entry = this.entries[at];
      if (entry.kind === "user") break;
      if (entry.kind === "agent") {
        if (!this.#loose.has(entry.turn)) break;
        trailing.push(entry);
      }
    }
    if (trailing.length === 0) {
      this.#startTurn([], null);
      return;
    }
    const first = trailing[trailing.length - 1];
    const id = first.kind === "agent" ? first.turn : ++this.#turnCount;
    this.#loose.delete(id);
    const turn = this.turns[id];
    turn.endedAt = null;
    for (const entry of trailing) if (entry.kind === "agent") entry.turn = id;
    this.current = id;
  }

  /** A turn for a run that no turn of the agent's holds, already over. */
  #looseTurn(now: number): number {
    const id = ++this.#turnCount;
    this.#loose.add(id);
    this.turns[id] = {
      id,
      messages: [],
      model: this.settings.model,
      startedAt: now,
      endedAt: now,
      outcome: null,
      error: null,
      durationMs: null,
      usage: null,
      totalCostUsd: null,
      diff: null,
      retrying: null,
      limit: null,
      review: null,
    };
    return id;
  }

  #listRun(): Part[] | null {
    for (let i = this.entries.length - 1; i >= 0; i--) {
      const entry = this.entries[i];
      if (entry.kind !== "agent") continue;
      if (entry.turn !== this.current) break;
      if (this.#planIn(entry.parts, true)) return entry.parts;
    }
    return null;
  }

  /** The list or written plan in a run. */
  #planIn(parts: Part[], list: boolean): PlanPart | null {
    for (let at = parts.length - 1; at >= 0; at--) {
      const part = parts[at];
      if (part.kind === "plan" && (part.text === null) === list) return part;
    }
    return null;
  }

  /** A request the agent waits on, open as the core holds it. Asked
      again under the id of one still open, it takes the new content, as
      the core does, and with another mark it waits for an answer of its
      own; under the id of one settled, it is a new request, and the settled
      one stays as it was. Ids are the core's, unique to the agent's
      process. */
  #asked(asked: Asked, now: number | null) {
    const at = this.requests.findIndex((request) => request.request === asked.request);
    const known = at < 0 ? undefined : this.requests[at];
    if (known !== undefined && known.state === "open") {
      if (known.asked.mark !== asked.mark) {
        known.answering = false;
        known.error = null;
      }
      known.asked = asked;
      const question = asked.type === "questionAsked" ? this.#question(asked.request) : null;
      if (question !== null && asked.type === "questionAsked") question.questions = asked.questions;
      return;
    }
    if (known !== undefined) {
      this.requests.splice(at, 1);
      if (asked.type === "permissionAsked" && asked.call !== null) {
        const call = this.#calls.get(asked.call);
        if (call !== undefined) {
          call.answer = null;
          call.withdrawn = false;
        }
      }
    }
    this.requests.push({
      request: asked.request,
      asked,
      state: "open",
      answer: null,
      answering: false,
      error: null,
      at: now,
      ...(now === null ? { joined: this.#clock() } : {}),
    });
    if (asked.type === "questionAsked") {
      const at = now ?? this.#clock();
      this.#container(asked.parent, at).push({
        kind: "question",
        key: `q${++questionCount}`,
        request: asked.request,
        questions: asked.questions,
        answers: null,
        outcome: "open",
        at,
        until: at,
      });
    }
  }

  #question(request: string): QuestionPart | null {
    const find = (parts: Part[]): QuestionPart | null => {
      for (const part of [...parts].reverse()) {
        if (part.kind === "question" && part.request === request) return part;
        if (part.kind === "tool") {
          const found = find(part.parts);
          if (found !== null) return found;
        }
      }
      return null;
    };
    for (let at = this.entries.length - 1; at >= 0; at--) {
      const entry = this.entries[at];
      if (entry.kind !== "agent") continue;
      const found = find(entry.parts);
      if (found !== null) return found;
    }
    return null;
  }

  #withdraw(id: string, now: number) {
    const request = this.requests.find((known) => known.request === id);
    if (request === undefined || request.state !== "open") return;
    request.state = "withdrawn";
    request.until = now;
    request.answering = false;
    // A permission withdrawn leaves its trace: on the step that asked, or
    // as a note where the step is not known.
    if (request.asked.type === "permissionAsked") {
      const call = request.asked.call === null ? undefined : this.#calls.get(request.asked.call);
      if (call !== undefined) call.withdrawn = true;
      else
        this.#push({
          kind: "note",
          key: "",
          tone: "info",
          text: `The agent withdrew its request to ${phraseText(asks(request.asked))} before it was answered.`,
          at: now,
        });
    }
    const question = request.asked.type === "questionAsked" ? this.#question(id) : null;
    if (question !== null && question.outcome === "open") {
      question.outcome = "withdrawn";
      question.until = now;
    }
  }

  /** Something new came after a retry: the request went through. */
  #settleRetry() {
    const turn = this.turn;
    if (turn !== null) turn.retrying = null;
  }

  /** The session ended on its machine while nobody here heard how: the
      thread stops where it stood, with no turn said to have failed, since
      the turn may as well have finished or been stopped. */
  endedUnheard() {
    this.#changed();
    this.#end(null, false, this.#clock(), true);
  }

  #end(code: number | null, clean: boolean, now: number, unheard = false, by?: By) {
    if (this.ended !== null) return;
    for (const block of this.#blocks.values())
      if (!block.done) {
        block.done = true;
        block.until = now;
      }
    for (const call of this.#calls.values())
      if (!call.done) {
        call.done = true;
        call.error = !unheard;
        call.result = call.output;
        call.inputDone = true;
        call.until = now;
      }
    for (const task of this.#taskIndex.values())
      if (task.status === "running") {
        task.status = "lost";
        task.until = now;
      }
    for (const request of this.requests) if (request.state === "open") this.#withdraw(request.request, now);
    if (this.current !== null) {
      const turn = this.turn!;
      if (turn.outcome === null && !unheard) {
        turn.outcome = "failed";
        turn.error = "the agent ended during the turn";
      }
      this.#closeTurn(now);
    }
    for (const id of this.order) {
      const message = this.messages[id];
      if (message === undefined) {
        const command = this.commands[id];
        if (command === undefined || commandOver(command.state)) continue;
        command.error = command.state === "running" ? "the session ended while it ran" : "the session ended before it ran";
        command.state = "dropped";
        this.#placeCommand(command);
        continue;
      }
      if (message.state === "sending" || waitsForTurn(message) || (message.state === "sent" && !message.placed)) {
        message.state = "dropped";
        message.error = message.error ?? "the session ended before the agent took it";
        this.#place(message);
      }
    }
    this.compacting = false;
    this.interrupting = false;
    this.ended = { code, clean, ...(by === undefined ? {} : { by }) };
  }
}
